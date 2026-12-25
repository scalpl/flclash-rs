//! animated_entries.dart on a form's rows: a row added unfolds and one taken
//! out folds away among those that stay, each on a clock of its own.
use crate::ProxyFormRow;
use slint::{Model, ModelRc, VecModel};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

/// commonDuration.
const MOVE: f32 = 0.3;

struct Entry {
    id: String,
    /// Where the row stands between folded and shown.
    at: f32,
    leaving: bool,
}
impl Entry {
    fn end(&self) -> f32 {
        if self.leaving { 0.0 } else { 1.0 }
    }
}
#[derive(Default)]
struct State {
    entries: Vec<Entry>,
    last: Option<Instant>,
}
#[derive(Default)]
pub struct FormRows {
    model: Rc<VecModel<ProxyFormRow>>,
    state: Rc<RefCell<State>>,
    timer: Rc<slint::Timer>,
}

fn ids(rows: &[ProxyFormRow]) -> Vec<String> {
    let mut seen = HashMap::new();
    rows.iter()
        .map(|row| {
            let id = format!("{}\n{}\n{}", row.kind, row.key, row.title);
            let nth = seen.entry(id.clone()).and_modify(|n| *n += 1).or_insert(0);
            format!("{id}\n{nth}")
        })
        .collect()
}
/// EntryTransition: the size eases throughout, the fade takes the second half.
fn fold(row: &mut ProxyFormRow, at: f32) {
    let size = if at < 0.5 { 4.0 * at.powi(3) } else { 1.0 - (2.0 - 2.0 * at).powi(3) / 2.0 };
    row.folded = 1.0 - size;
    row.faded = 1.0 - ((at - 0.5) * 2.0).clamp(0.0, 1.0);
}

impl FormRows {
    pub fn model(&self) -> ModelRc<ProxyFormRow> {
        ModelRc::from(self.model.clone())
    }
    /// `opened`: another entry's form, whose rows stand there at once.
    /// `rebuilt`: values moved beside the edited one, so a field whose own
    /// text may have left its binding is made again.
    pub fn show(&self, next: Vec<ProxyFormRow>, opened: bool, rebuilt: bool) {
        let next_ids = ids(&next);
        let mut state = self.state.borrow_mut();
        if !opened && !rebuilt && state.entries.len() == next.len() && state.entries.iter().all(|e| !e.leaving) {
            // Keep values current too, for any row the view re-creates; an
            // edited field's own text binding is already detached.
            for (i, mut row) in next.into_iter().enumerate() {
                let Some(old) = self.model.row_data(i) else { continue };
                (row.folded, row.faded) = (old.folded, old.faded);
                if old != row {
                    self.model.set_row_data(i, row);
                }
            }
            state.entries.iter_mut().zip(next_ids).for_each(|(e, id)| e.id = id);
            return;
        }
        let known: HashSet<&String> = next_ids.iter().collect();
        let kept: Vec<&String> = state.entries.iter().map(|e| &e.id).filter(|id| known.contains(id)).collect();
        let mut order = next_ids.iter();
        let ordered = kept.iter().all(|id| order.any(|other| other == *id));
        if opened || !ordered || kept.is_empty() || !crate::motion::enabled() {
            self.timer.stop();
            state.entries = next_ids.into_iter().map(|id| Entry { id, at: 1.0, leaving: false }).collect();
            self.model.set_vec(next);
            return;
        }
        // keepLeaving: what left stays ahead of the row that followed it.
        let mut place = 0;
        for (mut row, id) in next.into_iter().zip(next_ids) {
            if let Some(found) = state.entries.iter().position(|e| e.id == id) {
                state.entries[place..found].iter_mut().for_each(|e| e.leaving = true);
                place = found;
                state.entries[place].leaving = false;
                fold(&mut row, state.entries[place].at);
                let old = self.model.row_data(place).unwrap_or_default();
                if old.value != row.value && matches!(row.kind.as_str(), "text" | "number" | "secret" | "list" | "map" | "toggle" | "choice") {
                    self.model.remove(place);
                    self.model.insert(place, row);
                } else if old != row {
                    self.model.set_row_data(place, row);
                }
            } else {
                fold(&mut row, 0.0);
                state.entries.insert(place, Entry { id, at: 0.0, leaving: false });
                self.model.insert(place, row);
            }
            place += 1;
        }
        state.entries[place..].iter_mut().for_each(|e| e.leaving = true);
        if !self.timer.running() {
            state.last = Some(Instant::now());
            let (model, state, timer) = (self.model.clone(), self.state.clone(), Rc::downgrade(&self.timer));
            self.timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
                let mut state = state.borrow_mut();
                let now = Instant::now();
                let t = state.last.replace(now).map_or(0.0, |last| (now - last).as_secs_f32());
                if !step(&model, &mut state.entries, t / MOVE) {
                    timer.upgrade().inspect(|timer| timer.stop());
                }
            });
        }
    }
}
/// Moves every row on; whether any still has a way to go.
fn step(model: &VecModel<ProxyFormRow>, entries: &mut Vec<Entry>, by: f32) -> bool {
    for i in (0..entries.len()).rev() {
        let entry = &mut entries[i];
        if entry.at != entry.end() {
            entry.at = if entry.leaving { entry.at - by } else { entry.at + by }.clamp(0.0, 1.0);
            if let Some(mut row) = model.row_data(i) {
                fold(&mut row, entry.at);
                model.set_row_data(i, row);
            }
        }
        if entry.leaving && entry.at == 0.0 {
            entries.remove(i);
            model.remove(i);
        }
    }
    entries.iter().any(|e| e.at != e.end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, value: &str) -> ProxyFormRow {
        ProxyFormRow { kind: "text".into(), key: key.into(), value: value.into(), ..Default::default() }
    }
    fn shown(rows: &FormRows) -> String {
        rows.model.iter().map(|r| format!("{}{} ", r.key, r.value)).collect()
    }

    #[test]
    fn rows_fold_in_and_out_among_those_that_stay() {
        crate::motion::enable_for_test();
        let rows = FormRows::default();
        rows.show(vec![row("a", "1"), row("b", "2"), row("c", "3")], true, true);
        assert!(rows.model.iter().all(|r| r.folded == 0.0 && r.faded == 0.0));
        rows.show(vec![row("a", "1"), row("c", "4"), row("d", "5")], false, true);
        assert_eq!(shown(&rows), "a1 b2 c4 d5 ", "b is on its way out");
        assert_eq!(rows.model.row_data(3).unwrap().folded, 1.0);
        let state = &mut rows.state.borrow_mut().entries;
        assert!(step(&rows.model, state, 0.25));
        let (out, new) = (rows.model.row_data(1).unwrap(), rows.model.row_data(3).unwrap());
        assert!(out.folded > 0.0 && out.folded < 0.1 && out.faded == 0.5 && new.faded == 1.0);
        while step(&rows.model, state, 0.25) {}
        assert_eq!(shown(&rows), "a1 c4 d5 ");
        assert!(rows.model.iter().all(|r| r.folded == 0.0 && r.faded == 0.0));
    }

    #[test]
    fn a_row_taken_back_while_leaving_returns_and_a_new_order_just_stands() {
        crate::motion::enable_for_test();
        let rows = FormRows::default();
        rows.show(vec![row("a", "1"), row("b", "2")], true, true);
        rows.show(vec![row("a", "1")], false, true);
        step(&rows.model, &mut rows.state.borrow_mut().entries, 0.25);
        rows.show(vec![row("a", "1"), row("b", "9")], false, true);
        assert_eq!(shown(&rows), "a1 b9 ");
        assert!(rows.model.row_data(1).unwrap().faded > 0.0, "from where it stood");
        rows.show(vec![row("b", "9"), row("a", "1")], false, true);
        assert_eq!(shown(&rows), "b9 a1 ");
        assert!(rows.model.iter().all(|r| r.folded == 0.0));
    }
}
