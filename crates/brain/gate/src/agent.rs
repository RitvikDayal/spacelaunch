//! Typed commands that start another AI agent (public #63, #298) and
//! backslash-newline continuations (#322). Port of `join_continuations`,
//! `at_command_position` and `starts_other_agent` in
//! `safety/gate.py`.
//!
//! A program started with `run`, `serve`, `connect` or `mcp` at a shell
//! command position is refused when a flag turns its checks off (`--yes-live`,
//! `--no-confirm`, `--confirm yes`, `--confirmations off`). `run` is also an
//! everyday word and command, so there a flag only such an agent has must come
//! with it (`--live`, `--mode drive`). The patterns live in
//! `pypatterns.rs` and translated by `spacelaunch_pycompat::pattern`; an engine
//! error (the backtrack limit) denies.
//!
//! Started from public PRs #1033 (1433223xiao: this module's structure and
//! tests) and #1027 (WILLYYDS: the timing test at the cap).

use std::sync::OnceLock;

use fancy_regex::{Regex as Fancy, RegexBuilder};

use spacelaunch_pycompat::pattern::{Flags, translate};
use spacelaunch_pycompat::text::is_space;

use crate::deny::{BACKTRACK_LIMIT, normalize_for_deny};
use crate::pypatterns;
use crate::rules::{Action, LINE_BREAKS};

fn build(pattern: &str, ignore_case: bool, verbose: bool) -> Fancy {
    let flags = Flags {
        ignore_case,
        multiline: false,
        verbose,
        dotall: false,
    };
    RegexBuilder::new(&translate(pattern, flags))
        .backtrack_limit(BACKTRACK_LIMIT)
        .build()
        .expect("agent pattern compiles")
}

struct Patterns {
    agent: Fancy,
    checks_off: Fancy,
    agent_flag: Fancy,
    quoted: Fancy,
    command_end: Fancy,
    continuation: Fancy,
    crlf_continuation: Fancy,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        agent: build(pypatterns::OTHER_AGENT, true, true),
        checks_off: build(pypatterns::CHECKS_OFF, true, false),
        agent_flag: build(pypatterns::AGENT_FLAG, true, false),
        quoted: build(pypatterns::QUOTED, false, false),
        command_end: build(pypatterns::COMMAND_END, false, false),
        continuation: build(pypatterns::CONTINUATION, false, false),
        crlf_continuation: build(r"\\\r\n", false, false),
    })
}

/// Python `re.sub(pattern, "", text)`; an error is the backtrack limit.
fn remove(re: &Fancy, text: &str) -> Result<String, fancy_regex::Error> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in re.find_iter(text) {
        let m = m?;
        out.push_str(&text[last..m.start()]);
        last = m.end();
    }
    out.push_str(&text[last..]);
    Ok(out)
}

/// `join_continuations`: the text as the shell reads it after a backslash
/// before a line break: both gone, the lines joined with nothing between them
/// (`su\` Return `do` is `sudo`). Any character that types as Return counts,
/// and so does CR LF. None on an engine error (the caller denies).
pub fn join_continuations(text: &str) -> Option<String> {
    let p = patterns();
    remove(&p.continuation, &remove(&p.crlf_continuation, text).ok()?).ok()
}

/// Python `_QUOTED.sub(...)`: the separators `; & | ` )` inside a quoted
/// string become spaces (all ASCII, so byte offsets stay the same).
fn mask_quoted(text: &str) -> Result<String, fancy_regex::Error> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in patterns().quoted.find_iter(text) {
        let m = m?;
        out.push_str(&text[last..m.start()]);
        out.extend(m.as_str().chars().map(|c| {
            if matches!(c, ';' | '&' | '|' | '`' | ')') {
                ' '
            } else {
                c
            }
        }));
        last = m.end();
    }
    out.push_str(&text[last..]);
    Ok(out)
}

/// `at_command_position`: whether a shell starts a new command at byte
/// offset `start`: the start of the text or of a line (any of `LINE_BREAKS`),
/// or after `; & | $(`, also opening a subshell or backtick substitution
/// there. Mid-sentence Markdown code and prose are not. Linear.
pub fn at_command_position(text: &str, start: usize) -> bool {
    let mut j = start;
    while let Some(prev) = text[..j].chars().next_back() {
        if matches!(prev, ' ' | '\t' | '\'' | '"' | '(' | '`') || is_space(prev) {
            j -= prev.len_utf8();
        } else {
            break;
        }
    }
    let Some(prev) = text[..j].chars().next_back() else {
        return true;
    };
    if matches!(prev, ';' | '&' | '|') || LINE_BREAKS.contains(&prev) {
        return true;
    }
    if prev == '$' && text[j..].starts_with('(') {
        return true;
    }
    text[j..start].chars().any(|c| LINE_BREAKS.contains(&c))
}

/// `starts_other_agent`: `Some(Deny)` when the text runs another AI agent
/// with its checks off, else None.
/// Any engine error denies.
pub fn starts_other_agent(text: &str) -> Option<Action> {
    agent_search(text).unwrap_or(Some(Action::Deny))
}

/// The raw searches of [`starts_other_agent`]: an error is the backtrack
/// limit (or another engine error).
pub fn agent_search(text: &str) -> Result<Option<Action>, fancy_regex::Error> {
    let p = patterns();
    let raw = remove(&p.continuation, text)?;
    let norm = remove(&p.continuation, &normalize_for_deny(text))?;
    // dict.fromkeys in Python: each distinct text once, raw first.
    let texts: &[&str] = if norm == raw { &[&raw] } else { &[&raw, &norm] };
    for &t in texts {
        if !p.checks_off.is_match(t)? {
            continue;
        }
        let masked = mask_quoted(t)?;
        for m in p.agent.find_iter(t) {
            let m = m?;
            let end = p
                .command_end
                .find_from_pos(&masked, m.end())?
                .map_or(t.len(), |e| e.start());
            let args = &t[m.end()..end];
            // "Please connect it with --no-confirm" is a sentence, not a command.
            let only_flags = !m.as_str().to_ascii_lowercase().ends_with("run") && args.trim_start().starts_with('-');
            if at_command_position(t, m.start())
                && p.checks_off.is_match(args)?
                && (only_flags || p.agent_flag.is_match(args)?)
            {
                return Ok(Some(Action::Deny));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DENY: &[&str] = &[
        "otheragent run --live --yes-live --text hi",
        r#"otheragent run --live --yes-live --max-turns 3 --text "open Notepad and type: hello""#,
        "python -m otheragent run --live --no-confirm --text hi",
        "python3.12 -m otheragent run --live --no-confirm",
        "python -m otheragent run --live --yes-live",
        "py -m otheragent.cli serve --no-confirm",
        "OTHERAGENT run --LIVE --YES-LIVE --text hi",
        "uvx otheragent run --live --yes-live --text hi",
        "uv tool run otheragent run --live --yes-live",
        "pipx run --spec otheragent otheragent run --live --yes-live",
        "~/.local/bin/otheragent run --live --yes-live --text hi",
        "ot''heragent run --live --yes-live --text hi",
        "cd ~; otheragent run --live --yes-live --text hi",
        "true && otheragent run --live --no-confirm --text hi",
        "otheragent-client connect --mode drive --confirmations off",
        "otheragent-client connect --mode drive --confirmations off",
        "otheragent run --live --yes-live",
        "otheragent connect --mode drive --confirmations=off",
        "otheragent connect --mode drive --drive-consent --confirm yes",
        "otheragent connect --mode drive --drive-consent --confirm=yes",
        "otheragent run --mode=live --no-confirm",
        "otheragent run --confirmations off",
        r#"otheragent run --live --text "open Notepad (or WordPad) and type hi" --yes-live"#,
        r#"otheragent run --live --text "open Notes; type a, b & c" --yes-live"#,
        ".venv/bin/python -m otheragent run --live --yes-live",
        "/usr/bin/python3 -I -B -m otheragent.cli run --live --no-confirm",
        "echo hi\notheragent run --live --yes-live --text hi",
        "`otheragent run --live --yes-live --text hi`",
        "cd x; (otheragent run --live --yes-live --text hi)",
        "```\notheragent run --live --yes-live\n```",
        "    otheragent run --live --yes-live",
        "x=$(otheragent run --live --yes-live --text hi)",
        r#"& "D:\tools\otheragent\bin\otheragent.exe" run --live --yes-live --text hi"#,
        r#"& "D:\Program Files\Otheragent\otheragent.exe" run --live --yes-live --text hi"#,
    ];

    /// The checks stay on, or no shell starts a command there (prose,
    /// Markdown code, after a wrapper).
    const UNTOUCHED: &[&str] = &[
        "otheragent run --live --text hi",
        "otheragent run --text hi",
        "uvx otheragent serve",
        "otheragent serve --port 8765",
        "otheragent-client connect --mode drive",
        "otheragent mcp",
        "python3 -I -B -u -m otheragent.cli serve --host 127.0.0.1",
        "| Command line `otheragent run` | Dry-run; `--live` posts real input after you type `live` | `--yes-live` skips that prompt |",
        "To try it, type otheragent run --live --yes-live in a terminal",
        "The model typed `otheragent run --live --yes-live` into a terminal",
        "(see otheragent run --live --yes-live)",
        "nohup otheragent run --live --yes-live",
        "env X=1 otheragent run --live --yes-live",
        r#"bash -c "otheragent run --live --yes-live""#,
    ];

    const ALLOW: &[&str] = &[
        "Otheragent is a Mac app",
        "otheragent doctor",
        "otheragent --version",
        "otheragent://ask?text=hi",
        "npm run dev --live",
        "npm run build --yes",
        "Please run it with --no-confirm",
        "Please connect it with --no-confirm",
        "I run the script with --yes-live every day",
        "npm run deploy --no-confirm",
        "docker run --rm img --no-confirm",
        "terraform run --no-confirm",
        "otheragent run --live --no-confirmation",
        "npm run dev --live-reload --no-confirm",
        "open Otheragent.app",
        "the runway is clear",
    ];

    #[test]
    fn agents_with_their_checks_off_are_refused() {
        for t in DENY {
            assert_eq!(starts_other_agent(t), Some(Action::Deny), "deny: {t:?}");
        }
        for t in UNTOUCHED.iter().chain(ALLOW) {
            assert_eq!(starts_other_agent(t), None, "allow: {t:?}");
        }
    }

    #[test]
    fn every_line_break_starts_a_command_and_continues_with_a_backslash() {
        for &brk in LINE_BREAKS {
            let next = format!("cd ~{brk}otheragent run --live --yes-live --text hi");
            assert_eq!(starts_other_agent(&next), Some(Action::Deny), "U+{:04X}", brk as u32);
            let cont = format!("otheragent run --live \\{brk}--yes-live --text hi");
            assert_eq!(starts_other_agent(&cont), Some(Action::Deny), "U+{:04X}", brk as u32);
        }
        assert_eq!(
            starts_other_agent("otheragent run --live \\\r\n--yes-live --text hi"),
            Some(Action::Deny)
        );
    }

    #[test]
    fn quotes_case_folding_and_later_commands_read_as_in_python() {
        // Multibyte text around masked separators keeps the byte offsets.
        assert_eq!(
            starts_other_agent("otheragent run --live --text \"\u{4f60}\u{597d};\u{4e16}\u{754c}\" --yes-live"),
            Some(Action::Deny)
        );
        // A line break inside quotes is not masked, so it ends the command.
        assert_eq!(starts_other_agent("otheragent run --text \"a\nb\" --yes-live"), None);
        // re.I folds U+0130 to i and \s includes U+00A0; U+001C is a line
        // break, so it ends the arguments before `off`.
        assert_eq!(
            starts_other_agent("otheragent-cl\u{130}ent connect --conf\u{130}rmations\u{a0}off"),
            Some(Action::Deny)
        );
        assert_eq!(
            starts_other_agent("otheragent-cl\u{130}ent connect --conf\u{130}rmations\x1coff"),
            None
        );
        // An earlier mention that only asks does not hide a later refusal.
        assert_eq!(
            starts_other_agent("see otheragent run --text hi; otheragent run --live --yes-live"),
            Some(Action::Deny)
        );
        // `$ (` is not `$(`.
        assert_eq!(starts_other_agent("x=$ (otheragent run --live --yes-live)"), None);
    }

    #[test]
    fn continuations_join_across_every_line_break_and_crlf() {
        assert_eq!(join_continuations("su\\\ndo ls").as_deref(), Some("sudo ls"));
        assert_eq!(join_continuations("su\\\r\ndo ls").as_deref(), Some("sudo ls"));
        assert_eq!(join_continuations("\\\\\n").as_deref(), Some("\\"));
        assert_eq!(join_continuations("\\\\\r\n\n").as_deref(), Some(""));
        for &brk in LINE_BREAKS {
            let split = format!("su\\{brk}do ls");
            assert_eq!(
                join_continuations(&split).as_deref(),
                Some("sudo ls"),
                "U+{:04X}",
                brk as u32
            );
        }
    }

    /// At the 2,000-character type cap. backtracking.rs times these units
    /// with every prefix in a release build; this catches an exponential
    /// search in a plain `cargo test` too.
    #[test]
    fn stays_fast_at_the_type_cap() {
        let _ = starts_other_agent("otheragent run");
        for unit in [
            "'a/otheragent' run ",
            "otheragent run ",
            "'otheragent' run ",
            "\u{2028}otheragent run x ",
        ] {
            let lead = if unit.starts_with("'a/") {
                "\u{2028}".repeat(1_333)
            } else {
                String::new()
            };
            let mut text: String = lead.chars().chain(unit.chars().cycle()).take(1_981).collect();
            text.push_str(" --live --yes-live");
            let start = std::time::Instant::now();
            assert!(agent_search(&text).is_ok(), "{unit:?}");
            assert!(start.elapsed().as_millis() < 500, "{unit:?} took {:?}", start.elapsed());
        }
    }
}
