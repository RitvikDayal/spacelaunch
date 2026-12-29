//! The orb: hold it and talk. It starts the AI a request names, shows what is
//! going on, asks for a yes, and lends its cursor to the work.

mod brain;
mod converse;
mod desk;
pub use desk::escape_down;

/// Set for the AI behind the orb: Esc twice ends that one as a whole.
pub const BY_ORB: &str = "SPACELAUNCH_BY_ORB";
mod english;
mod guide;
pub mod kokoro;
mod list;
pub(crate) mod live;
pub mod paint;
mod pointed;
pub mod speaker;
pub mod voice;
pub mod words;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, Button, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Key, Pos2, Rect,
    Sense, TextEdit, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::agent::Model;
use crate::config::{self, Agent, Config};
use crate::crew;
use crate::diary::{self, What};
use crate::hand::{Consent, is_browser};
use crate::instant::{self, Overheard, PEEK, Plan};
use crate::keys;
use crate::limits;
use crate::link::{self, News, State};
use crate::live::{KINDS, Kind};
use crate::phone;
use crate::platform::{self, ASK_SECONDS};
use crate::practice::{Doing, NOT_KEPT, Practice};
use crate::sites;
use crate::timetable;
use crate::until;
use crate::updates::{self, Way};
use brain::{Answer, Brain, Said};
use guide::{Go, Guide, Step};
use paint::{Liquid, Mood, NOWHERE, Pose};
use voice::{Heard, Voice};

const SIZE: Vec2 = vec2(430.0, 585.0);
/// From the orb's middle to the window's bottom, or to its top when the orb is high on the screen.
const EDGE: f32 = 150.0;
const TEXT_WIDTH: f32 = 380.0;
/// More text than this does not fit above the orb with its buttons.
const TALLEST: f32 = 240.0;
/// How long clicks go through the orb for a step under it.
const LET_BY: Duration = Duration::from_secs(1);
const TITLE: &str = "SpaceLaunch";
const CURSOR_TITLE: &str = "SpaceLaunch cursor";
const MARKS_TITLE: &str = "SpaceLaunch marks";
const CURSOR_SIZE: f32 = 150.0;
/// How long it points at something when nobody clicks.
const POINTS: Duration = Duration::from_secs(20);
/// Pressed longer than this, the orb listens; shorter is a click.
const HOLD: Duration = Duration::from_millis(180);
/// A click that was already on its way when a question appeared must not answer it.
const TOO_SOON: Duration = Duration::from_millis(500);
/// An AI that does nothing for so long gets a word about how to stop it.
const LONG_WAIT: Duration = Duration::from_secs(20);
/// An AI in its own window does not say when it is done.
const QUIET: Duration = Duration::from_secs(25);
const LONGEST_ANSWER: usize = 400;
/// How many things done without the AI it is told of.
const KEPT: usize = 10;
/// The take that only tries the microphone.
const TRY: u64 = u64::MAX;
/// Takes above this one hear requests until they are ended.
const OPEN: u64 = 1 << 63;
/// The orb's radius at the usual size, and as a dot.
const ROUND: (f32, f32) = (36.0, 9.0);
/// Screen units per point of the window library. macOS counts the screen in
/// points too, whatever the sharpness of each display.
fn scale(ctx: &Context) -> f32 {
    if cfg!(target_os = "macos") {
        1.0
    } else {
        ctx.pixels_per_point()
    }
}

/// The name of the font for titles.
const STRONG: &str = "strong";
/// How many requests can wait.
const MOST_WAITING: usize = 5;
/// A service that did not answer is taken to be away for this long, until it does.
const STILL_AWAY: Duration = Duration::from_secs(120);
const NO_ANSWER: &str = "Your AI does not answer.";
const STILL_WORKING: &str = "Still working. Press Esc twice to stop it.";
const CONTROLS: &str =
    "Controls in the app in front right now, for `act` by name; no `attach` or `look` is needed for these:";

/// A value that follows its goal like a weight on a spring.
#[derive(Clone, Copy)]
struct Spring {
    at: Vec2,
    speed: Vec2,
}

impl Spring {
    fn at(at: Vec2) -> Spring {
        Spring { at, speed: Vec2::ZERO }
    }

    fn step(&mut self, goal: Vec2, pull: f32, drag: f32, dt: f32) {
        for _ in 0..4 {
            let dt = dt / 4.0;
            self.speed += ((goal - self.at) * pull - self.speed * drag) * dt;
            self.at += self.speed * dt;
        }
    }
}

/// Whether a press on the orb moves it. After a short pause it listens already, so
/// for a moment a clear move still counts; later the user speaks and the hand drifts.
fn is_drag(moved: f32, held: Duration, listens: bool) -> bool {
    if listens {
        moved > 16.0 && held < Duration::from_secs(1)
    } else {
        moved > 6.0
    }
}

/// Orders to other sessions that are being looked up or done.
#[derive(Default)]
struct Orders {
    open: usize,
    /// How often the user stopped everything.
    stops: Arc<AtomicU64>,
}

impl Orders {
    fn begin(&mut self) -> u64 {
        self.open += 1;
        self.stops.load(Ordering::SeqCst)
    }

    /// One came back. False: the user stopped it meanwhile, so nothing may come of it.
    fn end(&mut self, begun: u64) -> bool {
        let counts = self.counts(begun);
        self.open -= usize::from(counts);
        counts
    }

    fn counts(&self, begun: u64) -> bool {
        begun == self.stops.load(Ordering::SeqCst)
    }

    fn stop(&mut self) {
        self.open = 0;
        self.stops.fetch_add(1, Ordering::SeqCst);
    }
}

/// The mouse button on the orb.
#[derive(Default)]
struct Press {
    since: Option<Instant>,
    /// It did its part; it starts nothing more until the button is up.
    used: bool,
    /// What it turned hands-free to; a drag takes only that back.
    flipped_to: Option<Option<u64>>,
}

impl Press {
    fn begin(&mut self) {
        (self.since, self.flipped_to) = (Some(Instant::now()), None);
    }

    /// Something else happened meanwhile, which a drag must not take back.
    fn is_used(&mut self) {
        (self.used, self.flipped_to) = (true, None);
    }

    /// Whether it is long enough to listen now.
    fn listens(&self, held: Duration) -> bool {
        held > HOLD && !self.used
    }
}

/// One spoken request at a time, from the press to its words.
#[derive(Default)]
struct Talk {
    /// The microphone is on.
    on: bool,
    /// The words are still being worked out.
    reading: bool,
    /// What an older take still brings is dropped.
    take: u64,
}

impl Talk {
    fn start(&mut self) -> Option<u64> {
        if self.on || self.reading {
            return None;
        }
        self.on = true;
        self.take += 1;
        Some(self.take)
    }

    /// True when the microphone was on.
    fn end(&mut self) -> bool {
        self.reading |= self.on;
        std::mem::take(&mut self.on)
    }

    /// Forget this take. True when the microphone was on.
    fn stop(&mut self) -> bool {
        self.take += 1;
        self.reading = false;
        std::mem::take(&mut self.on)
    }

    /// The words are there, or why not. False when nobody waits for them any more.
    fn finish(&mut self, take: u64) -> bool {
        let ours = take == self.take && (self.on || self.reading);
        if ours {
            (self.on, self.reading) = (false, false);
        }
        ours
    }
}

/// A request of which some commands are done before its end.
#[derive(Default)]
struct Early {
    waiting: VecDeque<String>,
    /// The command that is being done is one of these.
    running: bool,
    /// Those that turned out to need an AI, in front of the rest.
    left: Vec<String>,
    /// They begin something for later, so what follows is not for now.
    later: bool,
    /// The AI is already at it.
    live: bool,
    /// What followed the commands, once the user let go.
    rest: Option<String>,
}

impl Early {
    /// All was said, or a command runs: another request would mix with it.
    fn is_open(&self) -> bool {
        self.running || self.rest.is_some()
    }

    /// Whether this part has to wait until all is said.
    fn holds(&mut self, said: &str) -> bool {
        let start = said.to_lowercase().replace(',', " ");
        let mut words = start.split_whitespace().skip_while(|w| *w == "and");
        let adds = words.next() == Some("then");
        // "Tell me when this is done" is whole: what follows is another request.
        let repeats = cfg!(windows) && timetable::heard(&instant::plain(said)).is_some();
        let mails = crate::sites::may_begin_mail(said);
        let notes = instant::may_begin_note(said);
        let begins = repeats || mails || notes || crew::is_open(said) || until::is_open(said);
        self.later = begins || (adds || self.later) && !self.left.is_empty();
        let holds = self.later
            || diary::is_asked(said)
            || limits::is_asked(said)
            || crew::may_begin(said)
            || until::may_begin(said);
        if holds {
            self.left.push(said.into());
        }
        holds
    }

    /// What is left for the AI, once all commands are done and all is said.
    fn end(&mut self) -> Option<String> {
        if self.running || !self.waiting.is_empty() {
            return None;
        }
        let rest = self.rest.take()?;
        self.left.push(rest);
        Some(std::mem::take(&mut self.left).join(" ").trim().to_string())
    }
}

struct Question {
    reply: Sender<bool>,
    text: String,
    /// The orb's own AI asks, not another app's.
    ours: bool,
    /// When it came up on the orb.
    since: Instant,
    /// When it was sent; the other side stops waiting ASK_SECONDS later.
    sent: Instant,
}

/// What the user said, and what they were looking at.
struct Request {
    said: String,
    app: Option<String>,
    learned: String,
}

/// Whether the steps for this are known, and do not depend on what was done before.
fn runs_alone(r: &Request) -> bool {
    let plan = instant::plan(&r.said, &r.learned);
    r.app.is_some() && plan.is_some_and(|p| !matches!(p, Plan::Again(_) | Plan::Undo(_) | Plan::Type(_)))
}

/// About a newer version of SpaceLaunch.
enum Update {
    /// There is one, or what became of the last one.
    Newer(String),
    Said(String),
    /// So many bytes of the installer came.
    Got(u64),
    Ready(Result<PathBuf, String>),
}

struct Download {
    from: Receiver<Update>,
    bytes: u64,
    /// It is there since then, and the user reads that the orb goes away.
    ready: Option<(PathBuf, Instant)>,
}

/// What another program did so short a time ago can go on.
const JUST: Duration = Duration::from_secs(15);

/// From the other AI sessions on this computer. The number says which stop it came after.
enum Crew {
    /// True for a task of a list.
    Answer(u64, Result<String, String>, bool),
    /// It was about something else. True when its turn had come, so nothing goes before it.
    Not(u64, Next, bool),
    News(String),
    /// What a request waited for happened: the news and the request.
    Then(String, Next),
    /// It is time for a task in an app.
    Due(timetable::Entry),
}

/// A request that waits for the one before it.
#[derive(Clone)]
struct Next {
    said: String,
    /// The window it was said in.
    front: Option<isize>,
    /// It was said when the AI did not answer, with nothing else waiting: it
    /// is not about what the AI was asked before it.
    knew: bool,
    shown: Vec<pointed::Spot>,
    /// Not looked at yet whether it is for the other sessions, and whether a
    /// video can have said it.
    order: Option<bool>,
    /// Which one it is of a list, and how many there are. It goes on where the one before ended.
    of: Option<(usize, usize)>,
}

impl Next {
    fn new(said: String, front: Option<isize>) -> Next {
        Next {
            said,
            front,
            knew: false,
            shown: Vec::new(),
            order: None,
            of: None,
        }
    }
}

struct Orb {
    liquid: Liquid,
    mood: Mood,
    calm: bool,
    state: State,
    text: String,
    since: Instant,
    /// The last whole answer, for the menu's Copy.
    answer: String,
    news: Receiver<News>,
    questions: VecDeque<Question>,
    voice: Voice,
    speaker: speaker::Speaker,
    converse: converse::Converse,
    /// It is on, or ending.
    live: Option<live::Running>,
    /// What to tell the AI about an answer that the user cut off.
    cut: String,
    talk: Talk,
    /// The number of the shortcut's key.
    key: i32,
    /// Talking by the shortcut, not by the mouse.
    by_key: bool,
    typing: Option<String>,
    ctx: Context,
    brain: Option<Brain>,
    /// When the settings the running parts started with were written.
    settled: Option<SystemTime>,
    /// Does what needs no AI.
    quick: Option<Brain>,
    /// What it is doing, for the AI in case it cannot.
    given: Option<Request>,
    /// What repeats and waits for a free moment, and the day it is for.
    due: VecDeque<(timetable::Entry, String)>,
    /// Set while it does something that repeats.
    every: Option<timetable::Times>,
    /// The app whose controls are being read while the user speaks.
    peeking: Option<String>,
    /// That app and its controls.
    peeked: Option<(String, String)>,
    pointed: pointed::Pointed,
    /// What the pointer rested on for the request at hand.
    shown: Vec<pointed::Spot>,
    /// Commands from a request that is still being spoken.
    early: Early,
    /// What it did that the AI has not heard of.
    unheard: Vec<String>,
    /// What the AI was asked, until it has done something in an app: another AI could still take over.
    untouched: Option<(String, Option<isize>)>,
    /// A request the AI could not be reached for, given up for one that needs none.
    given_up: Option<String>,
    /// The AI that was let go because its service did not answer, and when.
    left: Option<(String, Instant)>,
    /// What the AI is at, to learn from.
    doing: Option<Doing>,
    practice: Practice,
    /// The app and the text of the last change, so "undo" means that. No text for a drawing.
    changed: Option<(String, String)>,
    /// The question that is being answered by voice, by when it was sent.
    answering: Option<Instant>,
    /// How many were started.
    brains: u64,
    answers: (Sender<Answer>, Receiver<Answer>),
    /// What orders to sessions came to, and what sessions have to say.
    crew: (Sender<Crew>, Receiver<Crew>),
    orders: Orders,
    /// Shown once nothing else is.
    crew_news: VecDeque<String>,
    updates: Receiver<Update>,
    /// The number of a newer version, and whether the orb still has to tell of it.
    newer: Option<(String, bool)>,
    /// When it told of that; it goes away while there is something else to show.
    offered: Option<Instant>,
    download: Option<Download>,
    phone: phone::Watch,
    /// What was last said about them, until the AI answers. Not `answer` itself:
    /// a question mark there has the next request taken for a reply.
    crew_said: String,
    /// The user said no to something in this task of a list.
    refused: bool,
    /// The last step of the orb's AI was not done.
    undone: bool,
    /// When the task at hand began, as `link::now_ms`.
    began: u64,
    keys: Receiver<GlobalHotKeyEvent>,
    /// Dropping it would give the shortcut back.
    _manager: Option<GlobalHotKeyManager>,
    press: Press,
    /// While it is dragged: from the window's corner to the mouse, in pixels.
    held_at: Option<Vec2>,
    escape: (bool, Option<Instant>),
    /// The window the user was in before clicking the orb.
    front: Option<isize>,
    /// The positions are in screen pixels.
    orb: Option<Spring>,
    cursor: Spring,
    goal: Option<Vec2>,
    /// When a step was last announced; it can be aimed at what is under this window.
    acted: Option<Instant>,
    /// It points at something for the user: how far that reaches, and since when.
    ring: Option<(f32, Instant)>,
    tap: f32,
    /// Frames the cursor's own window has been open.
    flown: u32,
    /// What is marked for the user beside the ring.
    marks: Vec<link::Mark>,
    /// The window of the cursor had something in it.
    cursor_shown: bool,
    below: bool,
    through: bool,
    last: Instant,
    /// Requests for after this one.
    next: VecDeque<Next>,
    /// The first run, until it is done.
    guide: Option<Guide>,
    /// Of the window; the first run needs a larger one.
    size: Vec2,
    /// Where the window is on its way to, as the pixel of the orb's middle.
    flight: Option<Vec2>,
    /// The orb's radius.
    round: f32,
    look: config::Look,
    /// Which settings `look` is from, and when that was checked.
    look_of: (Option<SystemTime>, Instant),
    /// The mouse is at the orb.
    near: bool,
    /// The take that listens without a key being held, and how many there were.
    hands_free: Option<u64>,
    opened: u64,
}

fn window(title: &str, size: Vec2) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(size)
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(false)
        .with_always_on_top()
}

pub fn run(config: &Config) -> Result<(), String> {
    // The second check finds a version before 0.4.1.
    if !desk::is_first(TITLE) || link::is_open() {
        return Err("the orb is already open".into());
    }
    desk::drop_console();
    // Listing the installed apps takes a second, and a title can need it.
    std::thread::spawn(crate::platform::installed_once);
    let options = eframe::NativeOptions {
        viewport: window(TITLE, if is_first_run() { guide::SIZE } else { SIZE }),
        vsync: false, // with two windows, each would wait for the screen
        centered: true,
        ..Default::default()
    };
    let mut speech = config.speech.clone();
    if let Some(s) = &mut speech {
        s.key = keys::get(&s.url).or(s.key.take());
    }
    let local = config.local_speech;
    let (mic, live, hotkey) = (config.mic.clone(), config.live, config.hotkey.clone());
    let start = move |cc: &eframe::CreationContext| {
        Ok(Box::new(Orb::new(cc, speech, local, mic, live, hotkey)?) as Box<dyn eframe::App>)
    };
    eframe::run_native(TITLE, options, Box::new(start)).map_err(|e| e.to_string())
}

/// Nothing was ever set up here.
fn is_first_run() -> bool {
    config::path().is_some_and(|p| !p.exists())
}

#[cfg(target_os = "macos")]
pub use desk::in_dock;
pub use desk::{calm as is_calm, drop_console, start_with_system, starts_with_system};
pub use voice::microphones;

/// Where the system keeps its own font, plain and strong, with the number in the file.
const FONTS: [(&str, u32); 2] = if cfg!(target_os = "macos") {
    [
        ("/System/Library/Fonts/HelveticaNeue.ttc", 0),
        ("/System/Library/Fonts/HelveticaNeue.ttc", 10),
    ]
} else {
    [
        (r"C:\Windows\Fonts\segoeui.ttf", 0),
        (r"C:\Windows\Fonts\seguisb.ttf", 0),
    ]
};

/// The system's own font, when it is there.
pub fn fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let read = |(file, index): (&str, u32)| {
        let mut data = FontData::from_owned(std::fs::read(file).ok()?);
        data.index = index;
        Some(Arc::new(data))
    };
    if let Some(data) = read(FONTS[0]) {
        f.font_data.insert("system".into(), data);
        f.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "system".into());
    }
    // Without that file, the plain one stands in.
    let mut strong = f.families[&FontFamily::Proportional].clone();
    if let Some(data) = read(FONTS[1]) {
        f.font_data.insert(STRONG.into(), data);
        strong.insert(0, STRONG.into());
    }
    f.families.insert(FontFamily::Name(STRONG.into()), strong);
    ctx.set_fonts(f);
}

impl Orb {
    fn new(
        cc: &eframe::CreationContext,
        speech: Option<Model>,
        local: &'static voice::Speech,
        mic: Option<String>,
        live: bool,
        (hotkey, key): (String, i32),
    ) -> Result<Orb, String> {
        let ctx = &cc.egui_ctx;
        fonts(ctx);
        #[cfg(target_os = "macos")]
        desk::in_dock(false);
        #[cfg(target_os = "macos")]
        desk::see_through(TITLE);
        let (tx, news) = channel();
        let wake = ctx.clone();
        link::listen(move |n| {
            let _ = tx.send(n);
            wake.request_repaint();
        })?;
        let (tx, keys) = channel();
        let wake = ctx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e| {
            let _ = tx.send(e);
            wake.request_repaint();
        }));
        let crew: (Sender<Crew>, _) = channel();
        let (news_to, repaint) = (crew.0.clone(), cc.egui_ctx.clone());
        std::thread::spawn(move || {
            let send = |c| {
                let heard = news_to.send(c).is_ok();
                repaint.request_repaint();
                heard
            };
            crew::watch(|n| send(Crew::News(n)), |e| send(Crew::Due(e)));
        });
        let (tx, updates) = channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let send = |u| {
                let heard = tx.send(u).is_ok();
                wake.request_repaint();
                heard
            };
            if let Some(said) = updates::done()
                && !send(Update::Said(said))
            {
                return;
            }
            // Not while everything else starts.
            std::thread::sleep(Duration::from_secs(20));
            loop {
                let is_on = updates::way().is_some() && config::load().is_ok_and(|c| c.updates);
                // Without internet there is nothing to tell.
                let found = if is_on { updates::look() } else { Ok(None) };
                let again = if found.is_ok() { 24 } else { 1 };
                if let Ok(Some(v)) = found
                    && !send(Update::Newer(v))
                {
                    return;
                }
                std::thread::sleep(Duration::from_secs(again * 3600));
            }
        });
        let manager = hotkey.parse::<HotKey>().ok().and_then(|key| {
            let m = GlobalHotKeyManager::new().ok()?;
            m.register(key).ok()?;
            Some(m)
        });
        let hello = match manager {
            Some(_) => format!("Hold me or {hotkey} and speak. Click me to type."),
            None => format!("Another program uses {hotkey}. Hold me and speak, or click me to type."),
        };
        let wake = ctx.clone();
        let guide = is_first_run().then(|| Guide::new(speech.is_none().then_some(local)));
        if guide.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        Ok(Orb {
            liquid: Liquid::new(cc.gl.as_ref().ok_or("no OpenGL")?)?,
            mood: Mood::default(),
            calm: desk::calm(),
            state: State::Idle,
            text: if guide.is_some() { String::new() } else { hello },
            since: Instant::now(),
            answer: String::new(),
            news,
            questions: VecDeque::new(),
            voice: Voice::start(speech, local, mic, live, move || wake.request_repaint()),
            speaker: speaker::Speaker::default(),
            converse: converse::Converse::default(),
            cut: String::new(),
            talk: Talk::default(),
            key,
            by_key: false,
            typing: None,
            ctx: ctx.clone(),
            brain: None,
            settled: config::changed(),
            quick: None,
            given: None,
            due: VecDeque::new(),
            every: None,
            peeking: None,
            peeked: None,
            pointed: Default::default(),
            shown: Vec::new(),
            early: Early::default(),
            untouched: None,
            given_up: None,
            left: None,
            doing: None,
            practice: Practice::open(),
            changed: None,
            answering: None,
            unheard: Vec::new(),
            brains: 0,
            answers: channel(),
            crew,
            orders: Orders::default(),
            crew_news: VecDeque::new(),
            updates,
            newer: None,
            offered: None,
            download: None,
            phone: phone::Watch::default(),
            crew_said: String::new(),
            refused: false,
            undone: false,
            began: 0,
            keys,
            _manager: manager,
            press: Press::default(),
            held_at: None,
            escape: (false, None),
            front: None,
            orb: None,
            cursor: Spring::at(Vec2::ZERO),
            goal: None,
            acted: None,
            ring: None,
            tap: 0.0,
            flown: 0,
            marks: vec![],
            cursor_shown: false,
            below: false,
            through: false,
            last: Instant::now(),
            size: if guide.is_some() { guide::SIZE } else { SIZE },
            guide,
            next: VecDeque::new(),
            flight: None,
            round: ROUND.0,
            look: config::load().map_or(
                config::Look {
                    size: 1.0,
                    animated: true,
                    shrinks: false,
                },
                |c| c.look,
            ),
            look_of: (config::changed(), Instant::now()),
            near: false,
            hands_free: None,
            live: None,
            opened: 0,
        })
    }

    /// The first run shows a page, so the orb is not there for requests yet.
    fn in_pages(&self) -> bool {
        self.guide.as_ref().is_some_and(|g| g.step != Step::Practice)
    }

    fn open_settings(&mut self, page: &[&str]) -> bool {
        platform::let_others_show();
        let us = std::env::current_exe();
        if let Err(e) = us.and_then(|us| Command::new(us).arg("settings").args(page).spawn()) {
            self.show(State::Stopped, format!("Settings did not open: {e}"));
            return false;
        }
        true
    }

    fn start_guide(&mut self) {
        self.stop();
        let speech = config::load().ok().filter(|c| c.speech.is_none());
        self.guide = Some(Guide::new(speech.map(|c| c.local_speech)));
        self.size = guide::SIZE;
        self.ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.size));
        self.ctx.send_viewport_cmd(ViewportCommand::Focus);
        self.show(State::Idle, "");
        self.fly();
    }

    /// Move to where the orb belongs now.
    fn fly(&mut self) {
        let k = scale(&self.ctx);
        let screen = self.orb.and_then(|o| desk::screen_at(o.at.into()));
        self.flight = screen.map(|s| self.home(s, k));
    }

    /// Where the orb belongs on a screen: low in the middle, or over a page.
    fn home(&self, [l, t, r, b]: [f32; 4], k: f32) -> Vec2 {
        let y = if self.in_pages() {
            t + ((b - t - guide::SIZE.y * k) / 2.0).max(0.0) + EDGE * k
        } else {
            b - 0.16 * (b - t)
        };
        vec2((l + r) / 2.0, y)
    }

    /// The user goes on in the first run.
    fn go(&mut self, go: Go) {
        let Some(g) = &mut self.guide else { return };
        let to = match go {
            Go::Unblock => {
                #[cfg(target_os = "macos")]
                platform::access::Right::Hear.request();
                #[cfg(not(target_os = "macos"))]
                if let Err(e) = platform::launch("ms-settings:privacy-microphone") {
                    g.mic = Some(e);
                }
                return;
            }
            #[cfg(target_os = "macos")]
            Go::Allow(right) => return right.request(),
            Go::To(step) => Some(step),
            Go::End => None,
        };
        let before = g.step;
        let settings = to == Some(Step::Permission) && g.needs_settings();
        let done = if to.is_some() { g.save() } else { g.end() };
        // What failed is said on the orb's own words, so the page has to go.
        let failed = done.err();
        // To practise is to let it type.
        let to = match to {
            Some(Step::Practice) if config::load().is_ok_and(|c| c.mode == Consent::Guide) => Some(Step::Ready),
            to => to,
        };
        match to {
            Some(step) if failed.is_none() => g.turn(step),
            _ => self.guide = None,
        }
        match before {
            Step::Voice => self.voice.cancel(),
            // Skipped while it was still at something.
            Step::Practice => self.stop(),
            _ => {}
        }
        self.show(State::Idle, "");
        if let Some(e) = failed {
            self.show(State::Stopped, e);
            return self.fly();
        }
        match to {
            Some(Step::Voice) => self.voice.try_out(TRY),
            Some(Step::Practice) => {
                if let Err(e) = open_notepad() {
                    self.show(State::Stopped, e);
                }
            }
            Some(_) if settings => _ = self.open_settings(&[]),
            Some(_) => {}
            None => self.show(State::Done, "I\u{2019}m here when you need me"),
        }
        if before == Step::Practice || to.is_none_or(|t| t == Step::Practice) {
            self.fly();
        }
    }

    /// One frame of the first run.
    fn guide_on(&mut self, dt: f32) {
        let level = self.voice.level();
        let Some(g) = &mut self.guide else { return };
        if g.hear(level, dt) {
            // It may have failed, or be open and hear only silence.
            g.mic = None;
            self.voice.cancel();
            self.voice.try_out(TRY);
        }
        let quiet = self.state == State::Idle && self.text.is_empty() && !self.talk.on;
        if g.step == Step::Practice && quiet && g.cue().is_none() {
            self.go(Go::To(Step::Ready));
            self.ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    fn show(&mut self, state: State, text: impl Into<String>) {
        (self.state, self.text, self.since) = (state, text.into(), Instant::now());
    }

    /// Whether this request has to wait for the ones before it.
    fn must_wait(&self, request: &str) -> bool {
        // The AI can take more in while it works, unless it is one that cannot.
        let full = self.brain.as_ref().is_some_and(|b| {
            let other = |c: config::Config| c.named(request).ok().flatten().is_some_and(|n| n != b.name);
            b.busy && (!b.steers || config::load().is_ok_and(other))
        });
        let busy = full || self.quick.as_ref().is_some_and(|q| q.busy);
        waits(busy, !self.next.is_empty(), self.is_asked())
    }

    /// The AI asked something, so what the user says next is the answer.
    fn is_asked(&self) -> bool {
        !self.working() && self.brain.is_some() && self.answer.contains('?')
    }

    fn working(&self) -> bool {
        // Live can use an app at any moment.
        self.orders.open > 0 || self.is_ai_busy() || self.live.is_some()
    }

    fn is_ai_busy(&self) -> bool {
        [&self.brain, &self.quick].into_iter().flatten().any(|b| b.busy)
    }

    /// Something runs, or will as soon as it can.
    fn has_work(&self) -> bool {
        self.working() || !self.next.is_empty() || !self.due.is_empty()
    }

    fn hold(&mut self) {
        self.speaker.hush();
        if self.in_pages() {
            return;
        }
        // A question can be answered by voice then too.
        if self.live.is_some() && self.questions.is_empty() {
            return self.end_live();
        }
        if let Some(n) = self.guide.as_ref().and_then(Guide::loading) {
            return self.show(
                State::Stopped,
                format!("Getting the speech model, only this once: {n}%"),
            );
        }
        if self.hands_free.is_some() {
            return self.flip_hands_free();
        }
        let half_typed = self.typing.as_ref().is_some_and(|t| !t.trim().is_empty());
        let question = self.questions.front().map(|q| (q.sent, q.since));
        if question.is_none() && half_typed {
            return;
        }
        if question.is_none() && self.guide.is_none() && config::load().is_ok_and(|c| c.hands_free) {
            return self.flip_hands_free();
        }
        // The commands of what was just said are still being done.
        if question.is_none() && self.early.is_open() {
            return self.show(State::Thinking, STILL_WORKING);
        }
        // Nobody has read it that fast.
        if question.is_some_and(|(_, since)| since.elapsed() <= TOO_SOON) {
            return;
        }
        let Some(take) = self.talk.start() else { return };
        self.answering = question.map(|(sent, _)| sent);
        if question.is_some() {
            return self.voice.start_take(take);
        }
        self.renew();
        self.typing = None;
        self.unmark();
        self.early = Early::default();
        self.pointed.clear();
        self.show(State::Listening, "One moment");
        self.voice.start_take(take);
        // It starts while the user speaks. What goes wrong shows with the request.
        if self.brain.is_none() {
            let _ = self.wake("");
        }
        if !self.working() {
            self.peek();
        }
    }

    fn go_live(&mut self, k: &Kind) {
        if self.has_work() || self.guide.is_some() {
            return self.show(State::Stopped, "I am still busy with something. Start Live after that.");
        }
        self.speaker.hush();
        if self.hands_free.is_some() {
            self.flip_hands_free();
        }
        if self.talk.stop() {
            self.voice.cancel();
        }
        self.typing = None;
        self.unmark();
        let ctx = self.ctx.clone();
        match live::Running::start(k, move || ctx.request_repaint()) {
            Ok(l) => {
                self.live = Some(l);
                self.show(State::Thinking, "");
            }
            Err(e) => self.show(State::Stopped, format!("Live is off. {e}")),
        }
    }

    fn end_live(&mut self) {
        if let Some(l) = &mut self.live {
            l.end();
            // The same press must not start something else.
            self.press.is_used();
        }
    }

    fn flip_hands_free(&mut self) {
        // Whatever a press did before this is no longer for a drag to take back.
        self.press.is_used();
        let state = if self.working() { State::Thinking } else { State::Idle };
        if self.hands_free.take().is_some() {
            self.voice.cancel();
            return self.show(state, "I stopped listening.");
        }
        self.opened += 1;
        self.hands_free = Some(OPEN + self.opened);
        self.typing = None;
        self.show(state, "One moment");
        self.voice.open(OPEN + self.opened);
    }

    /// Something heard while hands-free.
    fn overhear(&mut self, h: Heard) {
        match h {
            Heard::Live if self.working() => {}
            Heard::Live => self.show(State::Idle, "Listening. Press again to stop."),
            Heard::Loading(n) => self.show(State::Idle, format!("Getting the speech model, only this once: {n}%")),
            Heard::Failed(e) => {
                self.voice.cancel();
                self.hands_free = None;
                self.show(State::Stopped, e);
            }
            Heard::Text(t) if self.over_answer(&t) => {}
            Heard::Text(t) => match instant::overheard(&t, !self.questions.is_empty()) {
                Some(Overheard::StopListening) => self.flip_hands_free(),
                Some(Overheard::Stop) if self.has_work() || self.download.is_some() => self.halt(),
                Some(Overheard::Stop) if self.questions.is_empty() => self.speaker.hush(),
                Some(Overheard::Stop | Overheard::No) => self.answer(false),
                Some(Overheard::Request) => {
                    self.shown = self.pointed.take(Some(pointed::OLD));
                    if self.order(&t, true, None) {
                        self.note_asked(&t);
                    } else {
                        self.submit(&t, true);
                    }
                }
                None => {}
            },
            Heard::Part(_) => {}
        }
    }

    /// Words that came while an answer was read. True: there is nothing more to do.
    fn over_answer(&mut self, said: &str) -> bool {
        let Some((answer, ..)) = self.speaker.natural() else {
            return false;
        };
        if !self.converse.is_user(said, answer, self.speaker.heard()) {
            self.speaker.dim(false);
            return true;
        }
        self.cut = converse::cut_note(self.speaker.heard());
        self.speaker.hush();
        match instant::overheard(said, false) {
            Some(Overheard::StopListening) => return false,
            Some(Overheard::Stop) if self.has_work() => return false,
            _ => {}
        }
        // A question on show is not answered by what was said over the answer.
        if !self.questions.is_empty() {
            return true;
        }
        if !converse::only_quiet(said) {
            return false;
        }
        // It ends the reading, not the work, and the user has to know that.
        match self.working() {
            true => self.show(State::Thinking, STILL_WORKING),
            false => self.show(State::Idle, ""),
        }
        true
    }

    /// Read on quietly when the user seems to speak, and as before when it was nothing.
    fn give_way(&mut self) {
        let Some((_, output, sounds)) = self.speaker.natural().filter(|_| self.hands_free.is_some()) else {
            self.converse.begin();
            // Hands-free may have been turned off while it was quiet for the user.
            self.speaker.dim(false);
            return self.voice.set_deaf(self.speaker.is_speaking());
        };
        match self.converse.step(Instant::now(), &output, sounds, self.voice.level()) {
            Some(converse::Do::Dim) => self.speaker.dim(true),
            Some(converse::Do::GoOn) => self.speaker.dim(false),
            None => {}
        }
        self.voice.set_deaf(!self.converse.hears(&output));
    }

    /// Take over how the orb should look, soon after the settings changed.
    fn restyle(&mut self) {
        if self.look_of.1.elapsed().as_millis() < 500 {
            return;
        }
        let now = config::changed();
        if now != self.look_of.0
            && let Ok(c) = config::load()
        {
            self.look = c.look;
            if self.hands_free.is_some() && !c.hands_free {
                self.flip_hands_free();
            }
        }
        self.look_of = (now, Instant::now());
    }

    /// The radius it should have now.
    fn wanted_round(&self) -> f32 {
        if let Some(g) = &self.guide {
            return g.orb_size();
        }
        let resting = self.state == State::Idle
            && self.text.is_empty()
            && self.typing.is_none()
            && self.questions.is_empty()
            && !self.newer.as_ref().is_some_and(|(_, tells)| *tells)
            && self.since.elapsed().as_secs() >= 2;
        if self.look.shrinks
            && resting
            && self.live.is_none()
            && !self.near
            && self.press.since.is_none()
            && self.held_at.is_none()
        {
            return ROUND.1;
        }
        ROUND.0 * self.look.size
    }

    /// Read the app in front while the user speaks. Only when no app needs a
    /// yes, because what is read goes to the AI with the request.
    fn peek(&mut self) {
        self.peeked = None;
        let app = self.front.and_then(platform::app_of);
        let may = may_peek(config::load().map(|c| c.mode));
        let Ok(quick) = self.wake_quick() else { return };
        if let Some(app) = app.filter(|_| may)
            && quick.ask(&brain::message(PEEK, Some(&app), "")).is_ok()
        {
            // It is not a request: what the user says next need not wait for it.
            quick.answered(u32::MAX);
            self.peeking = Some(app);
        }
    }

    fn let_go(&mut self) {
        self.by_key = false;
        if self.talk.end() {
            self.voice.end_take();
            self.show(State::Thinking, "");
        }
    }

    /// What the user says to a question. Unclear words change nothing.
    fn hear_answer(&mut self, take: u64, sent: Instant, h: Heard) {
        let said = match h {
            Heard::Part(t) => t,
            Heard::Text(t) if self.talk.finish(take) => t,
            Heard::Failed(_) => {
                self.talk.finish(take);
                return;
            }
            _ => return,
        };
        // Another question can be up by now.
        let same = self.questions.front().is_some_and(|q| q.sent == sent);
        if let Some(yes) = instant::yes_or_no(&said).filter(|_| same) {
            self.answer(yes);
        }
    }

    /// False when it could not be handed over. `overheard`: see `order`.
    fn submit(&mut self, request: &str, overheard: bool) -> bool {
        self.speaker.hush();
        if let Some(done) = self.about_me(request, overheard) {
            return done;
        }
        // "No, the other one" goes on, but a plain "no" does not.
        self.refused |= self.is_asked() && instant::is_plain_no(request);
        // To a question it can be the answer.
        if !self.is_asked()
            && let Some(tasks) = list::tasks(request)
        {
            return self.work_through(tasks, overheard);
        }
        // Sessions need no screen, so this never waits for what is on it.
        let waiting = self.next.len();
        let lined_up = self.lined_up(request, overheard, None);
        let took = lined_up.unwrap_or_else(|| self.submit_here(request));
        // What waits is noted when it starts: the steps until then are not for it.
        if took && self.next.len() == waiting {
            self.note_asked(request);
        }
        took
    }

    /// None when it is something else; false when it could not be done.
    fn about_me(&mut self, request: &str, overheard: bool) -> Option<bool> {
        if diary::is_asked(request) {
            self.typing = None;
            if self.open_settings(&["activity"]) {
                // Else the user's own window goes back in front of it.
                self.front = None;
                self.show(State::Done, "It is on the page Activity of the settings.");
            }
            return Some(true);
        }
        if limits::is_asked(request) {
            self.typing = None;
            self.say(&limits::answer());
            return Some(true);
        }
        if let Some((note, site)) = instant::note_for_app(request)
            && let Some(kept) = self.keep_note(&note, site, overheard)
        {
            return Some(kept);
        }
        None
    }

    /// None when this was not for later or for the other sessions; false when it was refused.
    /// `turn`: it waited, and this is it.
    fn lined_up(&mut self, request: &str, overheard: bool, turn: Option<&Next>) -> Option<bool> {
        if self.wait_for(request, overheard, turn) || self.order(request, overheard, turn) {
            return Some(true);
        }
        self.repeat(request, overheard)
    }

    /// Do one after the other. One that fails ends the list, because the others can build on it.
    fn work_through(&mut self, tasks: Vec<String>, overheard: bool) -> bool {
        let all = tasks.len();
        let settings = config::load();
        let waits = |t: &String| {
            cfg!(windows) && until::heard_then(t).is_some() || settings.as_ref().is_ok_and(|s| crew::is_for_later(t, s))
        };
        let refused = match all {
            _ if settings.as_ref().is_ok_and(|c| c.mode == Consent::Guide) => {
                "While I only show you, give me one task at a time.".into()
            }
            _ if tasks.iter().any(waits) => "A list cannot wait for something. Say that task on its own.".into(),
            0 => "Everything on that list is ticked.".into(),
            _ if all + self.next.len() > list::LONGEST => {
                format!("That is too much at once. Give me up to {} tasks.", list::LONGEST)
            }
            _ => String::new(),
        };
        if !refused.is_empty() {
            self.show(State::Stopped, refused);
            return false;
        }
        // A no or a failure of what the AI still does would count for the list.
        let waits = self.working() || self.must_wait(&tasks[0]);
        let front = self.front;
        let mut list = tasks.into_iter().enumerate().map(|(i, said)| Next {
            order: Some(overheard),
            of: Some((i + 1, all)),
            ..Next::new(said, front)
        });
        let first = if waits { None } else { list.next() };
        self.next.extend(list);
        let Some(first) = first else {
            self.show(State::Thinking, format!("After this: {all} tasks, one by one"));
            return true;
        };
        self.note_asked(&first.said);
        self.begin(first)
    }

    /// Whether more tasks of the list follow the one at hand.
    fn list_goes_on(&self) -> bool {
        self.next.front().and_then(|n| n.of).is_some_and(|(i, _)| i > 1)
    }

    /// Start what waited, or the first of a list.
    fn begin(&mut self, n: Next) -> bool {
        let before = std::mem::replace(&mut self.front, n.front);
        (self.refused, self.undone, self.began) = (false, false, link::now_ms());
        let done = match n.order {
            Some(overheard) => match self.about_me(&n.said, overheard) {
                None => self.lined_up(&n.said, overheard, Some(&n)),
                done => done,
            },
            None => None,
        };
        let ok = if let Some(done) = done {
            if self.state == State::Stopped && !self.next.is_empty() {
                let why = self.text.clone();
                self.fail(&why);
            }
            done
        } else if (n.of.is_none() || n.front != before) && n.front.is_some_and(|w| !desk::raise(w)) {
            // It is about the window the user was in then, not another one of that app.
            self.fail(&format!("The window for \u{201c}{}\u{201d} is closed.", n.said));
            false
        } else {
            self.shown = n.shown;
            let ok = self.run(&n.said);
            if ok && let Some((i, all)) = n.of {
                self.show(State::Thinking, format!("{i} of {all}: {}", n.said));
            }
            ok
        };
        self.front = before;
        ok
    }

    /// "In this app, always ...": every AI gets it with the app the user is in, or the site.
    /// None when it is not known which app that is, so an AI has to see to it.
    fn keep_note(&mut self, note: &str, of_site: bool, overheard: bool) -> Option<bool> {
        let window = self.front?;
        let app = platform::app_of(window)?;
        // Of this window, not of the one that is on top by now.
        let titles = platform::windows_of(&app);
        let title = titles
            .into_iter()
            .find(|(h, _)| *h == window)
            .map_or(String::new(), |w| w.1);
        let site = if is_browser(&app) { sites::shown(&title) } else { None };
        let kept = match site.or((!of_site).then_some(&*app)) {
            // It stays for good, and a video can have said it.
            _ if overheard => Err("Click me and type that, or turn hands-free off and say it again.".into()),
            // For the browser it would count on every page.
            None => Err("I can keep notes only for sites I know by name, and not for this one.".into()),
            Some(about) => config::load()
                .and_then(|c| c.memory().note(about, note))
                .map(|_| format!("Noted for {about}: {note}")),
        };
        let ok = kept.is_ok();
        match kept {
            Ok(said) => {
                self.typing = None;
                self.say(&said);
            }
            Err(e) => self.show(State::Stopped, e),
        }
        Some(ok)
    }

    /// For the page Activity.
    fn note_asked(&self, said: &str) {
        diary::note(self.front, What::Asked(said.into()));
    }

    /// "Every weekday at 9, refresh my report", for the app the user is in. None when it is
    /// something else; false when it was refused.
    fn repeat(&mut self, request: &str, overheard: bool) -> Option<bool> {
        let said = instant::plain(request);
        let (when, task) = timetable::heard(&said).filter(|(_, task)| cfg!(windows) && !task.is_empty())?;
        let looked = self.look_at(task);
        let is_known = runs_alone(&looked);
        // "Every Monday should be red" is about what is on the screen.
        if when.is_none() && !is_known {
            return None;
        }
        let own = looked.app.as_deref().map(platform::windows_of).unwrap_or_default();
        let title = own.into_iter().find(|(w, _)| Some(*w) == self.front).map(|(_, t)| t);
        let added = match (when, looked.app.zip(title)) {
            _ if overheard => Err("Click me and type that, or turn hands-free off and say it again.".into()),
            _ if config::load().is_ok_and(|c| c.mode == Consent::Guide) => {
                Err("You chose \"Only show me\", so nothing repeats. Right-click me to change that.".into())
            }
            (None, _) => Err("Say the days and the time first: \"every Friday at 5 pm, ...\".".into()),
            (_, None) => Err("Say that while you are in the app it is for, and not in a private window.".into()),
            _ if !is_known => Err(format!(
                "Only what I can do without an AI repeats, and I have not learned \u{201c}{task}\u{201d} here. Do it once and add \u{201c}and remember how to do this\u{201d}, then say this again. If your AI is to do something with those words now, say the days last."
            )),
            (Some(when), Some((app, title))) => {
                let said = format!("{when}: {task}, in {app}. That window has to be open then, and so do I.");
                let new = timetable::Entry {
                    when,
                    who: String::new(),
                    folder: Default::default(),
                    app: Some(app),
                    title,
                    task: task.into(),
                    terminal: false,
                };
                timetable::add(new).map(|()| said)
            }
        };
        let ok = added.is_ok();
        match added {
            Ok(said) => {
                self.typing = None;
                self.say(&said);
            }
            Err(e) => self.show(State::Stopped, e),
        }
        Some(ok)
    }

    /// Whether this was "tell me when this is done"; it is on its way then.
    fn wait_for(&mut self, request: &str, overheard: bool, turn: Option<&Next>) -> bool {
        // With sessions on, crew.rs drops this together with what waits for them.
        if until::is_forget(request) && config::load().is_ok_and(|c| c.projects.is_empty()) {
            self.typing = None;
            self.say(if until::forget() > 0 {
                "Forgotten."
            } else {
                "Nothing waits."
            });
            return true;
        }
        let (Some((wait, then)), Some(window)) = (until::heard_then(request).filter(|_| cfg!(windows)), self.front)
        else {
            return false;
        };
        self.typing = None;
        // Before anything can stop it.
        let id = match until::begin() {
            Ok(id) => id,
            Err(e) => {
                self.show(State::Stopped, e);
                return true;
            }
        };
        self.show(State::Thinking, request);
        let (to, ctx) = (self.crew.0.clone(), self.ctx.clone());
        let (begun, stops, front) = (self.orders.begin(), self.orders.stops.clone(), self.front);
        let (next, its_turn) = self.if_not(request, turn);
        let listed = next.of.is_some();
        let shown = self.shown.clone();
        std::thread::spawn(move || {
            let (later, wake) = (to.clone(), ctx.clone());
            let promise = then.clone();
            let news = move |n, happened| {
                let _ = later.send(match then {
                    Some(said) if happened => Crew::Then(
                        n,
                        Next {
                            said,
                            front,
                            knew: false,
                            shown,
                            order: Some(overheard),
                            of: None,
                        },
                    ),
                    Some(then) => Crew::News(format!("{n} So this was not done: \u{201c}{then}\u{201d}.")),
                    None => Crew::News(n),
                });
                wake.request_repaint();
            };
            let settings = config::load().inspect_err(|_| until::leave(id));
            let said = settings.and_then(|c| until::start(id, wait, window, &c.never_apps, news));
            // Esc twice came first and said so.
            if stops.load(Ordering::SeqCst) != begun && !until::waits(id) {
                return;
            }
            let _ = to.send(match said {
                Ok(None) => Crew::Not(begun, next, its_turn),
                Ok(Some(said)) => Crew::Answer(
                    begun,
                    Ok(match promise {
                        Some(then) => format!("{said} Then I do this: \u{201c}{then}\u{201d}."),
                        None => said,
                    }),
                    listed,
                ),
                Err(e) => Crew::Answer(begun, Err(e), listed),
            });
            ctx.request_repaint();
        });
        true
    }

    /// The same for what is not about other sessions.
    fn submit_here(&mut self, request: &str) -> bool {
        if !self.must_wait(request) {
            return self.run(request);
        }
        if self.next.iter().filter(|n| n.of.is_none()).count() >= MOST_WAITING {
            self.show(State::Stopped, "Five requests are waiting already.");
            return false;
        }
        self.next.push_back(Next {
            said: request.into(),
            front: self.front,
            knew: self.is_away() && self.next.is_empty(),
            shown: std::mem::take(&mut self.shown),
            order: None,
            of: None,
        });
        self.show(State::Thinking, format!("After this: {request}"));
        true
    }

    /// What to go on with when an order turns out to be none.
    fn if_not(&self, request: &str, turn: Option<&Next>) -> (Next, bool) {
        let next = match turn {
            Some(t) => Next {
                order: None,
                ..t.clone()
            },
            None => Next::new(request.into(), self.front),
        };
        (next, turn.is_some())
    }

    /// Whether this was for the other AI sessions; it is on its way then.
    /// `overheard`: a video can have said it, so it may only ask, not do.
    fn order(&mut self, request: &str, overheard: bool, turn: Option<&Next>) -> bool {
        let Ok(settings) = config::load() else { return false };
        let Some(order) = crew::heard(request, &settings) else {
            return false;
        };
        self.typing = None;
        self.show(State::Thinking, request);
        let (to, ctx) = (self.crew.0.clone(), self.ctx.clone());
        let (begun, stops) = (self.orders.begin(), self.orders.stops.clone());
        let (next, its_turn) = self.if_not(request, turn);
        let listed = next.of.is_some();
        std::thread::spawn(move || {
            platform::let_others_show();
            let found = crew::look_up(&order, &settings, false);
            let wanted = || stops.load(Ordering::SeqCst) == begun;
            // Esc twice came first.
            if !wanted() {
                return;
            }
            let refused = "Click me and type that, or turn hands-free off and say it again.";
            let _ = to.send(match found {
                Ok(None) => Crew::Not(begun, next, its_turn),
                Ok(Some(d)) if overheard && d.question().is_some() => Crew::Answer(begun, Err(refused.into()), listed),
                Ok(Some(d)) => Crew::Answer(begun, d.act(&settings, settings.mode, &wanted), listed),
                Err(e) => Crew::Answer(begun, Err(e), listed),
            });
            ctx.request_repaint();
        });
        true
    }

    /// Show what came from the other sessions, and never over something else.
    fn hear_crew(&mut self) {
        while let Ok(mut c) = self.crew.1.try_recv() {
            // An order is over once it is given, not when the work it began is done.
            if matches!(c, Crew::Answer(..)) && !self.is_ai_busy() {
                self.phone.only_began();
            }
            // The tasks after it can build on it.
            if let Crew::Answer(begun, Err(why), true) = &mut c
                && self.orders.counts(*begun)
                && !self.next.is_empty()
            {
                self.next.clear();
                *why += " What you asked after it was not started.";
            }
            // The user counts on it, and it will not happen.
            if matches!(&c, Crew::Answer(begun, Err(_), _) if self.orders.counts(*begun)) {
                self.phone.news("");
            }
            match c {
                Crew::Due(e) => self.due.push_back((e, platform::clock().day)),
                Crew::News(n) => {
                    self.phone.news(&n);
                    self.crew_news.push_back(n);
                }
                Crew::Then(n, next) => {
                    self.phone.news(&n);
                    self.crew_news.push_back(n);
                    self.next.push_back(next);
                }
                Crew::Not(begun, ..) | Crew::Answer(begun, ..) if !self.orders.end(begun) => {
                    // It was done before the stop, so the user has to know.
                    if let Crew::Answer(_, Ok(a), _) = c {
                        self.crew_news.push_back(a);
                    }
                }
                // Not over what the user says now.
                Crew::Not(_, next, true) if self.talk.on || self.talk.reading || self.working() => {
                    self.next.push_front(next);
                }
                Crew::Not(_, next, true) => {
                    self.begin(next);
                }
                // Its turn comes after the list, and only then its window counts.
                Crew::Not(_, next, _) if self.talk.on || self.talk.reading || !self.next.is_empty() => {
                    let shown = std::mem::take(&mut self.shown);
                    self.next.push_back(Next { shown, ..next });
                }
                // About the window the user was in then.
                Crew::Not(_, Next { said, front, .. }, _) => {
                    if front != self.front && front.is_some_and(|w| !desk::raise(w)) {
                        self.fail(&format!("The window for \u{201c}{said}\u{201d} is closed."));
                        continue;
                    }
                    let now = std::mem::replace(&mut self.front, front);
                    self.submit_here(&said);
                    self.front = now;
                }
                Crew::Answer(_, a, _)
                    if self.working()
                        || self.talk.on
                        || self.talk.reading
                        || self.typing.is_some()
                        || !self.questions.is_empty() =>
                {
                    self.crew_news.push_back(a.unwrap_or_else(|e| e));
                }
                Crew::Answer(_, Ok(a), _) => self.say(&a),
                Crew::Answer(_, Err(e), _) => {
                    self.show(State::Stopped, shorten(&e));
                    self.crew_said = e;
                }
            }
        }
        let calm = self.state == State::Idle && self.text.is_empty() && self.typing.is_none();
        if self.crew_news.is_empty() || !calm || self.working() || self.talk.on || self.talk.reading {
            return;
        }
        if self.questions.is_empty() && self.guide.is_none() {
            let news: Vec<_> = self.crew_news.drain(..).collect();
            self.say(&news.join("\n"));
        }
    }

    fn hear_updates(&mut self) {
        while let Ok(u) = self.updates.try_recv() {
            match u {
                Update::Newer(v) if self.newer.as_ref().is_none_or(|(known, _)| *known != v) => {
                    self.newer = Some((v, true));
                }
                Update::Said(what) => self.crew_news.push_back(what),
                _ => {}
            }
        }
        let Some(d) = &mut self.download else { return };
        while let Ok(u) = d.from.try_recv() {
            match u {
                Update::Got(n) => d.bytes += n,
                Update::Ready(Ok(setup)) => d.ready = Some((setup, Instant::now())),
                Update::Ready(Err(e)) => {
                    self.download = None;
                    return self.tell_update(format!("The update did not download: {}", shorten(&e)));
                }
                _ => {}
            }
        }
        let text = match &d.ready {
            Some((setup, since)) if since.elapsed().as_secs() >= 3 => {
                let setup = setup.clone();
                self.download = None;
                return self.install(&setup);
            }
            Some(_) => {
                self.ctx.request_repaint_after(Duration::from_millis(200));
                "Installing now. I close and come back in a moment.".into()
            }
            None => format!("Downloading the new version: {} MB", d.bytes >> 20),
        };
        // Over nothing else that came up since.
        if self.is_free() {
            self.show(State::Thinking, text);
        }
    }

    /// Nothing is on show but the download, and nobody speaks or types.
    fn is_free(&self) -> bool {
        matches!(self.state, State::Thinking | State::Idle) && !self.is_taken()
    }

    fn is_taken(&self) -> bool {
        self.has_work()
            || self.talk.on
            || self.talk.reading
            || self.typing.is_some()
            || !self.questions.is_empty()
            || self.guide.is_some()
    }

    /// Later, when something else is on show.
    fn tell_update(&mut self, text: String) {
        if self.is_free() {
            self.show(State::Stopped, text);
        } else {
            self.crew_news.push_back(text);
        }
    }

    /// The user wants the newer version.
    fn update_us(&mut self) {
        let Some((version, tells)) = &mut self.newer else {
            return;
        };
        *tells = false;
        let version = version.clone();
        if self.download.is_some() {
            return;
        }
        if updates::way() != Some(Way::Installer) {
            return self.ctx.open_url(egui::OpenUrl::new_tab(updates::page(&version)));
        }
        if !self.may_end() {
            return;
        }
        self.show(State::Thinking, "Downloading the new version");
        let (tx, from) = channel();
        let wake = self.ctx.clone();
        self.download = Some(Download {
            from,
            bytes: 0,
            ready: None,
        });
        std::thread::spawn(move || {
            let mut news = 0;
            let setup = updates::get(&version, |n| {
                news += n;
                if news >= 1 << 20 {
                    news = 0;
                    wake.request_repaint();
                }
                // Nobody listens any more once the user stopped it.
                tx.send(Update::Got(n)).is_ok()
            });
            let _ = tx.send(Update::Ready(setup));
            wake.request_repaint();
        });
    }

    /// An update ends everything that runs here, also what other AI apps do through us.
    fn may_end(&mut self) -> bool {
        let may = !self.is_taken()
            && self.acted.is_none_or(|t| t.elapsed() > JUST)
            && crew::waiting() + until::waiting() == 0
            && !crew::is_ours_busy();
        if !may {
            let why = "Something still works or waits here, and an update would end it. Right-click me to update once it is done, or stop it first.";
            self.tell_update(why.into());
        }
        may
    }

    fn install(&mut self, setup: &Path) {
        if !self.may_end() {
            return;
        }
        match updates::install(setup) {
            Ok(()) => {
                self.stop();
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Err(e) => self.tell_update(format!("The update could not start: {e}")),
        }
    }

    /// A message on the phone for what the user is not here to see.
    fn tell_phone(&mut self) {
        let end = match self.state {
            _ if self.is_asked() => phone::ASKED,
            State::Stopped => phone::STOPPED,
            _ => phone::DONE,
        };
        let asks = self.questions.front().map(|q| q.since);
        // What waits for an answer stands still.
        let works = self.working() || !self.next.is_empty() && !self.is_asked();
        self.phone.see(asks, works, end);
        let Some(text) = self.phone.due(platform::idle().unwrap_or_default()) else {
            return;
        };
        // Without an address this does nothing.
        // shortcut: a message that fails is lost without a word; the settings can send a test.
        std::thread::spawn(move || phone::send(&text));
    }

    fn say(&mut self, what: &str) {
        self.crew_said = what.into();
        self.show(State::Done, shorten(what));
        if let Ok(c) = config::load()
            && c.speak
            && !self.talk.on
        {
            self.speaker.say(what, &c.voice);
        }
    }

    /// The next request that waits, once the answer before it was there to read.
    fn run_next(&mut self) {
        let talks = self.talk.on || self.talk.reading || self.typing.is_some() || !self.questions.is_empty();
        // A "stop" while it reads is about the answer.
        let talks = talks || self.speaker.is_speaking();
        if talks || self.working() || self.ring.is_some() || self.state != State::Idle || !self.text.is_empty() {
            return;
        }
        if let Some((e, day)) = self.due.pop_front() {
            return self.run_again(&e, &day);
        }
        if self.is_asked() && !self.next.is_empty() {
            // It would be taken for the answer.
            return self.show(State::Done, shorten(&self.answer) + " I wait for your answer.");
        }
        let Some(mut next) = self.next.pop_front() else { return };
        if next.of.is_some_and(|(i, _)| i > 1) {
            next.front = self.front;
        }
        diary::note(next.front, What::Asked(next.said.clone()));
        self.begin(next);
    }

    /// Do what repeats, and never with an AI: nobody may be there.
    fn run_again(&mut self, e: &timetable::Entry, day: &str) {
        // "Forget what repeats" came while it waited.
        if config::load().is_ok_and(|c| !c.repeat.contains(e)) {
            return;
        }
        self.every = Some(e.when);
        if platform::clock().day != day {
            return self.not_repeated(&e.task, "I was not free that day");
        }
        let app = e.app.clone().unwrap_or_default();
        let memory = config::load().map(|c| c.memory()).unwrap_or_default();
        let mut request = Request {
            said: e.task.clone(),
            learned: memory.recall(&app, &e.title),
            app: Some(app),
        };
        // They can be gone since.
        if !runs_alone(&request) {
            return self.not_repeated(&e.task, "I do not know the steps any more");
        }
        platform::let_others_show();
        self.renew();
        self.unmark();
        self.show(State::Thinking, &e.task);
        diary::note(None, What::Asked(format!("{}: {}", e.when, e.task)));
        request.learned = instant::in_window(&e.title, &request.learned);
        let message = self.for_quick(&request);
        match self.wake_quick().and_then(|q| q.ask(&message)) {
            Ok(()) => self.given = Some(request),
            Err(why) => {
                self.quick = None;
                self.not_repeated(&e.task, &why);
            }
        }
    }

    /// Something that repeats was not done.
    fn not_repeated(&mut self, task: &str, why: &str) {
        let Some(when) = self.every.take() else { return };
        let news = format!("{when}: \u{201c}{task}\u{201d} was not done: {why}.");
        self.dock();
        self.phone.only_began();
        self.phone.news(&news);
        self.crew_news.push_back(news);
        self.show(State::Idle, "");
    }

    /// The AI cannot be reached and has done nothing yet, nor may it for minutes.
    fn is_away(&self) -> bool {
        self.untouched.is_some() && self.orders.open == 0 && self.brain.as_ref().is_some_and(Brain::is_away)
    }

    /// The next request that waits goes first when it needs no AI and the AI is away.
    fn run_past(&mut self) {
        let talks = self.talk.on || self.talk.reading || self.typing.is_some() || !self.questions.is_empty();
        if talks || !self.is_away() || self.quick.as_ref().is_some_and(|q| q.busy) {
            return;
        }
        let Some(Next {
            said: request,
            front: asked_in,
            knew,
            shown,
            // Else it can be for the other sessions.
            order: None,
            ..
        }) = self.next.front().cloned()
        else {
            return;
        };
        let front = std::mem::replace(&mut self.front, asked_in);
        let looked = self.look_at(&request);
        let plan = instant::plan(&looked.said, &looked.learned);
        if looked.app.is_some()
            && goes_past(knew, plan.as_ref())
            && self.needs_no_ai(&looked)
            && asked_in.is_none_or(desk::raise)
        {
            self.next.pop_front();
            diary::note(asked_in, What::Asked(request.clone()));
            self.shown = shown;
            self.run(&request);
        }
        self.front = front;
    }

    /// Say why it failed. What waits can build on it, so that is not done either.
    fn fail(&mut self, why: &str) {
        let more = if self.next.is_empty() {
            ""
        } else {
            " What you asked after it was not started."
        };
        self.next.clear();
        self.show(State::Stopped, shorten(why) + more);
    }

    fn run(&mut self, request: &str) -> bool {
        crate::platform::let_others_show();
        self.renew();
        self.unmark();
        self.show(State::Thinking, request);
        let started = self.start(request);
        let ok = started.is_ok();
        if let Err(e) = started {
            self.fail(&e);
        }
        ok
    }

    /// What runs keeps the permission it began with, so it ends here, also what only waits.
    fn set_mode(&mut self, mode: &str, label: &str) {
        self.halt();
        (self.quick, self.peeking, self.peeked) = (None, None, None);
        match config::change(|v| v["mode"] = mode.into()).and_then(|()| config::load()) {
            Ok(_) => self.show(State::Done, label),
            Err(e) => self.fail(&e),
        }
    }

    /// Start anew with settings that changed: another key, model or permission.
    fn renew(&mut self) {
        let now = config::changed();
        if now != self.settled && !self.working() {
            (self.brain, self.quick) = (None, None);
            (self.peeking, self.peeked) = (None, None);
            self.left = None;
            self.settled = now;
        }
    }

    /// Have the AI for this request running. False: it only has a terminal app.
    fn wake(&mut self, request: &str) -> Result<bool, String> {
        let settings = config::load()?;
        if let Some(b) = self.brain.as_ref().filter(|b| b.busy) {
            return match settings.named(request)? {
                Some(other) if other != b.name => Err(STILL_WORKING.into()),
                _ => Ok(true),
            };
        }
        let (name, agent) = settings.pick(request)?;
        self.wake_as(name, &agent, &settings.instructions)
    }

    fn wake_as(&mut self, name: &str, agent: &Agent, instructions: &str) -> Result<bool, String> {
        if self.brain.as_ref().is_some_and(|b| b.name == name) {
            return Ok(true);
        }
        let Some((program, steers)) = config::assistant(name, agent, instructions)? else {
            return Ok(false);
        };
        self.brain = None;
        self.brains += 1;
        let ctx = self.ctx.clone();
        let wake = move || ctx.request_repaint();
        let mut brain = Brain::start(name, self.brains, program, self.answers.0.clone(), wake)?;
        brain.steers = steers;
        // Each part is a turn, which small models do too much in and services charge for.
        brain.hears_parts = steers && matches!(agent, Agent::App { .. });
        if self
            .left
            .as_ref()
            .is_some_and(|(n, t)| n == name && t.elapsed() < STILL_AWAY)
        {
            brain.presume_away();
        }
        self.brain = Some(brain);
        Ok(true)
    }

    /// Have the part that needs no AI running.
    fn wake_quick(&mut self) -> Result<&mut Brain, String> {
        if self.quick.is_none() {
            let mut program = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
            program.arg("instant");
            self.brains += 1;
            let ctx = self.ctx.clone();
            let wake = move || ctx.request_repaint();
            self.quick = Some(Brain::start(
                "instant",
                self.brains,
                program,
                self.answers.0.clone(),
                wake,
            )?);
        }
        self.quick.as_mut().ok_or_else(|| "it did not start".into())
    }

    /// Do the request without an AI when that is enough, else hand it to one.
    fn start(&mut self, request: &str) -> Result<(), String> {
        let request = self.look_at(request);
        let memory = config::load().map(|c| c.memory()).unwrap_or_default();
        self.practice.is_wrong(&memory, &request.said);
        // An AI that cannot be reached has done nothing yet, and may not for minutes.
        let is_away = self.is_away();
        let is_free = !self.working() || is_away;
        if request.app.is_some() && is_free && self.needs_no_ai(&request) {
            if is_away {
                let first = self.untouched.take().map(|(said, _)| said);
                self.given_up = first.filter(|s| *s != request.said);
                self.left = self.brain.as_ref().map(|b| (b.name.clone(), Instant::now()));
                (self.brain, self.doing) = (None, None);
            }
            let message = self.for_quick(&request);
            if self.wake_quick().and_then(|q| q.ask(&message)).is_ok() {
                self.given = Some(request);
                return Ok(());
            }
            self.quick = None;
            if let Some(said) = &self.given_up {
                self.unheard
                    .push(format!("The user asked this first, and it was not done: {said}"));
            }
        }
        self.start_ai(request)?;
        self.ask_first();
        Ok(())
    }

    /// What was given up for a request that then needed the AI after all goes before it.
    fn ask_first(&mut self) {
        let Some(first) = self.given_up.take() else { return };
        if let Some((said, _)) = &mut self.untouched {
            *said = format!("{first}. {said}");
        }
    }

    /// The request for the part that needs no AI.
    fn for_quick(&self, r: &Request) -> String {
        let undo = matches!(instant::plan(&r.said, ""), Some(Plan::Undo(_)));
        let typed = self.changed.as_ref().filter(|_| undo).map(|c| &c.1);
        brain::message(&r.said, r.app.as_deref(), typed.unwrap_or(&r.learned))
    }

    fn needs_no_ai(&self, request: &Request) -> bool {
        // What comes after a question of the AI's is the answer to it. When it is
        // busy, it has that already.
        if self.brain.as_ref().is_some_and(|b| !b.busy) && self.answer.contains('?') {
            return false;
        }
        match instant::plan(&request.said, &request.learned) {
            // "Again" after the AI did something means that.
            Some(Plan::Again(_)) => !self.unheard.is_empty(),
            Some(Plan::Undo(_)) => self.changed.as_ref().map(|c| &c.0) == request.app.as_ref(),
            plan => plan.is_some(),
        }
    }

    /// The request with the app the user is in, and what was learned about it.
    fn look_at(&self, said: &str) -> Request {
        let front = self.front.and_then(platform::app_of);
        let learned = front.as_ref().map_or(String::new(), |app| {
            let memory = config::load().map(|c| c.memory()).unwrap_or_default();
            memory.recall(app, &platform::title(app).unwrap_or_default())
        });
        Request {
            said: said.into(),
            app: front,
            learned,
        }
    }

    /// Hand the request to the AI it names.
    fn start_ai(&mut self, request: Request) -> Result<(), String> {
        if !self.wake(&request.said)? {
            if config::load()?.mode == Consent::Guide {
                return Err("That AI works in a terminal, where I cannot keep it to showing. Name another one, or right-click me to change what I may do.".into());
            }
            if self.list_goes_on() {
                return Err("That AI works in a window of its own, so I cannot tell when a task is done. Give me one task at a time, or name another AI.".into());
            }
            return config::open_window(&request.said);
        }
        let said = request.said.clone();
        // One more request while it works: the first may have been acted on.
        let alone = !self.working();
        let before = self.untouched.take();
        self.hand_over(request, "")?;
        self.untouched = if alone {
            Some((said, self.front))
        } else {
            before.and_then(|before| joined(before, &said, self.front))
        };
        Ok(())
    }

    /// Let the backup AI do what `failed` could not. False: there is none, or
    /// something was already done, which another AI might do twice.
    fn step_in(&mut self, failed: &str, why: &str) -> bool {
        let Some((said, asked_in)) = self.untouched.take().filter(|_| brain::is_down(why)) else {
            return false;
        };
        let Ok(settings) = config::load() else { return false };
        let Some(name) = settings.backup(&said, failed) else {
            return false;
        };
        let started = settings
            .agent(name)
            .and_then(|(name, agent)| self.wake_as(name, &agent, &settings.instructions));
        let front = std::mem::replace(&mut self.front, asked_in);
        let request = self.look_at(&said);
        self.front = front;
        if !started.unwrap_or(false) || self.hand_over(request, "").is_err() {
            return false;
        }
        self.show(
            State::Thinking,
            format!("{failed} is not available now, so {name} does this."),
        );
        true
    }

    /// Learn from what the AI does for this request, and tell it what worked before.
    fn watch(&mut self, said: &str, app: Option<&str>, learned: &mut String, goes_on: bool) {
        let Some(app) = app else {
            self.practice.is_over();
            return self.doing = None;
        };
        let before = self.doing.take();
        let mut doing = match before {
            Some(mut d) if goes_on => {
                d.goes_on(said, app);
                d
            }
            // One more on top, or the answer to a question, is no task.
            before => {
                let mut d = Doing::new(said, app, &platform::title(app).unwrap_or_default());
                if before.is_some() || self.answer.contains('?') {
                    d.mix();
                }
                d
            }
        };
        let memory = config::load().map(|c| c.memory()).unwrap_or_default();
        self.practice.is_wrong(&memory, said);
        *learned += &self.practice.hint(&memory, &mut doing);
        self.doing = Some(doing);
    }

    /// Tell the AI that runs. `note` says how far the user is.
    fn hand_over(&mut self, request: Request, note: &str) -> Result<(), String> {
        self.untouched = None;
        let Request { said, app, mut learned } = request;
        let goes_on = self.early.live || note == brain::DONE_SPEAKING;
        self.watch(&said, app.as_deref(), &mut learned, goes_on);
        if !self.unheard.is_empty() {
            learned += &format!(
                "\nDone without you since your last answer:\n{}\n",
                self.unheard.join("\n")
            );
            self.unheard.clear();
        }
        // What was done meanwhile can have changed the app.
        if let Some((_, names)) = self.peeked.take().filter(|(seen, _)| app.as_ref() == Some(seen))
            // The user can have chosen another mode since it was read.
            && may_peek(config::load().map(|c| c.mode))
        {
            learned += &format!("\n{CONTROLS}\n{names}");
        }
        let shown = std::mem::take(&mut self.shown);
        // The settings can have changed while it listened.
        if !shown.is_empty()
            && let Some(never) = pointed::may()
        {
            learned += &pointed::told(shown, &never);
        }
        let cut = std::mem::take(&mut self.cut);
        let asked = self.brain.as_mut().map(|b| {
            let said = config::Config::addressed(&said, &b.name);
            b.ask(&(brain::message(&said, app.as_deref(), &learned) + &cut + note))
        });
        asked.unwrap_or(Ok(())).inspect_err(|_| self.brain = None)
    }

    /// Hand over a part of a request that is still being spoken. False: it has to wait.
    fn part(&mut self, request: Request) -> bool {
        let speaks = self.talk.on || self.talk.reading;
        if !speaks || !self.next.is_empty() || !self.early.left.is_empty() || !self.wake(&request.said).unwrap_or(false)
        {
            return false;
        }
        if !self.brain.as_ref().is_some_and(|b| b.hears_parts && !b.is_away()) {
            return false;
        }
        self.shown = self.pointed.take(None);
        self.early.live = self.hand_over(request, brain::STILL_SPEAKING).is_ok();
        self.early.live
    }

    /// All is said, and the AI is already at the first parts.
    fn finish(&mut self, rest: &str) {
        let told = match (rest, self.brain.as_mut()) {
            ("", Some(b)) => b.ask(brain::DONE_SPEAKING),
            ("", None) => Err("The AI closed. Ask again.".into()),
            _ => {
                self.note_asked(rest);
                let request = self.look_at(rest);
                self.wake(rest)
                    .and_then(|_| self.hand_over(request, brain::DONE_SPEAKING))
            }
        };
        match told {
            Ok(()) => self.show(State::Thinking, rest),
            Err(e) => self.show(State::Stopped, e),
        }
    }

    fn stop(&mut self) {
        let listened = self.hands_free.take().is_some();
        if self.talk.stop() || listened {
            self.voice.cancel();
        }
        self.halt();
    }

    /// End the work, but go on listening when hands-free.
    fn halt(&mut self) {
        self.orders.stop();
        self.end_live();
        self.download = None;
        self.phone = phone::Watch::default();
        // Dropping it ends it, and with it the sharing.
        (self.brain, self.doing, self.untouched) = (None, None, None);
        (self.given_up, self.every) = (None, None);
        self.due.clear();
        self.cut.clear();
        self.practice.is_over();
        if self.quick.as_ref().is_some_and(|q| q.busy) {
            self.quick = None;
        }
        for q in self.questions.drain(..) {
            let _ = q.reply.send(false);
        }
        self.typing = None;
        self.unmark();
        self.early = Early::default();
        self.next.clear();
        self.show(
            State::Stopped,
            match crew::waiting() + until::stop() {
                0 => "Nothing else will happen.",
                // It is about something else, and can have been lined up hours ago.
                _ => "Stopped. What waits for something stays; say \u{201c}forget what waits\u{201d} to drop it.",
            },
        );
    }

    fn answer(&mut self, yes: bool) {
        if let Some(q) = self.questions.pop_front() {
            let _ = q.reply.send(yes);
            self.refused |= !yes && q.ours;
        }
        if let Some(next) = self.questions.front_mut() {
            next.since = Instant::now();
        }
        self.show(State::Thinking, "");
    }

    /// Take in everything that happened since the last frame.
    fn catch_up(&mut self) {
        while let Ok(e) = self.keys.try_recv() {
            match e.state {
                HotKeyState::Pressed => {
                    self.hold();
                    self.by_key = self.talk.on;
                }
                HotKeyState::Released => self.let_go(),
            }
        }
        if let Some(why) = self.live.as_mut().and_then(live::Running::over) {
            self.live = None;
            // Nobody waits for the answer to what it asked.
            self.questions.retain(|q| !q.ours);
            self.unmark();
            self.show(State::Stopped, format!("Live is off. {why}"));
        }
        // The library learns of a release from a timer that never fires while the
        // orb redraws, which would leave the microphone open.
        if self.by_key && !desk::held(self.key) {
            self.let_go();
        }
        while let Ok((take, h)) = self.voice.heard.try_recv() {
            if take == TRY {
                if let (Heard::Failed(e), Some(g)) = (h, &mut self.guide) {
                    g.mic = Some(e);
                }
                continue;
            }
            if take > OPEN {
                if self.hands_free == Some(take) {
                    self.overhear(h);
                }
                continue;
            }
            if take != self.talk.take {
                continue;
            }
            if let Some(sent) = self.answering {
                self.hear_answer(take, sent, h);
                continue;
            }
            match h {
                Heard::Live if self.talk.on => self.show(State::Listening, "Speak now"),
                Heard::Live => {}
                Heard::Loading(n) => self.show(
                    State::Thinking,
                    format!("Getting the speech model, only this once: {n}%"),
                ),
                Heard::Part(t) => {
                    self.early.waiting.push_back(t);
                    self.go_on();
                }
                Heard::Text(t) if self.talk.finish(take) => {
                    self.early.rest = Some(t);
                    self.shown = self.pointed.take(None);
                    self.go_on();
                }
                Heard::Failed(e) if self.talk.finish(take) => {
                    // The AI must not go on with half a request.
                    if self.early.live {
                        self.stop();
                    }
                    self.show(State::Idle, e);
                }
                Heard::Text(_) | Heard::Failed(_) => {}
            }
        }
        while let Ok(n) = self.news.try_recv() {
            self.hear(n);
        }
        self.hear_crew();
        while let Ok((id, said)) = self.answers.1.try_recv() {
            let (answer, taken) = match said {
                Said::Last(answer, taken) => (answer, taken),
                Said::Away(n, of) => {
                    // The answer can be there already, while it saves what it learned.
                    let is_quiet = !self.talk.on && self.state != State::Done;
                    if is_quiet && self.brain.as_ref().is_some_and(|b| b.id == id && b.is_away()) {
                        let what = format!("{NO_ANSWER} Trying again, {n} of {of}. Esc twice stops it.");
                        self.show(State::Thinking, what);
                    }
                    self.run_past();
                    continue;
                }
                Said::Early(a) => {
                    if !self.early.live && self.brain.as_ref().is_some_and(|b| b.id == id) {
                        self.show(State::Done, shorten(&a));
                        (self.answer, self.crew_said) = (a, String::new());
                    }
                    continue;
                }
            };
            if self.quick.as_ref().is_some_and(|q| q.id == id) {
                self.quick_answered(answer);
                continue;
            }
            // Another id: it was stopped, and that is on show already.
            let Some(b) = self.brain.as_mut().filter(|b| b.id == id) else {
                continue;
            };
            let asked = b.busy;
            b.answered(taken);
            match answer {
                // Not the last word: more was said meanwhile, or is being said.
                Ok(a) if b.busy || self.early.live => {
                    (self.answer, self.crew_said) = (a, String::new());
                    // One of them is done, and nobody knows which: neither is given to another AI.
                    (self.untouched, self.left) = (None, None);
                }
                Ok(a) => {
                    self.left = None;
                    self.dock();
                    self.show(State::Done, shorten(&a));
                    if let Some(g) = &mut self.guide {
                        g.did();
                    }
                    let settings = config::load();
                    // Not over the user, who may be answering a question.
                    if let Ok(c) = &settings
                        && c.speak
                        && !self.talk.on
                    {
                        self.speaker.say(&a, &c.voice);
                    }
                    if let Some(doing) = self.doing.take().filter(|_| !a.contains('?')) {
                        let memory = settings.map(|c| c.memory()).unwrap_or_default();
                        if let Some(next) = self.practice.done(&memory, doing) {
                            self.show(State::Done, format!("{}\n{next}", shorten(&a)));
                        }
                    }
                    // The tasks after it can build on what was not done.
                    if (self.refused || self.undone) && self.list_goes_on() {
                        self.fail(&a);
                    }
                    (self.answer, self.crew_said) = (a, String::new());
                }
                Err(e) => {
                    let failed = self.brain.take().map(|b| b.name.clone()).unwrap_or_default();
                    self.doing = None;
                    if asked && !self.step_in(&failed, &e) {
                        self.goal = None;
                        self.fail(&e);
                    }
                }
            }
        }
        for b in [&mut self.brain, &mut self.quick] {
            if b.as_ref().is_some_and(Brain::is_stale) {
                *b = None;
            }
        }
        while self
            .questions
            .front()
            .is_some_and(|q| q.sent.elapsed().as_secs() >= ASK_SECONDS)
        {
            self.answer(false);
        }
        self.settle();
        self.watch_escape();
        // After Esc, which can still stop an update.
        self.hear_updates();
        self.pointed
            .follow(self.talk.on || self.hands_free.is_some(), pointed::may);
        self.front = desk::front().or(self.front);
    }

    /// Do the next command of a request that is being spoken, or its rest.
    fn go_on(&mut self) {
        while !self.early.running
            && let Some(said) = self.early.waiting.pop_front()
        {
            if self.early.holds(&said) {
                continue;
            }
            crate::platform::let_others_show();
            let request = self.look_at(&said);
            let message = self.for_quick(&request);
            let can = request.app.is_some() && self.next.is_empty() && !self.working() && self.needs_no_ai(&request);
            if can && self.wake_quick().and_then(|q| q.ask(&message)).is_ok() {
                self.given = Some(request);
                self.early.running = true;
                self.note_asked(&said);
            } else if self.part(request) {
                self.note_asked(&said);
            } else {
                self.early.left.push(said);
            }
        }
        let Some(rest) = self.early.end() else { return };
        if std::mem::take(&mut self.early.live) {
            self.finish(&rest);
        } else if !rest.is_empty() {
            self.submit(&rest, false);
        }
    }

    fn quick_answered(&mut self, answer: Result<String, String>) {
        if let Some(app) = self.peeking.take() {
            // Later than the request it was for, it is of no use.
            if let Ok(names) = answer
                && (self.talk.on || self.talk.reading)
            {
                self.peeked = Some((app, names));
            }
            return;
        }
        let Some(q) = self.quick.as_mut() else { return };
        // It closed on its own; the next request starts another.
        if !q.busy {
            self.quick = None;
            return;
        }
        q.answered(u32::MAX);
        let Some(request) = self.given.take() else { return };
        let early = std::mem::take(&mut self.early.running);
        match answer {
            Ok(a) if self.every.is_some() && a == instant::NOT_DONE => {
                self.not_repeated(&request.said, "it was stopped, or not allowed");
            }
            Ok(mut a) => {
                let ends = a == instant::NOT_DONE && self.list_goes_on();
                self.dock();
                self.practice.is_over();
                if let Some(said) = self.given_up.take() {
                    a += &format!(" Your AI could not be reached, so this was not done: \u{201c}{said}\u{201d}.");
                }
                self.unheard.push(format!("The user said: {}. {a}", request.said));
                if self.unheard.len() > KEPT {
                    self.unheard.remove(0);
                }
                self.peeked = None;
                let state = if self.talk.on { State::Listening } else { State::Done };
                let praise = self.guide.as_mut().and_then(Guide::did);
                self.show(state, praise.map_or_else(|| shorten(&a), String::from));
                // A question of the AI's still waits for its answer.
                if self.every.take().is_none() {
                    (self.answer, self.crew_said) = (a, String::new());
                }
                if ends {
                    self.fail(instant::NOT_DONE);
                }
            }
            Err(tried) if early => {
                if !tried.is_empty() {
                    self.unheard.push(format!("Tried while the user spoke:\n{tried}"));
                }
                let said = request.said.clone();
                if !self.part(request) {
                    self.early.left.push(said);
                }
            }
            Err(tried) if self.every.is_some() => {
                let why = match instant::stopped_at(&tried) {
                    Some(line) => format!("the steps stopped at: {line}"),
                    None if tried.is_empty() => "it did not work".into(),
                    None => tried,
                };
                self.not_repeated(&request.said, &why);
            }
            Err(tried) => {
                if let Some(said) = &self.given_up {
                    self.unheard
                        .push(format!("The user asked this first, and it was not done: {said}"));
                }
                if !tried.is_empty() {
                    self.unheard
                        .push(format!("Tried for this request, by the steps you learned:\n{tried}"));
                }
                let what = match instant::stopped_at(&tried) {
                    Some(line) => format!("The steps I know stopped at: {line}. Now your AI does it."),
                    None => request.said.clone(),
                };
                self.show(State::Thinking, what);
                match self.start_ai(request) {
                    Ok(()) => self.ask_first(),
                    Err(e) => self.fail(&e),
                }
            }
        }
        if early {
            self.go_on();
        }
    }

    /// What a session says.
    fn hear(&mut self, n: News) {
        if let Some((undone, sent)) = n.undone {
            if n.by_orb && !n.no_ai && link::is_about(sent, self.began, link::now_ms()) {
                self.undone = undone;
            }
            return;
        }
        if !n.did.is_empty() {
            if !n.private {
                diary::note(None, What::Did(n.text.clone(), n.did.clone(), !n.no_ai));
            }
            // What was done without the AI can be heard after it was asked.
            if !n.no_ai {
                self.untouched = None;
            }
            for line in &n.did {
                let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
                let text = match verb {
                    "wait" | "scroll" | "check" => continue,
                    "type" => serde_json::from_str(rest).ok(),
                    // One step takes back one stroke, so several are for the AI.
                    "draw" | "curve" if !rest.contains('|') => Some(String::new()),
                    // It can have sent what was typed, and that cannot be undone.
                    _ => None,
                };
                self.changed = text.map(|t| (n.text.clone(), t));
            }
            if let Some(d) = self.doing.as_mut().filter(|_| !n.no_ai) {
                d.did(&n.text, if n.private { vec![NOT_KEPT.into()] } else { n.did });
            }
            return;
        }
        if let Some(reply) = n.reply {
            let now = Instant::now();
            return self.questions.push_back(Question {
                reply,
                text: n.text,
                ours: n.by_orb,
                since: now,
                sent: now,
            });
        }
        match n.state {
            State::Acting => {
                if !n.no_ai {
                    self.untouched = None;
                }
                self.tap = 1.0;
                self.acted = Some(Instant::now());
                self.goal = n.at.map(|[x, y]| vec2(x, y)).or(self.goal);
                self.ring = n.ring.map(|r| (r, Instant::now()));
                self.marks = n.marks;
            }
            State::Stopped => self.unmark(),
            // It thinks again right after each line: leave that line, or the stop, on show.
            _ if matches!(self.state, State::Acting | State::Stopped) || self.talk.on => return,
            // The answer is there; it only saves what it learned.
            State::Thinking if self.state == State::Done && n.text.is_empty() => return,
            _ => {}
        }
        self.show(n.state, n.text);
    }

    fn unmark(&mut self) {
        (self.goal, self.ring) = (None, None);
        self.marks.clear();
    }

    /// The cursor comes home, unless it points at something for the user.
    fn dock(&mut self) {
        if self.ring.is_none() {
            self.goal = None;
        }
    }

    /// Move on from states that end by themselves.
    fn settle(&mut self) {
        let quiet = self.since.elapsed();
        // The user's own click is the end of being shown where; the first moment
        // can still hold the click that asked for it.
        let clicked = |since: Instant| {
            cfg!(any(windows, target_os = "macos")) && since.elapsed().as_millis() > 500 && desk::button_down()
        };
        if self.ring.is_some_and(|(_, t)| t.elapsed() > POINTS || clicked(t)) {
            self.unmark();
        }
        match self.state {
            State::Acting if quiet > Duration::from_millis(1500) => {
                self.dock();
                self.show(State::Thinking, "");
            }
            State::Thinking if self.text.starts_with(NO_ANSWER) && !self.brain.as_ref().is_some_and(Brain::is_away) => {
                self.show(State::Thinking, "");
            }
            State::Thinking
                if self.working()
                    && self.live.is_none()
                    && quiet > LONG_WAIT
                    && self.text != STILL_WORKING
                    && !self.brain.as_ref().is_some_and(Brain::is_away) =>
            {
                self.show(State::Thinking, STILL_WORKING);
            }
            State::Thinking if !self.working() && self.download.is_none() && quiet > QUIET => {
                self.show(State::Idle, "")
            }
            State::Stopped | State::Done | State::Idle
                if (self.state != State::Idle || !self.text.is_empty()) && quiet > reading_time(&self.text) =>
            {
                // What it said can be about something else than what it still does.
                let is_on = self.state != State::Idle && self.working();
                self.show(if is_on { State::Thinking } else { State::Idle }, "");
            }
            _ => {}
        }
    }

    fn watch_escape(&mut self) {
        let down = desk::escape_down();
        if down && !self.escape.0 {
            let twice = self.escape.1.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
            if twice {
                self.speaker.hush();
            }
            if twice {
                // A mouse button that is still down starts nothing any more.
                self.press.is_used();
            }
            if twice
                && (self.has_work()
                    || self.download.is_some()
                    || self.talk.on
                    || self.talk.reading
                    || !self.questions.is_empty())
            {
                self.stop();
            } else if twice && self.hands_free.is_some() {
                self.flip_hands_free();
            }
            self.escape.1 = Some(Instant::now());
        }
        self.escape.0 = down;
    }

    /// A click on the orb took the keyboard; the user's own window gets it back.
    fn give_back(&self) {
        if let Some(w) = self.front.filter(|_| desk::front().is_none()) {
            desk::give_back(w);
        }
    }

    fn mood_state(&self) -> State {
        if let Some(s) = self.guide.as_ref().and_then(Guide::state) {
            return s;
        }
        match self.state {
            _ if !self.questions.is_empty() => State::Asking,
            State::Idle | State::Thinking if self.live.is_some() => State::Listening,
            // The microphone is open, so it must look like it.
            State::Idle if self.hands_free.is_some() => State::Listening,
            s => s,
        }
    }

    fn toggle_typing(&mut self, ctx: &Context) {
        if self.in_pages() {
            return;
        }
        if self.live.is_some() {
            return self.end_live();
        }
        self.typing = self.typing.is_none().then(String::new);
        self.peeked = None;
        if self.typing.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        } else {
            self.give_back();
        }
    }

    /// Let the orb follow the mouse. Windows' own way to drag a window keeps
    /// every later click when the button is up before it starts.
    fn grab(&mut self, ctx: &Context) {
        // Where it was pressed, or it would trail behind a quick hand.
        let at = ctx.input(|i| i.pointer.press_origin());
        match desk::pointer().and(at) {
            Some(at) => self.held_at = Some(at.to_vec2() * scale(ctx)),
            None => ctx.send_viewport_cmd(ViewportCommand::StartDrag),
        }
    }

    fn follow_mouse(&mut self) {
        if !desk::button_down() {
            self.held_at = None;
        }
        if let Some((held, at)) = self.held_at.zip(desk::pointer()) {
            desk::place(TITLE, (Vec2::from(at) - held).into(), None);
        }
    }

    /// How far from its middle the orb takes the mouse.
    fn reach(&self) -> f32 {
        (self.round + 8.0).max(20.0)
    }

    fn orb_ui(&mut self, ui: &mut Ui, orb: Pos2) {
        let r = ui.interact(
            Rect::from_center_size(orb, Vec2::splat(2.0 * self.reach())),
            ui.id().with("orb"),
            Sense::click_and_drag(),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Hold to talk, click to type"));
        let down = r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
        self.press.used &= down;
        let moved = ui.input(|i| {
            let way = i.pointer.press_origin().zip(i.pointer.latest_pos());
            way.map_or(0.0, |(a, b)| a.distance(b))
        });
        // Only what this press started ends with a drag, not what is said by shortcut.
        let listens = self.talk.on && !self.by_key;
        match (self.press.since, down) {
            (None, true) if ui.input(|i| i.pointer.primary_pressed()) => {
                self.press.begin();
            }
            (Some(t), true) if is_drag(moved, t.elapsed(), listens) && desk::button_down() => {
                self.press.since = None;
                if listens {
                    let request = self.answering.is_none();
                    if request && (self.early.live || self.early.running) {
                        // Nothing may go on with half a request.
                        self.stop();
                    } else {
                        self.talk.stop();
                        self.voice.cancel();
                        if request {
                            self.early = Early::default();
                        }
                        if self.questions.is_empty() {
                            self.show(if self.working() { State::Thinking } else { State::Idle }, "");
                        }
                    }
                    self.give_back();
                }
                if self.press.flipped_to.take() == Some(self.hands_free) && t.elapsed() < Duration::from_secs(1) {
                    let typing = self.typing.take();
                    self.flip_hands_free();
                    self.typing = typing;
                }
                self.grab(ui.ctx());
            }
            (Some(t), true) if self.press.listens(t.elapsed()) && !self.talk.on => {
                let was_live = self.live.is_some();
                self.hold();
                self.press.flipped_to = (self.press.used && !was_live).then_some(self.hands_free);
            }
            (Some(t), false) => {
                self.press.since = None;
                if self.talk.on {
                    self.let_go();
                    self.give_back();
                } else if t.elapsed() <= HOLD && (self.questions.is_empty() || self.live.is_some()) {
                    self.toggle_typing(ui.ctx());
                }
            }
            // A quick click can start and end between two frames.
            (None, false) if r.clicked() && (self.questions.is_empty() || self.live.is_some()) => {
                self.toggle_typing(ui.ctx())
            }
            _ => {}
        }
        r.context_menu(|ui| {
            if let Some((v, _)) = &self.newer
                && ui.button(format!("Update to {v}")).clicked()
            {
                self.update_us();
                ui.close();
            }
            if ui.button("Copy the last answer").clicked() {
                let crew = !self.crew_said.is_empty();
                ui.ctx()
                    .copy_text(if crew { &self.crew_said } else { &self.answer }.clone());
                ui.close();
            }
            if self.live.is_some() {
                if ui.button("End Live").clicked() {
                    self.end_live();
                    ui.close();
                }
            } else {
                ui.menu_button("Live", |ui| {
                    for k in &KINDS {
                        if ui.button(k.label).clicked() {
                            self.go_live(k);
                            ui.close();
                        }
                    }
                    ui.label("It sees your whole screen and hears you\nuntil you end it. It asks before it starts.");
                });
            }
            ui.menu_button("Before it acts", |ui| {
                let now = config::raw().map_or(String::new(), |v| v["mode"].as_str().unwrap_or("ask").into());
                for (mode, label) in config::MODES {
                    if ui.radio(now == mode, label).clicked() {
                        if now != mode {
                            self.set_mode(mode, label);
                        }
                        ui.close();
                    }
                }
                ui.label("\"Don't ask\" also pays, sends and deletes.");
            });
            if ui.button("Settings").clicked() {
                self.open_settings(&[]);
                ui.close();
            }
            if self.guide.is_none() && ui.button("Show me how it works").clicked() {
                self.start_guide();
                ui.close();
            }
            if ui.button("Stop").clicked() {
                self.stop();
                ui.close();
            }
            if ui.button("Quit").clicked() {
                self.stop();
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }

    /// The words next to the orb. Gives their place when something there can be clicked.
    fn words(&mut self, ui: &mut Ui, orb: Pos2) -> Option<Rect> {
        if self.in_pages() {
            let accent = self.mood.accent();
            let (place, go) = self.guide.as_mut()?.page(ui, orb, accent);
            if let Some(go) = go {
                self.go(go);
            }
            return Some(place);
        }
        let question = self.questions.front().map(|q| (q.text.clone(), q.since));
        let free = self.state == State::Idle && self.text.is_empty() && self.typing.is_none() && question.is_none();
        let cue = self.guide.as_ref().filter(|_| free).and_then(Guide::cue);
        let newer = self
            .newer
            .as_ref()
            .filter(|(_, tells)| *tells && free && self.guide.is_none());
        let newer = newer.map(|(v, _)| v.clone());
        self.offered = newer.as_ref().map(|_| self.offered.unwrap_or_else(Instant::now));
        let offer = newer
            .as_ref()
            .map(|v| format!("SpaceLaunch {v} is here. You have {}.", env!("CARGO_PKG_VERSION")));
        let typing = self.typing.is_some() && question.is_none();
        let live = self.live.as_ref().map(|l| match l.is_on {
            true => format!("Live: {} sees your screen and hears you", l.company),
            false => "Live is starting".into(),
        });
        let title = match self.mood_state() {
            _ if live.is_some() && question.is_none() => live.as_deref().unwrap_or_default(),
            // Why the request that is still there was not taken.
            _ if typing && self.state != State::Stopped => "",
            _ if cue.is_some() => cue.as_ref().map_or("", |c| c.0.as_str()),
            State::Idle | State::Done => "",
            State::Listening if self.state == State::Idle => "",
            State::Listening => "Listening",
            State::Thinking if self.download.is_some() && !self.working() => "Updating",
            State::Thinking => "Thinking",
            State::Acting => "Working",
            State::Asking if self.talk.on => "Say yes or no",
            State::Asking => "Needs your yes",
            State::Stopped => "Stopped",
        };
        let body = question.as_ref().map_or(self.text.as_str(), |q| q.0.as_str());
        let body = match &cue {
            Some(c) => c.1,
            None if typing && self.state != State::Stopped => "",
            None if self.live.is_some() && body.is_empty() => {
                "Click me, press Esc twice or say \u{201c}stop live\u{201d} to end it."
            }
            None => offer.as_deref().unwrap_or(body),
        };
        let answers = question.is_some() || typing || cue.is_some() || newer.is_some();
        if title.is_empty() && body.is_empty() && !answers {
            return None;
        }
        let p = ui.painter().clone();
        let lay = |text: &str, size: f32, c: Color32| {
            let font = FontId::proportional(size);
            let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, c, TEXT_WIDTH - 24.0);
            job.halign = egui::Align::Center;
            p.layout_job(job)
        };
        let title = lay(title, 13.0, Color32::from_white_alpha(190));
        let body = lay(body, if body.len() > 120 { 14.0 } else { 17.0 }, Color32::WHITE);
        // A yes must cover all of the question, so a long one scrolls.
        let long = question
            .as_ref()
            .filter(|_| body.size().y > TALLEST)
            .map(|q| q.0.clone());
        let tall = |g: &egui::Galley| {
            if g.text().is_empty() {
                0.0
            } else {
                g.size().y.min(TALLEST) + 4.0
            }
        };
        let height = tall(&title) + tall(&body) + if answers { 50.0 } else { 0.0 };
        let gap = 92.0 + (ROUND.0 * (self.look.size - 1.0)).max(0.0);
        let top = if self.below { orb.y + gap } else { orb.y - gap - height };
        let area = Rect::from_min_size(pos2(orb.x - TEXT_WIDTH / 2.0, top), vec2(TEXT_WIDTH, height));
        // Typing has a field of its own to stand on.
        if tall(&title) + tall(&body) > 0.0 {
            let least = match newer {
                // The field stands on it.
                _ if typing => 332.0,
                Some(_) => 300.0,
                None if answers => 200.0,
                None => 0.0,
            };
            let text = if long.is_some() {
                TEXT_WIDTH
            } else {
                title.size().x.max(body.size().x)
            };
            let size = vec2(text.max(least), height) + vec2(32.0, 20.0);
            let ease = |name, to| ui.ctx().animate_value_with_time(egui::Id::new(name), to, 0.12);
            let size = vec2(ease("words wide", size.x), ease("words high", size.y));
            // It grows away from the orb.
            let near = if self.below {
                area.top() - 10.0
            } else {
                area.bottom() + 10.0
            };
            let middle = near + size.y / 2.0 * if self.below { 1.0 } else { -1.0 };
            let sheet = Rect::from_center_size(pos2(orb.x, middle), size);
            p.rect_filled(sheet, CornerRadius::same(14), Color32::from_black_alpha(217));
        }
        let mut y = area.top();
        for g in [title, body] {
            let h = tall(&g);
            if let Some(text) = long.as_ref().filter(|_| g.size().y > TALLEST) {
                let place = Rect::from_min_size(pos2(area.left(), y), vec2(TEXT_WIDTH, TALLEST));
                ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
                    egui::ScrollArea::vertical()
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(text).size(14.0).color(Color32::WHITE))
                        });
                });
            } else {
                p.galley(pos2(orb.x, y), g, Color32::WHITE);
            }
            y += h;
        }
        let row = area.bottom() - 20.0;
        if let Some((_, since)) = question {
            let button = |label: &str, text: Color32, fill: Color32| {
                Button::new(egui::RichText::new(label).size(15.0).color(text))
                    .fill(fill)
                    .corner_radius(CornerRadius::same(19))
            };
            let place = |dx: f32| Rect::from_center_size(pos2(orb.x + dx, row), vec2(92.0, 38.0));
            let yes = ui.put(place(-52.0), button("Allow", Color32::from_gray(17), Color32::WHITE));
            let no = ui.put(place(52.0), button("No", Color32::WHITE, Color32::from_gray(45)));
            if since.elapsed() > TOO_SOON {
                let yes = yes.clicked();
                if yes || no.clicked() {
                    self.answer(yes);
                    self.give_back();
                }
            }
        } else if cue.is_some() {
            let skip = Button::new(egui::RichText::new("Skip practice").size(15.0).color(Color32::WHITE))
                .fill(Color32::from_gray(45))
                .corner_radius(CornerRadius::same(17));
            let place = Rect::from_center_size(pos2(orb.x, row), vec2(130.0, 34.0));
            if ui.put(place, skip).clicked() {
                self.go(Go::To(Step::Ready));
            }
        } else if let Some(v) = newer {
            let installs = updates::way() == Some(Way::Installer);
            let all = [
                (if installs { "Install now" } else { "Download" }, -97.0, 106.0, true),
                ("What's new", 14.0, 100.0, false),
                ("Later", 109.0, 74.0, false),
            ];
            for (n, (label, dx, wide, first)) in all.into_iter().enumerate() {
                let (text, fill) = match first {
                    true => (Color32::from_gray(17), Color32::WHITE),
                    false => (Color32::WHITE, Color32::from_gray(45)),
                };
                let button = Button::new(egui::RichText::new(label).size(15.0).color(text))
                    .fill(fill)
                    .corner_radius(CornerRadius::same(17));
                let place = Rect::from_center_size(pos2(orb.x + dx, row), vec2(wide, 34.0));
                // It comes up by itself, and a click can be on its way to what is under it.
                let is_meant = self.offered.is_some_and(|t| t.elapsed() > TOO_SOON);
                if ui.put(place, button).clicked() && is_meant {
                    match n {
                        0 => self.update_us(),
                        1 => ui.ctx().open_url(egui::OpenUrl::new_tab(updates::page(&v))),
                        _ => self.newer = Some((v.clone(), false)),
                    }
                    self.give_back();
                }
            }
        } else if let Some(text) = &mut self.typing {
            let field = Rect::from_center_size(pos2(orb.x, row), vec2(340.0, 42.0));
            let fill = match self.state {
                State::Stopped => Color32::from_gray(45),
                _ => Color32::from_black_alpha(225),
            };
            p.rect_filled(field, CornerRadius::same(21), fill);
            let edit = TextEdit::singleline(text)
                .hint_text("Type a request")
                .font(FontId::proportional(16.0))
                .text_color(Color32::WHITE)
                .frame(false);
            ui.put(field.shrink2(vec2(18.0, 9.0)), edit).request_focus();
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                self.typing = None;
                self.give_back();
            } else if ui.input(|i| i.key_pressed(Key::Enter)) && !text.trim().is_empty() {
                let text = std::mem::take(text);
                self.shown.clear();
                if self.submit(&text, false) {
                    self.typing = None;
                    self.give_back();
                } else {
                    self.typing = Some(text);
                }
            }
        }
        answers.then_some(area)
    }

    /// Step the springs; gives the window's corner, in pixels.
    fn move_on(&mut self, ctx: &Context, corner: Vec2, k: f32, dt: f32) -> Spring {
        let size = self.size;
        let middle = |below| middle(size, below);
        let go = |spot: Vec2, below: bool| {
            let to = (spot - middle(below) * k) / k;
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(to.to_pos2()));
        };
        let place = corner + middle(self.below) * k;
        let screen = desk::screen_at(place.into());
        let Some(mut orb) = self.orb else {
            // First frame: down to where the orb starts, low in the middle.
            let spot = screen.map_or(place, |s| self.home(s, k));
            self.below = self.in_pages();
            go(spot, self.below);
            self.cursor = Spring::at(spot);
            return *self.orb.insert(Spring::at(spot));
        };
        orb.step(place, 170.0, 17.0, dt);
        if let Some(to) = self.flight {
            // The orb would leave its window if it had to catch up with it.
            orb = Spring::at(place);
            let left = to - place;
            let next = if left.length() < 4.0 || self.calm {
                self.flight = None;
                to
            } else {
                place + left * (1.0 - (-dt * 7.0).exp())
            };
            self.below = self.in_pages();
            go(next, self.below);
        }
        self.orb = Some(orb);
        match self.goal {
            Some(g) => self.cursor.step(g, 95.0, 17.0, dt),
            None => self.cursor.step(orb.at, 150.0, 20.0, dt),
        }
        // High on the screen there is no room for words above the orb.
        let resting = self.flight.is_none()
            && !self.in_pages()
            && !ctx.input(|i| i.pointer.any_down())
            && (orb.at - place).length() < 2.0;
        if resting && let Some([_, top, _, _]) = screen {
            let below = place.y - top < (SIZE.y - EDGE) * 0.6 * k;
            if below != self.below {
                self.below = below;
                go(place, below);
            }
        }
        orb
    }

    fn cursor_window(&mut self, ctx: &Context, shown: bool, pose: Pose, seconds: f32) {
        let k = scale(ctx);
        let id = ViewportId::from_hash_of("cursor");
        // Drawn on its own, and only while there is something in it: nearly always it is empty.
        // Once more after the last time, or it would stay on the screen.
        let changes = std::mem::replace(&mut self.cursor_shown, shown) || shown;
        let corner = self.cursor.at - Vec2::splat(CURSOR_SIZE / 2.0) * k;
        let mut window = window(CURSOR_TITLE, Vec2::splat(CURSOR_SIZE)).with_mouse_passthrough(true);
        if (changes || self.flown < 3) && !desk::place(CURSOR_TITLE, corner.into(), None) {
            window = window.with_position((corner / k).to_pos2());
        }
        let (liquid, mood) = (self.liquid.clone(), self.mood.clone());
        ctx.show_viewport_deferred(id, window, move |ctx, _| {
            // This monitor may scale differently from the orb's.
            let middle = CURSOR_SIZE / 2.0 * k / scale(ctx);
            let pose = Pose {
                orb: NOWHERE,
                cursor: pos2(middle, middle),
                ..pose
            };
            let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
            panel.show(ctx, |ui| {
                // A window made hidden would stay blank when shown, so it is empty instead.
                if shown {
                    liquid.draw(ui.painter(), ui.max_rect(), &mood, pose);
                    paint::cursor(ui.painter(), &mood, pose, seconds);
                }
            });
        });
        if changes {
            ctx.request_repaint_of(id);
        }
    }

    /// Open only while there are marks.
    fn marks_window(&self, ctx: &Context) {
        if self.marks.is_empty() {
            return;
        }
        let k = scale(ctx);
        let [mut left, mut top, mut right, mut bottom] = paint::around(&self.marks, k);
        // Words find their place inside this window, so it ends where the screen does.
        if let Some([l, t, r, b]) = desk::whole_screen_at([(left + right) / 2.0, (top + bottom) / 2.0]) {
            (left, top, right, bottom) = (left.max(l), top.max(t), right.min(r), bottom.min(b));
        }
        let size = vec2(right - left, bottom - top).max(Vec2::splat(1.0));
        let id = ViewportId::from_hash_of("marks");
        let mut window = window(MARKS_TITLE, size / k).with_mouse_passthrough(true);
        // Each time: it is open for seconds, and black where Windows forgot this.
        desk::see_through(MARKS_TITLE);
        if !desk::place(MARKS_TITLE, [left, top], Some(size.into())) {
            window = window.with_position(pos2(left / k, top / k));
        }
        let (marks, color) = (self.marks.clone(), self.mood.light);
        ctx.show_viewport_deferred(id, window, move |ctx, _| {
            let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
            panel.show(ctx, |ui| {
                paint::marks(ui.painter(), &marks, color, [left, top], scale(ctx));
            });
        });
        // Other marks can need the same window, which would keep the old ones.
        ctx.request_repaint_of(id);
    }

    /// Clicks beside the orb belong to whatever is under this window.
    fn let_clicks_through(&mut self, ctx: &Context, pointer: Pos2, orb: Pos2, panel: Option<Rect>) {
        let busy = self.press.since.is_some() || self.held_at.is_some() || egui::Popup::is_any_open(ctx);
        self.near = pointer.distance(orb) < self.reach();
        // A click on "Allow" must never go to what is under it.
        let acts = self.questions.is_empty() && self.acted.is_some_and(|t| t.elapsed() < LET_BY);
        let ours = busy || !acts && (self.near || panel.is_some_and(|r| r.contains(pointer)));
        if ours == self.through {
            self.through = !ours;
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(self.through));
        } else if ours && !ctx.input(|i| i.pointer.has_pointer()) {
            desk::say_pointer(TITLE);
        }
    }
}

/// Whether a request may go before the one that an AI does not answer. "Press
/// Approve" after "open the March invoice" would press it in another one.
fn goes_past(knew: bool, plan: Option<&Plan>) -> bool {
    knew || matches!(plan, Some(Plan::Scroll(_) | Plan::Open(_)))
}

/// Two requests as one. None: they were said in different windows, and one AI
/// call has only one.
fn joined(first: (String, Option<isize>), said: &str, front: Option<isize>) -> Option<(String, Option<isize>)> {
    let (first, asked_in) = first;
    let both = if first == said || first.ends_with(&format!(". {said}")) {
        first
    } else {
        format!("{first}. {said}")
    };
    (asked_in == front).then_some((both, front))
}

/// Whether a request has to wait: `busy` with one before it, `more` wait already.
fn waits(busy: bool, more: bool, is_answer: bool) -> bool {
    busy || more && !is_answer
}

/// The orb's place in its window.
fn middle(size: Vec2, below: bool) -> Vec2 {
    vec2(size.x / 2.0, if below { EDGE } else { size.y - EDGE })
}

/// An empty text to practise in, never one of the user's own.
fn open_notepad() -> Result<(), String> {
    let text = std::env::temp_dir().join("SpaceLaunch practice.txt");
    // Notepad asks about a file that changes while it is open.
    if !text.exists() {
        std::fs::write(&text, "").map_err(|e| e.to_string())?;
    }
    platform::let_others_show();
    let (editor, first): (_, &[&str]) = if cfg!(windows) {
        ("notepad.exe", &[])
    } else if cfg!(target_os = "macos") {
        ("/usr/bin/open", &["-a", "TextEdit"])
    } else {
        ("xdg-open", &[])
    };
    Command::new(editor)
        .args(first)
        .arg(text)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Open a text editor to practise: {editor} did not start ({e})"))
}

impl eframe::App for Orb {
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        link::close();
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        self.catch_up();
        self.follow_mouse();
        self.guide_on(dt);
        self.run_next();
        self.tell_phone();
        self.restyle();
        self.give_way();
        let pace = match self.calm {
            _ if !self.look.animated => 0.0,
            true => 0.15,
            false => 1.0,
        };
        self.mood.step(self.mood_state(), self.voice.level(), dt, pace);
        self.tap *= (-dt * 7.0).exp();

        let k = scale(ctx);
        let Some(window) = ctx.input(|i| i.viewport().inner_rect) else {
            return ctx.request_repaint();
        };
        let corner = window.min.to_vec2() * k;
        let orb = self.move_on(ctx, corner, k, dt);
        let away = (self.cursor.at - orb.at).length() / k;
        let out = (away / 60.0).min(1.0);
        let seconds = ctx.input(|i| i.time) as f32;
        self.round += (self.wanted_round() - self.round) * (1.0 - (-dt * 4.0).exp());
        let breath = match self.mood_state() {
            _ if self.calm || !self.look.animated => 0.0,
            State::Asking => (seconds * 4.2).sin() * 2.6,
            _ => (seconds * 1.4).sin(),
        };
        let here = |v: Vec2| ((v - corner) / k).to_pos2();
        let pose = Pose {
            orb: here(orb.at),
            cursor: here(self.cursor.at),
            speed: orb.speed / k,
            orb_r: self.round + breath * self.round / ROUND.0 - out * 3.0,
            out,
            tap: self.tap,
            ring: self.ring.map(|(r, _)| r / k),
        };
        // Near the orb its own window draws the cursor, further away a small one does.
        let far = away > 105.0;
        let mut panel = None;
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            let p = ui.painter().clone();
            let mut pose = pose;
            if far {
                pose.cursor = NOWHERE;
            }
            self.liquid.draw(&p, ui.max_rect(), &self.mood, pose);
            let is_dot = self.round < ROUND.0 * 0.5;
            if self.look.animated && !is_dot {
                paint::orbits(&p, &self.mood, pose);
            }
            if let Some(n) = self.guide.as_ref().and_then(Guide::loading) {
                paint::progress(&p, &self.mood, pose, n as f32 / 100.0);
            }
            if self.live.is_some() {
                paint::live(&p, pose);
            }
            if self.hands_free.is_some() && self.mood_state() != State::Listening {
                paint::open_mic(&p, pose);
            }
            if !(far || is_dot && away < 1.0) {
                paint::cursor(&p, &self.mood, pose, seconds);
            }
            self.orb_ui(ui, pose.orb);
            panel = self.words(ui, middle(self.size, self.below).to_pos2());
        });
        // Always open on Windows: a new window catches clicks for a moment, and
        // the action it flies to would find its target covered. Elsewhere it can
        // be opaque, and would hide the orb.
        if cfg!(any(windows, target_os = "macos")) || far || self.goal.is_some() {
            self.cursor_window(ctx, far, pose, seconds);
            // Windows can forget this while the window is open, and a black square covers the orb.
            if self.flown < 4 || self.flown.is_multiple_of(20) {
                desk::see_through(CURSOR_TITLE);
            }
            self.flown = self.flown.wrapping_add(1);
        } else {
            self.flown = 0;
        }
        self.marks_window(ctx);
        if let Some(at) = desk::pointer() {
            self.let_clicks_through(ctx, here(at.into()), pose.orb, panel);
        }
        let still = self.guide.is_none()
            && self.state == State::Idle
            // Esc is looked for once a picture, so not while it could stop something.
            && !self.working()
            && !self.speaker.is_speaking()
            && self.text.is_empty()
            && away < 0.5
            && self.press.since.is_none()
            && self.held_at.is_none();
        // egui takes a sixtieth of a second off, so at rest this is 25 pictures a second.
        // They are nearly all the orb costs.
        ctx.request_repaint_after(Duration::from_millis(if still { 57 } else { 32 }));
    }
}

fn shorten(s: &str) -> String {
    match s.char_indices().nth(LONGEST_ANSWER) {
        Some((i, _)) => format!("{}… (right-click me to copy it all)", &s[..i]),
        None => s.into(),
    }
}

/// Three seconds, and more for a long text.
fn reading_time(text: &str) -> Duration {
    Duration::from_millis(3000 + 60 * text.chars().count() as u64)
}

pub(crate) fn without_window(c: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(c, CREATE_NO_WINDOW);
    }
    // Its own group, so that it ends with everything it started.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(c, 0);
}

/// Whether an app may be read, and what was read sent, before the user asked for something there.
fn may_peek(mode: Result<Consent, String>) -> bool {
    mode == Ok(Consent::NoAsk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_read_of_an_app_goes_along_only_when_no_app_needs_a_yes() {
        assert!(may_peek(Ok(Consent::NoAsk)));
        for mode in [Consent::Ask, Consent::Guide, Consent::DryRun] {
            assert!(!may_peek(Ok(mode)));
        }
        assert!(!may_peek(Err("no settings".into())));
    }

    #[test]
    fn an_answer_goes_before_what_waits() {
        assert!(!waits(false, false, false), "nothing is before it");
        assert!(waits(true, false, false));
        assert!(waits(false, true, false), "in the order they were said");
        assert!(!waits(false, true, true), "the AI asked something");
    }

    #[test]
    fn only_what_builds_on_nothing_goes_before_an_ai_that_does_not_answer() {
        let past = |said: &str, learned: &str, knew| goes_past(knew, instant::plan(said, learned).as_ref());
        assert!(past("scroll down", "", false) && past("open notepad", "", false));
        assert!(
            !past("press Approve", "", false),
            "the invoice before it is not open yet"
        );
        assert!(past("press Approve", "", true));
        let learned = "\n## open approvals\n\npress \"Approvals\"\npress \"All\"\n";
        assert!(
            !past("open approvals", learned, false),
            "it was learned, and does more than open"
        );
    }

    #[test]
    fn requests_from_two_windows_are_not_joined() {
        let first = || ("select the total and copy it".to_string(), Some(1));
        let both = Some(("select the total and copy it. copy it".to_string(), Some(1)));
        assert_eq!(joined(first(), "copy it", Some(1)), both);
        assert_eq!(
            joined(both.clone().unwrap(), "copy it", Some(1)),
            both,
            "it is in there"
        );
        assert_eq!(joined(first(), "copy it", Some(2)), None);
    }

    #[test]
    fn the_rest_waits_for_the_commands_before_it() {
        let mut e = Early {
            running: true,
            rest: Some("and draw a house".into()),
            ..Default::default()
        };
        assert_eq!(e.end(), None, "a command is still being done");
        e.running = false;
        e.left.push("open visual".into());
        assert_eq!(e.end().as_deref(), Some("open visual and draw a house"));
        assert_eq!(e.end(), None, "only once");
        e.left.push("open x".into());
        assert_eq!(e.end(), None, "the user still speaks");
    }

    #[test]
    fn an_order_does_nothing_more_after_esc() {
        let mut o = Orders::default();
        let first = o.begin();
        assert_eq!(o.open, 1, "Esc twice has something to stop");
        o.stop();
        let second = o.begin();
        assert!(!o.end(first), "it came back too late");
        assert_eq!(o.open, 1);
        assert!(o.end(second) && o.open == 0);
    }

    #[test]
    fn what_follows_the_words_for_later_does_not_run_now() {
        let mut starts = vec!["In 2 hours.", "Every day at 9."];
        if cfg!(windows) {
            starts.extend(["When this is done.", "Every weekday at 9, refresh my report."]);
        }
        for start in starts {
            let mut e = Early::default();
            assert!(!e.holds("Scroll down."));
            assert!(e.holds(start), "{start}");
            assert!(e.holds("Press Publish."), "{start}: it would be pressed at once");
            e.rest = Some("And close it.".into());
            let all = e.end().unwrap();
            assert_eq!(all, format!("{start} Press Publish. And close it."));
            assert!(!start.starts_with("When") || until::heard_then(&all).unwrap().1.is_some());
            assert!(!e.holds("Scroll down."), "the next request is for now");
        }
    }

    #[test]
    #[cfg(windows)]
    fn a_whole_order_does_not_hold_back_the_next_command() {
        for mail in [
            "Email Bob saying:",
            "Write a mail to Bob Smith, subject lunch",
            "Email a@b.org.",
            "In this app, always",
        ] {
            let mut e = Early::default();
            assert!(e.holds(mail) && e.holds("Open Notepad."), "{mail}");
        }
        for whole in [
            "Tell me when this is done.",
            "Forget what waits.",
            "How much quota is left?",
        ] {
            let mut e = Early::default();
            assert!(e.holds(whole), "{whole}");
            assert!(!e.holds("Open Notepad."), "{whole}");
            assert!(e.holds("Then, press Publish."), "{whole}: that is for later");
        }
    }

    #[test]
    fn a_press_does_nothing_more_after_esc() {
        let mut p = Press::default();
        p.begin();
        assert!(p.listens(HOLD * 2) && !p.listens(HOLD / 2));
        p.flipped_to = Some(None);
        p.is_used();
        assert!(!p.listens(HOLD * 2), "still held after Esc twice");
        p.begin();
        assert_eq!(p.flipped_to, None, "the next press has nothing to take back");
    }

    #[test]
    fn a_stopped_take_never_comes_back() {
        let ms = Duration::from_millis;
        assert!(is_drag(7.0, ms(100), false) && is_drag(40.0, ms(300), true));
        assert!(!is_drag(10.0, ms(300), true), "a hand that is not quite still");
        assert!(!is_drag(200.0, ms(3000), true), "in the middle of a sentence");

        let mut t = Talk::default();
        let first = t.start().unwrap();
        assert_eq!(t.start(), None);
        assert!(t.end() && !t.end());
        assert_eq!(t.start(), None, "the words are not there yet");
        assert!(!t.stop(), "the microphone was off already");
        assert!(!t.finish(first), "stopped while its words were worked out");
        let second = t.start().unwrap();
        assert!(!t.finish(first) && t.on, "an old take does not end a new one");
        assert!(t.end() && t.finish(second) && !t.finish(second));
        assert!(t.start().is_some());
    }
}
