//! The narrow window's dashboard cards: FlClash v0.9.5
//! `models/config.dart` (DashboardWidget's saved list, its legacy names and
//! defaults) and `views/dashboard/edit.dart` (what an edit saves). The
//! cards themselves are `ui/app.slint` MobileCard. The wide window's third
//! row is v0.9.6 `dashboardSlots`: four of five cards, each replaced in place.
//!
//! The VPN switch is Android's: it keeps its place in the saved list, as
//! upstream keeps the cards a platform cannot show, and is never shown.
use crate::{AppWindow, CardSort};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

/// The card that cannot be removed.
pub const OUTBOUND: &str = "currentOutbound";
const VPN: &str = "vpnButton";

/// enum DashboardWidget, in the order the addable ones are listed.
const CARDS: [&str; 12] = [
    OUTBOUND, "networkSpeed", "outboundMode", VPN, "networkTakeover", "serviceStatus", "profiles", "proxyGroups", "connectionStats", "intranetIp", "memoryInfo",
    "usageToday",
];
/// dashboardSlotWidgets, and dashboardSlotCount of them shown.
const SLOT_CARDS: [&str; 5] = ["intranetIp", "profiles", "serviceStatus", "memoryInfo", "usageToday"];
const SLOT_COUNT: usize = 4;
const DEFAULT: [&str; 10] = [
    OUTBOUND, "networkSpeed", "outboundMode", VPN, "networkTakeover", "intranetIp", "serviceStatus", "profiles", "proxyGroups", "connectionStats",
];
const LEGACY_DEFAULT: [&str; 7] = ["networkSpeed", "systemProxyButton", "tunButton", "outboundMode", "networkDetection", "trafficUsage", "intranetIp"];
const RETIRED: [&str; 3] = ["runTime", "overrideDnsButton", "overrideNtpButton"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Cards(Vec<String>);

impl Default for Cards {
    fn default() -> Self {
        Self(DEFAULT.map(String::from).to_vec())
    }
}

impl<'de> Deserialize<'de> for Cards {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::read(&Option::<Vec<serde_json::Value>>::deserialize(d)?.map(|v| {
            v.iter().map(|name| name.as_str().unwrap_or_default().to_string()).collect::<Vec<_>>()
        })))
    }
}

/// _legacyDashboardWidgets over today's names.
fn current(name: &str) -> Option<&'static str> {
    let name = match name {
        "networkDetection" => "intranetIp",
        "outboundModeV2" => "outboundMode",
        "systemProxyButton" | "tunButton" => "networkTakeover",
        "connections" | "requests" | "dnsQueries" => "connectionStats",
        "trafficUsage" => "networkSpeed",
        name => name,
    };
    CARDS.into_iter().find(|c| *c == name)
}

impl Cards {
    /// dashboardWidgetsFromJson.
    pub fn read(names: &Option<Vec<String>>) -> Self {
        let Some(names) = names else { return Self::default() };
        let kept = || names.iter().filter_map(|n| current(n));
        if names.iter().any(|n| n == OUTBOUND) {
            return Self::unique(kept());
        }
        let mut distinct: Vec<&str> = names.iter().map(|n| if n == "outboundModeV2" { "outboundMode" } else { n }).collect();
        distinct.sort_unstable();
        distinct.dedup();
        let untouched = distinct.len() == LEGACY_DEFAULT.len() && LEGACY_DEFAULT.iter().all(|n| distinct.contains(n));
        if untouched || (kept().next().is_none() && !names.iter().all(|n| RETIRED.contains(&n.as_str()))) {
            return Self::default();
        }
        Self::unique(std::iter::once(OUTBOUND).chain(kept()))
    }

    fn unique<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        let mut cards = Vec::<String>::new();
        for name in names {
            if !cards.iter().any(|c| c == name) {
                cards.push(name.into());
            }
        }
        Self(cards)
    }

    pub fn names(&self) -> &[String] {
        &self.0
    }

    /// The cards this platform shows.
    pub fn shown(&self) -> Vec<String> {
        self.0.iter().filter(|c| *c != VPN).cloned().collect()
    }

    /// _save and _keepingOtherPlatforms: the shown cards as edited, with the
    /// others where they were among the rest.
    pub fn keeping_others(&self, shown: &[String]) -> Self {
        let mut result = Self::unique(std::iter::once(OUTBOUND).filter(|o| !shown.iter().any(|s| s == o)).chain(shown.iter().filter_map(|n| current(n)).filter(|n| *n != VPN))).0;
        let mut at = 0;
        for card in &self.0 {
            if card != VPN {
                if let Some(index) = result.iter().position(|c| c == card) {
                    at = index + 1;
                }
            } else {
                result.insert(at.min(result.len()), card.clone());
                at += 1;
            }
        }
        Self(result)
    }
}

/// appSetting.dashboardSlots: the cards of the wide window's third row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Slots(Vec<String>);

impl Default for Slots {
    fn default() -> Self {
        Self::read(&None)
    }
}

impl<'de> Deserialize<'de> for Slots {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::read(&Option::<Vec<serde_json::Value>>::deserialize(d)?.map(|v| {
            v.iter().map(|name| name.as_str().unwrap_or_default().to_string()).collect::<Vec<_>>()
        })))
    }
}

impl Slots {
    /// dashboardSlotsFromJson: the known ones in their order, filled from the
    /// rest, since the grid has no hole to leave.
    pub fn read(names: &Option<Vec<String>>) -> Self {
        let mut slots = Vec::<String>::new();
        let named = names.iter().flatten().map(String::as_str);
        for name in named.chain(SLOT_CARDS) {
            if SLOT_CARDS.contains(&name) && !slots.iter().any(|s| s == name) {
                slots.push(name.into());
            }
        }
        slots.truncate(SLOT_COUNT);
        Self(slots)
    }

    pub fn names(&self) -> &[String] {
        &self.0
    }

    /// slot_sheet.dart _replace.
    pub fn replacing(&self, slot: usize, card: &str) -> Option<Self> {
        if slot >= self.0.len() || !SLOT_CARDS.contains(&card) || self.0.iter().any(|s| s == card) {
            return None;
        }
        let mut slots = self.0.clone();
        slots[slot] = card.into();
        Some(Self(slots))
    }

    /// DashboardSlotSheet's candidates: the cards no cell shows.
    pub fn candidates(&self) -> Vec<&'static str> {
        SLOT_CARDS.into_iter().filter(|c| !self.0.iter().any(|s| s == c)).collect()
    }
}

/// The wide window's cells and what may replace them.
pub fn apply_slots(window: &AppWindow, slots: &Slots) {
    let list = window.global::<CardSort>();
    let names: Vec<SharedString> = slots.names().iter().map(Into::into).collect();
    if !list.get_slots().iter().eq(names.iter().cloned()) {
        list.set_slots(ModelRc::new(VecModel::from(names)));
    }
    let candidates: Vec<SharedString> = slots.candidates().into_iter().map(Into::into).collect();
    if !list.get_slot_candidates().iter().eq(candidates.iter().cloned()) {
        list.set_slot_candidates(ModelRc::new(VecModel::from(candidates)));
    }
    list.set_slot_services(slots.names().iter().any(|s| s == "serviceStatus"));
}

fn model(list: &CardSort) -> Option<ModelRc<SharedString>> {
    let cards = list.get_cards();
    cards.as_any().is::<VecModel<SharedString>>().then_some(cards)
}

/// What is not shown, and whether services are looked at.
fn refresh(list: &CardSort) {
    let shown: Vec<_> = list.get_cards().iter().collect();
    let addable: Vec<SharedString> = CARDS.iter().filter(|c| **c != VPN && !shown.iter().any(|s| s == *c)).map(|c| (*c).into()).collect();
    list.set_addable(ModelRc::new(VecModel::from(addable)));
    list.set_services(shown.iter().any(|s| s == "serviceStatus"));
}

/// The saved list, unless it is what the editor already shows.
pub fn apply(window: &AppWindow, cards: &Cards) {
    let list = window.global::<CardSort>();
    let shown: Vec<SharedString> = cards.shown().iter().map(Into::into).collect();
    match model(&list) {
        Some(cards) if cards.iter().eq(shown.iter().cloned()) => return,
        Some(cards) => cards.as_any().downcast_ref::<VecModel<SharedString>>().unwrap().set_vec(shown),
        None => list.set_cards(ModelRc::new(VecModel::from(shown))),
    }
    refresh(&list);
}

/// `save` gets the shown cards after every edit.
pub fn install(window: &AppWindow, cards: &Cards, save: impl Fn(Vec<String>) + 'static) {
    let weak = window.as_weak();
    window.global::<CardSort>().on_edit(move |action, card, to| {
        let Some(window) = weak.upgrade() else { return };
        let list = window.global::<CardSort>();
        let Some(held) = model(&list) else { return };
        let cards = held.as_any().downcast_ref::<VecModel<SharedString>>().unwrap();
        let at = cards.iter().position(|c| c == card);
        match (action.as_str(), at) {
            ("add", None) => cards.push(card),
            ("remove", Some(at)) if card != OUTBOUND => {
                cards.remove(at);
            }
            ("move", Some(at)) => {
                let card = cards.remove(at);
                cards.insert((to.max(0) as usize).min(cards.row_count()), card);
            }
            _ => return,
        }
        refresh(&list);
        save(cards.iter().map(Into::into).collect());
    });
    apply(window, cards);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(names: &[&str]) -> Vec<String> {
        Cards::read(&Some(names.iter().map(|n| n.to_string()).collect())).0
    }

    #[test]
    fn saved_lists_read_as_upstream() {
        assert_eq!(Cards::read(&None), Cards::default());
        // A list with the outbound card is today's, kept in its order.
        assert_eq!(read(&["memoryInfo", "currentOutbound", "requests", "dnsQueries", "nothing"]), ["memoryInfo", "currentOutbound", "connectionStats"]);
        // One without it predates it; the old default becomes today's.
        assert_eq!(read(&["trafficUsage", "tunButton", "systemProxyButton"]), ["currentOutbound", "networkSpeed", "networkTakeover"]);
        assert_eq!(read(&["intranetIp", "networkSpeed", "systemProxyButton", "tunButton", "outboundModeV2", "networkDetection", "trafficUsage"]), DEFAULT);
        // Nothing known: the default, unless every card was retired.
        assert_eq!(read(&["nothing"]), DEFAULT);
        assert_eq!(read(&["runTime", "overrideDnsButton"]), ["currentOutbound"]);
        assert_eq!(serde_json::from_str::<Cards>("null").unwrap(), Cards::default());
        assert_eq!(serde_json::from_str::<Cards>(r#"["currentOutbound",3]"#).unwrap().0, ["currentOutbound"]);
        assert_eq!(read(&["currentOutbound", "usageToday"]), ["currentOutbound", "usageToday"]);
    }

    #[test]
    fn slots_read_and_replace_as_upstream() {
        let slots = |names: &[&str]| Slots::read(&Some(names.iter().map(|n| n.to_string()).collect())).0;
        assert_eq!(Slots::default().0, ["intranetIp", "profiles", "serviceStatus", "memoryInfo"]);
        // Known ones keep their order; the rest fill the row from the list.
        assert_eq!(slots(&["usageToday", "memoryInfo"]), ["usageToday", "memoryInfo", "intranetIp", "profiles"]);
        assert_eq!(slots(&["proxyGroups", "profiles", "profiles"]), ["profiles", "intranetIp", "serviceStatus", "memoryInfo"]);
        assert_eq!(serde_json::from_str::<Slots>(r#"["usageToday",1]"#).unwrap().0, ["usageToday", "intranetIp", "profiles", "serviceStatus"]);
        let slots = Slots::default();
        assert_eq!(slots.candidates(), ["usageToday"]);
        assert_eq!(slots.replacing(3, "usageToday").unwrap().0, ["intranetIp", "profiles", "serviceStatus", "usageToday"]);
        // A shown card, an unknown one or a slot past the row changes nothing.
        assert!(slots.replacing(0, "profiles").is_none());
        assert!(slots.replacing(0, "proxyGroups").is_none());
        assert!(slots.replacing(4, "usageToday").is_none());
    }

    #[test]
    fn an_edit_keeps_the_hidden_vpn_card_in_its_place() {
        let cards = Cards::default();
        assert!(!cards.shown().iter().any(|c| c == VPN));
        let names = |v: &[&str]| v.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(cards.keeping_others(&cards.shown()), cards);
        assert_eq!(cards.keeping_others(&names(&["outboundMode", "currentOutbound"])).0, ["outboundMode", "vpnButton", "currentOutbound"]);
        // Its neighbour is gone: it stays behind the card before that.
        assert_eq!(cards.keeping_others(&names(&["currentOutbound", "networkSpeed", "profiles"])).0, ["currentOutbound", "networkSpeed", "vpnButton", "profiles"]);
        // The outbound card cannot be lost, nor an unknown one saved.
        assert_eq!(cards.keeping_others(&names(&["profiles", "x"])).0, ["currentOutbound", "vpnButton", "profiles"]);
    }
}
