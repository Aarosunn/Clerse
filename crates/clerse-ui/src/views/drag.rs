//! Dragging a card by its header (UX page `cardDrag`, `looseDrag`): inside its Views window it
//! lands beside another card (the landing box shows where), out of its section it floats loose
//! and unlinked, and a loose card dropped on the Views window tiles again. The card follows the
//! pointer as any held window does (`Workbench::drag_window`); derive works out what its
//! release would do (`views_column::held`, drawn as the landing box), and the release does it
//! in one undo step. Impls on
//! the workbench.

use gpui::{Pixels, Point};

use crate::app::workbench::{Source, Workbench};
use crate::canvas::scene::{Rect, WinId};
use crate::canvas::views_column::{CardDrop, CardGrab};
use crate::chat::live::unix_ms;
use crate::viewer::{self, place};

/// Screen px a card must travel before its release counts as a drop (a press that does not move
/// is a click).
pub const DRAG_SLOP: f32 = 5.;

impl Workbench {
    /// A press on a window's header: it follows the pointer; a card remembers where it was
    /// pressed, so derive can show where it would land.
    pub(crate) fn grab_card(&mut self, id: WinId, at: Point<Pixels>, clicks: usize) {
        self.win_drag = Some((id, at));
        let cam = self.camera;
        let rect = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.rect);
        let (Some(view), Some(r), Some(l)) = (viewer::view_of_win(id), rect, self.live_mut())
        else {
            return;
        };
        let p = (
            (f32::from(at.x) - cam.pan.x) / cam.zoom,
            (f32::from(at.y) - cam.pan.y) / cam.zoom,
        );
        l.ui.card_grab = Some(CardGrab {
            view,
            off: (p.0 - r.x, p.1 - r.y),
            from: r,
            double: clicks == 2,
        });
    }

    /// The held card `id` came down where it is drawn now.
    pub(crate) fn drop_card(&mut self, id: WinId) {
        let zoom = self.camera.zoom;
        let tiled = (self.scene.windows.iter()).any(|w| w.id == id && w.section.is_some());
        let Source::Live(l) = &mut self.source else {
            return;
        };
        // What the release does is worked out where the card is now, as the frames drew it.
        let drop = (l.ui.card_grab.is_some() && l.ui.win_pos.contains_key(&id))
            .then(|| crate::derive::derive(&l.model, &l.ui, unix_ms()).card_drop)
            .flatten()
            .unwrap_or(CardDrop::Stay);
        let grab = l.ui.card_grab.take();
        let Some((x, y)) = l.ui.win_pos.remove(&id) else {
            // A click, not a drag. A double-click on a tiled card's head (its title's opens the
            // rename field, which drops the drag first) fills its Views window (V27).
            if let Some(g) =
                grab.filter(|g| g.double && tiled && viewer::view_of_win(id) == Some(g.view))
            {
                max_toggle(l, g.view);
            }
            return;
        };
        l.dirty = true;
        let Some(g) = grab.filter(|g| viewer::view_of_win(id) == Some(g.view)) else {
            return;
        };
        if (x - g.from.x).hypot(y - g.from.y) * zoom < DRAG_SLOP {
            return;
        }
        let Some(v) = l.model.views.iter().find(|v| v.id == g.view) else {
            return;
        };
        let chat = v.node_id.map_or(0, |n| viewer::root(&l.model, n));
        let (name, loose) = (v.item.title.clone(), v.place.is_some());
        let at = Rect { x, y, ..g.from };
        let calls = match drop {
            CardDrop::Reorder { chat, cards } => {
                let label = format!("move View {name}");
                crate::views::window::arrange(l, chat, |s| cards.store(s), Some(&label));
                return;
            }
            CardDrop::Tile { chat } => {
                let label = format!("tile View {name}");
                place::put(&mut l.model, g.view, None, chat, &label)
            }
            CardDrop::Out => {
                let label = format!("pull View {name} out");
                place::put(
                    &mut l.model,
                    g.view,
                    Some(place::pulled_out(at)),
                    chat,
                    &label,
                )
            }
            CardDrop::Stay if loose => {
                let label = format!("move View {name}");
                place::put(&mut l.model, g.view, Some(at), chat, &label)
            }
            CardDrop::Stay => vec![],
        };
        l.send_all(calls);
    }

    /// A tiled card fills its Views window, or goes back to its tile (UX `vwMaxToggle`); the
    /// session keeps it, the layout does not.
    pub(crate) fn toggle_card_max(&mut self, id: WinId) {
        if let (Some(view), Some(l)) = (viewer::view_of_win(id), self.live_mut()) {
            max_toggle(l, view);
        }
    }
}

/// Card `view` fills its Views window, or goes back to its tile.
fn max_toggle(l: &mut crate::chat::live::Live, view: clerse_protocol::ViewId) {
    let max = l.ui.card_max != Some(view);
    l.ui.card_max = max.then_some(view);
    l.model.status = if max { SAY_MAX } else { SAY_UNMAX }.into();
    l.dirty = true;
}

/// What the status line says when a card fills its window, and when it goes back.
pub const SAY_MAX: &str = "View fills the Views window; double-click its header to restore";
pub const SAY_UNMAX: &str = "View back in its tile";
