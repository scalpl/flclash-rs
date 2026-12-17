//! live_status_deck.dart _TicksPainter: the download's sixty ticks, which
//! the software renderer takes as a picture.
use crate::AppWindow;

const COUNT: usize = 60;
const EXTENT: f32 = 132.0;

fn ring(lit: usize, on: slint::Color, off: slint::Color) -> String {
    let outer = EXTENT / 2.0 - 4.0;
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {EXTENT} {EXTENT}" width="264" height="264" stroke-width="2.4" stroke-linecap="round">"#);
    for i in 0..COUNT {
        let (sin, cos) = (i as f32 / COUNT as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2).sin_cos();
        let inner = outer - if i % 5 == 0 { 13.0 } else { 8.0 };
        let at = |r: f32| (EXTENT / 2.0 + cos * r, EXTENT / 2.0 + sin * r);
        let ((x1, y1), (x2, y2)) = (at(outer), at(inner));
        let color = if i < lit { on } else { off };
        svg.push_str(&format!(
            r##"<line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="#{:02x}{:02x}{:02x}" stroke-opacity="{:.2}"/>"##,
            color.red(),
            color.green(),
            color.blue(),
            f32::from(color.alpha()) / 255.0
        ));
    }
    svg + "</svg>"
}

/// percent_ring.dart PercentRingPainter, as 流量统计 draws it.
pub fn percent_ring(value: f32, on: slint::Color, off: slint::Color) -> slint::Image {
    let lit = (value.clamp(0.0, 1.0) * COUNT as f32).round() as usize;
    slint::Image::load_from_svg_data(ring(lit, on, off).as_bytes()).unwrap_or_default()
}

pub fn install(window: &AppWindow) {
    window.on_tag_version(|tag| tag.strip_prefix('v').unwrap_or(&tag).into());
    window.on_update_ring(|value, on, off| {
        let lit = (value.clamp(0.0, 1.0) * COUNT as f32).round() as usize;
        slint::Image::load_from_svg_data(ring(lit, on, off).as_bytes()).unwrap_or_default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_lights_what_has_arrived() {
        let (on, off) = (slint::Color::from_rgb_u8(1, 2, 3), slint::Color::from_argb_u8(56, 9, 9, 9));
        let svg = ring(21, on, off);
        assert_eq!((svg.matches("#010203").count(), svg.matches("#090909").count()), (21, 39));
        assert_eq!(slint::Image::load_from_svg_data(svg.as_bytes()).unwrap().size().width, 264);
    }
}
