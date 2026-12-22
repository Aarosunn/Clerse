//! REV4, findings of a review: these fail until they are fixed.

use super::*;
use clerse_protocol::{Shell, ShellStatus};

/// A branch with a running command is cut loose by a `/clear`: the daemon moves the command to the
/// branch's own chat, whose list the app then reads. The end must not leave a copy that runs.
#[test]
fn a_shell_of_a_branch_that_was_cut_loose_is_one_shell() {
    // The order of the chats' lists is a hash map's: each model has its own.
    for _ in 0..40 {
        let mut m = model();
        m.apply(Event::NodeUpdated {
            node: heads_branch(node(3, Some(2), Role::User)),
        });
        m.apply(Event::NodeCreated {
            node: node(5, Some(3), Role::Assistant),
        });
        let shell = |chat: NodeId, status: ShellStatus| -> Shell {
            serde_json::from_value(json!({"id": 9, "project_id": 1, "chat_id": chat,
                "parent_node_id": 5, "tool_call_id": "t", "command": "npm run dev",
                "status": status, "started_at": 0}))
            .unwrap()
        };
        let list = |root| Call::ShellList { node_id: root };
        m.on_response(&list(1), Ok(json!([shell(1, ShellStatus::Running)])));

        let mut loose = heads_branch(node(3, None, Role::User));
        loose.content.detached_from = Some(1);
        m.apply(Event::NodeUpdated { node: loose });
        assert_eq!(m.root_of(5), Some(3));
        m.on_response(&list(3), Ok(json!([shell(3, ShellStatus::Running)])));
        m.apply(Event::ShellUpdated {
            shell: shell(3, ShellStatus::Done),
        });

        let by_reply = m.shells_by_reply();
        let shown: Vec<_> = by_reply[&5].iter().map(|s| s.status).collect();
        assert_eq!(shown, [ShellStatus::Done]);
        assert_eq!(m.shell(9).map(|s| s.status), Some(ShellStatus::Done));
    }
}
