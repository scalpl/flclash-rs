//! The theme page's pure black, font and text size items, from FlClash
//! be847366 `lib/views/theme.dart` (_PureBlackItem, _FontFamilyItem,
//! _TextScaleFactorItem), `lib/views/font_family.dart`,
//! `lib/common/system_fonts.dart` (sortFontFamilies) and
//! `models/config.dart:ThemeProps / TextScale`, `common/constant.dart`
//! (minTextScale / maxTextScale).
//!
//! Adaptations: the colours are this app's fixed palette, so pure black
//! darkens its dark page and steps the cards up from black instead of
//! deriving them from a Material scheme.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

pub const MIN_TEXT_SCALE: f64 = 0.8;
pub const MAX_TEXT_SCALE: f64 = 1.4;
const STEP: f64 = 0.05;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub pure_black: bool,
    /// None: the default font.
    pub font_family: Option<String>,
    /// TextScale.enable: false follows the system's text size.
    pub text_scale_enable: bool,
    pub text_scale: f64,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { pure_black: false, font_family: None, text_scale_enable: false, text_scale: 1.0 }
    }
}

/// A slider position on the 5% steps between the bounds.
fn snap(scale: f64) -> f64 {
    let steps = ((scale.clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE) - MIN_TEXT_SCALE) / STEP).round();
    ((MIN_TEXT_SCALE + steps * STEP) * 100.0).round() / 100.0
}

impl Appearance {
    pub fn validate(&self) -> Result<()> {
        if !(MIN_TEXT_SCALE..=MAX_TEXT_SCALE).contains(&self.text_scale) || !self.text_scale.is_finite() {
            bail!("文字缩放必须在 80% 到 140% 之间");
        }
        if self.font_family.as_ref().is_some_and(|f| f.trim().is_empty() || f.chars().count() > 128) {
            bail!("无效的字体");
        }
        Ok(())
    }

    /// The scale the window uses: the custom one, or the system's text
    /// size clamped to the bounds (systemTextScaleOf).
    pub fn effective_scale(&self, system: f64) -> f64 {
        if self.text_scale_enable {
            self.text_scale
        } else {
            system.clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE)
        }
    }

    pub fn edit(&self, key: &str, value: &str) -> Result<Self> {
        let mut next = self.clone();
        match key {
            "pure-black" => next.pure_black = value == "true",
            "font-family" => next.font_family = Some(value.trim().to_string()).filter(|v| !v.is_empty()),
            "text-scale-enable" => next.text_scale_enable = value == "true",
            "text-scale" => {
                let scale: f64 = value.trim().parse().map_err(|_| anyhow::anyhow!("无效的文字缩放"))?;
                next.text_scale = snap(scale);
            }
            _ => bail!("未知的主题设置"),
        }
        next.validate()?;
        Ok(next)
    }
}

/// sortFontFamilies: trimmed, no hidden (`.`) or vertical (`@`) names,
/// one per case-insensitive name, sorted case-insensitively.
pub fn sort_font_families(families: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<String> = families
        .into_iter()
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty() && !f.starts_with('.') && !f.starts_with('@'))
        .filter(|f| seen.insert(f.to_lowercase()))
        .collect();
    out.sort_by_key(|f| f.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_snap_and_bound_the_scale() {
        let a = Appearance::default();
        assert_eq!(a.effective_scale(1.5), 1.4);
        assert_eq!(a.effective_scale(0.5), 0.8);
        let a = a.edit("text-scale-enable", "true").unwrap().edit("text-scale", "1.234").unwrap();
        assert_eq!(a.text_scale, 1.25);
        assert_eq!(a.effective_scale(1.0), 1.25);
        assert_eq!(a.edit("text-scale", "9").unwrap().text_scale, 1.4);
        assert!(a.edit("text-scale", "big").is_err());
        assert_eq!(a.edit("font-family", " Segoe UI ").unwrap().font_family.as_deref(), Some("Segoe UI"));
        assert_eq!(a.edit("font-family", "").unwrap().font_family, None);
        assert!(a.edit("pure-black", "true").unwrap().pure_black);
    }

    #[test]
    fn font_families_sort_like_upstream() {
        let list = sort_font_families(["b".into(), " A ".into(), "a".into(), ".Hidden".into(), "@Vert".into(), "".into()]);
        assert_eq!(list, ["A", "b"]);
    }
}
