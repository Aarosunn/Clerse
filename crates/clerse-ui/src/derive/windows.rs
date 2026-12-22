//! Window builders: View windows, threads and their windows, tab status.

use super::*;

/// View `v` as a card: its name on the tab, its item as the body.
pub(super) fn view_window(
    model: &Model,
    ui: &UiState,
    v: &clerse_protocol::View,
    rect: Rect,
) -> Win {
    use clerse_protocol::ViewKind;
    let (kind, _, mut body) = viewer::item_window_cached(model, v.id, &v.item, &ui.image_cache);
    let checklist = matches!(v.item.kind, ViewKind::Progress | ViewKind::List);
    if checklist {
        body = viewer::progress_body(model, v);
    }
    Win {
        about: None,
        agents: None,
        id: viewer::view_win(v.id),
        section: None,
        kind,
        title: if checklist {
            viewer::progress_title(model, v)
        } else {
            v.item.title.clone()
        },
        meta: None,
        status: TabStatus::None,
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        scroll_end: false,
        picked: ui.view_sel == Some(v.id),
        linked: v.linked_id.is_some(),
        scale: 1.0,
        branch: None,
        pane: None,
        rect,
        body,
    }
}

pub(super) struct Ctx<'a> {
    pub(super) model: &'a Model,
    /// Node id to its position in `model.nodes`.
    pub(super) index: &'a HashMap<NodeId, usize>,
    /// The attempts of each message (ADR 0024).
    pub(super) groups: &'a AttemptGroups,
    /// The branches docked on messages, and what each window shows of the one picked (M20).
    pub(super) docks: &'a [Dock],
    pub(super) swaps: &'a HashMap<NodeId, Swap>,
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
    /// The drawn node a branch hangs off: the reply above its head, or, made at a chat's first
    /// message, that message. `None`: nothing drawn is above it (a chat).
    pub(crate) from: Option<NodeId>,
}

/// The threads to draw, and how nodes that are not drawn are reached.
pub(crate) struct Threads {
    /// In tree order (see `threads`).
    pub(crate) list: Vec<Thread>,
    /// Every node inside a replaced attempt (ADR 0024), and the drawn node that stands
    /// for it: the shown attempt of that message. Lines to and from a hidden node use it.
    pub(crate) stand_in: HashMap<NodeId, NodeId>,
    pub(crate) groups: AttemptGroups,
}

/// Threads in tree order (see `thread_map`).
pub(crate) fn threads(nodes: &[Node]) -> Vec<Thread> {
    thread_map(nodes).list
}

/// Threads in tree order, each message at the attempt that stands (ADR 0024). `nodes` is in
/// preorder (a parent before its children). A branch starts a thread of its own
/// ([`Node::is_branch`]).
pub(crate) fn thread_map(nodes: &[Node]) -> Threads {
    let index: HashMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let groups = AttemptGroups::new(nodes, &index);
    let parent_of = |n: &Node| n.parent_id.filter(|p| index.contains_key(p));
    let first_of = |n: &Node| &nodes[index[&groups.origin(n.id)]];
    // The head of a branch, or a later attempt of one: it starts a thread of its own.
    let is_fork = |n: &Node| first_of(n).is_branch();
    // The continuation of each node: the shown attempt of its lowest-id message that is not a
    // fork. An unsent draft ranks after every sent message.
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
        .map(|(p, (_, o))| (p, groups.shown(nodes, index[&o])))
        .collect();
    // Attempts that are not shown, and everything under them except deliberate forks, are not
    // drawn; each gets the shown attempt it hides behind (preorder: parents first). A fork (or an
    // attempt of one) under a hidden node is not hidden with it: its own shown attempt stands in.
    let mut stand_in: HashMap<NodeId, NodeId> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let hidden_parent = (!is_fork(n))
            .then(|| parent_of(n).and_then(|p| stand_in.get(&p).copied()))
            .flatten();
        let shown = groups.shown(nodes, i);
        if shown != i {
            stand_in.insert(n.id, hidden_parent.unwrap_or(nodes[shown].id));
        } else if let Some(s) = hidden_parent {
            stand_in.insert(n.id, s);
        }
    }
    // Heads that hang off each drawn node (chats under None), oldest message first. A fork inside
    // a hidden attempt hangs off that attempt's stand-in, one made at a chat's first message off
    // that message.
    let mut forks: HashMap<Option<NodeId>, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if stand_in.contains_key(&n.id) {
            continue;
        }
        let p = parent_of(n);
        if p.is_none_or(|p| next.get(&p) != Some(&i)) {
            let beside = || first_of(n).toward_chat().filter(|m| index.contains_key(m));
            let at = (p.or_else(beside)).map(|p| stand_in.get(&p).copied().unwrap_or(p));
            forks.entry(at).or_default().push(i);
        }
    }
    for heads in forks.values_mut() {
        heads.sort_by_key(|&i| groups.origin(nodes[i].id));
    }
    // Thread-level preorder: a thread, then the threads forked from its chain, top to bottom.
    // (Node preorder would list a fork off an early message after the whole rest of the chain.)
    let mut list = vec![];
    let hang = |at: Option<NodeId>| {
        let heads = forks.get(&at).into_iter().flatten().rev();
        heads.map(move |&i| (i, at))
    };
    let mut todo: Vec<(usize, Option<NodeId>)> = hang(None).collect();
    while let Some((h, from)) = todo.pop() {
        let mut chain = vec![h];
        while let Some(&c) = next.get(&nodes[*chain.last().unwrap()].id) {
            chain.push(c);
        }
        for &i in chain.iter().rev() {
            todo.extend(hang(Some(nodes[i].id)));
        }
        list.push(Thread {
            head: groups.origin(nodes[h].id),
            nodes: chain,
            from,
        });
    }
    Threads {
        list,
        stand_in,
        groups,
    }
}

/// The name the composer's model button shows when the user has not picked a model, as the page
/// spells it ("Opus 5.5"): the model setting (what the next turn is sent with), else the model of
/// the newest reply on this thread, else the newest reply anywhere. With none of them the model is
/// not known yet, so the button says only "Model".
pub(super) fn thread_model_label(
    visible: &[&Node],
    setting: Option<&str>,
    anywhere: Option<String>,
) -> String {
    setting
        .map(str::to_string)
        .or_else(|| visible.iter().rev().find_map(|n| n.content.model.clone()))
        .or(anywhere)
        .map_or_else(|| "Model".into(), |m| model_display(&m))
}

/// The `/clear` epoch of the daemon window with head `head`: a thread's messages from before it
/// are not shown.
fn epoch_of(ctx: &Ctx, head: Option<NodeId>) -> u32 {
    head.and_then(|h| ctx.index.get(&h))
        .and_then(|&i| ctx.model.nodes[i].content.window_session_epoch)
        .unwrap_or(0)
}

/// The first message among `visible`, cut to a title.
fn first_message(visible: &[&Node]) -> Option<String> {
    (visible.iter())
        .find(|n| n.role == Role::User && !n.content.text.trim().is_empty())
        .map(|n| title_of(&n.content.text))
}

/// The word of docked branch `t`, which has no window: what its window's `Win::branch` would say.
pub(super) fn folded_branch(ctx: &Ctx, t: &Thread) -> String {
    let nodes: Vec<&Node> = t.nodes.iter().map(|&i| &ctx.model.nodes[i]).collect();
    let head = nodes.last();
    let epoch = epoch_of(
        ctx,
        head.map(|tip| known_or_guessed_head(ctx.model, &nodes, tip)),
    );
    let visible: Vec<&Node> = (nodes.into_iter())
        .filter(|n| n.content.session_epoch >= epoch)
        .collect();
    slug(first_message(&visible).as_deref().unwrap_or(""))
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
    // A chat carries its metadata on its root.
    let chat_root = head_node.filter(|n| n.is_chat());
    // The empty project's placeholder (no head) is a chat too.
    let kind = if head.is_some() && chat_root.is_none() {
        pane::WindowKind::Branch
    } else {
        pane::WindowKind::Chat
    };
    let is_branch = kind == pane::WindowKind::Branch;
    // The daemon's window the chain on screen continues: its mode and `/clear` epoch.
    let daemon = head.and(nodes.last()).map(|tip| DaemonWindow {
        tip: tip.id,
        head: known_or_guessed_head(model, &nodes, tip),
    });
    if let Some(w) = daemon {
        d.daemon_window.insert(id, w);
    }
    let session_head = daemon.map(|w| w.head);
    // M72: `/clear` starts a fresh session in the same window; only nodes from the current
    // `session_epoch` are shown so a freshly cleared chat displays the empty-chat welcome screen
    // instead of pre-clear history behind a divider.
    let current_epoch = epoch_of(ctx, session_head);
    let visible: Vec<(usize, &Node)> = chain
        .iter()
        .zip(nodes.iter())
        .filter(|(_, n)| n.content.session_epoch >= current_epoch)
        .map(|(&idx, &n)| (idx, n))
        .collect();
    let visible_nodes: Vec<&Node> = visible.iter().map(|(_, n)| *n).collect();
    // The plan card stands where the thread last used a Task tool and shows the
    // daemon's plan at the thread's tip (`Model::plan_at`); Task tool lines are not drawn.
    let plan_anchor = visible_nodes
        .iter()
        .rev()
        .find(|n| n.content.tools.iter().any(|t| is_task_tool(&t.name)))
        .map(|n| n.id)
        .or_else(|| silent_plan(model, &visible_nodes));
    let plan = plan_anchor
        .and(visible_nodes.last())
        .and_then(|tip| model.plan_at(tip.id))
        .map(plan_steps)
        .filter(|s| !s.is_empty());
    // A docked branch picked on a message of this window (M20): the chain up to the node the
    // branch forks stays, the branch's own messages follow as copies, read only. What follows
    // the fork in the window's own chain waits, and sending still goes to its tip.
    let swap = head.and_then(|h| ctx.swaps.get(&h));
    let shown: Vec<(usize, &Node, bool)> = match swap {
        None => visible.iter().map(|&(ix, n)| (ix, n, false)).collect(),
        Some(s) => {
            let kept = &chain[..s.cut.min(chain.len())];
            (visible.iter().filter(|(ix, _)| kept.contains(ix)))
                .map(|&(ix, n)| (ix, n, false))
                .chain(s.copies.iter().map(|&ix| (ix, &model.nodes[ix], true)))
                .collect()
        }
    };
    let shown_nodes: Vec<&Node> = shown.iter().map(|&(_, n, _)| n).collect();
    let mut copied_ask = false;
    for (i, &(chain_idx, n, copy)) in shown.iter().enumerate() {
        let mut push = |items: &mut Vec<Item>, it: Item| {
            if !copy {
                d.node_of_item.insert((id, items.len()), n.id);
            }
            items.push(it);
        };
        match n.role {
            Role::User => {
                if !n.content.text.is_empty() {
                    let blocks = asked(n);
                    // The shown version of a message with several carries its `‹ n/N ›` pill;
                    // "ran tools" when the reply under it (next in the chain) used a tool.
                    let ran_tools = shown_nodes.get(i + 1).is_some_and(|r| {
                        r.role == Role::Assistant
                            && r.parent_id == Some(n.id)
                            && !r.content.tools.is_empty()
                    });
                    // A branch shown in place that replaces the message: its first message
                    // stands where the message was and carries the pill (UX `attEnter`).
                    let stands_for = swap.filter(|s| s.replaces && copy && !copied_ask);
                    copied_ask |= copy;
                    let attempts = if copy && stands_for.is_none() {
                        None
                    } else {
                        let msg = stands_for.map_or(chain_idx, |s| s.msg);
                        let on = ctx.groups.origin(model.nodes[msg].id);
                        let pick = swap
                            .filter(|s| s.msg == msg)
                            .and_then(|_| ctx.ui.dock_pick.get(&on))
                            .map(|p| p.head);
                        if stands_for.is_some() {
                            d.attempt_node
                                .insert((id, items.len()), model.nodes[msg].id);
                        }
                        let docks = docked::docks_on(ctx.docks, on);
                        docked::pill(ran_tools, &docks, pick).map(|mut a| {
                            // A branch goes by the name it was given, else by its first message.
                            let name = |d: &&docked::Dock| {
                                let given = ctx.ui.titles.get(&TitleKey::Branch(d.head as WinId));
                                given.cloned().unwrap_or_else(|| {
                                    title_of(&model.nodes[ctx.index[&d.head]].content.text)
                                })
                            };
                            a.names = docks.iter().map(name).map(Into::into).collect();
                            a
                        })
                    };
                    push(&mut items, Item::User { blocks, attempts });
                }
            }
            Role::Assistant => {
                let plan = plan.as_deref().filter(|_| plan_anchor == Some(n.id));
                let next = (shown_nodes.get(i + 1)).filter(|m| m.status != NodeStatus::Draft);
                let left = match model.left(n, next.copied()) {
                    // Another branch stands in place of what follows: nothing here is answered.
                    Left::Open(_) if swap.is_some() => Left::Words,
                    left => left,
                };
                for it in reply_rows(ctx, n, plan, &left) {
                    push(&mut items, it);
                }
                if let Left::Open(q) = left {
                    // The label goes out as the user's own words: nothing in it stays unseen.
                    let options = q.options.iter().map(|(label, _)| plain_line(label));
                    let (question, options) = (plain_line(&q.question), options.collect());
                    push(&mut items, Item::Question { question, options });
                }
            }
            Role::Unknown => {}
        }
        if let Some(it) = ended_row(n) {
            push(&mut items, it);
        }
    }
    // Pending requests for this thread's visible nodes (current project only).
    let mut waiting = false;
    for req in &model.permissions {
        if Some(req.project_id) != model.project
            || !visible_nodes.iter().any(|n| n.id == req.node_id)
        {
            continue;
        }
        waiting = true;
        d.node_of_item.insert((id, items.len()), req.node_id);
        d.request_of_item
            .insert((id, items.len()), req.request_id.clone());
        let front = model.front_request() == Some(req.request_id.as_str());
        items.push(Item::Permission(card(model, req, front, ctx.now_ms)));
    }

    let key = TitleKey::Branch(id);
    if is_branch {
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
    let unnamed = if is_branch {
        slug("")
    } else {
        "New chat".to_string()
    };
    let first_msg = first_message(&visible_nodes);
    let title = stored.unwrap_or_else(|| {
        if is_branch {
            "Branch".to_string()
        } else {
            first_msg.clone().unwrap_or(unnamed)
        }
    });
    // Every chat's own chain is its "main" (rows = chats); a branch is named after its renamed
    // title (when set) or its first message.
    let branch = if !is_branch {
        "main".to_string()
    } else {
        slug(
            ctx.ui
                .titles
                .get(&key)
                .map(String::as_str)
                .or(first_msg.as_deref())
                .unwrap_or(&title),
        )
    };
    let composer = composer(
        ctx,
        id,
        chat_root,
        &visible_nodes,
        &branch,
        items.is_empty(),
    );
    Win {
        id,
        section: Some(layout::MAIN),
        kind: WinKind::Thread,
        title,
        meta: chat_root
            .is_some_and(|n| n.content.detached_from_clear)
            .then(|| "forked from a cleared chat".into()),
        status: tab_status(&visible_nodes, waiting, ctx.now_ms),
        // The daemon creates the reply node when the turn starts, so its age is the turn's.
        turn_time: visible_nodes
            .iter()
            .find(|n| n.status == NodeStatus::Streaming)
            .map(|n| format_duration(ctx.now_ms - n.created_at)),
        // The empty project's placeholder has no daemon window to hold a mode.
        mode: session_head.map(|h| model.permission_mode(h)),
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        // Live threads grow at the bottom: show the newest part.
        scroll_end: true,
        picked: false,
        linked: false,
        scale: 1.0,
        branch: Some(branch),
        pane: Some(kind),
        rect,
        about: about(model, kind, chat_root, &visible_nodes, items.is_empty()),
        agents: chat_root.and_then(|root| model.agents_strip(root.id, ctx.now_ms)),
        body: Body::Thread { items, composer },
    }
}

/// The rows of an agent's answer: its words, tool lines, plan and settled requests, in order.
fn reply_rows(ctx: &Ctx, n: &Node, plan: Option<&[PlanStep]>, left: &Left) -> Vec<Item> {
    let model = ctx.model;
    let streaming = n.status == NodeStatus::Streaming;
    // M26: display-only reply edit; toggle back to original via `reply_show_orig`.
    let edit = (n.content.display_text.as_deref())
        .filter(|e| !e.is_empty() && !ctx.ui.reply_show_orig.contains(&n.id));
    let whole = n.content.hidden || ctx.ui.reply_editing == Some(n.id);
    let instead = edit.or(whole.then_some(n.content.text.as_str()));
    let pieces = reply_pieces(&n.content, instead);
    // The margin icons of all its tools hang beside its first piece.
    let mut attachments: Vec<Attachment> = (n.content.tools.iter())
        .filter_map(|t| attach_kind(t.kind))
        .map(|kind| Attachment {
            kind,
            opens: None,
            active: false,
        })
        .collect();
    let last = pieces.len() - 1;
    let said = (pieces.into_iter().enumerate())
        .map(|(k, (at, text))| {
            let it = Item::Assistant {
                blocks: parsed(n.id, k, text, streaming && k == last),
                attachments: std::mem::take(&mut attachments),
                streaming,
                after: Default::default(),
            };
            (at, it)
        })
        .collect();
    let mine: Vec<&PermissionRequest> = model
        .permissions
        .iter()
        .filter(|r| Some(r.project_id) == model.project && r.node_id == n.id)
        .collect();
    let pinned = plan.is_some() && viewer::plan_pinned(model, n.id);
    reply_items(
        n,
        said,
        ctx.ui,
        plan,
        pinned,
        &mine,
        &model.question_answers,
        left,
        ctx.now_ms,
    )
}

/// The reply a plan stands at when no tool line says so (a CLI other than Claude's sends its plan
/// whole, without calls): the newest whose turn changed the plan. Claude's always has its lines:
/// a plan without them is one from before a `/clear` or a fork, and stays away.
fn silent_plan(model: &Model, nodes: &[&Node]) -> Option<NodeId> {
    let at = (nodes.iter()).rposition(|n| {
        model.plans.contains_key(&n.id) && model.driver_of(n.id) != Driver::Claude
    })?;
    let mut upto = nodes[..=at].iter().rev();
    upto.find(|n| n.role == Role::Assistant).map(|n| n.id)
}

/// The row that says how a turn ended when it did not end well.
fn ended_row(n: &Node) -> Option<Item> {
    (n.status == NodeStatus::Error).then(|| {
        if was_cancelled(n) {
            Item::Stopped(turn_ms(n).map(format_duration))
        } else {
            Item::Failed(failure_text(n))
        }
    })
}

/// The text of a message of yours, its attached files (refs from the daemon) named above it (M27).
fn asked(n: &Node) -> Blocks {
    let body = parsed(n.id, 0, &n.content.text, false);
    if n.content.attachments.is_empty() {
        body
    } else {
        let names: Vec<_> = n
            .content
            .attachments
            .iter()
            .map(|a| a.name.as_str())
            .collect();
        let mut combined = markdown::paragraph(vec![markdown::Inline::plain(format!(
            "Attached: {}",
            names.join(", ")
        ))]);
        combined.extend(body.iter().cloned());
        Blocks::from(combined)
    }
}

/// The text box under a thread: what its session runs on and how full it is.
fn composer(
    ctx: &Ctx,
    id: WinId,
    chat_root: Option<&Node>,
    nodes: &[&Node],
    branch: &str,
    empty: bool,
) -> Composer {
    let model = ctx.model;
    // The daemon's snapshot at the end of the thread's last finished turn (exact total and
    // window); without one, the header-only meter from the last `result` event.
    let snapshot = nodes.iter().rev().find_map(|n| model.context.get(&n.id));
    let tokens = snapshot.map(|u| u.total_tokens).or_else(|| {
        (!nodes.is_empty())
            .then(|| ctx.ui.context_tokens.get(&(id as NodeId)).copied())
            .flatten()
    });
    let window = snapshot.map_or(CONTEXT_MAX, |u| u.max_tokens as f64);
    let linked = chat_root.map_or(0, |r| {
        (viewer::linked_tokens(model, r.id).iter())
            .map(|(_, t)| t)
            .sum()
    });
    let selected = ctx.selected_win == Some(id);
    let label = thread_model_label(nodes, model.model_name.as_deref(), model.model_label());
    Composer::Full {
        branch: branch.to_string(),
        placeholder: if empty {
            "How can I help you today?".into()
        } else {
            "Reply, or press / for commands".into()
        },
        mode: if selected {
            match model.mode {
                Mode::Normal => "normal",
                Mode::Insert => "insert",
                Mode::Modal => "request",
                Mode::AddProject => "add-project",
            }
        } else {
            "normal"
        }
        .into(),
        context_tokens: tokens.map(format_tokens).unwrap_or_default(),
        context_fill: tokens.map_or(0., |t| (t as f64 / window).min(1.) as f32),
        context: Box::new(context_data(
            snapshot,
            tokens,
            linked,
            window as u64,
            &label,
        )),
        model: label,
    }
}

/// The row above the messages: a chat's description, or what a branch works on.
fn about(
    model: &Model,
    kind: pane::WindowKind,
    chat_root: Option<&Node>,
    nodes: &[&Node],
    empty: bool,
) -> Option<About> {
    if let Some(root) = chat_root.filter(|_| !empty) {
        Some(About {
            text: root.content.description.clone().unwrap_or_default(),
            agent: model.agent_of(root.id).into(),
            by_agent: root.content.described_by == Some(Author::Agent),
            rewriting: model.rewriting(root.id),
        })
    } else if kind == pane::WindowKind::Branch {
        let said: Vec<&str> = (nodes.iter())
            .filter(|n| n.role == Role::User)
            .map(|n| n.content.text.as_str())
            .collect();
        working_on(&said).map(|text| About {
            text,
            agent: nodes.first().map_or("", |n| model.agent_of(n.id)).into(),
            by_agent: false,
            rewriting: false,
        })
    } else {
        None
    }
}

/// The head of the daemon window a thread's shown chain (head first, `tip` last) continues, as
/// far as the daemon has named it ([`DaemonWindow`]). Walking back from `tip`: the head the
/// daemon's answer named for the nearest node (a new tip waits for its own answer, and the chain
/// before it still continues that window). With nothing named, the guess: the first attempt of the
/// chain's first message. The guess is usually right (forks start threads of their own), but only
/// the daemon knows its boundaries (an old branch or fork can sit inside a thread), so no call is
/// ever named by it.
fn known_or_guessed_head(model: &Model, chain: &[&Node], tip: &Node) -> NodeId {
    for n in chain.iter().rev() {
        if let Some(head) = model.daemon_window(n.id) {
            return head;
        }
    }
    let first = chain.first().unwrap_or(&tip);
    first.content.resend_of.unwrap_or(first.id)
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
            Some(t) if t.result.is_none() => match t.kind {
                ToolKind::Read | ToolKind::Search => TabStatus::Reading,
                ToolKind::Edit => TabStatus::Editing,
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
