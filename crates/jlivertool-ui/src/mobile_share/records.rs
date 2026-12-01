use crate::views::main_view::{DisplayMessage, RecordEdit, RecordUpdate};
use std::{collections::VecDeque, sync::Arc};

const HISTORY_LIMIT: usize = 32;

/// Each phone's existing state cursor identifies which edits it has seen.
/// No per-client queues; clients that slept past the journal get a fresh snapshot.
#[derive(Clone, Default)]
pub(super) struct Records {
    rows: Arc<Vec<Arc<DisplayMessage>>>,
    expired_through: u64,
    log: VecDeque<(u64, Arc<RecordEdit>)>,
}

impl Records {
    pub fn replace(&mut self, next: Vec<DisplayMessage>, revision: u64) -> bool {
        let old = self.rows.as_slice();
        // When old and new overlap after a front eviction, preserve those rows
        // rather than encoding an entire sliding window as a replacement.
        let trim = next
            .first()
            .and_then(|first| old.iter().position(|r| r.as_ref() == first))
            .unwrap_or(0);
        let kept = &old[trim..];
        let at = kept
            .iter()
            .zip(&next)
            .take_while(|(a, b)| a.as_ref() == *b)
            .count();
        let suffix = kept[at..]
            .iter()
            .rev()
            .zip(next[at..].iter().rev())
            .take_while(|(a, b)| a.as_ref() == *b)
            .count();
        let remove = kept.len() - at - suffix;
        if trim == 0 && remove == 0 && at + suffix == next.len() {
            return false;
        }
        let count = next.len() - at - suffix;
        let insert: Vec<_> = next
            .into_iter()
            .skip(at)
            .take(count)
            .map(Arc::new)
            .collect();
        let rows = Arc::make_mut(&mut self.rows);
        rows.drain(..trim);
        rows.splice(at..at + remove, insert.iter().cloned());
        self.log.push_back((
            revision,
            Arc::new(RecordEdit {
                trim,
                at,
                remove,
                insert,
            }),
        ));
        if self.log.len() > HISTORY_LIMIT {
            self.expired_through = self.log.pop_front().unwrap().0;
        }
        true
    }

    pub fn since(&self, previous: u64) -> Option<RecordUpdate> {
        if previous == 0 || previous < self.expired_through {
            return Some(RecordUpdate::Reset(self.rows.clone()));
        }
        let edits: Vec<_> = self
            .log
            .iter()
            .filter(|(rev, _)| *rev > previous)
            .map(|(_, edit)| edit.clone())
            .collect();
        (!edits.is_empty()).then_some(RecordUpdate::Edits(edits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jlivertool_core::messages::GiftMessage;
    use serde_json::json;

    fn gift(id: usize) -> DisplayMessage {
        let mut gift = GiftMessage::from_raw(
            &json!({"data":{
                "uid":1, "uname":"测试","giftId":1,"giftName":"花"
            }}),
            1,
        )
        .unwrap();
        gift.id = id.to_string();
        gift.timestamp = 1;
        DisplayMessage::Gift(gift)
    }

    fn apply(rows: &mut Vec<Arc<DisplayMessage>>, update: RecordUpdate) {
        match update {
            RecordUpdate::Reset(snapshot) => *rows = (*snapshot).clone(),
            RecordUpdate::Edits(edits) => {
                for edit in edits {
                    rows.drain(..edit.trim);
                    rows.splice(edit.at..edit.at + edit.remove, edit.insert.iter().cloned());
                }
            }
        }
    }

    #[test]
    fn rolling_window_sends_only_new_rows_and_recovers_slow_clients() {
        let mut list = Records::default();
        list.replace((0..500).map(gift).collect(), 2);
        let mut phone = vec![];
        apply(&mut phone, list.since(0).unwrap());
        for i in 1..=40 {
            list.replace((i..500 + i).map(gift).collect(), 2 + i as u64);
            if i == 12 {
                let update = list.since(2).unwrap();
                let RecordUpdate::Edits(edits) = &update else {
                    panic!("expected edits")
                };
                assert_eq!(edits.len(), 12);
                assert!(edits
                    .iter()
                    .all(|e| e.trim == 1 && e.insert.len() == 1 && e.remove == 0));
                apply(&mut phone, update);
                assert!(phone == *list.rows);
            }
        }
        assert!(matches!(list.since(2), Some(RecordUpdate::Reset(_))));
        apply(&mut phone, list.since(14).unwrap());
        assert!(phone == *list.rows);
    }

    #[test]
    fn replay_preserves_reorders_edits_duplicates_and_clears() {
        let mut list = Records::default();
        let mut phone = vec![];
        for (i, ids) in [
            vec![1, 2, 3],
            vec![2, 3],
            vec![3, 2, 2],
            vec![3, 2],
            vec![],
            vec![4],
        ]
        .into_iter()
        .enumerate()
        {
            let revision = i as u64 + 1;
            assert!(list.replace(ids.into_iter().map(gift).collect(), revision));
            apply(&mut phone, list.since(revision - 1).unwrap());
            assert!(phone == *list.rows);
        }
        assert!(!list.replace(vec![gift(4)], 7));
        let mut changed = gift(4);
        if let DisplayMessage::Gift(g) = &mut changed {
            g.archived = true;
        }
        assert!(list.replace(vec![changed], 7));
        apply(&mut phone, list.since(6).unwrap());
        assert!(phone == *list.rows);
    }
}
