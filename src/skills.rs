//! What it learned: one Markdown file per app, a section per task, in a folder
//! the user can read and edit. And the user's own notes, which it only reads.

use std::fs;
use std::path::{Path, PathBuf};

use crate::hand::{BROWSERS, is_browser};
use crate::risk::tells_secret;
use crate::sites;

const LONGEST_RECALL: usize = 8000;
const LONGEST_STEPS: usize = 2000;
const LONGEST_FILE: u64 = 1024 * 1024;
const FOUND: usize = 5;
const SHORT: &str = "app and task must be short names";

/// How to use a computer at all; also a skill other AI apps can load.
/// `instructions` are the user's own, for every request.
pub fn computer_use(instructions: &str) -> String {
    const FILE: &str = include_str!("../skills/computer-use/SKILL.md");
    let guide = FILE.splitn(3, "---").nth(2).unwrap_or(FILE).trim();
    match instructions.trim() {
        "" => guide.into(),
        own => format!("{guide}\n\n## What the user always wants\n\n{own}"),
    }
}

#[derive(Default)]
pub struct Memory {
    pub skills: Option<PathBuf>,
    pub notes: Option<PathBuf>,
}

/// Stands before the notes on each app.
pub const ABOUT: &str = "\nWhat you learned before about ";

/// Marks notes that came with the program.
pub const READY: &str = " (came with SpaceLaunch):";

/// Skills that come with it: the names their apps go by, and the notes. For a
/// website the name is the one in `sites`.
#[rustfmt::skip]
const COME_WITH: &[(&[&str], &str)] = &[
    (&["youtube"], include_str!("../skills/apps/youtube.md")),
    (&["gmail"], include_str!("../skills/apps/gmail.md")),
    (&["netflix"], include_str!("../skills/apps/netflix.md")),
    (&["prime video"], include_str!("../skills/apps/prime-video.md")),
    (&["google docs"], include_str!("../skills/apps/google-docs.md")),
    (&["firefox", "zen", "librewolf", "waterfox", "floorp"], include_str!("../skills/apps/firefox.md")),
    (&["chrome", "msedge", "brave", "vivaldi", "opera", "thorium", "google chrome", "microsoft edge", "brave browser", "arc"], include_str!("../skills/apps/chrome.md")),
    #[cfg(target_os = "macos")]
    (&["safari"], include_str!("../skills/apps/safari.md")),
    (&BROWSERS, include_str!("../skills/apps/browser.md")),
    (&["explorer"], include_str!("../skills/apps/file-explorer.md")),
    #[cfg(target_os = "macos")]
    (&["finder"], include_str!("../skills/apps/finder.md")),
    #[cfg(target_os = "macos")]
    (&["textedit"], include_str!("../skills/apps/textedit.md")),
    (&["notepad"], include_str!("../skills/apps/notepad.md")),
    (&["winword", "microsoft word"], include_str!("../skills/apps/word.md")),
    (&["excel", "microsoft excel"], include_str!("../skills/apps/excel.md")),
    (&["powerpnt", "microsoft powerpoint"], include_str!("../skills/apps/powerpoint.md")),
    (&["code", "cursor", "visual studio code"], include_str!("../skills/apps/vs-code.md")),
    (&["slack"], include_str!("../skills/apps/slack.md")),
    (&["discord"], include_str!("../skills/apps/discord.md")),
    (&["ms-teams", "microsoft teams"], include_str!("../skills/apps/teams.md")),
    (&["zoom", "zoom.us"], include_str!("../skills/apps/zoom.md")),
    (&["spotify"], include_str!("../skills/apps/spotify.md")),
    (&["vlc"], include_str!("../skills/apps/vlc.md")),
    (&["obsidian"], include_str!("../skills/apps/obsidian.md")),
];

/// Shortcuts that are not the same on a Mac with Cmd for Ctrl: of which app, on
/// Windows, on a Mac. Empty: there is none, so the task is left out.
#[rustfmt::skip]
const ON_A_MAC: &[(&str, &str, &str)] = &[
    ("firefox", "ctrl+h", "cmd+shift+h"),
    ("firefox", "ctrl+shift+y", "cmd+j"),
    ("chrome", "ctrl+j", "cmd+shift+j"),
    ("zen", "ctrl+tab", "ctrl+tab"),
    ("zen", "ctrl+shift+tab", "ctrl+shift+tab"),
    ("zen", "alt+left", "cmd+["),
    ("zen", "alt+right", "cmd+]"),
    ("zen", "ctrl+h", "cmd+y"),
    ("zen", "f11", "ctrl+cmd+f"),
    ("zen", "ctrl+home", "cmd+up"),
    ("zen", "ctrl+end", "cmd+down"),
    ("excel", "ctrl+pagedown", "alt+right"),
    ("excel", "ctrl+pageup", "alt+left"),
    ("excel", "alt+=", "cmd+shift+t"),
    ("excel", "ctrl+shift+l", "cmd+shift+f"),
    ("excel", "ctrl+t", "ctrl+t"),
    ("excel", "ctrl+space", ""), // the system takes it
    ("excel", "ctrl+home", "ctrl+home"),
    ("excel", "ctrl+end", "ctrl+end"),
    ("powerpnt", "ctrl+m", "cmd+shift+n"),
    ("powerpnt", "f5", "cmd+shift+enter"),
    ("powerpnt", "shift+f5", "cmd+enter"),
    ("code", "ctrl+`", "ctrl+`"),
    ("code", "ctrl+shift+g", "ctrl+shift+g"),
    ("code", "ctrl+g", "ctrl+g"),
    ("code", "ctrl+pagedown", "cmd+alt+right"),
    ("code", "ctrl+pageup", "cmd+alt+left"),
    ("code", "ctrl+y", "cmd+shift+z"),
    ("slack", "alt+left", "cmd+["),
    ("zoom", "alt+a", "cmd+shift+a"),
    ("zoom", "alt+v", "cmd+shift+v"),
    ("zoom", "alt+h", "cmd+shift+h"),
    ("zoom", "alt+u", "cmd+u"),
    ("vlc", "f", "cmd+f"),
    ("vlc", "m", "cmd+alt+down"),
    ("vlc", "n", "cmd+right"),
    ("vlc", "p", "cmd+left"),
    ("vlc", "]", "cmd+="),
    ("vlc", "[", "cmd+-"),
    ("vlc", "v", ""),
    ("vlc", "alt+right", "cmd+alt+right"),
    ("vlc", "alt+left", "cmd+alt+left"),
];

/// The notes on an app with the shortcuts it has on a Mac.
fn on_a_mac(app: &str, text: &str) -> String {
    let combo = |c: &str| match ON_A_MAC.iter().find(|(a, from, _)| *a == app && *from == c) {
        Some((_, _, to)) => to.to_string(),
        None => c.replace("ctrl+", "cmd+"),
    };
    let section = |s: &str| -> Option<String> {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("press ") {
            let (before, after) = rest.split_at(i + "press ".len());
            let end = after.find([' ', '\n', '`']).unwrap_or(after.len());
            // The key ` of a shortcut, not the end of a quoted line.
            let end = if after[..end].ends_with('+') { end + 1 } else { end };
            let to = combo(&after[..end]);
            if to.is_empty() {
                return None;
            }
            out += before;
            out += &to;
            rest = &after[end..];
        }
        Some(out + rest)
    };
    text.split("\n## ")
        .filter_map(section)
        .collect::<Vec<_>>()
        .join("\n## ")
}

fn ready(app: &str, title: &str) -> String {
    let app = app.to_lowercase();
    let site = BROWSERS.contains(&app.as_str()).then(|| sites::shown(title)).flatten();
    let fits = |names: &[&str]| names.iter().any(|n| *n == app || Some(*n) == site);
    let of = COME_WITH.iter().filter(|(names, _)| fits(names));
    let notes = |names: &[&str], text: &str| match cfg!(target_os = "macos") {
        true => on_a_mac(names[0], text),
        false => text.to_string(),
    };
    of.map(|(names, text)| format!("{ABOUT}{}{READY}\n{}\n", names[0], notes(names, text).trim()))
        .collect()
}

/// "Prime Video" -> "prime-video".
fn slug(name: &str) -> String {
    let words: Vec<_> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.join("-")
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether an app goes by this name: its own, or in the title of its window,
/// because every web app is "msedge".
pub fn is_about(name: &str, app: &str, title: &str) -> bool {
    let name = slug(name);
    // Browsers and other names hold these too.
    if ["google", "x"].contains(&&*name) {
        return name == slug(app) || is_browser(app) && sites::shown(title) == Some(&*name);
    }
    !name.is_empty() && (name == slug(app) || format!("-{}-", slug(title)).contains(&format!("-{name}-")))
}

/// Held while an app's file is changed: the orb and an AI's session can do so at once.
fn lock() -> Result<fs::File, String> {
    lock_file(&match cfg!(test) {
        true => std::env::temp_dir().join("sl-test-skills.lock"),
        false => crate::config::path()
            .ok_or("no folder for the settings")?
            .with_file_name("skills.lock"),
    })
}

fn lock_file(path: &Path) -> Result<fs::File, String> {
    // The first one of all comes before there are settings.
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        // Windows locks no file that is open only to append to it.
        .and_then(|()| fs::File::options().create(true).truncate(false).write(true).open(path))
        .and_then(|f| f.lock().map(|()| f))
        .map_err(|e| format!("{}: {e}", path.display()))
}

impl Memory {
    /// What was learned about an app.
    pub fn recall(&self, app: &str, title: &str) -> String {
        let entries = self.skills.as_ref().and_then(|d| fs::read_dir(d).ok());
        let mut files: Vec<PathBuf> = entries.into_iter().flatten().flatten().map(|e| e.path()).collect();
        // A site before its browser: it knows better what "search" means there.
        files.sort_by_key(|p| p.file_stem().is_some_and(|n| slug(&n.to_string_lossy()) == slug(app)));
        let mut out = String::new();
        for path in files {
            let is_note = path.extension().is_some_and(|e| e == "md");
            let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
            if is_note
                && is_about(name, app, title)
                && let Some(text) = read(&path)
            {
                out += &format!("{ABOUT}{name}:\n{}\n", body(&text));
            }
        }
        // The user's own come first and win.
        out += &ready(app, title);
        // It comes with every request about the app, and has to stay quick to read.
        let Some((end, _)) = out.char_indices().nth(LONGEST_RECALL) else {
            return out;
        };
        // Half a task would run as if it were a whole one.
        let whole = out[..end].rfind("\n## ").unwrap_or(end);
        out.truncate(whole);
        out
    }

    /// The names of the apps with a file.
    pub fn apps(&self) -> Vec<String> {
        let files = self
            .skills
            .iter()
            .filter_map(|d| fs::read_dir(d).ok())
            .flatten()
            .flatten();
        let notes = files
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "md"));
        notes
            .filter_map(|p| Some(p.file_stem()?.to_str()?.to_string()))
            .collect()
    }

    /// Whether there are already steps for this task.
    pub fn knows(&self, app: &str, task: &str) -> bool {
        let file = self.skills.as_ref().map(|d| d.join(format!("{}.md", slug(app))));
        let text = file.and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
        heading(&text.lines().collect::<Vec<_>>(), &one_line(task)).is_some()
    }

    /// Write one task into the app's file; the rest of the file stays.
    pub fn learn(&self, app: &str, task: &str, steps: &str) -> Result<PathBuf, String> {
        let (task, steps) = (one_line(task), steps.trim());
        if task.is_empty() || task.chars().count() > 100 {
            return Err(SHORT.into());
        }
        if steps.is_empty() || steps.chars().count() > LONGEST_STEPS {
            return Err(format!("steps must be text of at most {LONGEST_STEPS} characters"));
        }
        self.edit(app, |old| with_section(old, &task, steps))
    }

    /// Keep one line that every AI gets with this app, before its tasks.
    pub fn note(&self, app: &str, note: &str) -> Result<PathBuf, String> {
        const LONGEST: usize = 200;
        // They come with every request about the app, before its tasks.
        const MOST: usize = 20;
        let note = one_line(note);
        if note.is_empty() || note.chars().count() > LONGEST {
            return Err(format!("a note for an app has at most {LONGEST} characters"));
        }
        if tells_secret(&note) {
            return Err("that looks like a key or password, and every AI would get it".into());
        }
        let line = format!("- {note}");
        let (mut full, mut late) = (false, false);
        let path = self.edit(app, |old| {
            let first = if old.starts_with("## ") {
                Some(0)
            } else {
                old.find("\n## ")
            };
            let (before, tasks) = old.split_at(first.unwrap_or(old.len()));
            // How much comes before it, up to where recall stops, less what recall adds.
            let is_late = |before: usize| before + line.chars().count() + 200 > LONGEST_RECALL;
            let mut above = 0;
            for l in before.lines() {
                if l == line {
                    late = is_late(above);
                    return old.into();
                }
                above += l.chars().count() + 1;
            }
            full = before.lines().filter(|l| l.starts_with("- ")).count() >= MOST;
            late = is_late(before.chars().count());
            if full || late {
                return old.into();
            }
            let gap = if tasks.starts_with("## ") { "\n" } else { "" };
            format!("{}\n\n{line}\n{gap}{tasks}", before.trim_end())
        })?;
        if late {
            return Err(format!(
                "nobody would read it: the text at the start of {} is too long",
                path.display()
            ));
        }
        match full {
            true => Err(format!(
                "{app} has {MOST} notes already. Take some out of {}",
                path.display()
            )),
            false => Ok(path),
        }
    }

    /// Change the file of an app, which may not be there yet.
    fn edit(&self, app: &str, change: impl FnOnce(&str) -> String) -> Result<PathBuf, String> {
        let dir = self.skills.as_ref().ok_or("there is no folder for skills")?;
        let app = one_line(app);
        let name = slug(&app);
        if name.is_empty() || app.chars().count() > 60 {
            return Err(SHORT.into());
        }
        let _one_at_a_time = lock()?;
        let path = dir.join(format!("{name}.md"));
        let old = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let title = app.replace(['"', '\\'], "");
                let date = today();
                format!(
                    "---\ntitle: \"How to use {title}\"\ndate: {date}\ntype: reference\ntags: [reference, app-skill]\n---\n\n# {app}\n\nWritten by SpaceLaunch from what worked. Edit it freely.\n"
                )
            }
            // Writing now would lose what is there.
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let new = change(&old);
        // A crash half way must not leave half a file.
        let part = dir.join(format!("{name}.md.part"));
        fs::create_dir_all(dir)
            .and_then(|()| fs::write(&part, new))
            .and_then(|()| fs::rename(&part, &path))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Take back a task that turned out wrong, when it still has just these steps.
    /// The rest of the file stays, and so does the same task in another file.
    pub fn forget(&self, app: &str, title: &str, task: &str, steps: &str) {
        let Ok(_one_at_a_time) = lock() else { return };
        for name in self.apps().iter().filter(|n| is_about(n, app, title)) {
            let Some(path) = self.skills.as_ref().map(|d| d.join(format!("{name}.md"))) else {
                return;
            };
            let Ok(text) = fs::read_to_string(&path) else { continue };
            let lines: Vec<&str> = text.lines().collect();
            let Some(from) = heading(&lines, task) else { continue };
            let next = lines[from + 1..].iter().position(|l| l.starts_with("## "));
            let end = next.map_or(lines.len(), |n| from + 1 + n);
            if lines[from + 1..end].join("\n").trim() != steps.trim() {
                continue;
            }
            let left = [&lines[..from], &lines[end..]].concat().join("\n") + "\n";
            let part = path.with_extension("md.part");
            // It stays when it cannot be written; the AI still replaces it.
            let _ = fs::write(&part, left).and_then(|()| fs::rename(&part, &path));
            return;
        }
    }

    /// The user's notes that fit the words best, with the lines that do.
    pub fn search(&self, query: &str) -> Result<String, String> {
        let dir = self
            .notes
            .as_ref()
            .ok_or("the user has not set a notes folder; ask them instead")?;
        let words: Vec<String> = slug(query)
            .split('-')
            .filter(|w| w.chars().count() > 2)
            .map(String::from)
            .collect();
        if words.is_empty() {
            return Err("query needs a word of at least three letters".into());
        }
        let mut found = Vec::new();
        visit(dir, &mut |path| {
            let Some(text) = read(path) else { return };
            let name = path.strip_prefix(dir).unwrap_or(path).display().to_string();
            let all = format!("{name}\n{text}").to_lowercase();
            let hits = words.iter().filter(|w| all.contains(*w)).count();
            if hits > 0 {
                let named = words.iter().filter(|w| name.to_lowercase().contains(*w)).count();
                found.push((hits + named, name, text));
            }
        });
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        if found.is_empty() {
            return Ok("no note has these words".into());
        }
        let mut out = String::new();
        for (_, name, text) in found.iter().take(FOUND) {
            out += &format!("## {name}\n");
            let fits = |l: &&str| words.iter().any(|w| l.to_lowercase().contains(w));
            for l in text.lines().filter(fits).take(6) {
                out += &format!("{}\n", l.trim().chars().take(300).collect::<String>());
            }
        }
        Ok(out)
    }
}

fn read(path: &Path) -> Option<String> {
    let small = fs::metadata(path).is_ok_and(|m| m.len() <= LONGEST_FILE);
    small.then(|| fs::read_to_string(path).ok()).flatten()
}

/// Every Markdown file, except in hidden folders. Links are not followed.
fn visit(dir: &Path, each: &mut impl FnMut(&Path)) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let hidden = e.file_name().to_string_lossy().starts_with('.');
        match e.file_type() {
            Ok(t) if t.is_dir() && !hidden => visit(&e.path(), each),
            Ok(t) if t.is_file() && !hidden && e.path().extension().is_some_and(|x| x == "md") => each(&e.path()),
            _ => {}
        }
    }
}

/// The text without its front matter.
fn body(text: &str) -> &str {
    let inner = text.strip_prefix("---").and_then(|t| t.split_once("\n---"));
    inner.map_or(text, |(_, rest)| rest).trim()
}

fn heading(lines: &[&str], task: &str) -> Option<usize> {
    let wanted = format!("## {task}").to_lowercase();
    lines.iter().position(|l| l.trim().to_lowercase() == wanted)
}

/// Replace the section with this heading, or add it at the end.
fn with_section(text: &str, task: &str, steps: &str) -> String {
    // A heading in the steps would split them into another section.
    let steps: Vec<_> = steps.lines().map(|l| l.trim_start_matches('#')).collect();
    let section = format!("## {task}\n\n{}\n", steps.join("\n").trim());
    let lines: Vec<&str> = text.lines().collect();
    let Some(from) = heading(&lines, task) else {
        return format!("{}\n\n{section}", text.trim_end());
    };
    let next = lines[from + 1..].iter().position(|l| l.starts_with("## "));
    let mut out = lines[..from].join("\n");
    out += &format!("\n{section}");
    if let Some(n) = next {
        out += &format!("\n{}\n", lines[from + 1 + n..].join("\n"));
    }
    out
}

/// Today in UTC, as year-month-day (Howard Hinnant's civil_from_days).
fn today() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    date(now.map_or(0, |d| d.as_secs() as i64 / 86_400))
}

fn date(days: i64) -> String {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spacelaunch-{name}-{}", std::process::id()));
        // An older run can have had the same process number.
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_note_goes_before_the_tasks_and_comes_with_the_app() {
        let dir = std::env::temp_dir().join(format!("sl-note-{}", std::process::id()));
        let m = Memory {
            skills: Some(dir.clone()),
            notes: None,
        };
        m.learn("Excel", "sort", "press \"Sort\"").unwrap();
        m.note("Excel", "always use tables").unwrap();
        let path = m.note("Excel", "## never\nmerge cells").unwrap();
        let text = m.recall("Excel", "");
        let at = |t: &str| text.find(t).unwrap_or_else(|| panic!("{t} in {text}"));
        assert!(at("- always use tables") < at("- ## never merge cells") && at("- ## never") < at("\n## sort"));
        assert!(m.note("Excel", &"x".repeat(201)).is_err());
        let key = format!("my token is ghp_{}", "a1B2".repeat(10));
        assert!(m.note("Excel", &key).is_err() && !m.recall("Excel", "").contains("ghp_"));
        for tells in ["password: hunter", "my API key is a1b2c3", "PIN = 1234"] {
            assert!(m.note("Excel", tells).is_err(), "{tells}");
        }
        assert!(!crate::risk::tells_secret("the password is asked twice; never type it"));
        let before = fs::read_to_string(&path).unwrap();
        m.note("Excel", "always use tables").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), before, "it is there already");
        fs::write(&path, "## mute\n\npress m\n").unwrap();
        m.note("Excel", "one").unwrap();
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .ends_with("- one\n\n## mute\n\npress m\n")
        );
        let kept = (0..25).filter(|i| m.note("Excel", &format!("n {i}")).is_ok()).count();
        assert_eq!(kept, 19, "more would push out the tasks");
        fs::write(&path, format!("{}\n\n## mute\n\npress m\n", "a ".repeat(4000))).unwrap();
        assert!(m.note("Excel", "one").is_err(), "it would come after what is read");
        assert!(is_about("google", "chrome", "tides - Google - Google Chrome"));
        assert!(
            !is_about("google", "chrome", "My bank - Google Chrome") && !is_about("x", "notepad", "Plan X - Notepad")
        );
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn the_lock_holds_before_there_is_a_settings_folder() {
        let d = std::env::temp_dir().join(format!("sl-lock-{}", std::process::id()));
        let path = d.join("skills.lock");
        let held = lock_file(&path).unwrap();
        let other = fs::File::options().write(true).open(&path).unwrap();
        assert!(other.try_lock().is_err());
        drop((held, other));
        fs::remove_file(&path).unwrap();
        fs::remove_dir(d).unwrap();
    }

    #[test]
    fn a_note_that_is_there_but_never_read_is_told() {
        let d = folder("late");
        let m = Memory {
            skills: Some(d.clone()),
            notes: None,
        };
        let file = d.join("excel.md");
        fs::write(&file, format!("{}\n- use tables\n", "x".repeat(8100))).unwrap();
        assert!(m.note("Excel", "use tables").is_err());
        fs::write(&file, "# Excel\n\n- use tables\n").unwrap();
        assert!(m.note("Excel", "use tables").is_ok());
        fs::remove_file(file).unwrap();
        fs::remove_dir(d).unwrap();
    }

    #[test]
    fn notes_at_the_same_time_are_all_kept() {
        let d = folder("together");
        std::thread::scope(|s| {
            for i in 0..12 {
                let skills = Some(d.clone());
                s.spawn(move || {
                    Memory { skills, notes: None }
                        .note("Excel", &format!("rule {i}"))
                        .unwrap()
                });
            }
        });
        let text = fs::read_to_string(d.join("excel.md")).unwrap();
        assert_eq!(text.matches("- rule ").count(), 12, "{text}");
        fs::remove_file(d.join("excel.md")).unwrap();
        fs::remove_dir(d).unwrap();
    }

    #[test]
    fn learns_a_task_and_keeps_the_rest_of_the_file() {
        let d = folder("learn");
        let m = Memory {
            skills: Some(d.clone()),
            notes: None,
        };
        let path = m
            .learn("Prime Video", "search for a title", "1. Press Search\n# 2. Type")
            .unwrap();
        fs::write(&path, fs::read_to_string(&path).unwrap() + "\n## my own\n\nkeep me\n").unwrap();
        m.learn("prime video", "Search for a title", "1. Press the magnifier")
            .unwrap();
        m.learn("Prime Video", "play", "Press Play").unwrap();
        assert!(m.knows("Prime Video", "PLAY") && !m.knows("Prime Video", "pause"));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("---\ntitle: \"How to use Prime Video\"\n"), "{text}");
        assert!(text.contains("magnifier") && !text.contains("Press Search"), "{text}");
        assert!(
            text.contains("## my own\n\nkeep me") && text.contains("## play"),
            "{text}"
        );
        // Every web app is the browser, so the title of the window counts too.
        assert!(m.recall("msedge", "Prime Video - Home").contains("magnifier"));
        assert!(!m.recall("msedge", "Primed videos").contains("magnifier"));
        fs::write(&path, "x".repeat(50_000)).unwrap();
        assert_eq!(m.recall("Prime Video", "").chars().count(), LONGEST_RECALL);
        fs::write(&path, format!("## a\n\npress \"A\"\n\n## b\n\n{}", "x".repeat(50_000))).unwrap();
        assert!(m.recall("Prime Video", "").ends_with("press \"A\"\n"));
        for bad in ["", "../..", "   "] {
            assert!(m.learn(bad, "t", "s").is_err(), "{bad:?}");
        }
        assert!(
            m.learn("../../evil", "t", "s").unwrap().starts_with(&d),
            "stays in its folder"
        );
    }

    #[test]
    fn finds_notes_but_not_hidden_ones() {
        let d = folder("notes");
        fs::create_dir_all(d.join(".trash")).unwrap();
        fs::create_dir_all(d.join("people")).unwrap();
        fs::write(d.join(".trash/old.md"), "Asha likes tea").unwrap();
        fs::write(d.join("people/asha.md"), "# Asha\nlikes coffee\nother").unwrap();
        fs::write(d.join("list.md"), "coffee").unwrap();
        let m = Memory {
            skills: None,
            notes: Some(d),
        };
        let out = m.search("what coffee does Asha like").unwrap();
        assert!(out.find("asha.md") < out.find("list.md"), "{out}");
        assert!(
            out.contains("likes coffee") && !out.contains("tea") && !out.contains("other"),
            "{out}"
        );
        assert!(m.search("a b").is_err());
    }

    #[test]
    fn knows_the_date() {
        assert_eq!(
            (date(0), date(19_782), date(20_810)),
            ("1970-01-01".into(), "2024-02-29".into(), "2026-12-23".into())
        );
    }

    /// Linux has no shortcuts yet, so most of these need an AI there.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn every_ready_skill_runs_without_an_ai() {
        for (names, text) in COME_WITH {
            if !cfg!(windows) && ["explorer", "notepad"].contains(&names[0]) {
                continue; // only Windows has these
            }
            let text = match cfg!(windows) {
                true => text.to_string(),
                false => on_a_mac(names[0], text),
            };
            let mut seen = std::collections::HashSet::new();
            for section in text.split("\n## ").skip(1) {
                let (heading, steps) = section.split_once('\n').unwrap();
                assert!(heading.chars().count() <= 100, "{names:?}: {heading}");
                for h in heading.split(" / ") {
                    let said = h.split('<').next().unwrap().to_string() + if h.contains('<') { "Tides" } else { "" };
                    assert!(seen.insert(said.clone()), "{names:?}: {h} is there twice");
                    let lines = crate::instant::lines_for(&said, heading, steps);
                    let lines = lines.unwrap_or_else(|| panic!("{names:?}: {said}"));
                    assert!(
                        !h.contains('<') || lines.iter().any(|l| l.contains("\"Tides\"")),
                        "{lines:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn shortcuts_are_those_of_a_mac() {
        let of = |app: &str| {
            let (names, text) = COME_WITH.iter().find(|(n, _)| n[0] == app).unwrap();
            on_a_mac(names[0], text)
        };
        let code = of("code");
        assert!(code.contains("`press cmd+shift+p`, `type`"), "{code}");
        assert!(
            code.contains("press ctrl+`\n") && code.contains("press cmd+alt+right\n"),
            "{code}"
        );
        assert!(!of("excel").contains("select column") && of("excel").contains("select row"));
        for (app, from, _) in ON_A_MAC {
            let (_, text) = COME_WITH.iter().find(|(n, _)| n[0] == *app).unwrap();
            assert!(
                text.contains(&format!("press {from}\n")) || text.trim_end().ends_with(from),
                "{app} {from}"
            );
        }
    }

    #[test]
    fn a_site_comes_before_its_browser_and_the_user_before_both() {
        let d = folder("ready");
        let m = Memory {
            skills: Some(d),
            notes: None,
        };
        let at = |t: &str, what: &str| t.find(what).unwrap_or_else(|| panic!("{what} in {t}"));
        let t = m.recall("zen", "Tides - YouTube — Zen Browser");
        assert!(at(&t, "about youtube") < at(&t, "about firefox"));
        assert!(!m.recall("notepad", "youtube").contains("about youtube"));
        m.learn("YouTube", "mute", "press \"Mute (m)\"").unwrap();
        let t = m.recall("zen", "Tides - YouTube — Zen Browser");
        assert_eq!(
            crate::instant::plan("mute", &t),
            Some(crate::instant::Plan::Lines(vec!["press \"Mute (m)\"".into()]))
        );
    }

    #[test]
    fn the_guide_has_no_front_matter() {
        assert!(computer_use(" ").starts_with("You are SpaceLaunch") && !computer_use(" ").contains("always wants"));
        assert!(computer_use("Call me Sam.").ends_with("always wants\n\nCall me Sam."));
    }
}
