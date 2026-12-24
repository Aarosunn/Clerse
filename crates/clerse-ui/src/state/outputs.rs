use super::*;
use clerse_protocol::{ToolOutput, ViewId};
use std::sync::Arc;

struct Output {
    node: NodeId,
    call: String,
    text: Option<Arc<str>>,
}

#[derive(Default)]
pub(super) struct Outputs(Vec<Output>);

impl Outputs {
    pub(super) fn forget_asked(&mut self) {
        self.0.retain(|o| o.text.is_some());
    }

    fn at(&self, node: NodeId, call: &str) -> Option<usize> {
        (self.0.iter()).position(|o| o.node == node && o.call == call)
    }
}

impl Model {
    pub fn whole_output(&self, node: NodeId, call: &str) -> Option<&Arc<str>> {
        self.outputs.0[self.outputs.at(node, call)?].text.as_ref()
    }

    pub fn outputs_shown(&mut self, cards: &[ViewId]) -> Vec<Call> {
        let views = self.views.iter().filter(|v| cards.contains(&v.id));
        let shown: Vec<(NodeId, String)> = views
            .filter_map(|v| crate::viewer::cut_output(self, v))
            .collect();
        (self.outputs.0).retain(|o| shown.iter().any(|(n, c)| (*n, c) == (o.node, &o.call)));
        let mut calls = vec![];
        for (node, call) in shown {
            if self.connected && self.outputs.at(node, &call).is_none() {
                calls.push(Call::ToolOutput {
                    node_id: node,
                    tool_use_id: call.clone(),
                });
                let text = None;
                self.outputs.0.push(Output { node, call, text });
            }
        }
        calls
    }

    pub(super) fn output_answered(&mut self, node: NodeId, call: &str, output: ToolOutput) {
        if let Some(at) = self.outputs.at(node, call) {
            self.outputs.0[at].text = Some(output.text.into());
        }
    }
}
