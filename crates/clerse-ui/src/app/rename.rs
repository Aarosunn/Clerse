//! Inline rename of a chat's, branch's or Viewer's tab title (preview Dsov v6). Pure: the
//! workbench owns the text field; this is only the rules. A branch or Viewer name is kept in
//! `UiState::titles`; a chat's goes to the daemon (`chat.update`, `TitleKey::Chat`).

use crate::canvas::scene::{Win, WinId};

/// A rename in progress on window `win`, started when its title was `old`.
#[derive(Debug, Clone, PartialEq)]
pub struct Rename {
    pub win: WinId,
    old: String,
}

impl Rename {
    /// Open the field on `w`, if its title may be renamed.
    pub fn start(w: &Win) -> Option<Self> {
        can_rename(w).then(|| Rename {
            win: w.id,
            old: w.title.clone(),
        })
    }

    /// Open the field on something with no window of its own (a Views window), keyed `win`.
    pub fn named(win: WinId, old: &str) -> Self {
        Rename {
            win,
            old: old.to_string(),
        }
    }

    /// Close the field. `typed` is its text to save, `None` for Esc. Returns the new title, or
    /// `None` to keep the old one (cancelled, blank, or unchanged).
    pub fn finish(self, typed: Option<&str>) -> Option<String> {
        let t = typed?.trim();
        (!t.is_empty() && t != self.old).then(|| t.to_string())
    }
}

/// Not folded tabs or stack members. Which windows can be renamed at all is decided by
/// `derive`, which gives only those a title key.
pub fn can_rename(w: &Win) -> bool {
    !w.folded && w.stack.is_none()
}

/// Design-px width of the field: the title's width, at least 90 (the preview's `.tt-in`).
pub fn field_width(title: &str) -> f32 {
    (title.chars().count() as f32 * 8. + 14.).clamp(90., 320.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::{Body, Rect, TabStatus, WinKind};

    fn win(kind: WinKind, branch: Option<&str>) -> Win {
        Win {
            id: 1,
            section: None,
            kind,
            title: "Old name".into(),
            meta: None,
            status: TabStatus::None,
            turn_time: None,
            mode: None,
            folded: false,
            stack: None,
            dimmed: false,
            clay: false,
            own: false,
            scroll_end: false,
            picked: false,
            linked: false,
            about: None,
            agents: None,
            scale: 1.0,
            branch: branch.map(str::to_string),
            pane: (kind == WinKind::Thread).then_some(match branch {
                Some("main") => crate::chat::pane::WindowKind::Chat,
                _ => crate::chat::pane::WindowKind::Branch,
            }),
            rect: Rect {
                x: 0.,
                y: 0.,
                w: 1.,
                h: 1.,
            },
            body: Body::Empty,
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

    #[test]
    fn the_field_is_never_narrower_than_90() {
        assert_eq!(field_width("a"), 90.);
        assert_eq!(field_width(&"x".repeat(100)), 320.);
    }
}
