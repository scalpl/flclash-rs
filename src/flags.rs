//! Render the original Twemoji flag artwork independently of system emoji fonts.
use crate::{flag_assets, AppWindow, FlagIcons};
use slint::ComponentHandle;
use std::{cell::RefCell, collections::HashMap};

fn split(label: &str) -> Option<(String, &str)> {
    let text = label.trim_start();
    let mut chars = text.chars();
    let first = chars.next()?;
    let regional = |c: char| (0x1f1e6..=0x1f1ff).contains(&(c as u32));
    if !regional(first) {
        let code = format!("emoji-{:x}", first as u32);
        flag_assets::svg(&code)?;
        return Some((
            code,
            text[first.len_utf8()..]
                .trim_start_matches('\u{fe0f}')
                .trim_start(),
        ));
    }
    let second = chars.next()?;
    if !regional(second) {
        return None;
    }
    let code: String = [first, second]
        .into_iter()
        .map(|c| char::from_u32(c as u32 - 0x1f1e6 + 'A' as u32).unwrap())
        .collect();
    flag_assets::svg(&code)?;
    Some((
        code,
        text[first.len_utf8() + second.len_utf8()..]
            .trim_start_matches('\u{fe0f}')
            .trim_start(),
    ))
}

pub fn install(window: &AppWindow) {
    let cache = RefCell::new(HashMap::<String, slint::Image>::new());
    window
        .global::<FlagIcons>()
        .on_present(|text| split(&text).is_some());
    window
        .global::<FlagIcons>()
        .on_label(|text| split(&text).map(|(_, label)| label.into()).unwrap_or(text));
    window.global::<FlagIcons>().on_resolve(move |text| {
        let Some((code, _)) = split(&text) else {
            return slint::Image::default();
        };
        cache
            .borrow_mut()
            .entry(code.clone())
            .or_insert_with(|| {
                slint::Image::load_from_svg_data(flag_assets::svg(&code).unwrap())
                    .unwrap_or_default()
            })
            .clone()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_original_flag_sequences_without_changing_names_or_api_keys() {
        for (label, code, text) in [
            ("🇭🇰 香港 01 | 1x HK", "HK", "香港 01 | 1x HK"),
            ("🇯🇵日本", "JP", "日本"),
            (" 🇺🇸 US", "US", "US"),
        ] {
            assert_eq!(split(label), Some((code.into(), text)));
        }
        for label in ["DIRECT", "香港 01", "🇿🇿 unknown", "🇭 incomplete"] {
            assert!(split(label).is_none());
        }
        assert!(flag_assets::svg("HK").unwrap().starts_with(b"<svg"));
        assert_eq!(split("🙂 TAGSS"), Some(("emoji-1f642".into(), "TAGSS")));
        assert_eq!(
            split("Ⓜ️ 微软服务"),
            Some(("emoji-24c2".into(), "微软服务"))
        );
    }
}
