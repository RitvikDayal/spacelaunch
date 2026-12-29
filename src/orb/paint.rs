//! Draws the orb: its liquid body, the molecules around it and the cursor.
//! The approved design this follows is design/orb.html.

use std::f32::consts::TAU;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontId, PaintCallback, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2,
    vec2,
};
use eframe::egui_glow::CallbackFn;
use eframe::glow::{self, HasContext};

use crate::link::{self, Mark, State};

type Rgb = [f32; 3];

/// How a state looks: colours, how restless the liquid is, how the molecules move.
struct Look {
    mid: u32,
    light: u32,
    deep: u32,
    wobble: f32,
    flow: f32,
    spin: f32,
    spread: f32,
    rings: f32,
}

const fn look(c: [u32; 3], wobble: f32, flow: f32, spin: f32, spread: f32, rings: f32) -> Look {
    let [mid, light, deep] = c;
    Look {
        mid,
        light,
        deep,
        wobble,
        flow,
        spin,
        spread,
        rings,
    }
}

fn look_of(s: State) -> Look {
    match s {
        State::Idle => look([0x7f9cc4, 0xeaf2ff, 0x1c2a44], 0.035, 0.25, 0.45, 1.0, 0.5),
        State::Listening => look([0x0fc3e8, 0xd6fbff, 0x044a78], 0.06, 0.9, 0.9, 1.08, 0.75),
        State::Thinking => look([0x8b4dff, 0xffa8ec, 0x1f0c63], 0.075, 1.7, 2.6, 0.94, 0.95),
        State::Acting => look([0xff3f7f, 0xffc3a0, 0x6b0838], 0.05, 1.2, 1.5, 1.0, 0.7),
        State::Asking => look([0xffae12, 0xfff2b8, 0x7a3a00], 0.03, 0.5, 0.12, 1.12, 1.0),
        State::Done => look([0x1fcf74, 0xdcffe6, 0x03502f], 0.04, 0.5, 1.0, 1.3, 0.55),
        State::Stopped => look([0xb3261e, 0xff9b8f, 0x3a0503], 0.008, 0.08, 0.0, 0.82, 0.18),
    }
}

fn rgb(c: u32) -> Rgb {
    [16, 8, 0].map(|s| (c >> s & 255) as f32 / 255.0)
}

fn color(c: Rgb, alpha: f32) -> Color32 {
    let [r, g, b] = c.map(|v| (v * 255.0) as u8);
    Color32::from_rgba_unmultiplied(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

/// The look right now, always on its way to the look of the state.
#[derive(Clone)]
pub struct Mood {
    mid: Rgb,
    pub light: Rgb,
    deep: Rgb,
    wobble: f32,
    flow: f32,
    spin: f32,
    spread: f32,
    rings: f32,
    // They only grow; in f32 the small steps would stop counting after days.
    time: f64,
    turned: f64,
    leaned: f32,
    pub level: f32,
}

impl Default for Mood {
    fn default() -> Mood {
        let l = look_of(State::Idle);
        Mood {
            mid: rgb(l.mid),
            light: rgb(l.light),
            deep: rgb(l.deep),
            wobble: l.wobble,
            flow: l.flow,
            spin: l.spin,
            spread: l.spread,
            rings: l.rings,
            time: 0.0,
            turned: 0.0,
            leaned: 0.0,
            level: 0.0,
        }
    }
}

impl Mood {
    /// `pace`: 1 as designed, 0 still.
    pub fn step(&mut self, state: State, loud: f32, dt: f32, pace: f32) {
        let to = look_of(state);
        let near = |rate: f32| 1.0 - (-dt * rate).exp();
        let (e, slow) = (near(5.0), near(4.0));
        for (now, to) in [
            (&mut self.mid, to.mid),
            (&mut self.light, to.light),
            (&mut self.deep, to.deep),
        ] {
            for (v, t) in now.iter_mut().zip(rgb(to)) {
                *v += (t - *v) * e;
            }
        }
        self.wobble += (to.wobble - self.wobble) * e;
        self.flow += (to.flow - self.flow) * e;
        self.spin += (to.spin - self.spin) * slow;
        self.spread += (to.spread - self.spread) * slow;
        self.rings += (to.rings - self.rings) * slow;
        self.level += (loud - self.level) * near(if loud > self.level { 22.0 } else { 8.0 });
        self.time += f64::from(dt * self.flow * pace);
        self.turned += f64::from(dt * self.spin * pace);
        self.leaned += dt * if state == State::Thinking { 0.61 } else { 0.06 } * pace;
    }

    pub fn accent(&self) -> Color32 {
        color(self.light, 1.0)
    }
}

#[derive(Clone)]
pub struct Liquid {
    program: glow::Program,
    vao: glow::VertexArray,
}

/// Where the orb and its cursor are, in points of the window drawn into.
#[derive(Clone, Copy)]
pub struct Pose {
    pub orb: Pos2,
    pub cursor: Pos2,
    pub speed: Vec2,
    pub orb_r: f32,
    /// 0 docked on the orb, 1 away from it.
    pub out: f32,
    /// 1 right after a click, fading.
    pub tap: f32,
    /// How far the ring around what it points at reaches.
    pub ring: Option<f32>,
}

impl Liquid {
    pub fn new(gl: &glow::Context) -> Result<Liquid, String> {
        const VERTEX: &str = "#version 330\nvoid main() { gl_Position = vec4(gl_VertexID == 1 ? 3 : -1, gl_VertexID == 2 ? 3 : -1, 0, 1); }";
        // SAFETY: plain GL calls on the context that is current while the app starts.
        unsafe {
            let program = gl.create_program()?;
            for (kind, source) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, include_str!("orb.frag")),
            ] {
                let s = gl.create_shader(kind)?;
                gl.shader_source(s, source);
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    return Err(gl.get_shader_info_log(s));
                }
                gl.attach_shader(program, s);
                gl.delete_shader(s);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            Ok(Liquid {
                program,
                vao: gl.create_vertex_array()?,
            })
        }
    }

    pub fn draw(&self, painter: &Painter, area: Rect, m: &Mood, s: Pose) {
        let (program, vao) = (self.program, self.vao);
        // What it points at must stay readable.
        let drop = if s.ring.is_some() { NOWHERE } else { s.cursor };
        let drop_r = 17.0 - s.out * 10.0 + s.tap * 7.0;
        let one = [
            ("time", m.time as f32),
            ("wobble", m.wobble),
            ("level", m.level),
            ("px", 0.8),
            ("orb_r", s.orb_r),
            ("drop_r", drop_r),
        ];
        let three = [("mid", m.mid), ("light", m.light), ("deep", m.deep)];
        let draw = move |info: eframe::egui::PaintCallbackInfo, p: &eframe::egui_glow::Painter| {
            let (gl, k) = (p.gl(), info.pixels_per_point);
            // SAFETY: egui makes the context current for the callback and resets its state after.
            unsafe {
                let at = |name| gl.get_uniform_location(program, name);
                gl.use_program(Some(program));
                gl.bind_vertex_array(Some(vao));
                let [w, h] = info.screen_size_px.map(|v| v as f32);
                gl.uniform_2_f32(at("screen").as_ref(), w, h);
                for (name, v) in [("orb", s.orb.to_vec2()), ("drop", drop.to_vec2())] {
                    gl.uniform_2_f32(at(name).as_ref(), v.x * k, v.y * k);
                }
                gl.uniform_2_f32(at("speed").as_ref(), s.speed.x * 0.02, s.speed.y * 0.02);
                for (name, v) in one {
                    let scale = if matches!(name, "px" | "orb_r" | "drop_r") {
                        k
                    } else {
                        1.0
                    };
                    gl.uniform_1_f32(at(name).as_ref(), v * scale);
                }
                for (name, [r, g, b]) in three {
                    gl.uniform_3_f32(at(name).as_ref(), r, g, b);
                }
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
        };
        painter.add(PaintCallback {
            rect: area,
            callback: Arc::new(CallbackFn::new(draw)),
        });
    }
}

/// An orbit: tilt, turn, radius, direction and speed, and the atoms of its
/// molecule as distance and angle from the first one, and size.
type Ring = (f32, f32, f32, f32, &'static [(f32, f32, f32)]);
const RINGS: [Ring; 3] = [
    (0.32, -0.5, 1.62, 1.0, &[(0.0, 0.0, 3.1), (7.0, 0.6, 1.9)]),
    (
        0.26,
        0.62,
        1.86,
        -0.74,
        &[(0.0, 0.0, 2.5), (6.0, 2.4, 1.6), (6.0, 4.2, 1.6)],
    ),
    (0.4, 1.62, 2.1, 0.55, &[(0.0, 0.0, 2.1)]),
];

/// The molecules around the orb. The first one leaves with the cursor.
pub fn orbits(p: &Painter, m: &Mood, s: Pose) {
    for (i, (tilt, turn, radius, speed, atoms)) in RINGS.into_iter().enumerate() {
        let n = i as f32;
        let lean = turn + m.leaned * if i % 2 == 1 { -1.0 } else { 1.0 };
        let r = s.orb_r * radius * m.spread * (1.0 + m.level * 0.132 * (n + 1.0));
        let (sin, cos) = lean.sin_cos();
        let centre = s.orb - s.speed * 0.012 * (n + 1.0);
        // The third number is how near it is: 1 in front, -1 behind.
        let at = |t: f32| {
            let (u, v) = (t.cos() * r, t.sin() * r * tilt);
            (centre + vec2(u * cos - v * sin, u * sin + v * cos), t.sin())
        };
        let hidden = |(q, z): (Pos2, f32)| z < 0.0 && q.distance(s.orb) < s.orb_r * 0.99;
        const STEPS: usize = 96;
        let ring: Vec<_> = (0..=STEPS).map(|i| at(i as f32 / STEPS as f32 * TAU)).collect();
        for w in ring.windows(2).filter(|w| !hidden(w[0]) && !hidden(w[1])) {
            let near = (w[1].1 + 1.0) / 2.0;
            let line = Stroke::new(0.8 + 0.5 * near, color(m.light, (0.13 + 0.3 * near) * m.rings));
            p.line_segment([w[0].0, w[1].0], line);
        }
        let t = m.turned as f32 * speed * 1.6 + n * 2.1;
        let gone = if i == 0 { s.out } else { 0.0 };
        if gone >= 1.0 {
            continue;
        }
        for k in (1..=6).rev().map(|k| k as f32) {
            let q = at(t - speed.signum() * k * 0.07 * (0.4 + m.spin * 0.5));
            if !hidden(q) {
                p.circle_filled(q.0, 1.8, color(m.light, 0.2 * (1.0 - k / 7.0) * m.rings * (1.0 - gone)));
            }
        }
        let here = at(t);
        if !hidden(here) {
            molecule(p, m, here.0, here.1, m.turned as f32 * 2.0 + n, atoms, 1.0 - gone);
        }
    }
}

/// How much of something is done, 0 to 1, as an arc around the orb.
pub fn progress(p: &Painter, m: &Mood, s: Pose, done: f32) {
    let r = s.orb_r * 1.28;
    let at = |i: u32| s.orb + Vec2::angled(-TAU / 4.0 + TAU * done * i as f32 / 64.0) * r;
    let line = Stroke::new(3.0_f32, color(m.light, 0.9));
    p.add(Shape::line((0..=64).map(at).collect(), line));
}

/// The microphone is open while the orb shows something else.
pub fn open_mic(p: &Painter, s: Pose) {
    let at = s.orb + Vec2::splat(s.orb_r * 0.78);
    let blue = Color32::from_rgb(0x0f, 0xc3, 0xe8);
    p.circle(at, 6.0, blue, Stroke::new(2.0_f32, Color32::from_rgb(0x04, 0x4a, 0x78)));
}

/// Live is on: a red ring all the way round, and the light of a camera.
pub fn live(p: &Painter, s: Pose) {
    let red = Color32::from_rgb(0xff, 0x3b, 0x30);
    p.circle_stroke(s.orb, s.orb_r + 7.0, Stroke::new(3.0_f32, red));
    let at = s.orb + vec2(s.orb_r, -s.orb_r) * 0.78;
    p.circle(at, 8.0, red, Stroke::new(2.0_f32, Color32::WHITE));
}

fn molecule(p: &Painter, m: &Mood, at: Pos2, near: f32, turn: f32, atoms: &[(f32, f32, f32)], alpha: f32) {
    let depth = 0.72 + 0.14 * (near + 1.0);
    let place = |(d, a, _): (f32, f32, f32)| at + Vec2::angled(a + turn) * d * depth;
    for a in &atoms[1..] {
        p.line_segment(
            [at, place(*a)],
            Stroke::new(1.1_f32, color(m.light, 0.75 * depth * alpha)),
        );
    }
    let pale = m.light.map(|v| v + (1.0 - v) * 0.4);
    for (i, a) in atoms.iter().enumerate() {
        let (q, r) = (place(*a), a.2 * depth);
        for (more, glow) in [(4.0, 0.08), (2.5, 0.14), (1.2, 0.25)] {
            p.circle_filled(q, r + more, color(m.mid, glow * alpha));
        }
        p.circle_filled(q, r, color(if i == 0 { pale } else { m.mid }, alpha));
    }
}

/// The smallest and the largest ring; a larger one would leave the cursor's window.
const RING: (f32, f32) = (24.0, 62.0);

/// The cursor, and the molecule that circles it while it is away.
pub fn cursor(p: &Painter, m: &Mood, s: Pose, seconds: f32) {
    let t = seconds * 2.6;
    let lead = |front: bool| {
        if s.ring.is_none() && s.out > 0.5 && (t.sin() >= 0.0) == front {
            let at = s.cursor + vec2(t.cos() * 27.0, t.sin() * 11.0);
            molecule(p, m, at, t.sin(), t, RINGS[0].4, (s.out - 0.5) * 2.0);
        }
    };
    lead(false);
    let mut tip = s.cursor;
    if let Some(r) = s.ring {
        let r = r.clamp(RING.0, RING.1) + (seconds * 3.0).sin() * 2.0;
        tip += Vec2::splat(r * std::f32::consts::FRAC_1_SQRT_2);
        // Dark under light, so it shows on any app.
        let dark = Color32::from_black_alpha(90).gamma_multiply(s.out);
        p.circle_stroke(s.cursor, r, Stroke::new(6.0_f32, dark));
        p.circle_stroke(s.cursor, r, Stroke::new(3.0_f32, color(m.light, s.out)));
    }
    let from = tip + vec2(-8.0 + s.out * 7.0, -10.0 + s.out * 9.0);
    let scale = 1.0 - s.tap * 0.2;
    let at = |x: f32, y: f32| from + vec2(x, y) * scale;
    let (tip, right, notch, left) = (at(2.0, 0.8), at(17.8, 13.4), at(10.6, 14.4), at(2.2, 19.4));
    let parts = [
        vec![tip, right, notch],
        vec![tip, notch, left],
        vec![at(7.6, 13.2), at(10.9, 11.9), at(14.6, 21.0), at(11.4, 22.4)],
    ];
    let draw = |c: Color32, line: f32, by: Vec2| {
        for part in &parts {
            let moved = part.iter().map(|q| *q + by).collect();
            p.add(Shape::convex_polygon(moved, c, Stroke::new(line, c)));
        }
    };
    draw(Color32::from_black_alpha(70), 3.0, vec2(0.0, 1.0));
    draw(Color32::from_rgb(21, 24, 29).gamma_multiply(s.out), 2.6, Vec2::ZERO);
    draw(Color32::WHITE, 0.7, Vec2::ZERO);
    lead(true);
}

/// Room around the marks for lines and words, in points.
const ROOM: f32 = 260.0;

/// Left, top, right and bottom of all marks with their words, in pixels.
pub fn around(marks: &[Mark], k: f32) -> [f32; 4] {
    let start = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let all = marks.iter().flat_map(|m| std::iter::once(m.on).chain(m.from));
    let [l, t, r, b] = all.fold(start, |a, o| {
        [a[0].min(o[0]), a[1].min(o[1]), a[2].max(o[2]), a[3].max(o[3])]
    });
    let room = ROOM * k;
    [l - room, t - room / 2.0, r + room, b + room / 2.0]
}

/// `corner`: where the window drawn into starts on the screen, in pixels.
pub fn marks(p: &Painter, marks: &[Mark], light: Rgb, corner: [f32; 2], k: f32) {
    let place = |[l, t, r, b]: [f32; 4]| {
        let spot = |x: f32, y: f32| pos2((x - corner[0]) / k, (y - corner[1]) / k);
        Rect::from_min_max(spot(l, t), spot(r, b))
    };
    let (dark, light) = (Color32::from_black_alpha(110), color(light, 1.0));
    // Dark under light, so it shows on any app.
    let both = [Stroke::new(6.5_f32, dark), Stroke::new(3.0_f32, light)];
    let mut words = vec![];
    for m in marks {
        let on = place(m.on).expand(5.0);
        let mut beside = Beside::Thing(on);
        match m.shape {
            link::Shape::Circle => {
                let shape = |s| egui::epaint::EllipseShape::stroke(on.center(), on.size() * 0.5 + vec2(7.0, 5.0), s);
                p.extend(both.map(|s| shape(s).into()));
                beside = Beside::Thing(on.expand2(vec2(7.0, 5.0)));
            }
            link::Shape::Box => {
                p.extend(both.map(|s| Shape::rect_stroke(on, CornerRadius::same(7), s, StrokeKind::Middle)))
            }
            link::Shape::Underline => {
                p.extend(both.map(|s| Shape::line_segment([on.left_bottom(), on.right_bottom()], s)));
            }
            link::Shape::Arrow => {
                // From another thing, or from the free side.
                let start = match m.from.map(|f| place(f).expand(5.0)) {
                    Some(from) => edge(from, on.center()),
                    None => {
                        let far = on.size() / 2.0 + vec2(70.0, 50.0);
                        let starts = [vec2(-1.0, 1.0), vec2(1.0, 1.0), vec2(-1.0, -1.0), vec2(1.0, -1.0)];
                        let starts = starts.map(|side| on.center() + far * side);
                        let fits = starts.iter().find(|s| p.clip_rect().contains(**s));
                        *fits.unwrap_or(&starts[0])
                    }
                };
                let tip = edge(on, start);
                let along = (tip - start).normalized();
                let side = vec2(-along.y, along.x);
                let wing = |s: f32| tip - along * 13.0 + side * 8.0 * s;
                for s in both {
                    p.line_segment([start, tip], s);
                    p.add(Shape::line(vec![wing(1.0), tip, wing(-1.0)], s));
                }
                beside = Beside::Line(start, tip);
            }
        }
        words.push((m.text.as_str(), beside));
    }
    // Over all lines, and not on what is marked.
    let mut taken: Vec<Rect> = marks.iter().map(|m| place(m.on)).collect();
    for (text, beside) in words.into_iter().filter(|(t, _)| !t.is_empty()) {
        taken.push(label(p, text, beside, &taken));
    }
}

/// What words belong to.
#[derive(Clone, Copy)]
enum Beside {
    Thing(Rect),
    Line(Pos2, Pos2),
}

/// Where the line from `start` to the middle of `on` meets its side.
fn edge(on: Rect, start: Pos2) -> Pos2 {
    let away = start - on.center();
    let share = (away.x.abs() / (on.width() / 2.0)).max(away.y.abs() / (on.height() / 2.0));
    on.center() + away / share.max(1.0)
}

/// Words beside a mark, where nothing else is yet.
fn label(p: &Painter, text: &str, beside: Beside, taken: &[Rect]) -> Rect {
    let words = p.layout(text.into(), FontId::proportional(15.0), Color32::WHITE, 220.0);
    let size = words.size() + vec2(18.0, 10.0);
    let half = size / 2.0 + Vec2::splat(6.0);
    let spots = match beside {
        Beside::Thing(on) => {
            let c = on.center();
            [
                pos2(c.x, on.bottom() + half.y),
                pos2(c.x, on.top() - half.y),
                pos2(on.right() + half.x, c.y),
                pos2(on.left() - half.x, c.y),
            ]
        }
        Beside::Line(start, tip) => {
            let along = (tip - start).normalized();
            // As far as the words reach towards the line.
            let away = vec2(-along.y, along.x) * (half.x * along.y.abs() + half.y * along.x.abs());
            let (middle, first) = (start + (tip - start) * 0.5, start + (tip - start) * 0.2);
            [middle + away, middle - away, first + away, first - away]
        }
    };
    let at = spots.map(|s| Rect::from_center_size(s, size));
    let fits = |r: &&Rect| p.clip_rect().contains_rect(**r);
    let free = |r: &&Rect| fits(r) && !taken.iter().any(|t| t.intersects(**r));
    let place = at.iter().find(free).or_else(|| at.iter().find(fits)).copied();
    // Around something as large as the screen, the words go inside it.
    let place = place.unwrap_or_else(|| {
        let screen = p.clip_rect();
        let last = (screen.max - size).max(screen.min);
        Rect::from_min_size(at[0].min.clamp(screen.min, last), size)
    });
    p.rect_filled(place, CornerRadius::same(8), Color32::from_black_alpha(225));
    p.galley(place.min + vec2(9.0, 5.0), words, Color32::WHITE);
    place
}

/// Far enough away that it does not show.
pub const NOWHERE: Pos2 = pos2(-9000.0, -9000.0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_fit_their_window_and_words_do_not_cover_each_other() {
        let mark = |shape, on, text: &str| Mark {
            shape,
            on,
            from: None,
            text: text.into(),
        };
        let all = [
            mark(link::Shape::Box, [100.0, 100.0, 200.0, 130.0], "1. Pick a date"),
            mark(link::Shape::Arrow, [100.0, 150.0, 200.0, 180.0], "2. Save"),
        ];
        assert_eq!(around(&all, 2.0), [-420.0, -160.0, 720.0, 440.0]);
        // The tip is on the side, not in the middle or beyond.
        let on = Rect::from_min_max(pos2(100.0, 100.0), pos2(200.0, 140.0));
        assert_eq!(edge(on, pos2(0.0, 120.0)), pos2(100.0, 120.0));
        assert_eq!(edge(on, pos2(150.0, 400.0)), pos2(150.0, 140.0));

        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            let p = ctx.debug_painter();
            let one = label(&p, "first", Beside::Thing(on), &[]);
            let two = label(&p, "second", Beside::Thing(on), &[one]);
            assert!(!one.intersects(two) && !one.intersects(on));
            // At the bottom of the screen the words go above.
            let low = p.with_clip_rect(Rect::from_min_max(pos2(0.0, 0.0), pos2(900.0, 150.0)));
            assert!(label(&low, "first", Beside::Thing(on), &[]).bottom() < on.top());
            // Around all of the screen they go inside.
            let all = low.clip_rect();
            assert!(all.contains_rect(label(&low, "first", Beside::Thing(all), &[])));
            // Words do not lie on their own arrow, whichever way it goes.
            for tip in [
                pos2(400.0, 0.0),
                pos2(300.0, 290.0),
                pos2(20.0, 310.0),
                pos2(310.0, 700.0),
            ] {
                let start = pos2(300.0, 300.0);
                let words = label(&p, "2. Then sort", Beside::Line(start, tip), &[]);
                assert!((0..=100).all(|i| !words.contains(start + (tip - start) * (i as f32 / 100.0))));
            }
        });
    }
}
