//! A section's Views window (UX page `.vpanel`, `tileNow`): ONE per chat, a tile of its section,
//! its folder tab above ("name · n", + and fold), its open Views tiled inside as cards
//! (`viewer::panel`). The one place derive asks where a chat's tiled Views go. Pure: no gpui.

use clerse_protocol::{NodeId, SectionLayout, ViewId};

use crate::canvas::scene::Rect;
use crate::canvas::section;
use crate::viewer::panel::{self, CardLayout, CardTree};

/// The id a chat's Views window goes by where a window id is wanted (its rename field): the
/// chat's root node with this bit (Views use bit 60, pinned files bit 61).
const WINDOW_TAG: u64 = 1 << 59;

pub fn window_id(chat: NodeId) -> crate::canvas::scene::WinId {
    WINDOW_TAG | chat as u64
}

/// The Views window's name when the owner gave it none.
pub const DEFAULT_NAME: &str = "Views";

/// A Views window as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewsWin {
    /// The chat it belongs to (its root node).
    pub chat: NodeId,
    /// Its box under the tab (canvas px); the tab stands on its top edge.
    pub frame: Rect,
    /// "Views", or the name the owner gave it.
    pub name: String,
    /// How many cards it holds.
    pub count: usize,
    /// Folded to its tab: the cards are hidden.
    pub folded: bool,
    /// Lit for a moment: Add > View found it already there (`flashEl`).
    pub flash: bool,
    /// A held card is over it (`.vpanel.vdrop`).
    pub drop: bool,
    /// Where the held card would land (`.bmark`), canvas px.
    pub landing: Option<Rect>,
    /// The window itself is held by its tab (`.vpanel.pdrag`): drawn half see-through.
    pub held: bool,
}

impl ViewsWin {
    /// The tab's text: "Views · 2" (`sectChrome`).
    pub fn label(&self) -> String {
        format!("{} \u{b7} {}", self.name, self.count)
    }

    /// The tab's box: above the frame, its width less the + and fold buttons' room.
    pub fn tab(&self) -> Rect {
        let h = section::TAB as f32;
        Rect {
            x: self.frame.x,
            y: self.frame.y - h,
            w: self.frame.w,
            h,
        }
    }
}

/// The Views window in section tile `tile` (tab included) of chat `chat`, and its `open` cards'
/// rects (oldest first). The cards' tree in `s` is fitted to them and kept there (the stored
/// layout is untouched until the owner arranges). A folded window lays out no card, and new
/// cards join only when it opens again (a fold must not decide their split).
pub fn place(
    tile: Rect,
    chat: NodeId,
    s: &mut SectionLayout,
    open: &[ViewId],
    flash: bool,
) -> (ViewsWin, CardLayout) {
    let tab = section::TAB as f32;
    let frame = Rect {
        y: tile.y + tab,
        h: (tile.h - tab).max(0.),
        ..tile
    };
    let win = ViewsWin {
        chat,
        frame,
        name: if s.views_name.is_empty() {
            DEFAULT_NAME.into()
        } else {
            s.views_name.clone()
        },
        count: open.len(),
        folded: s.views_folded && !open.is_empty(),
        flash,
        drop: false,
        landing: None,
        held: false,
    };
    if win.folded {
        let none = CardLayout {
            cards: vec![],
            gutters: vec![],
        };
        return (win, none);
    }
    let mut cards = CardTree::of(s);
    let laid = cards.rects(open, panel::room(frame));
    cards.store(s);
    (win, laid)
}

/// A card the pointer holds by its header (UX page `cardDrag`, `looseDrag`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardGrab {
    pub view: ViewId,
    /// The pointer's offset from the card's top-left (canvas px).
    pub off: (f32, f32),
    /// The card's rect when it was pressed.
    pub from: Rect,
    /// The press was a double-click's second: released in place it fills the Views window.
    pub double: bool,
}

/// What releasing a held card here does.
#[derive(Debug, Clone, PartialEq)]
pub enum CardDrop {
    /// A tiled card lands beside another: the window's cards in their new order.
    Reorder { chat: NodeId, cards: CardTree },
    /// A loose card tiles into chat `chat`'s Views window.
    Tile { chat: NodeId },
    /// A tiled card leaves its section: it floats, loose.
    Out,
    /// Nothing changes: a tiled card goes back to its tile, a loose one stays where it is put.
    Stay,
}

fn inside(r: Rect, (x, y): (f32, f32)) -> bool {
    x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}

/// Card `grab` of chat `chat` held at canvas point `at`: what its release would do, and the
/// window's look meanwhile (lit outline over it, the landing box). `win`: the chat's Views
/// window, if it has one; `frame`: the section's box; `s` and `laid`: its cards as settled;
/// `open`: the tiled cards; `loose`: the held card stands free.
pub fn held(
    win: Option<&mut ViewsWin>,
    chat: NodeId,
    frame: Rect,
    (s, laid, open): (&SectionLayout, &CardLayout, &[ViewId]),
    grab: &CardGrab,
    loose: bool,
    at: (f32, f32),
) -> CardDrop {
    let over = match &win {
        Some(w) => inside(w.frame, at) || inside(w.tab(), at),
        None => inside(frame, at),
    };
    if !over {
        return if !loose && !inside(frame, at) {
            CardDrop::Out
        } else {
            CardDrop::Stay
        };
    }
    let Some(w) = win else {
        return if loose {
            CardDrop::Tile { chat }
        } else {
            CardDrop::Stay
        };
    };
    w.drop = true;
    let room = panel::room(w.frame);
    if loose {
        if !w.folded {
            let mut ids = open.to_vec();
            ids.push(grab.view);
            w.landing = CardTree::of(s).rects(&ids, room).rect(grab.view);
        }
        return CardDrop::Tile { chat };
    }
    if w.folded {
        return CardDrop::Stay;
    }
    let others: Vec<(ViewId, Rect)> = (laid.cards.iter())
        .filter(|(v, _)| *v != grab.view)
        .copied()
        .collect();
    let target = panel::drop_side(&others, laid.rect(grab.view), at);
    let Some(cards) = target.and_then(|(on, side)| CardTree::of(s).moved(grab.view, on, side))
    else {
        return CardDrop::Stay;
    };
    w.landing = cards.lay(room).rect(grab.view);
    CardDrop::Reorder { chat, cards }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::section::Home;

    const TILE: Rect = Rect {
        x: 10.,
        y: 20.,
        w: 620.,
        h: 900.,
    };

    fn layout() -> SectionLayout {
        Home::new((440., 520.), true).layout(1, (0., 0.))
    }

    #[test]
    fn cards_sit_inside_the_frame_under_the_tab() {
        let mut s = layout();
        let (win, laid) = place(TILE, 1, &mut s, &[7], false);
        let tab = section::TAB as f32;
        assert_eq!(
            win.frame,
            Rect {
                y: 20. + tab,
                h: 900. - tab,
                ..TILE
            }
        );
        assert_eq!(win.label(), "Views \u{b7} 1");
        assert_eq!(
            laid.cards,
            [(
                7,
                Rect {
                    x: 18.,
                    y: 28. + tab,
                    w: 604.,
                    h: 884. - tab
                }
            )]
        );
        assert_eq!(win.tab().y + win.tab().h, win.frame.y);
        assert!(s.views_tree.is_some(), "the tree is kept with the section");
    }

    #[test]
    fn a_folded_window_lays_out_no_card_and_names_itself() {
        let mut s = layout();
        s.views_folded = true;
        s.views_name = "Refs".into();
        let (win, laid) = place(TILE, 1, &mut s, &[7, 8], false);
        assert!(win.folded);
        assert!(laid.cards.is_empty());
        assert_eq!(win.label(), "Refs \u{b7} 2");
        assert!(s.views_tree.is_none(), "cards join once it opens");
        // An empty window cannot fold: there is nothing to hide.
        let (win, _) = place(TILE, 1, &mut s, &[], false);
        assert!(!win.folded);
    }

    fn grab(view: ViewId, from: Rect) -> CardGrab {
        CardGrab {
            view,
            off: (10., 10.),
            from,
            double: false,
        }
    }

    #[test]
    fn a_held_card_over_another_reorders_and_out_of_the_section_floats() {
        let mut s = layout();
        let (mut win, laid) = place(TILE, 1, &mut s, &[7, 8], false);
        let (a, b) = (laid.rect(7).unwrap(), laid.rect(8).unwrap());
        let frame = Rect {
            x: 0.,
            y: 0.,
            w: 1000.,
            h: 1000.,
        };
        let cards = (&s, &laid, &[7, 8][..]);
        // Card 7 held over the bottom of card 8: it lands under it, the landing box shows where.
        let at = (b.x + b.w / 2., b.y + b.h - 5.);
        let d = held(Some(&mut win), 1, frame, cards, &grab(7, a), false, at);
        let CardDrop::Reorder { chat: 1, cards: c } = d else {
            panic!("{d:?}")
        };
        let l = c.lay(panel::room(win.frame));
        assert!(l.rect(7).unwrap().y > l.rect(8).unwrap().y);
        assert!(win.drop);
        assert_eq!(win.landing, l.rect(7));
        // Over its own place: nothing changes.
        let mut w2 = win.clone();
        w2.landing = None;
        let at = (a.x + 5., a.y + 5.);
        let d = held(Some(&mut w2), 1, frame, cards, &grab(7, a), false, at);
        assert_eq!(d, CardDrop::Stay);
        assert_eq!(w2.landing, None);
        // Out of the section: it floats; inside the section but off the window: back to its tile.
        let d = held(
            Some(&mut win.clone()),
            1,
            frame,
            cards,
            &grab(7, a),
            false,
            (1200., 50.),
        );
        assert_eq!(d, CardDrop::Out);
        let d = held(
            Some(&mut win.clone()),
            1,
            frame,
            cards,
            &grab(7, a),
            false,
            (2., 999.),
        );
        assert_eq!(d, CardDrop::Stay);
    }

    #[test]
    fn a_loose_card_over_the_window_or_a_windowless_section_tiles() {
        let mut s = layout();
        let (mut win, laid) = place(TILE, 1, &mut s, &[7], false);
        let frame = Rect {
            x: 0.,
            y: 0.,
            w: 1000.,
            h: 1000.,
        };
        let cards = (&s, &laid, &[7][..]);
        let loose = Rect {
            x: 1200.,
            y: 0.,
            w: 420.,
            h: 300.,
        };
        let over = (win.frame.x + 20., win.frame.y + 20.);
        let d = held(Some(&mut win), 1, frame, cards, &grab(9, loose), true, over);
        assert_eq!(d, CardDrop::Tile { chat: 1 });
        let l = win.landing.expect("where it would join");
        assert!(l.w < win.frame.w, "it shares the window with card 7");
        let empty = CardLayout::default();
        let none = (&s, &empty, &[][..]);
        let d = held(None, 1, frame, none, &grab(9, loose), true, (5., 5.));
        assert_eq!(d, CardDrop::Tile { chat: 1 });
        let d = held(None, 1, frame, none, &grab(9, loose), true, (1100., 5.));
        assert_eq!(d, CardDrop::Stay, "a loose card off the section just moves");
    }
}
