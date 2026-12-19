//! New Views made from a menu, waiting to come in: the daemon makes a View a moment after the
//! call, so each wait is kept here until its View shows up in the model.

use clerse_protocol::ViewId;

/// Views asked for and not in the model yet. Views get ascending ids, so the n-th View newer
/// than `after` is the n-th wait's.
#[derive(Debug, Default)]
pub(crate) struct PendingViews {
    /// The newest View id when the first wait was queued (later waits share it).
    after: ViewId,
    waits: usize,
}

impl PendingViews {
    /// Wait for the next View; `newest` is the newest View id right now.
    pub(crate) fn push(&mut self, newest: ViewId) {
        if self.waits == 0 {
            self.after = newest;
        }
        self.waits += 1;
    }

    /// The daemon refused `n` creates: their Views never come, so as many waits go (otherwise
    /// a later View would be taken for one of them).
    pub(crate) fn refused(&mut self, n: usize) {
        self.waits -= n.min(self.waits);
    }

    /// The waits whose View is in the model now (`ids`: every View id), oldest first; each is
    /// reported once.
    pub(crate) fn arrived(&mut self, ids: impl Iterator<Item = ViewId>) -> Vec<ViewId> {
        let mut new: Vec<ViewId> = ids.filter(|&v| v > self.after).collect();
        new.sort_unstable();
        new.truncate(self.waits);
        if let Some(&last) = new.last() {
            self.after = last;
        }
        self.waits -= new.len();
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_waits_get_two_views_in_order_and_each_once() {
        let mut p = PendingViews::default();
        p.push(4);
        p.push(4);
        assert!(p.arrived([1, 4].into_iter()).is_empty(), "nothing new yet");
        assert_eq!(p.arrived([4, 5].into_iter()), [5]);
        assert_eq!(p.arrived([4, 5, 6].into_iter()), [6]);
        assert!(
            p.arrived([4, 5, 6, 7].into_iter()).is_empty(),
            "no wait left"
        );
    }

    #[test]
    fn a_refused_create_gives_up_its_wait() {
        let mut p = PendingViews::default();
        p.push(4);
        p.refused(1);
        assert!(
            p.arrived([4, 5].into_iter()).is_empty(),
            "5 is someone else's"
        );
        p.push(5);
        assert_eq!(p.arrived([4, 5, 6].into_iter()), [6]);
        p.refused(3);
        assert!(
            p.arrived([7].into_iter()).is_empty(),
            "more refusals than waits is harmless"
        );
    }
}
