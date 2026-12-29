//! The first run: the orb introduces itself in the middle of the desktop, asks
//! what it needs to know, and has the user try it in a text editor.
//! The approved design this follows is design/first-run.html, layout B.

use std::net::{Ipv4Addr, TcpStream};
#[cfg(target_os = "macos")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Button, Checkbox, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, RichText, Sense,
    Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use serde_json::json;

use super::{desk, voice};
use crate::config;
use crate::link::State;
#[cfg(target_os = "macos")]
use crate::platform::access::{self, Right};

/// Large enough for the orb with the tallest page below it.
pub const SIZE: Vec2 = vec2(560.0, 705.0);
const WIDTH: f32 = 520.0;
const INK: Color32 = Color32::from_rgb(0xea, 0xf2, 0xff);
const SOFT: Color32 = Color32::from_rgb(0xa9, 0xbd, 0xdb);
const LINE: Color32 = Color32::from_rgb(0x3d, 0x54, 0x7c);
const DEEP: Color32 = Color32::from_rgb(0x16, 0x21, 0x3a);
const GOOD: Color32 = Color32::from_rgb(0x7e, 0xe2, 0xab);
/// As loud as this, for this many seconds, is a voice and not the room.
const LOUD: (f32, f32) = (0.1, 0.3);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Welcome,
    /// What macOS lets it do.
    #[cfg(target_os = "macos")]
    Access,
    Voice,
    Thinking,
    Permission,
    Practice,
    Ready,
}
use Step::*;
#[cfg(target_os = "macos")]
const STEPS: &[Step] = &[Welcome, Access, Voice, Thinking, Permission, Practice, Ready];
#[cfg(not(target_os = "macos"))]
const STEPS: &[Step] = &[Welcome, Voice, Thinking, Permission, Practice, Ready];
const MAC: bool = cfg!(target_os = "macos");

pub enum Go {
    To(Step),
    /// To the system's own page for the microphone.
    Unblock,
    #[cfg(target_os = "macos")]
    Allow(Right),
    End,
}

/// An AI app that is installed: title, name in the settings, what it uses.
type Found = (&'static str, &'static str, &'static str);
/// By the program each one is found by.
const APPS: [(&str, Found); 2] = [
    ("claude", ("Claude Code", "claude", "Uses the plan you pay for")),
    ("codex-acp", ("Codex", "codex", "Uses your ChatGPT plan")),
];
const MODES: [&str; 4] = ["ask", "no-ask", "dry-run", "guide"];

pub struct Guide {
    pub step: Step,
    since: Instant,
    /// Seconds of voice heard.
    spoke: f32,
    /// Why the microphone does not work.
    pub mic: Option<String>,
    blocked: bool,
    looked: Instant,
    /// Percent of the speech model that is here; more than 100 when it failed.
    got: Arc<AtomicU32>,
    /// Megabytes of it; None when a service is used.
    size: Option<u64>,
    found: Option<Found>,
    /// A program with models that runs on this computer.
    local: Arc<OnceLock<&'static str>>,
    ai: usize,
    mode: usize,
    /// How many things worked in the practice.
    task: usize,
    /// None: this system or this copy cannot do it.
    startup: Option<bool>,
    /// What macOS allows by now: using apps, seeing them.
    #[cfg(target_os = "macos")]
    allowed: Arc<[AtomicBool; 2]>,
}

/// Look every second what macOS allows, for as long as the guide is there.
#[cfg(target_os = "macos")]
fn watch() -> Arc<[AtomicBool; 2]> {
    let allowed: Arc<[AtomicBool; 2]> = Arc::default();
    let seen = Arc::downgrade(&allowed);
    std::thread::spawn(move || {
        loop {
            let now = access::now();
            let Some(to) = seen.upgrade() else { return };
            for (to, on) in to.iter().zip(now) {
                to.store(on, Relaxed);
            }
            if now[0] && now[1] {
                return;
            }
            drop(to);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    allowed
}

/// The row that is chosen at first, so that going on changes nothing.
fn first_choice(chosen: Option<&str>, found: Option<&str>) -> usize {
    match chosen {
        Some(config::NO_AI) => 3,
        Some(c) if found != Some(c) => 1,
        _ if found.is_some() => 0,
        _ => 1,
    }
}

impl Guide {
    /// `speech`: the model on this computer, unless a service is used.
    pub fn new(speech: Option<&'static voice::Speech>) -> Guide {
        let local = Arc::new(OnceLock::new());
        let tell = local.clone();
        std::thread::spawn(move || {
            for (port, name) in [(11434, "Ollama"), (1234, "LM Studio")] {
                let at = (Ipv4Addr::LOCALHOST, port).into();
                if TcpStream::connect_timeout(&at, Duration::from_millis(300)).is_ok() {
                    let _ = tell.set(name);
                }
            }
        });
        let now = config::raw().unwrap_or_default();
        let is_new = now.as_object().is_none_or(|n| n.is_empty());
        let chosen = now["default"].as_str();
        let mut here = APPS.iter().filter(|(p, _)| config::find_program(p).is_some());
        let first = here.clone().next();
        let found = here.find(|a| chosen == Some(a.1.1)).or(first).map(|a| a.1);
        Guide {
            step: Welcome,
            since: Instant::now(),
            spoke: 0.0,
            mic: None,
            blocked: false,
            looked: Instant::now(),
            got: speech.map_or_else(|| Arc::new(100.into()), voice::prepare),
            size: speech.map(voice::Speech::megabytes),
            ai: first_choice(chosen, found.map(|f| f.1)),
            found,
            local,
            mode: MODES.iter().position(|m| now["mode"] == *m).unwrap_or(0),
            task: 0,
            startup: desk::starts_with_system().map(|on| on || is_new),
            #[cfg(target_os = "macos")]
            allowed: watch(),
        }
    }

    pub fn turn(&mut self, to: Step) {
        (self.step, self.since) = (to, Instant::now());
        (self.spoke, self.mic, self.task) = (0.0, None, 0);
        self.blocked = to == Voice && desk::mic_blocked();
    }

    /// How the orb looks on this page.
    pub fn state(&self) -> Option<State> {
        match self.step {
            Welcome => Some(State::Idle),
            #[cfg(target_os = "macos")]
            Access => Some(State::Asking),
            Voice if self.blocked || self.mic.is_some() => Some(State::Stopped),
            Voice => Some(State::Listening),
            Thinking => Some(State::Thinking),
            Permission => Some(State::Asking),
            Practice => None,
            Ready => Some(State::Done),
        }
    }

    pub fn orb_size(&self) -> f32 {
        if matches!(self.step, Welcome | Ready) {
            54.0
        } else {
            36.0
        }
    }

    /// Percent of the speech model, while it is on its way.
    pub fn loading(&self) -> Option<u32> {
        Some(self.got.load(Relaxed)).filter(|n| *n < 100)
    }

    /// Listen to how loud it is. True: the microphone was just allowed, so try it again.
    pub fn hear(&mut self, level: f32, dt: f32) -> bool {
        if self.step != Voice {
            return false;
        }
        if level > LOUD.0 {
            self.spoke += dt;
        }
        if !self.blocked || self.looked.elapsed().as_millis() < 700 {
            return false;
        }
        self.looked = Instant::now();
        self.blocked = desk::mic_blocked();
        !self.blocked
    }

    /// What to try now, and which of how many it is. None: all is done.
    pub fn cue(&self) -> Option<(String, &'static str)> {
        let all = [
            "Hold me and say \u{201c}dictate hello from space\u{201d}",
            "Now say \u{201c}undo that\u{201d}",
            "One more. Ask \u{201c}where do I save this?\u{201d}",
        ];
        // Only an AI can answer the last one.
        let has_ai = self.ai == 0 && self.found.is_some();
        let all = &all[..if has_ai { 3 } else { 2 }];
        let cue = all.get(self.task)?;
        Some((format!("{} of {}", self.task + 1, all.len()), cue))
    }

    /// Something worked. Gives what to say about it.
    pub fn did(&mut self) -> Option<&'static str> {
        self.task += 1;
        match self.task {
            1 => Some("That\u{2019}s dictation. No AI needed."),
            2 => Some("Gone. That works right after I type or draw."),
            _ => None,
        }
    }

    /// Keep what was chosen on this page.
    pub fn save(&self) -> Result<(), String> {
        match self.step {
            Thinking => match (self.ai, self.found) {
                (0, Some((_, name, _))) => config::change(|v| v["default"] = json!(name)),
                (3, _) => config::change(|v| v["default"] = json!(config::NO_AI)),
                // Chosen in the settings window, which opens next.
                _ => Ok(()),
            },
            Permission => config::change(|v| v["mode"] = json!(MODES[self.mode])),
            _ => Ok(()),
        }
    }

    /// Leave a sign that this was not the first time, also when it was put off.
    pub fn end(&self) -> Result<(), String> {
        if let Some(on) = self.startup.filter(|_| self.step == Ready) {
            desk::start_with_system(on)?;
        }
        config::change(|v| {
            if v["mode"].is_null() {
                v["mode"] = json!(MODES[self.mode]);
            }
        })
    }

    /// A key or a model is chosen in the settings window.
    pub fn needs_settings(&self) -> bool {
        self.step == Thinking && matches!(self.ai, 1 | 2)
    }

    fn next(&self, by: isize) -> Step {
        let at = STEPS.iter().position(|s| *s == self.step).unwrap_or(0);
        STEPS[at.saturating_add_signed(by).min(STEPS.len() - 1)]
    }

    /// The page under the orb: its place, and where the user goes from here.
    pub fn page(&mut self, ui: &mut Ui, orb: Pos2, accent: Color32) -> (Rect, Option<Go>) {
        let shown = (self.since.elapsed().as_secs_f32() / 0.3).min(1.0);
        let gap = if self.orb_size() > 40.0 { 122.0 } else { 78.0 };
        let top = orb.y + gap + (1.0 - shown) * 10.0;
        let place = Rect::from_min_size(pos2(orb.x - WIDTH / 2.0, top), vec2(WIDTH, SIZE.y - top));
        let mut go = None;
        let back = ui.painter().add(Shape::Noop);
        let inner = egui::UiBuilder::new().max_rect(place.shrink2(vec2(30.0, 24.0)));
        let inside = ui.scope_builder(inner, |ui| {
            ui.set_opacity(shown);
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            go = self.fill(ui, accent);
        });
        let bottom = inside.response.rect.bottom() + 24.0;
        let sheet = Rect::from_min_max(place.min, pos2(place.right(), bottom));
        let fill = Color32::from_rgba_unmultiplied(DEEP.r(), DEEP.g(), DEEP.b(), (243.0 * shown) as u8);
        let shade = egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha((110.0 * shown) as u8),
        };
        let round = CornerRadius::same(14);
        let both = vec![
            shade.as_shape(sheet, round).into(),
            Shape::rect_filled(sheet, round, fill),
        ];
        ui.painter().set(back, Shape::Vec(both));
        (sheet, go)
    }

    fn fill(&mut self, ui: &mut Ui, accent: Color32) -> Option<Go> {
        match self.step {
            Welcome => {
                let text = "I open, click and type in your apps, so you don\u{2019}t have to. Setting up takes about two minutes.";
                head(ui, "Hold me and say what you want", text);
                self.ways(ui, "Get started", true, Go::To(self.next(1)))
            }
            #[cfg(target_os = "macos")]
            Access => {
                let on = [0, 1].map(|i| self.allowed[i].load(Relaxed));
                let next = [Right::Control, Right::See].into_iter().find(|r| !on[*r as usize]);
                let text = if next.is_some() {
                    "macOS asks you to allow two things. Turn on SpaceLaunch in the list that opens. If macOS wants to reopen me, let it."
                } else {
                    "I can use your apps now. You can change this in System Settings, under Privacy & Security."
                };
                head(ui, "Let me use your apps", text);
                let rows = [
                    ("Accessibility", "To press, type and scroll for you, and to hear Esc"),
                    (
                        "Screen & System Audio Recording",
                        "To see the app you are using. I never record sound",
                    ),
                ];
                let wide = ui.max_rect().x_range();
                for ((title, text), on) in rows.into_iter().zip(on) {
                    let (r, row) = ui.allocate_exact_size(vec2(wide.span(), 58.0), Sense::hover());
                    let note = if on { "Allowed" } else { "Not yet" };
                    let said = format!("{title}: {note}");
                    row.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &said));
                    let p = ui.painter();
                    p.hline(wide, r.top(), Stroke::new(1.0_f32, LINE));
                    let (left, plain) = (r.left() + 6.0, FontId::proportional);
                    p.text(pos2(left, r.top() + 9.0), Align2::LEFT_TOP, title, strong(16.0), INK);
                    p.text(pos2(left, r.top() + 31.0), Align2::LEFT_TOP, text, plain(14.0), SOFT);
                    let end = pos2(r.right() - 6.0, r.top() + 12.0);
                    p.text(end, Align2::RIGHT_TOP, note, plain(13.0), if on { GOOD } else { SOFT });
                }
                ui.painter().hline(wide, ui.cursor().top(), Stroke::new(1.0_f32, LINE));
                ui.add_space(20.0);
                let Some(right) = next else {
                    return self.ways(ui, "Continue", true, Go::To(self.next(1)));
                };
                let button = match right {
                    Right::Control => "Allow Accessibility",
                    _ => "Allow Screen Recording",
                };
                let go = self.ways(ui, button, true, Go::Allow(right));
                let later = RichText::new("Continue without it. I can\u{2019}t use your apps until it is on.");
                let later = Button::new(later.size(14.0).color(SOFT)).frame(false);
                if ui.add(later).clicked() {
                    return Some(Go::To(self.next(1)));
                }
                go
            }
            Voice if self.blocked => {
                let (title, text, button) = if MAC {
                    (
                        "macOS is blocking the microphone",
                        "In System Settings, under Privacy & Security, Microphone, turn on SpaceLaunch. I\u{2019}ll notice when it\u{2019}s on.",
                        "Open System Settings",
                    )
                } else {
                    (
                        "Windows is blocking the microphone",
                        "In Windows settings, turn on \u{201c}Let desktop apps access your microphone\u{201d}. I\u{2019}ll notice when it\u{2019}s on.",
                        "Open Windows settings",
                    )
                };
                head(ui, title, text);
                self.ways(ui, button, true, Go::Unblock)
            }
            Voice => {
                let heard = self.spoke > LOUD.1;
                let (title, text) = match &self.mic {
                    Some(why) => ("I can\u{2019}t hear you", why.as_str()),
                    None if heard => (
                        "I can hear you",
                        "Later I turn your voice into text, and do not keep the recording.",
                    ),
                    None => (
                        "Say something",
                        "Anything will do. After this page I listen only while you hold me.",
                    ),
                };
                head(ui, title, text);
                if let Some(size) = self.size {
                    let text = match self.got.load(Relaxed) {
                        n @ 0..100 => format!(
                            "Fetching what I need to understand speech on this computer: {} of {size} MB. You can go on.",
                            size * u64::from(n) / 100
                        ),
                        100 => "What I need to understand speech is on this computer.".into(),
                        _ => "I could not fetch what I need to understand speech. I\u{2019}ll try again when you speak to me.".into(),
                    };
                    ui.label(RichText::new(text).size(14.0).color(SOFT));
                    ui.add_space(18.0);
                }
                // Typing works without a microphone.
                let can = heard || self.mic.is_some();
                self.ways(ui, "Continue", can, Go::To(self.next(1)))
            }
            Thinking => {
                let text = "Simple things need no AI. For the rest, I use one you already have.";
                head(ui, "Who should do the thinking?", text);
                let (title, _, uses) = self.found.unwrap_or(APPS[0].1);
                let here = if self.found.is_some() {
                    "Found on this computer"
                } else {
                    "Not installed"
                };
                let runs = self.local.get().map(|n| format!("{n} is running"));
                let runs = runs.unwrap_or_default();
                let rows = [
                    (title, uses, here),
                    ("An API key", "OpenAI, DeepSeek, xAI, Gemini and others", ""),
                    (
                        "A model on this computer",
                        "Ollama, LM Studio or llama.cpp",
                        runs.as_str(),
                    ),
                    ("No AI for now", "Open apps, scroll, search sites, dictate", ""),
                ];
                choices(ui, &rows, &mut self.ai, accent);
                let can = self.ai != 0 || self.found.is_some();
                self.ways(ui, "Continue", can, Go::To(self.next(1)))
            }
            Permission => {
                let text = "I only see the app you are using, never the whole screen. Press Esc twice and I stop.";
                head(ui, "When should I ask you first?", text);
                let risky = "Sending, buying, deleting, and sharing a new app";
                let rows = [
                    ("Before anything risky", risky, "Recommended"),
                    ("Never", "I just do it, sending and deleting too", ""),
                    ("Only rehearse", "I say what I would do, and touch nothing", ""),
                    ("Only show me", "I point at where to click, and touch nothing", ""),
                ];
                choices(ui, &rows, &mut self.mode, accent);
                self.ways(ui, "Continue", true, Go::To(self.next(1)))
            }
            Practice => None,
            Ready => {
                let text = "I\u{2019}ll wait at the bottom of your screen. Hold me in any app, or hold Ctrl and Space unless you chose another shortcut.";
                head(ui, "You\u{2019}re ready", text);
                if let Some(on) = &mut self.startup {
                    let look = &mut ui.visuals_mut().widgets;
                    for w in [&mut look.inactive, &mut look.hovered, &mut look.active] {
                        (w.bg_fill, w.bg_stroke) = (LINE, Stroke::new(1.0_f32, SOFT));
                        w.fg_stroke = Stroke::new(2.0_f32, INK);
                    }
                    ui.add(Checkbox::new(
                        on,
                        RichText::new(if MAC {
                            "Open when I sign in"
                        } else {
                            "Start with Windows"
                        })
                        .size(16.0)
                        .color(INK),
                    ));
                    ui.add_space(20.0);
                }
                self.ways(ui, "Finish", true, Go::End)
            }
        }
    }

    /// The button to go on, and the quiet one beside it.
    fn ways(&self, ui: &mut Ui, text: &str, can: bool, to: Go) -> Option<Go> {
        let quiet = |text: &str| Button::new(RichText::new(text).size(15.0).color(SOFT)).frame(false);
        let (other, way) = match self.step {
            Welcome => ("Set up later", Go::End),
            // Not into the practice again.
            Ready => ("Back", Go::To(Permission)),
            _ => ("Back", Go::To(self.next(-1))),
        };
        let both = ui.horizontal(|ui| {
            let on = pill(ui, text, can).clicked();
            (on, ui.add(quiet(other)).clicked())
        });
        match both.inner {
            (true, _) => Some(to),
            (_, true) => Some(way),
            _ => None,
        }
    }
}

fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(super::STRONG.into()))
}

fn head(ui: &mut Ui, title: &str, text: &str) {
    ui.label(RichText::new(title).font(strong(27.0)).color(INK));
    ui.add_space(8.0);
    ui.scope(|ui| {
        ui.set_max_width(420.0);
        ui.label(RichText::new(text).size(16.0).color(SOFT));
    });
    ui.add_space(16.0);
}

fn pill(ui: &mut Ui, text: &str, can: bool) -> Response {
    let label = RichText::new(text).size(15.0).color(DEEP);
    let button = Button::new(label)
        .fill(INK)
        .corner_radius(20)
        .min_size(vec2(100.0, 40.0));
    let r = ui.add_enabled(can, button);
    ui.add_space(8.0);
    r
}

fn choices(ui: &mut Ui, rows: &[(&str, &str, &str)], now: &mut usize, accent: Color32) {
    let wide = ui.max_rect().x_range();
    for (i, (title, text, note)) in rows.iter().enumerate() {
        let (r, answer) = ui.allocate_exact_size(vec2(wide.span(), 58.0), Sense::click());
        answer.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, i == *now, *title));
        if answer.clicked() {
            *now = i;
        }
        let p = ui.painter();
        if answer.hovered() {
            p.rect_filled(r, 0, Color32::from_white_alpha(10));
        }
        if answer.has_focus() {
            p.rect_stroke(r, 2, Stroke::new(2.0_f32, INK), egui::StrokeKind::Inside);
        }
        p.hline(wide, r.top(), Stroke::new(1.0_f32, LINE));
        let dot = pos2(r.left() + 14.0, r.top() + 20.0);
        let chosen = i == *now;
        p.circle_stroke(dot, 7.5, Stroke::new(1.6_f32, if chosen { accent } else { SOFT }));
        if chosen {
            p.circle_filled(dot, 4.0, accent);
        }
        let (left, plain) = (r.left() + 40.0, FontId::proportional);
        p.text(pos2(left, r.top() + 9.0), Align2::LEFT_TOP, title, strong(16.0), INK);
        p.text(pos2(left, r.top() + 31.0), Align2::LEFT_TOP, text, plain(14.0), SOFT);
        let end = pos2(r.right() - 6.0, r.top() + 12.0);
        let tint = if *note == "Not installed" { SOFT } else { GOOD };
        p.text(end, Align2::RIGHT_TOP, note, plain(13.0), tint);
    }
    ui.painter().hline(wide, ui.cursor().top(), Stroke::new(1.0_f32, LINE));
    ui.add_space(20.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_on_keeps_the_ai_that_was_chosen_before() {
        for (chosen, found, row) in [
            (None, Some("claude"), 0),
            (None, None, 1),
            (Some("codex"), Some("codex"), 0),
            (Some("deepseek"), Some("claude"), 1),
            (Some("none"), Some("claude"), 3),
        ] {
            assert_eq!(first_choice(chosen, found), row, "{chosen:?} {found:?}");
        }
    }

    fn guide() -> Guide {
        Guide {
            step: Welcome,
            since: Instant::now(),
            spoke: 0.0,
            mic: None,
            blocked: false,
            looked: Instant::now(),
            got: Arc::new(100.into()),
            size: None,
            found: Some(APPS[0].1),
            local: Arc::default(),
            ai: 0,
            mode: 0,
            task: 0,
            startup: None,
            #[cfg(target_os = "macos")]
            allowed: Arc::default(),
        }
    }

    #[test]
    fn goes_through_every_page_and_stops_at_the_ends() {
        let mut g = guide();
        for want in &STEPS[1..] {
            g.step = g.next(1);
            assert_eq!(g.step, *want);
        }
        assert_eq!(g.next(1), Ready);
        g.step = Welcome;
        assert_eq!(g.next(-1), Welcome);
    }

    #[test]
    fn has_a_question_to_practise_only_with_an_ai() {
        let count = |ai, found| {
            let mut g = Guide { ai, found, ..guide() };
            std::iter::from_fn(|| g.cue().map(|_| g.did())).count()
        };
        assert_eq!(count(0, Some(APPS[0].1)), 3);
        assert_eq!(count(3, Some(APPS[0].1)), 2);
        assert_eq!(count(0, None), 2);
    }

    #[test]
    fn a_bump_is_not_a_voice() {
        let mut g = guide();
        g.step = Voice;
        g.hear(0.9, 0.05);
        g.hear(0.02, 5.0);
        assert!(g.spoke < LOUD.1);
        for _ in 0..10 {
            g.hear(0.4, 0.04);
        }
        assert!(g.spoke > LOUD.1);
    }
}
