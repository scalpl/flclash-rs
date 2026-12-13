//! FlClash v0.9.5 `lib/views/theme_preview.dart`: the phone-shaped sketches
//! of the home page the theme settings show (MiniScreen, MiniScreenThumb,
//! MiniSplitScreen), drawn as SVG text in units of a twentieth of the
//! screen's width, as _MiniScreenPainter and _PageSketch paint them.
//!
//! Adaptation: this app has no liquid glass, so the floating bar is plain.
use crate::theme_color::{seeded, surfaces, ColorStyle};
use std::fmt::Write;

pub const DESTINATIONS: usize = 4;
/// ThemeLivePreview's phone: 168 wide at 9 / 17.
const PHONE: (f64, f64) = (168.0, 168.0 * 17.0 / 9.0);
/// MiniScreenThumb._screenSize and _shownHeight.
const SCREEN: (f64, f64) = (96.0, 128.0);
const SHOWN: f64 = 66.0;
const THUMB_HEIGHT: f64 = 30.0;
/// _PageSketch._gap.
const GAP: f64 = 0.6;

/// shape.dart AppCorner.fit.
fn fit(shortest: f64) -> f64 {
    [28.0, 24.0, 20.0, 16.0, 8.0, 4.0].into_iter().find(|corner| shortest / 3.0 >= *corner).unwrap_or(0.0)
}

/// A colour and its opacity.
type Ink = (u32, f64);

struct Scheme {
    page: u32,
    card: u32,
    inset: u32,
    /// SurfaceLevel.floatingOf and the level after it.
    floating: u32,
    indicator: u32,
    primary: u32,
    on_primary: u32,
    on_surface: u32,
    on_variant: u32,
}

impl Scheme {
    fn of(seed: u32, dark: bool, style: ColorStyle, pure_black: bool) -> Self {
        let (a, s) = (seeded(seed, dark, style), surfaces(seed, dark, style, pure_black));
        Self {
            page: s.page,
            card: s.card,
            inset: s.inset,
            floating: if dark { s.border } else { s.card },
            indicator: if dark { s.inset } else { s.page },
            primary: a.primary,
            on_primary: a.on_primary,
            on_surface: s.text,
            on_variant: s.on_variant,
        }
    }
}

fn paint((color, opacity): Ink) -> String {
    if opacity < 1.0 {
        format!("fill=\"#{:06x}\" fill-opacity=\"{opacity}\"", color & 0xFF_FFFF)
    } else {
        format!("fill=\"#{:06x}\"", color & 0xFF_FFFF)
    }
}

/// _PageSketch, with the content's width in units.
struct Page<'a> {
    out: String,
    s: &'a Scheme,
    unit: f64,
    left: f64,
    top: f64,
    width: f64,
    /// Names the clip paths apart when one drawing holds several pages.
    tag: &'a str,
    clips: usize,
}

impl Page<'_> {
    fn text(&self) -> Ink {
        (self.s.on_surface, 0.72)
    }
    fn line(&self) -> Ink {
        (self.s.on_variant, 0.4)
    }
    fn faint(&self) -> Ink {
        (self.s.on_variant, 0.16)
    }
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, radius: f64, ink: Ink) {
        let u = self.unit;
        let _ = write!(
            self.out,
            "<rect x=\"{:.3}\" y=\"{:.3}\" width=\"{:.3}\" height=\"{:.3}\" rx=\"{:.3}\" {}/>",
            self.left + x * u,
            self.top + y * u,
            w * u,
            h * u,
            radius.min(w * u / 2.0).min(h * u / 2.0),
            paint(ink)
        );
    }
    fn block(&mut self, x: f64, y: f64, w: f64, h: f64, color: u32, extent: f64) {
        self.rect(x, y, w, h, fit(self.unit * extent), (color, 1.0));
    }
    fn pill(&mut self, x: f64, y: f64, w: f64, h: f64, ink: Ink) {
        self.rect(x, y, w, h, f64::MAX, ink);
    }
    fn dot(&mut self, x: f64, y: f64, radius: f64, ink: Ink) {
        self.pill(x - radius, y - radius, radius * 2.0, radius * 2.0, ink);
    }
    /// Opens a group clipped to a rounded block.
    fn clip(&mut self, x: f64, y: f64, w: f64, h: f64, extent: f64) {
        self.clips += 1;
        let (u, id) = (self.unit, format!("{}{}", self.tag, self.clips));
        let _ = write!(
            self.out,
            "<clipPath id=\"{id}\"><rect x=\"{:.3}\" y=\"{:.3}\" width=\"{:.3}\" height=\"{:.3}\" rx=\"{:.3}\"/></clipPath><g clip-path=\"url(#{id})\">",
            self.left + x * u,
            self.top + y * u,
            w * u,
            h * u,
            fit(u * extent)
        );
    }

    /// The title and the bar's round buttons; returns where the body starts.
    fn header(&mut self, actions: usize) -> f64 {
        self.pill(0.0, 0.45, 7.0, 1.1, self.text());
        for i in 0..actions {
            let x = self.width - 1.0 - i as f64 * 2.4;
            self.dot(x, 1.0, 1.0, (self.s.card, 1.0));
            self.dot(x, 1.0, 0.3, self.line());
        }
        2.8
    }

    fn draw(&mut self, index: usize) {
        match index % DESTINATIONS {
            0 => self.dashboard(),
            1 => self.proxies(),
            2 => self.profiles(),
            _ => self.tools(),
        }
    }

    fn dashboard(&mut self) {
        let mut y = self.header(1);
        let (width, card, inset) = (self.width, self.s.card, (self.s.inset, 1.0));
        let (primary, on_primary) = ((self.s.primary, 1.0), (self.s.on_primary, 1.0));
        let (button_x, button_y) = (width - 3.0, y + 3.1);
        self.block(0.0, y, width, 6.2, card, 5.0);
        self.clip(0.0, y, width, 6.2, 5.0);
        self.dot(button_x, button_y, 4.6, (self.s.primary, 0.1));
        self.out.push_str("</g>");
        self.dot(button_x, button_y, 1.8, primary);
        for dx in [-0.675, 0.325] {
            self.pill(button_x + dx, button_y - 0.6, 0.35, 1.2, on_primary);
        }
        self.pill(1.0, y + 0.9, 3.0, 0.7, self.line());
        self.dot(1.9, y + 3.0, 0.9, inset);
        self.pill(3.5, y + 2.3, 5.0, 0.9, self.text());
        self.pill(3.5, y + 3.5, 2.4, 0.7, inset);
        self.pill(1.0, y + 4.8, 2.4, 0.7, self.line());
        self.pill(4.6, y + 4.8, 3.6, 0.7, self.line());
        y += 6.2 + GAP;

        self.block(0.0, y, width, 5.8, card, 5.0);
        self.pill(1.0, y + 0.9, 4.5, 0.7, self.line());
        let tile = (width - 2.6) / 2.0;
        for i in 0..2 {
            let x = 1.0 + i as f64 * (tile + 0.6);
            self.block(x, y + 2.1, tile, 2.9, self.s.inset, 2.9);
            self.pill(x + 0.6, y + 2.65, 2.4, 0.7, self.line());
            self.speed_graph(x, y + 2.1, tile, 2.9, i as f64 * 1.7, if i == 0 { 0.5 } else { 1.0 });
        }
        y += 5.8 + GAP;

        self.block(0.0, y, width, 4.4, card, 5.0);
        self.pill(1.0, y + 0.9, 4.0, 0.7, self.line());
        let segment = (width - 2.6) / 3.0;
        for i in 0..3 {
            let x = 1.0 + i as f64 * (segment + 0.3);
            self.pill(x, y + 2.1, segment, 1.6, if i == 0 { primary } else { inset });
            let ink = if i == 0 { on_primary } else { self.line() };
            self.dot(x + segment / 2.0, y + 2.9, 0.3, ink);
        }
        y += 4.4 + GAP;

        self.block(0.0, y, width, 3.0, card, 5.0);
        self.dot(1.9, y + 1.5, 0.9, primary);
        self.pill(3.4, y + 1.1, 2.4, 0.8, self.line());
        self.pill(width - 3.6, y + 0.8, 2.6, 1.4, primary);
        self.dot(width - 1.7, y + 1.5, 0.55, on_primary);
        y += 3.0 + GAP;

        for i in 0..3 {
            self.block(0.0, y, width, 4.5, card, 5.0);
            self.pill(1.0, y + 0.9, 3.5 + (i % 2) as f64, 0.7, self.line());
            y += 4.5 + GAP;
        }
    }

    fn speed_graph(&mut self, x: f64, y: f64, w: f64, h: f64, phase: f64, opacity: f64) {
        const STEPS: usize = 16;
        let u = self.unit;
        let (left, top) = (self.left + x * u, self.top + y * u);
        let mut path = String::new();
        for i in 0..=STEPS {
            let _ = write!(
                path,
                "{}{:.3} {:.3}",
                if i == 0 { "M" } else { "L" },
                left + w * u * i as f64 / STEPS as f64,
                top + h * u * 0.68 + (i as f64 * 0.9 + phase).sin() * u * 0.35
            );
        }
        self.clip(x, y, w, h, 2.9);
        let color = self.s.primary & 0xFF_FFFF;
        let _ = write!(
            self.out,
            "<path d=\"{path}L{:.3} {:.3}L{left:.3} {:.3}Z\" {}/><path d=\"{path}\" fill=\"none\" stroke=\"#{color:06x}\" stroke-opacity=\"{opacity}\" stroke-width=\"{:.3}\"/></g>",
            left + w * u,
            top + h * u,
            top + h * u,
            paint((color, opacity * 0.2)),
            u * 0.15
        );
    }

    fn proxies(&mut self) {
        let mut y = self.header(2);
        let (width, inset) = (self.width, (self.s.inset, 1.0));
        for i in 0..9 {
            self.block(0.0, y, width, 2.6, self.s.card, 5.0);
            self.dot(1.5, y + 1.3, 0.8, inset);
            self.pill(3.0, y + 0.6, 3.0 + (i % 3) as f64, 0.7, self.line());
            self.pill(3.0, y + 1.55, 4.0, 0.5, self.faint());
            self.pill(width - 4.4, y + 1.05, 1.8, 0.5, self.faint());
            self.dot(width - 1.3, y + 1.3, 0.55, inset);
            y += 2.6 + GAP;
        }
    }

    fn profiles(&mut self) {
        let mut y = self.header(2);
        let width = self.width;
        for i in 0..3 {
            let shorter = i as f64 * 0.6;
            self.block(0.0, y, width, 2.8, self.s.card, 5.0);
            self.pill(1.0, y + 0.7, 3.4 - shorter, 0.75, self.line());
            self.pill(4.8 - shorter, y + 0.72, 2.6, 0.7, (self.s.primary, 0.16));
            self.pill(1.0, y + 1.7, 3.0, 0.5, self.faint());
            self.pill(width - 4.1, y + 1.15, 1.6, 0.5, self.faint());
            if i == 0 {
                self.dot(width - 1.4, y + 1.4, 0.6, (self.s.primary, 1.0));
            }
            y += 2.8 + GAP;
        }
    }

    fn tools(&mut self) {
        const ROW: f64 = 2.4;
        let mut y = self.header(0);
        let width = self.width;
        for rows in [4, 7] {
            self.pill(0.8, y + 0.2, 1.6 + rows as f64 * 0.15, 0.5, self.faint());
            y += 1.3;
            self.block(0.0, y, width, rows as f64 * ROW, self.s.card, 5.0);
            for i in 0..rows {
                let row = y + i as f64 * ROW;
                self.dot(1.3, row + ROW / 2.0, 0.45, self.line());
                self.pill(2.6, row + 0.85, 4.0 + ((i * 3 + rows) % 4) as f64, 0.7, self.line());
                if i < rows - 1 {
                    self.rect(2.6, row + ROW - 0.03, width - 3.4, 0.06, 0.0, self.faint());
                }
            }
            y += rows as f64 * ROW + GAP * 2.0;
        }
    }
}

/// _paintPage: one page's content on a transparent screen, moved aside by `offset`, and ending above a docked bar.
fn page_at(s: &Scheme, (w, h): (f64, f64), index: usize, tag: &str, offset: f64, floating: bool) -> String {
    let unit = w / 20.0;
    let margin = unit * 1.5;
    let mut page = Page { out: String::new(), s, unit, left: offset + margin, top: margin, width: (w - margin * 2.0) / unit, tag, clips: 0 };
    page.draw(index);
    format!(
        "<clipPath id=\"{tag}\"><rect x=\"{}\" y=\"{margin}\" width=\"{}\" height=\"{}\"/></clipPath><g clip-path=\"url(#{tag})\">{}</g>",
        offset + margin,
        w - margin * 2.0,
        h - margin - if floating { 0.0 } else { unit * 3.6 },
        page.out
    )
}

/// The floating bar and its destinations (_paintDestinations).
fn bar(s: &Scheme, (w, h): (f64, f64), selected: usize, tag: &str, floating: bool) -> String {
    let unit = w / 20.0;
    let margin = unit * 1.5;
    let (x, height) = if floating { (margin, unit * 3.2) } else { (0.0, unit * 3.6) };
    let (y, width) = (h - x - height, w - x * 2.0);
    let pill = |cx: f64, cy: f64, w: f64, h: f64, ink: Ink| {
        format!(
            "<rect x=\"{:.3}\" y=\"{:.3}\" width=\"{w:.3}\" height=\"{h:.3}\" rx=\"{:.3}\" {}/>",
            cx - w / 2.0,
            cy - h / 2.0,
            w.min(h) / 2.0,
            paint(ink)
        )
    };
    let (cx, cy) = (x + width / 2.0, y + height / 2.0);
    // BoxShadow: the blur radius as Flutter turns it into a sigma.
    let mut out = if !floating {
        format!("<rect y=\"{y:.3}\" width=\"{width:.3}\" height=\"{height:.3}\" {}/>", paint((s.floating, 1.0)))
    } else { format!(
        "<filter id=\"{tag}b\" x=\"-20%\" y=\"-100%\" width=\"140%\" height=\"300%\"><feGaussianBlur stdDeviation=\"{:.3}\"/></filter><g filter=\"url(#{tag}b)\">{}</g>{}",
        unit * 0.57735 + 0.5,
        pill(cx, cy + unit * 0.3, width, height, (0, 0.12)),
        pill(cx, cy, width, height, (s.floating, 1.0))
    ) };
    let cell = width / DESTINATIONS as f64;
    for i in 0..DESTINATIONS {
        let center = x + cell * i as f64 + cell / 2.0;
        let chosen = i == selected;
        if chosen {
            out += &if floating {
                pill(center, cy, cell - unit * 0.5, height - unit * 0.5, (s.indicator, 1.0))
            } else {
                pill(center, cy - unit * 0.4, unit * 2.8, unit * 1.5, (s.indicator, 1.0))
            };
        }
        let ink = if chosen { s.primary } else { s.on_variant };
        out += &pill(center, cy - unit * 0.4, unit * 0.9, unit * 0.9, (ink, 1.0));
        out += &pill(center, cy + unit * 0.8, unit * 1.7, unit * 0.35, (ink, if chosen { 1.0 } else { 0.6 }));
    }
    out
}

/// A whole MiniScreen on its first page.
fn screen(s: &Scheme, size: (f64, f64), tag: &str, floating: bool) -> String {
    format!("<rect width=\"{}\" height=\"{}\" {}/>{}{}", size.0, size.1, paint((s.page, 1.0)), page_at(s, size, 0, tag, 0.0, floating), bar(s, size, 0, tag, floating))
}

/// _TabAnimationItem's sketch: 55% of the way from the first page to the second.
fn switching(s: &Scheme, size: (f64, f64), fade: bool, floating: bool) -> String {
    const PROGRESS: f64 = 0.55;
    let pages = if fade {
        format!("<g opacity=\"{:.2}\">{}</g><g opacity=\"{PROGRESS}\">{}</g>", 1.0 - PROGRESS, page_at(s, size, 0, "p", 0.0, floating), page_at(s, size, 1, "q", 0.0, floating))
    } else {
        format!("{}{}", page_at(s, size, 0, "p", -size.0 * PROGRESS, floating), page_at(s, size, 1, "q", size.0 * (1.0 - PROGRESS), floating))
    };
    format!("<rect width=\"{}\" height=\"{}\" {}/>{pages}{}", size.0, size.1, paint((s.page, 1.0)), bar(s, size, 1, "r", floating))
}

fn document((w, h): (f64, f64), top: f64, body: &str) -> String {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.3}\" height=\"{h:.3}\" viewBox=\"0 {top:.3} {w:.3} {h:.3}\">{body}</svg>")
}

/// A drawing of the theme page in the given colours:
/// `page-<light|dark>-<n>` and `bar-<light|dark>-<n>` are the live preview's
/// layers, `thumb-<system|light|dark|standard|pure>` the choices' pictograms
/// and `screen-<light|dark>` the colour sheet's.
pub fn svg(what: &str, seed: u32, style: ColorStyle, pure_black: bool, floating: bool) -> Option<String> {
    let scheme = |dark: bool, pure: bool| Scheme::of(seed, dark, style, pure);
    let mut parts = what.split('-');
    let (kind, name) = (parts.next()?, parts.next()?);
    let index = || parts.clone().next()?.parse::<usize>().ok().filter(|i| *i < DESTINATIONS);
    let rounded = |top: f64, height: f64, radius: f64, body: String| {
        format!("<clipPath id=\"edge\"><rect y=\"{top}\" width=\"{}\" height=\"{height}\" rx=\"{radius:.3}\"/></clipPath><g clip-path=\"url(#edge)\">{body}</g>", SCREEN.0)
    };
    Some(match kind {
        "page" => document(PHONE, 0.0, &page_at(&scheme(name == "dark", pure_black), PHONE, index()?, "p", 0.0, floating)),
        "bar" => document(PHONE, 0.0, &bar(&scheme(name == "dark", pure_black), PHONE, index()?, "p", floating)),
        "screen" => document(SCREEN, 0.0, &rounded(0.0, SCREEN.1, 16.0 / 0.75, screen(&scheme(name == "dark", pure_black), SCREEN, "p", floating))),
        "thumb" => {
            let body = match name {
                "light" => screen(&scheme(false, false), SCREEN, "p", floating),
                "dark" => screen(&scheme(true, pure_black), SCREEN, "p", floating),
                "standard" => screen(&scheme(true, false), SCREEN, "p", floating),
                "pure" => screen(&scheme(true, true), SCREEN, "p", floating),
                // MiniSplitScreen: the dark one over a diagonal half.
                "system" => {
                    let (w, h) = SCREEN;
                    format!(
                        "{}<clipPath id=\"half\"><path d=\"M{} 0L{w} 0L{w} {h}L{} {h}Z\"/></clipPath><g clip-path=\"url(#half)\">{}</g>",
                        screen(&scheme(false, false), SCREEN, "p", floating),
                        w * 0.7,
                        w * 0.3,
                        screen(&scheme(true, pure_black), SCREEN, "q", floating)
                    )
                }
                "floating" | "docked" | "slide" | "fade" => {
                    // The choice rows follow the window's own colours.
                    let dark = parts.next() == Some("dark");
                    let s = scheme(dark, pure_black);
                    if matches!(name, "slide" | "fade") { switching(&s, SCREEN, name == "fade", floating) } else { screen(&s, SCREEN, "p", floating) }
                }
                _ => return None,
            };
            let top = SCREEN.1 - SHOWN;
            document((SCREEN.0, SHOWN), top, &rounded(top, SHOWN, 8.0 * SHOWN / THUMB_HEIGHT, body))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme_color::DEFAULT_PRIMARY_COLOR;

    #[test]
    fn corners_fit_as_upstream_steps_them() {
        assert_eq!([84.0, 72.0, 42.0, 24.0, 13.9, 11.9].map(fit), [28.0, 24.0, 8.0, 8.0, 4.0, 0.0]);
    }

    #[test]
    fn every_drawing_of_the_theme_page_loads() {
        let mut names: Vec<String> = ["system", "light", "dark", "standard", "pure", "floating-light", "docked-dark", "slide-light", "fade-dark"].iter().map(|n| format!("thumb-{n}")).collect();
        for night in ["light", "dark"] {
            names.push(format!("screen-{night}"));
            for i in 0..DESTINATIONS {
                names.push(format!("page-{night}-{i}"));
                names.push(format!("bar-{night}-{i}"));
            }
        }
        for style in [ColorStyle::Vivid, ColorStyle::Monochrome] {
            for name in &names {
                let text = svg(name, DEFAULT_PRIMARY_COLOR, style, true, false).unwrap();
                let image = slint::Image::load_from_svg_data(text.as_bytes()).unwrap_or_else(|_| panic!("{name}"));
                assert!(image.size().width > 0, "{name}");
            }
        }
        for name in ["page-light-4", "page-light", "thumb-other", "other"] {
            assert!(svg(name, DEFAULT_PRIMARY_COLOR, ColorStyle::Vivid, false, true).is_none(), "{name}");
        }
    }

    #[test]
    fn choices_are_drawn_in_their_own_colours() {
        let of = |name: &str, pure| svg(name, DEFAULT_PRIMARY_COLOR, ColorStyle::Vivid, pure, true).unwrap();
        let background = "<rect width=\"96\" height=\"128\" fill=\"#000000\"/>";
        assert!(of("thumb-pure", false).contains(background));
        assert!(!of("thumb-standard", true).contains(background), "the standard choice ignores the setting");
        assert!(of("thumb-system", true).contains(background), "the dark half follows it");
        assert_ne!(of("bar-light-0", false), of("bar-light-1", false));
        assert_ne!(of("thumb-slide-light", false), of("thumb-fade-light", false));
        assert_ne!(of("bar-light-0", false), svg("bar-light-0", DEFAULT_PRIMARY_COLOR, ColorStyle::Vivid, false, false).unwrap(), "a docked bar");
    }
}
