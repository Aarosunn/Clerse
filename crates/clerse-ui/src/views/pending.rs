//! New Views waiting for their place: a torn-off tab's drop point, or the Add menu's screen
//! centre. The daemon makes a View a moment after the call, so each wait is kept here until
//! its View shows up in the model.

use std::collections::VecDeque;

use clerse_protocol::ViewId;

/// Spots for Views that are not in the model yet, oldest first. Views get ascending ids, so the
/// n-th View newer than `after` is the n-th wait's: picking 3 files queues 3 spots.
#[derive(Debug, Default)]
pub(crate) struct PendingViews {
    /// The newest View id when the first wait was queued (later waits share it).
    after: ViewId,
    /// Top-left in canvas px.
    spots: VecDeque<(f32, f32)>,
}

impl PendingViews {
    /// Queue a spot for the next View; `newest` is the newest View id right now.
    pub(crate) fn push(&mut self, newest: ViewId, x: f32, y: f32) {
        if self.spots.is_empty() {
            self.after = newest;
        }
        self.spots.push_back((x, y));
    }

    /// The waiting spots, so the next one can steer clear of them.
    pub(crate) fn spots(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.spots.iter().copied()
    }

    /// The waits whose View is in the model now (`ids`: every View id), oldest first.
    pub(crate) fn arrived(&mut self, ids: impl Iterator<Item = ViewId>) -> Vec<(ViewId, f32, f32)> {
        let mut new: Vec<ViewId> = ids.filter(|&v| v > self.after).collect();
        new.sort_unstable();
        let mut out = vec![];
        for id in new {
            let Some((x, y)) = self.spots.pop_front() else {
                break;
            };
            self.after = id;
            out.push((id, x, y));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_waits_get_two_views_in_order_and_none_is_lost() {
        let mut p = PendingViews::default();
        p.push(4, 10., 20.);
        p.push(4, 30., 40.);
        assert!(p.arrived([1, 4].into_iter()).is_empty(), "nothing new yet");
        // Only the first View arrived: it takes the first spot, the second wait stays.
        assert_eq!(p.arrived([4, 5].into_iter()), [(5, 10., 20.)]);
        assert_eq!(p.arrived([4, 5, 6].into_iter()), [(6, 30., 40.)]);
        assert!(p.arrived([4, 5, 6].into_iter()).is_empty());
    }

    #[test]
    fn a_wait_queued_after_the_queue_drained_starts_from_the_new_newest() {
        let mut p = PendingViews::default();
        p.push(0, 1., 1.);
        assert_eq!(p.arrived([1].into_iter()).len(), 1);
        p.push(1, 2., 2.);
        assert_eq!(p.arrived([1, 2].into_iter()), [(2, 2., 2.)]);
    }
}
