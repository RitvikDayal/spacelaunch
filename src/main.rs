use std::io::IsTerminal;
use std::process::exit;

use spacelaunch::agent::{self, Model};
use spacelaunch::config::{self, Agent};
use spacelaunch::hand::Consent;
use spacelaunch::mcp::Session;
use spacelaunch::{acp, crew, doctor, instant, live, mcp, orb, platform, risk, settings as window};

const USAGE: &str = "usage:
  spacelaunch \"use gemini to prepare notes on X\"        start the AI you name with your request
  spacelaunch orb                                        the orb: hold it and say what you want
  spacelaunch sessions [ORDER]                           AI sessions on this computer; an order is
                                                         such as \"start claude in web to fix the tests\"
  spacelaunch doctor                                     what is missing, and how to fix it
  spacelaunch settings                                   AIs and their keys, voice, permissions
  spacelaunch [--text]                                   tools for an AI app (MCP over stdio);
                                                         in a terminal or by double click: the orb
  spacelaunch run --model NAME [--url URL] [--text] TASK  use a model directly

--url   the model server's chat API; default http://127.0.0.1:11434/v1 (Ollama).
        llama.cpp: http://127.0.0.1:8080/v1
--text  no screenshots, for models that only read text
--no-ask   do not ask before sharing an app or before risky actions. Be careful
--dry-run  look and say what it would do, but send nothing to the app
run reads an API key, when the server needs one, from SPACELAUNCH_API_KEY.
Settings: see the README.";

fn usage() -> ! {
    eprintln!("{USAGE}");
    exit(2)
}

fn or_fail<T>(r: Result<T, String>) -> T {
    r.unwrap_or_else(|e| {
        eprintln!("spacelaunch: {e}");
        exit(1)
    })
}

/// The process that started this one.
fn parent() -> Option<u32> {
    #[cfg(unix)]
    return Some(std::os::unix::process::parent_id());
    #[cfg(not(unix))]
    None
}

fn main() {
    #[cfg(target_os = "macos")]
    {
        config::find_more_programs();
        // For the first run, which waits until the user turns these on.
        if std::env::args().skip(1).eq(["access"]) {
            return println!("{}", platform::access::report());
        }
    }
    // Opens even when the settings are wrong, because it says what is.
    if std::env::args().nth(1).is_some_and(|a| a == "settings") {
        return or_fail(window::run(std::env::args().nth(2).as_deref()));
    }
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|a| a == "in-window") {
        return or_fail(config::in_window(std::env::args_os().skip(2)));
    }
    if std::env::args().skip(1).eq(["doctor"]) {
        or_fail(platform::init());
        let (report, fine) = doctor::run();
        println!("{report}");
        exit(if fine { 0 } else { 1 });
    }
    // SpaceLaunch.app was opened: macOS itself starts it, and an AI app never does that.
    let is_app = cfg!(target_os = "macos") && std::env::args().len() == 1 && parent() == Some(1);
    // An orb that does not start would leave nobody to say why.
    let is_orb = std::env::args().skip(1).eq(["orb"]);
    if (is_app || is_orb) && config::load().is_err() {
        return or_fail(window::run(None));
    }
    let settings = or_fail(config::load());
    risk::always_ask(&settings.always_ask);
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut flag = |name: &str| {
        let before = args.len();
        args.retain(|a| a != name);
        args.len() < before
    };
    let (no_ask, dry_run) = (flag("--no-ask"), flag("--dry-run"));
    let consent = match (no_ask, dry_run) {
        (true, true) => usage(),
        // Whoever chose that wants no exception.
        _ if settings.mode == Consent::Guide => Consent::Guide,
        (true, false) => Consent::NoAsk,
        (false, true) => Consent::DryRun,
        (false, false) => settings.mode,
    };
    let mut session = Session::new(settings.never_apps.clone(), consent, settings.memory());
    session.follow_settings(match (no_ask, dry_run) {
        (true, _) => Some(Consent::NoAsk),
        (_, true) => Some(Consent::DryRun),
        _ => None,
    });
    session.front = settings.front;
    session.sessions = !settings.projects.is_empty();
    session.by_orb = std::env::var_os(orb::BY_ORB).is_some();
    spacelaunch::link::BY_ORB.store(session.by_orb, std::sync::atomic::Ordering::Relaxed);
    // Not for what is started from here.
    // SAFETY: there is no other thread yet.
    unsafe { std::env::remove_var(orb::BY_ORB) };
    let answer = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        // A double click, or a person in a terminal: an AI app talks through a pipe.
        [] if is_app || !no_ask && !dry_run && std::io::stdin().is_terminal() => return or_fail(orb::run(&settings)),
        [] | ["--text"] => {
            or_fail(platform::init());
            let (input, output) = (std::io::stdin().lock(), std::io::stdout().lock());
            return or_fail(mcp::serve(input, output, args.is_empty(), session).map_err(|e| e.to_string()));
        }
        ["orb"] if no_ask || dry_run => or_fail(Err("the orb takes \"mode\" from the settings".into())),
        ["orb"] => return or_fail(orb::run(&settings)),
        // The orb starts these two: for what needs no AI, and for a model that has no program of its own.
        ["instant"] => {
            or_fail(platform::init());
            let (input, output) = (std::io::stdin().lock(), std::io::stdout().lock());
            return or_fail(instant::serve(input, output, session.direct()));
        }
        ["sessions"] if settings.projects.is_empty() => or_fail(Err(crew::OFF.into())),
        ["sessions"] => return println!("{}", crew::table(&crew::all())),
        ["sessions", order] => match crew::heard(order, &settings) {
            Some(crew::Order::After(..) | crew::Order::In(..) | crew::Order::Every(..) | crew::Order::Forget | crew::Order::ForgetEvery) => Err("only the orb can wait. Tell it there".into()),
            Some(order) => match crew::look_up(&order, &settings, false) {
                Ok(Some(deed)) => deed.act(&settings, consent, &|| true),
                Ok(None) => Err("No session is called that.".into()),
                Err(e) => Err(e),
            },
            None => Err("not an order I know. Try \"what's running\", \"start claude in PROJECT to TASK\", \"tell the NAME session to TASK\", or open, stop or read the NAME session. The folders are on the page Sessions of the settings".into()),
        },
        // Keeps one session of an AI that has no list of its own.
        ["work", id] => return or_fail(crew::work(id)),
        ["talk", name] => {
            let (_, chosen) = or_fail(settings.agent(name));
            let output = std::io::stdout().lock();
            let (model, images) = match chosen {
                Agent::App { acp, .. } => {
                    let input = std::io::stdin().lock();
                    return or_fail(acp::talk(input, output, name, &acp, &settings.instructions));
                }
                Agent::Model { model, images } => (model, images),
            };
            or_fail(platform::init());
            return or_fail(agent::talk(
                std::io::BufReader::new(std::io::stdin()),
                output,
                images,
                &model,
                &settings.instructions,
                session,
            ));
        }
        // The orb starts it too, and ends it with a line.
        ["live", name] => {
            or_fail(platform::init());
            let stopped = || _ = std::io::stdin().read_line(&mut String::new());
            // The orb reads why it ended here.
            return live::run(name, session, settings.never_apps.clone(), stopped).unwrap_or_else(|e| println!("{e}"));
        }
        ["run", ref rest @ ..] => {
            let (mut images, mut name, mut task) = (true, None, None);
            let mut url = "http://127.0.0.1:11434/v1";
            let mut rest = rest.iter();
            while let Some(a) = rest.next() {
                match *a {
                    "--text" => images = false,
                    "--model" => name = rest.next(),
                    "--url" => url = rest.next().unwrap_or_else(|| usage()),
                    a if task.is_none() && !a.starts_with("--") => task = Some(a),
                    _ => usage(),
                }
            }
            let (Some(name), Some(task)) = (name, task) else {
                usage()
            };
            let key = std::env::var("SPACELAUNCH_API_KEY")
                .ok()
                .filter(|k| !k.trim().is_empty());
            or_fail(platform::init());
            agent::start(
                task,
                images,
                &Model {
                    url: url.into(),
                    name: name.to_string(),
                    key,
                    think: false,
                    thousandths: false,
                },
                session,
            )
        }
        [request] if request.contains(' ') => {
            let (name, chosen) = or_fail(settings.pick(request));
            eprintln!("starting {name}");
            match chosen {
                Agent::App { .. } if no_ask || dry_run => {
                    eprintln!("spacelaunch: {name} starts SpaceLaunch itself, so set \"mode\" in the settings instead");
                    exit(2)
                }
                Agent::App { .. } if consent == Consent::Guide => {
                    eprintln!("spacelaunch: {name} can do more than show, and the settings say \"mode\": \"guide\". Change that first");
                    exit(2)
                }
                Agent::App { run, .. } => exit(or_fail(config::open(&run, request)).code().unwrap_or(1)),
                Agent::Model { model, images } => {
                    or_fail(platform::init());
                    agent::start(request, images, &model, session)
                }
            }
        }
        _ => usage(),
    };
    println!("{}", or_fail(answer));
}
