use clerse_protocol::{Call, NodeId, View, ViewItem, ViewKind, ViewState};
use clerse_theme::components as ui;
use clerse_theme::tokens::{TYPE_BODY, u};
use gpui::{
    AnyElement, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};

use super::Out;
use crate::chat::window::ThreadWindow;
use crate::state::Model;
use crate::viewer;

const PAD: f32 = 12.;
const AROUND: (f32, f32) = (28., 56.);
const TALLEST: f32 = 760.;
const TAKE_OUT: &str = "take a figure out of its reply";

pub(crate) fn card_size((w, h): (f32, f32)) -> (f32, f32) {
    (w + AROUND.0, (h + AROUND.1).min(TALLEST))
}

pub(crate) fn title(source: &str) -> String {
    let name = clerse_genui::figure::name_of(source);
    viewer::cut(name.as_deref().unwrap_or("figure"), 200)
}

fn card_of<'a>(model: &'a Model, node: NodeId, block: &str) -> Option<&'a View> {
    let made_from = |v: &&View| {
        v.item.kind == ViewKind::Figure
            && v.item.node_id == Some(node)
            && v.item.path.as_deref() == Some(block)
    };
    model.views.iter().rev().find(made_from)
}

pub(crate) fn out(model: &Model) -> Out {
    let out = |v: &&View| v.item.kind == ViewKind::Figure && v.state != ViewState::Closed;
    (model.views.iter().filter(out))
        .filter_map(|v| Some((v.item.node_id?, v.item.path.clone()?)))
        .collect()
}

impl Model {
    pub(crate) fn figure_text<'a>(&'a self, node: NodeId, block: &str, now: &'a str) -> &'a str {
        let card = card_of(self, node, block);
        card.and_then(|v| v.item.text.as_deref()).unwrap_or(now)
    }

    pub(crate) fn figure_out(&mut self, node: NodeId, block: &str, source: &str) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        if let Some(v) = card_of(self, node, block).map(|v| v.id) {
            let Some((undo, _)) = viewer::state_step(self, v, ViewState::Open) else {
                return vec![];
            };
            let open = Call::ViewUpdate {
                view_id: v,
                state: Some(ViewState::Open),
                item: None,
                linked_id: None,
                unlink: false,
                place: None,
                tile: true,
            };
            return self.act(TAKE_OUT, vec![undo], vec![open]);
        }
        let Some(project_id) = self.project else {
            return vec![];
        };
        vec![Call::ViewCreate {
            project_id,
            node_id: Some(node),
            linked_id: None,
            state: ViewState::Open,
            item: ViewItem {
                kind: ViewKind::Figure,
                title: title(source),
                node_id: Some(node),
                tool_use_id: None,
                path: Some(block.to_string()),
                text: Some(source.to_string()),
                media_type: None,
                data: None,
                versions: vec![],
            },
        }]
    }

    pub(crate) fn figure_made(&mut self, v: &View) {
        if v.item.kind == ViewKind::Figure {
            let _ = self.act(
                TAKE_OUT,
                vec![Call::ViewDelete { view_id: v.id }],
                vec![Call::ViewRestore { view_id: v.id }],
            );
        }
    }

    pub(crate) fn figure_there(&self, node: NodeId, block: &str) -> Option<(i64, Call)> {
        let v = card_of(self, node, block).filter(|v| v.state == ViewState::Open)?;
        let undo = [
            Call::ViewDelete { view_id: v.id },
            viewer::state_call(v.id, ViewState::Closed),
        ];
        let made_by = undo.into_iter().find(|c| self.takes_back(c))?;
        Some((v.id, made_by))
    }
}

impl ThreadWindow {
    pub(crate) fn figure_body(&self, source: &str) -> AnyElement {
        let code = ui::text(TYPE_BODY, clerse_theme::tokens::TEXT_PROSE)
            .whitespace_normal()
            .debug_selector(|| "figure-text".into())
            .child(source.to_string())
            .into_any_element();
        div()
            .id(("figure", self.win.id as usize))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(div().w_full().p(u(PAD)).child(match self.draws_figures {
                true => super::on_card(&self.figures, source, TYPE_BODY, code),
                false => code,
            }))
            .into_any_element()
    }
}
