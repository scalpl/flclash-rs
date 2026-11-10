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

#[cfg(test)]
mod tests {
    use super::*;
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
