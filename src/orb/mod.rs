//! The orb: hold it and talk. It starts the AI a request names, shows what is
//! going on, asks for a yes, and lends its cursor to the work.

mod brain;
mod desk;
mod paint;
mod voice;

use std::collections::VecDeque;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Button, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Key, Pos2, Rect,
    Sense, Shadow, TextEdit, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::agent::Model;
use crate::config::{self, Config};
use crate::link::{self, News, State};
use crate::platform::{self, ASK_SECONDS};
use brain::{Answer, Brain};
use paint::{Liquid, Mood, NOWHERE, Pose};
use voice::{Heard, Voice};

const SIZE: Vec2 = vec2(430.0, 560.0);
/// From the orb's middle to the window's bottom, or to its top when the orb is high on the screen.
const EDGE: f32 = 125.0;
const TEXT_WIDTH: f32 = 380.0;
const CURSOR_TITLE: &str = "SpaceLaunch cursor";
const CURSOR_SIZE: f32 = 150.0;
/// Pressed longer than this, the orb listens; shorter is a click.
const HOLD: Duration = Duration::from_millis(180);
/// A click that was already on its way when a question appeared must not answer it.
const TOO_SOON: Duration = Duration::from_millis(500);
/// An AI in its own window does not say when it is done.
const QUIET: Duration = Duration::from_secs(25);
const LONGEST_ANSWER: usize = 400;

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

struct Question {
    reply: Sender<bool>,
    text: String,
    /// When it came up on the orb.
    since: Instant,
    /// When it was sent; the other side stops waiting ASK_SECONDS later.
    sent: Instant,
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
    talking: bool,
    /// The number of the shortcut's key.
    key: i32,
    /// Talking by the shortcut, not by the mouse.
    by_key: bool,
    typing: Option<String>,
    ctx: Context,
    brain: Option<Brain>,
    /// How many were started.
    brains: u64,
    answers: (Sender<Answer>, Receiver<Answer>),
    keys: Receiver<GlobalHotKeyEvent>,
    /// Dropping it would give the shortcut back.
    _manager: Option<GlobalHotKeyManager>,
    pressed: Option<Instant>,
    escape: (bool, Option<Instant>),
    /// The window the user was in before clicking the orb.
    front: Option<isize>,
    /// The positions are in screen pixels.
    orb: Option<Spring>,
    cursor: Spring,
    goal: Option<Vec2>,
    tap: f32,
    /// Frames the cursor's own window has been open.
    flown: u32,
    below: bool,
    through: bool,
    last: Instant,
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
    if link::is_open() {
        return Err("the orb is already open".into());
    }
    desk::drop_console();
    let options = eframe::NativeOptions {
        viewport: window("SpaceLaunch", SIZE),
        vsync: false, // with two windows, each would wait for the screen
        centered: true,
        ..Default::default()
    };
    let (speech, mic, hotkey) = (config.speech.clone(), config.mic.clone(), config.hotkey.clone());
    let start =
        move |cc: &eframe::CreationContext| Ok(Box::new(Orb::new(cc, speech, mic, hotkey)?) as Box<dyn eframe::App>);
    eframe::run_native("SpaceLaunch", options, Box::new(start)).map_err(|e| e.to_string())
}

/// The system's own font, when it is where Windows keeps it.
fn fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    if let Ok(b) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        f.font_data.insert("system".into(), Arc::new(FontData::from_owned(b)));
        f.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "system".into());
    }
    ctx.set_fonts(f);
}

impl Orb {
    fn new(
        cc: &eframe::CreationContext,
        speech: Option<Model>,
        mic: Option<String>,
        (hotkey, key): (String, i32),
    ) -> Result<Orb, String> {
        let ctx = &cc.egui_ctx;
        fonts(ctx);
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
        Ok(Orb {
            liquid: Liquid::new(cc.gl.as_ref().ok_or("no OpenGL")?)?,
            mood: Mood::new(),
            calm: desk::calm(),
            state: State::Idle,
            text: hello,
            since: Instant::now(),
            answer: String::new(),
            news,
            questions: VecDeque::new(),
            voice: Voice::start(speech, mic, move || wake.request_repaint()),
            talking: false,
            key,
            by_key: false,
            typing: None,
            ctx: ctx.clone(),
            brain: None,
            brains: 0,
            answers: channel(),
            keys,
            _manager: manager,
            pressed: None,
            escape: (false, None),
            front: None,
            orb: None,
            cursor: Spring::at(Vec2::ZERO),
            goal: None,
            tap: 0.0,
            flown: 0,
            below: false,
            through: false,
            last: Instant::now(),
        })
    }

    fn show(&mut self, state: State, text: impl Into<String>) {
        (self.state, self.text, self.since) = (state, text.into(), Instant::now());
    }

    /// Says so when a request is still running.
    fn busy(&mut self) -> bool {
        if self.working() {
            self.show(State::Thinking, "Still working. Press Esc twice to stop it.");
        }
        self.working()
    }

    fn working(&self) -> bool {
        self.brain.as_ref().is_some_and(|b| b.busy)
    }

    fn hold(&mut self) {
        if self.talking || !self.questions.is_empty() || self.busy() {
            return;
        }
        self.talking = true;
        self.typing = None;
        self.goal = None;
        self.show(State::Listening, "One moment");
        self.voice.hold(true);
        // It starts while the user speaks. What goes wrong shows with the request.
        if self.brain.is_none() {
            let _ = self.wake("");
        }
    }

    fn let_go(&mut self) {
        self.by_key = false;
        if std::mem::take(&mut self.talking) {
            self.voice.hold(false);
            self.show(State::Thinking, "");
        }
    }

    fn submit(&mut self, request: &str) {
        if self.busy() {
            return;
        }
        self.show(State::Thinking, request);
        if let Err(e) = self.start(request) {
            self.show(State::Stopped, e);
        }
    }

    /// Have the AI for this request running. False: it only has a terminal app.
    fn wake(&mut self, request: &str) -> Result<bool, String> {
        let settings = config::load()?;
        let (name, agent) = settings.pick(request)?;
        if self.brain.as_ref().is_some_and(|b| b.name == name) {
            return Ok(true);
        }
        let Some(program) = config::assistant(name, &agent)? else {
            return Ok(false);
        };
        self.brain = None;
        self.brains += 1;
        let ctx = self.ctx.clone();
        let wake = move || ctx.request_repaint();
        self.brain = Some(Brain::start(name, self.brains, program, self.answers.0.clone(), wake)?);
        Ok(true)
    }

    /// Hand the request to the AI it names, with the app the user is in.
    fn start(&mut self, request: &str) -> Result<(), String> {
        if !self.wake(request)? {
            return config::open_window(request);
        }
        let front = self.front.and_then(platform::app_of);
        let learned = front.as_ref().map_or(String::new(), |app| {
            let memory = config::load().map(|c| c.memory()).unwrap_or_default();
            memory.recall(app, &platform::title(app).unwrap_or_default())
        });
        let asked = self.brain.as_mut().map(|b| {
            let request = config::Config::addressed(request, &b.name);
            b.ask(&brain::message(&request, front.as_deref(), &learned))
        });
        asked.unwrap_or(Ok(())).inspect_err(|_| self.brain = None)
    }

    fn stop(&mut self) {
        if std::mem::take(&mut self.talking) {
            self.voice.cancel();
        }
        // Dropping it ends it, and with it the sharing.
        self.brain = None;
        for q in self.questions.drain(..) {
            let _ = q.reply.send(false);
        }
        self.typing = None;
        self.goal = None;
        self.show(State::Stopped, "Nothing else will happen.");
    }

    fn answer(&mut self, yes: bool) {
        if let Some(q) = self.questions.pop_front() {
            let _ = q.reply.send(yes);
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
                    self.by_key = self.talking;
                }
                HotKeyState::Released => self.let_go(),
            }
        }
        // The library learns of a release from a timer that never fires while the
        // orb redraws, which would leave the microphone open.
        if self.by_key && !desk::held(self.key) {
            self.let_go();
        }
        while let Ok(h) = self.voice.heard.try_recv() {
            match h {
                Heard::Live if self.talking => self.show(State::Listening, "Speak now"),
                Heard::Live => {}
                Heard::Loading(n) => self.show(
                    State::Thinking,
                    format!("Getting the speech model, only this once: {n}%"),
                ),
                Heard::Text(t) => {
                    self.talking = false;
                    self.submit(&t);
                }
                Heard::Failed(e) => {
                    self.talking = false;
                    self.show(State::Idle, e);
                }
            }
        }
        while let Ok(n) = self.news.try_recv() {
            self.hear(n);
        }
        while let Ok((id, answer)) = self.answers.1.try_recv() {
            // Another id: it was stopped, and that is on show already.
            let Some(b) = self.brain.as_mut().filter(|b| b.id == id) else {
                continue;
            };
            let asked = b.busy;
            b.answered();
            match answer {
                Ok(a) => {
                    self.goal = None;
                    self.show(State::Done, shorten(&a));
                    self.answer = a;
                }
                Err(e) => {
                    self.brain = None;
                    if asked {
                        self.goal = None;
                        self.show(State::Stopped, shorten(&e));
                    }
                }
            }
        }
        if self.brain.as_ref().is_some_and(Brain::is_stale) {
            self.brain = None;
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
        self.front = desk::front().or(self.front);
    }

    /// What a session says.
    fn hear(&mut self, n: News) {
        if let Some(reply) = n.reply {
            let now = Instant::now();
            return self.questions.push_back(Question {
                reply,
                text: n.text,
                since: now,
                sent: now,
            });
        }
        match n.state {
            State::Acting => {
                self.tap = 1.0;
                self.goal = n.at.map(|[x, y]| vec2(x, y)).or(self.goal);
            }
            State::Stopped => self.goal = None,
            // It thinks again right after each line: leave that line, or the stop, on show.
            _ if matches!(self.state, State::Acting | State::Stopped) || self.talking => return,
            _ => {}
        }
        self.show(n.state, n.text);
    }

    /// Move on from states that end by themselves.
    fn settle(&mut self) {
        let quiet = self.since.elapsed();
        match self.state {
            State::Acting if quiet > Duration::from_millis(1500) => {
                self.goal = None;
                self.show(State::Thinking, "");
            }
            State::Thinking if !self.working() && quiet > QUIET => self.show(State::Idle, ""),
            State::Stopped | State::Done | State::Idle
                if (self.state != State::Idle || !self.text.is_empty()) && quiet > reading_time(&self.text) =>
            {
                self.show(State::Idle, "");
            }
            _ => {}
        }
    }

    fn watch_escape(&mut self) {
        let down = desk::escape_down();
        if down && !self.escape.0 {
            let twice = self.escape.1.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
            if twice && (self.working() || self.talking || !self.questions.is_empty()) {
                self.stop();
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
        if self.questions.is_empty() {
            self.state
        } else {
            State::Asking
        }
    }

    fn toggle_typing(&mut self, ctx: &Context) {
        self.typing = self.typing.is_none().then(String::new);
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn orb_ui(&mut self, ui: &mut Ui, orb: Pos2) {
        let r = ui.interact(
            Rect::from_center_size(orb, Vec2::splat(84.0)),
            ui.id().with("orb"),
            Sense::click_and_drag(),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Hold to talk, click to type"));
        let down = r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
        let moved = ui.input(|i| {
            let way = i.pointer.press_origin().zip(i.pointer.latest_pos());
            way.is_some_and(|(a, b)| a.distance(b) > 6.0)
        });
        match (self.pressed, down) {
            (None, true) if ui.input(|i| i.pointer.primary_pressed()) => self.pressed = Some(Instant::now()),
            // Once the button is up again, Windows would wait for it forever and
            // keep every later click.
            (Some(_), true) if moved && !self.talking && desk::button_down() => {
                self.pressed = None;
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
            (Some(t), true) if t.elapsed() > HOLD && !self.talking => self.hold(),
            (Some(t), false) => {
                self.pressed = None;
                if self.talking {
                    self.let_go();
                    self.give_back();
                } else if t.elapsed() <= HOLD && self.questions.is_empty() {
                    self.toggle_typing(ui.ctx());
                }
            }
            // A quick click can start and end between two frames.
            (None, false) if r.clicked() && self.questions.is_empty() => self.toggle_typing(ui.ctx()),
            _ => {}
        }
        r.context_menu(|ui| {
            if ui.button("Copy the last answer").clicked() {
                ui.ctx().copy_text(self.answer.clone());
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
        let question = self.questions.front().map(|q| (q.text.clone(), q.since));
        let typing = self.typing.is_some() && question.is_none();
        let title = match self.mood_state() {
            _ if typing => "",
            State::Idle | State::Done => "",
            State::Listening => "Listening",
            State::Thinking => "Thinking",
            State::Acting => "Working",
            State::Asking => "Needs your yes",
            State::Stopped => "Stopped",
        };
        let body = question.as_ref().map_or(self.text.as_str(), |q| q.0.as_str());
        let body = if typing { "" } else { body };
        let answers = question.is_some() || typing;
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
        let title = lay(title, 13.0, self.mood.accent());
        let body = lay(body, if body.len() > 120 { 14.0 } else { 17.0 }, Color32::WHITE);
        let tall = |g: &egui::Galley| if g.is_empty() { 0.0 } else { g.size().y + 4.0 };
        let height = tall(&title) + tall(&body) + if answers { 50.0 } else { 0.0 };
        const GAP: f32 = 92.0;
        let top = if self.below { orb.y + GAP } else { orb.y - GAP - height };
        let area = Rect::from_min_size(pos2(orb.x - TEXT_WIDTH / 2.0, top), vec2(TEXT_WIDTH, height));
        if !typing {
            // White words must read on a white window too.
            let least = if answers { 200.0 } else { 0.0 };
            let wide = title.size().x.max(body.size().x).max(least);
            let haze = Shadow {
                offset: [0, 0],
                blur: 30,
                spread: 8,
                color: Color32::from_black_alpha(205),
            };
            let behind = Rect::from_center_size(area.center(), vec2(wide, height));
            p.add(haze.as_shape(behind, CornerRadius::same(16)));
        }
        let mut y = area.top();
        for g in [title, body] {
            let h = tall(&g);
            p.galley(pos2(orb.x, y), g, Color32::WHITE);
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
        } else if let Some(text) = &mut self.typing {
            let field = Rect::from_center_size(pos2(orb.x, row), vec2(340.0, 42.0));
            p.rect_filled(field, CornerRadius::same(21), Color32::from_black_alpha(225));
            let edit = TextEdit::singleline(text)
                .hint_text("Type a request")
                .font(FontId::proportional(16.0))
                .text_color(Color32::WHITE)
                .frame(false);
            ui.put(field.shrink2(vec2(18.0, 9.0)), edit).request_focus();
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                self.typing = None;
            } else if ui.input(|i| i.key_pressed(Key::Enter)) && !text.trim().is_empty() {
                let text = std::mem::take(text);
                self.typing = None;
                self.give_back();
                self.submit(&text);
            }
        }
        answers.then_some(area)
    }

    /// Step the springs; gives the window's corner, in pixels.
    fn move_on(&mut self, ctx: &Context, corner: Vec2, k: f32, dt: f32) -> Spring {
        let go = |spot: Vec2, below: bool| {
            let to = (spot - middle(below) * k) / k;
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(to.to_pos2()));
        };
        let place = corner + middle(self.below) * k;
        let screen = desk::screen_at(place.into());
        let Some(mut orb) = self.orb else {
            // First frame: down to where the orb starts, low in the middle.
            let spot = screen.map_or(place, |[l, t, r, b]| vec2((l + r) / 2.0, b - 0.16 * (b - t)));
            go(spot, self.below);
            self.cursor = Spring::at(spot);
            return *self.orb.insert(Spring::at(spot));
        };
        orb.step(place, 170.0, 17.0, dt);
        self.orb = Some(orb);
        match self.goal {
            Some(g) => self.cursor.step(g, 95.0, 17.0, dt),
            None => self.cursor.step(orb.at, 150.0, 20.0, dt),
        }
        // High on the screen there is no room for words above the orb.
        let resting = !ctx.input(|i| i.pointer.any_down()) && (orb.at - place).length() < 2.0;
        if resting && let Some([_, top, _, _]) = screen {
            let below = place.y - top < (SIZE.y - EDGE) * 0.6 * k;
            if below != self.below {
                self.below = below;
                go(place, below);
            }
        }
        orb
    }

    fn cursor_window(&self, ctx: &Context, shown: bool, mut pose: Pose, seconds: f32) {
        let k = ctx.pixels_per_point();
        let corner = self.cursor.at - Vec2::splat(CURSOR_SIZE / 2.0) * k;
        let mut window = window(CURSOR_TITLE, Vec2::splat(CURSOR_SIZE)).with_mouse_passthrough(true);
        if !desk::place(CURSOR_TITLE, corner.into()) {
            window = window.with_position((corner / k).to_pos2());
        }
        ctx.show_viewport_immediate(ViewportId::from_hash_of("cursor"), window, |ctx, _| {
            // This monitor may scale differently from the orb's.
            let middle = CURSOR_SIZE / 2.0 * k / ctx.pixels_per_point();
            (pose.orb, pose.cursor) = (NOWHERE, pos2(middle, middle));
            let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
            panel.show(ctx, |ui| {
                // A window made hidden would stay blank when shown, so it is empty instead.
                if shown {
                    self.liquid.draw(ui.painter(), ui.max_rect(), &self.mood, pose);
                    paint::cursor(ui.painter(), &self.mood, pose, seconds);
                }
            });
        });
    }

    /// Clicks beside the orb belong to whatever is under this window.
    fn let_clicks_through(&mut self, ctx: &Context, pointer: Pos2, orb: Pos2, panel: Option<Rect>) {
        let busy = self.pressed.is_some() || egui::Popup::is_any_open(ctx);
        let ours = busy || pointer.distance(orb) < 44.0 || panel.is_some_and(|r| r.contains(pointer));
        if ours == self.through {
            self.through = !ours;
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(self.through));
        }
    }
}

/// The orb's place in its window.
fn middle(below: bool) -> Vec2 {
    vec2(SIZE.x / 2.0, if below { EDGE } else { SIZE.y - EDGE })
}

impl eframe::App for Orb {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        self.catch_up();
        self.mood.step(self.mood_state(), self.voice.level(), dt, self.calm);
        self.tap *= (-dt * 7.0).exp();

        let k = ctx.pixels_per_point();
        let Some(window) = ctx.input(|i| i.viewport().inner_rect) else {
            return ctx.request_repaint();
        };
        let corner = window.min.to_vec2() * k;
        let orb = self.move_on(ctx, corner, k, dt);
        let away = (self.cursor.at - orb.at).length() / k;
        let out = (away / 60.0).min(1.0);
        let seconds = ctx.input(|i| i.time) as f32;
        let breath = match self.mood_state() {
            _ if self.calm => 0.0,
            State::Asking => (seconds * 4.2).sin() * 2.6,
            _ => (seconds * 1.4).sin(),
        };
        let here = |v: Vec2| ((v - corner) / k).to_pos2();
        let pose = Pose {
            orb: here(orb.at),
            cursor: here(self.cursor.at),
            speed: orb.speed / k,
            orb_r: 36.0 + breath - out * 3.0,
            out,
            tap: self.tap,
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
            paint::orbits(&p, &self.mood, pose);
            if !far {
                paint::cursor(&p, &self.mood, pose, seconds);
            }
            self.orb_ui(ui, pose.orb);
            panel = self.words(ui, middle(self.below).to_pos2());
        });
        // It opens when the cursor gets a goal, so it is there once needed.
        if far || self.goal.is_some() {
            self.cursor_window(ctx, far, pose, seconds);
            if self.flown < 3 {
                desk::see_through(CURSOR_TITLE);
            }
            self.flown = self.flown.saturating_add(1);
        } else {
            self.flown = 0;
        }
        if let Some(at) = desk::pointer() {
            self.let_clicks_through(ctx, here(at.into()), pose.orb, panel);
        }
        let still = self.state == State::Idle && self.text.is_empty() && away < 0.5 && self.pressed.is_none();
        ctx.request_repaint_after(Duration::from_millis(if still { 40 } else { 15 }));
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

fn without_window(c: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(c, CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = c;
}
