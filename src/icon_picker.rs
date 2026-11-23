//! The icon picker and set preview on the UI thread, from FlClash be847366
//! `lib/views/profiles/custom/icon.dart` (IconPickerView: the current icon,
//! the source bar, the search across sources, SliverIconGrid) and
//! `lib/views/config/icon_sets.dart` (_IconSetPreviewView). The worker's
//! icon sets arrive with each snapshot; the grid is laid out in rows of the
//! width's column count so the list only builds the rows it shows.
use crate::icon_sets::{tile_label, Icon, IconSets, Source};
use crate::{AppWindow, IconGridRow, IconPicker as Global, IconSetRow, IconSource, IconTile};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Default)]
pub struct State {
    sets: Arc<IconSets>,
    /// Some(set id) while a set's preview is open.
    preview: Option<String>,
    group: String,
    value: String,
    source: Option<String>,
    query: String,
    columns: usize,
    open: bool,
}

/// The rows of the grid: headers (search only) and tiles in rows.
pub fn layout(state: &State) -> (Vec<(String, Vec<(Icon, bool, bool)>)>, Vec<Source>, String, String) {
    let columns = state.columns.max(1);
    let records: std::collections::HashSet<&str> = state.sets.records.iter().map(|r| r.url.as_str()).collect();
    let mut rows: Vec<(String, Vec<(Icon, bool, bool)>)> = Vec::new();
    let push = |rows: &mut Vec<_>, icons: Vec<Icon>, recommended: bool| {
        for chunk in icons.chunks(columns) {
            let tiles = chunk
                .iter()
                .map(|i| (i.clone(), i.url == state.value, recommended && records.contains(i.url.as_str())))
                .collect();
            rows.push((String::new(), tiles));
        }
    };
    if let Some(id) = &state.preview {
        let set = state.sets.sets.iter().find(|s| &s.id == id);
        let icons: Vec<Icon> = set
            .map(|s| s.icons.iter().filter(|i| crate::icon_sets::matches_query(i, &state.query)).cloned().collect())
            .unwrap_or_default();
        let empty = if icons.is_empty() { "暂无图标" } else { "" };
        push(&mut rows, icons, false);
        return (rows, Vec::new(), String::new(), empty.into());
    }
    let sources = state.sets.sources(&state.group);
    let query = state.query.trim();
    if !query.is_empty() {
        // _buildSearchSlivers: each source's matches, an image once.
        let mut shown = std::collections::HashSet::new();
        for source in &sources {
            let icons: Vec<Icon> = source
                .icons
                .iter()
                .filter(|i| crate::icon_sets::matches_query(i, query) && shown.insert(i.url.clone()))
                .cloned()
                .collect();
            if !icons.is_empty() {
                rows.push((source.label.clone(), Vec::new()));
                push(&mut rows, icons, source.recommended);
            }
        }
        let empty = if rows.is_empty() { "暂无搜索结果" } else { "" };
        return (rows, sources, String::new(), empty.into());
    }
    // _initialSourceKey: the set holding the current icon, else the first.
    let key = state
        .source
        .clone()
        .filter(|k| sources.iter().any(|s| &s.key == k))
        .or_else(|| {
            (!state.value.is_empty())
                .then(|| sources.iter().find(|s| !s.recommended && s.icons.iter().any(|i| i.url == state.value)))
                .flatten()
                .map(|s| s.key.clone())
        })
        .or_else(|| sources.first().map(|s| s.key.clone()))
        .unwrap_or_default();
    if let Some(source) = sources.iter().find(|s| s.key == key) {
        push(&mut rows, source.icons.clone(), source.recommended);
    }
    let empty = if rows.is_empty() { "暂无图标集，可在「规则与脚本 → 图标集」中添加" } else { "" };
    (rows, sources, key, empty.into())
}

fn apply(window: &AppWindow, state: &State) {
    let global = window.global::<Global>();
    let (rows, sources, key, empty) = layout(state);
    let rows: Vec<IconGridRow> = rows
        .into_iter()
        .map(|(header, tiles)| IconGridRow {
            header: header.into(),
            tiles: ModelRc::new(VecModel::from(
                tiles
                    .into_iter()
                    .map(|(icon, selected, recent)| IconTile {
                        label: tile_label(&icon).into(),
                        url: icon.url.into(),
                        selected,
                        recent,
                    })
                    .collect::<Vec<_>>(),
            )),
        })
        .collect();
    global.set_rows(ModelRc::new(VecModel::from(rows)));
    global.set_sources(ModelRc::new(VecModel::from(
        sources.into_iter().map(|s| IconSource { key: s.key.into(), label: s.label.into() }).collect::<Vec<_>>(),
    )));
    global.set_source(key.into());
    global.set_empty(empty.into());
    global.set_value(state.value.as_str().into());
    let (title, subtitle) = if state.value.is_empty() { Default::default() } else { state.sets.describe(&state.value) };
    global.set_current_title(title.into());
    global.set_current_subtitle(subtitle.into());
    global.set_preview(state.preview.is_some());
    global.set_query(state.query.as_str().into());
    global.set_title(
        match &state.preview {
            Some(id) => state.sets.sets.iter().find(|s| &s.id == id).map(|s| s.name.clone()).unwrap_or_else(|| "图标集".into()),
            None => "图标".into(),
        }
        .into(),
    );
}

pub type Shared = Rc<RefCell<State>>;

pub fn install(window: &AppWindow) -> Shared {
    let state: Shared = Rc::new(RefCell::new(State { columns: 6, ..Default::default() }));
    let global = window.global::<Global>();
    let on = |f: fn(&mut State, &str)| {
        let state = state.clone();
        let weak = window.as_weak();
        move |value: SharedString| {
            let Some(window) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            f(&mut state, &value);
            if state.open {
                apply(&window, &state);
            }
        }
    };
    global.on_open_preview(on(|s, id| {
        s.preview = Some(id.into());
        s.query.clear();
        s.open = true;
    }));
    global.on_choose_source(on(|s, key| s.source = Some(key.into())));
    global.on_search(on(|s, query| s.query = query.into()));
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_layout(move |columns| {
            let Some(window) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let columns = columns.clamp(1, 64) as usize;
            if state.columns != columns {
                state.columns = columns;
                if state.open {
                    apply(&window, &state);
                }
            }
        });
    }
    // _handleLink's validator.
    global.on_url_issue(|url| {
        let url = url.trim();
        if url.is_empty() {
            return "URL不能为空".into();
        }
        if url.len() > 4096 {
            return "URL长度不能超过 4096".into();
        }
        if crate::group_icons::remote(url) {
            SharedString::new()
        } else {
            "URL格式不正确".into()
        }
    });
    state
}

/// _showIconPicker: the group's name and current icon.
pub fn open(window: &AppWindow, state: &Shared, group: &str, value: &str) {
    let mut state = state.borrow_mut();
    state.preview = None;
    state.group = group.into();
    state.value = value.into();
    state.source = None;
    state.query.clear();
    state.open = true;
    apply(window, &state);
}

/// A snapshot's sets: the 图标集 rows, and an open picker follows them.
pub fn accept(window: &AppWindow, state: &Shared, sets: Arc<IconSets>, updating: &[String]) {
    let rows: Vec<IconSetRow> = sets
        .sets
        .iter()
        .map(|s| IconSetRow {
            id: s.id.as_str().into(),
            name: s.name.as_str().into(),
            cover: s.cover().into(),
            count: compact(s.icons.len()).into(),
            remote: s.is_remote(),
            updating: updating.contains(&s.id),
            url: s.url.as_str().into(),
        })
        .collect();
    let global = window.global::<Global>();
    global.set_sets(crate::ui_models::sync(&global.get_sets(), rows));
    let mut state = state.borrow_mut();
    state.sets = sets;
    if state.open {
        apply(window, &state);
    }
}

/// num.dart compact: 1.2K for the chip.
pub fn compact(n: usize) -> String {
    if n < 1000 {
        n.to_string()
    } else {
        let k = n as f64 / 1000.0;
        let text = format!("{:.1}", k);
        format!("{}K", text.trim_end_matches(".0"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon_sets::{Icon, IconSet};

    fn sets() -> Arc<IconSets> {
        let icons = (0..5).map(|i| Icon { name: format!("Icon_{i}.png"), url: format!("https://e.test/{i}.png") }).collect();
        let mut sets = IconSets::default();
        sets.sets.push(IconSet { id: "a".into(), name: "A".into(), icons: Arc::new(icons), ..Default::default() });
        sets.sets.push(IconSet { id: "b".into(), name: "B".into(), icons: Arc::new(vec![Icon { name: "Netflix.png".into(), url: "https://e.test/n.png".into() }]), ..Default::default() });
        sets.record("https://r.test/Netflix_red.png", 1);
        Arc::new(sets)
    }

    #[test]
    fn the_picker_starts_on_recommended_and_rows_follow_columns() {
        let state = State { sets: sets(), group: "Netflix".into(), columns: 2, open: true, ..Default::default() };
        let (rows, sources, key, empty) = layout(&state);
        assert_eq!(sources.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["推荐", "A", "B"]);
        assert_eq!(key, "recommended");
        assert!(empty.is_empty());
        assert_eq!(rows.len(), 1);
        let urls: Vec<_> = rows[0].1.iter().map(|t| (t.0.url.as_str(), t.2)).collect();
        assert_eq!(urls, [("https://e.test/n.png", false), ("https://r.test/Netflix_red.png", true)]);
    }

    #[test]
    fn the_current_icon_opens_its_set_and_is_selected() {
        let state = State { sets: sets(), group: "Other".into(), value: "https://e.test/3.png".into(), columns: 2, open: true, ..Default::default() };
        let (rows, _, key, _) = layout(&state);
        assert_eq!(key, "a");
        assert_eq!(rows.len(), 3);
        assert!(rows[1].1[1].1);
    }

    #[test]
    fn search_lists_each_source_once_with_headers() {
        let state = State { sets: sets(), group: "Netflix".into(), query: "netflix".into(), columns: 4, open: true, ..Default::default() };
        let (rows, _, _, _) = layout(&state);
        let headers: Vec<_> = rows.iter().filter(|r| !r.0.is_empty()).map(|r| r.0.as_str()).collect();
        assert_eq!(headers, ["推荐"]);
        let state = State { query: "nothing".into(), ..state };
        assert_eq!(layout(&state).3, "暂无搜索结果");
        let state = State { sets: Arc::new(IconSets::default()), columns: 4, ..Default::default() };
        assert!(layout(&state).3.contains("图标集"));
    }

    #[test]
    fn the_preview_shows_one_set_filtered() {
        let state = State { sets: sets(), preview: Some("a".into()), query: "icon 4".into(), columns: 3, open: true, ..Default::default() };
        let (rows, sources, _, _) = layout(&state);
        assert!(sources.is_empty());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1[0].0.url, "https://e.test/4.png");
    }

    #[test]
    fn counts_compact() {
        assert_eq!(compact(999), "999");
        assert_eq!(compact(1000), "1K");
        assert_eq!(compact(1234), "1.2K");
    }
}
