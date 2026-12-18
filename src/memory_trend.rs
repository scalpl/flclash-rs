//! v0.9.6 dashboard/widgets/memory_trend.dart `_MemoryHistory` (the trend
//! cadence and the last 40 readings) and memory_trend_graph.dart
//! `_buildPlotted` / `_rangeForPoints` (what the card's line is drawn from).
//! The 400 ms slide of the line between readings is not ported.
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
    let Some(origin) = origin.filter(|o| *o <= time) else { return time + Duration::from_secs(1) };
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
        let Some(last) = self.last else { return Duration::ZERO };
        next(self.start, last).saturating_duration_since(now).min(STEADY)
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
    pub fn plot(&self) -> Option<Plot> {
        let bytes: Vec<f64> = self.chart.iter().map(|p| p.1 as f64).collect();
        plot(&bytes)
    }
}

/// `_buildPlotted`: until the chart is full a first point at the left edge
/// repeats the oldest reading, so the line always spans the plot.
/// `_rangeForPoints`: at least 5 MiB, a quarter more than the readings span,
/// centred on them and never below zero.
pub fn plot(bytes: &[f64]) -> Option<Plot> {
    let first = *bytes.first()?;
    let offset = usize::from(bytes.len() < MAX_POINTS);
    let last = (bytes.len() + offset - 1).max(1) as f64;
    let values: Vec<f64> = std::iter::repeat_n(first, offset).chain(bytes.iter().copied()).collect();
    let (low, high) = values.iter().fold((first, first), |(l, h), v| (l.min(*v), h.max(*v)));
    let span = MIN_SPAN.max((high - low) * 1.25);
    let bottom = ((low + high - span) / 2.0).max(0.0);
    let points: Vec<(f64, f64)> = values
        .iter()
        .enumerate()
        .map(|(i, v)| (i as f64 / last * BOX, (bottom + span - v) / span * BOX))
        .collect();
    let (x, y) = *points.last()?;
    Some(Plot { line: monotone(&points), x: (x / BOX) as f32, y: (y / BOX) as f32 })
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
        if b.0 == a.0 { 0.0 } else { (b.1 - a.1) / (b.0 - a.0) }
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
