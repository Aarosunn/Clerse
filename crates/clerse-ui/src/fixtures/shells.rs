//! `canvas-shell-tabs`: a chat that left four commands running in the background (two still run, one
//! failed, one passed), live but without a daemon (`Workbench::show_shells`).

use clerse_protocol::{
    Call, PermissionMode, Shell, ShellId, ShellOutput, ShellStatus, ToolCall, ToolKind,
};

use super::derived::{agent, you};
use super::sides::loaded;
use crate::state::Model;

/// Each shell's command and what it wrote.
const SHELLS: [(&str, &str); 4] = [
    (
        "npm run dev",
        "> shop@0.4.0 dev\n> vite\n\n  VITE v7.1.2  ready in 412 ms\n\n  \u{279c}  Local:   http://localhost:5173/\n\n[vite] hmr update /src/cart/Total.tsx\n[vite] hmr update /src/cart/Row.tsx\n[vite] hmr update /src/lib/price.ts\n[vite] page reload /src/cart/Total.tsx\n",
    ),
    (
        "npx vitest --watch",
        " DEV  v3.2.4 ~/shop\n\n \u{2713} src/cart/Row.test.tsx (9 tests) 6ms\n \u{2713} src/cart/Total.test.tsx (12 tests) 23ms\n\n      Tests  21 passed (21)\n       PASS  Waiting for file changes...\n",
    ),
    (
        "npm run build",
        "> shop@0.4.0 build\n> tsc && vite build\n\nsrc/cart/Row.tsx:4:10 - error TS2305: Module '\"../lib/price\"' has no exported member 'formatPrice'.\n\n4 import { formatPrice } from \"../lib/price\";\n           ~~~~~~~~~~~\n\nFound 1 error in src/cart/Row.tsx:4\n",
    ),
    (
        "npx playwright test",
        "Running 18 tests using 3 workers\n\n  \u{2713}   1 [chromium] \u{203a} home \u{203a} shows the featured items\n\n  18 passed (6.9s)\n",
    ),
];

pub fn model() -> Model {
    let now = crate::chat::live::unix_ms();
    let shell = |id: ShellId, status, ago: i64, ran: i64| Shell {
        id,
        project_id: 1,
        chat_id: 1,
        parent_node_id: 2,
        tool_call_id: format!("t{id}"),
        command: SHELLS[id as usize - 1].0.into(),
        title: String::new(),
        status,
        exit_code: match status {
            ShellStatus::Done => Some(0),
            ShellStatus::Failed => Some(1),
            _ => None,
        },
        started_at: now - ago * 1_000,
        ended_at: (status != ShellStatus::Running).then_some(now - (ago - ran) * 1_000),
        waited: false,
        told: status == ShellStatus::Failed,
    };
    let shells = vec![
        shell(1, ShellStatus::Running, 124, 0),
        shell(2, ShellStatus::Running, 122, 0),
        shell(3, ShellStatus::Failed, 120, 2),
        shell(4, ShellStatus::Done, 100, 7),
    ];
    let mut nodes = vec![
        you(1, None, "Start the site and check the build."),
        agent(
            2,
            Some(1),
            "Starting the site and the test watcher, and checking the build. The build failed on an old import in `Row.tsx`. I fixed it and started the browser tests.",
        ),
    ];
    nodes[1].content.tools = (shells.iter())
        .map(|s| ToolCall {
            id: s.tool_call_id.clone(),
            name: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": s.command, "run_in_background": true}),
            result: Some("Command running in background".into()),
            ..Default::default()
        })
        .collect();
    let list = Call::ShellList { node_id: 1 };
    loaded(nodes, list, serde_json::json!(shells))
}

/// `canvas-shell-rights`: the same of a Codex chat that was in Bypass and is in Auto now.
pub fn old_rights() -> Model {
    let mut m = model();
    let accounts = serde_json::json!(super::accounts());
    m.on_response(&Call::AccountList {}, Ok(accounts));
    for n in &mut m.nodes {
        n.account_id = 4;
        n.content.permission_mode = Some(PermissionMode::Bypass);
    }
    let (node_id, mode) = (1, PermissionMode::Auto);
    m.apply(clerse_protocol::Event::ChatModeUpdated {
        node_id,
        mode,
        bypass_cli: None,
    });
    m
}

/// Every shell has a tab, and has written what it does here.
pub fn write_output(m: &mut Model) -> Vec<Call> {
    let ids: Vec<ShellId> = (1..).take(SHELLS.len()).collect();
    m.shells_shown(&ids, &[]);
    m.shells_read(&ids);
    for (shell_id, (_, text)) in ids.into_iter().zip(SHELLS) {
        let call = Call::ShellOutput { shell_id, from: 0 };
        let out = ShellOutput {
            from: 0,
            end: text.len() as u64,
            text: text.into(),
        };
        m.on_response(&call, Ok(serde_json::json!(out)));
    }
    vec![]
}
