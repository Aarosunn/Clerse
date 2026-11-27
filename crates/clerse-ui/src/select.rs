//! Pure scene logic the workbench needs: message order, selection, which windows are drawn and
//! what each window entity is told. No gpui; unit-tested.

use std::collections::{HashMap, HashSet};

use crate::scene::{Body, Composer, Item, LinkKind, PermOption, Rect, Scene, Win, WinId};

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

/// Make `id` the selected window: it takes the full composer, the old one gets a compact reply
/// box, and the crumb follows. Keeps `Scene::validate` true. Fixture-mode stand-in until P3
/// re-derives the scene from the model.
pub fn select_window(scene: &mut Scene, id: WinId) {
    if scene.selected == Some(id) || !scene.windows.iter().any(|w| w.id == id) {
        return;
    }
    let mut template = None;
    if let Some(old) = scene.selected
        && let Some(w) = scene.windows.iter_mut().find(|w| w.id == old)
    {
        let placeholder = format!("Reply on {}", branch_of(w));
        if let Body::Thread { composer, .. } = &mut w.body
            && matches!(composer, Composer::Full { .. })
        {
            template = Some(std::mem::replace(
                composer,
                Composer::Compact { placeholder },
            ));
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
    *composer = match template {
        Some(Composer::Full {
            placeholder,
            mode,
            continue_selected,
            context_tokens,
            context_fill,
            model,
            ..
        }) => Composer::Full {
            branch: branch.clone(),
            placeholder,
            mode,
            continue_selected,
            context_tokens,
            context_fill,
            model,
        },
        _ => Composer::Full {
            branch: branch.clone(),
            placeholder: "Reply, or press / for commands".into(),
            mode: "normal".into(),
            continue_selected: true,
            context_tokens: String::new(),
            context_fill: 0.,
            model: String::new(),
        },
    };
    if scene.crumb.len() >= 3 {
        scene.crumb[1].text = title;
        scene.crumb[2].text = branch;
    }
}

fn union(a: Rect, b: Rect) -> Rect {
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
pub fn drawn_rects(scene: &Scene, hidden: &HashSet<WinId>) -> Vec<(WinId, Rect)> {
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

/// What one window entity is told about the scene.
#[derive(Debug, Clone, PartialEq)]
pub struct WinView {
    /// The window, with each attachment marked open while its window is shown.
    pub win: Win,
    /// Items a line leaves from without a margin button: branch sources and tool lines that
    /// produced an attachment (they get a probe).
    pub anchored: Vec<usize>,
    /// Other members of this window's stack, back to front (only their tabs show).
    pub stack_back: Vec<Win>,
}

/// Every window's view, in scene order.
pub fn window_views(scene: &Scene, hidden: &HashSet<WinId>) -> Vec<WinView> {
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
            let mut win = w.clone();
            if let Body::Thread { items, .. } = &mut win.body {
                for it in items {
                    if let Item::Assistant { attachments, .. } = it {
                        for a in attachments {
                            if let Some(t) = a.opens {
                                a.active = !hidden.contains(&t);
                            }
                        }
                    }
                }
            }
            let stack_back = match w.stack.and_then(|s| members.get(&s)) {
                Some(m) if m.last().map(|f| f.id) == Some(w.id) => {
                    m[..m.len() - 1].iter().map(|b| (*b).clone()).collect()
                }
                _ => vec![],
            };
            WinView {
                win,
                anchored: anchored.remove(&w.id).unwrap_or_default(),
                stack_back,
            }
        })
        .collect()
}

/// How a permission option is drawn. Keys are the product's (PLAN §5): y allow, a always,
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
        select_window(&mut s, 3);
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
        let Body::Thread { items, .. } = &main.win.body else {
            panic!()
        };
        let opened: Vec<bool> = items
            .iter()
            .flat_map(|i| match i {
                Item::Assistant { attachments, .. } => attachments
                    .iter()
                    .filter(|a| a.opens == Some(7))
                    .map(|a| a.active)
                    .collect(),
                _ => vec![],
            })
            .collect();
        assert_eq!(opened, vec![false]);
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
