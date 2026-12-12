//! Keep Slint repeater identities stable across snapshots.
use slint::{Model, ModelRc, VecModel};

pub fn sync<T: Clone + PartialEq + 'static>(current: &ModelRc<T>, rows: Vec<T>) -> ModelRc<T> {
    let Some(model) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return ModelRc::new(VecModel::from(rows));
    };
    let old_len = model.row_count();
    let new_len = rows.len();
    for (index, row) in rows.into_iter().enumerate() {
        if index >= old_len {
            model.push(row);
        } else if model.row_data(index).as_ref() != Some(&row) {
            model.set_row_data(index, row);
        }
    }
    for index in (new_len..old_len).rev() {
        model.remove(index);
    }
    current.clone()
}

/// `sync` for a feed whose newest row comes first: a row kept moves down with
/// its own element, so what is selected in it stays with its record.
pub fn sync_feed<T: Clone + PartialEq + 'static, K: PartialEq>(
    current: &ModelRc<T>,
    rows: Vec<T>,
    key: impl Fn(&T) -> K,
) -> ModelRc<T> {
    if let Some(model) = current.as_any().downcast_ref::<VecModel<T>>() {
        let first = model.row_data(0).map(|row| key(&row));
        let added = first.and_then(|first| rows.iter().position(|row| key(row) == first)).unwrap_or(0);
        for (index, row) in rows[..added].iter().enumerate() {
            model.insert(index, row.clone());
        }
    }
    sync(current, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_feed_inserts_newer_rows_above_and_trims_its_tail() {
        let key = |row: &(i32, &str)| row.0;
        let feed = sync_feed(&ModelRc::default(), vec![(2, "b"), (1, "a")], key);
        let next = sync_feed(&feed, vec![(4, "d"), (3, "c"), (2, "b")], key);
        assert_eq!(next, feed);
        assert_eq!(next.iter().collect::<Vec<_>>(), vec![(4, "d"), (3, "c"), (2, "b")]);
        // A filter that drops the top row falls back to the plain sync.
        let filtered = sync_feed(&next, vec![(3, "c")], key);
        assert_eq!(filtered.iter().collect::<Vec<_>>(), vec![(3, "c")]);
    }
    #[test]
    fn updates_preserve_repeater_and_untouched_nested_models() {
        let first = ModelRc::new(VecModel::from(vec![1, 2]));
        let second = ModelRc::new(VecModel::from(vec![3]));
        let groups = ModelRc::new(VecModel::from(vec![first.clone(), second.clone()]));
        let updated_first = sync(&first, vec![1, 4, 5]);
        let updated = sync(&groups, vec![updated_first, second.clone()]);
        assert_eq!(updated, groups);
        assert_eq!(updated.row_data(0).unwrap(), first);
        assert_eq!(updated.row_data(1).unwrap(), second);
        assert_eq!(first.iter().collect::<Vec<_>>(), vec![1, 4, 5]);
        assert_eq!(sync(&first, vec![6]), first);
        assert_eq!(first.iter().collect::<Vec<_>>(), vec![6]);
    }
}
