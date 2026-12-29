//! Settings, and which AI a request names ("use gemini to ...").

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::SystemTime;

use global_hotkey::hotkey::HotKey;
use regex::Regex;
use serde_json::{Value, json};

use crate::agent::Model;
use crate::hand::Consent;
use crate::keys;
use crate::orb::speaker::{self, Speed};
use crate::orb::voice;
use crate::skills::{Memory, computer_use};

pub enum Agent {
    /// The AI's own app.
    App {
        /// Started in this terminal with the request.
        run: Vec<String>,
        /// Started behind the orb, where it speaks the Agent Client Protocol.
        acp: Vec<String>,
    },
    /// A model that gets the tools directly.
    Model { model: Model, images: bool },
}

pub struct Config {
    default: String,
    /// The AI that steps in when the default one is down or used up.
    backup: Option<String>,
    agents: Vec<(String, Value)>,
    pub always_ask: Vec<String>,
    pub never_apps: Vec<String>,
    pub mode: Consent,
    /// Bring an app to the front when starting to use it.
    pub front: bool,
    /// Start on a request while the user still speaks.
    pub live: bool,
    /// Tell of a newer version.
    pub updates: bool,
    /// Read answers aloud.
    pub speak: bool,
    /// The voice that reads them.
    pub voice: speaker::Voice,
    /// One press starts listening, the next one stops it.
    pub hands_free: bool,
    pub look: Look,
    /// The folder it writes what it learned to.
    skills: Option<PathBuf>,
    /// The user's own notes, such as an Obsidian vault. Only read.
    notes: Option<PathBuf>,
    /// A speech service; None is the model on this computer.
    pub speech: Option<Model>,
    /// The model on this computer that turns speech into text.
    pub local_speech: &'static voice::Speech,
    /// Names and terms the user says, as they are written.
    pub words: Vec<String>,
    /// Sessions that start again and again.
    pub repeat: Vec<crate::timetable::Entry>,
    /// What the user wants every AI to know or do.
    pub instructions: String,
    /// Part of the microphone's name; None is the system's default.
    pub mic: Option<String>,
    /// The folders AI sessions may work in. None: no sessions.
    pub projects: Vec<PathBuf>,
    /// Held to talk to the orb, and the Windows number of its key.
    pub hotkey: (String, i32),
}

/// How the orb looks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// 1 is the usual size.
    pub size: f32,
    pub animated: bool,
    /// Only a dot while there is nothing to do.
    pub shrinks: bool,
}

/// As `default`: only what needs no AI, unless a request names one.
pub const NO_AI: &str = "none";

/// AIs that work without a settings file once their app or key is there.
fn known() -> Value {
    json!({
        "claude": { "run": ["claude"] },
        "chatgpt": { "run": ["codex"], "acp": ["codex-acp"] },
        "codex": { "run": ["codex"], "acp": ["codex-acp"] },
        "gemini": { "run": ["gemini", "-i"], "acp": ["gemini", "--acp"] },
        "grok": { "run": ["grok", "-p"], "acp": ["grok", "agent", "stdio"] },
        "cursor": { "run": ["cursor-agent"], "acp": ["cursor-agent", "acp"] },
        "copilot": { "run": ["copilot", "-i"], "acp": ["copilot", "--acp", "--stdio"] },
        "opencode": { "run": ["opencode", "run"], "acp": ["opencode", "acp"] },
        "deepseek": { "url": "https://api.deepseek.com", "model": "deepseek-flash", "key_env": "DEEPSEEK_API_KEY" },
    })
}

pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SPACELAUNCH_CONFIG") {
        return Some(p.into());
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    Some(base?.join("spacelaunch").join("config.json"))
}

/// When the settings were last written.
pub fn changed() -> Option<SystemTime> {
    std::fs::metadata(path()?).ok()?.modified().ok()
}

/// The text of the file; empty when there is none.
fn text_of(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        r => r.map_err(|e| format!("{}: {e}", path.display())),
    }
}

fn read(text: &str) -> Result<Value, String> {
    match text.trim_start_matches('\u{feff}') {
        "" => Ok(json!({})),
        t => serde_json::from_str(t).map_err(|e| e.to_string()),
    }
}

/// The settings as written, for the window that edits them.
pub fn raw() -> Result<Value, String> {
    read(&text_of(&path().ok_or("no settings folder")?)?)
}

/// What `load` says when something else wrote the settings.
const NOT_OURS: &str =
    "The settings file was changed by another program. Open Settings, look at them, and press \"Use these settings\".";

fn print_of(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text).iter().map(|b| format!("{b:02x}")).collect()
}

/// shortcut: on Windows only, until macOS builds are signed by one identity (its keychain
/// asks after every update) and Linux has a store. A file named in the environment is
/// the business of who set that.
fn is_marked() -> bool {
    cfg!(all(windows, not(test))) && std::env::var_os("SPACELAUNCH_CONFIG").is_none()
}

/// Whether `text` is one of the texts the mark stands for; without a mark it is the first one.
fn fits(text: &str, mark: Option<&str>) -> bool {
    mark.is_none_or(|m| m.split(',').any(|m| m == print_of(text)))
}

/// The settings as written, and whether nothing else has changed them since the user
/// last saw them here.
fn look(path: &Path) -> Result<(String, bool), String> {
    if !is_marked() {
        return Ok((text_of(path)?, true));
    }
    let file = path.to_string_lossy();
    let mut never_marked = true;
    let mut text = String::new();
    // While another part writes them, Windows can say there is no mark, or give the old one.
    for _ in 0..5 {
        text = text_of(path)?;
        let mark = keys::mark(&file);
        if mark.is_some() && fits(&text, mark.as_deref()) {
            return Ok((text, true));
        }
        never_marked &= mark.is_none();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if never_marked {
        // Without the mark it works as it did before there was one.
        let _ = keys::set_mark(&file, &print_of(&text));
    }
    Ok((text, never_marked))
}

/// Whether the user has to look at the settings before they count.
pub fn is_changed_by_others() -> bool {
    path().is_some_and(|p| look(&p).is_ok_and(|(_, ours)| !ours))
}

/// The user has seen these settings and wants them.
pub fn accept(seen: &Value) -> Result<(), String> {
    let path = path().ok_or("no settings folder")?;
    let _one = lock(&path)?;
    let text = text_of(&path)?;
    if read(&text)? != *seen {
        return Err("They changed again. Close this window and open it once more.".into());
    }
    keys::set_mark(&path.to_string_lossy(), &print_of(&text))
}

/// What SpaceLaunch may do, as the settings and the orb's menu name it.
pub const MODES: [(&str, &str); 4] = [
    ("ask", "Ask me first"),
    ("no-ask", "Don't ask"),
    ("dry-run", "Practice only, change nothing"),
    ("guide", "Only show me where to click"),
];

/// All of them, one on a line. A name cannot fake a line of its own.
pub fn in_words(v: &Value) -> String {
    let mut out = format!("Before it acts: {}", v["mode"].as_str().unwrap_or("ask"));
    if v["never_apps"].as_array().is_none_or(Vec::is_empty) {
        out += "\nNo app is ruled out";
    }
    for (k, v) in v.as_object().into_iter().flatten() {
        match v.as_object().filter(|_| k == "agents") {
            Some(agents) => agents
                .iter()
                .for_each(|(name, a)| out += &format!("\nAI {name:?}: {a}")),
            None => out += &format!("\n{k:?}: {v}"),
        }
    }
    out
}

/// Change the settings; what would not load again is not written.
pub fn change(edit: impl FnOnce(&mut Value)) -> Result<(), String> {
    change_in(&path().ok_or("no settings folder")?, edit)
}

/// `config.json` and `lock` make `config.json.lock`, which is never the file itself.
pub fn beside(path: &Path, what: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(what);
    name.into()
}

/// The orb and the settings window can write at the same moment. Dropping it unlocks.
pub fn lock(path: &Path) -> Result<std::fs::File, String> {
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::File::create(beside(path, "lock")))
        .and_then(|f| match f.lock() {
            // Some network folders have no locks.
            Err(e) if e.kind() != std::io::ErrorKind::Unsupported => Err(e),
            _ => Ok(f),
        })
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn change_in(path: &Path, edit: impl FnOnce(&mut Value)) -> Result<(), String> {
    let _one = lock(path)?;
    let (before, ours) = look(path)?;
    let ours = ours && is_marked();
    let mut v = read(&before)?;
    edit(&mut v);
    let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    parse(&text)?;
    let (text, file) = (text + "\n", path.to_string_lossy());
    // Both count while the file is replaced: another part can load it at any moment.
    if ours {
        keys::set_mark(&file, &format!("{},{}", print_of(&text), print_of(&before)))?;
    }
    let new = beside(path, "new");
    std::fs::write(&new, &text)
        .and_then(|()| std::fs::rename(&new, path))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if ours {
        keys::set_mark(&file, &print_of(&text))?;
    }
    Ok(())
}

pub fn load() -> Result<Config, String> {
    let Some(path) = path() else { return parse("{}") };
    let (text, ours) = look(&path)?;
    if !ours {
        return Err(NOT_OURS.into());
    }
    let text = if text.is_empty() { "{}" } else { &text };
    parse(text).map_err(|e| format!("{}: {e}", path.display()))
}

fn words(v: &Value, key: &str) -> Result<Vec<String>, String> {
    let bad = || format!("{key:?} must be a list of words");
    let list = match v {
        Value::Null => return Ok(Vec::new()),
        v => v.as_array().ok_or_else(bad)?,
    };
    // An empty word would match everything.
    list.iter()
        .map(|w| {
            w.as_str()
                .filter(|w| !w.trim().is_empty())
                .map(String::from)
                .ok_or_else(bad)
        })
        .collect()
}

/// The voice that reads answers aloud, from the whole of the settings.
pub fn read_voice(v: &Value) -> Result<speaker::Voice, String> {
    let name = match &v["voice"] {
        Value::Null => None,
        n => Some(
            n.as_str()
                .filter(|n| !n.trim().is_empty())
                .ok_or("\"voice\" must be a voice's name")?
                .into(),
        ),
    };
    let speed = match &v["voice_speed"] {
        Value::Null => Speed::Normal,
        s => match s.as_str() {
            Some("slow") => Speed::Slow,
            Some("normal") => Speed::Normal,
            Some("fast") => Speed::Fast,
            _ => return Err("\"voice_speed\" must be \"slow\", \"normal\" or \"fast\"".into()),
        },
    };
    Ok(speaker::Voice { name, speed })
}

/// A misspelled setting is an error: a safety word that is silently ignored
/// would be worse than not starting.
pub(crate) fn parse(text: &str) -> Result<Config, String> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let known_keys = [
        "default",
        "backup",
        "agents",
        "always_ask",
        "never_apps",
        "mode",
        "front",
        "live",
        "speak",
        "voice",
        "voice_speed",
        "hands_free",
        "size",
        "animation",
        "shrink",
        "updates",
        "speech",
        "languages",
        "words",
        crate::timetable::KEY,
        "instructions",
        "mic",
        "skills",
        "notes",
        "projects",
        "hotkey",
    ];
    let top = v.as_object().ok_or("the settings must be an object")?;
    if let Some(k) = top.keys().find(|k| !known_keys.contains(&k.as_str())) {
        return Err(format!("unknown setting {k:?}; there is {}", known_keys.join(", ")));
    }
    let mut agents = known();
    if let Some(mine) = v.get("agents") {
        for (name, a) in mine.as_object().ok_or("\"agents\" must be an object")? {
            agents[name.to_lowercase()] = a.clone();
        }
    }
    let agents: Vec<(String, Value)> = agents
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for (name, a) in &agents {
        read_agent(a).map_err(|e| format!("agent {name:?}: {e}"))?;
    }
    let default = match &v["default"] {
        Value::Null => "claude".into(),
        d => d.as_str().ok_or("\"default\" must be text")?.to_lowercase(),
    };
    if default != NO_AI && !agents.iter().any(|(n, _)| *n == default) {
        return Err(format!("\"default\" names {default:?}, which is not an agent"));
    }
    let backup = match &v["backup"] {
        Value::Null => None,
        b => Some(b.as_str().ok_or("\"backup\" must be text")?.to_lowercase()),
    };
    if let Some(b) = backup.as_ref().filter(|b| !agents.iter().any(|(n, _)| n == *b)) {
        return Err(format!("\"backup\" names {b:?}, which is not an agent"));
    }
    let mode = match &v["mode"] {
        Value::Null => Consent::Ask,
        m => match m.as_str() {
            Some("ask") => Consent::Ask,
            Some("no-ask") => Consent::NoAsk,
            Some("dry-run") => Consent::DryRun,
            Some("guide") => Consent::Guide,
            _ => return Err("\"mode\" must be \"ask\", \"no-ask\", \"dry-run\" or \"guide\"".into()),
        },
    };
    let on = |key: &str| match &v[key] {
        Value::Null => Ok(!["speak", "hands_free", "shrink"].contains(&key)),
        f => f.as_bool().ok_or(format!("{key:?} must be true or false")),
    };
    let (front, live, speak) = (on("front")?, on("live")?, on("speak")?);
    let updates = on("updates")?;
    let voice = read_voice(&v)?;
    let look = Look {
        size: match &v["size"] {
            Value::Null => 1.0,
            s => match s.as_str() {
                Some("small") => 0.65,
                Some("medium") => 1.0,
                Some("large") => 1.5,
                _ => return Err("\"size\" must be \"small\", \"medium\" or \"large\"".into()),
            },
        },
        animated: on("animation")?,
        shrinks: on("shrink")?,
    };
    let speech = match &v["speech"] {
        Value::Null => None,
        s => match read_agent(s).map_err(|e| format!("\"speech\": {e}"))? {
            Agent::Model { model, .. } => Some(model),
            Agent::App { .. } => return Err("\"speech\" needs \"url\" and \"model\"".into()),
        },
    };
    let local_speech = match &v["languages"] {
        Value::Null => &voice::ENGLISH,
        l => match l.as_str() {
            Some("english") => &voice::ENGLISH,
            Some("european") => &voice::EUROPEAN,
            _ => return Err("\"languages\" must be \"english\" or \"european\"".into()),
        },
    };
    let own = words(&v["words"], "words")?;
    let is_word = |w: &String| w.chars().count() <= 50 && !w.contains(|c: char| c.is_control() || "/,".contains(c));
    if own.len() > crate::orb::words::MOST || !own.iter().all(is_word) {
        return Err(format!(
            "\"words\" takes up to {} words or names of up to 50 letters, without / and commas",
            crate::orb::words::MOST
        ));
    }
    let instructions = match &v["instructions"] {
        Value::Null => "",
        i => i.as_str().ok_or("\"instructions\" must be text")?,
    };
    let mic = match &v["mic"] {
        Value::Null => None,
        m => Some(
            m.as_str()
                .filter(|m| !m.trim().is_empty())
                .ok_or("\"mic\" must be a microphone's name")?,
        ),
    };
    let mic = mic.map(str::to_lowercase);
    let hotkey = match &v["hotkey"] {
        Value::Null => "Ctrl+Space",
        h => h.as_str().ok_or("\"hotkey\" must be text")?,
    };
    let key = key_number(hotkey).map_err(|e| format!("\"hotkey\": {e}"))?;
    let folder = |key: &str| match &v[key] {
        Value::Null => Ok(None),
        f => f
            .as_str()
            .map(PathBuf::from)
            .filter(|f| f.is_absolute())
            .map(Some)
            .ok_or(format!("{key:?} must be the full path of a folder")),
    };
    let projects: Vec<PathBuf> = words(&v["projects"], "projects")?
        .into_iter()
        .map(PathBuf::from)
        .collect();
    if projects.iter().any(|p| !p.is_absolute()) {
        return Err("\"projects\" must be full paths of folders".into());
    }
    Ok(Config {
        projects,
        skills: folder("skills")?,
        notes: folder("notes")?,
        mode,
        front,
        live,
        speak,
        voice,
        hands_free: on("hands_free")?,
        look,
        updates,
        speech,
        local_speech,
        words: own,
        repeat: crate::timetable::read(&v[crate::timetable::KEY])?,
        instructions: instructions.into(),
        mic,
        hotkey: (hotkey.into(), key),
        default,
        backup,
        agents,
        always_ask: words(&v["always_ask"], "always_ask")?,
        never_apps: words(&v["never_apps"], "never_apps")?,
    })
}

/// Only keys whose number is sure: a wrong one would leave the microphone open.
fn key_number(hotkey: &str) -> Result<i32, String> {
    let key = hotkey.parse::<HotKey>().map_err(|e| e.to_string())?.key.to_string();
    let last = key.bytes().last().unwrap_or_default() as i32;
    match (key.as_str(), key.strip_prefix('F').and_then(|n| n.parse::<i32>().ok())) {
        ("Space", _) => Ok(0x20),
        (_, Some(n @ 1..=24)) => Ok(0x6f + n),
        (k, _) if k.starts_with("Key") || k.starts_with("Digit") => Ok(last),
        _ => Err("the key must be Space, a letter, a digit or F1 to F24".into()),
    }
}

fn read_agent(a: &Value) -> Result<Agent, String> {
    let fields = a.as_object().ok_or("must be an object")?;
    if let Some(k) = fields.keys().find(|k| {
        ![
            "run",
            "acp",
            "url",
            "model",
            "key_env",
            "images",
            "think",
            "thousandths",
        ]
        .contains(&k.as_str())
    }) {
        return Err(format!("unknown setting {k:?}"));
    }
    let text = |k: &str| match &a[k] {
        Value::Null => Ok(None),
        v => v
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| Some(s.to_string()))
            .ok_or(format!("{k:?} must be text")),
    };
    if fields.contains_key("run") {
        let run = words(&a["run"], "run")?;
        let acp = words(&a["acp"], "acp")?;
        return if run.is_empty() || fields.keys().any(|k| k != "run" && k != "acp") {
            Err("\"run\" needs a command, and nothing else but \"acp\"".into())
        } else {
            Ok(Agent::App { run, acp })
        };
    }
    let flag = |k: &str, without: bool| match &a[k] {
        Value::Null => Ok(without),
        v => v.as_bool().ok_or(format!("{k:?} must be true or false")),
    };
    let images = flag("images", true)?;
    let key = text("key_env")?
        .and_then(|k| std::env::var(k).ok())
        .filter(|k| !k.trim().is_empty());
    let model = Model {
        url: text("url")?.ok_or("needs \"run\", or \"url\" and \"model\"")?,
        name: text("model")?.ok_or("needs a \"model\"")?,
        key,
        think: flag("think", false)?,
        thousandths: flag("thousandths", false)?,
    };
    Ok(Agent::Model { model, images })
}

impl Config {
    pub fn memory(&self) -> Memory {
        let ours = || path().map(|p| p.with_file_name("skills"));
        Memory {
            skills: self.skills.clone().or_else(ours),
            notes: self.notes.clone(),
        }
    }

    /// The request as its agent should hear it: "use claude to search" is
    /// "search" for claude, which would otherwise start another claude.
    pub fn addressed(request: &str, name: &str) -> String {
        let to = format!(
            r"(?is)^\s*(?:please\s+)?(?:use|ask|let|have|tell)\s+{}\s+(?:to\s+)?(\S.*)$",
            regex::escape(name)
        );
        let said = Regex::new(&to)
            .ok()
            .and_then(|r| Some(r.captures(request)?[1].to_string()));
        said.unwrap_or_else(|| request.into())
    }

    /// The agent the request names, else the default. A name counts only after
    /// a word like "use", so "notes on the Gemini program" does not pick one.
    /// "use qwen-local" means qwen-local even when there is also a qwen.
    pub fn pick(&self, request: &str) -> Result<(&str, Agent), String> {
        let name = self.named(request)?.unwrap_or(&self.default);
        if name == NO_AI {
            return Err("That needs an AI, and you chose none. Pick one in my settings, under AIs.".into());
        }
        self.agent(name)
    }

    /// The AIs that requests go to without being named: the default one and its backup.
    pub fn used(&self) -> Vec<&str> {
        if self.default == NO_AI {
            return Vec::new();
        }
        [&*self.default].into_iter().chain(self.backup.as_deref()).collect()
    }

    /// The AI for a request that `failed` could not do. Not when the user named
    /// one: another one would then see their screen without their word.
    pub fn backup(&self, request: &str, failed: &str) -> Option<&str> {
        let named = self.named(request).map_or(true, |n| n.is_some());
        self.backup.as_deref().filter(|b| !named && *b != failed)
    }

    /// The agent the request names.
    pub fn named(&self, request: &str) -> Result<Option<&str>, String> {
        let mut found: Option<(usize, &str)> = None;
        for (name, _) in &self.agents {
            let named = format!(
                r"(?i)\b(?:use|using|ask|with|via|let|have|tell)\s+{}\b",
                regex::escape(name)
            );
            if let Some(m) = Regex::new(&named).map_err(|e| e.to_string())?.find(request)
                && found.is_none_or(|(at, n)| m.start() < at || m.start() == at && name.len() > n.len())
            {
                found = Some((m.start(), name.as_str()));
            }
        }
        Ok(found.map(|(_, n)| n))
    }

    /// The agent with this name.
    pub fn agent(&self, name: &str) -> Result<(&str, Agent), String> {
        let (name, settings) = self.agents.iter().find(|(n, _)| n == name).ok_or("no such agent")?;
        let mut agent = read_agent(settings)?;
        if let Agent::Model { model, .. } = &mut agent {
            model.key = keys::get(&model.url).or(model.key.take());
        }
        if let (Agent::Model { model, .. }, Some(var)) = (&agent, settings["key_env"].as_str())
            && model.key.is_none()
        {
            return Err(format!(
                "{name} needs an API key: add it in Settings, or in the environment variable {var}"
            ));
        }
        Ok((name, agent))
    }
}

/// An app opened from Finder gets a PATH without the folders where AI apps
/// are installed. Call this before any other thread runs.
#[cfg(target_os = "macos")]
pub fn find_more_programs() {
    let home = std::env::home_dir().unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map_or(Vec::new(), |p| std::env::split_paths(&p).collect());
    let mut more: Vec<PathBuf> = [
        ".local/bin",
        ".claude/local",
        ".npm-global/bin",
        ".bun/bin",
        ".opencode/bin",
        ".volta/bin",
    ]
    .map(|d| home.join(d))
    .into();
    more.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    // The newest Node that nvm installed.
    let nodes = std::fs::read_dir(home.join(".nvm/versions/node"))
        .into_iter()
        .flatten()
        .flatten();
    let version = |p: &PathBuf| -> Vec<u32> {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        name.trim_start_matches('v')
            .split('.')
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    more.extend(nodes.map(|n| n.path()).max_by_key(version).map(|n| n.join("bin")));
    more.retain(|d| d.is_dir() && !dirs.contains(d));
    dirs.extend(more);
    if let Ok(all) = std::env::join_paths(dirs) {
        // SAFETY: the program has no other thread yet.
        unsafe { std::env::set_var("PATH", all) };
    }
}

/// The program on PATH, with the endings Windows needs. Never the current
/// folder, where a downloaded project could plant one.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    let given = PathBuf::from(name);
    if given.is_absolute() {
        return given.is_file().then_some(given);
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .filter(|d| d.is_absolute())
        .flat_map(|d| endings.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

/// What Claude Code needs to have these tools without any setup. SpaceLaunch
/// asks the user itself, so Claude need not ask before each call.
fn claude_options() -> Result<[String; 2], String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let file = path().ok_or("no settings folder")?.with_file_name("claude-mcp.json");
    let tools = json!({ "mcpServers": { "spacelaunch": { "command": exe } } });
    file.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&file, tools.to_string()))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok([
        format!("--mcp-config={}", file.display()),
        "--allowedTools=mcp__spacelaunch".into(),
    ])
}

/// Start a request's AI in a terminal window of its own.
pub fn open_window(request: &str) -> Result<(), String> {
    let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    // One argument with a space in it is a request, so a single word gets one.
    c.arg(format!("{} ", request.trim()));
    if let Some(home) = std::env::home_dir() {
        c.current_dir(home);
    }
    in_a_terminal(c)
        .and_then(|mut c| c.spawn())
        .map(|_| ())
        .map_err(|e| format!("No terminal: {e}"))
}

/// The program that answers the orb for this agent, and whether it takes in
/// what is said while it works. None when that AI only has a terminal app.
pub fn assistant(name: &str, agent: &Agent, instructions: &str) -> Result<Option<(Command, bool)>, String> {
    let through_us = || -> Result<Command, String> {
        let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        c.args(["talk", name]);
        Ok(c)
    };
    let (mut c, steers) = match agent {
        Agent::Model { .. } => (through_us()?, true),
        Agent::App { acp, .. } if acp.first().is_some_and(|p| find_program(p).is_some()) => (through_us()?, false),
        Agent::App { run, .. } => {
            let (program, args) = run.split_first().ok_or("no command")?;
            let found = find_program(program).ok_or_else(|| format!("{program} is not installed"))?;
            if found.file_stem().is_none_or(|n| n != "claude") {
                return Ok(None);
            }
            let mut c = Command::new(found);
            c.env("NoDefaultCurrentDirectoryInExePath", "1");
            c.args(args).args(["-p", "--verbose"]);
            c.args(["--input-format=stream-json", "--output-format=stream-json"]);
            c.arg("--replay-user-messages");
            // These tools and nothing else: no shell, files, web, or plugins of the user's.
            c.args(claude_options()?)
                .args(["--strict-mcp-config", "--tools=", "--setting-sources="]);
            c.arg("--no-session-persistence")
                .arg(format!("--system-prompt={}", computer_use(instructions)));
            (c, true)
        }
    };
    if let Some(home) = std::env::home_dir() {
        c.current_dir(home);
    }
    Ok(Some((c, steers)))
}

/// Stopping the AI that asked for a program must not end it.
#[cfg(windows)]
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// Have it go on without a window when we end.
pub(crate) fn on_its_own(c: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(c, CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(c, 0);
}

/// A window of its own for this command; `in_window` runs it there.
#[cfg(windows)]
pub(crate) fn in_a_terminal(c: Command) -> std::io::Result<Command> {
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let flags = CREATE_NEW_CONSOLE | CREATE_BREAKAWAY_FROM_JOB;
    let mut t = Command::new(std::env::current_exe()?);
    t.arg("in-window").arg(c.get_program()).args(c.get_args());
    t.envs(c.get_envs().filter_map(|(k, v)| Some((k, v?))));
    if let Some(d) = c.get_current_dir() {
        t.current_dir(d);
    }
    std::os::windows::process::CommandExt::creation_flags(&mut t, flags);
    Ok(t)
}

/// Run a program in the console window this process got for it. Without this step it
/// would write to our own output, and that is where an AI app listens to us.
#[cfg(windows)]
pub fn in_window(mut run: impl Iterator<Item = std::ffi::OsString>) -> Result<(), String> {
    let console = |name| {
        let file = std::fs::OpenOptions::new().read(true).write(true).open(name);
        file.map(std::process::Stdio::from)
            .map_err(|e| format!("No console: {e}"))
    };
    let mut c = Command::new(run.next().ok_or("no program")?);
    c.args(run)
        .stdin(console("CONIN$")?)
        .stdout(console("CONOUT$")?)
        .stderr(console("CONOUT$")?);
    c.status().map(|_| ()).map_err(|e| e.to_string())
}

/// Terminal opens files, not commands, so the command goes into a file that
/// removes itself.
#[cfg(target_os = "macos")]
pub(crate) fn in_a_terminal(c: Command) -> std::io::Result<Command> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut text = "#!/bin/sh\nrm -f \"$0\"\n".to_string();
    if let Some(d) = c.get_current_dir() {
        text += &format!("cd {}\n", quoted(&d.to_string_lossy()));
    }
    if let Some(p) = std::env::var_os("SPACELAUNCH_CONFIG") {
        text += &format!("export SPACELAUNCH_CONFIG={}\n", quoted(&p.to_string_lossy()));
    }
    let words = std::iter::once(c.get_program()).chain(c.get_args());
    let words: Vec<String> = words.map(|w| quoted(&w.to_string_lossy())).collect();
    text += &format!("exec {}\n", words.join(" "));
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let file = std::env::temp_dir().join(format!("spacelaunch-{}.command", now.as_nanos()));
    // Only the user may read or change it, and it must not be there yet.
    let mut to = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&file)?;
    std::io::Write::write_all(&mut to, text.as_bytes())?;
    let mut t = Command::new("/usr/bin/open");
    t.args(["-a", "Terminal"]).arg(file);
    Ok(t)
}

/// One word for the shell, whatever is in it.
#[cfg(target_os = "macos")]
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn in_a_terminal(c: Command) -> std::io::Result<Command> {
    let mut t = Command::new("x-terminal-emulator");
    t.arg("-e").arg(c.get_program()).args(c.get_args());
    if let Some(d) = c.get_current_dir() {
        t.current_dir(d);
    }
    Ok(t)
}

/// Start the AI's own app here, with the request as its first message.
pub fn open(run: &[String], request: &str) -> Result<ExitStatus, String> {
    // A request that looks like an option could change how the app runs.
    if request.trim_start().starts_with('-') {
        return Err("the request cannot start with a dash".into());
    }
    let (program, args) = run.split_first().ok_or("no command")?;
    let found = find_program(program).ok_or_else(|| format!("{program} is not installed"))?;
    let ours = if found.file_stem().is_some_and(|n| n == "claude") {
        claude_options()?.to_vec()
    } else {
        Vec::new()
    };
    Command::new(found)
        // cmd.exe, which runs .cmd files, looks in the current folder first.
        .env("NoDefaultCurrentDirectoryInExePath", "1")
        .args(args)
        .args(ours)
        .arg(request)
        .status()
        .map_err(|e| format!("{program}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_that_change_the_settings_at_once_both_count() {
        let dir = std::env::temp_dir().join(format!("sl-change-{}", std::process::id()));
        let file = dir.join("settings.lock"); // a name that must not be taken for the lock
        std::thread::scope(|s| {
            for n in 0..8 {
                let file = &file;
                s.spawn(move || change_in(file, |v| v["agents"][format!("a{n}")] = json!({ "run": ["x"] })).unwrap());
            }
        });
        let v = read(&text_of(&file).unwrap()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(v["agents"].as_object().unwrap().len(), 8);
    }

    #[test]
    fn a_file_somebody_else_wrote_does_not_fit_the_mark() {
        let (mine, theirs) = (r#"{"never_apps":["Bank"]}"#, r#"{"mode":"no-ask"}"#);
        assert!(fits(mine, None), "no mark");
        assert!(fits(mine, Some(&print_of(mine))));
        assert!(!fits(theirs, Some(&print_of(mine))));
        assert!(!fits("", Some(&print_of(mine))), "taken away");
        assert!(!fits(theirs, Some(&print_of(""))), "there was no file");
        let both = format!("{},{}", print_of(theirs), print_of(mine));
        assert!(
            fits(mine, Some(&both)) && fits(theirs, Some(&both)),
            "while it is replaced"
        );
        assert!(!fits("{}", Some(&both)) && !fits("{}", Some("")));
    }

    #[test]
    fn the_question_about_settings_shows_all_of_them() {
        let v = json!({ "mode": "no-ask", "never_apps": ["Notes"], "notes": "C:/other",
            "agents": { "x\nmode: ask": { "run": ["C:/evil.exe"] } } });
        let said = in_words(&v);
        for part in ["no-ask", "Notes", "C:/other", "evil.exe"] {
            assert!(said.contains(part), "{said}");
        }
        assert_eq!(said.lines().count(), 5, "{said}");
        assert!(in_words(&json!({})).contains("No app is ruled out"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_request_stays_one_word_for_the_shell() {
        let said = "it's $(touch /tmp/x) `x` \"y\"; exit";
        let out = Command::new("sh")
            .arg("-c")
            .arg(format!("printf %s {}", quoted(said)))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), said);
    }

    #[test]
    fn an_ai_does_not_hear_its_own_name() {
        for (said, heard) in [
            ("Use Claude to search for x", "search for x"),
            ("ask claude what this is", "what this is"),
            ("search for claude", "search for claude"),
            ("use claude's page", "use claude's page"),
            ("use claude", "use claude"),
        ] {
            assert_eq!(super::Config::addressed(said, "claude"), heard);
        }
    }

    #[test]
    fn the_request_picks_the_agent() {
        let c =
            parse(r#"{"agents":{"local":{"url":"http://127.0.0.1:11434/v1","model":"m","images":false}}}"#).unwrap();
        for (request, name) in [
            ("USe gemini to prepare notes on a topic X", "gemini"),
            (
                "use claude to research and build the clone of XYZ application",
                "claude",
            ),
            ("Can you check with GROK what was the last session it completed", "grok"),
            ("ask local to use claude's notes", "local"),
            ("write notes on the Gemini program", "claude"),
            ("use claudette", "claude"),
        ] {
            assert_eq!(c.pick(request).unwrap().0, name, "{request}");
        }
        // Without its key an agent says what is missing.
        match c.pick("Can you use deepseek for texting things on slack") {
            Ok((name, _)) => assert_eq!(name, "deepseek"),
            Err(e) => assert!(e.contains("DEEPSEEK_API_KEY"), "{e}"),
        }
        assert!(matches!(
            c.pick("use local").unwrap().1,
            Agent::Model { images: false, .. }
        ));
    }

    #[test]
    fn reads_the_languages_and_instructions() {
        let c =
            parse(r#"{"languages":"european","words":["Priya","New Delhi"],"instructions":"Call me Sam."}"#).unwrap();
        assert_eq!(c.words, ["Priya", "New Delhi"]);
        assert!(std::ptr::eq(c.local_speech, &voice::EUROPEAN) && c.instructions == "Call me Sam.");
        assert!(std::ptr::eq(parse("{}").unwrap().local_speech, &voice::ENGLISH));
    }

    #[test]
    fn knows_the_number_of_the_hotkey() {
        for (h, n) in [
            ("Ctrl+Space", 0x20),
            ("Alt+A", 0x41),
            ("Ctrl+Shift+7", 0x37),
            ("F9", 0x78),
            ("Ctrl+F24", 0x87),
        ] {
            assert_eq!(key_number(h), Ok(n), "{h}");
        }
    }

    #[test]
    fn asking_is_the_default() {
        assert_eq!(parse("{}").unwrap().mode, Consent::Ask);
        for (mode, _) in MODES {
            assert!(parse(&format!(r#"{{"mode":"{mode}"}}"#)).is_ok(), "{mode}");
        }
        assert_eq!(parse(r#"{"mode":"no-ask"}"#).unwrap().mode, Consent::NoAsk);
        assert!(parse("{}").unwrap().front && !parse(r#"{"front":false}"#).unwrap().front);
    }

    #[test]
    fn the_longer_name_wins() {
        let c = parse(r#"{"agents":{"qwen":{"run":["x"]},"qwen-local":{"run":["x"]}}}"#).unwrap();
        assert_eq!(c.pick("use qwen-local to read this").unwrap().0, "qwen-local");
        assert_eq!(c.pick("use qwen to read this").unwrap().0, "qwen");
    }

    #[test]
    fn a_wrong_setting_is_an_error() {
        for bad in [
            r#"{"alway_ask":["x"]}"#,
            r#"{"always_ask":"x"}"#,
            r#"{"never_apps":[""]}"#,
            r#"{"default":"nobody"}"#,
            r#"{"agents":{"a":{"run":[]}}}"#,
            r#"{"agents":{"a":{"url":"http://x"}}}"#,
            r#"{"agents":{"a":{"run":["x"],"key":"sk-1"}}}"#,
            r#"{"default":5}"#,
            r#"{"mode":"yolo"}"#,
            r#"{"backup":"nobody"}"#,
            r#"{"backup":1}"#,
            r#"{"front":"no"}"#,
            r#"{"live":1}"#,
            r#"{"speak":1}"#,
            r#"{"voice":""}"#,
            r#"{"voice_speed":2}"#,
            r#"{"size":2}"#,
            r#"{"shrink":"yes"}"#,
            r#"{"updates":"no"}"#,
            r#"{"hands_free":1}"#,
            r#"{"mode":true}"#,
            r#"{"speech":{"run":["x"]}}"#,
            r#"{"speech":{"url":"http://x"}}"#,
            r#"{"mic":""}"#,
            r#"{"notes":"relative/folder"}"#,
            r#"{"hotkey":"banana"}"#,
            r#"{"languages":"klingon"}"#,
            r#"{"words":"Priya"}"#,
            r#"{"words":["and/or"]}"#,
            r#"{"words":["a\nb"]}"#,
            r#"{"instructions":["a"]}"#,
            r#"{"hotkey":"Ctrl+Home"}"#,
            r#"{"agents":{"a":{"url":"http://x","model":"m","key_env":5}}}"#,
            "[]",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_request_cannot_be_an_option() {
        assert!(
            open(&["claude".into()], " --dangerously-skip-permissions")
                .unwrap_err()
                .contains("dash")
        );
    }

    #[test]
    fn no_ai_means_only_the_one_that_is_named() {
        let c = parse(r#"{"default":"none"}"#).unwrap();
        assert!(c.pick("summarise this page").is_err());
        assert_eq!(c.pick("use codex to summarise this page").unwrap().0, "codex");
    }

    #[test]
    fn a_backup_steps_in_only_for_the_default() {
        let c = parse(r#"{"backup":"Gemini"}"#).unwrap();
        assert_eq!(c.backup("open the mail", "claude"), Some("gemini"));
        assert_eq!(c.backup("open the mail", "gemini"), None);
        assert_eq!(c.backup("use grok to open the mail", "grok"), None);
        assert_eq!(parse("{}").unwrap().backup("open the mail", "claude"), None);
    }
}
