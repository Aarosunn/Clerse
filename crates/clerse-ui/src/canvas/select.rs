//! Pure scene logic the workbench needs: message order, selection, which windows are drawn and
//! what each window entity is told. No gpui; unit-tested.

use std::collections::{HashMap, HashSet};

use crate::canvas::scene::{
    Body, Composer, Item, LinkKind, PermOption, Rect, Scene, Win, WinId, WinKind,
};

/// Thread messages in tree order: in fixtures, window order then item order. Folded, hidden and
/// non-thread windows have none.
pub fn message_order(scene: &Scene, hidden: &HashSet<WinId>) -> Vec<(WinId, usize)> {
    scene
        .windows
        .iter()
        .filter(|w| !w.folded && !hidden.contains(&w.id))
        .flat_map(|w| match &w.body {
            Body::Thread { items, .. } => (0..items.len()).map(|i| (w.id, i)).collect(),
            _ => vec![],
        })
        .collect()
}

fn branch_of(w: &Win) -> String {
    w.branch.clone().unwrap_or_else(|| w.title.clone())
}

/// Make `id` the selected window (fixture mode; live scenes come from `derive`): it takes the
/// full composer and the old one gets a compact reply box. Each window keeps its own composer
/// values in `saved` (mode, model, context), so nothing leaks from one thread to the next. Only
/// thread windows can be selected. Keeps `Scene::validate` true.
pub fn select_window(scene: &mut Scene, id: WinId, saved: &mut HashMap<WinId, Composer>) {
    let is_thread = |w: &Win| !w.folded && matches!(w.body, Body::Thread { .. });
    if scene.selected == Some(id) || !scene.windows.iter().any(|w| w.id == id && is_thread(w)) {
        return;
    }
    if let Some(old) = scene.selected
        && let Some(w) = scene.windows.iter_mut().find(|w| w.id == old)
    {
        let placeholder = format!("Reply on {}", branch_of(w));
        if let Body::Thread { composer, .. } = &mut w.body
            && matches!(composer, Composer::Full { .. })
        {
            let full = std::mem::replace(composer, Composer::Compact { placeholder });
            saved.insert(old, full);
        }
    }
    scene.selected = Some(id);
    let Some(w) = scene.windows.iter_mut().find(|w| w.id == id) else {
        return;
    };
    let (title, branch) = (w.title.clone(), branch_of(w));
    let Body::Thread { composer, .. } = &mut w.body else {
        return;
    };
    *composer = saved.remove(&id).unwrap_or_else(|| Composer::Full {
        branch: branch.clone(),
        placeholder: "Reply, or press / for commands".into(),
        mode: "normal".into(),
        context_tokens: String::new(),
        context_fill: 0.,
        context: Default::default(),
        model: String::new(),
    });
    if scene.crumb.len() >= 3 {
        scene.crumb[1].text = title;
        scene.crumb[2].text = branch;
    }
}

pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// Where each drawn window sits: its rect, or the union of its stack (keyed by the front window,
/// the stack's last member). Back members of a stack and hidden windows are absent. One pass.
/// While a chat is in full screen (`Scene::expanded`) it is drawn last (over everything) at its
/// full-screen rect, and Views are absent (artifact `.exp-on .tview`: hidden, they keep their
/// spots), so neither they nor their lines are drawn or hit.
pub fn drawn_rects(scene: &Scene, hidden: &HashSet<WinId>) -> Vec<(WinId, Rect)> {
    let rects = plain_rects(scene, hidden);
    let Some(e) = scene.expanded else {
        return rects;
    };
    let threads: HashSet<WinId> = (scene.windows.iter())
        .filter(|w| w.kind == WinKind::Thread)
        .map(|w| w.id)
        .collect();
    let drawn = rects.iter().any(|(id, _)| *id == e.win);
    let mut out: Vec<(WinId, Rect)> = (rects.into_iter())
        .filter(|(id, _)| *id != e.win && threads.contains(id))
        .collect();
    if drawn {
        out.push((e.win, e.rect));
    }
    out
}

fn plain_rects(scene: &Scene, hidden: &HashSet<WinId>) -> Vec<(WinId, Rect)> {
    let mut stacks: HashMap<u32, (usize, Rect)> = HashMap::new();
    for (i, w) in scene.windows.iter().enumerate() {
        if let Some(s) = w.stack {
            let e = stacks.entry(s).or_insert((i, w.rect));
            *e = (i, union(e.1, w.rect));
        }
    }
    scene
        .windows
        .iter()
        .enumerate()
        .filter(|(_, w)| !hidden.contains(&w.id))
        .filter_map(|(i, w)| match w.stack {
            Some(s) => {
                let (last, r) = stacks[&s];
                (last == i).then_some((w.id, r))
            }
            None => Some((w.id, w.rect)),
        })
        .collect()
}

/// What one window entity is told about the scene (borrowed: the entity clones only when the
/// window changed).
#[derive(Debug, Clone, PartialEq)]
pub struct WinView<'a> {
    pub win: &'a Win,
    /// Items a line leaves from without a margin icon: branch sources and tool lines that
    /// produced an attachment (they get a probe).
    pub anchored: Vec<usize>,
    /// Other members of this window's stack, back to front (only their tabs show).
    pub stack_back: Vec<&'a Win>,
    /// Attachment targets currently hidden (their margin icons draw closed).
    pub closed: Vec<WinId>,
    /// The window is in full screen, drawn at this rect (`Scene::expanded`).
    pub expanded: Option<Rect>,
    /// A chat or branch tiled in its section: drawn with the tile's stretched tab.
    pub tile: bool,
    /// The canvas is in the focus stage (`Scene::focus`): a dimmed window all but vanishes.
    pub staged: bool,
}

/// Every window's view, in scene order.
pub fn window_views<'a>(scene: &'a Scene, hidden: &HashSet<WinId>) -> Vec<WinView<'a>> {
    let mut anchored: HashMap<WinId, Vec<usize>> = HashMap::new();
    for l in &scene.links {
        if l.kind == LinkKind::Branch || l.from_attachment.is_none() {
            anchored.entry(l.from_win).or_default().push(l.from_item);
        }
    }
    let mut members: HashMap<u32, Vec<&Win>> = HashMap::new();
    for w in &scene.windows {
        if let Some(s) = w.stack {
            members.entry(s).or_default().push(w);
        }
    }
    scene
        .windows
        .iter()
        .map(|w| {
            let closed = match &w.body {
                Body::Thread { items, .. } => items
                    .iter()
                    .flat_map(|it| match it {
                        Item::Assistant { attachments, .. } => attachments.as_slice(),
                        _ => &[],
                    })
                    .filter_map(|a| a.opens.filter(|t| hidden.contains(t)))
                    .collect(),
                _ => vec![],
            };
            let stack_back = match w.stack.and_then(|s| members.get(&s)) {
                Some(m) if m.last().map(|f| f.id) == Some(w.id) => m[..m.len() - 1].to_vec(),
                _ => vec![],
            };
            WinView {
                win: w,
                anchored: anchored.remove(&w.id).unwrap_or_default(),
                stack_back,
                closed,
                expanded: scene.expanded.filter(|e| e.win == w.id).map(|e| e.rect),
                tile: scene.tiled(w),
                staged: scene.focus,
            }
        })
        .collect()
}

/// How a permission option is drawn. Keys are the product's (SPEC §7.3): y allow, a always,
/// n / d deny or defer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionRole {
    Primary,
    Secondary,
    Deny,
}

pub fn option_role(o: &PermOption) -> OptionRole {
    if o.primary {
        OptionRole::Primary
    } else if matches!(o.key.as_str(), "n" | "d") {
        OptionRole::Deny
    } else {
        OptionRole::Secondary
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn message_order_skips_folded_hidden_and_non_thread_windows() {
        let s = fixtures::load("canvas-1").unwrap();
        let all = message_order(&s, &HashSet::new());
        assert_eq!(all.first(), Some(&(1, 0)));
        assert_eq!(all.len(), 7 + 2 + 3);
        let hidden: HashSet<WinId> = [2].into();
        assert!(!message_order(&s, &hidden).iter().any(|(w, _)| *w == 2));
    }

    #[test]
    fn select_window_moves_the_full_composer_and_keeps_the_scene_valid() {
        let mut s = fixtures::load("canvas-1").unwrap();
        let mut saved = HashMap::new();
        select_window(&mut s, 3, &mut saved);
        assert_eq!(s.validate(), Ok(()));
        assert_eq!(s.selected, Some(3));
        let full: Vec<WinId> = s
            .windows
            .iter()
            .filter(|w| {
                matches!(
                    w.body,
                    Body::Thread {
                        composer: Composer::Full { .. },
                        ..
                    }
                )
            })
            .map(|w| w.id)
            .collect();
        assert_eq!(full, vec![3]);
        let w3 = s.windows.iter().find(|w| w.id == 3).unwrap();
        assert_eq!(s.crumb[2].text, branch_of(w3));
        // The old window's reply box is named after its own branch.
        let w1 = s.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread {
            composer: Composer::Compact { placeholder },
            ..
        } = &w1.body
        else {
            panic!("window 1 should be compact");
        };
        assert_eq!(placeholder, &format!("Reply on {}", branch_of(w1)));
        // The new thread does not inherit window 1's model / context; going back restores them.
        let full = |s: &Scene, id| match &s.windows.iter().find(|w| w.id == id).unwrap().body {
            Body::Thread {
                composer: c @ Composer::Full { .. },
                ..
            } => c.clone(),
            _ => panic!("window {id} has no full composer"),
        };
        let Composer::Full { model, .. } = full(&s, 3) else {
            unreachable!()
        };
        assert_eq!(model, "");
        let before = full(&fixtures::load("canvas-1").unwrap(), 1);
        select_window(&mut s, 1, &mut saved);
        assert_eq!(full(&s, 1), before);
        // Diff and folded windows cannot take the composer.
        let diff = s
            .windows
            .iter()
            .find(|w| matches!(w.body, Body::Diff { .. }))
            .unwrap()
            .id;
        select_window(&mut s, diff, &mut saved);
        assert_eq!(s.selected, Some(1));
    }

    #[test]
    fn drawn_rects_merge_stacks_into_their_front_window() {
        let s = fixtures::load("canvas-2").unwrap();
        let r = drawn_rects(&s, &HashSet::new());
        let stack: Vec<&Win> = s.windows.iter().filter(|w| w.stack == Some(1)).collect();
        let front = stack.last().unwrap();
        assert!(
            stack[..stack.len() - 1]
                .iter()
                .all(|b| !r.iter().any(|(id, _)| *id == b.id))
        );
        let (_, fr) = r.iter().find(|(id, _)| *id == front.id).unwrap();
        assert_eq!(fr.y, stack[0].rect.y);
        assert_eq!(fr.y + fr.h, front.rect.y + front.rect.h);
    }

    #[test]
    fn window_views_mark_hidden_attachments_closed_and_anchor_sources() {
        let s = fixtures::load("canvas-1").unwrap();
        let hidden: HashSet<WinId> = [7].into();
        let v = window_views(&s, &hidden);
        let main = v.iter().find(|w| w.win.id == 1).unwrap();
        assert_eq!(main.closed, vec![7]);
        let mut branch_items: Vec<usize> = s
            .links
            .iter()
            .filter(|l| l.kind == LinkKind::Branch && l.from_win == 1)
            .map(|l| l.from_item)
            .collect();
        branch_items.sort();
        let mut a = main.anchored.clone();
        a.sort();
        assert_eq!(a, branch_items);
    }

    #[test]
    fn option_roles_come_from_the_option_not_its_position() {
        let o = |key: &str, primary| PermOption {
            key: key.into(),
            label: String::new(),
            primary,
        };
        assert_eq!(option_role(&o("y", true)), OptionRole::Primary);
        assert_eq!(option_role(&o("a", false)), OptionRole::Secondary);
        assert_eq!(option_role(&o("n", false)), OptionRole::Deny);
    }
}
