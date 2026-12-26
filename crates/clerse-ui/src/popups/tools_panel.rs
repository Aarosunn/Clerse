use std::rc::Rc;

use clerse_protocol::{NodeContent, NodeId, ToolCall, ViewState};
use clerse_theme::components as ui;
use clerse_theme::motion::FLASH_TOOL_MS;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};

use crate::app::workbench::{FlashAt, Workbench};
use crate::canvas::scene::{Body, Item, Rect, ToolGroup, WinId};
use crate::popups::after_close;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PanelRow {
    pub uses: Vec<usize>,
    pub kind: String,
    pub target: String,
    pub time: Option<String>,
    pub counts: Option<(usize, usize)>,
    pub opens: bool,
}

pub(crate) struct ToolsPanel {
    pub win: WinId,
    pub node: NodeId,
    pub first: usize,
    pub rows: Vec<PanelRow>,
    sel_call: Option<usize>,
    serial: usize,
}

#[derive(Default)]
pub(crate) struct ToolsPopup {
    pub panel: Option<ToolsPanel>,
    leaving: Option<ToolsPanel>,
    serial: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum GroupOpen {
    Diff(usize),
    Panel(Vec<PanelRow>),
}

pub(crate) fn group_open(g: &ToolGroup, c: &NodeContent) -> Option<GroupOpen> {
    if g.rows.len() < 2 {
        return None;
    }
    let edits = g.rows[0].verb != "Read" && g.rows[0].verb != "Search";
    let applied = |i: usize| c.tools.get(i).filter(|t| t.applied());
    let mut rows: Vec<PanelRow> = vec![];
    let mut seen: Vec<usize> = vec![];
    for r in g.rows.iter().filter(|r| !r.state.busy()) {
        if seen.contains(&r.index) {
            continue;
        }
        let uses = c.diff_of(r.index);
        let counts = edits.then(|| {
            let changed: Vec<&ToolCall> = uses.iter().filter_map(|&i| applied(i)).collect();
            crate::derive::counts_of(&changed)
        });
        seen.extend(&uses);
        rows.push(PanelRow {
            uses,
            kind: r.verb.clone(),
            target: r.target.clone(),
            time: r.time_text().filter(|_| !edits),
            counts,
            opens: r.opens,
        });
    }
    match &rows[..] {
        [] => None,
        [one] if !g.state.busy() => Some(GroupOpen::Diff(one.uses[0])),
        _ => Some(GroupOpen::Panel(rows)),
    }
}

impl Workbench {
    fn open_of_group(&self, win: WinId, node: NodeId, first: usize) -> Option<GroupOpen> {
        let l = self.live_ref()?;
        let w = self.scene.windows.iter().find(|w| w.id == win)?;
        let Body::Thread { items, .. } = &w.body else {
            return None;
        };
        let group = (items.iter().enumerate())
            .filter(|(i, _)| l.node_of_item.get(&(win, *i)) == Some(&node))
            .flat_map(|(_, it)| std::iter::once(it).chain(it.minimised()))
            .find_map(|it| match it {
                Item::ToolGroup(g) if g.rows.first().is_some_and(|r| r.index == first) => Some(g),
                _ => None,
            })?;
        group_open(group, &l.model.message(node)?.content)
    }

    pub(crate) fn click_group(
        &mut self,
        win: WinId,
        node: NodeId,
        first: usize,
        cx: &mut Context<Self>,
    ) {
        let panel = self.tools.panel.as_ref();
        if panel.is_some_and(|p| p.node == node && p.first == first) {
            return self.close_tools_panel(cx);
        }
        match self.open_of_group(win, node, first) {
            Some(GroupOpen::Diff(t)) => self.open_tool(node, t, cx),
            Some(GroupOpen::Panel(rows)) => self.open_tools_panel(win, node, first, rows, cx),
            None => {}
        }
    }

    fn open_tools_panel(
        &mut self,
        win: WinId,
        node: NodeId,
        first: usize,
        rows: Vec<PanelRow>,
        cx: &mut Context<Self>,
    ) {
        self.tools.serial += 1;
        self.tools.leaving = None;
        self.tools.panel = Some(ToolsPanel {
            win,
            node,
            first,
            rows,
            sel_call: None,
            serial: self.tools.serial,
        });
        if let Some(l) = self.live_mut() {
            l.model.open_tools();
            l.model.status.clear();
            l.dirty = true;
        }
        self.pan_for_left_popup(win);
        cx.notify();
    }

    pub(crate) fn close_tools_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.tools.panel.take() {
            let serial = p.serial;
            self.tools.leaving = Some(p);
            after_close(cx, move |t| {
                if t.tools.leaving.as_ref().is_some_and(|p| p.serial == serial) {
                    t.tools.leaving = None;
                }
            });
        }
        if let Some(l) = self.live_mut()
            && l.model.tools_open()
        {
            l.model.close_left_popup();
            l.dirty = true;
        }
        cx.notify();
    }

    fn open_panel_row(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(p) = &mut self.tools.panel else {
            return;
        };
        let Some(row) = p.rows.get(i) else {
            return;
        };
        let (node, index, opens) = (p.node, row.uses[0], row.opens);
        p.sel_call = Some(index);
        if opens {
            self.open_tool(node, index, cx);
            self.flash_window(FlashAt::Tool(node, index), FLASH_TOOL_MS, cx);
        }
        cx.notify();
    }

    pub(crate) fn sync_tools_panel(&mut self) {
        let Some(p) = &self.tools.panel else {
            return;
        };
        let gone = !self.scene.windows.iter().any(|w| w.id == p.win);
        if gone
            && self.live_ref().is_some_and(|l| l.model.tools_open())
            && let Some(l) = self.live_mut()
        {
            l.model.close_left_popup();
        }
        if gone || !self.live_ref().is_some_and(|l| l.model.tools_open()) {
            self.tools.panel = None;
        }
    }

    pub(crate) fn follow_tools_group(&mut self) {
        let Some(p) = &self.tools.panel else {
            return;
        };
        if let Some(GroupOpen::Panel(rows)) = self.open_of_group(p.win, p.node, p.first)
            && let Some(p) = &mut self.tools.panel
        {
            p.rows = rows;
        }
    }

    pub(crate) fn tools_items(
        &self,
        rects: &[(WinId, Rect)],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (p, closing) = match (&self.tools.panel, &self.tools.leaving) {
            (Some(p), _) => (p, false),
            (None, Some(p)) => (p, true),
            (None, None) => return vec![],
        };
        let Some((_, r)) = rects.iter().find(|(w, _)| *w == p.win) else {
            return vec![];
        };
        let r = self.under_tab(p.win, *r);
        let chat = gpui::Bounds::new(gpui::point(r.x, r.y), gpui::size(r.w, r.h));
        let (top, max_h) = ui::left_popup_place(chat);
        let model = self.live_ref().map(|l| &l.model);
        let reply = model.and_then(|m| Some((m, m.message(p.node)?)));
        let open = |uses: &[usize]| {
            reply
                .and_then(|(m, n)| crate::viewer::holder(m, n, uses))
                .is_some_and(|v| v.state == ViewState::Open)
        };
        let rows = (p.rows.iter())
            .map(|r| ui::ToolsRow {
                open: open(&r.uses),
                kind: r.kind.clone().into(),
                target: r.target.clone().into(),
                time: r.time.clone().map(Into::into),
                counts: r.counts,
            })
            .collect();
        let (a, b) = (cx.entity().downgrade(), cx.entity().downgrade());
        let selected = (p.sel_call).and_then(|t| p.rows.iter().position(|r| r.uses.contains(&t)));
        let body = ui::tools_list(
            rows,
            selected,
            Rc::new(move |i, _: &mut Window, cx| {
                a.update(cx, |t, cx| t.open_panel_row(i, cx)).ok();
            }),
            Rc::new(move |_, cx| {
                b.update(
                    cx,
                    super::super::app::workbench::Workbench::close_tools_panel,
                )
                .ok();
            }),
        );
        let reveal = ("tools-panel", p.serial);
        let inside = self.scene.expanded.is_some_and(|e| e.win == p.win);
        let shell = if inside {
            let x = r.x + ui::LEFT_POPUP_INSIDE_INSET;
            div()
                .absolute()
                .left(u(x))
                .top(u(top))
                .child(ui::left_popup_inside(
                    reveal,
                    closing,
                    true,
                    Some(max_h),
                    LEFT_POPUP_BARE,
                    body,
                ))
        } else {
            let o = ui::left_popup_origin(ui::left_popup_rect(chat, top, 0.));
            div()
                .absolute()
                .left(u(o.x))
                .top(u(o.y))
                .child(ui::left_popup(
                    reveal,
                    closing,
                    true,
                    Some(max_h),
                    LEFT_POPUP_BARE,
                    body,
                ))
        };
        vec![
            shell
                .debug_selector(|| "tools-panel".to_string())
                .into_any_element(),
        ]
    }
}
