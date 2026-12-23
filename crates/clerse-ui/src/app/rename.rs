use crate::canvas::scene::{Win, WinId};

#[derive(Debug, Clone, PartialEq)]
pub struct Rename {
    pub win: WinId,
    old: String,
}

impl Rename {
    pub fn start(w: &Win) -> Option<Self> {
        can_rename(w).then(|| Rename {
            win: w.id,
            old: w.title.clone(),
        })
    }

    pub fn named(win: WinId, old: &str) -> Self {
        Rename {
            win,
            old: old.to_string(),
        }
    }

    pub fn finish(self, typed: Option<&str>) -> Option<String> {
        let t = typed?.trim();
        (!t.is_empty() && t != self.old).then(|| t.to_string())
    }
}

pub fn can_rename(w: &Win) -> bool {
    (!w.folded || w.pane.is_some()) && w.stack.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::{Body, Rect, WinKind};

    fn win(kind: WinKind, branch: Option<&str>) -> Win {
        Win {
            branch: branch.map(str::to_string),
            pane: (kind == WinKind::Thread).then_some(match branch {
                Some("main") => crate::chat::pane::WindowKind::Chat,
                _ => crate::chat::pane::WindowKind::Branch,
            }),
            ..Win::new(
                1,
                kind,
                "Old name",
                Rect {
                    x: 0.,
                    y: 0.,
                    w: 1.,
                    h: 1.,
                },
                Body::Empty,
            )
        }
    }

    #[test]
    fn only_branches_and_viewers_open_a_field() {
        assert!(Rename::start(&win(WinKind::Thread, Some("per-tool"))).is_some());
        assert!(Rename::start(&win(WinKind::Diff, None)).is_some());
        let mut f = win(WinKind::Note, None);
        f.folded = true;
        assert!(Rename::start(&f).is_none());
        let mut s = win(WinKind::Note, None);
        s.stack = Some(1);
        assert!(Rename::start(&s).is_none(), "stack members stay put");
    }

    #[test]
    fn enter_saves_the_trimmed_text() {
        let r = Rename::start(&win(WinKind::Diff, None)).unwrap();
        assert_eq!(r.finish(Some("  New name ")), Some("New name".into()));
    }

    #[test]
    fn esc_blank_and_unchanged_keep_the_old_name() {
        let r = || Rename::start(&win(WinKind::Diff, None)).unwrap();
        assert_eq!(r().finish(None), None);
        assert_eq!(r().finish(Some("  \t")), None);
        assert_eq!(r().finish(Some("Old name")), None);
    }
}
