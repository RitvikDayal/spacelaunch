//! AI sessions that work on their own in the user's project folders: see what
//! runs, start one, tell it more, read its answer, stop it. Claude Code keeps a
//! list of its own. Codex and OpenCode run under `spacelaunch work`, which
//! outlives the orb and keeps one for them.

use std::collections::HashMap;
use std::fs::{self, File, TryLockError};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{Value, json};

use crate::config::{self, Agent, Config, find_program};
use crate::platform::Family;

/// What to do with a session.
#[derive(Debug, PartialEq)]
pub enum Order {
    List,
    Start {
        who: String,
        folder: String,
        task: String,
        /// In a window of its own, where the user can go on with it.
        terminal: bool,
    },
    Tell {
        which: String,
        words: String,
    },
    Read(String),
    Open(String),
    Stop(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stand {
    NeedsYou,
    Working,
    Done,
    Failed,
    Idle,
    Stopped,
}

impl Stand {
    const ALL: [(Stand, &str); 6] = [
        (Stand::NeedsYou, "needs you"),
        (Stand::Working, "working"),
        (Stand::Done, "done"),
        (Stand::Failed, "failed"),
        (Stand::Idle, "waiting for work"),
        (Stand::Stopped, "stopped"),
    ];

    fn word(self) -> &'static str {
        Stand::ALL.iter().find(|(s, _)| *s == self).map_or("", |(_, w)| w)
    }

    fn of(word: &str) -> Option<Stand> {
        Stand::ALL.iter().find(|(_, w)| *w == word).map(|(s, _)| *s)
    }
}

/// Who runs a session, which says how to reach it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kept {
    /// Claude Code, in the background.
    Claude,
    /// Claude Code, in a window of the user's.
    Window,
    Ours,
}

#[derive(Clone, Debug)]
pub struct Worker {
    pub who: String,
    pub name: String,
    pub id: String,
    pub folder: PathBuf,
    pub stand: Stand,
    /// What it waits for, or its answer, or why it failed.
    pub note: String,
    kept: Kept,
    /// What its own app calls the talk.
    session: String,
    started: u64,
}

/// Longer than this is no name, and no task to put on a command line.
const LONGEST_TASK: usize = 4000;
/// How long a session of ours may take to come up.
const SOON: u64 = 10;
/// A window of the user's is worth a word only after this much work.
const LONG_WORK: Duration = Duration::from_secs(60);
const LISTED: usize = 12;

const OFF: &str = "Sessions are off. Set \"projects\" in the settings file to the folders they may work in.";

fn re(s: &str) -> Regex {
    Regex::new(&format!("(?is){s}")).unwrap()
}

static LIST: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:what(?:'s| is|\u{2019}s) (?:running|everyone doing)|who(?:'s| is|\u{2019}s) working|(?:which|what) sessions? needs? me|",
        r"who needs me|(?:show|list)(?: me)?(?: my| the| all)*(?: ai)? sessions|(?:session|sessions) status|how are (?:my|the) sessions(?: doing)?)$"
    ))
});
static START: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:start|launch|run|use|have|ask|let|get)(?: an?)?(?: new)? (\S+)(?: session)?( in a (?:terminal|window))? (?:in|on)(?: the| my)? ",
        r"(.+?)(?: (?:folder|project|repo|repository))?( in a (?:terminal|window))?(?:(?:\s*[:,]\s*(?:and |to )?|\s+(?:to|and)\s+)(\S.*))?$"
    ))
});
static TELL: LazyLock<Regex> =
    LazyLock::new(|| re(r"^tell(?: the| my)? (.+?) session(?:[\s,:]+(?:to|that))?[\s,:]+(\S.*)$"));
static READ: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:what (?:did|does|has)(?: the| my)? (.+?) session (?:say|said|answer|answered|find|found|do|done)|read(?: me)?(?: the| my)? (.+?) session)$",
    )
});
static OPEN: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:open|show|show me|go to|take me to)(?: the| my)? (.+?) session$"));
static STOP: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:stop|end|cancel|quit)(?: the| my)? (.+?) session$"));

/// The order in what the user said; None when it is about something else.
pub fn heard(said: &str, settings: &Config) -> Option<Order> {
    if settings.projects.is_empty() {
        return None;
    }
    let said = crate::instant::plain(said);
    let said = said.trim_end_matches('?').trim();
    let one = |r: &Regex| {
        r.captures(said)
            .and_then(|c| Some(c.iter().skip(1).flatten().next()?.as_str().to_string()))
    };
    if LIST.is_match(said) {
        return Some(Order::List);
    }
    if let Some(c) = START.captures(said) {
        let who = c[1].to_lowercase();
        // "Use the filter in Excel to ..." names no AI.
        if !matches!(settings.agent(&who), Ok((_, Agent::App { .. }))) {
            return None;
        }
        let task = c.get(5).map_or(String::new(), |t| t.as_str().into());
        let terminal = c.get(2).or(c.get(4)).is_some() || task.is_empty();
        // "Ask claude in detail to ..." is a request like any other.
        folder(&settings.projects, &c[3]).ok()?;
        return Some(Order::Start {
            who,
            folder: c[3].into(),
            task,
            terminal,
        });
    }
    if let Some(c) = TELL.captures(said) {
        return Some(Order::Tell {
            which: c[1].into(),
            words: c[2].into(),
        });
    }
    one(&READ)
        .map(Order::Read)
        .or_else(|| one(&OPEN).map(Order::Open))
        .or_else(|| one(&STOP).map(Order::Stop))
}

/// The start of an order that is still being spoken: "start claude in web ...".
pub fn may_begin(said: &str) -> bool {
    let said = crate::instant::plain(said);
    let Ok(settings) = config::load() else { return false };
    heard(&said, &settings).is_some()
}

/// Tell what the sessions have to say, as long as somebody listens.
pub fn watch(mut tell: impl FnMut(String) -> bool) {
    let mut seen = Watch::default();
    let mut last: Option<(Vec<Mark>, Instant)> = None;
    loop {
        // Off costs nothing, and turning it on needs no restart.
        if config::load().is_ok_and(|c| !c.projects.is_empty()) {
            let marks = marks();
            if last.as_ref().is_none_or(|(old, at)| is_due(old, &marks, at.elapsed())) {
                if !seen.news(&all()).into_iter().all(&mut tell) {
                    return;
                }
                last = Some((marks, Instant::now()));
            }
        } else {
            (seen, last) = (Watch::default(), None);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// A file and when it was last written.
type Mark = (PathBuf, SystemTime);

/// The files that are written when a session changes. Only their times are used:
/// what is in them is not for others, and asking Claude Code takes a third of a second.
fn marks() -> Vec<Mark> {
    let home = claude_home().unwrap_or_default();
    let sessions = fs::read_dir(home.join("sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path());
    let rooms = [Ok(home.join("jobs")), rooms()].into_iter().flatten();
    let states = rooms.flat_map(|r| folders_in(&r)).map(|r| r.join("state.json"));
    let time = |p: PathBuf| Some((p.clone(), fs::metadata(p).ok()?.modified().ok()?));
    let mut all: Vec<Mark> = sessions.chain(states).filter_map(time).collect();
    all.sort();
    all
}

/// Whether to look again. Now and then without a sign too: a program can end without one.
fn is_due(old: &[Mark], new: &[Mark], since: Duration) -> bool {
    let least = if old == new { 60 } else { 4 };
    since >= Duration::from_secs(least)
}

/// Do it. The answer is short enough to be read aloud.
pub fn run(order: &Order, settings: &Config) -> Result<String, String> {
    if settings.projects.is_empty() {
        return Err(OFF.into());
    }
    match order {
        Order::List => Ok(sum_up(&all())),
        Order::Start {
            who,
            folder: at,
            task,
            terminal,
        } => start(settings, who, &folder(&settings.projects, at)?, task, *terminal),
        Order::Tell { which, words } => tell(settings, &find(all(), which)?, words),
        Order::Read(which) => {
            let w = find(all(), which)?;
            let said = match w.kept {
                Kept::Ours => w.note.clone(),
                _ => claude_said(&w.session).unwrap_or_default(),
            };
            Ok(match said.trim() {
                "" => format!("{} is {} and has said nothing yet.", w.name, w.stand.word()),
                said => format!("{} ({}): {said}", w.name, w.stand.word()),
            })
        }
        Order::Open(which) => open(settings, &find(all(), which)?),
        Order::Stop(which) => stop(&find(all(), which)?),
    }
}

/// Every session on this computer that can be seen, those that need the user first.
pub fn all() -> Vec<Worker> {
    let mut found = claude();
    let old = now().saturating_sub(7 * 24 * 3600);
    found.extend(
        ours()
            .into_iter()
            .filter(|w| w.stand == Stand::Working || w.started > old),
    );
    let place = |w: &Worker| Stand::ALL.iter().position(|(s, _)| *s == w.stand);
    found.sort_by_key(|w| (place(w), std::cmp::Reverse(w.started)));
    found
}

/// A line for each, with the id an AI needs to name one.
pub fn table(workers: &[Worker]) -> String {
    let line = |w: &Worker| {
        let note = match w.note.split_whitespace().collect::<Vec<_>>().join(" ") {
            n if n.is_empty() => n,
            n => format!(": {}", cut(&n, 120)),
        };
        let (id, stand, folder) = (&w.id, w.stand.word(), w.folder.display());
        format!("{id}  {stand}  {}  {:?}  {folder}{note}", w.who, w.name)
    };
    match workers {
        [] => "No sessions.".into(),
        w => w.iter().map(line).collect::<Vec<_>>().join("\n"),
    }
}

fn sum_up(workers: &[Worker]) -> String {
    let mut parts = Vec::new();
    for (stand, word) in Stand::ALL {
        let those: Vec<_> = workers.iter().filter(|w| w.stand == stand).collect();
        if those.is_empty() || stand == Stand::Stopped {
            continue;
        }
        // What still goes on matters more than what is over.
        let most = if matches!(stand, Stand::NeedsYou | Stand::Working) {
            4
        } else {
            2
        };
        let names: Vec<_> = those.iter().take(most).map(|w| cut(&w.name, 34)).collect();
        let more = match those.len() - names.len() {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let mut word = word.to_string();
        word[..1].make_ascii_uppercase();
        parts.push(format!("{word}: {}{more}.", names.join(", ")));
    }
    if parts.is_empty() {
        return "Nothing is running.".into();
    }
    parts.join("\n")
}

fn cut(s: &str, most: usize) -> String {
    match s.char_indices().nth(most) {
        Some((at, _)) => format!("{}\u{2026}", s[..at].trim_end()),
        None => s.into(),
    }
}

/// "Money Manager" and "money-manager" are one name.
fn bare(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn last_part(p: &Path) -> String {
    p.file_name().map_or(String::new(), |n| n.to_string_lossy().into())
}

/// The project folder with this name, or this path when it is inside one of `roots`.
fn folder(roots: &[PathBuf], wanted: &str) -> Result<PathBuf, String> {
    let wanted = wanted.trim();
    let given = Path::new(wanted);
    if given.is_absolute() {
        // Links and ".." are followed first, so they lead nowhere else.
        let real = fs::canonicalize(given).map_err(|_| format!("There is no folder {wanted}."))?;
        let inside = roots
            .iter()
            .filter_map(|r| fs::canonicalize(r).ok())
            .any(|r| real.starts_with(r));
        return match inside && real.is_dir() {
            true => Ok(given.into()),
            false => Err(format!("{wanted} is not in one of your project folders.")),
        };
    }
    let name = bare(wanted);
    if name.is_empty() {
        return Err("Which project?".into());
    }
    let mut near = Vec::new();
    let mut level: Vec<PathBuf> = roots.to_vec();
    // The roots, what is in them, and what is in that.
    for depth in 0..3 {
        if let Some(p) = level.iter().find(|p| bare(&last_part(p)) == name) {
            return Ok(p.clone());
        }
        near.extend(level.iter().filter(|p| bare(&last_part(p)).contains(&name)).cloned());
        if depth < 2 {
            level = level.iter().flat_map(|p| folders_in(p)).collect();
        }
    }
    match &near[..] {
        [one] => Ok(one.clone()),
        [] => Err(format!("No project is called {wanted}.")),
        many => {
            let names: Vec<_> = many.iter().take(5).map(|p| last_part(p)).collect();
            Err(format!("Which one: {}?", names.join(", ")))
        }
    }
}

fn folders_in(p: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(p).into_iter().flatten().flatten();
    entries
        // A link could lead out of the folders the user named.
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| !matches!(last_part(p).as_str(), n if n.starts_with('.') || n == "node_modules" || n == "target"))
        .collect()
}

/// The session the user means. One that ended counts only when no other fits.
fn find(workers: Vec<Worker>, which: &str) -> Result<Worker, String> {
    if let Some(w) = workers.iter().find(|w| w.id == which.trim()) {
        return Ok(w.clone());
    }
    let name = bare(which);
    let is = |w: &Worker| [bare(&w.name), bare(&last_part(&w.folder))].contains(&name);
    let near = |w: &Worker| bare(&w.name).contains(&name) || bare(&w.who) == name;
    let runs = |w: &Worker| w.stand != Stand::Stopped;
    let ways: [&dyn Fn(&Worker) -> bool; 4] = [&|w| is(w) && runs(w), &|w| near(w) && runs(w), &is, &near];
    let fit = ways
        .iter()
        .map(|way| workers.iter().filter(|w| way(w)).collect::<Vec<_>>())
        .find(|f| !f.is_empty() && !name.is_empty());
    match fit.as_deref() {
        Some([one]) => Ok((*one).clone()),
        None => Err(format!("No session is called {which}.")),
        Some(many) => {
            let names: Vec<_> = many.iter().take(5).map(|w| format!("{} ({})", w.name, w.id)).collect();
            Err(format!("Which one: {}?", names.join(", ")))
        }
    }
}

// ---- Claude Code

/// Claude Code with these words, unseen.
fn claude_command() -> Result<Command, String> {
    let mut c = Command::new(find_program("claude").ok_or("Claude Code is not installed.")?);
    crate::orb::without_window(&mut c);
    c.stdin(Stdio::null());
    // The project is the current folder, and cmd.exe would look there first.
    c.env("NoDefaultCurrentDirectoryInExePath", "1");
    Ok(c)
}

/// What it printed, or what went wrong.
fn ask_claude(mut c: Command) -> Result<String, String> {
    let out = c.output().map_err(|e| format!("Claude Code did not start: {e}"))?;
    let (said, wrong) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    match out.status.success() {
        true => Ok(said.trim().into()),
        false => Err(format!("{} {}", wrong.trim(), said.trim()).trim().into()),
    }
}

fn claude() -> Vec<Worker> {
    let list = claude_command().and_then(|mut c| {
        c.args(["agents", "--json", "--all"]);
        ask_claude(c)
    });
    // Without Claude Code, or with an old one, there are none to show.
    let list: Vec<Value> = list
        .ok()
        .and_then(|l| serde_json::from_str(&l).ok())
        .unwrap_or_default();
    list.iter().filter_map(from_claude).collect()
}

fn from_claude(v: &Value) -> Option<Worker> {
    let word = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let session = v["sessionId"].as_str()?.to_string();
    let folder = PathBuf::from(word("cwd"));
    let lives = v["pid"].is_u64();
    let (state, status) = (word("state"), word("status"));
    let window = v["kind"] == "interactive";
    let stand = match (state.as_str(), status.as_str()) {
        ("done", _) => Stand::Done,
        ("failed", _) => Stand::Failed,
        // It waited when it was closed; nothing goes on until it is opened again.
        _ if !lives => Stand::Stopped,
        ("blocked", _) | (_, "waiting") => Stand::NeedsYou,
        ("working", _) | (_, "busy") => Stand::Working,
        ("stopped", _) => Stand::Stopped,
        _ => Stand::Idle,
    };
    let name = match word("name") {
        n if n.trim().is_empty() => last_part(&folder),
        n => n,
    };
    Some(Worker {
        who: "claude".into(),
        id: v["id"].as_str().unwrap_or(session.get(..8)?).into(),
        name,
        folder,
        stand,
        note: word("waitingFor"),
        kept: if window { Kept::Window } else { Kept::Claude },
        session,
        started: v["startedAt"].as_u64().unwrap_or_default() / 1000,
    })
}

fn claude_home() -> Option<PathBuf> {
    let set = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    set.or_else(|| Some(std::env::home_dir()?.join(".claude")))
}

/// The last answer in the talk that Claude Code saved.
fn claude_said(session: &str) -> Option<String> {
    // It becomes part of a path.
    if session.is_empty() || !session.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return None;
    }
    let file = folders_in(&claude_home()?.join("projects"))
        .into_iter()
        .map(|d| d.join(format!("{session}.jsonl")))
        .find(|f| f.is_file())?;
    let mut f = File::open(file).ok()?;
    // Talks grow to many megabytes, and the answer is at the end.
    let from = f.metadata().ok()?.len().saturating_sub(512 * 1024);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut end = Vec::new();
    f.read_to_end(&mut end).ok()?;
    last_answer(&String::from_utf8_lossy(&end))
}

fn last_answer(talk: &str) -> Option<String> {
    talk.lines().rev().find_map(|l| {
        let v: Value = serde_json::from_str(l).ok()?;
        // Those of its helpers are not to the user.
        if v["type"] != "assistant" || v["isSidechain"] == true {
            return None;
        }
        let parts = v["message"]["content"].as_array()?;
        let said: Vec<_> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
        Some(said.join("\n")).filter(|s| !s.trim().is_empty())
    })
}

// ---- Orders

/// How this AI works without a window. None: it only can in one.
fn unseen(stem: &str, args: &[String], session: Option<&str>, words: &str) -> Option<Vec<String>> {
    let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut out = match stem {
        // Changes files in its folder, and nothing outside it.
        "codex" => [
            args,
            &list(&[
                "exec",
                "--json",
                "--skip-git-repo-check",
                "--sandbox",
                "workspace-write",
            ]),
        ]
        .concat(),
        // Its shared server would go on after a stop.
        "opencode" => list(&["--standalone", "run", "--format", "json"]),
        _ => return None,
    };
    match (stem, session) {
        ("codex", Some(s)) => out.extend(list(&["resume", s])),
        (_, Some(s)) => out.extend(list(&["--session", s])),
        _ => {}
    }
    out.push(words.into());
    Some(out)
}

/// The words for a command line: one line, and no option.
fn words(task: &str) -> Result<String, String> {
    let task = task.split_whitespace().collect::<Vec<_>>().join(" ");
    match task.chars().count() {
        _ if task.starts_with('-') => Err("The task cannot start with a dash.".into()),
        n if n > LONGEST_TASK => Err("The task is too long.".into()),
        _ => Ok(task),
    }
}

fn program(settings: &Config, who: &str) -> Result<(PathBuf, String, Vec<String>), String> {
    let (name, agent) = settings.agent(who)?;
    let Agent::App { run, .. } = agent else {
        return Err(format!("{name} has no app of its own; use claude, codex or opencode."));
    };
    let (first, args) = run.split_first().ok_or("no command")?;
    let found = find_program(first).ok_or_else(|| format!("{first} is not installed."))?;
    let stem = found.file_stem().map_or(String::new(), |s| s.to_string_lossy().into());
    Ok((found, stem, args.to_vec()))
}

fn in_terminal(program: &Path, args: &[String], folder: &Path) -> Result<(), String> {
    let mut c = Command::new(program);
    c.args(args).current_dir(folder);
    c.env("NoDefaultCurrentDirectoryInExePath", "1");
    config::in_a_terminal(c)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("No terminal: {e}"))
}

/// The words that open this AI's own app at a task.
fn with_task(stem: &str, args: &[String], task: &str) -> Vec<String> {
    let mut out = if stem == "opencode" { Vec::new() } else { args.to_vec() };
    if !task.is_empty() {
        out.extend((stem == "opencode").then(|| "--prompt".into()));
        out.push(task.into());
    }
    out
}

fn start(settings: &Config, who: &str, folder: &Path, task: &str, terminal: bool) -> Result<String, String> {
    let task = words(task)?;
    let (found, stem, args) = program(settings, who)?;
    let place = last_part(folder);
    let show = |why: &str| {
        in_terminal(&found, &with_task(&stem, &args, &task), folder)?;
        Ok(format!("{who} is open in {place}.{why}"))
    };
    if terminal || task.is_empty() {
        return show("");
    }
    let name = format!("{place}: {}", cut(&task, 40));
    if stem != "claude" {
        let Some(command) = unseen(&stem, &args, None, &task) else {
            return show(" It cannot work without a window.");
        };
        begin(who, &name, folder, &found, &command, None)?;
        return Ok(format!("{who} is at it in {place}. I will tell you when it is done."));
    }
    let mut c = claude_command()?;
    c.args(&args).args(["--bg", "--name", &name, &task]).current_dir(folder);
    match ask_claude(c) {
        // It says so on either way out.
        Ok(s) | Err(s) if s.contains("not trusted") => {
            show(" Claude has to ask you first whether you trust that folder.")
        }
        Ok(_) => Ok(format!("claude is at it in {place}. I will tell you when it is done.")),
        Err(e) => Err(format!("Claude did not start: {}", cut(&e, 300))),
    }
}

fn tell(settings: &Config, w: &Worker, said: &str) -> Result<String, String> {
    let said = words(said)?;
    if said.is_empty() {
        return Err("Tell it what?".into());
    }
    match w.stand {
        // Another process on the same talk would make a second talk of it.
        Stand::Working => {
            return Err(format!(
                "{} is still working. Tell it when it is done, or stop it first.",
                w.name
            ));
        }
        Stand::NeedsYou => {
            return Err(format!(
                "{} waits for you ({}). Say: open the {} session.",
                w.name, w.note, w.name
            ));
        }
        _ if w.kept == Kept::Window => return Err(format!("{} is open in a window of yours; type it there.", w.name)),
        _ => {}
    }
    if w.kept == Kept::Ours {
        let (found, stem, args) = program(settings, &w.who)?;
        let command = unseen(&stem, &args, Some(&w.session), &said).filter(|_| !w.session.is_empty());
        let command = command.ok_or_else(|| format!("{} cannot go on with that one.", w.who))?;
        begin(&w.who, &w.name, &w.folder, &found, &command, Some(&w.id))?;
        return Ok(format!("{} goes on.", w.name));
    }
    // While its process is there, going on with a session makes a copy of it.
    let mut c = claude_command()?;
    c.args(["stop", &w.id]);
    let _ = ask_claude(c);
    let mut c = claude_command()?;
    c.args(["--bg", "--resume", &w.session, &said]).current_dir(&w.folder);
    ask_claude(c).map_err(|e| cut(&e, 300))?;
    Ok(format!("{} goes on.", w.name))
}

fn open(settings: &Config, w: &Worker) -> Result<String, String> {
    let (found, stem, _) = program(settings, &w.who)?;
    let args: Vec<&str> = match (w.kept, stem.as_str()) {
        (Kept::Window, _) => return Err(format!("{} is open in a window of yours already.", w.name)),
        (Kept::Claude, _) => vec!["attach", &w.id],
        (Kept::Ours, _) if w.stand == Stand::Working => {
            return Err(format!(
                "{} is still working; it can be opened when it is done.",
                w.name
            ));
        }
        (Kept::Ours, _) if w.session.is_empty() => return Err(format!("{} never got to work.", w.name)),
        (Kept::Ours, "codex") => vec!["resume", &w.session],
        (Kept::Ours, _) => vec!["--session", &w.session],
    };
    let args: Vec<String> = args.into_iter().map(String::from).collect();
    in_terminal(&found, &args, &w.folder)?;
    Ok(format!("{} is open.", w.name))
}

fn stop(w: &Worker) -> Result<String, String> {
    match w.kept {
        Kept::Window => return Err(format!("{} is open in a window of yours; close it there.", w.name)),
        _ if matches!(w.stand, Stand::Done | Stand::Failed | Stand::Stopped) => {
            return Ok(format!("{} is not running.", w.name));
        }
        Kept::Ours => {
            let file = room(&w.id)?.join("stop");
            fs::write(&file, "").map_err(|e| format!("{}: {e}", file.display()))?;
        }
        Kept::Claude => {
            let mut c = claude_command()?;
            c.args(["stop", &w.id]);
            ask_claude(c).map_err(|e| cut(&e, 300))?;
        }
    }
    Ok(format!("{} is stopped. What it did so far stays.", w.name))
}

// ---- Sessions of our own

fn rooms() -> Result<PathBuf, String> {
    Ok(config::path().ok_or("no settings folder")?.with_file_name("work"))
}

fn room(id: &str) -> Result<PathBuf, String> {
    // It becomes part of a path.
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("no such session".into());
    }
    Ok(rooms()?.join(id))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Write it whole or not at all: others read it at any time.
fn save(room: &Path, state: &Value) -> Result<(), String> {
    let (part, file) = (room.join("state.part"), room.join("state.json"));
    crate::link::write_private(&part, &state.to_string())
        .and_then(|()| fs::rename(&part, &file))
        .map_err(|e| format!("{}: {e}", file.display()))
}

fn load(room: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(room.join("state.json")).ok()?).ok()
}

/// Whether its keeper is there: it holds this file as long as it lives.
fn is_kept(room: &Path) -> bool {
    File::open(room.join("lock")).is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Have a keeper run this command, for a new session or for one it goes on with.
fn begin(
    who: &str,
    name: &str,
    folder: &Path,
    program: &Path,
    args: &[String],
    goes_on: Option<&str>,
) -> Result<(), String> {
    let id = match goes_on {
        Some(id) => id.to_string(),
        None => {
            let mut b = [0u8; 4];
            getrandom::fill(&mut b).map_err(|e| e.to_string())?;
            b.iter().map(|b| format!("{b:02x}")).collect()
        }
    };
    let room = room(&id)?;
    fs::create_dir_all(&room).map_err(|e| format!("{}: {e}", room.display()))?;
    let _ = fs::remove_file(room.join("stop"));
    let session = load(&room).map_or(Value::Null, |s| s["session"].clone());
    let state = json!({
        "who": who, "name": name, "folder": folder, "program": program, "args": args, "session": session,
        "stand": Stand::Working.word(), "started": now(), "note": "",
    });
    save(&room, &state)?;
    let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    c.args(["work", &id]).current_dir(&room);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    config::on_its_own(&mut c);
    c.spawn().map(|_| ()).map_err(|e| format!("It did not start: {e}"))
}

fn ours() -> Vec<Worker> {
    let rooms = rooms().map(|r| folders_in(&r)).unwrap_or_default();
    rooms.iter().filter_map(|r| from_ours(r)).collect()
}

fn from_ours(room: &Path) -> Option<Worker> {
    let v = load(room)?;
    let word = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let started = v["started"].as_u64().unwrap_or_default();
    let mut stand = Stand::of(&word("stand"))?;
    // The computer was restarted, or its keeper was ended.
    if stand == Stand::Working && now().saturating_sub(started) > SOON && !is_kept(room) {
        // It may just have finished, between the two looks.
        stand = Stand::of(load(room)?["stand"].as_str()?)
            .filter(|s| *s != Stand::Working)
            .unwrap_or(Stand::Stopped);
    }
    Some(Worker {
        who: word("who"),
        name: word("name"),
        id: last_part(room),
        folder: word("folder").into(),
        stand,
        note: word("note"),
        kept: Kept::Ours,
        session: word("session"),
        started,
    })
}

/// What an AI told while it worked.
#[derive(Default, Debug, PartialEq)]
struct Told {
    session: String,
    said: String,
    wrong: String,
}

impl Told {
    /// One line of Codex's or OpenCode's own report.
    fn hear(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let word = |v: &Value| v.as_str().map(String::from);
        if let Some(s) = word(&v["thread_id"]).or_else(|| word(&v["sessionID"])) {
            self.session = s;
        }
        match v["type"].as_str() {
            Some("item.completed") if v["item"]["type"] == "agent_message" => {
                self.said = word(&v["item"]["text"]).unwrap_or_default();
            }
            Some("text") => self.said = word(&v["part"]["text"]).unwrap_or_default(),
            Some("error" | "turn.failed") => {
                let e = &v["error"];
                let ways = [&v["message"], &e["message"], &e["data"]["message"]];
                self.wrong = ways.into_iter().find_map(word).unwrap_or_else(|| "it failed".into());
            }
            _ => {}
        }
    }
}

/// `spacelaunch work ID`: run the command of this session, and keep note of it.
pub fn work(id: &str) -> Result<(), String> {
    let room = room(id)?;
    let lock = File::create(room.join("lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "it runs already")?;
    let mut state = load(&room).ok_or("no such session")?;
    let told = keep(&room, &state);
    let stopped = room.join("stop").exists();
    let (stand, note) = match told {
        _ if stopped => (Stand::Stopped, String::new()),
        Ok(t) => {
            if !t.session.is_empty() {
                state["session"] = json!(t.session);
            }
            match t.wrong.is_empty() {
                true => (Stand::Done, t.said),
                false => (Stand::Failed, t.wrong),
            }
        }
        Err(e) => (Stand::Failed, e),
    };
    (state["stand"], state["note"]) = (json!(stand.word()), json!(note));
    save(&room, &state)
}

fn keep(room: &Path, state: &Value) -> Result<Told, String> {
    let text = |k: &str| state[k].as_str().ok_or("the note on this session is broken");
    let args: Vec<String> = serde_json::from_value(state["args"].clone()).map_err(|e| e.to_string())?;
    let mut c = Command::new(text("program")?);
    c.args(args).current_dir(text("folder")?);
    c.env("NoDefaultCurrentDirectoryInExePath", "1");
    crate::orb::without_window(&mut c);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("it did not start: {e}"))?;
    let family = Family::of(&child).inspect_err(|_| drop(child.kill()))?;
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        return Err("no pipes".into());
    };
    let stop = room.join("stop");
    // It ends with this process, and until then holds the family.
    std::thread::spawn(move || {
        while !stop.exists() {
            std::thread::sleep(Duration::from_millis(500));
        }
        drop(family);
    });
    let errors = std::thread::spawn(move || {
        let lines = BufReader::new(err).split(b'\n').map_while(Result::ok);
        let last = lines.filter(|l| !l.trim_ascii().is_empty()).last();
        String::from_utf8_lossy(&last.unwrap_or_default()).into_owned()
    });
    let mut told = Told::default();
    for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
        let before = told.session.clone();
        told.hear(&String::from_utf8_lossy(&line));
        if told.session != before {
            // Known from now on, also when it is stopped.
            let mut state = state.clone();
            state["session"] = json!(told.session);
            save(room, &state)?;
        }
    }
    let ended = child.wait().map_err(|e| e.to_string())?;
    let last = errors.join().unwrap_or_default();
    if !ended.success() && told.wrong.is_empty() {
        told.wrong = match last.trim() {
            "" => format!("it ended with {ended}"),
            e => e.into(),
        };
    }
    Ok(told)
}

// ---- News

/// What changed since the last look, in words for the user.
#[derive(Default)]
pub struct Watch {
    /// How each one stood, and since when.
    seen: HashMap<String, (Stand, Instant)>,
    looked: bool,
}

impl Watch {
    pub fn news(&mut self, workers: &[Worker]) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashMap::new();
        for w in workers {
            let before = self.seen.get(&w.session_or_id()).copied();
            let since = before
                .filter(|(s, _)| *s == w.stand)
                .map_or_else(Instant::now, |(_, t)| t);
            seen.insert(w.session_or_id(), (w.stand, since));
            let worked = before.filter(|(s, _)| *s == Stand::Working).map(|(_, t)| t.elapsed());
            let word = match (w.stand, worked) {
                _ if !self.looked || before.is_some_and(|(s, _)| s == w.stand) => continue,
                (Stand::NeedsYou, _) if w.note.is_empty() => "needs you".into(),
                (Stand::NeedsYou, _) => format!("needs you: {}", w.note),
                (Stand::Failed, _) => format!("failed: {}", cut(&w.note, 160)),
                (Stand::Done, _) => "is done".into(),
                (Stand::Idle, Some(t)) if t >= LONG_WORK => "is done".into(),
                _ => continue,
            };
            out.push(format!("{} {word}", w.name));
        }
        (self.seen, self.looked) = (seen, true);
        out
    }
}

impl Worker {
    fn session_or_id(&self) -> String {
        match self.kept {
            Kept::Ours => self.id.clone(),
            _ => self.session.clone(),
        }
    }
}

/// What an AI gets to see: the first few, by need.
pub fn for_ai() -> String {
    let mut workers = all();
    workers.retain(|w| w.stand != Stand::Stopped);
    workers.truncate(LISTED);
    table(&workers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker(name: &str, stand: Stand, kept: Kept) -> Worker {
        Worker {
            who: "claude".into(),
            name: name.into(),
            id: format!("id-{name}"),
            folder: PathBuf::from(format!("/p/{name}")),
            stand,
            note: String::new(),
            kept,
            session: format!("s-{name}"),
            started: 1,
        }
    }

    /// Two projects, one of them a level deeper.
    fn projects(test: &str) -> (PathBuf, Config) {
        let root = std::env::temp_dir().join(format!("spacelaunch-crew-{test}-{}", std::process::id()));
        for p in ["money-manager/node_modules/web", "apps/web", ".hidden"] {
            fs::create_dir_all(root.join(p)).unwrap();
        }
        let settings = config::parse(&json!({ "projects": [root] }).to_string()).unwrap();
        (root, settings)
    }

    #[test]
    fn hears_orders_and_nothing_else() {
        let (root, settings) = projects("hears");
        let heard = |s: &str| heard(s, &settings);
        for list in [
            "What's running?",
            "who needs me",
            "show me my sessions",
            "Please list sessions.",
        ] {
            assert_eq!(heard(list), Some(Order::List), "{list}");
        }
        let start = |who: &str, folder: &str, task: &str, terminal| {
            Some(Order::Start {
                who: who.into(),
                folder: folder.into(),
                task: task.into(),
                terminal,
            })
        };
        assert_eq!(
            heard("start claude in money manager to fix the login test"),
            start("claude", "money manager", "fix the login test", false)
        );
        assert_eq!(
            heard("Use codex in the web project: add tests and run them"),
            start("codex", "web", "add tests and run them", false)
        );
        assert_eq!(heard("open opencode in web"), None, "that is an app to open");
        assert_eq!(heard("start opencode in web"), start("opencode", "web", "", true));
        assert_eq!(
            heard("start claude in web in a terminal and tidy up"),
            start("claude", "web", "tidy up", true)
        );
        assert_eq!(heard("stop the web session"), Some(Order::Stop("web".into())));
        assert_eq!(
            heard("open the money manager session"),
            Some(Order::Open("money manager".into()))
        );
        assert_eq!(heard("what did the web session say?"), Some(Order::Read("web".into())));
        assert_eq!(
            heard("tell the web session to add a test"),
            Some(Order::Tell {
                which: "web".into(),
                words: "add a test".into()
            })
        );
        for other in [
            "use claude to search for tides",
            "ask claude in detail to explain this",
            "use filters in web to sort",
            "stop",
            "open Settings",
            "tell Anna I am late",
            "what is this",
        ] {
            assert_eq!(heard(other), None, "{other}");
        }
        assert_eq!(super::heard("what's running", &config::parse("{}").unwrap()), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finds_projects_only_where_the_user_allows() {
        let (root, settings) = projects("finds");
        let folder = |w: &str| folder(&settings.projects, w);
        assert_eq!(folder("Money Manager").unwrap(), root.join("money-manager"));
        assert_eq!(folder("money").unwrap(), root.join("money-manager"));
        assert_eq!(
            folder("web").unwrap(),
            root.join("apps").join("web"),
            "not the one in node_modules"
        );
        assert_eq!(folder(root.join("apps").to_str().unwrap()).unwrap(), root.join("apps"));
        for no in ["hidden", "elsewhere", "", ".."] {
            assert!(folder(no).is_err(), "{no}");
        }
        assert!(
            folder(std::env::temp_dir().to_str().unwrap()).is_err(),
            "above the projects"
        );
        let out = root.join("apps").join("..").join("..");
        assert!(folder(out.to_str().unwrap()).is_err(), "out by ..");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_what_claude_lists() {
        let of = |v: Value| {
            let mut v = v;
            v["sessionId"] = json!("84d10303-f5f4-49db-90da-628a26f81c99");
            v["cwd"] = json!("/p/web");
            from_claude(&v).unwrap()
        };
        let stands = |v: Value| of(v).stand;
        assert_eq!(
            stands(json!({ "kind": "background", "state": "blocked", "pid": 1 })),
            Stand::NeedsYou
        );
        assert_eq!(
            stands(json!({ "kind": "background", "state": "blocked" })),
            Stand::Stopped
        );
        assert_eq!(
            stands(json!({ "kind": "background", "state": "done", "status": "idle", "pid": 1 })),
            Stand::Done
        );
        assert_eq!(
            stands(json!({ "kind": "interactive", "status": "busy", "pid": 1 })),
            Stand::Working
        );
        assert_eq!(
            stands(json!({ "kind": "interactive", "status": "idle", "pid": 1 })),
            Stand::Idle
        );
        let w = of(json!({ "kind": "interactive", "status": "waiting", "waitingFor": "permission prompt", "pid": 1 }));
        assert_eq!(
            (w.stand, w.note.as_str(), w.name.as_str()),
            (Stand::NeedsYou, "permission prompt", "web")
        );
        assert_eq!((w.kept, w.id.as_str()), (Kept::Window, "84d10303"));
        assert!(from_claude(&json!({ "name": "x" })).is_none());
    }

    #[test]
    fn hears_the_last_answer() {
        let talk = [
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "first" }] } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "the answer" }] } }),
            json!({ "type": "assistant", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "a helper" }] } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use" }] } }),
            json!({ "type": "user", "message": { "content": "thanks" } }),
        ];
        let talk = format!("half a line}}\n{}", talk.map(|v| v.to_string()).join("\n"));
        assert_eq!(last_answer(&talk).as_deref(), Some("the answer"));
        assert_eq!(claude_said("../../secret"), None);
    }

    #[test]
    fn understands_codex_and_opencode() {
        let hear = |lines: &[&str]| {
            let mut t = Told::default();
            lines.iter().for_each(|l| t.hear(l));
            t
        };
        let codex = hear(&[
            r#"{"type":"thread.started","thread_id":"0199"}"#,
            r#"{"type":"item.completed","item":{"id":"i1","type":"command_execution","text":"ls"}}"#,
            r#"{"type":"item.completed","item":{"id":"i2","type":"agent_message","text":"Done."}}"#,
            r#"{"type":"turn.completed","usage":{}}"#,
        ]);
        assert_eq!(
            (codex.session.as_str(), codex.said.as_str(), codex.wrong.as_str()),
            ("0199", "Done.", "")
        );
        // As OpenCode 2.4.1 printed it.
        let open = hear(&[
            r#"{"type":"step_start","timestamp":1,"sessionID":"ses_1","part":{"type":"step-start"}}"#,
            r#"{"type":"error","timestamp":2,"sessionID":"ses_1","error":{"type":"provider.transport","message":"ECONNREFUSED"}}"#,
        ]);
        assert_eq!((open.session.as_str(), open.wrong.as_str()), ("ses_1", "ECONNREFUSED"));
        assert_eq!(hear(&["not json", "{}"]), Told::default());
    }

    #[test]
    fn picks_the_session_that_is_meant() {
        let list = || {
            vec![
                worker("web", Stand::Stopped, Kept::Claude),
                worker("money-manager", Stand::Done, Kept::Ours),
                worker("web: fix the login", Stand::Working, Kept::Claude),
            ]
        };
        assert_eq!(find(list(), "money manager").unwrap().name, "money-manager");
        assert_eq!(
            find(list(), "web").unwrap().name,
            "web: fix the login",
            "the one that runs"
        );
        assert_eq!(find(list(), "id-web").unwrap().name, "web");
        assert!(find(list(), "claude").unwrap_err().starts_with("Which one"));
        assert!(find(list(), "").is_err() && find(list(), "other").is_err());
    }

    #[test]
    fn sums_up_in_a_few_words() {
        let mut list: Vec<_> = (0..5)
            .map(|i| worker(&format!("old{i}"), Stand::Done, Kept::Ours))
            .collect();
        list.push(worker("gone", Stand::Stopped, Kept::Claude));
        list.push(worker("web", Stand::NeedsYou, Kept::Claude));
        assert_eq!(sum_up(&list), "Needs you: web.\nDone: old0, old1 and 3 more.");
        assert_eq!(sum_up(&[]), "Nothing is running.");
    }

    #[test]
    fn tells_only_what_is_new() {
        let mut w = Watch::default();
        let web = |s| [worker("web", s, Kept::Claude)];
        assert!(w.news(&web(Stand::Done)).is_empty(), "nothing on the first look");
        assert!(w.news(&web(Stand::Working)).is_empty());
        assert_eq!(w.news(&web(Stand::Done)), ["web is done"]);
        assert!(w.news(&web(Stand::Done)).is_empty(), "only once");
        assert_eq!(w.news(&web(Stand::NeedsYou)), ["web needs you"]);
        // A short turn in the user's own window is no news.
        let window = |s| [worker("web", s, Kept::Window)];
        w.news(&window(Stand::Working));
        assert!(w.news(&window(Stand::Idle)).is_empty());
    }

    #[test]
    fn looks_only_when_something_changed() {
        let s = Duration::from_secs;
        let mark = |t| vec![(PathBuf::from("a"), UNIX_EPOCH + s(t))];
        assert!(!is_due(&mark(1), &mark(1), s(10)));
        assert!(is_due(&mark(1), &mark(2), s(5)) && is_due(&mark(1), &[], s(5)));
        assert!(!is_due(&mark(1), &mark(2), s(1)), "a busy one writes all the time");
        assert!(is_due(&mark(1), &mark(1), s(60)));
    }

    #[test]
    fn a_task_is_never_an_option() {
        assert!(words("--dangerously-skip-permissions").is_err() && words("  -x").is_err());
        assert_eq!(words("fix\n it ").unwrap(), "fix it");
        let codex = unseen("codex", &[], Some("0199"), "go on").unwrap().join(" ");
        assert_eq!(
            codex,
            "exec --json --skip-git-repo-check --sandbox workspace-write resume 0199 go on"
        );
        assert!(unseen("gemini", &[], None, "x").is_none());
        assert_eq!(
            with_task("opencode", &["run".into()], "tidy up"),
            ["--prompt", "tidy up"]
        );
        assert!(room("../x").is_err() && room("").is_err());
    }
}
