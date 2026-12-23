//! Prism c661c80 lib/loading.dart _LoadingBarPainter: where the two running
//! segments of a page's loading line are at a point of its 1.8 s loop. The
//! line itself is ui/loading.slint; Slint has no cubic curves to call.

use slint::ComponentHandle;

/// Flutter's Cubic(a, b, c, d).transform.
fn cubic(a: f64, b: f64, c: f64, d: f64, t: f64) -> f64 {
    fn eval(p: f64, q: f64, m: f64) -> f64 {
        3.0 * p * (1.0 - m) * (1.0 - m) * m + 3.0 * q * (1.0 - m) * m * m + m * m * m
    }
    // ParametricCurve.transform keeps the ends exact.
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    let (mut start, mut end) = (0.0, 1.0);
    loop {
        let mid = (start + end) / 2.0;
        let x = eval(a, c, mid);
        if (t - x).abs() < 0.001 {
            return eval(b, d, mid);
        }
        if x < t {
            start = mid;
        } else {
            end = mid;
        }
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// The lead and trail segments' start and end, as fractions of the width
/// (clamped to it), at `t` through the loop.
pub fn segments(t: f64) -> [f64; 4] {
    let lead = cubic(0.65, 0.8, 0.35, 0.95, (t / 0.6).clamp(0.0, 1.0));
    let trail = cubic(0.15, 0.55, 0.5, 1.0, ((t - 0.45) / 0.55).clamp(0.0, 1.0));
    [lerp(-0.35, 1.0, lead), lerp(0.0, 1.9, lead), lerp(-2.0, 1.07, trail), lerp(0.0, 1.08, trail)].map(|v| v.clamp(0.0, 1.0))
}

pub fn install(window: &crate::AppWindow) {
    window.global::<crate::Loading>().on_segments(|t| {
        let [a, b, c, d] = segments(t as f64);
        crate::LoadingSegments { lead_start: a as f32, lead_end: b as f32, trail_start: c as f32, trail_end: d as f32 }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_lead_runs_ahead_and_the_trail_follows() {
        assert_eq!(super::segments(0.0), [0.0, 0.0, 0.0, 0.0]);
        let mid = super::segments(0.3);
        assert!(mid[1] > mid[0] && mid[2] == 0.0 && mid[3] == 0.0);
        let late = super::segments(0.8);
        assert!(late[3] > late[2]);
        assert_eq!(super::segments(1.0), [1.0, 1.0, 1.0, 1.0]);
    }
}
