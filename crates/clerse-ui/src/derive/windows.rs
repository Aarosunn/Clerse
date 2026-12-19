//! Window builders: View windows, threads and their windows, tab status.

use super::*;

/// View `v` as a window: the tab strip names its tabs, the body is the shown tab's. The window
/// tab says "View" and how many tabs it holds; a minimised View is folded (drawn as tab + base).
pub(super) fn view_window(
    model: &Model,
    ui: &UiState,
    v: &clerse_protocol::View,
    rect: Rect,
) -> Win {
    let shown = shown_tab(ui, v);
    let (kind, _, mut body) =
        viewer::tab_window_cached(model, (v.id, shown), &v.tabs[shown], &ui.image_cache);
    if v.tabs[shown].kind == clerse_protocol::ViewKind::Progress {
        body = viewer::progress_body(model, v, &v.tabs[shown]);
    }
    Win {
        about: None,
        agents: None,
        id: viewer::view_win(v.id),
        section: None,
        kind,
        title: "View".into(),
        meta: Some(v.tabs.len().to_string()),
        status: TabStatus::None,
        turn_time: None,
        mode: None,
        folded: v.state == clerse_protocol::ViewState::Minimised,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: ui.view_sel == Some(v.id),
        linked: v.linked_id.is_some(),
        scale: 1.0,
        branch: None,
        chat: false,
        rect,
        body,
        tabs: v
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| WinTab {
                id: viewer::tab_id(v.id, i),
                title: if t.kind == clerse_protocol::ViewKind::Progress {
                    viewer::progress_title(model, v, t)
                } else {
                    t.title.clone()
                },
                active: i == shown,
            })
            .collect(),
    }
}

pub(super) struct Ctx<'a> {
    pub(super) model: &'a Model,
    /// Node id to its position in `model.nodes`.
    pub(super) index: &'a HashMap<NodeId, usize>,
    /// The attempts of each message (ADR 0016).
    pub(super) groups: &'a AttemptGroups,
    pub(super) ui: &'a UiState,
    pub(super) now_ms: i64,
    pub(super) selected_win: Option<WinId>,
}

pub(super) const ZERO: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 0.,
    h: 0.,
};

pub(crate) struct Thread {
    /// The window id: the head's first attempt (the head itself unless its message was retried).
    pub(crate) head: NodeId,
    /// Indices into `Model::nodes`, head first (the shown attempt of the head's message).
    pub(crate) nodes: Vec<usize>,
}

/// The threads to draw, and how nodes that are not drawn are reached.
pub(crate) struct Threads {
    /// In tree order (see `threads`).
    pub(crate) list: Vec<Thread>,
    /// Every node inside an attempt that is not shown (ADR 0016), and the drawn node that stands
    /// for it: the shown attempt of that message. Lines to and from a hidden node use it.
    pub(crate) stand_in: HashMap<NodeId, NodeId>,
    pub(crate) groups: AttemptGroups,
}

/// Threads in tree order, every message at its newest attempt (see `thread_map`).
pub(crate) fn threads(nodes: &[Node], fork_heads: &BTreeSet<NodeId>) -> Vec<Thread> {
    thread_map(nodes, fork_heads, &HashMap::new()).list
}

/// Threads in tree order, each message at the attempt `picks` shows (ADR 0016). `nodes` is in
/// preorder (a parent before its children).
pub(crate) fn thread_map(
    nodes: &[Node],
    fork_heads: &BTreeSet<NodeId>,
    picks: &HashMap<NodeId, AttemptPick>,
) -> Threads {
    let index: HashMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let groups = AttemptGroups::new(nodes, &index, fork_heads);
    let parent_of = |n: &Node| n.parent_id.filter(|p| index.contains_key(p));
    // A fork head, or a later attempt of one: it starts a thread of its own.
    let is_fork = |n: &Node| fork_heads.contains(&groups.origin(n.id));
    // The continuation of each node: the shown attempt of its lowest-id message that is not a
    // fork. An unsent draft ranks after every sent message (probe 2026-12-11): a draft whose
    // fork-head mark was lost must not take the chat's next slot from what was sent after it.
    let mut first: HashMap<NodeId, (bool, NodeId)> = HashMap::new();
    for n in nodes {
        let Some(p) = parent_of(n).filter(|_| !is_fork(n)) else {
            continue;
        };
        let rank = (n.status == NodeStatus::Draft, groups.origin(n.id));
        let e = first.entry(p).or_insert(rank);
        *e = (*e).min(rank);
    }
    let next: HashMap<NodeId, usize> = first
        .into_iter()
        .map(|(p, (_, o))| (p, groups.shown(nodes, index[&o], picks)))
        .collect();
    // Attempts that are not shown, and everything under them except deliberate forks, are not
    // drawn; each gets the shown attempt it hides behind (preorder: parents first). A fork (or an
    // attempt of one) under a hidden node is not hidden with it: its own shown attempt stands in.
    let mut stand_in: HashMap<NodeId, NodeId> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let hidden_parent = (!is_fork(n))
            .then(|| parent_of(n).and_then(|p| stand_in.get(&p).copied()))
            .flatten();
        let shown = groups.shown(nodes, i, picks);
        if shown != i {
            stand_in.insert(n.id, hidden_parent.unwrap_or(nodes[shown].id));
        } else if let Some(s) = hidden_parent {
            stand_in.insert(n.id, s);
        }
    }
    // Heads that hang off each drawn node (roots under None), oldest message first. A fork inside
    // a hidden attempt hangs off that attempt's stand-in.
    let mut forks: HashMap<Option<NodeId>, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if stand_in.contains_key(&n.id) {
            continue;
        }
        let p = parent_of(n);
        if p.is_none_or(|p| next.get(&p) != Some(&i)) {
            let at = p.map(|p| stand_in.get(&p).copied().unwrap_or(p));
            forks.entry(at).or_default().push(i);
        }
    }
    for heads in forks.values_mut() {
        heads.sort_by_key(|&i| groups.origin(nodes[i].id));
    }
    // Thread-level preorder: a thread, then the threads forked from its chain, top to bottom.
    // (Node preorder would list a fork off an early message after the whole rest of the chain.)
    let mut list = vec![];
    let mut todo: Vec<usize> = forks
        .get(&None)
        .into_iter()
        .flatten()
        .rev()
        .copied()
        .collect();
    while let Some(h) = todo.pop() {
        let mut chain = vec![h];
        while let Some(&c) = next.get(&nodes[*chain.last().unwrap()].id) {
            chain.push(c);
        }
        for &i in chain.iter().rev() {
            todo.extend(forks.get(&Some(nodes[i].id)).into_iter().flatten().rev());
        }
        list.push(Thread {
            head: groups.origin(nodes[h].id),
            nodes: chain,
        });
    }
    Threads {
        list,
        stand_in,
        groups,
    }
}

/// A thread window (or the empty project's "New chat" when `head` is None). Fills the item maps.
pub(super) fn thread_win(
    ctx: &Ctx,
    d: &mut Derived,
    head: Option<NodeId>,
    chain: &[usize],
    rect: Rect,
) -> Win {
    let model = ctx.model;
    let id = head.map_or(EMPTY_WIN, |h| h as WinId);
    let nodes: Vec<&Node> = chain.iter().map(|&i| &model.nodes[i]).collect();
    let mut items = vec![];
    // The head node carries the window's metadata: a message's first attempt, so a retried first
    // message keeps the chat's title, description and epoch.
    let head_node = head
        .and_then(|h| ctx.index.get(&h))
        .map(|&i| &model.nodes[i]);
    // A chat (a thread that starts at a root node) carries its metadata on that root.
    let chat_root = head_node.filter(|n| n.parent_id.is_none());
    // The daemon's window the chain on screen continues: its mode and `/clear` epoch.
    let daemon = head.and(nodes.last()).map(|tip| DaemonWindow {
        tip: tip.id,
        head: known_or_guessed_head(model, &nodes, tip),
    });
    if let Some(w) = daemon {
        d.daemon_window.insert(id, w);
    }
    let session_head = daemon.map(|w| w.head);
    let session_node = session_head
        .and_then(|h| ctx.index.get(&h))
        .map(|&i| &model.nodes[i]);
    // The plan card (V010-SPEC 10) stands where the thread last used a Task tool and shows the
    // daemon's plan at the thread's tip (`Model::plan_at`); Task tool lines are not drawn.
    let plan_anchor = nodes
        .iter()
        .rev()
        .find(|n| n.content.tools.iter().any(|t| is_task_tool(&t.name)))
        .map(|n| n.id);
    let plan = plan_anchor
        .and(nodes.last())
        .and_then(|tip| model.plan_at(tip.id))
        .map(plan_steps)
        .filter(|s| !s.is_empty());
    for (i, n) in nodes.iter().enumerate() {
        let mut push = |items: &mut Vec<Item>, it: Item| {
            d.node_of_item.insert((id, items.len()), n.id);
            items.push(it);
        };
        // A `/clear` happened between the previous message and this one. The divider is not
        // the message's: unmapped, so the cursor and links on this node land on its bubble.
        if i > 0 && n.content.session_epoch > nodes[i - 1].content.session_epoch {
            items.push(Item::Cleared { fresh: false });
        }
        match n.role {
            Role::User => {
                if !n.content.text.is_empty() {
                    let mut blocks = parsed(n.id, &n.content.text, false);
                    // What was attached rides on the bubble (refs from the daemon, not the bytes).
                    if !n.content.attachments.is_empty() {
                        let names: Vec<_> = n
                            .content
                            .attachments
                            .iter()
                            .map(|a| a.name.as_str())
                            .collect();
                        blocks.extend(markdown::paragraph(vec![markdown::Inline::plain(format!(
                            "Attached: {}",
                            names.join(", ")
                        ))]));
                    }
                    // The shown attempt of a retried message carries its `‹ n/N ›` pill; "ran
                    // tools" when the reply under it (next in the chain) used a tool.
                    let ran_tools = nodes.get(i + 1).is_some_and(|r| {
                        r.role == Role::Assistant
                            && r.parent_id == Some(n.id)
                            && !r.content.tools.is_empty()
                    });
                    let attempts = ctx.groups.pill(&model.nodes, chain[i], ran_tools);
                    push(&mut items, Item::User { blocks, attempts });
                }
            }
            Role::Assistant => {
                let streaming = n.status == NodeStatus::Streaming;
                push(
                    &mut items,
                    Item::Assistant {
                        blocks: parsed(n.id, &n.content.text, streaming),
                        attachments: n
                            .content
                            .tools
                            .iter()
                            .filter_map(|t| attach_kind(&t.name))
                            .map(|kind| Attachment {
                                kind,
                                opens: None,
                                active: false,
                            })
                            .collect(),
                        streaming,
                    },
                );
                let mine: Vec<&PermissionRequest> = model
                    .permissions
                    .iter()
                    .filter(|r| Some(r.project_id) == model.project && r.node_id == n.id)
                    .collect();
                let plan = plan.as_deref().filter(|_| plan_anchor == Some(n.id));
                let pinned = plan.is_some() && viewer::plan_pinned(model, n.id);
                for it in tool_items(
                    n,
                    ctx.ui,
                    plan,
                    pinned,
                    &mine,
                    &model.permission_reasons,
                    &model.question_answers,
                    ctx.now_ms,
                ) {
                    push(&mut items, it);
                }
            }
        }
        if n.status == NodeStatus::Error {
            let it = if was_cancelled(n) {
                Item::Stopped(turn_ms(n).map(format_duration))
            } else {
                Item::Failed(failure_text(n))
            };
            push(&mut items, it);
        }
    }
    // Cleared with nothing sent since: the divider closes the window. The daemon window's head
    // node carries its epoch (`window_session_epoch`), also after a reconnect.
    if let (Some(head), Some(last)) = (session_node, nodes.last())
        && head.content.window_session_epoch > Some(last.content.session_epoch)
    {
        d.node_of_item.insert((id, items.len()), last.id);
        items.push(Item::Cleared { fresh: true });
    }
    // Pending requests for this thread's nodes (current project only).
    let mut waiting = false;
    for req in &model.permissions {
        if Some(req.project_id) != model.project || !nodes.iter().any(|n| n.id == req.node_id) {
            continue;
        }
        waiting = true;
        d.node_of_item.insert((id, items.len()), req.node_id);
        d.request_of_item
            .insert((id, items.len()), req.request_id.clone());
        let front = model.front_request() == Some(req.request_id.as_str());
        items.push(Item::Permission(card(model, req, front, ctx.now_ms)));
    }

    // A branch (a thread forked from another) can be renamed; a root chat cannot.
    let key = TitleKey::Branch(id);
    if chain
        .first()
        .is_some_and(|&i| model.nodes[i].parent_id.is_some())
    {
        d.title_key.insert(id, key.clone());
    }
    if let Some(root) = chat_root {
        d.title_key.insert(id, TitleKey::Chat(root.id));
    }
    let stored = ctx
        .ui
        .titles
        .get(&key)
        .cloned()
        .or_else(|| chat_root.and_then(|n| n.content.title.clone()));
    // An empty branch is named like its slug ("branch"); only a chat starts as "New chat".
    let unnamed = if head.is_some() && chat_root.is_none() {
        slug("")
    } else {
        "New chat".to_string()
    };
    let title = stored.unwrap_or_else(|| {
        nodes
            .iter()
            .find(|n| n.role == Role::User && !n.content.text.trim().is_empty())
            .map_or(unnamed, |n| title_of(&n.content.text))
    });
    // Every chat's own chain is its "main" (rows = chats); a branch is named after its title.
    let branch = if head.is_none() || chat_root.is_some() {
        "main".to_string()
    } else {
        slug(&title)
    };
    let composer = if ctx.selected_win == Some(id) {
        // The daemon's snapshot at the end of the thread's last finished turn (exact total and
        // window); without one, the header-only meter from the last `result` event.
        let snapshot = nodes.iter().rev().find_map(|n| model.context.get(&n.id));
        let tokens = snapshot
            .map(|u| u.total_tokens)
            .or_else(|| head.and_then(|h| ctx.ui.context_tokens.get(&h)).copied());
        let window = snapshot.map_or(CONTEXT_MAX, |u| u.max_tokens as f64);
        Composer::Full {
            branch: branch.clone(),
            placeholder: "Reply, or press / for commands".into(),
            mode: match model.mode {
                Mode::Normal => "normal",
                Mode::Insert => "insert",
                Mode::Modal => "request",
                Mode::AddProject => "add-project",
            }
            .into(),
            context_tokens: tokens.map(format_tokens).unwrap_or_default(),
            context_fill: tokens.map_or(0., |t| (t as f64 / window).min(1.) as f32),
            context_rows: context_rows(snapshot, tokens),
            model: model.model_label().unwrap_or_else(|| "default".into()),
        }
    } else {
        Composer::Compact {
            placeholder: format!("Reply on {branch}"),
        }
    };
    Win {
        id,
        section: Some(layout::MAIN),
        kind: WinKind::Thread,
        title,
        meta: None,
        status: tab_status(&nodes, waiting, ctx.now_ms),
        // The daemon creates the reply node when the turn starts, so its age is the turn's.
        turn_time: nodes
            .iter()
            .find(|n| n.status == NodeStatus::Streaming)
            .map(|n| format_duration(ctx.now_ms - n.created_at)),
        // The empty project's placeholder has no daemon window to hold a mode.
        mode: session_head.map(|h| model.permission_mode(h)),
        folded: false,
        stack: None,
        dimmed: false,
        // Live threads grow at the bottom: show the newest part.
        scroll_end: true,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: Some(branch),
        chat: head.is_none() || chat_root.is_some(),
        rect,
        about: chat_root.filter(|_| !items.is_empty()).map(|root| About {
            text: root.content.description.clone().unwrap_or_default(),
            by_agent: root.content.described_by == Some(Author::Agent),
            rewriting: model.rewriting(root.id),
        }),
        agents: chat_root.and_then(|root| model.agents_strip(root.id, ctx.now_ms)),
        body: Body::Thread { items, composer },
    }
}

/// The head of the daemon window a thread's shown chain (head first, `tip` last) continues, as
/// far as the daemon has named it ([`DaemonWindow`]). Walking back from `tip`: the head the
/// daemon's answer named for the nearest node (a new tip waits for its own answer, and the chain
/// before it still continues that window), unless a retry / edit attempt comes first (it starts a
/// window of its own). With nothing named, the guess: that attempt, else the chain's first node.
/// The guess is usually right (the daemon makes every retry or edit a window of its own, and forks
/// start threads of their own), but only the daemon knows its boundaries (an old branch or fork
/// can sit inside a thread), so no call is ever named by it.
fn known_or_guessed_head(model: &Model, chain: &[&Node], tip: &Node) -> NodeId {
    for n in chain.iter().rev() {
        if let Some(head) = model.daemon_window(n.id) {
            return head;
        }
        if n.content.resend_of.is_some() {
            return n.id;
        }
    }
    chain.first().map_or(tip.id, |n| n.id)
}

/// What a chat's tab says. A pending request wins; a streaming node is one of the four live
/// states, guessed from what it holds so far; otherwise how the last node ended, or its age.
pub(super) fn tab_status(nodes: &[&Node], waiting: bool, now_ms: i64) -> TabStatus {
    if waiting {
        return TabStatus::Waiting;
    }
    if let Some(n) = nodes.iter().find(|n| n.status == NodeStatus::Streaming) {
        return match n.content.tools.last() {
            None if n.content.text.is_empty() => TabStatus::Thinking,
            Some(t) if t.result.is_none() => match t.name.as_str() {
                "Read" | "Grep" | "Glob" => TabStatus::Reading,
                _ => TabStatus::Running,
            },
            _ => TabStatus::Writing,
        };
    }
    match nodes.last() {
        Some(n) if n.status == NodeStatus::Error => {
            if was_cancelled(n) {
                TabStatus::Stopped
            } else {
                TabStatus::Failed
            }
        }
        Some(n) if n.status == NodeStatus::Draft && nodes.len() == 1 => TabStatus::None,
        Some(n) => TabStatus::Idle(relative_time(n.created_at, now_ms)),
        None => TabStatus::None,
    }
}
