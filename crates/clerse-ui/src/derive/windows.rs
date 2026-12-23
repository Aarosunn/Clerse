//! Window builders: View windows, threads and their windows, tab status.

use super::*;
use clerse_protocol::{AccountId, Agent, Shell};
use clerse_theme::components::Attempts;
use std::cell::OnceCell;

/// View `v` as a card: its name on the tab, its item as the body.
pub(super) fn view_window(
    model: &Model,
    ui: &UiState,
    v: &clerse_protocol::View,
    rect: Rect,
) -> Win {
    use clerse_protocol::ViewKind;
    let make = || viewer::view_window(model, v, &ui.image_cache);
    let (kind, _, mut body) = ui.card_bodies.of(model, v, make);
    let checklist = matches!(v.item.kind, ViewKind::Progress | ViewKind::List);
    if checklist {
        body = viewer::progress_body(model, v);
    }
    Win {
        picked: ui.view_sel == Some(v.id),
        linked: v.linked_id.is_some(),
        ..Win::new(
            viewer::view_win(v.id),
            kind,
            if checklist {
                viewer::progress_title(model, v)
            } else {
                v.item.title.clone()
            },
            rect,
            body,
        )
    }
}

pub(super) struct Ctx<'a> {
    pub(super) model: &'a Model,
    /// Node id to its position in `model.nodes`.
    pub(super) index: &'a IdMap<NodeId, usize>,
    pub(super) scope: &'a Scope,
    /// The attempts of each message (ADR 0024).
    pub(super) groups: &'a AttemptGroups,
    /// The branches docked on messages, and what each window shows (M20).
    pub(super) docks: &'a [Dock],
    pub(super) lines: &'a HashMap<NodeId, Vec<Stretch>>,
    pub(super) threads: &'a [Thread],
    pub(super) ui: &'a UiState,
    pub(super) clock: Clock,
    pub(super) selected_win: Option<WinId>,
    /// The background shells each reply started, and the calls that started an agent.
    pub(super) shells: HashMap<NodeId, Vec<&'a Shell>>,
    pub(super) agent_calls: HashMap<(NodeId, &'a str), &'a Agent>,
    /// The model of each account's newest reply, once a thread without a reply asks.
    pub(super) said_model: OnceCell<HashMap<AccountId, &'a str>>,
}

impl Ctx<'_> {
    fn said_model(&self, account: AccountId) -> Option<String> {
        let said = self.said_model.get_or_init(|| said_models(self.model));
        said.get(&account).map(|m| m.to_string())
    }

    /// Nothing changed the text of `n` since the last derive. What changes a message of an agent's own
    /// chat does not name it ([`Model::touches`]): not known of those.
    pub(super) fn untouched(&self, n: &Node) -> bool {
        let Scope::Chats(touched) = self.scope else {
            return false;
        };
        !touched.contains(&n.id) && self.index.contains_key(&n.id)
    }

    /// `/clear` cut chat `n` loose from a branch (true) or a chat (or what is gone by now).
    pub(super) fn cut_from_branch(&self, n: &Node) -> Option<bool> {
        let from = self.index.get(&n.content.detached_from?);
        Some(from.is_some_and(|&i| self.model.nodes[i].content.branch_head))
    }
}

pub(super) fn said_models(model: &Model) -> HashMap<AccountId, &str> {
    (model.nodes.iter())
        .filter_map(|n| Some((n.account_id, n.content.model.as_deref()?)))
        .collect()
}

pub(super) const ZERO: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 0.,
    h: 0.,
};

#[derive(Debug, Clone)]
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
#[derive(Debug, Clone)]
pub(crate) struct Threads {
    /// In tree order (see `threads`).
    pub(crate) list: Vec<Thread>,
    /// Every node inside a replaced attempt (ADR 0024), and the drawn node that stands
    /// for it: the shown attempt of that message. Lines to and from a hidden node use it.
    pub(crate) stand_in: HashMap<NodeId, NodeId>,
    pub(crate) groups: AttemptGroups,
}

/// All that [`thread_map`] and [`kept::Found`] read of a message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    id: NodeId,
    parent: Option<NodeId>,
    resend_of: Option<NodeId>,
    branch_of: Option<NodeId>,
    branch: bool,
    replaced: bool,
    draft: bool,
    closed: bool,
}

impl Shape {
    pub(super) fn of(n: &Node) -> Self {
        Shape {
            id: n.id,
            parent: n.parent_id,
            resend_of: n.content.resend_of,
            branch_of: n.content.branch_of,
            branch: n.is_branch(),
            replaced: n.content.replaced,
            draft: n.status == NodeStatus::Draft,
            closed: n.content.off_canvas,
        }
    }
}

/// The threads of a list of messages, as long as it still reads the same.
#[derive(Debug)]
pub struct KeptThreads(Vec<Shape>, std::rc::Rc<Threads>);

impl KeptThreads {
    pub(crate) fn of(
        kept: &std::cell::RefCell<Option<KeptThreads>>,
        nodes: &[Node],
    ) -> std::rc::Rc<Threads> {
        let shapes = || nodes.iter().map(Shape::of);
        let mut kept = kept.borrow_mut();
        if let Some(KeptThreads(of, map)) = &*kept
            && shapes().eq(of.iter().copied())
        {
            return map.clone();
        }
        let map = std::rc::Rc::new(thread_map(nodes));
        *kept = Some(KeptThreads(shapes().collect(), map.clone()));
        map
    }
}

/// Threads in tree order (see `thread_map`).
pub(crate) fn threads(nodes: &[Node]) -> Vec<Thread> {
    thread_map(nodes).list
}

/// Threads in tree order, each message at the attempt that stands (ADR 0024). `nodes` is in
/// preorder (a parent before its children). A branch starts a thread of its own
/// ([`Node::is_branch`]). What it reads of a message is in [`Shape`].
pub(crate) fn thread_map(nodes: &[Node]) -> Threads {
    let index: IdMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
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
    let next: IdMap<NodeId, usize> = first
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
/// spells it ("Opus 5.5"): what the next turn on the thread's account is sent with, so the model its
/// messages were sent with (`sent`), else the model setting (it is Claude's), else the model of the
/// account's newest reply on this thread, else of its newest reply anywhere. With none of them the model is not known yet: "Model", or the name of
/// a CLI that is not Claude. A later account of the same CLI is named too.
fn thread_model_label(ctx: &Ctx, visible: &[&Node], sent: Option<String>) -> String {
    let model = ctx.model;
    let account = visible.last().map_or(FIRST_ACCOUNT, |n| n.account_id);
    let own = model.accounts.iter().find(|a| a.id == account);
    let claude = own.is_none_or(|a| a.driver == Driver::Claude);
    let said = |n: &Node| {
        (n.account_id == account)
            .then(|| n.content.model.clone())
            .flatten()
    };
    let raw = sent
        .or_else(|| model.model_name.clone().filter(|_| claude))
        .or_else(|| visible.iter().rev().find_map(|n| said(n)))
        .or_else(|| ctx.said_model(account));
    let name = match (raw, own) {
        (Some(raw), _) => model_display(&model.accounts, account, &raw),
        (None, Some(a)) if !claude => return a.name.clone(),
        (None, _) => "Model".into(),
    };
    with_account(&model.accounts, account, name)
}

/// The `/clear` epoch of the daemon window with head `head`: a thread's messages from before it
/// are not shown.
fn epoch_of(model: &Model, index: &IdMap<NodeId, usize>, head: NodeId) -> u32 {
    (index.get(&head))
        .and_then(|&i| model.nodes[i].content.window_session_epoch)
        .unwrap_or(0)
}

/// The daemon head of thread `t` ([`known_or_guessed_head`]).
fn daemon_head(model: &Model, t: &[usize]) -> Option<NodeId> {
    let nodes: Vec<&Node> = t.iter().map(|&i| &model.nodes[i]).collect();
    let tip = nodes.last()?;
    Some(known_or_guessed_head(model, &nodes, tip))
}

/// The nodes of thread `t` that are shown. M72: `/clear` starts a fresh session in the same
/// window, and only what came after it is shown, so a freshly cleared chat displays the empty-chat
/// welcome screen instead of the history behind a divider.
pub(super) fn seen_of(model: &Model, index: &IdMap<NodeId, usize>, t: &Thread) -> Vec<usize> {
    let epoch = daemon_head(model, &t.nodes).map_or(0, |h| epoch_of(model, index, h));
    let seen = |&i: &usize| model.nodes[i].content.session_epoch >= epoch;
    t.nodes.iter().copied().filter(seen).collect()
}

/// A user node that is somebody's message.
pub(crate) fn written(n: &Node) -> bool {
    n.role == Role::User && n.content.shell_id.is_none() && !n.content.woken
}

/// The first message among `visible`, cut to a title.
fn first_message(visible: &[&Node]) -> Option<String> {
    (visible.iter())
        .find(|n| written(n) && !n.content.text.trim().is_empty())
        .map(|n| title_of(&n.content.text))
}

/// What stands for the first message of branch `head` before it is sent: what its box holds, else
/// the message it was made at.
fn unsent_text(ctx: &Ctx, head: &Node) -> crate::canvas::scene::Blocks {
    let made_at = head.content.branch_of.and_then(|m| ctx.index.get(&m));
    let text = (ctx.ui.unsent.get(&head.id).map(String::as_str))
        .or(made_at.map(|&m| ctx.model.nodes[m].content.text.as_str()));
    markdown::written(text.unwrap_or_default()).into()
}

/// The word of docked branch `t`, which has no window: what its window's `Win::branch` would say.
pub(super) fn folded_branch(ctx: &Ctx, t: &Thread) -> String {
    let visible = seen_of(ctx.model, ctx.index, t);
    let visible: Vec<&Node> = visible.iter().map(|&i| &ctx.model.nodes[i]).collect();
    slug(first_message(&visible).as_deref().unwrap_or(""))
}

/// A thread window (or the empty project's "New chat" when `head` is None). What it reads of other
/// chats, [`kept`] has to know.
pub(super) fn thread_win(ctx: &Ctx, head: Option<NodeId>) -> Made {
    let model = ctx.model;
    let id = head.map_or(EMPTY_WIN, |h| h as WinId);
    let line = (head.and_then(|h| ctx.lines.get(&h))).map_or(&[][..], Vec::as_slice);
    let (mut requests, mut counters_of) = (vec![], vec![]);
    // The head node carries the window's metadata: a message's first attempt, so a retried first
    // message keeps the chat's title, description and epoch.
    let head_node = head
        .and_then(|h| ctx.index.get(&h))
        .map(|&i| &model.nodes[i]);
    // A chat carries its metadata on its root.
    let chat_root = head_node.filter(|n| n.is_chat());
    // The empty project's placeholder (no head) is a chat too.
    let kind = match (head, chat_root) {
        (Some(_), None) => pane::WindowKind::Branch,
        (_, Some(n)) if section_of(model, ctx.index, n.id) != n.id => pane::WindowKind::Detached,
        _ => pane::WindowKind::Chat,
    };
    let is_branch = kind == pane::WindowKind::Branch;
    // The daemon's window the line on screen continues: its mode and `/clear` epoch.
    let chain = |s: &Stretch| {
        let t = ctx.threads.iter().find(|t| t.head == s.head);
        t.map_or(&[][..], |t| &t.nodes)
    };
    let daemon = line.first().zip(line.last()).and_then(|(own, last)| {
        Some(DaemonWindow {
            tip: model.nodes[*chain(last).last()?].id,
            head: daemon_head(model, chain(last))?,
            line: last.head as WinId,
            own_head: daemon_head(model, chain(own))?,
        })
    });
    let session_head = daemon.map(|w| w.head);
    let on_line = daemon.map_or(id, |w| w.line);
    let visible_nodes: Vec<&Node> = (line.iter())
        .flat_map(|s| s.nodes.iter().map(|&i| &model.nodes[i]))
        .collect();
    // Most messages are one item.
    let mut items = Vec::with_capacity(visible_nodes.len());
    let mut nodes_of = Vec::with_capacity(visible_nodes.len());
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
    // The counters message `on` and the ones it stands in the place of carry.
    let counters = |on: &[NodeId]| -> (Vec<Attempts>, Vec<NodeId>) {
        (on.iter())
            .filter_map(|&on| {
                let docks = docked::docks_on(ctx.docks, on);
                let pick = docked::picked(ctx.docks, &ctx.ui.dock_pick, on);
                let mut a = docked::pill(&docks, pick)?;
                let name = |d: &&Dock| branch_name(&model.nodes[ctx.index[&d.head]]);
                a.names = docks.iter().map(name).map(Into::into).collect();
                Some((a, on))
            })
            .unzip()
    };
    // The messages the next one drawn stands in the place of (branches shown in place, one at the
    // first message of another): their counters are its own, outer first.
    let mut instead: Vec<NodeId> = vec![];
    let mut starts: Vec<(usize, NodeId)> = vec![];
    let mut at = 0;
    for s in line {
        starts.extend(s.instead_of.map(|on| (at, on)));
        at += s.nodes.len();
    }
    let mut news = shells::news(model, &visible_nodes);
    if let Some(head) = session_head {
        let nodes = line.iter().flat_map(chain);
        let nodes: Vec<&Node> = nodes.map(|&i| &model.nodes[i]).collect();
        news.extend(shells::old_rights(model, head, &nodes, &visible_nodes));
        news.extend(shells::agents_old_rights(
            model,
            head,
            &nodes,
            &visible_nodes,
        ));
    }
    news.sort_by_key(|(at, _)| *at);
    let mut news = news.into_iter().peekable();
    // Where the last stretch begins: what is above it waits for nothing.
    let live_from = at - line.last().map_or(0, |s| s.nodes.len());
    for (i, &n) in visible_nodes.iter().enumerate() {
        while let Some(&(_, on)) = starts.first().filter(|s| s.0 == i) {
            starts.remove(0);
            instead.push(on);
        }
        let mut push = |items: &mut Vec<Item>, it: Item| {
            nodes_of.push(n.id);
            items.push(it);
        };
        if let Some(words) = now_on(ctx, n, visible_nodes.get(i + 1).copied()) {
            push(&mut items, Item::NowOn(words));
        }
        match n.role {
            Role::User if n.content.woken => {
                push(&mut items, Item::Woken(plain_line(&n.content.text)));
            }
            // Nobody wrote it: a shell's end was told (its quiet line says so).
            Role::User if !written(n) => {}
            Role::User => {
                let unsent = n.content.text.is_empty() && !instead.is_empty();
                if !n.content.text.is_empty() || unsent {
                    let (blocks, files) = match unsent {
                        true => (unsent_text(ctx, n), vec![]),
                        false => (
                            written_by_you(n.id, &n.content.text, ctx.untouched(n)),
                            // Not the cards linked to the chat: each shows its link itself.
                            (n.content.attachments.iter())
                                .filter(|a| a.view_id.is_none())
                                .cloned()
                                .collect(),
                        ),
                    };
                    instead.push(ctx.groups.origin(n.id));
                    let (attempts, on) = counters(&std::mem::take(&mut instead));
                    if !on.is_empty() {
                        counters_of.push((items.len(), on));
                    }
                    let it = Item::User {
                        blocks,
                        files,
                        attempts,
                        unsent,
                    };
                    push(&mut items, it);
                }
            }
            Role::Assistant => {
                let plan = plan.as_deref().filter(|_| plan_anchor == Some(n.id));
                let next = (visible_nodes.get(i + 1)).filter(|m| m.status != NodeStatus::Draft);
                let left = match model.left(n, next.copied()) {
                    // Another branch stands in place of what follows: nothing here is answered.
                    Left::Open(_) if i < live_from => Left::Words,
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
                if let Some(text) = quiet::line(model, n, &ctx.clock) {
                    push(&mut items, Item::Quiet(text));
                }
            }
            Role::Unknown => {}
        }
        if let Some(it) = ended_row(model, n) {
            push(&mut items, it);
        }
        while let Some((_, it)) = news.next_if(|(at, _)| *at == i) {
            push(&mut items, it);
        }
    }
    // A branch in place that shows nothing (it was cleared) still needs its counter.
    instead.extend(starts.into_iter().map(|(_, on)| on));
    let last = line.last().map(|s| &model.nodes[ctx.index[&s.head]]);
    if let Some(head) = last.filter(|_| !instead.is_empty()) {
        let (attempts, on) = counters(&instead);
        counters_of.push((items.len(), on));
        nodes_of.push(head.id);
        items.push(Item::User {
            blocks: unsent_text(ctx, head),
            files: vec![],
            attempts,
            unsent: true,
        });
    }
    let mut waiting = false;
    let folder = model.folder_card(|n| visible_nodes.iter().any(|v| v.id == n));
    if let Some((from, card, later)) = folder {
        waiting = true;
        nodes_of.push(from);
        items.push(Item::Folder(card.clone(), later));
    }
    // Pending requests for this thread's visible nodes (current project only).
    for req in &model.permissions {
        if Some(req.project_id) != model.project
            || !visible_nodes.iter().any(|n| n.id == req.node_id)
        {
            continue;
        }
        waiting = true;
        nodes_of.push(req.node_id);
        requests.push((items.len(), req.request_id.clone()));
        let front = model.front_request() == Some(req.request_id.as_str());
        items.push(Item::Permission(card(
            model,
            req,
            front,
            ctx.ui.asks_open.contains(&req.request_id),
            &ctx.clock,
        )));
    }

    items.shrink_to_fit(); // kept until the next derive
    #[cfg(test)]
    worked(|w| {
        w.windows += 1;
        w.rows += items.len();
    });

    let title_key = match chat_root {
        Some(root) => Some(TitleKey::Chat(root.id)),
        None => head.filter(|_| is_branch).map(TitleKey::Branch),
    };
    let named = head_node.and_then(tab_name);
    let stored = match chat_root {
        Some(n) => n.content.title.clone(),
        None => named.cloned(),
    };
    // An empty branch is named like its slug ("branch"); only a chat starts as "New chat".
    let unnamed = if is_branch {
        slug("")
    } else {
        "New chat".to_string()
    };
    // Named after its own messages, not after a branch's that stands in place.
    let own = line.first().into_iter().flat_map(|s| &s.nodes);
    let own: Vec<&Node> = own.map(|&i| &model.nodes[i]).collect();
    let first_msg = first_message(&own);
    let title = stored.unwrap_or_else(|| {
        if is_branch {
            "Branch".to_string()
        } else {
            first_msg.clone().unwrap_or(unnamed)
        }
    });
    // Every chat's own chain is its "main" (rows = chats); a branch is named after its renamed
    // title (when set) or its first message.
    let branch = if kind == pane::WindowKind::Chat {
        "main".to_string()
    } else {
        slug(
            (named.map(String::as_str))
                .or(first_msg.as_deref())
                .unwrap_or(&title),
        )
    };
    let composer = composer(
        ctx,
        id,
        on_line,
        BoxOf {
            chat_root,
            nodes: &visible_nodes,
            forked_from: is_branch
                .then(|| own.first().and_then(|n| n.parent_id))
                .flatten(),
        },
        &branch,
        items.is_empty() && kind.look().asks_first,
    );
    let win = Win {
        section: Some(layout::MAIN),
        meta: chat_root
            .and_then(|n| ctx.cut_from_branch(n))
            .map(|of_branch| {
                let what = if of_branch { "branch" } else { "chat" };
                format!("forked from a cleared {what}")
            }),
        status: tab_status(&visible_nodes, waiting, &ctx.clock),
        // The daemon creates the reply node when the turn starts, so its age is the turn's.
        turn_time: visible_nodes
            .iter()
            .find(|n| n.status == NodeStatus::Streaming)
            .map(|n| ctx.clock.ran(n.created_at)),
        // The empty project's placeholder has no daemon window: its mode is the UI's until then.
        mode: Some(daemon.map_or_else(
            || (model.first_mode(), Driver::Claude),
            |w| (model.permission_mode(w.head), model.driver_of(w.tip)),
        )),
        // Live threads grow at the bottom: show the newest part.
        scroll_end: true,
        branch: Some(branch),
        pane: Some(kind),
        about: about(
            model,
            kind,
            chat_root,
            line.first().map_or(&[][..], chain),
            &visible_nodes,
            items.is_empty(),
        ),
        ..Win::new(
            id,
            WinKind::Thread,
            title,
            ZERO,
            Body::Thread {
                items: items.into(),
                composer,
            },
        )
    };
    Made {
        win,
        nodes: nodes_of,
        requests,
        counters: counters_of,
        title_key,
        daemon,
    }
}

/// What the line above message `n` says when another account answers it than gave the reply before
/// it in the chat, wherever that stands: a branch can start with it; and, whoever answers, how many
/// messages did not fit when a new session was told the chat. After a `/clear` nothing was
/// carried over, so nothing is said. `next`: what follows `n` on screen.
fn now_on(ctx: &Ctx, n: &Node, next: Option<&Node>) -> Option<String> {
    let (model, sent) = (ctx.model, n.status != NodeStatus::Draft);
    // None before a chat's first message. A branch that a `/clear` cut loose has one too, and what it
    // was made from was told: how much of it is said all the same.
    let before = n.parent_id.and_then(|p| ctx.index.get(&p));
    let before = before.map(|&i| &model.nodes[i]);
    let goes_on = before.is_none_or(|b| b.content.session_epoch == n.content.session_epoch);
    if n.role != Role::User || !sent || !goes_on {
        return None;
    }
    let account = model.accounts.iter().find(|a| a.id == n.account_id);
    let name = account.map_or_else(|| "another agent".into(), |a| plain_line(&a.name));
    let reply = next.filter(|r| r.parent_id == Some(n.id));
    let left_out = reply
        .and_then(|r| r.content.replayed)
        .map_or(0, |r| r.left_out);
    let moved = before.is_some_and(|b| b.account_id != n.account_id);
    let moved = moved.then(|| format!("now on {name}"));
    let cut = match left_out {
        0 => None,
        1 => Some("1 older message left out".to_string()),
        k => Some(format!("{k} older messages left out")),
    };
    let says: Vec<String> = moved.into_iter().chain(cut).collect();
    (!says.is_empty()).then(|| says.join(" \u{b7} "))
}

/// The rows of an agent's answer: its words, tool lines, plan and settled requests, in order.
pub(super) fn reply_rows(ctx: &Ctx, n: &Node, plan: Option<&[PlanStep]>, left: &Left) -> Vec<Item> {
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
    let untouched = ctx.untouched(n);
    let mut said: Vec<(usize, Item)> = (pieces.into_iter().enumerate())
        .map(|(k, (at, text))| {
            let it = Item::Assistant {
                blocks: parsed(n.id, k, text, streaming && k == last, untouched),
                attachments: std::mem::take(&mut attachments),
                streaming,
                after: Default::default(),
            };
            (at, it)
        })
        .collect();
    put_compactions(&mut said, n, streaming, model.agent_of(n.id));
    let mine: Vec<&PermissionRequest> = model
        .permissions
        .iter()
        .filter(|r| Some(r.project_id) == model.project && r.node_id == n.id)
        .collect();
    let shells = ctx.shells.get(&n.id).map_or(&[][..], Vec::as_slice);
    let pinned = plan.is_some() && viewer::plan_pinned(model, n.id);
    reply_items(
        n,
        model.current_project().map_or("", |p| &p.path),
        said,
        ctx.ui,
        plan,
        pinned,
        &mine,
        &model.question_answers,
        |t| {
            let started = t.kind == ToolKind::Agent;
            started.then(|| ctx.agent_calls.get(&(n.id, t.id.as_str())).copied())?
        },
        left,
        shells,
        &ctx.clock,
    )
}

/// Where in the reply `n` of `who` its chat was summarised, a line stands among its pieces `said`. A
/// reply that is nothing else (`/compact`) is the line alone.
fn put_compactions(said: &mut Vec<(usize, Item)>, n: &Node, runs: bool, who: &str) {
    let mut any = false;
    for c in &n.content.compactions {
        let Some(words) = compacted(c, runs && compacting(c, n), who) else {
            continue;
        };
        any = true;
        let at = c.tools_before as usize;
        // Before what was said after the last call, unless that was said already.
        let call = at.checked_sub(1).and_then(|i| n.content.tools.get(i));
        let after = c.text_offset > call.and_then(|t| t.text_offset).unwrap_or(0);
        let place = said.partition_point(|(k, it)| {
            *k < at || *k == at && (after || matches!(it, Item::Compacted(_)))
        });
        said.insert(place, (at, Item::Compacted(words)));
    }
    if any && !runs && n.content.tools.is_empty() {
        said.retain(|(_, it)| !matches!(it, Item::Assistant { blocks, .. } if blocks.is_empty()));
    }
}

/// The CLI is at `c` now, in the running reply `n`: nothing came after it, whether or not it said how
/// that ended.
fn compacting(c: &clerse_protocol::Compaction, n: &Node) -> bool {
    c.finished_at.is_none()
        && c.text_offset as usize == n.content.text.len()
        && c.tools_before as usize == n.content.tools.len()
}

/// What the line of `c` says, which `runs` or not. `None`: it changed nothing.
fn compacted(c: &clerse_protocol::Compaction, runs: bool, who: &str) -> Option<String> {
    if c.failed {
        return None;
    }
    if c.finished_at.is_none() {
        return runs.then(|| "compacting\u{2026}".to_string());
    }
    let sizes = match (c.before_tokens, c.after_tokens) {
        (Some(a), Some(b)) => format!(", {} to {} tokens", format_tokens(a), format_tokens(b)),
        _ => String::new(),
    };
    Some(format!("{who} summarised the chat so far{sizes}"))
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
fn ended_row(model: &Model, n: &Node) -> Option<Item> {
    (n.status == NodeStatus::Error).then(|| {
        if was_cancelled(n) {
            Item::Stopped(turn_ms(n).map(format_duration))
        } else {
            failed_item(n, model.driver_of(n.id), &model.tz.0)
        }
    })
}

/// The messages a text box stands under.
struct BoxOf<'a> {
    chat_root: Option<&'a Node>,
    nodes: &'a [&'a Node],
    /// A branch: the message it goes on from.
    forked_from: Option<NodeId>,
}

/// What fills the window after reply `n`, as far as its CLI said while it worked.
fn said_since(n: &Node) -> Option<context::Since> {
    let c = &n.content;
    let done = |c: &&clerse_protocol::Compaction| c.finished_at.is_some() && !c.failed;
    let chat = || (c.compactions.iter().rev().filter(done)).find_map(|c| c.after_tokens);
    (c.context_tokens.map(context::Since::All)).or_else(|| chat().map(context::Since::Chat))
}

/// The text box under a thread: what its session runs on and how full it is.
fn composer(
    ctx: &Ctx,
    id: WinId,
    line: WinId,
    of: BoxOf,
    branch: &str,
    asks_first: bool,
) -> Composer {
    let model = ctx.model;
    let BoxOf {
        chat_root,
        nodes,
        forked_from,
    } = of;
    // What a branch began with: it goes on from the session as it was there.
    let base = std::iter::successors(forked_from, |&id| {
        model.nodes[*ctx.index.get(&id)?].parent_id
    })
    .find_map(|id| model.context.get(&id));
    // The daemon's snapshot at the end of the thread's last finished turn (exact total and
    // window); without one, the header-only meter from the last `result` event.
    let snapshot = (nodes.iter().rev().find_map(|n| model.context.get(&n.id))).or(base);
    // What a running reply said is newer than the last full answer.
    let since = (nodes.iter().rev())
        .take_while(|n| !model.context.contains_key(&n.id))
        .find_map(|n| Some((*n, said_since(n)?)));
    let now = (snapshot.zip(since)).and_then(|(u, (_, s))| context::brought_up(u, s));
    let snapshot = now.as_ref().or(snapshot);
    let fill = since.and_then(|(n, s)| match s {
        context::Since::All(tokens) => Some((n, tokens)),
        context::Since::Chat(_) => None,
    });
    let tokens = (snapshot.map(|u| u.total_tokens)).or(fill.map(|f| f.1));
    let tokens = tokens.or_else(|| {
        (!nodes.is_empty())
            .then(|| ctx.ui.context_tokens.get(&(line as NodeId)).copied())
            .flatten()
    });
    // The first reply of a chat does not say how large the window is. Another chat's may have.
    let alike = || newest_context(model, fill?.0.content.model.as_deref()?);
    let sized = snapshot.or_else(alike);
    let window = sized.map_or(CONTEXT_MAX, |u| u.max_tokens as f64);
    let linked = chat_root.map_or(0, |r| {
        (viewer::linked_tokens(model, r.id).iter())
            .map(|(_, t)| t)
            .sum()
    });
    let selected = ctx.selected_win == Some(id);
    let sent = nodes.last().map_or_else(Default::default, |tip| {
        let node = |id| ctx.index.get(&id).map(|&i| &model.nodes[i]);
        crate::state::inherited_options(tip.id, node)
    });
    let label = thread_model_label(ctx, nodes, sent.model);
    let mut context = context_data(snapshot, tokens, linked, window as u64, &label);
    // Only what came after it makes a snapshot old, not the time.
    let passed =
        |u: &&clerse_protocol::ContextUsage| nodes.last().is_none_or(|n| n.id != u.node_id);
    let open = ctx.ui.context_open == Some(line);
    if let Some(u) = snapshot.filter(passed).filter(|_| open) {
        context.age = ctx.clock.ago(u.captured_at);
        context.old = ctx.clock.old(u.captured_at);
    }
    Composer::Full {
        branch: branch.to_string(),
        placeholder: if asks_first {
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
        },
        context_tokens: tokens.map(format_tokens).unwrap_or_default(),
        context_fill: tokens.map_or(0., |t| (t as f64 / window).min(1.) as f32),
        context_base: base.map(|u| (u.total_tokens as f64 / window).min(1.) as f32),
        context: context.into(),
        model: label,
        effort: (sent.effort.as_deref()).map_or_else(String::new, super::effort_label),
        agents: agents_a_stop_ends(model, nodes),
    }
}

/// The newest answer about how full a chat is whose reply was by model `on`.
pub(super) fn newest_context<'a>(
    model: &'a Model,
    on: &str,
) -> Option<&'a clerse_protocol::ContextUsage> {
    let of_it = model.context.values().filter(|u| u.model == on);
    of_it.max_by_key(|u| (u.captured_at, u.node_id))
}

/// How many agents end when the turn that `nodes` end with is stopped: those that work in its process.
/// One in an older process, by the reply that started it, goes on. Once that turn is over: all that work
/// for this window, if their CLI can be told so.
pub(super) fn agents_a_stop_ends(model: &Model, nodes: &[&Node]) -> usize {
    let (Some(first), Some(last)) = (nodes.first(), nodes.last()) else {
        return 0;
    };
    let Some(root) = model.root_of(first.id) else {
        return 0;
    };
    let session = |n: &Node| n.claude_session_id.clone();
    let now = session(last);
    let over = last.status != NodeStatus::Streaming;
    if over && model.driver_of(last.id) != Driver::Claude {
        return 0;
    }
    let ends = |id: NodeId| {
        let from = nodes.iter().find(|n| n.id == id);
        from.is_some_and(|n| over || now.is_none() || session(n).is_none() || session(n) == now)
    };
    let running = |a: &&Agent| a.status == AgentStatus::Running && ends(a.parent_node_id);
    model.agents_of(root).iter().filter(running).count()
}

/// The row above the messages: a chat's description, or what a branch works on. `own`: every node of
/// the chat itself.
fn about(
    model: &Model,
    kind: pane::WindowKind,
    chat_root: Option<&Node>,
    own: &[usize],
    nodes: &[&Node],
    empty: bool,
) -> Option<About> {
    let said: Vec<&str> = (nodes.iter())
        .filter(|n| n.role == Role::User)
        .map(|n| n.content.text.as_str())
        .collect();
    if let Some(root) = chat_root.filter(|_| !empty) {
        let stored = root.content.description.clone().unwrap_or_default();
        let by_agent = root.content.described_by == Some(Author::Agent);
        // `/clear` cut this branch loose: its line stays what it was until someone writes one.
        let unwritten = kind == pane::WindowKind::Detached
            && by_agent
            && is_first_message(&stored, &root.content.text);
        // As `chat.describe`: the session of the last finished reply is asked.
        let has_session = |n: &&Node| {
            n.role == Role::Assistant
                && n.status == NodeStatus::Done
                && n.claude_session_id.is_some()
        };
        let writer = own.iter().map(|&i| &model.nodes[i]).rfind(has_session);
        Some(About {
            text: (unwritten.then(|| working_on(&said)).flatten()).unwrap_or(stored),
            agent: gpui::SharedString::new(model.agent_of(writer.unwrap_or(root).id)),
            describes: model
                .lacks(writer.unwrap_or(root).id, Lack::Asides)
                .is_none(),
            by_agent,
            rewriting: model.rewriting(root.id),
        })
    } else if kind == pane::WindowKind::Branch {
        working_on(&said).map(|text| About {
            text,
            agent: gpui::SharedString::new(nodes.first().map_or("", |n| model.agent_of(n.id))),
            describes: true,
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
pub(super) fn tab_status(nodes: &[&Node], waiting: bool, clock: &Clock) -> TabStatus {
    if waiting {
        return TabStatus::Waiting;
    }
    if let Some(n) = nodes.iter().find(|n| n.status == NodeStatus::Streaming) {
        if (n.content.compactions.last()).is_some_and(|c| compacting(c, n)) {
            return TabStatus::Compacting;
        }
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
        Some(n) => TabStatus::Idle(clock.ago(n.created_at)),
        None => TabStatus::None,
    }
}
