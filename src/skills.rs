//! What it learned: one Markdown file per app, a section per task, in a folder
//! the user can read and edit. And the user's own notes, which it only reads.

use std::fs;
use std::path::{Path, PathBuf};

const LONGEST_RECALL: usize = 8000;
const LONGEST_STEPS: usize = 2000;
const LONGEST_FILE: u64 = 1024 * 1024;
const FOUND: usize = 5;

/// How to use a computer at all; also a skill other AI apps can load.
pub fn computer_use() -> &'static str {
    const FILE: &str = include_str!("../skills/computer-use/SKILL.md");
    FILE.splitn(3, "---").nth(2).unwrap_or(FILE).trim()
}

#[derive(Default)]
pub struct Memory {
    pub skills: Option<PathBuf>,
    pub notes: Option<PathBuf>,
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
    !name.is_empty() && (name == slug(app) || format!("-{}-", slug(title)).contains(&format!("-{name}-")))
}

impl Memory {
    /// What was learned about an app.
    pub fn recall(&self, app: &str, title: &str) -> String {
        let Some(entries) = self.skills.as_ref().and_then(|d| fs::read_dir(d).ok()) else {
            return String::new();
        };
        let mut out = String::new();
        for path in entries.flatten().map(|e| e.path()) {
            let is_note = path.extension().is_some_and(|e| e == "md");
            let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
            if is_note
                && is_about(name, app, title)
                && let Some(text) = read(&path)
            {
                out += &format!("\nWhat you learned before about {name}:\n{}\n", body(&text));
            }
        }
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
        let dir = self.skills.as_ref().ok_or("there is no folder for skills")?;
        let (app, task, steps) = (one_line(app), one_line(task), steps.trim());
        let name = slug(&app);
        if name.is_empty() || app.chars().count() > 60 || task.is_empty() || task.chars().count() > 100 {
            return Err("app and task must be short names".into());
        }
        if steps.is_empty() || steps.chars().count() > LONGEST_STEPS {
            return Err(format!("steps must be text of at most {LONGEST_STEPS} characters"));
        }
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
        let new = with_section(&old, &task, steps);
        // A crash half way must not leave half a file.
        let part = dir.join(format!("{name}.md.part"));
        fs::create_dir_all(dir)
            .and_then(|()| fs::write(&part, new))
            .and_then(|()| fs::rename(&part, &path))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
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
        fs::create_dir_all(&d).unwrap();
        d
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
        assert_eq!(m.recall("msedge", "Primed videos"), "");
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

    #[test]
    fn the_guide_has_no_front_matter() {
        assert!(computer_use().starts_with("You are SpaceLaunch"));
    }
}
