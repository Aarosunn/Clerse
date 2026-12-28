use std::collections::{HashMap, HashSet};

use crate::canvas::scene::{Body, Composer, LinkKind, PermOption, Rect, Scene, Win, WinId};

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
        mode: "normal",
        context_tokens: String::new(),
        agents: 0,
        context_fill: 0.,
        context_base: None,
        model_id: None,
        context: Default::default(),
        model: String::new(),
        effort: String::new(),
        repos: None,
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

pub fn drawn_rects(scene: &Scene, hidden: &HashSet<WinId>) -> Vec<(WinId, Rect)> {
    let rects = plain_rects(scene, hidden);
    let Some(e) = scene.expanded else {
        return rects;
    };
    let drawn = rects.iter().any(|(id, _)| *id == e.win);
    drawn.then_some((e.win, e.rect)).into_iter().collect()
}

fn plain_rects(scene: &Scene, hidden: &HashSet<WinId>) -> Vec<(WinId, Rect)> {
    scene
        .windows
        .iter()
        .filter(|w| !hidden.contains(&w.id))
        .map(|w| (w.id, w.rect))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineStart {
    pub item: usize,
    pub call: Option<usize>,
    pub to: WinId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WinView<'a> {
    pub win: &'a Win,
    pub anchored: Vec<LineStart>,
    pub expanded: Option<Rect>,
    pub tile: bool,
    pub staged: bool,
}

pub fn window_views(scene: &Scene) -> Vec<WinView<'_>> {
    let mut anchored: HashMap<WinId, Vec<LineStart>> = HashMap::new();
    for l in &scene.links {
        if l.kind == LinkKind::Branch || l.from_attachment.is_none() {
            anchored.entry(l.from_win).or_default().push(LineStart {
                item: l.from_item,
                call: l.from_call,
                to: l.to_win,
            });
        }
    }
    scene
        .windows
        .iter()
        .map(|w| WinView {
            win: w,
            anchored: anchored.remove(&w.id).unwrap_or_default(),
            expanded: scene.expanded.filter(|e| e.win == w.id).map(|e| e.rect),
            tile: scene.tiled(w),
            staged: scene.focus,
        })
        .collect()
}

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
    use crate::canvas::scene::Item;
    use crate::fixtures;

    #[test]
    fn message_order_skips_folded_hidden_and_non_thread_windows() {
        let s = fixtures::load("canvas-1").unwrap();
        let all = message_order(&s, &HashSet::new());
        assert_eq!(all.first(), Some(&(1, 0)));
        assert_eq!(all.len(), 8 + 2 + 3);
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
        let w1 = s.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread {
            composer: Composer::Compact { placeholder },
            ..
        } = &w1.body
        else {
            panic!("window 1 should be compact");
        };
        assert_eq!(placeholder, &format!("Reply on {}", branch_of(w1)));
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
        let diff = s
            .windows
            .iter()
            .find(|w| matches!(w.body, Body::Unified { .. }))
            .unwrap()
            .id;
        select_window(&mut s, diff, &mut saved);
        assert_eq!(s.selected, Some(1));
    }

    #[test]
    fn window_views_mark_hidden_attachments_closed_and_anchor_sources() {
        let s = fixtures::load("canvas-1").unwrap();
        let v = window_views(&s);
        let main = v.iter().find(|w| w.win.id == 1).unwrap();
        let Body::Thread { items, .. } = &main.win.body else {
            panic!("a thread")
        };
        let attached = items.iter().flat_map(|it| match it {
            Item::Assistant { attachments, .. } => attachments.as_slice(),
            _ => &[],
        });
        let opens: Vec<WinId> = attached.filter_map(|a| a.opens).collect();
        let closed = |hidden: &HashSet<WinId>| -> Vec<WinId> {
            let drawn = drawn_rects(&s, hidden);
            let gone = |t: &WinId| !drawn.iter().any(|(w, _)| w == t);
            opens.iter().copied().filter(gone).collect()
        };
        assert_eq!(closed(&HashSet::new()), Vec::<WinId>::new());
        assert_eq!(closed(&[7].into()), vec![7]);
        let mut branch_items: Vec<usize> = s
            .links
            .iter()
            .filter(|l| l.kind == LinkKind::Branch && l.from_win == 1)
            .map(|l| l.from_item)
            .collect();
        branch_items.sort();
        let mut a: Vec<usize> = main.anchored.iter().map(|l| l.item).collect();
        a.sort();
        assert_eq!(a, branch_items);
    }

    #[test]
    fn option_roles_come_from_the_option_not_its_position() {
        let o = |key: &str, primary| PermOption {
            key: key.into(),
            label: String::new(),
            short: None,
            tip: None,
            primary,
            picked: None,
        };
        assert_eq!(option_role(&o("y", true)), OptionRole::Primary);
        assert_eq!(option_role(&o("a", false)), OptionRole::Secondary);
        assert_eq!(option_role(&o("n", false)), OptionRole::Deny);
    }
}
