//! The dashboard's cards: current_outbound.dart, traffic.dart, profiles.dart,
//! service_status.dart, memory_info.dart and profile_detail.dart.
//! The worker fills `Cards`; `apply` turns a snapshot into what `Dash` shows.
use crate::{
    api::{bytes, Api},
    ip_quality::Flag,
    probes::{Address, Quality},
    routed_probe::Phase,
    service_probe::Status,
    store::SubscriptionInfo,
    worker::Snapshot,
    AppWindow, Dash, DetailEntry, FlagIcons, ProviderEntry, ScoreEntry, ServiceEntry,
};
use serde::de::{Deserialize, Deserializer, IgnoredAny, SeqAccess, Visitor};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub proxies: bool,
    pub vehicle: String,
    pub count: u64,
    pub updated: String,
}

/// ProfileStats.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub groups: u64,
    pub proxies: u64,
    pub rules: u64,
    pub providers: Vec<Provider>,
}

/// What the cards need of the current profile.
#[derive(Clone, Default)]
pub struct ActiveProfile {
    pub id: String,
    pub name: String,
    pub remote: bool,
    pub custom: bool,
    pub updated: Option<u64>,
    pub subscription: Option<SubscriptionInfo>,
    pub script: String,
    pub updating: bool,
    /// Whether there is another one to switch to.
    pub switchable: bool,
}

#[derive(Clone, Default)]
pub struct Cards {
    pub profile: Option<ActiveProfile>,
    pub stats: Option<Stats>,
    pub stats_failed: bool,
}

/// A list counted without keeping what is in it.
#[derive(Default)]
struct Length(u64);
impl<'de> Deserialize<'de> for Length {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Count;
        impl<'de> Visitor<'de> for Count {
            type Value = Length;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a list")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Length, A::Error> {
                let mut count = 0;
                while seq.next_element::<IgnoredAny>()?.is_some() {
                    count += 1;
                }
                Ok(Length(count))
            }
            fn visit_unit<E>(self) -> Result<Length, E> {
                Ok(Length(0))
            }
        }
        deserializer.deserialize_any(Count)
    }
}

/// configCountsOf.
#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Counted {
    proxies: Length,
    proxy_groups: Length,
    rules: Length,
}

/// _maxCountedConfigBytes.
const MAX_CONFIG: u64 = 8 << 20;
const PROVIDER_INTERVAL: Duration = Duration::from_secs(30);

fn count(config: Option<PathBuf>, api: Option<Api>) -> anyhow::Result<Stats> {
    let mut stats = Stats::default();
    match (&config, &api) {
        (Some(path), _) => {
            anyhow::ensure!(std::fs::metadata(path)?.len() <= MAX_CONFIG, "配置过大");
            let counted: Counted = serde_yaml::from_str(&std::fs::read_to_string(path)?)?;
            (stats.groups, stats.proxies, stats.rules) = (counted.proxy_groups.0, counted.proxies.0, counted.rules.0);
        }
        // An external controller's own configuration is not at hand.
        (None, Some(api)) => {
            let proxies = api.get(&["proxies"])?;
            for (name, proxy) in proxies["proxies"].as_object().into_iter().flatten() {
                if proxy["all"].is_array() {
                    stats.groups += u64::from(name != "GLOBAL");
                } else if !matches!(proxy["type"].as_str(), Some("Direct" | "Reject" | "RejectDrop" | "Pass" | "Compatible")) {
                    stats.proxies += 1;
                }
            }
            stats.rules = api.get(&["rules"])?["rules"].as_array().map_or(0, |r| r.len() as u64);
        }
        (None, None) => {}
    }
    let Some(api) = api else { return Ok(stats) };
    for kind in ["proxies", "rules"] {
        let data = api.get(&["providers", kind])?;
        for (name, value) in data["providers"].as_object().into_iter().flatten() {
            let vehicle = value["vehicleType"].as_str().unwrap_or_default();
            if vehicle == "Compatible" {
                continue;
            }
            let count = value["ruleCount"].as_u64().unwrap_or_else(|| value["proxies"].as_array().map_or(0, |p| p.len() as u64));
            if kind == "proxies" && config.is_some() {
                stats.proxies += count;
            }
            let updated = value["updatedAt"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
            stats.providers.push(Provider {
                id: format!("{kind}:{name}"),
                name: name.clone(),
                proxies: kind == "proxies",
                vehicle: vehicle.into(),
                count,
                updated: updated.and_then(|t| u64::try_from(t.timestamp()).ok()).filter(|t| *t > 0).map(crate::rule_sets::ago).unwrap_or_default(),
            });
        }
    }
    Ok(stats)
}

#[derive(Clone, PartialEq)]
pub struct CountKey {
    /// The applied configuration of this program's own core.
    pub config: Option<PathBuf>,
    pub written: Option<SystemTime>,
    pub session: u64,
    pub connected: bool,
}

/// ConfigCountsWatch: counted again after every applied setup.
#[derive(Default)]
pub struct Counter {
    key: Option<CountKey>,
    at: Option<Instant>,
    running: Option<Receiver<anyhow::Result<Stats>>>,
    pub stats: Option<Stats>,
    pub failed: bool,
}
impl Counter {
    pub fn tick(&mut self, key: CountKey, api: Option<Api>) -> bool {
        let mut changed = false;
        if let Some(result) = self.running.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.running = None;
            changed = true;
            self.failed = result.is_err();
            self.stats = result.ok().or(self.stats.take());
        }
        let due = self.key.as_ref() != Some(&key) || (key.connected && self.at.is_none_or(|at| at.elapsed() >= PROVIDER_INTERVAL));
        if due && self.running.is_none() {
            let config = key.config.clone();
            self.key = Some(key);
            self.at = Some(Instant::now());
            let (tx, rx) = mpsc::sync_channel(1);
            self.running = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(count(config, api));
            });
        }
        changed
    }
    pub fn refresh(&mut self) {
        self.key = None;
    }
}

/// line_chart.dart: blurred samples as a Catmull-Rom curve from zero.
fn curve(values: &[f32], width: f32, baseline: f32) -> String {
    curve_over(values, width, baseline, 0.0)
}

/// The samples blurred as [curve] draws them.
fn smoothed(values: &[f32]) -> Vec<f32> {
    const SIGMA: f32 = 1.5;
    let radius = (SIGMA * 2.5).ceil() as usize;
    (0..values.len())
        .map(|i| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for j in i.saturating_sub(radius)..=(i + radius).min(values.len() - 1) {
                let d = j.abs_diff(i) as f32;
                let w = (-d * d / (2.0 * SIGMA * SIGMA)).exp();
                sum += w * values[j];
                weight += w;
            }
            sum / weight
        })
        .collect()
}

/// The curve drawn to a scale no lower than `floor`, so two series can
/// share one.
fn curve_over(values: &[f32], width: f32, baseline: f32, floor: f32) -> String {
    let heights = smoothed(values);
    let last = heights.len() - 1;
    let top = heights.iter().copied().fold(floor.max(8.0 * 1024.0), f32::max);
    let scale = (baseline - 2.0) / top;
    let step = width / last.max(1) as f32;
    let slope = |i: usize| {
        if i == 0 || i == last {
            0.0
        } else {
            ((heights[i + 1] - heights[i - 1]) / 2.0).clamp(-3.0 * heights[i], 3.0 * heights[i])
        }
    };
    let y = |value: f32| baseline - value * scale;
    let mut path = format!("M0,{:.2}", y(heights[0]));
    for i in 1..=last {
        let x = i as f32 * step;
        path.push_str(&format!(
            "C{:.2},{:.2} {:.2},{:.2} {x:.2},{:.2}",
            x - step * 2.0 / 3.0,
            y(heights[i - 1] + slope(i - 1) / 3.0),
            x - step / 3.0,
            y(heights[i] - slope(i) / 3.0),
            y(heights[i])
        ));
    }
    path
}

/// The chart as wide as its card plus the 3 px it bleeds past each edge, cut
/// to the card's bottom corners: the software renderer clips to straight
/// edges alone.
fn chart(values: &[f32], width: f32, height: f32, radius: f32) -> Image {
    const BLEED: f32 = 3.0;
    if values.is_empty() || width < 2.0 * radius || height < 4.0 {
        return Image::default();
    }
    let (w, h) = (width + 2.0 * BLEED, height + BLEED);
    let line = curve(values, w, h);
    svg(
        width,
        height,
        &format!(
            r##"<clipPath id="c"><path d="M0,0H{width}V{v}A{radius},{radius} 0 0 1 {r},{height}H{radius}A{radius},{radius} 0 0 1 0,{v}Z"/></clipPath><g clip-path="url(#c)"><g transform="translate(-{BLEED} 0)"><path d="{line}V{h}H0Z" fill-opacity="0.14"/><path d="{line}" fill="none" stroke="#000" stroke-width="2" stroke-linejoin="round"/></g></g>"##,
            v = height - radius,
            r = width - radius,
        ),
    )
}

/// capture_overview.dart _Throughput: download or upload over the scale of
/// both (LineChart minScale), each line under its own colour.
fn shared_chart(samples: &[Vec<f32>; 2], upload: bool, width: f32, height: f32, radius: f32) -> Image {
    const BLEED: f32 = 3.0;
    let values = &samples[usize::from(!upload)];
    if values.is_empty() || width < 2.0 * radius || height < 4.0 {
        return Image::default();
    }
    let top = samples.iter().filter(|s| !s.is_empty()).flat_map(|s| smoothed(s)).fold(0.0, f32::max);
    let (w, h) = (width + 2.0 * BLEED, height + BLEED);
    let line = curve_over(values, w, h, top);
    svg(
        width,
        height,
        &format!(
            r##"<clipPath id="c"><path d="M0,0H{width}V{v}A{radius},{radius} 0 0 1 {r},{height}H{radius}A{radius},{radius} 0 0 1 0,{v}Z"/></clipPath><g clip-path="url(#c)"><g transform="translate(-{BLEED} 0)"><path d="{line}V{h}H0Z" fill-opacity="0.14"/><path d="{line}" fill="none" stroke="#000" stroke-width="2" stroke-linejoin="round"/></g></g>"##,
            v = height - radius,
            r = width - radius,
        ),
    )
}

fn svg(width: f32, height: f32, body: &str) -> Image {
    let text = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">{body}</svg>"#);
    Image::load_from_svg_data(text.as_bytes()).unwrap_or_default()
}

fn path_of(shape: &str) -> &str {
    shape.split("d=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or_default()
}
/// Morph(circle, SHAPE): each corner of the shape on its way out from the
/// circle, centred on 0, 0 in a 100-unit box.
fn morph(shape: &str, progress: f32) -> String {
    use std::fmt::Write;
    let mut path = String::new();
    for point in path_of(shape).trim_end_matches('Z').split(['M', 'L']) {
        let mut at = point.split([' ', ',']).filter_map(|n| n.parse::<f32>().ok());
        let (Some(x), Some(y)) = (at.next(), at.next()) else { continue };
        let (x, y) = (x - 50.0, y - 50.0);
        let scale = 1.0 + (50.0 / x.hypot(y).max(1.0) - 1.0) * (1.0 - progress);
        let _ = write!(path, "{}{:.3} {:.3}", if path.is_empty() { 'M' } else { 'L' }, x * scale, y * scale);
    }
    path + "Z"
}
/// _morphPath: the cookie on its way out from the circle, while the whole
/// turns by one of its nine sides.
fn start_shape(progress: f32) -> Image {
    let path = morph(include_str!("../ui/icons/shape-cookie9.svg"), progress);
    svg(100.0, 100.0, &format!(r#"<path transform="translate(50 50) rotate({})" d="{path}"/>"#, 40.0 * progress))
}
/// Flutter's Cubic: the curve through (0, 0), (A, B), (C, D) and (1, 1), at X.
fn cubic(a: f32, b: f32, c: f32, d: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let at = |t: f32, p1: f32, p2: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * p1 + 3.0 * (1.0 - t) * t * t * p2 + t * t * t;
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        if at(mid, a, c) < x { low = mid } else { high = mid }
    }
    at((low + high) / 2.0, b, d)
}
/// current_outbound_toggle.dart _layerAt: how far through its own opening a
/// layer that waits DELAY ms is at TIME, the 540 ms bloom's share.
fn bloom_layer(time: f32, delay: f32) -> f32 {
    cubic(0.3, 1.25, 0.5, 1.0, (time * 540.0 - delay) / 500.0)
}
/// status_backdrop.dart _GlowPainter: a disc of the primary's light that
/// opens into a six-lobed cookie as the tunnel starts, cut to the card.
/// TIME runs 0 to 1 over the 700 ms opening.
fn glow(width: f32, height: f32, radius: f32, from_end: f32, rest: f32, time: f32, dark: bool) -> Image {
    if width < 2.0 * radius || height < 4.0 {
        return Image::default();
    }
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let tint = (time * 700.0 / 450.0).clamp(0.0, 1.0);
    let open = cubic(0.2, 0.9, 0.3, 1.0, time);
    let strength = if dark { 1.4 } else { 1.0 };
    let path = morph(include_str!("../ui/icons/shape-cookie6.svg"), open);
    svg(
        width,
        height,
        &format!(
            r##"<defs><clipPath id="c"><rect width="{width}" height="{height}" rx="{radius}"/></clipPath><radialGradient id="g" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="50"><stop offset="0" stop-color="#000" stop-opacity="{}"/><stop offset="1" stop-color="#000" stop-opacity="{}"/></radialGradient></defs><g clip-path="url(#c)"><path transform="translate({} {}) rotate({}) scale({})" d="{path}" fill="url(#g)"/></g>"##,
            strength * lerp(0.2, 0.16, tint),
            strength * lerp(0.1, 0.03, tint),
            width - from_end - 0.064 * height * open,
            height / 2.0,
            lerp(-88.0, -28.0, open),
            lerp(rest, 1.4 * height, open) / 100.0,
        ),
    )
}
/// AppGlyphs.playPause: the triangle's halves part into two bars, turning.
fn start_glyph(progress: f32) -> Image {
    const PLAY: [[(f32, f32); 4]; 2] = [[(8.3, 5.6), (18.8, 12.0), (18.8, 12.0), (8.3, 12.0)], [(8.3, 12.0), (18.8, 12.0), (18.8, 12.0), (8.3, 18.4)]];
    const BARS: [[(f32, f32); 4]; 2] = [[(5.9, 6.9), (18.1, 6.9), (18.1, 9.1), (5.9, 9.1)], [(5.9, 14.9), (18.1, 14.9), (18.1, 17.1), (5.9, 17.1)]];
    let fold = progress.clamp(0.0, 1.0);
    let path = if fold == 0.0 {
        "M8.3 5.6L18.8 12L8.3 18.4Z".to_string()
    } else {
        let mix = |a: f32, b: f32| a + (b - a) * fold;
        PLAY.iter()
            .zip(&BARS)
            .map(|(half, bar)| {
                let corners: Vec<String> = half.iter().zip(bar).map(|(a, b)| format!("{:.3} {:.3}", mix(a.0, b.0), mix(a.1, b.1))).collect();
                format!("M{}Z", corners.join("L"))
            })
            .collect()
    };
    svg(24.0, 24.0, &format!(r##"<path transform="rotate({} 12 12)" d="{path}" fill="#000" stroke="#000" stroke-width="1.8" stroke-linejoin="round"/>"##, 90.0 * progress))
}
fn badge_shape(turns: f32) -> Image {
    let path = path_of(include_str!("../ui/icons/shape-clover4.svg"));
    svg(100.0, 100.0, &format!(r#"<path transform="rotate({} 50 50)" d="{path}"/>"#, turns.fract() * 360.0))
}

/// The cookie behind the start button, cut to the card's end corners.
fn decoration(width: f32, height: f32, radius: f32, density: i32, running: f32) -> Image {
    let shape = include_str!("../ui/icons/shape-cookie12.svg");
    let Some(path) = shape.split("d=\"").nth(1).and_then(|s| s.split('"').next()) else { return Image::default() };
    // _OutboundMetrics: the size, the top at the design's height, the end.
    let (size, top, design, end) = match density {
        0 => (290.0, -87.0, 208.0, 64.0),
        1 => (250.0, -75.0, 176.0, 64.0),
        _ => (240.0, -66.0, height, 60.0),
    };
    // The card's height grows with the text; the cookie stays centered on it.
    let top = top + (height - design) / 2.0;
    // _decorationGrowth and _decorationTurn.
    let (grow, turn) = (1.0 + 0.12 * running, 30.0 * running);
    let center = (width + end - size / 2.0, top + size / 2.0);
    svg(
        width,
        height,
        &format!(
            r#"<clipPath id="c"><rect width="{width}" height="{height}" rx="{radius}"/></clipPath><g clip-path="url(#c)"><path transform="translate({} {}) rotate({turn}) scale({}) translate(-50 -50)" d="{path}"/></g>"#,
            center.0,
            center.1,
            size * grow / 100.0,
        ),
    )
}

/// _WavyProgressPainter: the wave and the stop dot, or the track between.
fn wave(width: f32, share: f32, track: bool) -> Image {
    const STROKE: f32 = 4.0;
    const GAP: f32 = 6.0;
    let share = share.clamp(0.0, 1.0);
    let (start, end) = (STROKE / 2.0, width - STROKE / 2.0);
    if end <= start {
        return Image::default();
    }
    let split = start + (end - start) * share;
    let mut body = String::new();
    if track {
        let from = if share > 0.0 { split + GAP + STROKE } else { start };
        if from < end - STROKE {
            body = format!(r#"<path d="M{from},6H{}"/>"#, (end - STROKE - GAP).max(from));
        }
    } else {
        if share > 0.0 {
            let mut path = format!("M{start},6");
            let mut x = start;
            while x <= split {
                path.push_str(&format!("L{x:.1},{:.2}", 6.0 + 3.0 * ((x - start) / 12.0 * std::f32::consts::TAU).sin()));
                x += 1.0;
            }
            body = format!(r#"<path d="{path}"/>"#);
        }
        if share < 1.0 {
            body.push_str(&format!(r##"<circle cx="{}" cy="6" r="2" fill="#000" stroke="none"/>"##, end - 2.0));
        }
    }
    svg(width, 12.0, &format!(r##"<g fill="none" stroke="#000" stroke-width="{STROKE}" stroke-linecap="round" stroke-linejoin="round">{body}</g>"##))
}

fn service_icon(id: &str) -> Image {
    thread_local!(static ICONS: RefCell<HashMap<String, Image>> = RefCell::default());
    ICONS.with_borrow_mut(|icons| {
        icons
            .entry(id.into())
            .or_insert_with(|| {
                macro_rules! data {
                    ($($name:literal),*) => {
                        match id {
                            $($name => include_str!(concat!("../ui/icons/services/", $name, ".svg")),)*
                            _ => "",
                        }
                    };
                }
                let text = data!("bilibili", "claude", "discord", "disneyplus", "gemini", "github", "google", "netflix", "openai", "primevideo", "spotify", "tiktok", "youtube");
                Image::load_from_svg_data(text.as_bytes()).unwrap_or_default()
            })
            .clone()
    })
}

/// countryFlagEmoji.
fn flag(code: &str) -> String {
    if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
        return String::new();
    }
    code.to_ascii_uppercase().bytes().filter_map(|b| char::from_u32(0x1f1e6 + u32::from(b - b'A'))).collect()
}

fn split(text: &str) -> (SharedString, SharedString) {
    let (value, unit) = text.split_once(' ').unwrap_or((text, ""));
    (value.into(), unit.into())
}

fn detail(title: &str, value: &str) -> DetailEntry {
    DetailEntry { title: title.into(), value: value.into(), tone: 0, translate: true }
}
fn literal(title: &str, value: &str) -> DetailEntry {
    DetailEntry { translate: false, ..detail(title, value) }
}

fn set<T: Clone + PartialEq + 'static>(old: ModelRc<T>, rows: Vec<T>, put: impl FnOnce(ModelRc<T>)) {
    if old.row_count() != rows.len() || old.iter().zip(&rows).any(|(a, b)| a != *b) {
        put(ModelRc::new(VecModel::from(rows)));
    }
}

fn percent(part: u64, total: u64) -> String {
    format!("{:.1}%", if total == 0 { 0.0 } else { part as f64 * 100.0 / total as f64 })
}

const MASK: &str = "*****";

pub fn draw_trend(window: &AppWindow, frame: Option<&crate::memory_trend::Frame>) {
    let dash = window.global::<Dash>();
    let plot = frame.map(|f| f.draw()).unwrap_or_default();
    dash.set_trend_opacity(frame.map_or(1.0, |f| f.opacity as f32));
    dash.set_trend_line(plot.line.into());
    dash.set_trend_x(plot.x);
    dash.set_trend_y(plot.y);
}

// Static previews and standalone card snapshots show the final frame.
pub fn apply(window: &AppWindow, s: &Snapshot) {
    draw_trend(window, s.memory_plot.as_ref());
    apply_live(window, s);
}

pub fn apply_live(window: &AppWindow, s: &Snapshot) {
    let dash = window.global::<Dash>();
    let view = &s.settings.dashboard_view;
    let quality = |ip: &str| s.probes.qualities.get(ip);
    dash.set_connected(s.connected);
    dash.set_hide_ip(view.hide_ip);
    dash.set_status_classic(view.status_classic);
    dash.set_status_exit(!view.status_no_exit);

    // CurrentOutboundCard.
    let outbound = &s.probes.outbound;
    let known = match quality(&outbound.ip) {
        Some(Quality::Known(q)) => Some(q),
        _ => None,
    };
    let waiting = !outbound.ip.is_empty() && matches!(quality(&outbound.ip), None | Some(Quality::Loading));
    dash.set_ip(outbound.ip.as_str().into());
    dash.set_country(outbound.country.to_ascii_uppercase().into());
    dash.set_ip_failed(outbound.ip.is_empty() && outbound.phase == Phase::Failed);
    dash.set_ip_checking(outbound.phase == Phase::Probing || waiting);
    dash.set_ip_loading(s.connected && if outbound.ip.is_empty() { outbound.phase != Phase::Failed } else { waiting });
    dash.set_ip_type(known.map(|q| q.kind.label()).unwrap_or_default().into());
    dash.set_ip_level(known.map(|q| q.level_label()).unwrap_or_default().into());
    dash.set_ip_level_tone(known.map(|q| q.level()).unwrap_or_default());
    dash.set_organization(
        known
            .and_then(|q| q.organization.clone().filter(|o| !o.is_empty()).or_else(|| q.asn.map(|n| format!("AS{n}"))))
            .unwrap_or_default()
            .into(),
    );

    // SpeedCard.
    let rate = |text: &str| if s.connected { split(text) } else { ("0".into(), "B/s".into()) };
    let (value, unit) = rate(&s.upload);
    dash.set_upload(value);
    dash.set_upload_unit(unit);
    let (value, unit) = rate(&s.download);
    dash.set_download(value);
    dash.set_download_unit(unit);
    dash.set_upload_peak(format!("{}/s", bytes(s.traffic_peaks[0])).into());
    dash.set_download_peak(format!("{}/s", bytes(s.traffic_peaks[1])).into());
    dash.set_upload_total(bytes(s.traffic_totals[0]).into());
    dash.set_download_total(bytes(s.traffic_totals[1]).into());
    set_samples(&dash, &s.upload_bars, &s.download_bars);

    dash.set_allow_lan(s.general["allow-lan"].as_bool().unwrap_or(false));

    // ProfilesCard and ProfileDetailSheet.
    let now = crate::subscriptions::unix_now();
    let profile = s.cards.profile.clone().unwrap_or_default();
    dash.set_profile_present(s.cards.profile.is_some());
    dash.set_profile_id(profile.id.as_str().into());
    dash.set_profile_name(profile.name.as_str().into());
    dash.set_profile_kind(if profile.custom { 3 } else if profile.remote { 1 } else { 2 });
    dash.set_profile_switchable(profile.switchable);
    dash.set_profile_updating(profile.updating);
    dash.set_profile_updated(profile.updated.map(crate::rule_sets::ago).unwrap_or_default().into());
    dash.set_profile_script(profile.script.as_str().into());
    let info = profile.subscription.filter(|_| profile.remote);
    let expire = info.as_ref().map(|i| i.expire).filter(|e| *e > 0);
    dash.set_profile_expires(expire.map(crate::dashboard::date).unwrap_or_default().into());
    dash.set_profile_days(expire.map_or(-1, |e| (e.saturating_sub(now) / 86_400).min(i32::MAX as u64) as i32));
    let usage = info.filter(|i| i.total > 0).map(|i| (i.upload.saturating_add(i.download), i.total));
    dash.set_usage_present(usage.is_some());
    let (used, total) = usage.unwrap_or((0, 1));
    let share = (used as f64 / total as f64).clamp(0.0, 1.0) as f32;
    dash.set_usage_share(share);
    dash.set_usage_percent(format!("{}%", (share * 100.0).round()).into());
    dash.set_usage_text(format!("{} / {}", bytes(used), bytes(total)).into());
    let stat = |value: fn(&Stats) -> u64| -> SharedString {
        match &s.cards.stats {
            Some(stats) => grouped(value(stats)).into(),
            None if s.cards.stats_failed => "—".into(),
            None => SharedString::new(),
        }
    };
    dash.set_group_count(stat(|s| s.groups));
    dash.set_proxy_count(stat(|s| s.proxies));
    dash.set_rule_count(stat(|s| s.rules));
    dash.set_provider_count(stat(|s| s.providers.len() as u64));
    set(
        dash.get_providers(),
        s.cards
            .stats
            .iter()
            .flat_map(|s| &s.providers)
            .map(|p| ProviderEntry {
                id: p.id.as_str().into(),
                name: p.name.as_str().into(),
                proxies: p.proxies,
                vehicle: p.vehicle.as_str().into(),
                count: p.count.min(i32::MAX as u64) as i32,
                updated: p.updated.as_str().into(),
                remote: p.vehicle.eq_ignore_ascii_case("HTTP"),
            })
            .collect(),
        |rows| dash.set_providers(rows),
    );

    // ServiceStatusCard, ServiceStatusSheet and ServiceManageView.
    let row = |service: &crate::probes::ServiceRow| {
        let loading = service.phase == Phase::Probing;
        let (status, tone) = match &service.check {
            Some(check) if check.status == Status::Available && check.delay > 0 => (format!("{} ms", check.delay), 0),
            Some(check) if check.status == Status::Available => (Status::Available.label().into(), 0),
            Some(check) => (check.status.label().into(), check.status.tone()),
            None if loading => ("加载中…".into(), 0),
            None if service.phase == Phase::Failed => (Status::Failed.label().into(), 3),
            None => ("待检测".into(), 0),
        };
        let dot = match &service.check {
            Some(check) => check.status.tone(),
            None if service.phase == Phase::Failed => 3,
            None => 0,
        };
        let Address { ip, country, phase } = &service.address;
        ServiceEntry {
            id: service.target.into(),
            label: service.label.into(),
            icon: service_icon(service.icon),
            enabled: service.enabled,
            loading,
            checked: service.check.is_some(),
            abnormal: dot > 1,
            status: status.into(),
            tone,
            dot,
            address: if ip.is_empty() || !view.hide_ip { ip.as_str() } else { MASK }.into(),
            ip: ip.as_str().into(),
            address_tone: match quality(ip) {
                Some(Quality::Known(q)) => q.level(),
                _ => 0,
            },
            flag: flag(country).into(),
            pending: ip.is_empty() && matches!(phase, Phase::Probing) && service.check.as_ref().is_some_and(|c| !c.node.is_empty()),
            node: service.check.as_ref().map(|c| c.node.as_str()).unwrap_or_default().into(),
        }
    };
    let services: Vec<ServiceEntry> = s.probes.services.iter().map(row).collect();
    set(dash.get_enabled_services(), services.iter().filter(|s| s.enabled).cloned().collect(), |rows| dash.set_enabled_services(rows));
    set(dash.get_services(), services, |rows| dash.set_services(rows));
    refresh_services(&dash);

    // MemoryInfo and MemoryDetailSheet.
    if s.app_memory > 0 {
        let app = s.app_memory;
        let core = s.core_memory.unwrap_or_default();
        let (value, unit) = split(&bytes(app + core.rss));
        dash.set_memory_total(value);
        dash.set_memory_unit(unit);
        dash.set_memory_app(bytes(app).into());
        dash.set_memory_core(bytes(core.rss).into());
        dash.set_memory_share(((app as f64 * 100.0 / (app + core.rss).max(1) as f64).round() / 100.0) as f32);
        let mut rows = Vec::new();
        if s.core_memory.is_some() && core.runtime_total() > 0 {
            let other = core.rss.saturating_sub(core.runtime_total());
            for (label, part) in [
                ("堆内存使用中", core.heap_inuse),
                ("堆内存空闲", core.heap_idle),
                ("协程栈", core.stack_inuse),
                ("运行时开销", core.runtime_other),
                ("其他", other),
            ] {
                if part > 0 || label != "其他" {
                    rows.push(literal(label, &percent(part, core.rss)));
                }
            }
        } else if s.core_memory.is_some() {
            // An external controller only reports what it has in use.
            rows.push(literal("堆内存使用中", &bytes(core.rss)));
        } else {
            rows.push(detail("内核未运行", ""));
        }
        set(dash.get_memory_rows(), rows, |rows| dash.set_memory_rows(rows));
    }
    // memory_trend.dart: the line of the last readings, when the card draws it.
    dash.set_memory_trend(view.memory_trend);
    let (value, unit) = if s.memory_current > 0 { split(&bytes(s.memory_current)) } else { ("—".into(), String::new().into()) };
    dash.set_trend_total(value);
    dash.set_trend_unit(unit);
    dash.set_trend_span(s.memory_span.min(i32::MAX as u64) as i32);
    if s.memory_release.0 != dash.get_release_count() {
        dash.set_release_count(s.memory_release.0);
        dash.set_release_error(s.memory_release.1 < 0);
        dash.set_released(if s.memory_release.1 > 0 { bytes(s.memory_release.1 as u64) } else { String::new() }.into());
        dash.set_releasing(false);
    }

    apply_quality(&dash, s);
}

/// _IpQualityDetail, IpScoreDial and IpScoreBreakdown for the address its
/// sheet is open on.
fn apply_quality(dash: &Dash, s: &Snapshot) {
    let ip = dash.get_sheet_ip().to_string();
    if ip.is_empty() {
        return;
    }
    let quality = s.probes.qualities.get(&ip);
    let known = match quality {
        Some(Quality::Known(q)) => Some(q),
        _ => None,
    };
    let failed = matches!(quality, Some(Quality::Failed(_)));
    dash.set_quality_loading(matches!(quality, None | Some(Quality::Loading)));
    dash.set_quality_failed(failed);
    dash.set_quality_score(known.and_then(|q| q.score()).map_or(-1, |s| s as i32));
    dash.set_quality_level(known.map_or(0, |q| q.level()));
    let row = |title: &str, value: &str, tone: i32| ScoreEntry { title: title.into(), hits: 0, reporters: 0, value: value.into(), tone, waiting: false };
    let mut breakdown = Vec::new();
    let mut network = Vec::new();
    let mut sources = Vec::new();
    match (known, quality) {
        (Some(q), _) => {
            let scored = q.score().is_some();
            let points: Vec<_> = if scored { q.deductions() } else { Vec::new() };
            let points_of = |flag: Option<Flag>| points.iter().find(|(f, _)| *f == flag).map(|(_, p)| *p);
            let type_value = match points_of(None) {
                Some(p) => format!("−{p}"),
                None if scored => "无扣分".into(),
                None => "—".into(),
            };
            breakdown.push(ScoreEntry { hits: -1, ..row(q.kind.label(), &type_value, if points_of(None).is_some() { 5 } else { 0 }) });
            for flag in Flag::ALL {
                match q.tally(flag) {
                    (_, 0) => {}
                    (0, _) => breakdown.push(row(flag.label(), "无记录", 0)),
                    (hits, reporters) => {
                        let tone = if matches!(flag, Flag::Tor | Flag::Abuser) { 3 } else { 2 };
                        let value = points_of(Some(flag)).map_or("—".into(), |p| format!("−{p}"));
                        breakdown.push(ScoreEntry { hits: hits as i32, reporters: reporters as i32, ..row(flag.label(), &value, tone) });
                    }
                }
            }
            network.push(literal("组织", q.organization.as_deref().filter(|o| !o.is_empty()).unwrap_or("—")));
            network.push(literal("ASN", &q.asn.map_or("—".into(), |n| format!("AS{n}"))));
            dash.set_quality_sources_text(q.sources().into());
        }
        (None, Some(Quality::Failed(failures))) => {
            sources.extend(failures.iter().map(|(source, failure)| DetailEntry { title: source.label().into(), ..detail("", failure.label()) }));
        }
        _ => {
            (breakdown, network) = waiting_rows();
            dash.set_quality_sources_text("".into());
        }
    }
    set(dash.get_quality_breakdown(), breakdown, |rows| dash.set_quality_breakdown(rows));
    set(dash.get_quality_network(), network, |rows| dash.set_quality_network(rows));
    set(dash.get_quality_sources(), sources, |rows| dash.set_quality_sources(rows));
}

/// A lookup still running lays out every row it will fill, so the sheet
/// keeps its height when the values arrive.
fn waiting_rows() -> (Vec<ScoreEntry>, Vec<DetailEntry>) {
    let row = |title: &str, hits| ScoreEntry { title: title.into(), hits, reporters: 0, value: "".into(), tone: 0, waiting: true };
    let mut breakdown = vec![row("", -1)];
    breakdown.extend(Flag::ALL.map(|flag| row(flag.label(), 0)));
    (breakdown, ["组织", "ASN"].map(|t| detail(t, "")).into())
}

/// dashboardCount.
pub fn grouped(value: u64) -> String {
    let digits = value.to_string();
    if value >= 100_000 {
        let (n, unit) = if value >= 1_000_000 { (value as f64 / 1e6, "M") } else { (value as f64 / 1e3, "K") };
        return format!("{n:.1}{unit}");
    }
    if digits.len() > 3 {
        format!("{},{}", &digits[..digits.len() - 3], &digits[digits.len() - 3..])
    } else {
        digits
    }
}

/// The first services of the saved order, as many as the card has room for,
/// and the verdict over them.
pub fn refresh_services(dash: &Dash) {
    let enabled = dash.get_enabled_services();
    let shown: Vec<_> = enabled.iter().take(dash.get_shown_count().max(1) as usize).collect();
    dash.set_problems(shown.iter().filter(|s| s.abnormal).count() as i32);
    dash.set_all_available(!shown.is_empty() && shown.iter().all(|s| s.checked && !s.abnormal));
    dash.set_shown_loading(shown.iter().any(|s| s.loading));
    dash.set_any_loading(enabled.iter().any(|s| s.loading));
    set(dash.get_shown_services(), shown, |rows| dash.set_shown_services(rows));
}

thread_local!(static SAMPLES: RefCell<[Vec<f32>; 2]> = const { RefCell::new([Vec::new(), Vec::new()]) });

pub fn set_samples(dash: &Dash, upload: &[f32], download: &[f32]) {
    let changed = SAMPLES.with_borrow_mut(|samples| {
        let next = [upload.to_vec(), download.to_vec()];
        let changed = *samples != next;
        *samples = next;
        changed
    });
    if changed {
        dash.set_samples(dash.get_samples().wrapping_add(1));
    }
}

/// The drawings and the last snapshot's answer to opening a sheet; `run`
/// takes the tool action and its arguments.
pub fn install(window: &AppWindow, run: impl Fn(&str, Vec<String>) + 'static) {
    let dash = window.global::<Dash>();
    dash.on_chart(|upload, width, height, radius, _| SAMPLES.with_borrow(|s| chart(&s[usize::from(!upload)], width, height, radius)));
    dash.on_shared_chart(|upload, width, height, radius, _| SAMPLES.with_borrow(|s| shared_chart(s, upload, width, height, radius)));
    dash.on_decoration(decoration);
    dash.on_start_shape(start_shape);
    dash.on_bloom_layer(bloom_layer);
    dash.on_glow(glow);
    dash.on_start_glyph(start_glyph);
    dash.on_badge_shape(badge_shape);
    dash.on_wave(wave);
    let weak = window.as_weak();
    dash.on_flag_present(move |text| weak.upgrade().is_some_and(|w| w.global::<FlagIcons>().invoke_present(text)));
    let weak = window.as_weak();
    dash.on_flag(move |text| weak.upgrade().map(|w| w.global::<FlagIcons>().invoke_resolve(text)).unwrap_or_default());
    dash.on_copy(|text| crate::banners::copy(&text, crate::banners::Level::Success));
    let weak = window.as_weak();
    dash.on_tool(move |action, a, b, c| {
        if let Some(window) = weak.upgrade() {
            let dash = window.global::<Dash>();
            if action == "dashboard-probes" {
                refresh_services(&dash);
            }
            if action == "dashboard-sheet" {
                // Rows of the address before would show until the next snapshot.
                let (breakdown, network) = waiting_rows();
                dash.set_quality_breakdown(ModelRc::new(VecModel::from(breakdown)));
                dash.set_quality_network(ModelRc::new(VecModel::from(network)));
                dash.set_quality_sources(ModelRc::new(VecModel::<DetailEntry>::default()));
                dash.set_quality_sources_text("".into());
                dash.set_quality_score(-1);
                dash.set_quality_level(0);
                dash.set_quality_failed(false);
                dash.set_quality_loading(true);
            }
        }
        let mut args = vec![a.to_string(), b.to_string(), c.to_string()];
        while args.last().is_some_and(String::is_empty) {
            args.pop();
        }
        run(&action, args);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_lists_without_reading_their_items() {
        let counted: Counted = serde_yaml::from_str("proxies: [{name: a}, {name: b}]\nproxy-groups:\nrules: [x, y, z]\nother: {a: 1}\n").unwrap();
        assert_eq!((counted.proxies.0, counted.proxy_groups.0, counted.rules.0), (2, 0, 3));
    }

    #[test]
    fn groups_digits_like_the_design() {
        assert_eq!(["7", "999", "1,234", "99,999", "120.0K", "2.5M"].map(String::from), [7, 999, 1234, 99_999, 120_000, 2_500_000].map(grouped));
        assert_eq!(flag("hk"), "\u{1f1ed}\u{1f1f0}");
        assert_eq!(flag("?"), "");
    }

    #[test]
    fn an_idle_chart_stays_on_the_zero_line_and_a_peak_reaches_the_top() {
        assert!(curve(&[0.0; 4], 90.0, 60.0).split(['C', ' ']).all(|p| p.ends_with(",60.00")));
        let path = curve(&[0.0, 0.0, 0.0, 1e9, 1e9, 1e9, 1e9, 1e9, 1e9, 1e9], 90.0, 60.0);
        assert!(path.ends_with(",2.00"), "{path}");
    }
}
