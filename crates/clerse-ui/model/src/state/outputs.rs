use super::*;
use crate::viewer::{cut_outputs, cut_read_of_docked};
use clerse_protocol::{ToolOutput, ViewId};
use std::sync::Arc;

struct Output {
    node: NodeId,
    call: String,
    whole: Option<Arc<ToolOutput>>,
}

#[derive(Default)]
pub(super) struct Outputs(Vec<Output>);

impl Outputs {
    pub(super) fn forget_asked(&mut self) {
        self.0.retain(|o| o.whole.is_some());
    }

    fn at(&self, node: NodeId, call: &str) -> Option<usize> {
        (self.0.iter()).position(|o| o.node == node && o.call == call)
    }
}

impl Model {
    pub fn whole_output(&self, node: NodeId, call: &str) -> Option<&Arc<ToolOutput>> {
        self.outputs.0[self.outputs.at(node, call)?].whole.as_ref()
    }

    pub fn outputs_shown(&mut self, cards: &[ViewId]) -> Vec<Call> {
        let views = self.views.iter().filter(|v| cards.contains(&v.id));
        let compared = (self.views.iter()).filter_map(|v| cut_read_of_docked(self, v));
        let shown: Vec<(NodeId, String)> =
            (views.flat_map(|v| cut_outputs(self, v)).chain(compared)).collect();
        (self.outputs.0).retain(|o| shown.iter().any(|(n, c)| (*n, c) == (o.node, &o.call)));
        let mut calls = vec![];
        for (node, call) in shown {
            if self.connected && self.outputs.at(node, &call).is_none() {
                calls.push(Call::ToolOutput {
                    node_id: node,
                    tool_use_id: call.clone(),
                });
                let whole = None;
                self.outputs.0.push(Output { node, call, whole });
            }
        }
        calls
    }

    pub(super) fn output_answered(&mut self, node: NodeId, call: &str, output: ToolOutput) {
        if let Some(at) = self.outputs.at(node, call) {
            self.outputs.0[at].whole = Some(output.into());
        }
    }
}
