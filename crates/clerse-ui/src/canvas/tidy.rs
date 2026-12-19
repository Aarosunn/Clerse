//! Tidy (C14; artifact `C.tidy`, `tileViews`, `compact`, `tidyBack`: index.html 3057, 3124,
//! 4567-4592). Pure: no gpui.
//!
//! The bottom bar's Tidy packs what hangs off the selected chat beside it. The chat stays put at
//! its size. Its open Views (not minimised, not hidden, not a branch's: the artifact's
//! `vws.filter(o => !o.branch && !o.hid && !o.min)`) are tiled as squares in columns to its
//! right, each column as tall as the chat ([`compact`]), the newest top left. Its branches lose
//! where they were dragged and go back to the corner placement (`branches::place`), nudged clear
//! of the chat, the tiles and each other. Then the other chats yield to the tidied one
//! (`relax`, the tidied chat as the mover). Everything that moved is saved in one `canvas.set`,
//! one undo step "tidy": undo puts back the Views, the branch spots and every pushed chat at once
//! (the step restores the whole layout; the artifact's `tidyBack` does the same piece by piece).
//!
//! Deliberate differences: minimised Views stay where they are (the artifact's `tileViews` also
//! stacks them in a column right of the tiles; the C14 brief keeps them put), and a branch goes
//! back to the corner as a saved spot of its present size rather than a derived one, so a branch
//! the user resized keeps its size (the artifact keeps sizes too: it only drops `b.pos`).
//! Hidden Views are not drawn at all (`viewer::drawn`), so Tidy never sees them.

use std::collections::HashMap;

use clerse_protocol::Call;

use crate::canvas::branches::{self, Spawn};
use crate::canvas::drag;
use crate::canvas::layout;
use crate::canvas::placement;
use crate::canvas::relax::Mover;
use crate::canvas::scene::{Rect, Scene, SectionId, Win, WinId, WinKind};
use crate::state::Model;

/// Gap between tiles (canvas px; artifact `VG`).
pub const VG: f32 = 6.;
/// Smallest tile side: a column stacks as many as fit the chat's height (artifact `V_MIN`).
pub const V_MIN: f32 = 240.;
/// Gap between the chat and its first column (artifact `V_AX`: `box.x + box.w + 32`).
pub const V_GAP: f32 = 32.;

/// `n` tiles in an area `h` tall, relative to its top-left (artifact `compact`): rows = how many
/// [`V_MIN`] squares stack in `h`, columns = as many as needed (balanced, the first ones fuller);
/// each column fills `h` exactly, so a shorter column gets taller tiles, never a gap.
pub fn compact(n: usize, h: f32) -> Vec<Rect> {
    if n == 0 {
        return vec![];
    }
    let per_col = (((h + VG) / (V_MIN + VG)).floor() as usize).max(1);
    let cols = n.div_ceil(per_col);
    let rows = n.div_ceil(cols);
    let side = ((h - (rows as f32 - 1.) * VG) / rows as f32).floor();
    let mut out = Vec::with_capacity(n);
    for k in 0..cols {
        let m = n / cols + usize::from(k < n % cols);
        let th = ((h - (m as f32 - 1.) * VG) / m as f32).floor();
        for j in 0..m {
            out.push(Rect {
                x: k as f32 * (side + VG),
                y: j as f32 * (th + VG),
                w: side,
                h: th,
            });
        }
    }
    out
}

/// The tiles for `n` Views beside `chat`: [`compact`] in an area [`V_GAP`] right of it, as tall
/// as the chat (at least [`V_MIN`]), level with its top.
pub fn tiles(chat: Rect, n: usize) -> Vec<Rect> {
    let (x0, y0) = (chat.x + chat.w + V_GAP, chat.y);
    compact(n, chat.h.max(V_MIN))
        .into_iter()
        .map(|r| Rect {
            x: x0 + r.x,
            y: y0 + r.y,
            ..r
        })
        .collect()
}

/// The chat Tidy works on: the chat window of the selected window's chat section (the first
/// thread window of the section, as derive lays them out), whichever of its windows is selected.
pub fn chat_of_selection(scene: &Scene) -> Option<WinId> {
    let sel = scene.selected?;
    let s = (scene.windows.iter().find(|w| w.id == sel))?
        .section
        .filter(|&s| s >= layout::MAIN)?;
    (scene.windows.iter())
        .find(|w| w.section == Some(s) && w.kind == WinKind::Thread)
        .map(|w| w.id)
}

/// The box round every window of section `s` and what stands on it (`Win::footprint`: a chat's
/// subagent strip), those in `moved` at their new rects.
pub fn section_box(windows: &[Win], s: SectionId, moved: &[(WinId, Rect)]) -> Option<Rect> {
    let at: HashMap<WinId, Rect> = moved.iter().copied().collect();
    (windows.iter())
        .filter(|w| w.section == Some(s))
        .map(|w| w.footprint_at(at.get(&w.id).copied().unwrap_or(w.rect)))
        .reduce(crate::canvas::select::union)
}

/// What Tidy moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Tidied {
    /// Every window that moved, at its new rect: the tiled Views (their tile size), the chat's
    /// branches, and the windows of every chat pushed clear.
    pub moved: Vec<(WinId, Rect)>,
    /// The Views that were tiled, oldest first.
    pub tiled: Vec<WinId>,
    /// The tidied chat's section box afterwards (for the camera).
    pub section: Rect,
}

/// Tidy chat window `chat` of `scene`: `None` while a chat is in full screen (artifact `C.tidy`
/// returns while `box.before` is set), or when `chat` is not a chat drawn in a chat section.
/// `owner(w)`: the window `w` hangs off (a branch's parent window, a View's window), `None` for a
/// chat (`drag::owner_in`). `has_spot(w)`: `w` has a saved placement.
pub fn tidy(
    scene: &Scene,
    chat: WinId,
    owner: impl Fn(WinId) -> Option<WinId>,
    has_spot: impl Fn(WinId) -> bool,
) -> Option<Tidied> {
    if scene.is_expanded() {
        return None;
    }
    let windows = &scene.windows;
    let c = windows
        .iter()
        .find(|w| w.id == chat && w.kind == WinKind::Thread)?;
    let s = c.section.filter(|&s| s >= layout::MAIN)?;
    if owner(chat).is_some() {
        return None; // a branch: Tidy works on chats
    }
    let in_s = || windows.iter().filter(move |w| w.section == Some(s));
    // Open Views of the chat itself, oldest first (View ids grow with age).
    let mut views: Vec<WinId> = in_s()
        .filter(|w| crate::viewer::view_of_win(w.id).is_some())
        .filter(|w| !w.folded && owner(w.id) == Some(chat))
        .map(|w| w.id)
        .collect();
    views.sort_unstable();
    // Views and branches go off the window's rect, not its footprint (R-F2e): the artifact tiles
    // Views "each as tall as the chat" from its box and relaxes `C.rects` (the strip is not in
    // them); only the section box (`C.fitSection`'s `agTop`) counts the strip. Branches hang off
    // the bottom corner, which the strip above the head does not move.
    let rs = tiles(c.rect, views.len());
    // The chat stays: it is in `to` so the chats round it relax even when it has no View or
    // branch to move (artifact `C.tidy` relaxes every time); the unchanged rect is filtered out.
    let mut to: Vec<(WinId, Rect)> = vec![(chat, c.rect)];
    // The newest View takes the first tile (artifact: `rs[vs.length - 1 - i]`).
    to.extend(views.iter().rev().copied().zip(rs));
    // Branches in tree order (derive lays them out so), each off its parent: the chat or an
    // earlier branch.
    let bs: Vec<&Win> = in_s()
        .filter(|w| w.kind == WinKind::Thread && w.id != chat)
        .collect();
    let spawns: Vec<Spawn> = bs
        .iter()
        .map(|w| Spawn {
            parent: owner(w.id).and_then(|p| bs.iter().position(|b| b.id == p)),
            size: (w.rect.w, w.rect.h),
        })
        .collect();
    to.extend(
        bs.iter()
            .map(|w| w.id)
            .zip(branches::place(c.rect, &spawns)),
    );
    let mover = Some(Mover {
        section: s,
        dir: None,
    });
    let moved: Vec<(WinId, Rect)> =
        drag::push_rects(windows, to, mover, &[], |id| owner(id).is_some(), has_spot)
            .into_iter()
            .filter(|(id, r)| windows.iter().any(|w| w.id == *id && w.rect != *r))
            .collect();
    let section = section_box(windows, s, &moved)?;
    Some(Tidied {
        moved,
        tiled: views,
        section,
    })
}

/// Save what [`tidy`] moved in one undo step "tidy" (one `canvas.set`): a tiled View with its
/// tile size, every other window with its stored size, or its derived one (0) when it has none.
/// Nothing when no placement changed.
pub fn save(model: &mut Model, windows: &[Win], t: &Tidied) -> Vec<Call> {
    let saved = model.layout.clone().unwrap_or_default();
    let rects: HashMap<WinId, Rect> = t
        .moved
        .iter()
        .map(|&(id, r)| {
            if t.tiled.contains(&id) {
                return (id, r);
            }
            let (w, h) = placement::find(&saved, id).map_or((0., 0.), |p| (p.w as f32, p.h as f32));
            (id, Rect { w, h, ..r })
        })
        .collect();
    drag::save_rects(model, windows, &rects, Some("tidy"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::layout::{MAIN, chat_section};
    use crate::canvas::scene::{Body, Expanded, TabStatus};
    use crate::viewer::view_win;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn win(id: WinId, kind: WinKind, s: SectionId, r: Rect) -> Win {
        Win {
            id,
            section: Some(s),
            kind,
            title: "w".into(),
            meta: None,
            status: TabStatus::None,
            turn_time: None,
            mode: None,
            folded: false,
            stack: None,
            dimmed: false,
            scroll_end: false,
            picked: false,
            linked: false,
            tabs: vec![],
            scale: 1.,
            branch: None,
            chat: false,
            rect: r,
            body: Body::Empty,
            about: None,
            agents: None,
        }
    }

    fn scene(windows: Vec<Win>) -> Scene {
        Scene {
            crumb: vec![],
            sections: vec![],
            windows,
            links: vec![],
            selected: None,
            zoom_percent: 100,
            inbox: 0,
            minimap: false,
            sample_data: false,
            focus: false,
            sections_hidden: false,
            expanded: None,
        }
    }

    /// Chat 1 (100, 50) 860 x 600 in MAIN with Views 1..=n, all its own, piled far away.
    fn chat_with_views(n: u64) -> Scene {
        let mut ws = vec![win(1, WinKind::Thread, MAIN, rect(100., 50., 860., 600.))];
        ws.extend((1..=n).map(|v| {
            win(
                view_win(v as i64),
                WinKind::Diff,
                MAIN,
                rect(-2000., -2000., 460., 460.),
            )
        }));
        scene(ws)
    }

    /// Chat 1 owns every View and branch whose owner is not given in `parents`.
    fn owner_of(parents: &[(WinId, WinId)]) -> impl Fn(WinId) -> Option<WinId> + '_ {
        move |w| match parents.iter().find(|p| p.0 == w) {
            Some(&(_, p)) => Some(p),
            None => (w != 1).then_some(1),
        }
    }

    fn tiled_rects(t: &Tidied, n: u64) -> Vec<Rect> {
        (1..=n)
            .map(|v| {
                let id = view_win(v as i64);
                t.moved.iter().find(|m| m.0 == id).unwrap().1
            })
            .collect()
    }

    /// C14 acceptance: 1, 3 and 7 Views tile in columns right of the chat (32 px), each column
    /// exactly the chat's 600 px (two 297 px squares and a 6 px gap, or one 600 px tile), 6 px
    /// between columns, the newest View top left (artifact `compact`, `tileViews`).
    #[test]
    fn views_tile_beside_the_chat_in_columns_as_tall_as_it() {
        let x0 = 100. + 860. + 32.;
        let cases: [(u64, Vec<Rect>); 3] = [
            (1, vec![rect(x0, 50., 600., 600.)]),
            (
                3,
                vec![
                    rect(x0 + 303., 50., 297., 600.),
                    rect(x0, 353., 297., 297.),
                    rect(x0, 50., 297., 297.),
                ],
            ),
            (
                7,
                vec![
                    rect(x0 + 909., 50., 297., 600.),
                    rect(x0 + 606., 353., 297., 297.),
                    rect(x0 + 606., 50., 297., 297.),
                    rect(x0 + 303., 353., 297., 297.),
                    rect(x0 + 303., 50., 297., 297.),
                    rect(x0, 353., 297., 297.),
                    rect(x0, 50., 297., 297.),
                ],
            ),
        ];
        for (n, want) in cases {
            let t = tidy(&chat_with_views(n), 1, owner_of(&[]), |_| false).unwrap();
            assert_eq!(tiled_rects(&t, n), want, "{n} Views (oldest first)");
            assert_eq!(t.tiled.len(), n as usize);
            assert!(!t.moved.iter().any(|m| m.0 == 1), "the chat stays put");
        }
        // A chat shorter than a tile still gets V_MIN squares.
        let short = rect(100., 50., 860., 200.);
        assert_eq!(tiles(short, 1), vec![rect(x0, 50., 240., 240.)]);
    }

    /// Minimised Views and a branch's own View are not tiled and stay where they are.
    #[test]
    fn minimised_and_branch_views_stay() {
        let mut s = chat_with_views(3);
        s.windows[1].folded = true; // View 1 minimised
        s.windows
            .push(win(5, WinKind::Thread, MAIN, rect(984., 674., 400., 300.)));
        let parents = [(view_win(2), 5)]; // View 2 was made at branch 5
        let t = tidy(&s, 1, owner_of(&parents), |_| false).unwrap();
        assert_eq!(t.tiled, vec![view_win(3)]);
        for v in [1, 2] {
            assert!(
                !t.moved.iter().any(|m| m.0 == view_win(v)),
                "View {v} stays: {t:?}"
            );
        }
    }

    /// Dragged branches go back to the corner placement: off the chat's bottom-right corner 24
    /// px clear, a sibling under the one before it, a sub-branch off its parent's corner.
    #[test]
    fn dragged_branches_go_back_to_the_corner_placement() {
        let mut s = chat_with_views(0);
        let b = |id, x, y| win(id, WinKind::Thread, MAIN, rect(x, y, 400., 300.));
        s.windows
            .extend([b(5, 3000., 3000.), b(6, -900., 40.), b(7, 1200., -800.)]);
        let parents = [(6, 5)];
        let t = tidy(&s, 1, owner_of(&parents), |_| true).unwrap();
        let at = |id| t.moved.iter().find(|m| m.0 == id).map(|m| m.1);
        assert_eq!(at(5), Some(rect(984., 674., 400., 300.)), "off the chat");
        assert_eq!(at(6), Some(rect(1408., 998., 400., 300.)), "off branch 5");
        assert_eq!(at(7), Some(rect(984., 998., 400., 300.)), "under branch 5");
    }

    /// A chat the tiles land on yields (the tidied chat is the mover), and the one undo step
    /// "tidy" puts back the View and the pushed chat (one `canvas.set` each way).
    #[test]
    fn a_chat_tidy_pushes_is_put_back_by_undo() {
        use crate::state::tests::node;
        use clerse_protocol::{CanvasLayout, Project, Role, WindowKind, WindowPlacement};
        use serde_json::json;
        let mut m = Model::new("/w");
        m.on_connected();
        let p = Project {
            id: 1,
            path: "/w".into(),
            name: "w".into(),
            created_at: 0,
            ..Default::default()
        };
        m.on_response(&Call::ProjectList {}, Ok(json!([p])));
        let nodes = vec![node(1, None, Role::User), node(20, None, Role::User)];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        let spot = |kind, id, x, y| WindowPlacement {
            kind,
            id,
            x,
            y,
            w: 0.,
            h: 0.,
        };
        let before = CanvasLayout {
            sections: vec![],
            camera: None,
            windows: vec![
                spot(WindowKind::Chat, 1, 0., 0.),
                spot(WindowKind::Chat, 20, 500., 100.),
            ],
        };
        m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(before)));
        let v = view_win(9);
        let s = scene(vec![
            win(
                1,
                WinKind::Thread,
                chat_section(0),
                rect(0., 0., 400., 300.),
            ),
            win(
                v,
                WinKind::Diff,
                chat_section(0),
                rect(-900., 0., 460., 460.),
            ),
            win(
                20,
                WinKind::Thread,
                chat_section(1),
                rect(500., 100., 400., 300.),
            ),
        ]);
        // The View was made at chat 1; chats 1 and 20 hang off nothing.
        let owner = |w: WinId| (w == v).then_some(1);
        let t = tidy(&s, 1, owner, |_| true).unwrap();
        // The 300 px tile (432..732) lands on chat 20 (500..900): down 300 + 80 - 100 = 280 is
        // the shortest clear way.
        assert_eq!(
            t.moved,
            vec![
                (v, rect(432., 0., 300., 300.)),
                (20, rect(500., 380., 400., 300.)),
            ]
        );
        let calls = save(&mut m, &s.windows, &t);
        assert!(
            matches!(&calls[..], [Call::CanvasSet { project_id: 1, .. }]),
            "{calls:?}"
        );
        let spots = |m: &Model| m.layout.clone().unwrap().windows;
        assert!(spots(&m).contains(&WindowPlacement {
            kind: WindowKind::View,
            id: 9,
            x: 432.,
            y: 0.,
            w: 300.,
            h: 300.,
        }));
        assert!(spots(&m).contains(&spot(WindowKind::Chat, 20, 500., 380.)));
        let undo = m.undo();
        assert!(matches!(&undo[..], [Call::CanvasSet { .. }]), "{undo:?}");
        assert_eq!(m.status, "undid tidy");
        assert_eq!(spots(&m), before.windows, "one undo puts all back");
    }

    /// R-A6: a chat with no Views or branches still pushes a chat it overlaps clear (artifact
    /// `C.tidy` relaxes every time), as one with Views does.
    #[test]
    fn a_lone_chat_still_pushes_an_overlapped_chat_clear() {
        let s = scene(vec![
            win(
                1,
                WinKind::Thread,
                chat_section(0),
                rect(0., 0., 600., 300.),
            ),
            win(
                20,
                WinKind::Thread,
                chat_section(1),
                rect(500., 100., 400., 300.),
            ),
        ]);
        let t = tidy(&s, 1, |_| None, |_| true).unwrap();
        assert_eq!(t.moved.len(), 1, "{:?}", t.moved);
        let (id, r) = t.moved[0];
        assert_eq!(id, 20);
        let chat = rect(0., 0., 600., 300.);
        assert!(
            r.x >= chat.x + chat.w || r.y >= chat.y + chat.h,
            "pushed clear: {r:?}"
        );
    }

    /// Tidy does nothing while a chat is in full screen (C12).
    #[test]
    fn tidy_is_refused_while_a_chat_is_full_screen() {
        let mut s = chat_with_views(2);
        assert!(tidy(&s, 1, owner_of(&[]), |_| false).is_some());
        s.expanded = Some(Expanded {
            win: 1,
            rect: rect(0., 0., 1200., 700.),
        });
        assert_eq!(tidy(&s, 1, owner_of(&[]), |_| false), None);
    }

    #[test]
    fn the_selection_picks_its_chat() {
        let mut s = chat_with_views(1);
        s.windows
            .push(win(5, WinKind::Thread, MAIN, rect(984., 674., 400., 300.)));
        for sel in [1, 5, view_win(1)] {
            s.selected = Some(sel);
            assert_eq!(chat_of_selection(&s), Some(1), "selected {sel}");
        }
        s.selected = None;
        assert_eq!(chat_of_selection(&s), None);
    }

    /// F1b (Fable review): the section box (what Tidy's camera fit frames) takes in a chat's
    /// subagent strip, so the fit cannot put the strip under the crumb; moved or not.
    #[test]
    fn the_section_box_takes_in_a_subagent_strip() {
        let mut c = win(1, WinKind::Thread, MAIN, rect(100., 50., 860., 600.));
        c.agents = Some(crate::chat::agents::Agents {
            summary: "1 agent".into(),
            running: true,
            marks: vec![],
            panel: None,
        });
        let up = crate::chat::agents::STRIP_H;
        let ws = [c];
        assert_eq!(
            section_box(&ws, MAIN, &[]),
            Some(rect(100., 50. - up, 860., 600. + up))
        );
        let moved = [(1, rect(0., 0., 860., 600.))];
        assert_eq!(
            section_box(&ws, MAIN, &moved),
            Some(rect(0., -up, 860., 600. + up))
        );
    }
}
