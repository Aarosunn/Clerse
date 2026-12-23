use clerse_protocol::ViewId;

#[derive(Debug, Default)]
pub(crate) struct PendingViews {
    after: ViewId,
    waits: usize,
}

impl PendingViews {
    pub(crate) fn push(&mut self, newest: ViewId) {
        if self.waits == 0 {
            self.after = newest;
        }
        self.waits += 1;
    }

    pub(crate) fn refused(&mut self, n: usize) {
        self.waits -= n.min(self.waits);
    }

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
