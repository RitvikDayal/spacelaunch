//! The settings window. A key can be saved, replaced and removed here, and
//! never read back.

use std::path::{Component, Path, PathBuf, Prefix};
#[cfg(any(windows, target_os = "macos"))]
use std::sync::Arc;
#[cfg(any(windows, target_os = "macos"))]
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Button, CentralPanel, Color32, ComboBox, Context, FontId, Frame, Key, Margin, Modifiers, Pos2, Rect,
    RichText, ScrollArea, Sense, SidePanel, Stroke, TextEdit, Ui, Vec2, pos2, vec2,
};
use serde_json::{Value, json};

use crate::diary::{self, Diary, What};
use crate::link::State;
#[cfg(any(windows, target_os = "macos"))]
use crate::orb::kokoro::{self, KOKORO};
use crate::orb::paint::{Liquid, Mood, Pose};
#[cfg(any(windows, target_os = "macos"))]
use crate::orb::speaker::{self, Speaker};
#[cfg(any(windows, target_os = "macos"))]
use crate::orb::voice;
use crate::{agent, config, keys, orb, phone, platform, timetable, updates};

pub const TITLE: &str = "SpaceLaunch settings";
const DEEP: Color32 = Color32::from_rgb(0x1c, 0x2a, 0x44);
const PANE: Color32 = Color32::from_rgb(0x22, 0x34, 0x53);
const SHEET: Color32 = Color32::from_rgb(0x2a, 0x3e, 0x61);
const LINE: Color32 = Color32::from_rgb(0x3d, 0x54, 0x7c);
const INK: Color32 = Color32::from_rgb(0xea, 0xf2, 0xff);
const SOFT: Color32 = Color32::from_rgb(0xa9, 0xbd, 0xdb);
const FAINT: Color32 = Color32::from_rgb(0x7f, 0x9c, 0xc4);
const ON: Color32 = Color32::from_rgb(0x0f, 0xc3, 0xe8);
const GOOD: Color32 = Color32::from_rgb(0x1f, 0xcf, 0x74);
const WARN: Color32 = Color32::from_rgb(0xff, 0xae, 0x12);
const BAD: Color32 = Color32::from_rgb(0xff, 0x9b, 0x8f);
const LABEL: f32 = 110.0;
const WIDE_LABEL: f32 = 190.0;
const FIELD: f32 = 360.0;
const SKY: f32 = 290.0;
/// The height of an AI in the list.
const ROW: f32 = 35.0;
/// More models than this need a search.
const MANY: usize = 25;
const OPENAI: &str = "https://api.openai.com/v1";

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Ais,
    Voice,
    Orb,
    Permissions,
    Memory,
    Sessions,
    Phone,
    Activity,
    About,
}
const PAGES: [(Page, &str, Key); 9] = [
    (Page::Ais, "AIs", Key::Num1),
    (Page::Voice, "Voice", Key::Num2),
    (Page::Orb, "Orb", Key::Num3),
    (Page::Permissions, "Permissions", Key::Num4),
    (Page::Memory, "Memory", Key::Num5),
    (Page::Sessions, "Sessions", Key::Num6),
    (Page::Phone, "Phone", Key::Num7),
    (Page::Activity, "Activity", Key::Num8),
    (Page::About, "About", Key::Num9),
];

#[derive(Clone, Copy)]
enum How {
    /// Its own program, with the user's subscription.
    App(&'static str),
    /// A key for a server, and the variable that can hold it instead.
    Key(&'static str, &'static str),
    /// A server on this computer.
    Local(&'static str),
}

struct Ai {
    title: &'static str,
    /// What it is called in the settings and in a request.
    name: &'static str,
    how: How,
}

const fn ai(title: &'static str, name: &'static str, how: How) -> Ai {
    Ai { title, name, how }
}

const CHATGPT: usize = 1;
/// These always circle the orb, the others once they are ready.
const ALWAYS_SHOWN: usize = 8;
const AIS: [Ai; 23] = [
    ai("Claude", "claude", How::App("claude")),
    ai("ChatGPT", "chatgpt", How::Key(OPENAI, "OPENAI_API_KEY")),
    ai(
        "Gemini",
        "gemini",
        How::Key(
            "https://generativelanguage.googleapis.com/v1beta/openai",
            "GEMINI_API_KEY",
        ),
    ),
    ai("Grok", "grok", How::Key("https://api.x.ai/v1", "XAI_API_KEY")),
    ai(
        "DeepSeek",
        "deepseek",
        How::Key("https://api.deepseek.com", "DEEPSEEK_API_KEY"),
    ),
    ai("Cursor", "cursor", How::App("cursor-agent")),
    ai("Ollama", "ollama", How::Local("http://127.0.0.1:11434/v1")),
    ai("llama.cpp", "llama", How::Local("http://127.0.0.1:8080/v1")),
    ai("LM Studio", "lmstudio", How::Local("http://127.0.0.1:1234/v1")),
    ai(
        "OpenRouter",
        "openrouter",
        How::Key("https://openrouter.ai/api/v1", "OPENROUTER_API_KEY"),
    ),
    ai(
        "Claude API",
        "anthropic",
        How::Key("https://api.anthropic.com/v1", "ANTHROPIC_API_KEY"),
    ),
    ai(
        "Mistral",
        "mistral",
        How::Key("https://api.mistral.ai/v1", "MISTRAL_API_KEY"),
    ),
    ai(
        "Kimi",
        "kimi",
        How::Key("https://api.moonshot.ai/v1", "MOONSHOT_API_KEY"),
    ),
    ai("GLM", "glm", How::Key("https://api.z.ai/api/paas/v4", "ZAI_API_KEY")),
    ai(
        "Qwen",
        "qwen",
        How::Key(
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
            "DASHSCOPE_API_KEY",
        ),
    ),
    ai(
        "MiniMax",
        "minimax",
        How::Key("https://api.minimax.io/v1", "MINIMAX_API_KEY"),
    ),
    ai(
        "Groq",
        "groq",
        How::Key("https://api.groq.com/openai/v1", "GROQ_API_KEY"),
    ),
    ai(
        "Cerebras",
        "cerebras",
        How::Key("https://api.cerebras.ai/v1", "CEREBRAS_API_KEY"),
    ),
    ai(
        "Together",
        "together",
        How::Key("https://api.together.ai/v1", "TOGETHER_API_KEY"),
    ),
    ai(
        "Fireworks",
        "fireworks",
        How::Key("https://api.fireworks.ai/inference/v1", "FIREWORKS_API_KEY"),
    ),
    ai("Codex", "codex", How::App("codex-acp")),
    ai("Copilot", "copilot", How::App("copilot")),
    ai("OpenCode", "opencode", How::App("opencode")),
];

#[derive(Default)]
struct Row {
    ready: bool,
    status: String,
    has_key: bool,
    models: Vec<String>,
    /// Asked for its models, and no answer yet.
    waits: bool,
}

type Models = (usize, Result<Vec<String>, String>);

struct Window {
    liquid: Liquid,
    /// Another program wrote them, so they do not count until the user says so.
    unseen: bool,
    mood: Mood,
    page: Page,
    picked: usize,
    rows: Vec<Row>,
    /// What is being typed; never a saved key.
    key: String,
    /// Typed to shorten a long list of models.
    find: String,
    address: String,
    note: (Color32, String),
    /// The orb is glad until then.
    glad: Option<Instant>,
    settings: Value,
    ask: String,
    never: String,
    own: String,
    hotkey: String,
    instructions: String,
    /// A project folder that is being typed.
    folder: String,
    /// Whether there is a phone address, and whether it is on show.
    phone: (bool, bool),
    sends: Option<Receiver<Result<(), String>>>,
    own_phone: String,
    /// What was done today, and when that was read.
    diary: (Diary, Result<Vec<timetable::Entry>, String>, Instant),
    mics: Vec<String>,
    /// Read when they are first shown, because macOS needs a program for it.
    #[cfg(any(windows, target_os = "macos"))]
    voices: Option<Vec<String>>,
    #[cfg(any(windows, target_os = "macos"))]
    speaker: Speaker,
    /// The natural voice that was picked but is not here yet.
    #[cfg(any(windows, target_os = "macos"))]
    wanted: Option<String>,
    /// How much of it is here, in percent, once its download was asked for.
    #[cfg(any(windows, target_os = "macos"))]
    getting: Option<Arc<AtomicU32>>,
    tx: Sender<Models>,
    rx: Receiver<Models>,
}

/// What was done today, what repeats, and when that was read.
fn day() -> (Diary, Result<Vec<timetable::Entry>, String>, Instant) {
    (diary::read(), config::load().map(|c| c.repeat), Instant::now())
}

/// Open the settings, on the page with this name.
pub fn run(page: Option<&str>) -> Result<(), String> {
    if crate::platform::raise(TITLE) {
        return Ok(());
    }
    orb::drop_console();
    let viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([1000.0, 690.0])
        .with_min_inner_size([820.0, 560.0]);
    // Empty: the Dock keeps the icon of the app instead of the toolkit's.
    #[cfg(target_os = "macos")]
    let viewport = viewport.with_icon(egui::IconData::default());
    #[cfg(not(target_os = "macos"))]
    let viewport = match eframe::icon_data::from_png_bytes(include_bytes!("../installer/spacelaunch-64.png")) {
        Ok(icon) => viewport.with_icon(icon),
        Err(_) => viewport,
    };
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    let start = |cc: &eframe::CreationContext| {
        #[cfg(target_os = "macos")]
        orb::in_dock(true);
        let mut window = Window::new(cc)?;
        let named = PAGES
            .iter()
            .find(|(_, name, _)| page.is_some_and(|p| p.eq_ignore_ascii_case(name)));
        window.page = named.map_or(window.page, |p| p.0);
        Ok(Box::new(window) as Box<dyn eframe::App>)
    };
    eframe::run_native(TITLE, options, Box::new(start)).map_err(|e| e.to_string())
}

fn style(ctx: &Context) {
    orb::fonts(ctx);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 10.0);
        s.spacing.button_padding = vec2(13.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        for font in s.text_styles.values_mut() {
            font.size = 14.5;
        }
        let v = &mut s.visuals;
        v.panel_fill = PANE;
        v.window_fill = SHEET;
        v.extreme_bg_color = DEEP;
        v.override_text_color = Some(INK);
        v.selection.bg_fill = Color32::from_rgb(0x0a, 0x6f, 0x92);
        v.selection.stroke = Stroke::new(1.0_f32, INK);
        for (w, line) in [
            (&mut v.widgets.noninteractive, LINE),
            (&mut v.widgets.inactive, LINE),
            (&mut v.widgets.hovered, SOFT),
            (&mut v.widgets.active, ON),
            (&mut v.widgets.open, SOFT),
        ] {
            (w.bg_fill, w.weak_bg_fill) = (SHEET, SHEET);
            w.bg_stroke = Stroke::new(1.0_f32, line);
            w.fg_stroke = Stroke::new(2.0_f32, INK);
            w.corner_radius = 5.into();
            w.expansion = 0.0;
        }
    });
}

fn soft(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(SOFT));
}

fn head(ui: &mut Ui, title: &str, text: &str) {
    ui.label(RichText::new(title).size(21.0).strong());
    soft(ui, text);
    ui.add_space(10.0);
}

/// A label, and what belongs to it, in two columns.
fn line<R>(ui: &mut Ui, width: f32, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
        let font = FontId::proportional(14.5);
        ui.painter()
            .text(r.left_center(), Align2::LEFT_CENTER, label, font, SOFT);
        add(ui)
    })
    .inner
}

fn field(text: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(text)
        .margin(Margin::symmetric(10, 7))
        .desired_width(FIELD - 20.0)
}

/// What to type here; it must not look like something typed.
fn faint(hint: &str) -> RichText {
    RichText::new(hint).color(FAINT)
}

fn list(v: &Value) -> String {
    let words = v.as_array().into_iter().flatten().filter_map(Value::as_str);
    words.collect::<Vec<_>>().join(", ")
}

fn words(s: &str) -> Vec<&str> {
    s.split(',').map(str::trim).filter(|w| !w.is_empty()).collect()
}

/// A choice from a list of values and their texts; Some when it changed.
fn choose<'a>(ui: &mut Ui, id: &str, now: &str, all: &[(&'a str, &str)]) -> Option<&'a str> {
    let shown = all.iter().find(|(v, _)| *v == now).map_or(now, |(_, t)| t);
    let mut new = None;
    let list = ComboBox::from_id_salt(id).width(FIELD).selected_text(shown);
    list.show_ui(ui, |ui| {
        for (value, text) in all {
            if ui.selectable_label(*value == now, *text).clicked() && *value != now {
                new = Some(*value);
            }
        }
    });
    new
}

/// Apps with notes, and how many tasks each has.
fn learned(dir: &Path) -> Vec<(String, usize)> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut found: Vec<_> = files
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .filter_map(|p| {
            let tasks = std::fs::read_to_string(&p).ok()?.matches("\n## ").count();
            let app = p.file_stem()?.to_string_lossy().replace('-', " ");
            (tasks > 0).then_some((app, tasks))
        })
        .collect();
    found.sort();
    found
}

/// The folder itself, however it is spelled. None: it is not there, or not on this computer.
fn real(folder: &str) -> Option<PathBuf> {
    let network = |p: &Path| match p.components().next() {
        Some(Component::Prefix(x)) => !matches!(x.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
        _ => false,
    };
    let path = Path::new(folder);
    // Looking for a computer that is not there would hold up the window.
    let real = (path.is_absolute() && !network(path)).then(|| path.canonicalize().ok())??;
    (real.is_dir() && !network(&real)).then_some(real)
}

/// Name one more folder for AI sessions, once.
fn add_folder(to: &mut Vec<String>, new: &str) -> Result<(), String> {
    if new.is_empty() {
        return Err("Which folder? Paste its full path.".into());
    }
    let path = real(new).ok_or_else(|| {
        format!("There is no folder {new} on this computer. Its full path is needed, as in C:\\code.")
    })?;
    // A whole disk or home would put everything on it in reach.
    let home = std::env::home_dir().and_then(|h| h.canonicalize().ok());
    if path.parent().is_none() || home.is_some_and(|h| h.starts_with(&path)) {
        return Err(format!("{new} is too much. Name the folder your projects are in."));
    }
    if !to.iter().any(|f| real(f).as_ref() == Some(&path)) {
        to.push(new.into());
    }
    Ok(())
}

impl Window {
    fn new(cc: &eframe::CreationContext) -> Result<Window, String> {
        style(&cc.egui_ctx);
        let settings = config::raw()?;
        let (tx, rx) = channel();
        let mut w = Window {
            liquid: Liquid::new(cc.gl.as_ref().ok_or("no OpenGL")?)?,
            unseen: config::is_changed_by_others(),
            mood: Mood::default(),
            page: Page::Ais,
            picked: 0,
            rows: AIS.iter().map(|_| Row::default()).collect(),
            key: String::new(),
            find: String::new(),
            address: String::new(),
            note: (SOFT, String::new()),
            glad: None,
            ask: list(&settings["always_ask"]),
            never: list(&settings["never_apps"]),
            own: list(&settings["words"]),
            hotkey: settings["hotkey"].as_str().unwrap_or("Ctrl+Space").into(),
            instructions: settings["instructions"].as_str().unwrap_or_default().into(),
            folder: String::new(),
            phone: (phone::address().is_some(), false),
            sends: None,
            own_phone: String::new(),
            diary: day(),
            mics: orb::microphones(),
            #[cfg(any(windows, target_os = "macos"))]
            voices: None,
            #[cfg(any(windows, target_os = "macos"))]
            speaker: Speaker::default(),
            #[cfg(any(windows, target_os = "macos"))]
            wanted: None,
            #[cfg(any(windows, target_os = "macos"))]
            getting: None,
            settings,
            tx,
            rx,
        };
        for (i, ai) in AIS.iter().enumerate() {
            w.look(i);
            if matches!(ai.how, How::Local(_)) {
                w.fetch(&cc.egui_ctx, i);
            }
        }
        Ok(w)
    }

    fn saved(&self, i: usize, field: &str) -> Option<&str> {
        self.settings["agents"][AIS[i].name][field].as_str()
    }

    fn url(&self, i: usize) -> String {
        match AIS[i].how {
            How::App(_) => String::new(),
            How::Key(url, _) => url.into(),
            How::Local(url) => self.saved(i, "url").unwrap_or(url).into(),
        }
    }

    fn default_ai(&self) -> &str {
        self.settings["default"].as_str().unwrap_or("claude")
    }

    /// Bring one row up to date.
    fn look(&mut self, i: usize) {
        let ai = &AIS[i];
        let model = self.saved(i, "model").filter(|m| *m != NO_MODEL).map(String::from);
        let runs = !self.rows[i].models.is_empty();
        let (ready, has_key, status) = match ai.how {
            How::App(p) if config::find_program(p).is_some() => (true, false, "Ready, uses your subscription".into()),
            How::App(_) => (false, false, "App not installed".into()),
            How::Key(url, var) => match (keys::has(url) || std::env::var_os(var).is_some(), model) {
                (false, _) => (false, false, "Needs a key".into()),
                (true, Some(m)) => (true, true, m),
                // It comes with a model.
                (true, None) if ai.name == "deepseek" => (true, true, "Ready".into()),
                (true, None) => (false, true, "Pick a model".into()),
            },
            How::Local(_) => match model {
                _ if !runs => (false, false, "Not running".into()),
                Some(m) => (true, false, m),
                None => (false, false, "Running, pick a model".into()),
            },
        };
        let row = &mut self.rows[i];
        (row.ready, row.has_key, row.status) = (ready, has_key, status);
    }

    /// Ask a server for its models, which also tests the key.
    fn fetch(&mut self, ctx: &Context, i: usize) {
        if std::mem::replace(&mut self.rows[i].waits, true) {
            return;
        }
        let (tx, ctx, url) = (self.tx.clone(), ctx.clone(), self.url(i));
        let how = AIS[i].how;
        std::thread::spawn(move || {
            let key = match how {
                How::Key(_, var) => keys::get(&url).or_else(|| std::env::var(var).ok()),
                _ => None,
            };
            let _ = tx.send((i, agent::models(&url, key.as_deref())));
            ctx.request_repaint();
        });
    }

    fn hear(&mut self) {
        if let Some(sent) = self.sends.as_ref().and_then(|s| s.try_recv().ok()) {
            self.sends = None;
            self.note = match sent {
                Ok(()) => (GOOD, "Sent. Look at your phone.".into()),
                Err(e) => (BAD, e),
            };
        }
        while let Ok((i, answer)) = self.rx.try_recv() {
            self.rows[i].waits = false;
            let failed = answer.as_ref().err().cloned();
            self.rows[i].models = answer.unwrap_or_default();
            self.look(i);
            if failed.is_some() && self.rows[i].has_key {
                (self.rows[i].ready, self.rows[i].status) = (false, "Does not answer".into());
            }
            if i != self.picked {
                continue;
            }
            self.note = match failed {
                Some(e) => (BAD, e),
                None if self.rows[i].ready => (GOOD, format!("{} is ready.", AIS[i].title)),
                None => (GOOD, "It works. Now pick a model.".into()),
            };
        }
    }

    fn change(&mut self, edit: impl FnOnce(&mut Value)) -> bool {
        match config::change(edit).and_then(|()| config::raw()) {
            Ok(v) => {
                self.settings = v;
                self.unseen = config::is_changed_by_others();
                true
            }
            Err(e) => {
                self.note = (BAD, e);
                false
            }
        }
    }

    /// Null takes the setting out.
    fn set(&mut self, key: &str, value: Value) -> bool {
        self.note = (SOFT, String::new());
        self.change(|v| match (value, v.as_object_mut()) {
            (Value::Null, Some(all)) => drop(all.remove(key)),
            (value, _) => v[key] = value,
        })
    }

    fn pick(&mut self, ctx: &Context, i: usize) {
        self.forget_typed(ctx);
        self.picked = i;
        self.find.clear();
        self.address = self.url(i);
        self.note = (SOFT, String::new());
        if self.rows[i].has_key && self.rows[i].models.is_empty() {
            self.fetch(ctx, i);
        }
    }

    fn go(&mut self, ctx: &Context, page: Page) {
        self.forget_typed(ctx);
        self.note = (SOFT, String::new());
        self.page = page;
    }

    /// Wipe a typed key, also from the field's undo.
    fn forget_typed(&mut self, ctx: &Context) {
        let mut typed = std::mem::take(&mut self.key).into_bytes();
        typed.fill(0);
        egui::text_edit::TextEditState::default().store(ctx, egui::Id::new("key"));
    }

    fn save_key(&mut self, ctx: &Context, i: usize, url: &str) {
        let saved = keys::save(url, &self.key);
        self.forget_typed(ctx);
        if let Err(e) = saved {
            self.note = (BAD, e);
            return;
        }
        self.note = (SOFT, format!("Checking the key with {}…", AIS[i].title));
        self.rows[i].models.clear();
        self.look(i);
        self.fetch(ctx, i);
        // Written again, so an orb that is open takes the new key.
        self.change(|_| {});
    }

    fn remove_key(&mut self, i: usize, url: &str) {
        if let Err(e) = keys::remove(url) {
            self.note = (BAD, e);
            return;
        }
        let name = AIS[i].name;
        self.change(|v| {
            if v["default"] == name {
                v.as_object_mut().map(|o| o.remove("default"));
            }
            v["agents"].as_object_mut().map(|a| a.remove(name));
        });
        self.rows[i].models.clear();
        self.look(i);
        let left = match self.rows[i].has_key {
            true => "Key removed. Another one is still set in your environment variables.",
            false => "Key removed.",
        };
        self.note = (SOFT, left.into());
    }

    fn use_model(&mut self, i: usize, model: &str) {
        let (ai, url) = (&AIS[i], self.url(i));
        let changed = self.change(|v| {
            let a = &mut v["agents"][ai.name];
            // A program of the same name gives way to the model.
            if a["url"].is_null() {
                *a = json!({});
            }
            (a["url"], a["model"]) = (json!(url), json!(model));
            if let How::Key(_, var) = ai.how {
                a["key_env"] = json!(var);
            }
        });
        if changed {
            self.look(i);
            self.note = (GOOD, format!("{} is ready.", ai.title));
            self.glad = Some(Instant::now() + Duration::from_secs(2));
        }
    }

    fn use_address(&mut self, ctx: &Context, i: usize) {
        let address = self.address.trim().trim_end_matches('/').to_string();
        if agent::check_url(&address) != Ok(true) {
            self.note = (
                BAD,
                "Use an address on this computer, like http://127.0.0.1:8080/v1".into(),
            );
            return;
        }
        if address != self.url(i) {
            self.change(|v| v["agents"][AIS[i].name] = json!({ "url": address, "model": NO_MODEL }));
        }
        self.note = (SOFT, "Looking…".into());
        self.rows[i].models.clear();
        self.fetch(ctx, i);
    }

    /// The orb, with every AI as a molecule around it. A click picks one.
    fn sky(&mut self, ui: &mut Ui) {
        let (area, r) = ui.allocate_exact_size(Vec2::splat(SKY), Sense::click());
        let p = ui.painter_at(area.expand(12.0));
        let mid = area.center();
        let time = ui.input(|i| i.time) as f32;
        let turn = if orb::is_calm() { 0.0 } else { time * 0.06 };
        let lean = egui::emath::Rot2::from_angle(-0.3);
        let on_ring = |k: usize, a: f32| mid + lean * ([76.0, 104.0, 130.0][k % 3] * vec2(a.cos(), a.sin() * 0.86));
        for k in 0..3 {
            let ring: Vec<Pos2> = (0..=72).map(|n| on_ring(k, n as f32 * 5_f32.to_radians())).collect();
            p.line(ring, Stroke::new(1.0_f32, LINE));
        }
        let pose = Pose {
            orb: mid,
            cursor: mid,
            speed: Vec2::ZERO,
            orb_r: 38.0,
            out: 0.0,
            tap: 0.0,
            ring: None,
        };
        let around = p.with_clip_rect(Rect::from_center_size(mid, Vec2::splat(270.0)));
        self.liquid.draw(&around, ui.ctx().viewport_rect(), &self.mood, pose);
        let at = r.interact_pointer_pos().filter(|_| r.clicked());
        let mut hit = None;
        let shown = |(i, (_, row)): &(usize, (&Ai, &Row))| *i < ALWAYS_SHOWN || row.ready || *i == self.picked;
        let shown = AIS.iter().zip(&self.rows).enumerate().filter(shown);
        for (place, (i, (ai, row))) in shown.enumerate() {
            let q = on_ring(place, place as f32 * 2.4 + turn * (1.0 - 0.2 * (place % 3) as f32));
            let (size, edge) = if i == self.picked { (8.5, INK) } else { (6.0, SOFT) };
            p.circle(q, size, if row.ready { ON } else { PANE }, Stroke::new(1.5_f32, edge));
            let font = FontId::proportional(13.0);
            p.text(q + vec2(0.0, 11.0), Align2::CENTER_TOP, ai.title, font, edge);
            if at.is_some_and(|c| c.distance(q) < 24.0) {
                hit = Some(i);
            }
        }
        if let Some(i) = hit {
            self.pick(ui.ctx(), i);
        }
    }

    fn table(&mut self, ui: &mut Ui) {
        let mut hit = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, (ai, row)) in AIS.iter().zip(&self.rows).enumerate() {
            let (r, answer) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            let here = i == self.picked;
            let mut status = if row.waits { "Looking…" } else { &row.status }.to_string();
            if self.default_ai() == ai.name {
                status = format!("Default. {status}");
            }
            answer.widget_info(|| {
                let text = format!("{}, {status}", ai.title);
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, here, text)
            });
            let p = ui.painter_at(r);
            if here || answer.hovered() {
                p.rect_filled(r, 0.0, if here { SHEET } else { SHEET.gamma_multiply(0.5) });
            }
            if answer.has_focus() {
                p.rect_stroke(r, 0.0, Stroke::new(1.5_f32, ON), egui::StrokeKind::Inside);
            }
            p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0_f32, LINE));
            let y = r.center().y;
            let (dot, edge) = if row.ready {
                (ON, ON)
            } else {
                (Color32::TRANSPARENT, SOFT)
            };
            p.circle(pos2(r.left() + 14.0, y), 4.0, dot, Stroke::new(1.5_f32, edge));
            let font = FontId::proportional(14.5);
            let name_at = pos2(r.left() + 28.0, y);
            p.text(name_at, Align2::LEFT_CENTER, ai.title, font.clone(), INK);
            let mut job = egui::text::LayoutJob::simple_singleline(status, font, SOFT);
            job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 140.0);
            let text = p.layout_job(job);
            p.galley(pos2(r.left() + 130.0, y - text.size().y / 2.0), text, SOFT);
            if answer.clicked() {
                hit = Some(i);
            }
        }
        if let Some(i) = hit {
            self.pick(ui.ctx(), i);
        }
    }

    fn key_field(&mut self, ui: &mut Ui, i: usize, url: &str) {
        let hint = match self.rows[i].has_key {
            true => "Saved. Paste a new one to replace it",
            false => "Paste your key",
        };
        let width = ui.available_width() - 110.0;
        let r = ui.add(
            field(&mut self.key)
                .id(egui::Id::new("key"))
                .password(true)
                .hint_text(faint(hint))
                .desired_width(width),
        );
        let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let save = Button::new(RichText::new("Save key").color(DEEP).strong()).fill(ON);
        let clicked = ui.add_enabled(!self.key.is_empty(), save).clicked();
        if (clicked || entered) && !self.key.is_empty() {
            self.save_key(ui.ctx(), i, url);
        }
    }

    fn details(&mut self, ui: &mut Ui) {
        let i = self.picked;
        let ai = &AIS[i];
        ui.label(RichText::new(ai.title).size(16.5).strong());
        let small = match ai.how {
            How::App(p) => {
                let uses = match p {
                    "claude" => "Claude Code on this computer, with your own Claude subscription.",
                    "codex-acp" => "Your ChatGPT plan, through OpenAI's Codex on this computer.",
                    _ => "Its own app on this computer, signed in the way you left it.",
                };
                line(ui, LABEL, "Uses", |ui| ui.label(uses));
                ""
            }
            How::Key(url, _) => {
                line(ui, LABEL, "API key", |ui| self.key_field(ui, i, url));
                if cfg!(windows) {
                    "Windows keeps the key encrypted for your account. It is never shown again, and only sent to this provider. Your requests and pictures of the app in use go there too."
                } else if MAC {
                    "Your keychain keeps the key encrypted. It is never shown again, and only sent to this provider. Your requests and pictures of the app in use go there too."
                } else {
                    "Saving keys works on Windows and macOS only so far. Use the environment variable from the README."
                }
            }
            How::Local(_) => {
                line(ui, LABEL, "Address", |ui| {
                    let width = ui.available_width() - 120.0;
                    ui.add(field(&mut self.address).desired_width(width));
                    if ui.button("Look again").clicked() {
                        self.use_address(ui.ctx(), i);
                    }
                });
                "Nothing leaves this computer."
            }
        };
        let models = self.rows[i].models.clone();
        line(ui, LABEL, if models.is_empty() { "" } else { "Model" }, |ui| {
            if !models.is_empty() {
                let now = self.saved(i, "model").unwrap_or(NO_MODEL).to_string();
                if models.len() > MANY {
                    ui.add(field(&mut self.find).hint_text(faint("search")).desired_width(110.0));
                }
                let wanted = self.find.trim().to_lowercase();
                let fits = |m: &&String| agent::can_chat(m) && m.to_lowercase().contains(&wanted);
                let all: Vec<_> = models.iter().filter(fits).map(|m| (m.as_str(), m.as_str())).collect();
                if let Some(m) = choose(ui, "model", &now, &all) {
                    self.use_model(i, m);
                }
            }
            let ready = self.rows[i].ready;
            if self.default_ai() == ai.name {
                soft(ui, "Answers when you don't name an AI");
            } else if ui.add_enabled(ready, Button::new("Answer by default")).clicked() {
                self.set("default", json!(ai.name));
            } else {
                let mut backup = self.settings["backup"] == ai.name;
                let text = "Step in when the default AI is down or used up";
                if ui
                    .add_enabled(ready || backup, egui::Checkbox::new(&mut backup, text))
                    .changed()
                {
                    self.set("backup", if backup { json!(ai.name) } else { Value::Null });
                }
            }
            if let How::Key(url, _) = ai.how
                && self.rows[i].has_key
                && ui.button("Remove key").clicked()
            {
                self.remove_key(i, url);
            }
        });
        line(ui, LABEL, "", |ui| {
            ui.label(RichText::new(&self.note.1).color(self.note.0))
        });
        ui.label(RichText::new(small).color(SOFT).size(13.0));
    }

    fn ais(&mut self, ui: &mut Ui) {
        let how = "Pick one to connect it. Say \"use Grok to …\" to choose per request.";
        head(ui, "AIs", how);
        ui.horizontal_top(|ui| {
            self.sky(ui);
            ui.add_space(16.0);
            // Half a row more shows that the list goes on.
            let tall = (ALWAYS_SHOWN as f32 + 0.5) * ROW;
            let list = egui::ScrollArea::vertical()
                .max_height(tall)
                .min_scrolled_height(tall)
                .auto_shrink([false, true]);
            ui.vertical(|ui| list.show(ui, |ui| self.table(ui)));
        });
        ui.add_space(12.0);
        ui.separator();
        self.details(ui);
    }

    fn voice(&mut self, ui: &mut Ui) {
        let how = "How you talk to the orb. A new microphone, shortcut or language applies when the orb starts again.";
        head(ui, "Voice", how);
        let mic = self.settings["mic"].as_str().unwrap_or_default().to_lowercase();
        let mics = self.mics.clone();
        // The settings may hold only part of the name.
        let now = mics.iter().find(|m| !mic.is_empty() && m.to_lowercase().contains(&mic));
        let now = now.map_or(mic.as_str(), |m| m);
        let mut all = vec![("", "The system's default")];
        all.extend(mics.iter().map(|m| (m.as_str(), m.as_str())));
        if let Some(m) = line(ui, WIDE_LABEL, "Microphone", |ui| choose(ui, "mic", now, &all)) {
            self.set("mic", if m.is_empty() { Value::Null } else { json!(m) });
        }
        let r = line(ui, WIDE_LABEL, "Shortcut", |ui| ui.add(field(&mut self.hotkey)));
        if r.lost_focus() {
            self.set("hotkey", json!(self.hotkey.trim()));
        }
        let hands_free = self.settings["hands_free"].as_bool().unwrap_or(false);
        let all = [
            ("hold", "Hold to talk"),
            ("press", "Hands-free: press to start, press to stop"),
        ];
        let now = if hands_free { "press" } else { "hold" };
        if let Some(h) = line(ui, WIDE_LABEL, "Talking", |ui| choose(ui, "talking", now, &all)) {
            self.set("hands_free", json!(h == "press"));
        }
        if hands_free {
            let mut warning = "It takes everything said near it as a request, also in a call or a video.".to_string();
            if self.settings["mode"] == "no-ask" {
                warning += " It also acts without asking you: see Permissions.";
            }
            line(ui, WIDE_LABEL, "", |ui| {
                ui.add(egui::Label::new(RichText::new(warning).color(WARN)).wrap())
            });
        }
        let mut live = self.settings["live"].as_bool().unwrap_or(true);
        let r = line(ui, WIDE_LABEL, "While you speak", |ui| {
            ui.checkbox(&mut live, "Start on clear parts, before you let go")
        });
        if r.changed() {
            self.set("live", json!(live));
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            let mut speak = self.settings["speak"].as_bool().unwrap_or(false);
            let r = line(ui, WIDE_LABEL, "Answers", |ui| {
                ui.checkbox(&mut speak, "Read them aloud; speaking to the orb stops it")
            });
            if r.changed() {
                self.set("speak", json!(speak));
            }
            if speak {
                self.reader(ui);
            }
        }
        let is_speech = |m: &&String| m.contains("transcribe") || m.contains("whisper");
        let online: Vec<String> = self.rows[CHATGPT].models.iter().filter(is_speech).cloned().collect();
        let texts: Vec<String> = online.iter().map(|m| format!("OpenAI, {m}")).collect();
        let now = self.settings["speech"]["model"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let mut all = vec![("", "On this computer, free and private")];
        all.extend(online.iter().zip(&texts).map(|(m, t)| (m.as_str(), t.as_str())));
        if let Some(m) = line(ui, WIDE_LABEL, "Speech to text", |ui| choose(ui, "speech", &now, &all)) {
            let service = json!({ "url": OPENAI, "model": m, "key_env": "OPENAI_API_KEY" });
            self.set("speech", if m.is_empty() { Value::Null } else { service });
        }
        if now.is_empty() {
            let all = [("english", "English"), ("european", "25 European languages")];
            let now = self.settings["languages"].as_str().unwrap_or("english").to_string();
            if let Some(l) = line(ui, WIDE_LABEL, "Languages", |ui| choose(ui, "languages", &now, &all)) {
                self.set("languages", json!(l));
            }
            let how = "It hears which one you speak. The first time, it downloads 670 MB.";
            if now == "european" {
                line(ui, WIDE_LABEL, "", |ui| soft(ui, how));
            }
        }
        if online.is_empty() {
            let how = "To use OpenAI's, save a ChatGPT key on the AIs page first.";
            line(ui, WIDE_LABEL, "", |ui| soft(ui, how));
        }
        let hint = "names it gets wrong, with commas between";
        let r = line(ui, WIDE_LABEL, "Your words", |ui| {
            ui.add(field(&mut self.own).hint_text(faint(hint)))
        });
        if r.lost_focus() {
            self.set("words", json!(words(&self.own)));
        }
    }

    /// The voice that reads answers aloud.
    #[cfg(any(windows, target_os = "macos"))]
    fn reader(&mut self, ui: &mut Ui) {
        let voices = self.voices.get_or_insert_with(speaker::voices).clone();
        let voice = self.settings["voice"].as_str().unwrap_or_default();
        let now = speaker::pick(&voices, voice).filter(|_| !voice.is_empty());
        let now = now.map_or(voice, |i| &voices[i]).to_string();
        let now = self.wanted.clone().unwrap_or(now);
        let has_natural = voice::have_model(&KOKORO) == Ok(true);
        let natural = kokoro::VOICES.map(|(name, _)| (name, format!("{name}, natural")));
        let mut all = vec![("", "The system's default")];
        all.extend(natural.iter().map(|(name, text)| (*name, text.as_str())));
        all.extend(voices.iter().map(|v| (v.as_str(), v.as_str())));
        if let Some(v) = line(ui, WIDE_LABEL, "Voice", |ui| choose(ui, "voice", &now, &all)) {
            let needs_files = kokoro::number(v).is_some() && !has_natural;
            // A download that runs goes on.
            self.wanted = needs_files.then(|| v.into());
            if !needs_files {
                self.set("voice", if v.is_empty() { Value::Null } else { json!(v) });
            }
        }
        if self.wanted.is_some() {
            return self.offer(ui);
        }
        let all = [("slow", "Slow"), ("normal", "Normal"), ("fast", "Fast")];
        let speed = self.settings["voice_speed"].as_str().unwrap_or("normal").to_string();
        if let Some(s) = line(ui, WIDE_LABEL, "Speed", |ui| choose(ui, "voice_speed", &speed, &all)) {
            self.set("voice_speed", json!(s));
        }
        // The orb would take the sample for a request.
        let listens = self.settings["hands_free"].as_bool().unwrap_or(false);
        let sample = line(ui, WIDE_LABEL, "", |ui| {
            let button = ui.add_enabled(!listens, Button::new("Play a sample"));
            button.on_disabled_hover_text("Not while hands-free is on: the orb would hear it.")
        });
        if sample.clicked()
            && let Ok(voice) = config::read_voice(&self.settings)
        {
            self.speaker.say("Hello. This is how I read my answers to you.", &voice);
        }
        if let Some(why) = self.speaker.failure() {
            line(ui, WIDE_LABEL, "", |ui| ui.label(RichText::new(why).color(WARN)));
        }
        // What a stopped download left can go as well, but not while one runs.
        let is_getting = self.getting.as_ref().is_some_and(|g| g.load(Relaxed) < 100);
        if has_natural || !is_getting && kokoro::has_files() {
            let text = match has_natural {
                true => format!("Delete the natural voices ({} MB)", KOKORO.megabytes()),
                false => "Delete what was downloaded of the natural voices".into(),
            };
            if line(ui, WIDE_LABEL, "", |ui| ui.button(text)).clicked() {
                self.speaker.drop_natural();
                self.getting = None;
                if kokoro::number(&now).is_some() {
                    self.set("voice", Value::Null);
                }
                self.note = match kokoro::remove() {
                    Ok(()) => (SOFT, "The natural voices are deleted.".into()),
                    Err(e) => (WARN, format!("Not all could be deleted: {e}")),
                };
            }
        }
    }

    /// What the natural voice is good and bad at, before anything is downloaded.
    #[cfg(any(windows, target_os = "macos"))]
    fn offer(&mut self, ui: &mut Ui) {
        let Some(name) = self.wanted.clone() else { return };
        let size = KOKORO.megabytes();
        let good = [
            "It sounds much more like a person than the system's voices.",
            "It runs on this computer: free, and no answer is sent anywhere to be read.",
        ];
        let bad = [
            format!("It downloads {size} MB once, from huggingface.co, and keeps them on your disk."),
            "It starts later: 4 seconds the first time, then 1 or 2; more on a slow computer.".into(),
            "It takes about 550 MB of memory while it reads, and for 5 minutes after.".into(),
            "English only, in an American accent. It can say names and unusual words wrong.".into(),
        ];
        ui.horizontal(|ui| {
            ui.add_space(WIDE_LABEL + ui.spacing().item_spacing.x);
            ui.vertical(|ui| {
                ui.label(RichText::new("What you gain").strong());
                good.iter().for_each(|t| soft(ui, t));
                ui.add_space(6.0);
                ui.label(RichText::new("What it costs you").strong());
                bad.iter().for_each(|t| soft(ui, t));
                ui.add_space(6.0);
                soft(
                    ui,
                    "It is Kokoro 82M, an open model under the Apache 2.0 licence. You can delete it here again.",
                );
            });
        });
        let at = self.getting.as_ref().map(|g| g.load(Relaxed));
        line(ui, WIDE_LABEL, "", |ui| match at {
            Some(n @ ..100) => {
                ui.label(format!("Downloading, {n}% of {size} MB. Closing this window stops it."));
                ui.ctx().request_repaint_after(Duration::from_millis(300));
            }
            Some(100) => {
                (self.wanted, self.getting) = (None, None);
                self.set("voice", json!(name));
            }
            failed => {
                if failed.is_some() {
                    ui.label(RichText::new("The download failed.").color(WARN));
                }
                if ui.button(format!("Download {size} MB")).clicked() {
                    self.getting = Some(voice::prepare(&KOKORO));
                }
                if ui.button("No, thanks").clicked() {
                    self.wanted = None;
                }
            }
        });
    }

    fn orb(&mut self, ui: &mut Ui) {
        head(ui, "Orb", "How it looks. Changes show at once.");
        let all = [("small", "Small"), ("medium", "Medium"), ("large", "Large")];
        let now = self.settings["size"].as_str().unwrap_or("medium").to_string();
        if let Some(s) = line(ui, WIDE_LABEL, "Size", |ui| choose(ui, "size", &now, &all)) {
            self.set("size", json!(s));
        }
        for (key, label, text, usual) in [
            ("animation", "Movement", "Orbits and a moving surface", true),
            (
                "shrink",
                "When idle",
                "Shrink to a small dot; point at it to bring it back",
                false,
            ),
        ] {
            let mut on = self.settings[key].as_bool().unwrap_or(usual);
            if line(ui, WIDE_LABEL, label, |ui| ui.checkbox(&mut on, text)).changed() {
                self.set(key, json!(on));
            }
        }
        let colours =
            "The colour says what it does, also as a dot: blue listens, purple works, yellow asks you, green is done.";
        soft(ui, colours);
    }

    fn permissions(&mut self, ui: &mut Ui) {
        head(ui, "Permissions", "What SpaceLaunch may do without checking with you.");
        let all = [
            ("ask", "Ask me first"),
            ("no-ask", "Don't ask"),
            ("dry-run", "Practice only, change nothing"),
        ];
        let now = self.settings["mode"].as_str().unwrap_or("ask").to_string();
        if let Some(m) = line(ui, WIDE_LABEL, "Before it acts", |ui| choose(ui, "mode", &now, &all)) {
            self.set("mode", json!(m));
        }
        if now == "no-ask" {
            let warning = RichText::new("It also pays, sends and deletes without asking.").color(WARN);
            line(ui, WIDE_LABEL, "", |ui| ui.label(warning));
        }
        let mut front = self.settings["front"].as_bool().unwrap_or(true);
        let r = line(ui, WIDE_LABEL, "Window", |ui| {
            ui.checkbox(&mut front, "Bring the app it uses to the front")
        });
        if r.changed() {
            self.set("front", json!(front));
        }
        if let Some(mut on) = orb::starts_with_system() {
            let r = line(ui, WIDE_LABEL, "Start", |ui| {
                ui.checkbox(
                    &mut on,
                    if MAC {
                        "Open the orb when I sign in"
                    } else {
                        "Open the orb when I sign in to Windows"
                    },
                )
            });
            if r.changed()
                && let Err(e) = orb::start_with_system(on)
            {
                self.note = (BAD, e);
            }
        }
        if updates::way().is_some() {
            let mut on = self.settings["updates"].as_bool().unwrap_or(true);
            let r = line(ui, WIDE_LABEL, "Updates", |ui| {
                ui.checkbox(&mut on, "Look once a day for a new version and tell me")
                    .on_hover_text(
                        "It asks GitHub for the number of the newest version. Nothing is installed until you say so.",
                    )
            });
            if r.changed() {
                self.set("updates", json!(on));
            }
        }
        let hint = "words, with commas between";
        let r = line(ui, WIDE_LABEL, "Always ask about", |ui| {
            ui.add(field(&mut self.ask).hint_text(faint(hint)))
        });
        if r.lost_focus() {
            self.set("always_ask", json!(words(&self.ask)));
        }
        let hint = "apps, with commas between";
        let r = line(ui, WIDE_LABEL, "Never open", |ui| {
            ui.add(field(&mut self.never).hint_text(faint(hint)))
        });
        if r.lost_focus() {
            self.set("never_apps", json!(words(&self.never)));
        }
        soft(
            ui,
            "Password managers and this window are never opened, whatever is set here.",
        );
    }

    fn memory(&mut self, ui: &mut Ui) {
        let how = "What it learned about your apps, whichever AI did it. Say \"and remember how to do this\", or let the same steps work twice, and it does the task without an AI.";
        head(ui, "Memory", how);
        soft(ui, "Every AI should always know or do this:");
        let hint = "Call me Sam. Use Outlook for mail.";
        let text = TextEdit::multiline(&mut self.instructions).desired_rows(3);
        let text = text.hint_text(faint(hint)).margin(Margin::symmetric(10, 7));
        if ui.add(text.desired_width(f32::INFINITY)).lost_focus() {
            let own = self.instructions.trim();
            self.set("instructions", if own.is_empty() { Value::Null } else { json!(own) });
        }
        ui.add_space(12.0);
        let Some(dir) = config::load().ok().and_then(|c| c.memory().skills) else {
            return;
        };
        let found = learned(&dir);
        if found.is_empty() {
            soft(ui, "Nothing yet. It keeps what works while you use it.");
        }
        for (app, tasks) in found {
            let count = if tasks == 1 {
                "1 task"
            } else {
                &format!("{tasks} tasks")
            };
            line(ui, WIDE_LABEL, &app, |ui| ui.label(count));
        }
        if (cfg!(windows) || MAC) && dir.is_dir() && ui.button("Open the folder").clicked() {
            // It only shows the folder; when that fails, there is nothing to undo.
            let _ = std::process::Command::new(if MAC { "/usr/bin/open" } else { "explorer" })
                .arg(&dir)
                .spawn();
        }
    }

    fn sessions(&mut self, ui: &mut Ui) {
        let what = "Start, follow and stop Claude Code, Codex and OpenCode from the orb, without another AI. They may only be started in the folders you name here, and in folders inside them.";
        head(ui, "Sessions", what);
        let mut folders: Vec<String> = self.settings["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| Some(f.as_str()?.to_string()))
            .collect();
        let before = folders.len();
        folders.retain(|f| {
            let r = line(ui, WIDE_LABEL, "Folder", |ui| {
                let remove = ui.button("Remove").clicked();
                ui.label(f);
                remove
            });
            !r
        });
        let mut changed = folders.len() != before;
        let r = line(ui, WIDE_LABEL, "Add a folder", |ui| {
            let r = ui.add(field(&mut self.folder).hint_text(faint("paste its path, or drop it here")));
            r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) || ui.button("Add").clicked()
        });
        let mut new: Vec<String> = Vec::new();
        if r {
            new.push(self.folder.trim().trim_matches('"').into());
        }
        let dropped = ui.input(|i| i.raw.dropped_files.clone());
        new.extend(
            dropped
                .into_iter()
                .filter_map(|f| Some(f.path?.to_string_lossy().into())),
        );
        let mut wrong = None;
        for f in new {
            match add_folder(&mut folders, &f) {
                Ok(()) => changed = true,
                Err(e) => wrong = Some(e),
            }
        }
        if changed {
            // Written by hand, one of these keeps every setting from being saved.
            folders.retain(|f| Path::new(f).is_absolute());
            let saved = self.set(
                "projects",
                if folders.is_empty() {
                    Value::Null
                } else {
                    json!(folders)
                },
            );
            if saved && wrong.is_none() {
                self.folder.clear();
            }
        }
        if let Some(e) = wrong {
            self.note = (BAD, e);
        }
        ui.add_space(12.0);
        if folders.is_empty() {
            return soft(ui, "Off, until there is a folder here.");
        }
        soft(ui, "Then say to the orb, or type:");
        for say in [
            "What's running?",
            "Start claude in money manager to fix the login test",
            "Tell the money manager session to add a test",
            "What did the money manager session say?",
        ] {
            ui.label(say);
        }
        soft(
            ui,
            "The orb tells you when one is done or needs you. Each uses the plan or key of its own app.",
        );
    }

    fn phone(&mut self, ui: &mut Ui) {
        let what = "When you are away from the computer: a message on your phone that a question waits, a request is done, or an AI session needs you. Off until you set it up.";
        head(ui, "Phone", what);
        if platform::idle().is_none() {
            return soft(ui, "On Windows only so far.");
        }
        let mut did = None;
        if !self.phone.0 {
            soft(ui, "It uses ntfy, a free and open source app for Android and iPhone.");
            ui.hyperlink_to("Get the app", "https://ntfy.sh/#subscribe-phone");
            ui.add_space(12.0);
            let create = Button::new(RichText::new("Create my address").color(DEEP).strong()).fill(ON);
            if ui.add(create).clicked() {
                did = Some(phone::create().map(|()| "Now add it in the app on your phone."));
            }
            ui.add_space(12.0);
            let own = line(ui, WIDE_LABEL, "Your own server", |ui| {
                let r =
                    ui.add(field(&mut self.own_phone).hint_text(faint("https://my-server.example/my-secret-topic")));
                r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) || ui.button("Use").clicked()
            });
            if own && !self.own_phone.trim().is_empty() {
                did = Some(phone::save(&self.own_phone).map(|()| "Now add it in the app on your phone."));
            }
        } else {
            let shown = self.phone.1.then(phone::address).flatten();
            line(ui, WIDE_LABEL, "Address", |ui| {
                ui.label(shown.as_deref().unwrap_or("Saved. Keep it to yourself."));
                let b = if shown.is_some() { "Hide" } else { "Show" };
                if ui.button(b).clicked() {
                    self.phone.1 = !self.phone.1;
                }
            });
            soft(
                ui,
                "In the ntfy app: +, then type the part after the last slash as the topic. With your own server, enter that too.",
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.sends.is_none(), Button::new("Send a test"))
                    .clicked()
                {
                    let (tx, rx) = channel();
                    self.sends = Some(rx);
                    self.note = (SOFT, "Sending\u{2026}".into());
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(phone::send("It works."));
                        ctx.request_repaint();
                    });
                }
                if ui.button("Turn off").clicked() {
                    did = Some(phone::remove().map(|()| "Off. You can remove the topic in the app too."));
                }
            });
        }
        ui.add_space(12.0);
        for say in [
            "Sent only when nobody has used the mouse or keyboard for two minutes after it happened, or 20 seconds when SpaceLaunch asks for your yes.",
            "It says only that something happened: never what you asked, what was answered, or any name.",
            "The message server can read it, and so can anyone who knows the address. SpaceLaunch must be open.",
        ] {
            soft(ui, say);
        }
        if let Some(did) = did {
            // A test still under way was for the address before.
            self.sends = None;
            self.phone = (phone::address().is_some(), false);
            self.own_phone.clear();
            self.note = match did {
                Ok(said) => (GOOD, said.into()),
                Err(e) => (BAD, e),
            };
        }
    }

    fn activity(&mut self, ui: &mut Ui) {
        head(ui, "Activity", "What repeats, and what was done today.");
        ui.label(RichText::new("Repeats").strong());
        // The orb adds to both while this is open.
        if self.diary.2.elapsed() > Duration::from_secs(2) {
            self.diary = day();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(2));
        match &self.diary.1 {
            Err(e) => _ = ui.label(RichText::new(e).color(BAD)),
            Ok(all) if all.is_empty() => soft(ui, "Nothing yet. Say \"every weekday at 9, ...\" to the orb."),
            Ok(_) => {}
        }
        for (i, e) in self.diary.1.clone().unwrap_or_default().iter().enumerate() {
            let gone = ui.push_id(i, |ui| {
                line(ui, WIDE_LABEL, &e.when.to_string(), |ui| {
                    let gone = ui.button("Remove").clicked();
                    let place = match &e.app {
                        Some(_) => e.title.clone(),
                        None => format!(
                            "{} in {}",
                            e.who,
                            e.folder.file_name().unwrap_or_default().to_string_lossy()
                        ),
                    };
                    ui.add(egui::Label::new(&e.task).truncate()).on_hover_text(place);
                    gone
                })
            });
            if gone.inner {
                self.note = match timetable::remove(e) {
                    Ok(()) => (GOOD, "Removed.".into()),
                    Err(e) => (BAD, e),
                };
                self.diary = day();
            }
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Today").strong());
            if !self.diary.0.all.is_empty() && ui.button("Clear").clicked() {
                self.note = match diary::clear() {
                    Ok(()) => (GOOD, "Cleared.".into()),
                    Err(e) => (BAD, e),
                };
                self.diary = day();
            }
        });
        soft(
            ui,
            "Your requests in your own words, and the steps in apps as they were really done, without what was typed there. It stays on this computer and is deleted tomorrow, or the next time SpaceLaunch runs.",
        );
        ui.add_space(6.0);
        if self.diary.0.all.is_empty() {
            return soft(ui, "Nothing yet.");
        }
        ui.spacing_mut().interact_size.y = 20.0;
        ui.spacing_mut().item_spacing.y = 2.0;
        // The newest first, and what was done under what was asked for it.
        let all = &self.diary.0.all;
        let is_start = |i: &usize| *i == 0 || matches!(all[*i].1, What::Asked(_));
        let starts: Vec<usize> = (0..all.len()).filter(is_start).collect();
        for (n, &from) in starts.iter().enumerate().rev() {
            let to = starts.get(n + 1).copied().unwrap_or(all.len());
            let mut before = &u16::MAX;
            for (minute, what) in &all[from..to] {
                ui.horizontal(|ui| {
                    ui.set_height(20.0);
                    let at = format!("{}:{:02}", minute / 60, minute % 60);
                    let at = RichText::new(if minute != before { at } else { String::new() }).color(SOFT);
                    before = minute;
                    ui.allocate_ui(egui::vec2(56.0, 20.0), |ui| {
                        ui.set_min_width(56.0);
                        ui.label(at);
                    });
                    match what {
                        What::Asked(said) => ui.add(egui::Label::new(said).truncate()),
                        What::Did(app, steps, by_ai) => {
                            let by = if *by_ai { "" } else { ", without an AI" };
                            let text = format!("{app}{by}: {}", steps.join(", "));
                            ui.add(egui::Label::new(RichText::new(text).color(SOFT)).truncate())
                                .on_hover_text(steps.join("\n"))
                        }
                    };
                });
            }
            ui.add_space(10.0);
        }
    }

    fn about(&mut self, ui: &mut Ui) {
        let title = format!("SpaceLaunch {}", env!("CARGO_PKG_VERSION"));
        let what = "Lets the AI you already use see and use your apps. Free and open source (MIT).";
        head(ui, &title, what);
        ui.hyperlink_to("Source, help and updates", "https://github.com/RitvikDayal/spacelaunch");
        if let Some(p) = config::path() {
            soft(ui, &format!("Settings file: {}", p.display()));
        }
    }

    /// Nothing else can be done here until the user has looked.
    fn look_first(&mut self, ui: &mut Ui) {
        let why = "Another program changed the settings file, so SpaceLaunch waits for you. If you edited it yourself, all is well. If not, an AI may have tried to give itself more rights.";
        head(ui, "Are these your settings?", why);
        ui.label(config::in_words(&self.settings));
        ui.add_space(12.0);
        if ui.button("Use these settings").clicked() {
            match config::accept(&self.settings) {
                Ok(()) => (self.unseen, self.note) = (false, (GOOD, "They count again.".into())),
                Err(e) => self.note = (BAD, e),
            }
        }
        if let Some(p) = config::path() {
            soft(
                ui,
                &format!("To change them first, edit {} and open this window again.", p.display()),
            );
        }
    }

    fn pages(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (n, (page, name, _)) in PAGES.into_iter().enumerate() {
            let keys = RichText::new(format!("{}+{}", if MAC { "Cmd" } else { "Ctrl" }, n + 1))
                .color(SOFT)
                .size(12.5);
            let b = Button::new(name)
                .shortcut_text(keys)
                .fill(if page == self.page { SHEET } else { DEEP })
                .stroke(Stroke::NONE)
                .min_size(vec2(ui.available_width(), 34.0));
            if ui.add(b).clicked() {
                self.go(ui.ctx(), page);
            }
        }
    }
}

const MAC: bool = cfg!(target_os = "macos");
/// Stands in the settings until a model is picked, because one is needed there.
const NO_MODEL: &str = "Pick a model";

impl eframe::App for Window {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.hear();
        let glad = self.glad.is_some_and(|t| t > Instant::now());
        let state = if glad { State::Done } else { State::Idle };
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        let pace = if orb::is_calm() { 0.15 } else { 1.0 };
        self.mood.step(state, 0.0, dt, pace);
        for (page, _, key) in PAGES {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)) {
                self.go(ctx, page);
            }
        }
        let side = Frame::new().fill(DEEP).inner_margin(8);
        SidePanel::left("pages")
            .exact_width(170.0)
            .resizable(false)
            .frame(side)
            .show(ctx, |ui| self.pages(ui));
        let main = Frame::new().fill(PANE).inner_margin(Margin::symmetric(26, 20));
        CentralPanel::default().frame(main).show(ctx, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                match self.page {
                    _ if self.unseen => self.look_first(ui),
                    Page::Ais => return self.ais(ui),
                    Page::Voice => self.voice(ui),
                    Page::Orb => self.orb(ui),
                    Page::Permissions => self.permissions(ui),
                    Page::Memory => self.memory(ui),
                    Page::Sessions => self.sessions(ui),
                    Page::Phone => self.phone(ui),
                    Page::Activity => self.activity(ui),
                    Page::About => self.about(ui),
                }
                ui.label(RichText::new(&self.note.1).color(self.note.0));
            });
        });
        // Only the orb moves, so nothing is drawn quickly when nobody looks.
        let seen = ctx.input(|i| i.focused) && self.page == Page::Ais;
        ctx.request_repaint_after(Duration::from_millis(if seen { 33 } else { 1000 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_read_and_written_the_same() {
        assert_eq!(words(" pay , ,send"), ["pay", "send"]);
        assert_eq!(list(&json!(words("pay, send"))), "pay, send");
    }
    #[test]
    fn a_session_folder_is_there_and_not_everything() {
        let dir = std::env::temp_dir();
        let mut all = Vec::new();
        add_folder(&mut all, dir.to_str().unwrap()).unwrap();
        add_folder(&mut all, dir.to_str().unwrap()).unwrap();
        assert_eq!(all.len(), 1, "named twice, there once");
        let home = std::env::home_dir().unwrap();
        let above = home.parent().unwrap().to_str().unwrap().to_string();
        let home = home.to_str().unwrap();
        let mut bad: Vec<String> = ["", "projects", home, &above].map(String::from).into();
        bad.extend(["/.", "/../", "/.."].map(|end| format!("{home}{end}")));
        if cfg!(windows) {
            bad.extend([home.to_lowercase(), format!("{home}."), format!(r"\\?\{home}")]);
            bad.push(format!(r"\\localhost\{}", home.replace(':', "$")));
            // It would take 20 seconds to find out that nobody is there.
            bad.push(r"\\192.0.2.1\share\code".into());
        }
        let asked = std::time::Instant::now();
        for bad in bad
            .iter()
            .map(String::as_str)
            .chain([if cfg!(windows) { "C:\\" } else { "/" }])
        {
            assert!(add_folder(&mut all, bad).is_err(), "{bad:?}");
        }
        assert!(asked.elapsed().as_secs() < 5, "looked for another computer");
        assert!(add_folder(&mut all, dir.join("not there").to_str().unwrap()).is_err());
        assert_eq!(all.len(), 1);
    }
}
