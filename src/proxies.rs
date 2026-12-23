//! Port of FlClash common/compute.dart and views/proxies/{list,common}.dart.
use crate::{store::Settings, GroupRow, NodeRow};
use serde_json::Value;
use slint::Model;
use std::collections::HashSet;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Preferences {
    style: String,
    sort: String,
    density: String,
    size: String,
    icon: String,
    hide_timeouts: bool,
}
impl Preferences {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            style: s.proxy_layout.clone(),
            sort: s.proxy_sort.clone(),
            density: s.proxy_density.clone(),
            size: s.proxy_card.clone(),
            icon: s.proxy_icon.clone(),
            hide_timeouts: s.hide_timeouts,
        }
    }
    pub fn restore(self, s: &mut Settings) -> anyhow::Result<()> {
        if !["列表", "标签页", "折叠分组"].contains(&self.style.as_str())
            || !["默认", "延迟", "名称"].contains(&self.sort.as_str())
            || !["宽松", "标准", "紧凑"].contains(&self.density.as_str())
            || !["宽松", "标准", "紧凑"].contains(&self.size.as_str())
            || !["色块", "纯图标", "隐藏"].contains(&self.icon.as_str())
        {
            anyhow::bail!("备份的代理显示设置无效");
        }
        s.proxy_layout = self.style;
        s.proxy_sort = self.sort;
        s.proxy_density = self.density;
        s.proxy_card = self.size;
        s.proxy_icon = self.icon;
        s.hide_timeouts = self.hide_timeouts;
        Ok(())
    }
}

pub struct Group {
    pub name: String,
    pub kind: String,
    pub now: String,
    pub count: i32,
    pub expanded: bool,
    pub selectable: bool,
    pub initial: String,
    /// The group's `icon`: an http(s) URL or inline base64.
    pub icon: String,
    pub nodes: Vec<NodeRow>,
}
/// v0.9.6 navigationItemsState: the absence of the first core response
/// must not be mistaken for an initialized profile with no visible groups.
pub fn show_in_navigation(mode: &str, has_profiles: bool, shown: Option<usize>) -> bool {
    mode != "direct" && shown.map_or(has_profiles, |count| count > 0)
}

pub fn groups(all: &Value, mode: &str, order: &[String]) -> Vec<String> {
    if mode == "direct" {
        return Vec::new();
    }
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |name: &str| {
        if all[name]["all"].is_array()
            && (mode == "global"
                || (name != "GLOBAL" && all[name]["hidden"].as_bool() != Some(true)))
            && seen.insert(name.to_owned())
        {
            names.push(name.to_owned());
        }
    };
    if mode == "global" {
        push("GLOBAL");
    }
    for name in order {
        push(name);
    }
    for name in all["GLOBAL"]["all"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        push(name);
    }
    for name in all
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| name.as_str())
    {
        push(name);
    }
    names
}

pub fn selectable(kind: &str) -> bool {
    matches!(
        kind.to_ascii_lowercase().as_str(),
        "selector" | "urltest" | "fallback" | "smart"
    )
}
pub fn computed(kind: &str) -> bool {
    matches!(kind.to_ascii_lowercase().as_str(), "urltest" | "fallback" | "smart")
}
fn state(all: &Value, name: &str) -> (Option<u64>, bool) {
    let mut name = name;
    let mut seen = HashSet::new();
    let mut group = false;
    while seen.insert(name) && seen.len() < 32 {
        let node = &all[name];
        if node["all"].is_array() {
            group = true;
            if let Some(now) = node["now"].as_str().filter(|s| !s.is_empty()) {
                name = now;
                continue;
            }
        }
        return (
            node["history"]
                .as_array()
                .and_then(|h| h.last())
                .and_then(|h| h["delay"].as_u64()),
            group,
        );
    }
    (None, group)
}
/// v0.9.6 common/proxy_index.dart. A frame stores positions, never full
/// node rows or delay data. The worker resets it when replacing the source.
type Positions = std::collections::HashMap<String, Vec<usize>>;

#[derive(Default)]
pub struct SearchCache {
    source: Vec<String>,
    stack: Vec<(String, Positions)>,
}

fn member_names<'a>(all: &'a Value, group: &str) -> &'a [Value] {
    all[group]["all"].as_array().map_or(&[], Vec::as_slice)
}

fn matches_terms(all: &Value, name: &str, terms: &[&str]) -> bool {
    let normalized = name.to_lowercase();
    let mut kind = None;
    terms.iter().all(|&term| {
        normalized.contains(term)
            || kind.get_or_insert_with(|| all[name]["type"].as_str().unwrap_or("").to_lowercase()).contains(term)
    })
}

fn matching_positions<'a>(names: &'a [Value], base: Option<&[usize]>, mut test: impl FnMut(&'a str) -> bool) -> Vec<usize> {
    let matches = |&i: &usize| names.get(i).and_then(Value::as_str).is_some_and(&mut test);
    match base {
        Some(indices) => indices.iter().copied().filter(matches).collect(),
        None => (0..names.len()).filter(matches).collect(),
    }
}

pub fn matching_names<'a>(all: &'a Value, group: &str, positions: Option<&[usize]>) -> Vec<&'a str> {
    let names = member_names(all, group);
    match positions {
        Some(indices) => indices.iter().filter_map(|&i| names[i].as_str()).collect(),
        None => names.iter().filter_map(Value::as_str).collect(),
    }
}

pub fn group_query(all: &Value, group: &str, text: &str) -> Option<Vec<usize>> {
    (!text.trim().is_empty()).then(|| {
        let query = text.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        matching_positions(member_names(all, group), None, |name| matches_terms(all, name, &terms))
    })
}

pub fn displayed_group<'a>(preferred: &'a str, groups: &'a [String], hits: Option<&Positions>) -> &'a str {
    match hits {
        Some(rows) if !rows.contains_key(preferred) => groups
            .iter()
            .find(|name| rows.contains_key(*name))
            .map_or("", String::as_str),
        _ => preferred,
    }
}

impl SearchCache {
    pub fn filter(&mut self, all: &Value, groups: &[String], text: &str) -> Option<&Positions> {
        let query = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        if query.is_empty() {
            return None;
        }
        if self.source != groups {
            self.source = groups.to_vec();
            self.stack.clear();
        }
        while self.stack.last().is_some_and(|(prefix, _)| !query.starts_with(prefix)) {
            self.stack.pop();
        }
        if !self.stack.last().is_some_and(|(previous, _)| previous == &query) {
            let base = self.stack.last().map(|(_, rows)| rows);
            let mut found = Positions::new();
            // Repeated memberships share the same proxy. Borrow names only
            // for this query so a refreshed source cannot retain stale hits.
            let mut seen = std::collections::HashMap::new();
            let terms: Vec<_> = query.split_whitespace().collect();
            let mut test = |name| {
                if groups.len() == 1 {
                    return matches_terms(all, name, &terms);
                }
                *seen.entry(name).or_insert_with(|| matches_terms(all, name, &terms))
            };
            for group in groups {
                let prior = base.and_then(|rows| rows.get(group));
                if base.is_some() && prior.is_none() {
                    continue;
                }
                let indices = matching_positions(member_names(all, group), prior.map(Vec::as_slice), &mut test);
                if !indices.is_empty() {
                    found.insert(group.clone(), indices);
                }
            }
            if self.stack.len() == 16 {
                self.stack.remove(0);
            }
            self.stack.push((query, found));
        }
        self.stack.last().map(|(_, rows)| rows)
    }
}

pub fn nodes(all: &Value, group: &str, settings: &Settings, query: &str) -> Vec<NodeRow> {
    nodes_impl(all, group, settings, group_query(all, group, query).as_deref(), None, None, None, false)
}
#[cfg(test)]
pub fn nodes_with_delays(
    all: &Value,
    group: &str,
    settings: &Settings,
    query: &str,
    delays: &crate::delay::State,
    pending: Option<&str>,
) -> Vec<NodeRow> {
    nodes_impl(all, group, settings, group_query(all, group, query).as_deref(), Some(delays), pending, None, false)
}
pub fn nodes_with_context(
    all: &Value,
    group: &str,
    settings: &Settings,
    positions: Option<&[usize]>,
    delays: &crate::delay::State,
    pending: Option<&str>,
    fixed: Option<&str>,
    custom: bool,
) -> Vec<NodeRow> {
    nodes_impl(all, group, settings, positions, Some(delays), pending, fixed, custom)
}
fn nodes_impl(
    all: &Value,
    group: &str,
    settings: &Settings,
    positions: Option<&[usize]>,
    delays: Option<&crate::delay::State>,
    pending: Option<&str>,
    fixed: Option<&str>,
    custom: bool,
) -> Vec<NodeRow> {
    let resolved = |name: &str, stable: bool| {
        if let Some(d) = delays {
            d.delay(all, name, group, stable)
        } else {
            let (v, g) = state(all, name);
            (v.map(|n| if n == 0 { -1 } else { n as i64 }), g)
        }
    };

    let current = if computed(all[group]["type"].as_str().unwrap_or("")) {
        None
    } else {
        pending
    }
    .unwrap_or_else(|| all[group]["now"].as_str().unwrap_or(""));
    let mut names = matching_names(all, group, positions);
    if settings.hide_timeouts {
        let filtered: Vec<_> = names
            .iter()
            .copied()
            .filter(|name| {
                if *name == current || all[*name]["all"].is_array() {
                    return true;
                }
                let kind = all[*name]["type"].as_str().unwrap_or("");
                if [
                    "Reject",
                    "RejectDrop",
                    "Pass",
                    "PassRule",
                    "Rematch",
                    "Compatible",
                    "Dns",
                ]
                .iter()
                .any(|s| kind.eq_ignore_ascii_case(s))
                {
                    return true;
                }
                resolved(name, true).0.is_none_or(|v| v > 0)
            })
            .collect();
        if !filtered.is_empty() {
            names = filtered;
        }
    }
    match settings.proxy_sort.as_str() {
        "名称" => names.sort(),
        "延迟" => names.sort_by_key(|name| {
            let (delay, group) = resolved(name, true);
            let value = delay.unwrap_or(0);
            (
                if value > 0 {
                    0
                } else if value == 0 {
                    1
                } else if value == -1 {
                    2
                } else {
                    3
                },
                value,
                !group,
            )
        }),
        _ => {}
    }
    names
        .into_iter()
        .map(|name| {
            let (delay, _) = resolved(name, false);
            NodeRow {
                pinned: computed(all[group]["type"].as_str().unwrap_or(""))
                    && pending
                        .or(fixed)
                        .unwrap_or_else(|| all[group]["fixed"].as_str().unwrap_or(""))
                        == name,
                can_pin: computed(all[group]["type"].as_str().unwrap_or("")),
                importable: !all[name]["all"].is_array()
                    && !crate::configuration::RESERVED.contains(&name)
                    && (!custom
                        || all[name]["providerName"]
                            .as_str()
                            .or_else(|| all[name]["provider-name"].as_str())
                            .is_some_and(|s| !s.is_empty())),
                name: name.into(),
                kind: all[name]["type"].as_str().unwrap_or("—").into(),
                delay: crate::delay::label(delay).into(),
                phase: delays
                    .map(|d| d.phase(&d.context.resolve(all, name, group).0))
                    .unwrap_or("")
                    .into(),
                selected: name == current,
            }
        })
        .collect()
}
pub fn columns(width: f32, density: &str) -> usize {
    let base = (width / 250.0).ceil().max(2.0) as usize;
    match density {
        "宽松" => base.saturating_sub(1).max(1),
        "紧凑" => base + 1,
        _ => base,
    }
}
pub fn extent(size: &str) -> f32 {
    match size {
        "宽松" => 113.0,
        "紧凑" => 74.0,
        _ => 94.0,
    }
}
pub fn group_columns(width: f32, style: &str) -> usize {
    if style == "折叠分组" {
        1
    } else {
        ((width + 16.0) / (360.0 + 16.0)).floor().clamp(1.0, 3.0) as usize
    }
}
pub fn position_groups(
    mut groups: Vec<GroupRow>,
    width: f32,
    style: &str,
    density: &str,
    size: &str,
) -> (Vec<GroupRow>, f32) {
    let group_columns = group_columns(width, style);
    let group_width = (width - 16.0 * (group_columns - 1) as f32) / group_columns as f32;
    let cols = columns(group_width - 20.0, density);
    let mut offsets = vec![0.0f32; group_columns];
    for (i, group) in groups.iter_mut().enumerate() {
        let col = i % group_columns;
        group.column = col as i32;
        group.top = offsets[col];
        group.columns = cols as i32;
        group.height = if group.expanded {
            68.0 + (group.nodes.row_count().div_ceil(cols).max(1)) as f32 * extent(size) + 10.0
        } else {
            64.0
        };
        offsets[col] += group.height + 16.0;
    }
    (groups, offsets.into_iter().fold(0.0, f32::max))
}
#[cfg(test)]
mod tests {
    #[test]
    fn proxy_navigation_uses_profiles_only_until_groups_arrive() {
        assert!(show_in_navigation("rule", true, None));
        assert!(!show_in_navigation("rule", false, None));
        assert!(!show_in_navigation("direct", true, None));
        assert!(!show_in_navigation("rule", true, Some(0)));
        assert!(show_in_navigation("global", false, Some(1)));
        assert!(!show_in_navigation("direct", true, Some(1)));
    }

    #[test]
    fn computed_pins_are_separate_from_live_selection_and_local_import_eligibility() {
        let all = serde_json::json!({"g":{"type":"URLTest","now":"a","fixed":"b","all":["a","b","DIRECT","nested"]},"a":{"type":"Shadowsocks"},"b":{"type":"Shadowsocks","providerName":"subscription"},"DIRECT":{"type":"Direct"},"nested":{"type":"Selector","all":["a"]}});
        let settings = Settings::default();
        let delays = crate::delay::State::default();
        let rows = nodes_with_context(&all, "g", &settings, None, &delays, None, None, true);
        assert!(rows[0].selected && !rows[0].pinned && !rows[0].importable);
        assert!(!rows[1].selected && rows[1].pinned && rows[1].importable);
        assert!(!rows[2].importable && !rows[3].importable);
        let rows = nodes_with_context(
            &all,
            "g",
            &settings,
            None,
            &delays,
            Some("a"),
            Some("b"),
            false,
        );
        assert!(rows[0].selected && rows[0].pinned && rows[0].importable);
        assert!(!rows[1].pinned);
        let rows = nodes_with_context(
            &all,
            "g",
            &settings,
            None,
            &delays,
            Some(""),
            Some("b"),
            false,
        );
        assert!(rows.iter().all(|r| !r.pinned));
    }
    #[test]
    fn pending_selector_highlights_without_changing_computed_actual_route() {
        let mut all = serde_json::json!({"g":{"type":"Selector","now":"a","all":["a","b"]},"a":{"type":"Direct"},"b":{"type":"Reject"}});
        let settings = Settings::default();
        let delays = crate::delay::State::default();
        let rows = nodes_with_delays(&all, "g", &settings, "", &delays, Some("b"));
        assert!(!rows[0].selected && rows[1].selected);
        assert_eq!(all["g"]["now"], "a");
        all["g"]["type"] = "URLTest".into();
        let rows = nodes_with_delays(&all, "g", &settings, "", &delays, Some("b"));
        assert!(rows[0].selected && !rows[1].selected);
    }
    use super::*;
    use serde_json::json;
    #[test]
    fn shared_members_keep_per_group_positions_during_typing_and_refresh() {
        let mut all = serde_json::json!({});
        let names: Vec<_> = (0..2000).map(|n| format!("香港 Tokyo {n:04}")).collect();
        for name in &names {
            all[name] = serde_json::json!({"type":"Shadowsocks"});
        }
        let groups: Vec<_> = (0..20).map(|n| format!("group-{n}")).collect();
        for (i, group) in groups.iter().enumerate() {
            let mut members = names.clone();
            members.rotate_left(i * 97);
            all[group] = serde_json::json!({"all": members});
        }
        let queries = ["t", "to", "tok", "tok 1", "tok 19", "tok 19 sha", "tok 19", "香港 02", "no-match"];
        let start = std::time::Instant::now();
        let expected: Vec<_> = queries.iter().map(|query| {
            groups.iter().filter_map(|g| {
                let hits = group_query(&all, g, query)?;
                (!hits.is_empty()).then(|| (g.clone(), hits))
            }).collect::<Positions>()
        }).collect();
        let direct = start.elapsed();
        let mut cache = SearchCache::default();
        let start = std::time::Instant::now();
        for (query, rows) in queries.iter().zip(&expected) {
            assert_eq!(cache.filter(&all, &groups, query), Some(rows));
        }
        eprintln!("proxy-bench direct={direct:?} cached={:?}", start.elapsed());
        all[&groups[0]]["all"] = serde_json::json!(["no-match"]);
        cache = SearchCache::default();
        assert_eq!(cache.filter(&all, &groups, "no-match").unwrap()[&groups[0]], [0]);
    }

    #[test]
    fn search_narrows_and_restores_groups_in_source_order() {
        let all = json!({
            "A":{"all":["Tokyo","Paris"]}, "B":{"all":["Paris"]},
            "Tokyo":{"type":"Shadowsocks"}, "Paris":{"type":"Shadowsocks"}
        });
        let mut groups = vec!["B".to_string(), "A".to_string()];
        let mut cache = SearchCache::default();
        let rows = cache.filter(&all, &groups, "shadow").unwrap();
        assert_eq!(rows["A"], [0, 1]);
        assert_eq!(displayed_group("C", &groups, Some(rows)), "B");
        let rows = cache.filter(&all, &groups, " SHADOW   tok ").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows["A"], [0]);
        assert_eq!(displayed_group("B", &groups, Some(rows)), "A");
        assert!(cache.filter(&all, &groups, "shadow tokz").unwrap().is_empty());
        assert_eq!(cache.filter(&all, &groups, "shadow").unwrap().len(), 2);
        assert_eq!(cache.stack.len(), 1);
        groups.reverse();
        let rows = cache.filter(&all, &groups, "shadow").unwrap();
        assert_eq!(displayed_group("C", &groups, Some(rows)), "A");
        for n in 1..25 {
            cache.filter(&all, &groups, &"x".repeat(n));
        }
        assert_eq!(cache.stack.len(), 16);
        assert!(cache.filter(&all, &groups, "  ").is_none());
    }

    #[test]
    fn timeout_filter_keeps_selected_groups_unprobed_and_rejects_like_upstream() {
        let all = json!({"g":{"now":"selected","all":["selected","failed","unknown","REJECT","nested","fast"]},"selected":{"type":"Shadowsocks","history":[{"delay":0}]},"failed":{"type":"Shadowsocks","history":[{"delay":0}]},"unknown":{"type":"Shadowsocks"},"REJECT":{"type":"Reject","history":[{"delay":0}]},"nested":{"all":["failed"],"now":"failed"},"fast":{"type":"Shadowsocks","history":[{"delay":20}]}});
        let settings = Settings {
            hide_timeouts: true,
            proxy_sort: "延迟".into(),
            ..Default::default()
        };
        let rows = nodes(&all, "g", &settings, "");
        assert_eq!(rows[0].name, "fast");
        assert!(!rows.iter().any(|n| n.name == "failed"));
        for name in ["selected", "unknown", "REJECT", "nested"] {
            assert!(rows.iter().any(|n| n.name == name));
        }
        assert_eq!(columns(800.0, "标准"), 4);
        assert_eq!(columns(800.0, "宽松"), 3);
        assert_eq!(columns(800.0, "紧凑"), 5);
    }
}
