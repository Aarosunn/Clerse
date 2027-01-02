use super::*;
use crate::canvas::scene::{ByChat, FolderCard};
use clerse_protocol::{
    AccountId, Agent, AttachmentKind, AttachmentRef, NOTE_OF_CLERSE, PermissionMode, Repo,
    SessionNote, Shell, Terminal, ViewsWindow, Writer,
};
use clerse_theme::components::{self as ui, Attempts, Ends, Folder};
use gpui::SharedString;
use std::borrow::Cow;
use std::cell::OnceCell;
use std::sync::Arc;

fn terminals(model: &Model) -> impl Iterator<Item = (Card, &Terminal)> {
    let here = model
        .terminals
        .iter()
        .filter(|t| Some(t.project_id) == model.project);
    here.map(|t| (Card::Terminal { terminal: t.id }, t))
}

pub(super) fn terminals_in(model: &Model, s: &SectionLayout) -> Vec<Card> {
    (terminals(model).map(|(card, _)| card))
        .filter(|card| views_window::of_card(s, *card).is_some())
        .collect()
}

pub(super) fn is_busy(model: &Model, w: &ViewsWindow) -> bool {
    terminals(model).any(|(card, t)| t.busy && w.cards.contains(&card))
}

pub fn terminal_name(t: &Terminal) -> String {
    t.name.clone().unwrap_or_else(|| "Terminal".into())
}

pub(super) fn terminal_window(model: &Model, card: Card, rect: Rect) -> Option<Win> {
    let (_, t) = terminals(model).find(|(c, _)| *c == card)?;
    let body = Body::LiveTerminal { running: t.busy };
    let id = viewer::card_win(card);
    Some(Win::new(
        id,
        WinKind::LiveTerminal,
        terminal_name(t),
        rect,
        body,
    ))
}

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
        live_file: viewer::on_disk::live_file(model, v),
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
    pub(super) index: &'a IdMap<NodeId, usize>,
    pub(super) scope: &'a Scope,
    pub(super) groups: &'a AttemptGroups,
    pub(super) docks: &'a [Dock],
    pub(super) lines: &'a HashMap<NodeId, Vec<Stretch>>,
    pub(super) threads: &'a [Thread],
    pub(super) ui: &'a UiState,
    pub(super) clock: Clock,
    pub(super) selected_win: Option<WinId>,
    pub(super) shells: HashMap<NodeId, Vec<&'a Shell>>,
    pub(super) agent_calls: HashMap<(NodeId, &'a str), &'a Agent>,
    pub(super) said_model: OnceCell<HashMap<AccountId, &'a str>>,
}

impl Ctx<'_> {
    fn said_model(&self, account: AccountId) -> Option<String> {
        let said = self.said_model.get_or_init(|| said_models(self.model));
        said.get(&account).map(std::string::ToString::to_string)
    }

    pub(super) fn untouched(&self, n: &Node) -> bool {
        let Scope::Chats(touched) = self.scope else {
            return false;
        };
        !touched.contains(&n.id) && self.index.contains_key(&n.id)
    }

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
    pub(crate) head: NodeId,
    pub(crate) nodes: Vec<usize>,
    pub(crate) from: Option<NodeId>,
}

#[derive(Debug, Clone)]
pub(crate) struct Threads {
    pub(crate) list: Vec<Thread>,
    pub(crate) stand_in: HashMap<NodeId, NodeId>,
    pub(crate) groups: AttemptGroups,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shape {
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

pub(crate) fn threads(nodes: &[Node]) -> Vec<Thread> {
    thread_map(nodes).list
}

pub(crate) fn thread_map(nodes: &[Node]) -> Threads {
    let index: IdMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let groups = AttemptGroups::new(nodes, &index);
    let parent_of = |n: &Node| n.parent_id.filter(|p| index.contains_key(p));
    let first_of = |n: &Node| &nodes[index[&groups.origin(n.id)]];
    let is_fork = |n: &Node| first_of(n).is_branch();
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

fn default_model(model: &Model, account: AccountId) -> Option<&str> {
    let own = model.accounts.iter().find(|a| a.id == account);
    let claude = own.is_none_or(|a| a.driver == Driver::Claude);
    (model.model_name.as_deref()).filter(|id| claude && !id.is_empty())
}

fn thread_model_label(
    ctx: &Ctx,
    tip: Option<&Node>,
    visible: &[&Node],
    sent: Option<String>,
) -> (Option<String>, String) {
    let model = ctx.model;
    let account = tip.map_or(FIRST_ACCOUNT, |n| n.account_id);
    let own = model.accounts.iter().find(|a| a.id == account);
    let said = |n: &Node| {
        (n.account_id == account)
            .then(|| n.content.model.clone())
            .flatten()
    };
    let raw = sent
        .or_else(|| default_model(model, account).map(Into::into))
        .or_else(|| visible.iter().rev().copied().chain(tip).find_map(said))
        .or_else(|| ctx.said_model(account));
    let name = match (&raw, own) {
        (Some(raw), _) => model_display(&model.accounts, account, raw),
        (None, Some(a)) if a.driver != Driver::Claude => return (None, a.name.clone()),
        (None, _) => "Model".into(),
    };
    (raw, with_account(&model.accounts, account, name))
}

fn epoch_of(model: &Model, index: &IdMap<NodeId, usize>, head: NodeId) -> u32 {
    (index.get(&head))
        .and_then(|&i| model.nodes[i].content.window_session_epoch)
        .unwrap_or(0)
}

fn daemon_head(model: &Model, t: &[usize]) -> Option<NodeId> {
    let nodes: Vec<&Node> = t.iter().map(|&i| &model.nodes[i]).collect();
    let tip = nodes.last()?;
    Some(known_or_guessed_head(model, &nodes, tip))
}

pub(super) fn seen_and_cleared(
    model: &Model,
    index: &IdMap<NodeId, usize>,
    t: &Thread,
) -> (Vec<usize>, Vec<usize>) {
    let epoch = daemon_head(model, &t.nodes).map_or(0, |h| epoch_of(model, index, h));
    let seen = |&i: &usize| model.nodes[i].content.session_epoch >= epoch;
    t.nodes.iter().copied().partition(seen)
}

pub fn written(n: &Node) -> bool {
    let c = &n.content;
    let by_clerse = c.written_by.is_some_and(|by| by.writer == Writer::Clerse);
    n.role == Role::User && c.shell_id.is_none() && !c.woken && !by_clerse
}

pub(crate) fn name_of_window(model: &Model, t: &Thread) -> String {
    let first_attempt = model.index_of(t.head).map(|i| &model.nodes[i]);
    if let Some(title) = first_attempt.and_then(|n| n.content.title.clone()) {
        return title;
    }
    let epoch = first_attempt.and_then(|n| n.content.window_session_epoch);
    let own: Vec<&Node> = t.nodes.iter().map(|&i| &model.nodes[i]).collect();
    let mut seen = own.clone();
    seen.retain(|n| n.content.session_epoch >= epoch.unwrap_or(0));
    let said = first_message(&seen).or_else(|| first_message(&own));
    said.unwrap_or_else(|| match first_attempt.is_some_and(Node::is_branch) {
        true => "New branch".into(),
        false => "New chat".into(),
    })
}

fn first_message(visible: &[&Node]) -> Option<String> {
    (visible.iter())
        .find(|n| written(n) && !n.content.text.trim().is_empty())
        .map(|n| title_of(&n.content.text))
}

fn has_chip(a: &AttachmentRef, by_chat: bool) -> bool {
    let is_of_clerse = a.kind == AttachmentKind::Note && (by_chat || a.name == NOTE_OF_CLERSE);
    a.view_id.is_none() && !is_of_clerse
}

fn unsent_text(ctx: &Ctx, head: &Node) -> crate::canvas::scene::Blocks {
    let made_at = head.content.branch_of.and_then(|m| ctx.index.get(&m));
    let text = (ctx.ui.unsent.get(&head.id).map(String::as_str))
        .or(made_at.map(|&m| ctx.model.nodes[m].content.text.as_str()));
    markdown::written(text.unwrap_or_default()).into()
}

pub(super) fn branch_label(ctx: &Ctx, t: &Thread) -> String {
    let head = ctx.index.get(&t.head).map(|&i| &ctx.model.nodes[i]);
    if let Some(name) = head.and_then(tab_name) {
        return name.clone();
    }
    let (visible, _) = seen_and_cleared(ctx.model, ctx.index, t);
    let visible: Vec<&Node> = visible.iter().map(|&i| &ctx.model.nodes[i]).collect();
    if let Some(msg) = first_message(&visible) {
        return slug(&msg);
    }
    match head.filter(|n| n.is_chat()) {
        Some(chat) => slug(chat.content.title.as_deref().unwrap_or("New chat")),
        None => slug(""),
    }
}

struct Ask {
    from: NodeId,
    request: Option<String>,
    of_helper: bool,
    item: Item,
}

fn folder_ask(model: &Model, (from, card, waits): (NodeId, &Arc<FolderCard>, FolderWait)) -> Ask {
    let has_home = model.current_project().is_some_and(|p| p.home.is_some());
    Ask {
        from,
        request: None,
        of_helper: waits == FolderWait::Agent,
        item: Item::Folder {
            card: card.clone(),
            note: folder::folder_note(card.driver, waits, has_home),
            can_wait: matches!(waits, FolderWait::Message | FolderWait::Nothing),
        },
    }
}

fn permission_asks(
    ctx: &Ctx,
    shows: impl Fn(NodeId) -> bool,
    helper_here: impl Fn(NodeId) -> bool,
) -> impl Iterator<Item = Ask> {
    let model = ctx.model;
    let of_helper = move |r: &PermissionRequest| {
        r.agent_id
            .is_some_and(|id| model.agent(id).is_some_and(is_helper))
    };
    let here = move |r: &&PermissionRequest| {
        Some(r.project_id) == model.project
            && (shows(r.node_id) || of_helper(r) && helper_here(r.node_id))
    };
    model.permissions.iter().filter(here).map(move |req| {
        let front = model.front_request() == Some(req.request_id.as_str());
        let is_open = ctx.ui.asks_open.contains(&req.request_id);
        Ask {
            from: req.node_id,
            request: Some(req.request_id.clone()),
            of_helper: of_helper(req),
            item: Item::Permission(card(model, req, front, is_open, &ctx.clock)),
        }
    })
}

pub(super) fn thread_win(ctx: &Ctx, head: Option<NodeId>) -> Made {
    let model = ctx.model;
    let id = head.map_or(EMPTY_WIN, |h| h as WinId);
    let line = (head.and_then(|h| ctx.lines.get(&h))).map_or(&[][..], Vec::as_slice);
    let (mut requests, mut counters_of) = (vec![], vec![]);
    let mut helper_cards = vec![];
    let head_node = head
        .and_then(|h| ctx.index.get(&h))
        .map(|&i| &model.nodes[i]);
    let chat_root = head_node.filter(|n| n.is_chat());
    let kind = match (head, chat_root) {
        (Some(_), None) => pane::WindowKind::Branch,
        (_, Some(n)) if section_of(model, ctx.index, n.id) != n.id => pane::WindowKind::Detached,
        _ => pane::WindowKind::Chat,
    };
    let is_branch = kind == pane::WindowKind::Branch;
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
    let mut items = Vec::with_capacity(visible_nodes.len());
    let mut nodes_of = Vec::with_capacity(visible_nodes.len());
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
    let live_from = at - line.last().map_or(0, |s| s.nodes.len());
    let with_cleared = |id: NodeId| {
        let mut nodes = line.iter().flat_map(|s| s.nodes.iter().chain(&s.cleared));
        nodes.any(|&i| model.nodes[i].id == id)
    };
    let helper_here = |started_by: NodeId| {
        with_cleared(started_by)
            || head.is_some() && window_of_a_reply_sent_again(ctx, started_by) == head
    };
    let folder = model.folder_card_in_window(with_cleared, helper_here);
    let (agents_folder, folder) = match folder {
        Some((_, _, FolderWait::Agent)) => (folder, None),
        _ => (None, folder),
    };
    let if_visible = |from: NodeId| visible_nodes.iter().any(|n| n.id == from).then_some(from);
    let mut asks: Vec<Ask> = (agents_folder.map(|f| folder_ask(model, f)).into_iter())
        .chain(permission_asks(ctx, with_cleared, helper_here))
        .collect();
    let waiting = folder.is_some() || !asks.is_empty();
    let mut changes_since = repos::since_the_last_message(model, &visible_nodes);
    let mut silent = quiet::silent(model, visible_nodes.first().copied(), helper_here);
    let mut end_what_was_sent = |items: &mut Vec<Item>, nodes_of: &mut Vec<Option<NodeId>>| {
        for ask in std::mem::take(&mut asks) {
            requests.extend(ask.request.map(|id| (items.len(), id)));
            helper_cards.extend(ask.of_helper.then_some(items.len()));
            nodes_of.push(if_visible(ask.from));
            items.push(ask.item);
        }
        nodes_of.extend(changes_since.iter().map(|_| None));
        items.append(&mut changes_since);
        nodes_of.extend(silent.iter().map(|_| None));
        items.append(&mut silent);
    };
    let mut same_files = copies::same_file_lines_by_reply(model, daemon.as_ref(), &visible_nodes);
    let in_bypass = daemon
        .is_some_and(|w| model.mode_on(w.head, model.driver_of(w.tip)) == PermissionMode::Bypass);
    let mut ran_in = (visible_nodes.first()).map_or_default(|n| RanIn::of(model, n));
    for (i, &n) in visible_nodes.iter().enumerate() {
        ran_in.follow(model, n);
        while let Some(&(_, on)) = starts.first().filter(|s| s.0 == i) {
            starts.remove(0);
            instead.push(on);
        }
        if n.status == NodeStatus::Draft {
            end_what_was_sent(&mut items, &mut nodes_of);
        }
        let changes = repos::above(ctx, n);
        nodes_of.extend(changes.iter().map(|_| None));
        items.extend(changes);
        let mut push = |items: &mut Vec<Item>, it: Item| {
            nodes_of.push(Some(n.id));
            items.push(it);
        };
        if let Some(words) = now_on(ctx, n, visible_nodes.get(i + 1).copied()) {
            push(&mut items, Item::NowOn(words));
        }
        match n.role {
            Role::User if n.content.woken => {
                push(&mut items, Item::Woken(plain_line(&n.content.text)));
            }
            Role::User if !written(n) => {
                if let Some(told) = quiet::note(model, n) {
                    push(&mut items, Item::Note(told));
                }
            }
            Role::User => {
                let has_text = !n.content.text.is_empty();
                let in_place = !instead.is_empty();
                let unsent = n.status == NodeStatus::Draft && !has_text && in_place;
                let by_chat = (n.content.written_by).filter(|by| by.writer == Writer::Chat);
                let files: Vec<AttachmentRef> = (n.content.attachments.iter())
                    .filter(|a| has_chip(a, by_chat.is_some()))
                    .cloned()
                    .collect();
                if has_text || !files.is_empty() || in_place {
                    let blocks = match unsent {
                        true => unsent_text(ctx, n),
                        false => written_by_you(n.id, &n.content.text, ctx.untouched(n)),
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
                        from: by_chat.map(|by| ByChat {
                            chat: by.chat,
                            in_auto: in_bypass,
                        }),
                    };
                    push(&mut items, it);
                }
            }
            Role::Assistant => {
                let plan = plan.as_deref().filter(|_| plan_anchor == Some(n.id));
                let next = (visible_nodes.get(i + 1)).filter(|m| m.status != NodeStatus::Draft);
                let left = match model.left(n, next.copied()) {
                    Left::Open(_) if i < live_from => Left::Words,
                    left => left,
                };
                let mut rows = reply_rows(ctx, n, plan, &left, &ran_in);
                rows.extend(changed_row(n).map(Item::Changed));
                let begun_here = same_files.extract_if(.., |(reply, _)| *reply == n.id);
                copies::put_after_changed(&mut rows, begun_here.map(|(_, line)| line).collect());
                for it in rows {
                    push(&mut items, it);
                }
                if let Left::Open(q) = left {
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
    end_what_was_sent(&mut items, &mut nodes_of);
    instead.extend(starts.into_iter().map(|(_, on)| on));
    let last = line.last().map(|s| &model.nodes[ctx.index[&s.head]]);
    if let Some(head) = last.filter(|_| !instead.is_empty()) {
        let (attempts, on) = counters(&instead);
        counters_of.push((items.len(), on));
        nodes_of.push(Some(head.id));
        items.push(Item::User {
            blocks: unsent_text(ctx, head),
            files: vec![],
            attempts,
            unsent: true,
            from: None,
        });
    }
    if let Some(folder) = folder {
        let ask = folder_ask(model, folder);
        nodes_of.push(if_visible(ask.from));
        items.push(ask.item);
    }

    items.shrink_to_fit();
    #[cfg(any(test, feature = "test-support"))]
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
    let own = line.first().into_iter().flat_map(|s| &s.nodes);
    let own: Vec<&Node> = own.map(|&i| &model.nodes[i]).collect();
    let title = stored.unwrap_or_else(|| {
        if is_branch {
            "Branch".to_string()
        } else {
            first_message(&own).unwrap_or_else(|| "New chat".to_string())
        }
    });
    let name_of = |line: WinId| {
        if kind == pane::WindowKind::Chat && line == id {
            return "main".to_string();
        }
        let thread = ctx.threads.iter().find(|t| t.head == line as NodeId);
        branch_label(ctx, thread.expect("every line is a thread"))
    };
    let branch = name_of(id);
    let writing_to = name_of(on_line);
    let composer = composer(
        ctx,
        id,
        on_line,
        BoxOf {
            daemon,
            nodes: &visible_nodes,
            forked_from: is_branch
                .then(|| own.first().and_then(|n| n.parent_id))
                .flatten(),
        },
        &writing_to,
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
        turn_time: visible_nodes
            .iter()
            .find(|n| n.status == NodeStatus::Streaming)
            .map(|n| ctx.clock.ran(n.created_at)),
        mode: Some(daemon.map_or_else(
            || (model.first_mode(), Driver::Claude),
            |w| (model.permission_mode(w.head), model.driver_of(w.tip)),
        )),
        unsent: (visible_nodes.last()).is_none_or(|n| n.status == NodeStatus::Draft),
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
        helper_cards,
        counters: counters_of,
        title_key,
        daemon,
    }
}

fn now_on(ctx: &Ctx, n: &Node, next: Option<&Node>) -> Option<String> {
    let (model, sent) = (ctx.model, n.status != NodeStatus::Draft);
    let before = n.parent_id.and_then(|p| ctx.index.get(&p));
    let before = before.map(|&i| &model.nodes[i]);
    let goes_on = before.is_none_or(|b| b.content.session_epoch == n.content.session_epoch);
    if n.role != Role::User || !sent || !goes_on {
        return None;
    }
    let account = model.accounts.iter().find(|a| a.id == n.account_id);
    let name = account.map_or_else(|| "another agent".into(), |a| plain_line(&a.name));
    let reply = next.filter(|r| r.parent_id == Some(n.id));
    let previous_note = before.and_then(|b| b.content.session_note);
    let note = reply
        .and_then(|r| r.content.session_note)
        .filter(|&note| Some(note) != previous_note)
        .and_then(session_note_words)
        .map(str::to_string);
    let replayed = reply.and_then(|r| r.content.replayed.as_ref());
    let left_out = replayed.map_or(0, |r| r.left_out);
    let views = replayed.map_or(&[][..], |r| &r.views_left_out);
    let moved = before.is_some_and(|b| b.account_id != n.account_id);
    let moved = moved.then(|| format!("now on {name}"));
    let cut = match left_out {
        0 => None,
        1 => Some("1 older message left out".to_string()),
        k => Some(format!("{k} older messages left out")),
    };
    let names: Vec<String> = views.iter().map(|v| plain_line(&v.name)).collect();
    let names = names.join(", ");
    let views = match views.len() {
        0 => None,
        1 => Some(format!("linked View not sent along: {names}")),
        _ => Some(format!("linked Views not sent along: {names}")),
    };
    let says: Vec<String> = moved
        .into_iter()
        .chain(note)
        .chain(cut)
        .chain(views)
        .collect();
    (!says.is_empty()).then(|| says.join(" \u{b7} "))
}

fn session_note_words(note: SessionNote) -> Option<&'static str> {
    match note {
        SessionNote::Rewound => {
            Some("in a new session: the terminal went back to an earlier message")
        }
        SessionNote::StillWorks => {
            Some("in a new session: the old one still works in the background")
        }
        SessionNote::Unread => Some("messages from the terminal may be missing here"),
        SessionNote::Unknown => None,
    }
}

fn with_coming(n: &Node) -> Cow<'_, Node> {
    let coming = n.content.coming.as_deref();
    let Some(call) = coming.filter(|t| !is_task_tool(&t.name)) else {
        return Cow::Borrowed(n);
    };
    let mut n = n.clone();
    n.content.tools.push(call.clone());
    Cow::Owned(n)
}

pub(super) fn reply_rows(
    ctx: &Ctx,
    n: &Node,
    plan: Option<&[PlanStep]>,
    left: &Left,
    ran_in: &RanIn,
) -> Vec<Item> {
    let model = ctx.model;
    let streaming = n.status == NodeStatus::Streaming;
    let edit = (n.content.display_text.as_deref())
        .filter(|e| !e.is_empty() && !ctx.ui.reply_show_orig.contains(&n.id));
    let whole = n.content.hidden || ctx.ui.reply_editing == Some(n.id);
    let instead = edit.or(whole.then_some(n.content.text.as_str()));
    let drawn = with_coming(n);
    let pieces = reply_pieces(&drawn.content, instead);
    let mut attachments: Vec<Attachment> = (n.content.tools.iter())
        .filter(|t| attach_kind(t.kind).is_some())
        .map(|_| Attachment { opens: None })
        .collect();
    let last = pieces.len() - 1;
    let untouched = ctx.untouched(n);
    let fixes = model.formula_fixes(n);
    let mut said: Vec<(usize, Item)> = (pieces.into_iter().enumerate())
        .map(|(k, (at, text))| {
            let blocks = parsed(n.id, k, text, streaming && k == last, untouched);
            let fixes = fixes.filter(|_| !ui::formulas_in(blocks.iter()).is_empty());
            let it = Item::Assistant {
                fixes: fixes.map(|fixes| shown_fixes(ctx, n.id, fixes)),
                blocks,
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
        &drawn,
        ran_in,
        said,
        ctx.ui,
        plan,
        pinned,
        &mine,
        |t| {
            let started = t.kind == ToolKind::Agent;
            started.then(|| ctx.agent_calls.get(&(n.id, t.id.as_str())).copied())?
        },
        left,
        shells,
        &ctx.clock,
    )
}

fn shown_fixes(
    ctx: &Ctx,
    node: NodeId,
    fixes: &[(SharedString, ui::FormulaFix)],
) -> ui::FormulaFixes {
    let written = &ctx.ui.formulas_as_written;
    (fixes.iter().cloned())
        .map(|(source, mut fix)| {
            if let ui::FormulaFix::Fixed { as_written, .. } = &mut fix {
                *as_written = written.contains(&(node, source.to_string()));
            }
            (source, fix)
        })
        .collect()
}

fn put_compactions(said: &mut Vec<(usize, Item)>, n: &Node, runs: bool, who: &str) {
    let mut any = false;
    for c in &n.content.compactions {
        let Some(words) = compacted(c, runs && compacting(c, n), who) else {
            continue;
        };
        any = true;
        let at = c.tools_before as usize;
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

fn compacting(c: &clerse_protocol::Compaction, n: &Node) -> bool {
    c.finished_at.is_none()
        && c.text_offset as usize == n.content.text.len()
        && c.tools_before as usize == n.content.tools.len()
}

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

fn silent_plan(model: &Model, nodes: &[&Node]) -> Option<NodeId> {
    let at = (nodes.iter()).rposition(|n| {
        model.plans.contains_key(&n.id) && model.driver_of(n.id) != Driver::Claude
    })?;
    let mut upto = nodes[..=at].iter().rev();
    upto.find(|n| n.role == Role::Assistant).map(|n| n.id)
}

fn ended_row(model: &Model, n: &Node) -> Option<Item> {
    (n.status == NodeStatus::Error).then(|| {
        if was_cancelled(n) {
            Item::Stopped(turn_ms(n).map(format_duration))
        } else {
            failed_item(n, model.driver_of(n.id), &model.tz.0)
        }
    })
}

struct BoxOf<'a> {
    daemon: Option<DaemonWindow>,
    nodes: &'a [&'a Node],
    forked_from: Option<NodeId>,
}

fn said_since(n: &Node) -> Option<context::Since> {
    let c = &n.content;
    let done = |c: &&clerse_protocol::Compaction| c.finished_at.is_some() && !c.failed;
    let chat = || (c.compactions.iter().rev().filter(done)).find_map(|c| c.after_tokens);
    (c.context_tokens.map(context::Since::All)).or_else(|| chat().map(context::Since::Chat))
}

fn same_model_since<'a>(
    model: &'a Model,
    report: &clerse_protocol::ContextUsage,
    tip: Option<&'a Node>,
    node: impl Fn(NodeId) -> Option<&'a Node>,
) -> bool {
    let Some(told) = node(report.node_id) else {
        return true;
    };
    let account = told.account_id;
    let name = |id: &str| model_display(&model.accounts, account, id);
    let since: Vec<&Node> = std::iter::successors(tip, |n| n.parent_id.and_then(&node))
        .take_while(|n| n.id != told.id)
        .filter(|n| n.status != NodeStatus::Draft)
        .collect();
    let mut answers = since.iter().filter(|n| n.role == Role::Assistant);
    let answered = answers.find_map(|n| n.content.model.as_deref());
    let sent = (since.iter()).find(|n| n.role == Role::User && !n.content.woken);
    let ran = sent.and_then(|n| {
        let picked = n.content.model.as_deref();
        picked.or_else(|| default_model(model, account))
    });
    let ran_other = |ran: &str| {
        let request = told.parent_id.and_then(&node);
        let before = request.and_then(|n| n.content.model.as_deref());
        size_in_brackets(ran) != size_in_brackets(before.unwrap_or(&report.model))
            || is_other_model(&model.accounts, account, ran, before, &report.model)
    };
    since.first().is_none_or(|n| n.account_id == account)
        && answered.is_none_or(|now| name(now) == name(&report.model))
        && !ran.is_some_and(ran_other)
}

fn size_in_brackets(model: &str) -> Option<&str> {
    let (_, size) = model.split_once('[')?;
    size.split(']').next()
}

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
        daemon,
        nodes,
        forked_from,
    } = of;
    let base = std::iter::successors(forked_from, |&id| {
        model.nodes[*ctx.index.get(&id)?].parent_id
    })
    .find_map(|id| model.context.get(&id));
    let snapshot = (nodes.iter().rev().find_map(|n| model.context.get(&n.id))).or(base);
    let since = (nodes.iter().rev())
        .take_while(|n| !model.context.contains_key(&n.id))
        .find_map(|n| Some((*n, said_since(n)?)));
    let now = (snapshot.zip(since)).and_then(|(u, (_, s))| context::brought_up(u, s));
    let snapshot = now.as_ref().or(snapshot);
    let node = |id| ctx.index.get(&id).map(|&i| &model.nodes[i]);
    let tip = daemon.and_then(|w| node(w.tip));
    let sent = tip.map_or_else(Default::default, |tip| {
        crate::state::inherited_options(tip.id, node)
    });
    let limit = snapshot.and_then(|u| {
        (u.auto_compact_threshold)
            .filter(|_| same_model_since(model, u, nodes.last().copied(), node))
    });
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
    let alike = || newest_context(model, fill?.0.content.model.as_deref()?);
    let sized = snapshot.or_else(alike);
    let window = sized.map_or(CONTEXT_MAX, |u| u.max_tokens as f64);
    let linked = daemon.map_or(0, |w| viewer::linked_tokens(model, node, w.head, w.tip));
    let selected = ctx.selected_win == Some(id);
    let (model_id, label) = thread_model_label(ctx, tip, nodes, sent.model);
    let told = match snapshot {
        Some(u) => node(u.node_id).map(|n| (n.account_id, u.model.as_str())),
        None => fill.and_then(|(n, _)| Some((n.account_id, n.content.model.as_deref()?))),
    };
    let heading = told.filter(|(_, id)| !id.is_empty()).map(|(account, id)| {
        let name = model_display(&model.accounts, account, id);
        with_account(&model.accounts, account, name)
    });
    let heading = heading.as_ref().unwrap_or(&label);
    let mut context = context_data(snapshot, limit, tokens, linked, window as u64, heading);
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
        context_tokens: tokens.map_or_default(format_tokens),
        context_fill: tokens.map_or(0., |t| (t as f64 / window).min(1.) as f32),
        context_base: base.map(|u| (u.total_tokens as f64 / window).min(1.) as f32),
        context: context.into(),
        model: label,
        model_id,
        effort: (sent.effort.as_deref())
            .filter(|_| !nodes.is_empty())
            .map_or_else(String::new, super::effort_label),
        agents: daemon.map_or_default(|w| agents_a_stop_at_ends(model, w.tip, nodes)),
        repos: repos_shown(model, line as NodeId),
        copies: None,
    }
}

fn repos_shown(model: &Model, chat: NodeId) -> Option<std::rc::Rc<[Folder]>> {
    let folder = |r: &Repo| Folder {
        path: r.path.clone().into(),
        there: r.there,
    };
    let repos = model.repos_shown(Some(chat).filter(|c| *c != NO_CHAT))?;
    Some(repos.iter().map(folder).collect())
}

pub(super) fn newest_context<'a>(
    model: &'a Model,
    on: &str,
) -> Option<&'a clerse_protocol::ContextUsage> {
    let of_it = model.context.values().filter(|u| u.model == on);
    of_it.max_by_key(|u| (u.captured_at, u.node_id))
}

pub(super) fn agents_a_stop_ends(model: &Model, nodes: &[&Node]) -> usize {
    (nodes.last()).map_or(0, |tip| agents_a_stop_at_ends(model, tip.id, nodes).all())
}

fn agents_a_stop_at_ends(model: &Model, tip: NodeId, nodes: &[&Node]) -> Ends {
    let Some(root) = nodes.first().and_then(|n| model.root_of(n.id)) else {
        return Ends::default();
    };
    let ends = |a: &&Agent| match a.account_id {
        Some(_) => window_of(model, a.parent_node_id) == window_of(model, tip),
        None => ends_with_the_cli(model, nodes, a.parent_node_id),
    };
    let running = |a: &&Agent| a.status == AgentStatus::Running && ends(a);
    let mut n = Ends::default();
    for a in model.agents_of(root).iter().filter(running) {
        match is_helper(a) {
            true => n.helpers += 1,
            false => n.agents += 1,
        }
    }
    n
}

fn ends_with_the_cli(model: &Model, nodes: &[&Node], starter: NodeId) -> bool {
    let from = nodes.iter().find(|n| n.id == starter);
    let Some((from, last)) = from.zip(nodes.last()) else {
        return false;
    };
    if last.status != NodeStatus::Streaming {
        return model.driver_of(last.id) == Driver::Claude;
    }
    let (then, now) = (&from.claude_session_id, &last.claude_session_id);
    then.is_none() || now.is_none() || then == now
}

pub(super) fn window_of_a_reply_sent_again(ctx: &Ctx, reply: NodeId) -> Option<NodeId> {
    let window = window_of(ctx.model, reply)?;
    let is_in_it = |s: &Stretch| window_of(ctx.model, s.head) == Some(window);
    let shows_it = (ctx.lines.iter()).filter(|(_, line)| line.iter().any(is_in_it));
    shows_it.map(|(&at, _)| at).min()
}

fn window_of(model: &Model, id: NodeId) -> Option<NodeId> {
    let node = |id| model.index_of(id).map(|i| &model.nodes[i]);
    let mut at = node(id)?;
    loop {
        let first = at.content.resend_of.and_then(node).unwrap_or(at);
        match at.parent_id.and_then(node) {
            Some(up) if !first.is_branch() => at = up,
            _ => return Some(first.id),
        }
    }
}

fn about(
    model: &Model,
    kind: pane::WindowKind,
    chat_root: Option<&Node>,
    own: &[usize],
    nodes: &[&Node],
    empty: bool,
) -> Option<About> {
    let said: Vec<&str> = (nodes.iter())
        .filter(|n| written(n))
        .map(|n| n.content.text.as_str())
        .collect();
    if let Some(root) = chat_root.filter(|_| !empty) {
        let stored = root.content.description.clone().unwrap_or_default();
        let by_agent = root.content.described_by == Some(Author::Agent);
        let unwritten = kind == pane::WindowKind::Detached
            && by_agent
            && is_first_message(&stored, &root.content.text);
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

fn known_or_guessed_head(model: &Model, chain: &[&Node], tip: &Node) -> NodeId {
    for n in chain.iter().rev() {
        if let Some(head) = model.daemon_window(n.id) {
            return head;
        }
    }
    let first = chain.first().unwrap_or(&tip);
    first.content.resend_of.unwrap_or(first.id)
}

pub(super) fn tab_status(nodes: &[&Node], waiting: bool, clock: &Clock) -> TabStatus {
    if waiting {
        return TabStatus::Waiting;
    }
    if let Some(n) = nodes.iter().find(|n| n.status == NodeStatus::Streaming) {
        if (n.content.compactions.last()).is_some_and(|c| compacting(c, n)) {
            return TabStatus::Compacting;
        }
        let coming = n.content.coming.as_deref();
        return match coming.or(n.content.tools.last()) {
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
