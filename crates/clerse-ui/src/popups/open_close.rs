#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Shown<K> {
    pub(crate) of: K,
    pub(crate) serial: usize,
    pub(crate) closing: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Follow {
    None,
    Opened,
    Closing(usize),
}

pub(crate) struct OpenClose<K> {
    shown: Option<Shown<K>>,
    serial: usize,
}

impl<K> Default for OpenClose<K> {
    fn default() -> Self {
        Self {
            shown: None,
            serial: 0,
        }
    }
}

impl<K: Copy> OpenClose<K> {
    pub(crate) fn shown(&self) -> Option<Shown<K>> {
        self.shown
    }

    pub(crate) fn stands(&self) -> bool {
        self.shown.is_some_and(|s| !s.closing)
    }

    pub(crate) fn drop_now(&mut self) {
        self.shown = None;
    }

    pub(crate) fn follow(&mut self, owner: Option<K>, stays: impl FnOnce(K, K) -> bool) -> Follow {
        match (owner, self.shown) {
            (Some(of), Some(s)) if !s.closing && stays(s.of, of) => {
                self.shown = Some(Shown { of, ..s });
                Follow::None
            }
            (Some(of), _) => {
                self.serial += 1;
                self.shown = Some(Shown {
                    of,
                    serial: self.serial,
                    closing: false,
                });
                Follow::Opened
            }
            (None, Some(s)) if !s.closing => {
                self.shown = Some(Shown { closing: true, ..s });
                Follow::Closing(s.serial)
            }
            _ => Follow::None,
        }
    }

    pub(crate) fn gone(&mut self, serial: usize) -> bool {
        if self.shown.is_some_and(|s| s.serial == serial && s.closing) {
            self.shown = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_while_closing_ignores_the_first_close() {
        let mut o = OpenClose::default();
        assert_eq!(o.follow(Some(1), |a, b| a == b), Follow::Opened);
        let s1 = o.shown().unwrap().serial;
        assert_eq!(o.follow(None, |a, b| a == b), Follow::Closing(s1));
        assert!(!o.stands());
        assert_eq!(o.follow(Some(1), |a, b| a == b), Follow::Opened);
        let s2 = o.shown().unwrap().serial;
        assert_ne!(s2, s1);
        assert!(o.stands());
        assert!(!o.gone(s1));
        assert_eq!(
            o.shown(),
            Some(Shown {
                of: 1,
                serial: s2,
                closing: false,
            })
        );
        assert_eq!(o.follow(None, |a, b| a == b), Follow::Closing(s2));
        assert!(!o.gone(s1));
        assert_eq!(
            o.shown(),
            Some(Shown {
                of: 1,
                serial: s2,
                closing: true,
            })
        );
        assert!(o.gone(s2));
        assert_eq!(o.shown(), None);
    }

    #[test]
    fn stays_decides_between_moving_and_opening_anew() {
        let mut o = OpenClose::default();
        assert_eq!(o.follow(Some(1), |_, _| true), Follow::Opened);
        let s1 = o.shown().unwrap().serial;
        assert_eq!(o.follow(Some(2), |_, _| true), Follow::None);
        assert_eq!(
            o.shown(),
            Some(Shown {
                of: 2,
                serial: s1,
                closing: false,
            })
        );
        assert_eq!(o.follow(Some(3), |was, now| was == now), Follow::Opened);
        let s2 = o.shown().unwrap().serial;
        assert_ne!(s2, s1);
        assert_eq!(
            o.shown(),
            Some(Shown {
                of: 3,
                serial: s2,
                closing: false,
            })
        );
        o.drop_now();
        assert_eq!(o.shown(), None);
        assert!(!o.stands());
    }

    #[test]
    fn a_second_look_without_an_owner_starts_no_second_closing() {
        let mut o = OpenClose::default();
        assert_eq!(o.follow(None, |a, b| a == b), Follow::None);
        assert_eq!(o.follow(Some(1), |a, b| a == b), Follow::Opened);
        let s1 = o.shown().unwrap().serial;
        assert_eq!(o.follow(None, |a, b| a == b), Follow::Closing(s1));
        assert_eq!(o.follow(None, |a, b| a == b), Follow::None);
        assert_eq!(
            o.shown(),
            Some(Shown {
                of: 1,
                serial: s1,
                closing: true,
            })
        );
    }
}
