//! v0.9.6 dashboard/widgets/memory_trend.dart `_MemoryHistory` (the trend
//! cadence and the last 40 readings) and memory_trend_graph.dart
//! `_buildPlotted` / `_rangeForPoints` (what the card's line is drawn from).
//! _TrendAnimator keeps sample identity across slides and range changes.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// `_maxChartPoints`.
pub const MAX_POINTS: usize = 40;
/// `_steadyTrendInterval`: the longest wait between readings.
const STEADY: Duration = Duration::from_secs(5);
/// `_minVisualSpanBytes`.
const MIN_SPAN: f64 = (5u64 << 20) as f64;
/// The plot's coordinate box; the card stretches it to the plot's size.
pub const BOX: f64 = 1000.0;

#[derive(Default)]
pub struct History {
    chart: VecDeque<(Instant, u64)>,
    start: Option<Instant>,
    last: Option<Instant>,
}

/// What the card draws: a path in a BOX × BOX square and the newest point's
/// place in it, both from the top left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot {
    pub line: String,
    pub x: f32,
    pub y: f32,
}

/// `_Cadence.trend.next`: every second for the first ten, then every two,
/// three and from the first minute five.
fn next(origin: Option<Instant>, time: Instant) -> Instant {
    let Some(origin) = origin.filter(|o| *o <= time) else {
        return time + Duration::from_secs(1);
    };
    let elapsed = time.duration_since(origin).as_secs();
    let at = match elapsed {
        0..=9 => elapsed + 1,
        10..=29 => 10 + ((elapsed - 10) / 2 + 1) * 2,
        30..=59 => 30 + ((elapsed - 30) / 3 + 1) * 3,
        _ => 60 + ((elapsed - 60) / 5 + 1) * 5,
    };
    origin + Duration::from_secs(at)
}

impl History {
    /// `_resetSession`: a new core session starts a new line.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// `delay`: how long until the next reading is due.
    pub fn delay(&self, now: Instant) -> Duration {
        let Some(last) = self.last else {
            return Duration::ZERO;
        };
        next(self.start, last)
            .saturating_duration_since(now)
            .min(STEADY)
    }
    pub fn due(&self, now: Instant) -> bool {
        self.delay(now).is_zero()
    }
    /// `complete`: a reading started at READ, or none when it failed.
    pub fn record(&mut self, read: Instant, bytes: Option<u64>) {
        self.last = Some(read);
        let Some(bytes) = bytes else { return };
        self.start.get_or_insert(read);
        if self.chart.len() == MAX_POINTS {
            self.chart.pop_front();
        }
        self.chart.push_back((read, bytes));
    }
    /// The newest reading: what the card's figure shows.
    pub fn current(&self) -> Option<u64> {
        self.chart.back().map(|p| p.1)
    }
    /// `span`: from the oldest reading shown to the newest.
    pub fn span(&self) -> Duration {
        match (self.chart.front(), self.chart.back()) {
            (Some(a), Some(b)) => b.0.duration_since(a.0),
            _ => Duration::ZERO,
        }
    }
    pub fn plot(&self) -> Option<Frame> {
        let first = self.chart.front()?.1 as f64;
        let pad = usize::from(self.chart.len() < MAX_POINTS);
        let last = (self.chart.len() + pad - 1) as f64;
        let mut points = Vec::with_capacity(self.chart.len() + pad);
        if pad == 1 {
            points.push(Point {
                id: None,
                x: 0.0,
                bytes: first,
            });
        }
        for (i, &(id, bytes)) in self.chart.iter().enumerate() {
            points.push(Point {
                id: Some(id),
                x: (i + pad) as f64 / last,
                bytes: bytes as f64,
            });
        }
        Some(Frame::new(points))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    // None marks the auxiliary left edge before the history fills.
    id: Option<Instant>,
    x: f64,
    bytes: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    points: Vec<Point>,
    low: f64,
    high: f64,
    pub opacity: f64,
}

impl Frame {
    fn new(points: Vec<Point>) -> Self {
        let first = points[0].bytes;
        let (low, high) = points
            .iter()
            .fold((first, first), |(l, h), p| (l.min(p.bytes), h.max(p.bytes)));
        let span = MIN_SPAN.max((high - low) * 1.25);
        let low = ((low + high - span) / 2.0).max(0.0);
        Self {
            points,
            low,
            high: low + span,
            opacity: 1.0,
        }
    }

    pub fn draw(&self) -> Plot {
        let points: Vec<_> = self
            .points
            .iter()
            .map(|p| {
                (
                    p.x * BOX,
                    (self.high - p.bytes) / (self.high - self.low) * BOX,
                )
            })
            .collect();
        let (x, y) = *points.last().unwrap();
        Plot {
            line: monotone(&points),
            x: (x / BOX) as f32,
            y: (y / BOX) as f32,
        }
    }
}

const SAMPLE: f64 = 400.0;
const EXPAND: f64 = 240.0;
const CONTRACT: f64 = 560.0;

// Flutter Curves.easeOutCubic: solve the cubic's x coordinate for time.
fn ease(ms: f64, duration: f64) -> f64 {
    if ms >= duration {
        return 1.0;
    }
    if ms <= 0.0 {
        return 0.0;
    }
    let cubic = |t: f64, a: f64, b: f64| {
        let u = 1.0 - t;
        t * (3.0 * u * (u * a + t * b) + t * t)
    };
    let (mut l, mut r) = (0.0, 1.0);
    for _ in 0..16 {
        let mid = (l + r) * 0.5;
        if cubic(mid, 0.215, 0.355) < ms / duration {
            l = mid;
        } else {
            r = mid;
        }
    }
    cubic((l + r) * 0.5, 0.61, 1.0)
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

struct Transition {
    from: Frame,
    survivors: Vec<Point>,
    exit: f64,
    duration: f64,
    start: Instant,
}

impl Transition {
    fn new(previous: Option<Frame>, next: &Frame, start: Instant) -> Self {
        let fade = || Self {
            from: Frame {
                opacity: 0.0,
                ..next.clone()
            },
            survivors: next.points.clone(),
            exit: 0.0,
            duration: SAMPLE,
            start,
        };
        let Some(from) = previous else { return fade() };
        let pad = usize::from(next.points[0].id.is_none());
        let Some(first) = from
            .points
            .iter()
            .position(|p| p.id == next.points[pad].id)
            .and_then(|i| i.checked_sub(pad))
        else {
            return fade();
        };
        let old = &from.points;
        let mut survivors = old[first..].to_vec();
        let count = survivors.len();
        if count > next.points.len()
            || survivors
                .iter()
                .zip(&next.points)
                .any(|(a, b)| a.id != b.id)
        {
            return fade();
        }
        // Merge departing points at the left before introducing new ones.
        let mut exit = 0.0;
        if first > 0 {
            let flat_right = count >= 2
                && next.points[count - 2..]
                    .iter()
                    .all(|p| p.bytes == old.last().unwrap().bytes);
            let flat_left = old.iter().take(first + 2).all(|p| p.bytes == old[0].bytes);
            exit = if flat_right {
                SAMPLE
            } else if flat_left {
                0.0
            } else {
                SAMPLE / 2.0
            };
            for (i, p) in survivors.iter_mut().enumerate() {
                p.x = if i == 0 {
                    0.0
                } else if i == count - 1 {
                    1.0
                } else if flat_right {
                    next.points[i].x
                } else if flat_left {
                    p.x
                } else {
                    i as f64 / (count - 1) as f64
                };
            }
        }
        let duration = if next.low > from.low || next.high < from.high {
            CONTRACT
        } else {
            SAMPLE
        };
        Self {
            from,
            survivors,
            exit,
            duration,
            start,
        }
    }

    fn frame(&self, next: &Frame, ms: f64) -> Frame {
        let progress = ease(ms, SAMPLE);
        let seam = ease(self.exit, SAMPLE);
        let keep = &self.survivors;
        let value = |i: usize, t| mix(keep[i].bytes, next.points[i].bytes, t);
        let points = if ms >= SAMPLE {
            next.points.clone()
        } else if ms < self.exit {
            let old = &self.from.points;
            let offset = old.len() - keep.len();
            let t = ease(ms, self.exit);
            old.iter()
                .enumerate()
                .map(|(i, p)| {
                    let j = i.saturating_sub(offset);
                    Point {
                        id: p.id,
                        x: if i + 1 == old.len() {
                            1.0
                        } else {
                            mix(p.x, keep[j].x, t)
                        },
                        bytes: if i < offset {
                            mix(p.bytes, value(0, seam), t)
                        } else {
                            value(j, progress)
                        },
                    }
                })
                .collect()
        } else {
            let t = ease(ms - self.exit, SAMPLE - self.exit);
            next.points
                .iter()
                .enumerate()
                .map(|(i, p)| Point {
                    id: p.id,
                    x: mix(keep.get(i).map_or(1.0, |k| k.x), p.x, t),
                    bytes: if i < keep.len() {
                        value(i, progress)
                    } else {
                        mix(value(keep.len() - 1, seam), p.bytes, t)
                    },
                })
                .collect()
        };
        let mut frame = Frame::new(points);
        let bound = |a, b, expand| mix(a, b, ease(ms, if expand { EXPAND } else { CONTRACT }));
        frame.low = frame
            .low
            .min(bound(self.from.low, next.low, next.low < self.from.low));
        frame.high = frame
            .high
            .max(bound(self.from.high, next.high, next.high > self.from.high));
        frame.opacity = mix(self.from.opacity, 1.0, progress);
        frame
    }
}

#[derive(Default)]
pub struct Animator {
    target: Option<Frame>,
    transition: Option<Transition>,
}
impl Animator {
    // None means no repaint. Some(None) clears a previous session.
    pub fn sync(
        &mut self,
        next: Option<&Frame>,
        now: Instant,
        animate: bool,
    ) -> Option<Option<Frame>> {
        if self.target.as_ref() == next {
            return self.tick(now, animate).map(Some);
        }
        let previous = self.tick(now, animate).or_else(|| self.target.take());
        self.transition = next
            .filter(|_| animate)
            .map(|target| Transition::new(previous, target, now));
        self.target = next.cloned();
        Some(self.tick(now, animate).or_else(|| self.target.clone()))
    }

    pub fn tick(&mut self, now: Instant, animate: bool) -> Option<Frame> {
        let transition = self.transition.as_ref()?;
        let ms = now
            .saturating_duration_since(transition.start)
            .as_secs_f64()
            * 1000.0;
        if !animate || ms >= transition.duration {
            self.transition = None;
            return self.target.clone();
        }
        Some(transition.frame(self.target.as_ref()?, ms))
    }
}

/// A monotone cubic through the points (d3's curveMonotoneX, as prism_ui's
/// monotonePath draws): no overshoot above or below the readings.
fn monotone(points: &[(f64, f64)]) -> String {
    use std::fmt::Write;
    let mut path = String::new();
    let n = points.len();
    let _ = write!(path, "M {:.1} {:.1}", points[0].0, points[0].1);
    if n == 1 {
        let _ = write!(path, " L {:.1} {:.1}", BOX, points[0].1);
        return path;
    }
    let slope = |i: usize| {
        let (a, b) = (points[i], points[i + 1]);
        if b.0 == a.0 {
            0.0
        } else {
            (b.1 - a.1) / (b.0 - a.0)
        }
    };
    let secants: Vec<f64> = (0..n - 1).map(slope).collect();
    let mut tangents = vec![0.0; n];
    tangents[0] = secants[0];
    tangents[n - 1] = secants[n - 2];
    for i in 1..n - 1 {
        let (s0, s1) = (secants[i - 1], secants[i]);
        tangents[i] = if s0 * s1 <= 0.0 {
            0.0
        } else {
            let (h0, h1) = (points[i].0 - points[i - 1].0, points[i + 1].0 - points[i].0);
            let p = (s0 * h1 + s1 * h0) / (h0 + h1);
            (s0.signum() + s1.signum()) * s0.abs().min(s1.abs()).min(0.5 * p.abs())
        };
    }
    for i in 0..n - 1 {
        let (a, b) = (points[i], points[i + 1]);
        let dx = (b.0 - a.0) / 3.0;
        let _ = write!(
            path,
            " C {:.1} {:.1} {:.1} {:.1} {:.1} {:.1}",
            a.0 + dx,
            a.1 + dx * tangents[i],
            b.0 - dx,
            b.1 - dx * tangents[i + 1],
            b.0,
            b.1
        );
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_sample_fades_then_stops_and_a_new_session_starts_fresh() {
        let t = Instant::now();
        let mut history = History::default();
        history.record(t, Some(4 << 20));
        let mut a = Animator::default();
        let plot = history.plot().unwrap();
        let start = a.sync(Some(&plot), t, true).unwrap().unwrap();
        assert_eq!(start.opacity, 0.0);
        let mid = a.tick(t + Duration::from_millis(120), true).unwrap();
        assert!(mid.opacity > 0.0 && mid.opacity < 1.0);
        assert_eq!(
            a.tick(t + Duration::from_millis(400), true),
            Some(plot.clone())
        );
        assert!(a
            .sync(Some(&plot), t + Duration::from_secs(1), true)
            .is_none());
        assert_eq!(a.sync(None, t, true), Some(None));
        assert!(a.tick(t, true).is_none());
        history.clear();
        history.record(t + Duration::from_secs(3), Some(10 << 20));
        let next = history.plot().unwrap();
        assert_eq!(a.sync(Some(&next), t, true).unwrap().unwrap().opacity, 0.0);
        assert_eq!(a.tick(t, false), Some(next));
        assert!(a.tick(t, true).is_none());
    }

    #[test]
    fn sliding_history_keeps_order_and_bounds_when_the_auxiliary_point_leaves() {
        let t = Instant::now();
        let mut history = History::default();
        let mut a = Animator::default();
        for n in 0..49 {
            let time = t + Duration::from_secs(n);
            history.record(time, Some((10 + n % 4) << 20));
            let target = history.plot().unwrap();
            a.sync(Some(&target), time, true).unwrap();
            for ms in [1, 100, 199, 200, 201, 399, 400, 559, 560] {
                let Some(frame) = a.tick(time + Duration::from_millis(ms), true) else {
                    continue;
                };
                assert!(frame.points.len() <= MAX_POINTS);
                assert!(frame.points.windows(2).all(|p| p[0].x <= p[1].x));
                assert_eq!(frame.points[0].x, 0.0);
                assert_eq!(frame.points.last().unwrap().x, 1.0);
                assert!(frame
                    .points
                    .iter()
                    .all(|p| p.bytes >= frame.low && p.bytes <= frame.high));
                let plot = frame.draw();
                assert!(!plot.line.contains("NaN") && !plot.line.contains("inf"));
            }
            assert!(a.transition.is_none());
        }
    }

    #[test]
    fn contraction_outlasts_the_slide_and_interrupted_updates_use_the_visible_frame() {
        let t = Instant::now();
        let mut history = History::default();
        for i in 0..40 {
            history.record(
                t + Duration::from_secs(i),
                Some(if i == 0 { 100 << 20 } else { 12 << 20 }),
            );
        }
        let mut a = Animator::default();
        a.sync(history.plot().as_ref(), t, false);
        history.record(t + Duration::from_secs(40), Some(12 << 20));
        let flat = history.plot().unwrap();
        a.sync(Some(&flat), t, true);
        let ms = |n| t + Duration::from_millis(n);
        let sliding = a.tick(ms(400), true).unwrap();
        assert_eq!(sliding.points, flat.points);
        assert!(sliding.high > flat.high);
        assert_eq!(a.tick(ms(560), true).unwrap(), flat);
        history.record(t + Duration::from_secs(41), Some(42 << 20));
        a.sync(history.plot().as_ref(), ms(600), true);
        let partial = a.tick(ms(700), true).unwrap();
        history.record(t + Duration::from_secs(42), Some(60 << 20));
        let next = history.plot().unwrap();
        let restarted = a.sync(Some(&next), ms(700), true).unwrap().unwrap();
        assert_eq!(restarted.high, partial.high);
        assert_eq!(
            restarted.points.last().unwrap().bytes,
            partial.points.last().unwrap().bytes
        );
        assert_eq!(a.tick(ms(1300), true).unwrap(), next);
    }

    #[test]
    fn reads_faster_first_then_every_five_seconds() {
        let t0 = Instant::now();
        let s = |n| t0 + Duration::from_secs(n);
        assert_eq!(next(None, t0), s(1));
        assert_eq!(next(Some(t0), s(3)), s(4));
        assert_eq!(next(Some(t0), s(10)), s(12));
        assert_eq!(next(Some(t0), s(13)), s(14));
        assert_eq!(next(Some(t0), s(30)), s(33));
        assert_eq!(next(Some(t0), s(61)), s(65));
        let mut h = History::default();
        assert!(h.due(t0));
        h.record(t0, Some(1));
        assert_eq!(h.delay(t0), Duration::from_secs(1));
        assert!(h.due(s(1)));
        // A failed reading still moves the cadence on, but draws nothing.
        h.record(s(1), None);
        assert_eq!(h.current(), Some(1));
        assert!(!h.due(s(1)));
    }

    #[test]
    fn keeps_the_last_forty_readings() {
        let t0 = Instant::now();
        let mut h = History::default();
        for i in 0..45u64 {
            h.record(t0 + Duration::from_secs(i), Some(i));
        }
        assert_eq!(h.chart.len(), MAX_POINTS);
        assert_eq!(h.current(), Some(44));
        assert_eq!(h.span(), Duration::from_secs(39));
        h.clear();
        assert!(h.plot().is_none() && h.due(t0));
    }

    #[test]
    fn plots_as_upstream() {
        let plot = |data: &[f64]| {
            let mut history = History::default();
            let start = Instant::now();
            for (i, &value) in data.iter().enumerate() {
                history.record(start + Duration::from_secs(i as u64), Some(value as u64));
            }
            history.plot().map(|frame| frame.draw())
        };
        let mib = (1u64 << 20) as f64;
        // One reading: the line runs flat from the left edge, centred in a 5 MiB range.
        let p = plot(&[100.0 * mib]).unwrap();
        assert_eq!((p.x, p.y), (1.0, 0.5));
        assert!(p.line.starts_with("M 0.0 500.0"));
        // A rise of 8 MiB is drawn in 10 MiB: a tenth of the plot spare above and below.
        let p = plot(&[100.0 * mib, 108.0 * mib]).unwrap();
        assert_eq!(p.x, 1.0);
        assert!((p.y - 0.1).abs() < 1e-6);
        assert!(p.line.starts_with("M 0.0 900.0"));
        // Small readings never put the range below zero.
        let p = plot(&[mib, 2.0 * mib]).unwrap();
        assert!((p.y - 0.6).abs() < 1e-6);
        // A full chart has no extra point at the left.
        let full: Vec<f64> = (0..40).map(|i| (100 + i) as f64 * mib).collect();
        assert_eq!(plot(&full).unwrap().line.matches(" C ").count(), 39);
    }
}
