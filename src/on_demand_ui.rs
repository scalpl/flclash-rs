//! views/config/on_demand.dart: the excluded SSIDs as a list to select
//! (itemsProvider), select all, delete, add or edit, and the location
//! consent row. Edits go to the worker as the `on-demand` tool action.
use crate::on_demand::{Permission, Status};
use crate::AppWindow;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::BTreeSet;

#[derive(Default)]
struct Page {
    ssids: Vec<String>,
    selected: BTreeSet<String>,
}

thread_local! {
    static STATE: RefCell<Page> = RefCell::new(Page::default());
}

fn render(window: &AppWindow, page: &Page) {
    let rows: Vec<crate::MitmHostRow> = page
        .ssids
        .iter()
        .enumerate()
        .map(|(index, ssid)| crate::MitmHostRow { text: ssid.as_str().into(), index: index as i32, selected: page.selected.contains(ssid), ..Default::default() })
        .collect();
    window.set_on_demand_rows(ModelRc::new(VecModel::from(rows)));
    window.set_on_demand_selected(page.selected.len() as i32);
}

/// The saved list and the worker's status from a snapshot.
pub fn set(window: &AppWindow, ssids: &[String], status: &Status) {
    STATE.with(|state| {
        let mut page = state.borrow_mut();
        if page.ssids != ssids {
            page.ssids = ssids.to_vec();
            let kept: BTreeSet<String> = page.selected.iter().filter(|s| ssids.contains(s)).cloned().collect();
            page.selected = kept;
            render(window, &page);
        }
    });
    window.set_on_demand_permission(status.permission.key().into());
    window.set_on_demand_suspended(status.suspended);
    if window.get_on_demand_prompt() != status.prompt as i32 {
        window.set_on_demand_prompt(status.prompt as i32);
    }
}

pub fn install(window: &AppWindow) {
    let weak = window.as_weak();
    window.on_on_demand(move |kind, a, b| {
        let Some(window) = weak.upgrade() else { return SharedString::new() };
        let mut result = String::new();
        STATE.with(|state| {
            let mut page = state.borrow_mut();
            match kind.as_str() {
                "toggle" => {
                    if let Some(ssid) = a.parse::<usize>().ok().and_then(|i| page.ssids.get(i)).cloned() {
                        if !page.selected.remove(&ssid) {
                            page.selected.insert(ssid);
                        }
                    }
                }
                // _handleSelectAll.
                "select-all" => {
                    let all: BTreeSet<String> = page.ssids.iter().cloned().collect();
                    page.selected = if all.is_subset(&page.selected) { BTreeSet::new() } else { all };
                }
                "clear" => page.selected.clear(),
                // _handleDelete: no confirmation upstream.
                "delete" => {
                    let gone: Vec<String> = page.selected.iter().cloned().collect();
                    page.selected.clear();
                    window.invoke_tool_action("on-demand".into(), "delete".into(), gone.join("\n").into(), "".into(), "".into());
                }
                // The InputDialog: a: the SSID edited ("" when adding), b: the text.
                "save" => {
                    let editing = (!a.is_empty()).then_some(a.as_str());
                    match crate::on_demand::check(b.as_str(), &page.ssids, editing) {
                        Ok(_) if editing == Some(b.as_str()) => {}
                        Ok(_) => {
                            let (key, value) = match editing {
                                Some(old) => ("edit", format!("{old}\n{b}")),
                                None => ("add", b.to_string()),
                            };
                            window.invoke_tool_action("on-demand".into(), key.into(), value.into(), "".into(), "".into());
                        }
                        Err(error) => result = error.to_string(),
                    }
                }
                "move" => {
                    if let (Ok(from), Ok(to)) = (a.parse::<usize>(), b.parse::<usize>()) {
                        if from < page.ssids.len() && to < page.ssids.len() {
                            window.invoke_tool_action("on-demand".into(), "move".into(), format!("{from} {to}").into(), "".into(), "".into());
                        }
                    }
                }
                _ => {}
            }
            render(&window, &page);
        });
        result.into()
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn permission_keys_match_the_page() {
        use super::Permission;
        assert_eq!([Permission::Granted.key(), Permission::Denied.key(), Permission::PermanentlyDenied.key()], ["granted", "denied", "permanently-denied"]);
    }
}
