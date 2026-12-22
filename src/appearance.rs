//! The theme page's pure black, font and text size items, from FlClash
//! be847366 `lib/views/theme.dart` (_PureBlackItem, _FontFamilyItem,
//! _TextScaleFactorItem), `lib/views/font_family.dart`,
//! `lib/common/system_fonts.dart` (sortFontFamilies) and
//! `models/config.dart:ThemeProps / TextScale`, `common/constant.dart`
//! (minTextScale / maxTextScale).
//!
//! The theme colour is v0.9.5's `_PrimaryColorItem` (primaryColor,
//! primaryColors, colorStyle; common/migration.dart:_resetThemeColors), its
//! scheme from `crate::theme_color`.
//!
//! v0.9.6 ThemeProps.filledPrefixIcons enables themed tool badges.
//! The text scale preview follows views/theme_text_scale.dart and only
//! commits the user's draft when the slider is released.
use anyhow::{bail, Result};
use crate::theme_color::{parse_hex, ColorStyle, DEFAULT_PRIMARY_COLOR, DEFAULT_PRIMARY_COLORS};
use serde::{Deserialize, Serialize};

/// Swatches kept, beyond which an added colour is refused.
const MAX_PRIMARY_COLORS: usize = 64;

pub const MIN_TEXT_SCALE: f64 = 0.8;
pub const MAX_TEXT_SCALE: f64 = 1.4;
const STEP: f64 = 0.05;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub sidebar_blur: bool,
    pub pure_black: bool,
    pub filled_prefix_icons: bool,
    /// None: the default font.
    pub font_family: Option<String>,
    /// TextScale.enable: false follows the system's text size.
    pub text_scale_enable: bool,
    pub text_scale: f64,
    /// ThemeProps.primaryColor: None follows the system's accent colour.
    pub primary_color: Option<u32>,
    pub primary_colors: Vec<u32>,
    #[serde(deserialize_with = "read_color_style")]
    pub color_style: ColorStyle,
    /// AppSettingProps.sidebarExpanded, floatingNavigationBar and
    /// tabAnimation (fade, or slide), which the theme page sets or shows.
    pub sidebar_expanded: bool,
    pub floating_bar: bool,
    pub tab_fade: bool,
    /// The theme colour steps of database/migration.dart already applied;
    /// a file written before they existed has none.
    #[serde(default)]
    pub color_version: u8,
}

fn read_color_style<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<ColorStyle, D::Error> {
    Ok(ColorStyle::read(&String::deserialize(d)?))
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            sidebar_blur: false,
            pure_black: false,
            filled_prefix_icons: false,
            font_family: None,
            text_scale_enable: false,
            text_scale: 1.0,
            primary_color: Some(DEFAULT_PRIMARY_COLOR),
            primary_colors: DEFAULT_PRIMARY_COLORS.to_vec(),
            color_style: ColorStyle::Vivid,
            sidebar_expanded: true,
            floating_bar: true,
            tab_fade: true,
            color_version: COLOR_VERSION,
        }
    }
}

/// The theme colour steps of database/migration.dart (v0.9.7): 6
/// _followDefaultColor, 8 _followIconColor and 9 _dropSystemRed. The earlier
/// ones predate this port's colours.
pub const COLOR_VERSION: u8 = 3;
const FORMER_DEFAULT_COLOR: u32 = 0xFF00_7AFF;
const FORMER_DEFAULT_COLORS: [u32; 8] =
    [FORMER_DEFAULT_COLOR, 0xFFCB30E0, 0xFFFF2D55, 0xFFFF383C, 0xFFFF8D28, 0xFFFFCC00, 0xFF34C759, 0xFF8E8E93];
const FORMER_ICON_COLOR: u32 = 0xFFF0_4D13;
const SYSTEM_RED: u32 = 0xFFFF_383C;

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
        if self.primary_colors.len() > MAX_PRIMARY_COLORS {
            bail!("颜色过多");
        }
        Ok(())
    }

    /// Brings colours saved before v0.9.7 along as upstream's migration does.
    pub fn migrate_colors(&mut self) {
        if self.color_version < 1 {
            // _followDefaultColor: themes left at the former defaults follow;
            // the others gain the preset.
            if self.primary_color == Some(FORMER_DEFAULT_COLOR) && self.primary_colors == FORMER_DEFAULT_COLORS {
                self.primary_color = Some(DEFAULT_PRIMARY_COLOR);
            }
            if !self.primary_colors.contains(&DEFAULT_PRIMARY_COLOR) {
                self.primary_colors.insert(0, DEFAULT_PRIMARY_COLOR);
            }
        }
        if self.color_version < 2 {
            // _followIconColor.
            let follow = |c: u32| if c == FORMER_ICON_COLOR { DEFAULT_PRIMARY_COLOR } else { c };
            self.primary_color = self.primary_color.map(follow);
            let mut seen = std::collections::HashSet::new();
            self.primary_colors = self.primary_colors.iter().map(|c| follow(*c)).filter(|c| seen.insert(*c)).collect();
        }
        if self.color_version < 3 {
            // _dropSystemRed.
            let picked = self.primary_color == Some(SYSTEM_RED);
            self.primary_colors.retain(|c| *c != SYSTEM_RED);
            if picked {
                self.primary_color = Some(DEFAULT_PRIMARY_COLOR);
                if !self.primary_colors.contains(&DEFAULT_PRIMARY_COLOR) {
                    self.primary_colors.insert(0, DEFAULT_PRIMARY_COLOR);
                }
            }
        }
        self.color_version = COLOR_VERSION;
    }

    /// The colours at their defaults: the reset button hides (isDefault).
    pub fn colors_are_default(&self) -> bool {
        self.primary_color == Some(DEFAULT_PRIMARY_COLOR)
            && self.primary_colors == DEFAULT_PRIMARY_COLORS
            && self.color_style == ColorStyle::Vivid
    }

    /// The seed the scheme grows from: the chosen colour or the system's.
    pub fn seed(&self, system: Option<u32>) -> u32 {
        self.primary_color.or(system).unwrap_or(DEFAULT_PRIMARY_COLOR)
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
            "filled-prefix-icons" => next.filled_prefix_icons = value == "true",
            "sidebar-blur" => next.sidebar_blur = value == "true",
            "pure-black" => next.pure_black = value == "true",
            "sidebar-expanded" => next.sidebar_expanded = value == "true",
            "floating-bar" => next.floating_bar = value == "true",
            "tab-animation" => next.tab_fade = value == "fade",
            "font-family" => next.font_family = Some(value.trim().to_string()).filter(|v| !v.is_empty()),
            "text-scale-enable" => next.text_scale_enable = value == "true",
            "text-scale" => {
                let scale: f64 = value.trim().parse().map_err(|_| anyhow::anyhow!("无效的文字缩放"))?;
                next.text_scale = snap(scale);
            }
            // _ColorSwatches.onSelect: "" follows the system.
            "primary-color" => {
                next.primary_color = match value {
                    "" => None,
                    hex => Some(color(hex)?),
                };
            }
            // _handleAdd: kept once, and chosen.
            "primary-color-add" => {
                let c = color(value)?;
                if !next.primary_colors.contains(&c) {
                    next.primary_colors.push(c);
                }
                next.primary_color = Some(c);
            }
            // _handleEdit: "OLD NEW"; a colour already kept drops the edited one.
            "primary-color-edit" => {
                let (old, new) = value.split_once(' ').ok_or_else(|| anyhow::anyhow!("无效的颜色"))?;
                let (old, new) = (color(old)?, color(new)?);
                if let Some(index) = next.primary_colors.iter().position(|c| *c == old).filter(|_| old != new) {
                    if next.primary_colors.contains(&new) {
                        next.primary_colors.remove(index);
                    } else {
                        next.primary_colors[index] = new;
                    }
                    if next.primary_color == Some(old) {
                        next.primary_color = Some(new);
                    }
                }
            }
            // _handleDelete: the chosen one falls back to the default blue, if kept.
            "primary-color-delete" => {
                let c = color(value)?;
                next.primary_colors.retain(|x| *x != c);
                if next.primary_color == Some(c) {
                    next.primary_color = next.primary_colors.contains(&DEFAULT_PRIMARY_COLOR).then_some(DEFAULT_PRIMARY_COLOR);
                }
            }
            "color-style" => next.color_style = ColorStyle::from_key(value).ok_or_else(|| anyhow::anyhow!("无效的配色风格"))?,
            // _handleReset.
            "colors-reset" => {
                let d = Self::default();
                next.primary_color = d.primary_color;
                next.primary_colors = d.primary_colors;
                next.color_style = d.color_style;
            }
            _ => bail!("未知的主题设置"),
        }
        next.validate()?;
        Ok(next)
    }
}


fn color(hex: &str) -> Result<u32> {
    parse_hex(hex).ok_or_else(|| anyhow::anyhow!("无效的颜色"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_colors_follow_upstream_migrations() {
        let old = |color: u32, colors: &[u32]| {
            let mut a: Appearance = serde_json::from_value(serde_json::json!({"primary_color": color, "primary_colors": colors})).unwrap();
            assert_eq!(a.color_version, 0, "a file without the field has no steps applied");
            a.migrate_colors();
            (a.primary_color.unwrap(), a.primary_colors, a.color_version)
        };
        // Untouched former defaults follow the new ones exactly.
        assert_eq!(old(FORMER_DEFAULT_COLOR, &FORMER_DEFAULT_COLORS), (DEFAULT_PRIMARY_COLOR, DEFAULT_PRIMARY_COLORS.to_vec(), COLOR_VERSION));
        // A chosen colour stays; the preset joins in front, system red goes.
        let (color, colors, _) = old(0xFF34C759, &FORMER_DEFAULT_COLORS);
        assert_eq!(color, 0xFF34C759);
        assert_eq!(colors[0], DEFAULT_PRIMARY_COLOR);
        assert!(!colors.contains(&SYSTEM_RED));
        // System red picked: back to the default.
        assert_eq!(old(SYSTEM_RED, &[SYSTEM_RED, 0xFF123456]).0, DEFAULT_PRIMARY_COLOR);
        // v0.9.6's orange-red follows the icon colour without a duplicate.
        assert_eq!(old(FORMER_ICON_COLOR, &[FORMER_ICON_COLOR, 0xFF123456]), (DEFAULT_PRIMARY_COLOR, vec![DEFAULT_PRIMARY_COLOR, 0xFF123456], COLOR_VERSION));
        // A new file starts at the current steps and is left alone.
        let mut a = Appearance::default();
        a.primary_color = Some(FORMER_DEFAULT_COLOR);
        a.migrate_colors();
        assert_eq!(a.primary_color, Some(FORMER_DEFAULT_COLOR));
    }

    #[test]
    fn colors_add_edit_delete_and_reset_as_upstream() {
        let a = Appearance::default();
        assert!(a.colors_are_default());
        let a = a.edit("primary-color", "").unwrap();
        assert_eq!(a.primary_color, None);
        assert_eq!(a.seed(Some(0xFF112233)), 0xFF112233);
        assert_eq!(a.seed(None), DEFAULT_PRIMARY_COLOR);
        let a = a.edit("primary-color-add", "123456").unwrap();
        assert_eq!((a.primary_color, a.primary_colors.len()), (Some(0xFF123456), 9));
        // Adding a kept one only chooses it.
        let b = a.edit("primary-color-add", "#F44847").unwrap();
        assert_eq!((b.primary_color, b.primary_colors.len()), (Some(DEFAULT_PRIMARY_COLOR), 9));
        let a = a.edit("primary-color-edit", "123456 654321").unwrap();
        assert_eq!((a.primary_color, a.primary_colors[8]), (Some(0xFF654321), 0xFF654321));
        // Edited into one kept: the edited one goes.
        let a = a.edit("primary-color-edit", "654321 34C759").unwrap();
        assert_eq!((a.primary_color, a.primary_colors.len()), (Some(0xFF34C759), 8));
        let a = a.edit("primary-color-delete", "34C759").unwrap();
        assert_eq!(a.primary_color, Some(DEFAULT_PRIMARY_COLOR));
        let a = a.edit("primary-color-delete", "F44847").unwrap().edit("primary-color", "FF2D55").unwrap();
        let a = a.edit("primary-color-delete", "FF2D55").unwrap();
        assert_eq!(a.primary_color, None);
        let a = a.edit("color-style", "monochrome").unwrap();
        assert_eq!(a.color_style, ColorStyle::Monochrome);
        assert!(a.edit("color-style", "x").is_err());
        assert!(a.edit("primary-color", "nope").is_err());
        assert!(a.edit("colors-reset", "").unwrap().colors_are_default());
        // Older files: no colour fields, or the old style names.
        let old: Appearance = serde_json::from_str(r#"{"pure_black":true}"#).unwrap();
        assert!(old.colors_are_default());
        let old: Appearance = serde_json::from_str(r#"{"color_style":"tonalSpot","primary_color":null}"#).unwrap();
        assert_eq!((old.color_style, old.primary_color), (ColorStyle::Soft, None));
    }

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
        assert!(!a.filled_prefix_icons);
        let filled = a.edit("filled-prefix-icons", "true").unwrap();
        assert!(filled.filled_prefix_icons);
        assert_eq!(filled.edit("filled-prefix-icons", "false").unwrap(), a);
        assert!(a.edit("pure-black", "true").unwrap().pure_black);
        assert!(a.sidebar_expanded && a.floating_bar && a.tab_fade);
        assert!(!a.edit("sidebar-expanded", "false").unwrap().sidebar_expanded);
        assert!(!a.edit("floating-bar", "false").unwrap().floating_bar);
        assert!(!a.edit("tab-animation", "slide").unwrap().tab_fade);
        assert!(serde_json::from_str::<Appearance>("{}").unwrap().sidebar_expanded);
    }
}
