//! `spacelaunch doctor`: what is missing, and how to fix it. Sends no screen,
//! no request and nothing a service charges for.

use crate::config::{self, Agent, Config, NO_AI};
use crate::hand::Consent;
use crate::orb::voice;
use crate::{agent, link, platform};

/// What was looked at, and what to do when it is not right.
type Finding = (String, Option<String>);

fn fine(what: impl Into<String>) -> Finding {
    (what.into(), None)
}

fn wrong(what: impl Into<String>, fix: impl Into<String>) -> Finding {
    (what.into(), Some(fix.into()))
}

/// The findings as lines, and whether all is fine.
fn report(all: &[Finding]) -> (String, bool) {
    let line = |(what, fix): &Finding| match fix {
        None => format!("ok       {what}\n"),
        Some(fix) => format!("MISSING  {what}\n         {fix}\n"),
    };
    let missing = all.iter().filter(|(_, fix)| fix.is_some()).count();
    let end = match missing {
        0 => "All fine.".into(),
        1 => "1 thing to fix.".into(),
        n => format!("{n} things to fix."),
    };
    (all.iter().map(line).collect::<String>() + &end, missing == 0)
}

/// `found`: whether the orb can use this app in the background, or only in a terminal.
fn app(name: &str, found: Result<bool, String>, program: &str, needs: Option<&str>, shows_only: bool) -> Finding {
    match found {
        Err(e) => wrong(
            format!("AI {name}: {e}"),
            "Install it, or open a new terminal if you just did. Or choose another AI in the settings.",
        ),
        // There is no terminal window to fall back to then.
        Ok(false) if shows_only => wrong(
            match needs {
                Some(p) => format!("AI {name}: \"Only show me\" also needs the program {p}"),
                None => format!("AI {name}: it cannot be used with \"Only show me\""),
            },
            "Install what is missing, or choose another AI or another mode in the settings.",
        ),
        Ok(_) => fine(format!("AI {name}: the program {program} is installed")),
    }
}

/// Where a hint can be pasted.
const SHELL: &str = if cfg!(windows) { " in PowerShell" } else { "" };

/// How to run this in a terminal. The installer does not put the program on the PATH.
fn command(what: &str) -> String {
    let me = std::env::current_exe().map_or("spacelaunch".into(), |p| p.display().to_string());
    in_terminal(&me, what)
}

fn in_terminal(me: &str, what: &str) -> String {
    // Between single quotes a shell leaves every other character as it is.
    match cfg!(windows) {
        // PowerShell takes the curly ones for the same.
        true => {
            let quotes = ['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'];
            let me = quotes
                .iter()
                .fold(me.to_string(), |me, q| me.replace(*q, &format!("{q}{q}")));
            format!("& '{me}' {what}")
        }
        false => format!("'{}' {what}", me.replace('\'', r"'\''")),
    }
}

fn ai(settings: &Config, name: &str) -> Finding {
    let agent = match settings.agent(name) {
        Ok((_, a)) => a,
        Err(e) => return wrong(format!("AI {name}"), e),
    };
    match agent {
        Agent::App { ref run, ref acp, .. } => {
            let found = config::assistant(name, &agent, "").map(|a| a.is_some());
            let of_the_orb = acp.first().filter(|p| config::find_program(p).is_some());
            let program = of_the_orb.or(run.first()).map_or("", String::as_str);
            let needs = acp.first().map(String::as_str);
            app(name, found, program, needs, settings.mode == Consent::Guide)
        }
        Agent::Model { model, .. } => {
            let what = format!("AI {name}: {} at {}", model.name, agent::server_of(&model.url));
            match agent::models(&model.url, model.key.as_deref()) {
                Ok(all) if all.is_empty() || all.contains(&model.name) => fine(what + " answers"),
                // Some lists leave out models that work, or name them with a tag.
                Ok(_) => fine(what + " answers, but does not list that model"),
                Err(e) => wrong(what, e),
            }
        }
    }
}

fn service(url: &str) -> Finding {
    match agent::check_url(url) {
        Ok(_) => fine("Speech: the service in the settings"),
        Err(e) => wrong(
            format!("Speech service: {e}"),
            "Change the address under \"speech\" in the settings file.",
        ),
    }
}

fn hearing(settings: &Config) -> Vec<Finding> {
    let all = voice::microphones();
    let mic = match &settings.mic {
        _ if all.is_empty() => wrong(
            "Microphone",
            "Connect one, and allow apps to use it in the system's privacy settings.",
        ),
        Some(m) if !all.iter().any(|n| n.to_lowercase().contains(&m.to_lowercase())) => wrong(
            format!("Microphone {m:?} is not connected"),
            format!("Connect it, or choose another in the settings: {}.", all.join(", ")),
        ),
        Some(m) => fine(format!("Microphone {m:?}")),
        None => fine("Microphone: the system's default"),
    };
    let local = settings.local_speech;
    let service = settings.speech.as_ref().map(|s| service(&s.url));
    let speech = service.unwrap_or_else(|| match voice::have_model(local) {
        Ok(true) => fine("Speech model on this computer"),
        Ok(false) => wrong(
            "Speech model",
            format!(
                "Hold the orb and speak while you have internet: it downloads {} MB.",
                local.megabytes()
            ),
        ),
        Err(e) => wrong("Speech model", e),
    });
    vec![mic, speech]
}

#[cfg(target_os = "macos")]
fn rights() -> Vec<Finding> {
    use platform::access::{ALL, Right};
    let look = |r: Right| match r.is_on() {
        true => fine(format!("macOS allows {}", r.name())),
        false => wrong(
            format!("macOS does not allow {}", r.name()),
            format!(
                "Turn SpaceLaunch on there: System Settings, Privacy & Security, {}. In a terminal this is about the terminal, not the app. If it is not listed, add it there with the plus.",
                r.name()
            ),
        ),
    };
    // The microphone only when it was refused: a Mac that was never asked asks by itself.
    let all = ALL.into_iter();
    all.filter(|r| !matches!(r, Right::Hear) || platform::access::mic_blocked())
        .map(look)
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn rights() -> Vec<Finding> {
    vec![match platform::apps() {
        Ok(_) => fine("It can see which apps are open"),
        Err(e) => wrong("It cannot see which apps are open", e),
    }]
}

pub fn run() -> (String, bool) {
    let mut all = vec![fine(format!("SpaceLaunch {}", env!("CARGO_PKG_VERSION")))];
    let settings = match config::load() {
        Ok(s) => s,
        Err(e) => {
            all.push(wrong(
                "Settings",
                format!("{e}. Open them{} with: {}", SHELL, command("settings")),
            ));
            return report(&all);
        }
    };
    all.push(fine("Settings"));
    let used = settings.used();
    if used.is_empty() {
        all.push(fine(format!(
            "No AI (\"default\" is {NO_AI:?}): only what needs none works"
        )));
    }
    all.extend(used.iter().map(|name| ai(&settings, name)));
    all.extend(hearing(&settings));
    all.extend(rights());
    for dir in settings.projects.iter().filter(|d| !d.is_dir()) {
        all.push(wrong(
            format!("Project folder {}", dir.display()),
            "It is gone. Change it in the settings, on the page Sessions.",
        ));
    }
    all.push(fine(match link::is_open() {
        true => "The orb is open".to_string(),
        false => format!("The orb is closed. Open it{} with: {}", SHELL, command("orb")),
    }));
    report(&all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_missing_and_how_to_fix_it() {
        let (text, ok) = report(&[fine("Settings"), wrong("Microphone", "Connect one.")]);
        assert!(!ok && text.ends_with("1 thing to fix."), "{text}");
        assert!(text.contains("ok       Settings\nMISSING  Microphone\n         Connect one.\n"));
        assert!(report(&[fine("Settings")]).1);
    }

    #[test]
    fn a_hint_can_be_pasted_into_a_terminal() {
        let hint = in_terminal("/R&D/Pat O'Brien/spacelaunch", "orb");
        let wanted = match cfg!(windows) {
            true => "& '/R&D/Pat O''Brien/spacelaunch' orb",
            false => r"'/R&D/Pat O'\''Brien/spacelaunch' orb",
        };
        assert_eq!(hint, wanted);
        let curly = in_terminal("/O\u{2019}Brien", "orb");
        assert_eq!(curly.matches('\u{2019}').count(), 1 + usize::from(cfg!(windows)));
    }

    #[test]
    fn a_program_that_is_not_there_is_named() {
        let settings = config::parse(r#"{"default":"x","agents":{"x":{"run":["no-such-program-1"]}}}"#).unwrap();
        assert_eq!(settings.used(), ["x"]);
        let (what, fix) = ai(&settings, "x");
        assert!(what.contains("no-such-program-1") && fix.is_some());
        let codex = |found, shows_only| app("codex", found, "codex", Some("codex-acp"), shows_only);
        assert!(codex(Ok(false), false).1.is_none() && codex(Ok(true), true).1.is_none());
        let (what, fix) = codex(Ok(false), true);
        assert!(what.contains("codex-acp") && fix.is_some());
        assert!(codex(Err("no".into()), true).1.is_some());
        assert!(service("https://speech.example/v1").1.is_none());
        assert!(service("http://speech.example/v1").1.is_some());
    }
}
