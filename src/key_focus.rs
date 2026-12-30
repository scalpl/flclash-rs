//! Prism c661c80 lib/focus*.dart and Flutter's reading-order traversal: where
//! Tab and the arrow keys take the focus. The controls are ui/focus.slint's.
//!
//! Slint knows Tab only, and walks into what a scrim covers. Both keys go
//! through one list here: the controls of the topmost popup, or of the window,
//! that the pointer could reach as well.

use i_slint_core::item_tree::ParentItemTraversalMode;
use slint::ComponentHandle;
use slint::private_unstable_api::re_exports::{
    Clip, Flickable, FocusReason, FocusScope, ItemRc, LogicalRect, TextInput, TouchArea, WindowInner,
};

use crate::{AppWindow, KeyFocus};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Rect {
    fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
    fn contains(&self, other: &Rect) -> bool {
        const SLACK: f32 = 0.5;
        self.left <= other.left + SLACK
            && self.top <= other.top + SLACK
            && self.right >= other.right - SLACK
            && self.bottom >= other.bottom - SLACK
    }
    fn cut(&self, by: &Rect) -> Rect {
        Rect {
            left: self.left.max(by.left),
            top: self.top.max(by.top),
            right: self.right.min(by.right),
            bottom: self.bottom.min(by.bottom),
        }
    }
    fn center(&self) -> (f32, f32) {
        ((self.left + self.right) / 2.0, (self.top + self.bottom) / 2.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    fn vertical(self) -> bool {
        matches!(self, Direction::Up | Direction::Down)
    }
}

/// One place the focus can rest, as the choice of the next one sees it.
#[derive(Clone, Copy, Debug)]
struct Spot {
    rect: Rect,
    /// Its scroll view, 0 for none.
    region: usize,
    /// False when it has to be scrolled to first.
    on_screen: bool,
}

/// focus_traversal.dart _isAhead.
fn is_ahead(from: &Rect, rect: &Rect, direction: Direction) -> bool {
    let (x, y) = rect.center();
    match direction {
        Direction::Up => y <= from.top,
        Direction::Down => y >= from.bottom,
        Direction::Left => x <= from.left,
        Direction::Right => x >= from.right,
    }
}

/// _nearestInDirection: the control's own scroll view first, then whatever is
/// on screen; in its band by distance, and past the band by the offset.
fn nearest(from: &Spot, spots: &[Spot], direction: Direction) -> Option<usize> {
    let along = |rect: &Rect| {
        match direction {
            Direction::Up => from.rect.top - rect.bottom,
            Direction::Down => rect.top - from.rect.bottom,
            Direction::Left => from.rect.left - rect.right,
            Direction::Right => rect.left - from.rect.right,
        }
        .max(0.0)
    };
    let across = |rect: &Rect| {
        let (a, b) = (from.rect.center(), rect.center());
        if direction.vertical() { (a.0 - b.0).abs() } else { (a.1 - b.1).abs() }
    };
    let in_band = |rect: &Rect| {
        if direction.vertical() {
            rect.right > from.rect.left && rect.left < from.rect.right
        } else {
            rect.bottom > from.rect.top && rect.top < from.rect.bottom
        }
    };
    let pick = |own: bool, banded: bool| {
        spots
            .iter()
            .enumerate()
            .filter(|(_, spot)| if own { spot.region == from.region } else { spot.on_screen })
            .filter(|(_, spot)| is_ahead(&from.rect, &spot.rect, direction) && in_band(&spot.rect) == banded)
            .min_by(|(_, a), (_, b)| {
                let key = |rect: &Rect| {
                    if banded { (along(rect), across(rect)) } else { (across(rect), along(rect)) }
                };
                let (a, b) = (key(&a.rect), key(&b.rect));
                a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
            })
            .map(|(index, _)| index)
    };
    // Up and down stay in the column of pages; left and right cross to the
    // sidebar beside the control before they leave its row.
    if direction.vertical() {
        pick(true, true).or_else(|| pick(false, true)).or_else(|| pick(true, false))
    } else {
        pick(true, true).or_else(|| pick(false, true)).or_else(|| pick(false, false))
    }
}

fn window_rect(item: &ItemRc) -> Rect {
    let geometry: LogicalRect = item.geometry();
    let origin = item.map_to_window(geometry.origin);
    Rect {
        left: origin.x,
        top: origin.y,
        right: origin.x + geometry.size.width,
        bottom: origin.y + geometry.size.height,
    }
}

/// What shows of an item, or of the scroll view it waits in; None when it is
/// hidden. The flag is whether the item itself shows.
fn shown(item: &ItemRc) -> Option<(Rect, bool)> {
    let mut rect = window_rect(item);
    if rect.is_empty() {
        return None;
    }
    let mut on_screen = true;
    let mut parent = item.parent_item(ParentItemTraversalMode::StopAtPopups);
    while let Some(ancestor) = parent {
        let scrolls = ancestor.downcast::<Flickable>().is_some();
        if scrolls || ancestor.downcast::<Clip>().is_some_and(|clip| clip.as_pin_ref().clip()) {
            let edge = window_rect(&ancestor);
            let cut = rect.cut(&edge);
            if edge.is_empty() || (cut.is_empty() && !scrolls) {
                return None;
            }
            on_screen &= !cut.is_empty();
            rect = if cut.is_empty() { edge } else { cut };
        }
        parent = ancestor.parent_item(ParentItemTraversalMode::StopAtPopups);
    }
    Some((rect, on_screen))
}

/// The nearest scroll view around an item, told apart by its place.
fn region(item: &ItemRc) -> Option<ItemRc> {
    let mut parent = item.parent_item(ParentItemTraversalMode::StopAtPopups);
    while let Some(ancestor) = parent {
        if ancestor.downcast::<Flickable>().is_some() {
            return Some(ancestor);
        }
        parent = ancestor.parent_item(ParentItemTraversalMode::StopAtPopups);
    }
    None
}

fn takes_focus(item: &ItemRc) -> bool {
    if let Some(scope) = item.downcast::<FocusScope>() {
        let scope = scope.as_pin_ref();
        return scope.enabled() && scope.focus_on_tab_navigation();
    }
    item.downcast::<TextInput>().is_some_and(|input| input.as_pin_ref().enabled())
}

/// Every item of the topmost popup, or of the window, in drawing order.
fn items(window: &WindowInner) -> Vec<ItemRc> {
    let tree = window.active_popups().last().map(|popup| popup.component.clone());
    let root = ItemRc::new_root(tree.unwrap_or_else(|| window.component()));
    let mut all = vec![root.clone()];
    loop {
        let next = all[all.len() - 1].next_focus_item();
        // The walk ends where it began; the bound is for a tree that changed.
        if next == root || all.len() > 200_000 {
            return all;
        }
        all.push(next);
    }
}

struct Stops {
    items: Vec<ItemRc>,
    spots: Vec<Spot>,
    /// How many stops come before the focused item, and that item's own.
    before: usize,
    current: Option<usize>,
    /// The focused item is an action inside this stop, which Tab passes by.
    inside: Option<usize>,
    /// Per stop, the first such action drawn in it.
    actions: Vec<Option<ItemRc>>,
}

/// SkipTraversalFocusNode: takes the focus, but is no stop of its own.
fn is_action(item: &ItemRc) -> bool {
    item.downcast::<FocusScope>().is_some_and(|scope| {
        let scope = scope.as_pin_ref();
        scope.enabled() && !scope.focus_on_tab_navigation()
    })
}

fn stops(window: &WindowInner) -> Stops {
    let focused = window.focus_item.borrow().upgrade();
    let all = items(window);
    let covers: Vec<(usize, Rect)> = all
        .iter()
        .enumerate()
        .filter(|(_, item)| item.downcast::<TouchArea>().is_some_and(|touch| touch.as_pin_ref().enabled()))
        .filter_map(|(at, item)| shown(item).filter(|(_, on_screen)| *on_screen).map(|(rect, _)| (at, rect)))
        .collect();
    let mut regions: Vec<ItemRc> = Vec::new();
    let mut found = Stops { items: Vec::new(), spots: Vec::new(), before: 0, current: None, inside: None, actions: Vec::new() };
    for (at, item) in all.iter().enumerate() {
        let is_focused = focused.as_ref() == Some(item);
        if is_focused {
            found.before = found.items.len();
        }
        if !takes_focus(item) {
            // Inside a control only: a sheet's own scope holds controls instead.
            if let Some(card) = found.spots.len().checked_sub(1).filter(|_| is_action(item)) {
                let rect = window_rect(item);
                if !rect.is_empty() && found.spots[card].rect.contains(&rect) {
                    found.actions[card].get_or_insert_with(|| item.clone());
                    if is_focused {
                        found.inside = Some(card);
                    }
                }
            }
            continue;
        }
        let Some((rect, on_screen)) = shown(item) else {
            continue;
        };
        // What the pointer cannot reach through a later area, a scrim above
        // all, the keys do not either.
        if !is_focused && covers.iter().any(|(over, cover)| *over > at && cover.contains(&rect)) {
            continue;
        }
        let region = region(item).map_or(0, |view| {
            regions.iter().position(|known| *known == view).unwrap_or_else(|| {
                regions.push(view);
                regions.len() - 1
            }) + 1
        });
        if is_focused {
            found.current = Some(found.items.len());
        }
        found.spots.push(Spot { rect: window_rect(item), region, on_screen });
        found.items.push(item.clone());
        found.actions.push(None);
    }
    found
}

fn take(window: &WindowInner, item: &ItemRc) {
    window.set_focus_item(item, true, FocusReason::TabNavigation);
}

/// Tab and Shift+Tab, round and round.
pub fn step(window: &slint::Window, forward: bool) -> bool {
    let window = WindowInner::from_pub(window);
    let stops = stops(window);
    let count = stops.items.len();
    if count == 0 {
        return false;
    }
    let next = match (stops.current, forward) {
        (Some(at), true) => (at + 1) % count,
        (None, true) => stops.before % count,
        (_, false) => (stops.before + count - 1) % count,
    };
    take(window, &stops.items[next]);
    true
}

/// An arrow from the focused control. From a place that is no control, such as
/// a sheet that only listens for Escape, the first one lands on a control.
pub fn go(window: &slint::Window, direction: Option<Direction>) -> bool {
    let window = WindowInner::from_pub(window);
    let stops = stops(window);
    // card.dart _enterActionOnRight: right goes into the card, to its action
    // or its first control, and left comes back out.
    match (stops.current, stops.inside, direction) {
        (Some(at), _, Some(Direction::Right)) => {
            if let Some(action) = &stops.actions[at] {
                // Slint hands a focus from Tab on past what Tab passes by.
                window.set_focus_item(action, true, FocusReason::Programmatic);
                return true;
            }
            let card = stops.spots[at].rect;
            if stops.spots.get(at + 1).is_some_and(|spot| card.contains(&spot.rect) && !spot.rect.contains(&card)) {
                take(window, &stops.items[at + 1]);
                return true;
            }
        }
        (None, Some(card), Some(Direction::Left) | None) => {
            take(window, &stops.items[card]);
            return true;
        }
        _ => {}
    }
    let next = match (stops.current.or(stops.inside), direction) {
        (Some(at), Some(direction)) => {
            let others: Vec<usize> = (0..stops.spots.len()).filter(|other| *other != at).collect();
            let spots: Vec<Spot> = others.iter().map(|other| stops.spots[*other]).collect();
            nearest(&stops.spots[at], &spots, direction).map(|found| others[found])
        }
        (Some(_), None) => return true,
        (None, _) => (!stops.items.is_empty()).then(|| stops.before % stops.items.len()),
    };
    let Some(next) = next else {
        return false;
    };
    take(window, &stops.items[next]);
    true
}

/// Whether anything has the focus, and whether it is a text field.
pub fn focused(window: &slint::Window) -> (bool, bool) {
    let item = WindowInner::from_pub(window).focus_item.borrow().upgrade();
    let text = item.as_ref().is_some_and(|item| item.downcast::<TextInput>().is_some());
    (item.is_some_and(|item| item.is_visible()), text)
}

/// Where the focused control is, for previews: left, top, width, height.
pub fn place(window: &slint::Window) -> Option<(f32, f32, f32, f32)> {
    let rect = window_rect(&WindowInner::from_pub(window).focus_item.borrow().upgrade()?);
    Some((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top))
}

/// Whether a menu or a sheet is open, for previews.
pub fn popup(window: &slint::Window) -> bool {
    !WindowInner::from_pub(window).active_popups().is_empty()
}

/// Which of the stops has the focus, for previews.
pub fn order(window: &slint::Window) -> Option<usize> {
    stops(WindowInner::from_pub(window)).current
}

pub fn install(window: &AppWindow) {
    let weak = window.as_weak();
    window.global::<KeyFocus>().on_move(move |to| {
        let Some(window) = weak.upgrade() else {
            return false;
        };
        let direction = match to.as_str() {
            "up" => Some(Direction::Up),
            "down" => Some(Direction::Down),
            "left" => Some(Direction::Left),
            "right" => Some(Direction::Right),
            _ => None,
        };
        go(window.window(), direction)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(left: f32, top: f32, width: f32, height: f32, region: usize) -> Spot {
        let rect = Rect { left, top, right: left + width, bottom: top + height };
        Spot { rect, region, on_screen: true }
    }

    #[test]
    fn arrows_take_the_nearest_control_in_the_band() {
        let from = spot(200.0, 100.0, 100.0, 40.0, 0);
        let spots = [
            spot(200.0, 300.0, 100.0, 40.0, 0),
            spot(210.0, 160.0, 40.0, 40.0, 0),
            spot(500.0, 150.0, 40.0, 40.0, 0),
            spot(320.0, 100.0, 40.0, 40.0, 0),
        ];
        assert_eq!(nearest(&from, &spots, Direction::Down), Some(1));
        assert_eq!(nearest(&from, &spots, Direction::Right), Some(3));
        assert_eq!(nearest(&from, &spots, Direction::Up), None);
    }

    #[test]
    fn left_crosses_to_the_sidebar_and_down_does_not() {
        let from = spot(300.0, 100.0, 100.0, 40.0, 1);
        let sidebar = [spot(0.0, 96.0, 200.0, 44.0, 2), spot(0.0, 400.0, 200.0, 44.0, 2)];
        assert_eq!(nearest(&from, &sidebar, Direction::Left), Some(0));
        assert_eq!(nearest(&from, &sidebar, Direction::Down), None);
    }

    #[test]
    fn the_own_list_scrolls_before_the_focus_leaves_it() {
        let from = spot(300.0, 500.0, 100.0, 40.0, 1);
        let mut below = spot(300.0, 560.0, 100.0, 40.0, 1);
        below.on_screen = false;
        let bar = spot(300.0, 545.0, 100.0, 10.0, 0);
        assert_eq!(nearest(&from, &[bar, below], Direction::Down), Some(1));
        below.region = 2;
        assert_eq!(nearest(&from, &[bar, below], Direction::Down), Some(0));
        assert_eq!(nearest(&from, &[below], Direction::Down), None);
    }
}
