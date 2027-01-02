use clerse_protocol::{AgentStatus, NodeId, NodeStatus};
use clerse_theme::components::{DotState, RailChat};
use gpui::SharedString;

use crate::canvas::scene::Section;
use crate::state::Model;

pub(super) fn numbers(model: &Model, sections: &[Section]) -> Vec<RailChat> {
    let chats = model.numbered_chats();
    if chats.is_empty() {
        return vec![];
    }
    let here = model.live_selected().and_then(|at| model.chat_of(at));
    let asking = crate::hub::live::waiting(&model.permissions, &model.menu);
    let asked: Vec<NodeId> = asking.filter_map(|r| model.chat_of(r.node_id)).collect();
    let streaming = (model.nodes.iter()).filter(|n| n.status == NodeStatus::Streaming);
    let replying: Vec<NodeId> = streaming.filter_map(|n| model.chat_of(n.id)).collect();
    let waits = |chat: NodeId| {
        let its = |n| model.chat_of(n) == Some(chat);
        asked.contains(&chat) || model.folder_card(its).is_some()
    };
    let works = |chat: NodeId| {
        let mut agents = model.agents_of(chat).iter();
        replying.contains(&chat) || agents.any(|a| a.status == AgentStatus::Running)
    };
    let repo = model
        .current_project()
        .map_or_default(|p| SharedString::from(&p.name));
    let name = |chat: NodeId| {
        let its = |s: &&Section| s.tiled.as_ref().is_some_and(|t| t.chat == chat);
        sections
            .iter()
            .find(its)
            .map_or_default(|s| s.label.clone())
    };
    (chats.into_iter())
        .map(|(number, id)| RailChat {
            id,
            name: name(id),
            repo: repo.clone(),
            number,
            here: here == Some(id),
            dot: if waits(id) {
                DotState::Waiting
            } else if works(id) {
                DotState::Running
            } else {
                DotState::None
            },
        })
        .collect()
}
