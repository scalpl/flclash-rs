//! The exit flag on the dashboard's status card: FlClash v0.9.7
//! `views/dashboard/widgets/current_outbound_exit.dart` (_CountryBadge) and
//! `exit_flag_globe.dart` (GlobeMotion, FlagGlobe, FlagGlobePainter) with
//! `shaders/flag_globe.frag`. The software renderer has no shaders, so the
//! sphere is drawn here pixel by pixel into a small image, the flat flag and
//! its shadows by the same code at rest.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use resvg::{tiny_skia, usvg};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, Weak};

use crate::{AppWindow, Dash, Motion};

/// current_outbound.dart: a country, an exit still being looked up, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExitFlag {
    Awaited,
    Country(String),
    Unknown,
}

impl ExitFlag {
    pub fn of(country: &str, has_ip: bool, failed: bool) -> Self {
        let code = country.trim().to_ascii_lowercase();
        if !code.is_empty() {
            ExitFlag::Country(code)
        } else if !has_ip && !failed {
            ExitFlag::Awaited
        } else {
            ExitFlag::Unknown
        }
    }
}

/// The badge's logical side the images are drawn for; the compact card
/// draws them a little smaller.
const SIDE: f32 = 48.0;
/// The image spans the badge and this much around it, for the lift and the
/// shadows.
const MARGIN: f32 = SIDE / 2.0;

const TILT: f64 = 16.0 * std::f64::consts::PI / 180.0;
const GLOSS: f64 = 0.7;
const LIFT: f64 = 0.12;
const BOUNCE: f64 = 0.35;

/// GlobeMotion: where both springs have come to rest.
const DURATION: f64 = 1.008;
const DELAY: f64 = 0.08;

/// Flutter's SpringSimulation for a unit mass.
#[derive(Clone, Copy)]
struct Spring {
    end: f64,
    // The position and velocity relative to the end.
    x0: f64,
    v0: f64,
    w0: f64,
    ratio: f64,
}

impl Spring {
    fn new(frequency: f64, ratio: f64, start: f64, end: f64, velocity: f64) -> Self {
        Spring { end, x0: start - end, v0: velocity, w0: frequency, ratio }
    }

    fn x(&self, t: f64) -> f64 {
        self.end + self.offset(t).0
    }

    fn dx(&self, t: f64) -> f64 {
        self.offset(t).1
    }

    fn offset(&self, t: f64) -> (f64, f64) {
        let (z, w0, x0, v0) = (self.ratio, self.w0, self.x0, self.v0);
        if z < 1.0 {
            let wd = w0 * (1.0 - z * z).sqrt();
            let decay = (-z * w0 * t).exp();
            let c1 = x0;
            let c2 = (v0 + z * w0 * x0) / wd;
            let (s, c) = (wd * t).sin_cos();
            let x = decay * (c1 * c + c2 * s);
            let dx = decay * ((c2 * wd - z * w0 * c1) * c - (c1 * wd + z * w0 * c2) * s);
            (x, dx)
        } else if z == 1.0 {
            let decay = (-w0 * t).exp();
            let c2 = v0 + w0 * x0;
            let x = decay * (x0 + c2 * t);
            (x, decay * (c2 - w0 * (x0 + c2 * t)))
        } else {
            let root = (z * z - 1.0).sqrt();
            let r1 = -w0 * (z - root);
            let r2 = -w0 * (z + root);
            let c2 = (v0 - r1 * x0) / (r2 - r1);
            let c1 = x0 - c2;
            let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
            (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
        }
    }
}

struct Motion3 {
    turn: Spring,
    rise: Spring,
    fall: Spring,
    fall_at: f64,
}

impl Motion3 {
    fn new() -> Self {
        let turn = Spring::new(9.0, 1.0 - 0.42 * BOUNCE, 0.0, 1.0, 0.0);
        let rise = Spring::new(16.25, 0.9, 0.0, 1.0, 0.0);
        let mut fall_at = DELAY;
        while turn.x(fall_at - DELAY) < 0.78 {
            fall_at += 0.001;
        }
        let fall = Spring::new(16.25, 1.0 - 0.6 * BOUNCE, rise.x(fall_at), 0.0, rise.dx(fall_at));
        Motion3 { turn, rise, fall, fall_at }
    }

    fn turn(&self, seconds: f64) -> f64 {
        if seconds <= DELAY { 0.0 } else { self.turn.x(seconds - DELAY) }
    }

    fn swell(&self, seconds: f64) -> f64 {
        if seconds < self.fall_at { self.rise.x(seconds) } else { self.fall.x(seconds - self.fall_at) }
    }
}

/// A flag's unmasked picture: the sphere samples up to the rim, where the
/// mask would be half clear.
struct Texture {
    side: usize,
    rgb: Vec<[f32; 3]>,
}

impl Texture {
    fn load(code: &str, side: usize) -> Option<Texture> {
        let svg = std::str::from_utf8(crate::circle_flags::svg(code)?).ok()?;
        let svg = strip_clip(svg);
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
        let mut pixmap = tiny_skia::Pixmap::new(side as u32, side as u32)?;
        let size = tree.size();
        let transform = tiny_skia::Transform::from_scale(side as f32 / size.width(), side as f32 / size.height());
        resvg::render(&tree, transform, &mut pixmap.as_mut());
        let rgb = pixmap
            .pixels()
            .iter()
            .map(|p| [p.red() as f32 / 255.0, p.green() as f32 / 255.0, p.blue() as f32 / 255.0])
            .collect();
        Some(Texture { side, rgb })
    }

    /// texture(sampler, uv), bilinear and clamped at the edge.
    fn sample(&self, u: f64, v: f64) -> [f64; 3] {
        let n = self.side as f64;
        let x = (u * n - 0.5).clamp(0.0, n - 1.0);
        let y = (v * n - 0.5).clamp(0.0, n - 1.0);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.side - 1), (y0 + 1).min(self.side - 1));
        let (fx, fy) = (x - x0 as f64, y - y0 as f64);
        let at = |x: usize, y: usize| self.rgb[y * self.side + x];
        let mut out = [0.0; 3];
        for (i, value) in out.iter_mut().enumerate() {
            let top = at(x0, y0)[i] as f64 * (1.0 - fx) + at(x1, y0)[i] as f64 * fx;
            let bottom = at(x0, y1)[i] as f64 * (1.0 - fx) + at(x1, y1)[i] as f64 * fx;
            *value = top * (1.0 - fy) + bottom * fy;
        }
        out
    }
}

fn strip_clip(svg: &str) -> String {
    let mut out = svg.to_string();
    if let (Some(start), Some(end)) = (out.find("<clipPath"), out.find("</clipPath>")) {
        out.replace_range(start..end + "</clipPath>".len(), "");
    }
    out.replacen(" clip-path=\"url(#a)\"", "", 1)
}

/// DashboardShadows.mark: (alpha, y, sigma), sigma from the CSS blur as
/// BoxShadow.toPaint takes it.
fn shadows(dark: bool) -> [(f64, f64, f64); 2] {
    if dark { [(54.0 / 255.0, 1.0, 1.0), (92.0 / 255.0, 4.0, 5.0)] } else { [(20.0 / 255.0, 1.0, 1.0), (36.0 / 255.0, 4.0, 5.0)] }
}

/// erfc by Abramowitz and Stegun 7.1.26.
fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * z);
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    let r = poly * (-z * z).exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

fn rot(x: f64, y: f64, a: f64) -> (f64, f64) {
    let (s, c) = a.sin_cos();
    (c * x - s * y, s * x + c * y)
}

/// flag_globe.frag flagUv.
fn flag_uv(x: f64, y: f64, bulge: f64) -> (f64, f64) {
    let r = (x * x + y * y).sqrt();
    let (bx, by) = if r > 1e-4 {
        let k = r.min(1.0).asin() / std::f64::consts::FRAC_PI_2 / r;
        (x * k, y * k)
    } else {
        (x, y)
    };
    let m = 0.55 * bulge;
    let (u, v) = rot(x + (bx - x) * m, y + (by - y) * m, TILT);
    (u * 0.5 + 0.5, -v * 0.5 + 0.5)
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / n, v[1] / n, v[2] / n]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// FlagGlobePainter.paint at `seconds` into the turn, `None` at rest.
fn paint(front: &Texture, back: &Texture, seconds: Option<f64>, dpr: f32, dark: bool) -> Image {
    let motion = Motion3::new();
    let seconds = seconds.unwrap_or(0.0);
    let turned = motion.turn(seconds);
    let swell = motion.swell(seconds);
    let lit = swell.clamp(0.0, 1.0);
    let scale = 1.0 + LIFT * swell;
    let side = SIDE as f64;
    let margin = MARGIN as f64;
    let dpr = dpr.max(0.5) as f64;
    let pixels = ((side + 2.0 * margin) * dpr).ceil() as usize;
    let past = turned >= 1.0;
    let turn = (if past { turned - 1.0 } else { turned }) * std::f64::consts::PI;
    let (front, back) = if past { (back, back) } else { (front, back) };
    let (st, ct) = turn.sin_cos();
    let px = 0.5 * side * dpr * scale;
    let soft = (1.5 / px).max(0.012);
    let light = normalize([-0.55, 0.65, 0.75]);
    let half = normalize([light[0], light[1], light[2] + 1.0]);
    let rim_dir = normalize([0.6, -0.75, 0.25]);
    let shadows = shadows(dark);
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(pixels as u32, pixels as u32);
    let out = buffer.make_mut_slice();
    for j in 0..pixels {
        for i in 0..pixels {
            // Logical, from the badge's top left.
            let lx = (i as f64 + 0.5) / dpr - margin;
            let ly = (j as f64 + 0.5) / dpr - margin;
            // The shadows, black, under the globe.
            let mut alpha = 0.0;
            for (index, &(a, y, sigma)) in shadows.iter().enumerate() {
                let raised = if index == shadows.len() - 1 { lit } else { 0.0 };
                let a = a * (1.0 + raised / 4.0);
                let sigma = sigma + raised * 4.0;
                let cx = side / 2.0;
                let cy = side / 2.0 + (y + 5.0 * raised) * scale;
                let d = ((lx - cx).powi(2) + (ly - cy).powi(2)).sqrt();
                let s = a * 0.5 * erfc((d - side / 2.0 * scale) / (sigma * std::f64::consts::SQRT_2));
                alpha = s + alpha * (1.0 - s);
            }
            // flag_globe.frag main.
            let mut x = (lx / side * 2.0 - 1.0) / scale;
            let mut y = -(ly / side * 2.0 - 1.0) / scale;
            let r = (x * x + y * y).sqrt();
            let edge = ((1.0 - r) * px + 0.5).clamp(0.0, 1.0);
            let mut color = [0.0; 3];
            if edge > 0.0 {
                let k = r.max(1.0);
                x /= k;
                y /= k;
                let z = (1.0 - x * x - y * y).max(0.0).sqrt();
                let (qx, qy) = rot(x, y, -TILT);
                let o = [qx * ct + z * st, qy, -qx * st + z * ct];
                let behind = if turn <= 0.0 { 0.0 } else { 1.0 - smoothstep(-soft, soft, o[2]) };
                let (fu, fv) = flag_uv(o[0], o[1], lit);
                let (bu, bv) = flag_uv(-o[0], o[1], lit);
                let f = front.sample(fu, fv);
                let b = if behind > 0.0 { back.sample(bu, bv) } else { [0.0; 3] };
                let n = [x, y, z];
                let diff = dot(n, light).max(0.0);
                let shade = (1.0 + (0.42 + 0.78 * diff - 1.0) * lit) * (1.0 - 0.45 * lit * (1.0 - z) * (1.0 - z));
                let nh = dot(n, half).max(0.0001);
                let spec = 0.95 * nh.powf(70.0) + 0.28 * nh.powf(9.0);
                let rim = dot(n, rim_dir).max(0.0);
                let gloss = lit * GLOSS * (spec + 0.22 * rim * rim * rim);
                for c in 0..3 {
                    color[c] = ((f[c] + (b[c] - f[c]) * behind) * shade + gloss).min(1.0) * edge;
                }
            }
            let a = edge + alpha * (1.0 - edge);
            let p = &mut out[j * pixels + i];
            let byte = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
            *p = Rgba8Pixel { r: byte(color[0]), g: byte(color[1]), b: byte(color[2]), a: byte(a) };
        }
    }
    Image::from_rgba8_premultiplied(buffer)
}

/// _CountryBadgeState.
struct Badge {
    window: Weak<AppWindow>,
    flag: ExitFlag,
    shown: Option<String>,
    // The flag drawn at rest: (code, dpr, dark).
    drawn: Option<(String, u32, bool)>,
    turn: Option<Turn>,
    timer: Timer,
}

struct Turn {
    to: String,
    front: Texture,
    back: Texture,
    began: Instant,
}

thread_local! {
    static BADGE: RefCell<Option<Rc<RefCell<Badge>>>> = const { RefCell::new(None) };
}

fn texture_side(dpr: f32) -> usize {
    (SIDE * dpr.max(0.5) * 2.0).ceil() as usize
}

/// Shows `flag`; a change of country turns the globe when the dashboard moves.
pub fn show(window: &AppWindow, flag: ExitFlag) {
    let badge = BADGE.with(|cell| {
        cell.borrow_mut()
            .get_or_insert_with(|| {
                Rc::new(RefCell::new(Badge {
                    window: window.as_weak(),
                    flag: ExitFlag::Unknown,
                    shown: None,
                    drawn: None,
                    turn: None,
                    timer: Timer::default(),
                }))
            })
            .clone()
    });
    let mut state = badge.borrow_mut();
    state.window = window.as_weak();
    state.flag = flag.clone();
    match flag {
        ExitFlag::Awaited => {}
        ExitFlag::Unknown => {
            state.timer.stop();
            state.turn = None;
            state.shown = None;
        }
        ExitFlag::Country(code) => {
            // A turn under way runs out first.
            if state.turn.is_none() {
                take(&mut state, &badge, window, code);
            }
        }
    }
    render(&mut state, window);
}

fn take(state: &mut Badge, badge: &Rc<RefCell<Badge>>, window: &AppWindow, code: String) {
    if state.shown.as_deref() == Some(code.as_str()) {
        return;
    }
    let live = window.global::<Motion>().get_live();
    let Some(from) = state.shown.clone().filter(|_| live && state.drawn.is_some()) else {
        state.shown = Some(code);
        return;
    };
    let dpr = window.window().scale_factor();
    let side = texture_side(dpr);
    match (Texture::load(&from, side), Texture::load(&code, side)) {
        (Some(front), Some(back)) => {
            state.turn = Some(Turn { to: code, front, back, began: Instant::now() });
            let weak = Rc::downgrade(badge);
            state.timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
                if let Some(badge) = weak.upgrade() {
                    tick(&badge);
                }
            });
        }
        // A flag that cannot be had cuts to the next.
        _ => state.shown = Some(code),
    }
}

fn tick(badge: &Rc<RefCell<Badge>>) {
    let mut state = badge.borrow_mut();
    let Some(window) = state.window.upgrade() else { return };
    let done = state.turn.as_ref().is_none_or(|turn| turn.began.elapsed().as_secs_f64() >= DURATION);
    if done {
        // _land.
        state.timer.stop();
        if let Some(turn) = state.turn.take() {
            state.shown = Some(turn.to);
        }
        if let ExitFlag::Country(code) = state.flag.clone() {
            take(&mut state, badge, &window, code);
        }
    }
    render(&mut state, &window);
}

fn render(state: &mut Badge, window: &AppWindow) {
    let dash = window.global::<Dash>();
    let dpr = window.window().scale_factor();
    let dark = window.get_dark();
    if let Some(turn) = &state.turn {
        let seconds = turn.began.elapsed().as_secs_f64().min(DURATION);
        dash.set_exit_flag(paint(&turn.front, &turn.back, Some(seconds), dpr, dark));
        dash.set_exit_flag_state(1);
        return;
    }
    match (&state.flag, &state.shown) {
        (ExitFlag::Unknown, _) => dash.set_exit_flag_state(2),
        (_, None) => dash.set_exit_flag_state(0),
        (_, Some(code)) => {
            let key = (code.clone(), dpr.to_bits(), dark);
            if state.drawn.as_ref() != Some(&key) {
                match Texture::load(code, texture_side(dpr)) {
                    Some(texture) => {
                        dash.set_exit_flag(paint(&texture, &texture, None, dpr, dark));
                        state.drawn = Some(key);
                    }
                    // _CircleFlag's errorBuilder: the unknown mark.
                    None => {
                        state.drawn = None;
                        dash.set_exit_flag_state(2);
                        return;
                    }
                }
            }
            dash.set_exit_flag_state(1);
        }
    }
}

/// Previews: the badge `seconds` into a turn from one flag to another.
pub fn preview_turn(window: &AppWindow, from: &str, to: &str, seconds: f64) {
    let dpr = window.window().scale_factor();
    let side = texture_side(dpr);
    if let (Some(front), Some(back)) = (Texture::load(from, side), Texture::load(to, side)) {
        let dash = window.global::<Dash>();
        dash.set_exit_flag(paint(&front, &back, Some(seconds), dpr, window.get_dark()));
        dash.set_exit_flag_state(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_flag_as_current_outbound_does() {
        assert_eq!(ExitFlag::of("HK", true, false), ExitFlag::Country("hk".into()));
        assert_eq!(ExitFlag::of("", false, false), ExitFlag::Awaited);
        assert_eq!(ExitFlag::of("", false, true), ExitFlag::Unknown);
        assert_eq!(ExitFlag::of("", true, false), ExitFlag::Unknown);
    }

    #[test]
    fn the_globe_turns_over_and_settles_flat() {
        let motion = Motion3::new();
        assert_eq!(motion.turn(0.0), 0.0);
        assert!(motion.turn(0.5) > 0.9, "{}", motion.turn(0.5));
        assert!((motion.turn(DURATION) - 1.0).abs() < 0.02);
        assert!(motion.swell(0.1) > 0.3);
        assert!(motion.swell(DURATION).abs() < 0.02, "{}", motion.swell(DURATION));
        // The turn overshoots a little, as its bounce asks.
        assert!((0..1000).map(|i| motion.turn(i as f64 / 1000.0)).fold(0.0, f64::max) > 1.0);
    }

    #[test]
    fn every_flag_rasterizes_without_its_clip() {
        for code in ["hk", "us", "jp", "gb"] {
            let texture = Texture::load(code, 32).expect(code);
            // Unmasked, the corner is painted too.
            assert!(texture.rgb[0].iter().any(|&c| c > 0.0), "{code}");
        }
        assert!(Texture::load("zz", 32).is_none());
    }

    #[test]
    fn the_flat_flag_is_round_with_a_shadow_below() {
        let texture = Texture::load("jp", 64).unwrap();
        let image = paint(&texture, &texture, None, 1.0, false);
        let buffer = image.to_rgba8_premultiplied().unwrap();
        let n = buffer.width() as usize;
        let px = |x: usize, y: usize| buffer.as_slice()[y * n + x];
        let m = MARGIN as usize;
        let s = SIDE as usize;
        // The centre of Japan's flag is red, its edge white, a corner clear
        // but for the shadow, below the badge a little shadow.
        let centre = px(m + s / 2, m + s / 2);
        assert!(centre.r > 150 && centre.g < 80, "{centre:?}");
        assert_eq!(px(m + 2, m + 2).r, 0);
        assert!(px(m + s / 2, m + s + 3).a > 0);
        assert_eq!(px(0, 0).a, 0);
    }
}
