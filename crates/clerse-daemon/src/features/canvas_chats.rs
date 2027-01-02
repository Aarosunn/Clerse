use crate::App;
use crate::data::store::{DbResult, Kind, Opened, Thing};
use crate::errors::{bad_request, internal, not_found};
use crate::features::agents::refuse_agents_chat;
use crate::features::canvas::{Arranged, Middle, OnCanvas, PLACES, Room, arrange, make_room};
use crate::features::chat::{ChatPatch, update_chat};
use clerse_protocol::{
    AgentStatus, Author, CanvasChats, CanvasFull, ErrorCode, Event, ItemState, Node, NodeId,
    ProjectId, RpcError,
};
use rusqlite::OptionalExtension;
use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};

pub(crate) const MAX_CHATS: RangeInclusive<u64> = 1..=PLACES.len() as u64;
const DEFAULT_MAX_CHATS: u64 = 5;

#[derive(Default)]
pub(crate) struct LookedAt(Mutex<Vec<Weak<AtomicI64>>>);

#[derive(Default)]
pub(crate) struct Looks(Option<(Arc<App>, Arc<AtomicI64>)>);

const NO_CHAT: NodeId = 0;

impl Looks {
    fn at(&mut self, app: &Arc<App>, chat: NodeId) {
        let (_, own) = self.0.get_or_insert_with(|| {
            let own = Arc::new(AtomicI64::new(chat));
            crate::in_time::lock(&app.looked_at.0).push(Arc::downgrade(&own));
            (app.clone(), own)
        });
        own.store(chat, Relaxed);
    }
}

impl Drop for Looks {
    fn drop(&mut self) {
        if let Some((app, own)) = &self.0 {
            own.store(NO_CHAT, Relaxed);
            app.inbox_changed.notify_waiters();
        }
    }
}

impl LookedAt {
    fn chats(&self) -> HashSet<NodeId> {
        let mut all = crate::in_time::lock(&self.0);
        all.retain(|one| one.strong_count() > 0);
        let one = |one: &Weak<AtomicI64>| Some(one.upgrade()?.load(Relaxed));
        all.iter().filter_map(one).collect()
    }
}

fn working_chats(app: &App) -> Result<HashSet<NodeId>, RpcError> {
    let asked_in = app.perms.pending().into_iter().map(|r| r.node_id);
    let nodes = app.working_nodes().into_iter().chain(asked_in);
    nodes
        .chain(app.live.at_work())
        .filter_map(|node| app.store.agents_chat(node).optional().transpose())
        .collect::<Result<_, _>>()
        .map_err(internal)
}

fn agents_run(app: &App, chat: NodeId) -> Result<bool, RpcError> {
    let agents = app.store.agents(chat).map_err(internal)?;
    Ok(agents.iter().any(|a| a.status == AgentStatus::Running))
}

fn most_chats(app: &App) -> Result<usize, RpcError> {
    let most: Option<u64> = app.store.global("max_canvas_chats").map_err(internal)?;
    let most = most.unwrap_or(DEFAULT_MAX_CHATS);
    Ok(most.clamp(*MAX_CHATS.start(), *MAX_CHATS.end()) as usize)
}

fn who_leaves(app: &App, canvas: ProjectId, comes: NodeId) -> Result<Vec<NodeId>, RpcError> {
    let most = most_chats(app)?;
    let (looked_at, working) = (app.looked_at.chats(), working_chats(app)?);
    let chats = read(app, canvas)?.chats.into_iter().map(|c| {
        Ok(OnCanvas {
            chat: c.chat_id,
            used_at: c.used_at,
            pinned: c.pinned,
            busy: working.contains(&c.chat_id) || agents_run(app, c.chat_id)?,
            looked_at: looked_at.contains(&c.chat_id),
        })
    });
    match make_room(&chats.collect::<Result<Vec<_>, RpcError>>()?, comes, most) {
        Room::Made { leave } => Ok(leave),
        Room::Full(full) => Err(RpcError::canvas_full(full, in_words(full))),
    }
}

fn in_words(full: CanvasFull) -> String {
    let some = |n: u32, one: &str, many: &str| {
        let words = if n == 1 { one } else { many };
        (n > 0).then(|| format!("{n} {words}"))
    };
    let why = [
        some(full.busy, "works", "work"),
        some(full.pinned, "is pinned", "are pinned"),
        some(full.looked_at, "is open", "are open"),
    ];
    let why: Vec<_> = why.into_iter().flatten().collect();
    let ways = if full.pinned > 0 { "unpin or " } else { "" };
    format!(
        "the canvas is full: {}. Wait, or {ways}close a chat.",
        why.join(", ")
    )
}

fn let_go(app: &App, chats: Vec<NodeId>) -> Result<(), RpcError> {
    chats
        .into_iter()
        .try_for_each(|chat| patch(app, chat, true).map(drop))
}

pub(crate) fn with_room<T>(
    app: &Arc<App>,
    project: ProjectId,
    middle: impl FnOnce(&T) -> Middle,
    make: impl FnOnce() -> Result<T, RpcError>,
) -> Result<T, RpcError> {
    let _order = app.canvases_stored();
    let leave = who_leaves(app, project, NO_CHAT)?;
    let made = make()?;
    let_go(app, leave)?;
    settle(app, project, middle(&made))?;
    Ok(made)
}

pub(crate) fn open_session(
    app: &Arc<App>,
    project: ProjectId,
    session: &str,
    store: impl FnOnce() -> DbResult<Opened>,
) -> Result<Opened, RpcError> {
    let _order = app.canvases_stored();
    if let Some(known) = app.store.known_session(session).map_err(internal)? {
        return Ok(known);
    }
    let leave = who_leaves(app, project, NO_CHAT)?;
    let opened = store().map_err(internal)?;
    if let Opened::New(chat) = opened {
        let_go(app, leave)?;
        use_in_the_middle(app, project, chat)?;
    }
    Ok(opened)
}

pub(crate) fn set_state(app: &App, chat: NodeId, patch: ChatPatch) -> Result<Node, RpcError> {
    let _order = app.canvases_stored();
    let id = app.store.first_attempt(chat).map_err(internal)?;
    let node = app.store.get_node(id).map_err(internal)?;
    let comes = patch.state == Some(ItemState::Active);
    let is_archived = |n: &Node| n.content.state == ItemState::Archived;
    let changes = |n: &Node| n.is_chat() && !n.content.off_canvas && is_archived(n) == comes;
    if !node.as_ref().is_some_and(changes) {
        return update_chat(app, chat, patch);
    }
    let canvas = app.store.canvas_of(id).map_err(internal)?;
    if !comes {
        let node = update_chat(app, chat, patch)?;
        settle(app, canvas, Middle::Stays)?;
        return Ok(node);
    }
    let leave = who_leaves(app, canvas, id)?;
    let node = update_chat(app, chat, patch)?;
    let_go(app, leave)?;
    use_in_the_middle(app, canvas, id)?;
    Ok(node)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WordsOf {
    User,
    Another,
    Shell,
}

pub(crate) fn turn_starts(app: &App, chat: NodeId, words: WordsOf) -> Result<(), RpcError> {
    let _order = app.canvases_stored();
    let chat = app.store.first_attempt(chat).map_err(internal)?;
    let node = app.store.get_node(chat).map_err(internal)?;
    let is_hidden = app.store.is_hidden(chat).map_err(internal)?;
    let stands_nowhere = |n: &Node| is_hidden || n.content.state == ItemState::Archived;
    let Some(node) = node.filter(|n| !stands_nowhere(n)) else {
        return Ok(());
    };
    let is_users = words == WordsOf::User;
    if !(is_users || node.content.off_canvas) {
        return Ok(());
    }
    let canvas = app.store.canvas_of(chat).map_err(internal)?;
    if node.content.off_canvas {
        match come(app, canvas, chat) {
            Err(e) if words == WordsOf::Shell && e.code == ErrorCode::CanvasFull => return Ok(()),
            came => came?,
        };
    }
    match is_users {
        true => use_in_the_middle(app, canvas, chat)?,
        false => settle(app, canvas, Middle::Stays)?,
    };
    Ok(())
}

fn come(app: &App, canvas: ProjectId, chat: NodeId) -> Result<Node, RpcError> {
    let leave = who_leaves(app, canvas, chat)?;
    let node = patch(app, chat, false)?;
    let_go(app, leave)?;
    Ok(node)
}

fn comes_back(node: &Node) -> bool {
    node.is_chat() && node.content.off_canvas && node.content.state != ItemState::Archived
}

pub(crate) fn may_come(app: &App, node: NodeId) -> Result<bool, RpcError> {
    let _order = app.canvases_stored();
    let chat = app.store.agents_chat(node).map_err(internal)?;
    let node = app.store.get_node(chat).map_err(internal)?;
    if !node.as_ref().is_some_and(comes_back) {
        return Ok(true);
    }
    let canvas = app.store.canvas_of(chat).map_err(internal)?;
    match who_leaves(app, canvas, chat) {
        Err(e) if e.code == ErrorCode::CanvasFull => Ok(false),
        leave => leave.map(|_| true),
    }
}

pub(crate) fn list(app: &App, project: ProjectId) -> Result<CanvasChats, RpcError> {
    let _order = app.canvases_stored();
    read(app, project)
}

fn read(app: &App, project: ProjectId) -> Result<CanvasChats, RpcError> {
    app.store.canvas_chats(project).map_err(internal)
}

pub(crate) fn show(
    app: &Arc<App>,
    project: ProjectId,
    chat: NodeId,
    looks: &mut Looks,
) -> Result<CanvasChats, RpcError> {
    let _order = app.canvases_stored();
    let node = chat_at(app, chat)?;
    let chat = node.id;
    let canvas = app.store.get_project(project).map_err(internal)?;
    if canvas.is_none_or(|p| p.state == ItemState::Archived) {
        return Err(not_found(format!("no canvas {project}")));
    }
    let from = app.store.canvas_of(chat).map_err(internal)?;
    if from == project && !node.content.off_canvas {
        looks.at(app, chat);
        app.inbox_changed.notify_waiters();
        return read(app, project);
    }
    let leave = who_leaves(app, project, chat)?;
    (app.store.use_on_canvas(chat, project)).map_err(internal)?;
    if node.content.off_canvas {
        patch(app, chat, false)?;
    }
    looks.at(app, chat);
    let_go(app, leave)?;
    if from != project {
        settle(app, from, Middle::Stays)?;
    }
    settle(app, project, Middle::Takes(chat))
}

pub(crate) fn set_off(app: &App, chat: NodeId, off: bool) -> Result<Node, RpcError> {
    let _order = app.canvases_stored();
    let chat = app.store.first_attempt(chat).map_err(internal)?;
    let node = app.store.get_node(chat).map_err(internal)?;
    if !off && node.as_ref().is_some_and(comes_back) {
        let canvas = app.store.canvas_of(chat).map_err(internal)?;
        let node = come(app, canvas, chat)?;
        use_in_the_middle(app, canvas, chat)?;
        return Ok(node);
    }
    let node = patch(app, chat, off)?;
    settle_around(app, node.id)?;
    Ok(node)
}

fn patch(app: &App, chat: NodeId, off_canvas: bool) -> Result<Node, RpcError> {
    let patch = ChatPatch {
        title: None,
        tab_named: None,
        description: None,
        by: Author::Owner,
        collection: None,
        state: None,
        off_canvas: Some(off_canvas),
    };
    update_chat(app, chat, patch)
}

pub(crate) fn pin(app: &App, chat: NodeId, pinned: bool) -> Result<CanvasChats, RpcError> {
    let _order = app.canvases_stored();
    let chat = chat_at(app, chat)?.id;
    app.store.pin_on_canvas(chat, pinned).map_err(internal)?;
    announce(app, app.store.canvas_of(chat).map_err(internal)?)
}

fn chat_at(app: &App, id: NodeId) -> Result<Node, RpcError> {
    let id = app.store.first_attempt(id).map_err(internal)?;
    let node = app.store.get_node(id).map_err(internal)?;
    let hidden = app.store.is_hidden(id).map_err(internal)?;
    let node = node.filter(|_| !hidden);
    let node = node.ok_or_else(|| not_found(format!("no chat {id}")))?;
    refuse_agents_chat(&node)?;
    if !node.is_chat() {
        return Err(bad_request(
            "a canvas holds chats: name a chat's first message",
        ));
    }
    if node.content.state == ItemState::Archived {
        return Err(bad_request("this chat is archived: restore it first"));
    }
    Ok(node)
}

fn use_in_the_middle(app: &App, canvas: ProjectId, chat: NodeId) -> Result<CanvasChats, RpcError> {
    app.store.use_on_canvas(chat, canvas).map_err(internal)?;
    settle(app, canvas, Middle::Takes(chat))
}

pub(crate) fn settle_around(app: &App, node: NodeId) -> Result<CanvasChats, RpcError> {
    let chat = app.store.agents_chat(node).map_err(internal)?;
    let canvas = app.store.canvas_of(chat).map_err(internal)?;
    settle(app, canvas, Middle::Stays)
}

pub(crate) fn settle(
    app: &App,
    canvas: ProjectId,
    middle: Middle,
) -> Result<CanvasChats, RpcError> {
    let settled = give_places(app, canvas, middle).and_then(|()| announce(app, canvas));
    settled.inspect_err(|_| app.lose_places())
}

pub(crate) fn settle_with_one_back(
    app: &App,
    canvas: ProjectId,
    back: NodeId,
) -> Result<CanvasChats, RpcError> {
    let on = read(app, canvas)?.chats;
    let others = on.iter().filter(|c| c.chat_id != back).count();
    if others >= most_chats(app)? {
        app.store.give_up_place(back).map_err(internal)?;
    }
    settle(app, canvas, Middle::Stays)
}

pub(crate) fn settle_all_at_start(app: &App) -> Result<(), RpcError> {
    let _order = app.canvases_stored();
    for project in app.store.list_projects().map_err(internal)? {
        let before = read(app, project.id)?;
        give_places(app, project.id, Middle::LastUsedIfNoChatHasAPlace)?;
        if read(app, project.id)? != before {
            app.note(Thing::of(Kind::CanvasChats, project.id), project.id);
        }
    }
    Ok(())
}

fn give_places(app: &App, canvas: ProjectId, middle: Middle) -> Result<(), RpcError> {
    let chats = read(app, canvas)?.chats;
    let Arranged { stand, off } = arrange(&chats, middle, most_chats(app)?);
    (app.store.set_places(canvas, &stand)).map_err(internal)?;
    let_go(app, off)
}

fn announce(app: &App, project: ProjectId) -> Result<CanvasChats, RpcError> {
    let canvas = read(app, project)?;
    let told = canvas.clone();
    app.emit_to_all(Event::CanvasChatsUpdated { canvas: told });
    app.inbox_changed.notify_waiters();
    Ok(canvas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::features::chat::restore_branch;
    use crate::features::clear::clear_window;
    use crate::features::mode;
    use crate::features::wipe::{unwipe, wipe};
    use clerse_protocol::{CanvasChat, ErrorCode, NodeContent, NodeStatus, Role, WipeId};
    use proptest::prelude::*;

    fn canvases() -> (tempfile::TempDir, Arc<App>, [ProjectId; 2]) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let project = |path: &str| store.add_project(path, path).unwrap().id;
        let both = [project("/a"), project("/b")];
        (dir, App::for_test(store), both)
    }

    fn chat(app: &App, project: ProjectId) -> NodeId {
        let (role, status) = (Role::User, NodeStatus::Draft);
        let content = NodeContent::default();
        (app.store.insert_node(project, None, role, status, content))
            .unwrap()
            .id
    }

    fn ids(canvas: &CanvasChats) -> Vec<NodeId> {
        canvas.chats.iter().map(|c| c.chat_id).collect()
    }

    fn look(app: &Arc<App>, project: ProjectId, chat: NodeId) -> Result<CanvasChats, RpcError> {
        show(app, project, chat, &mut Looks::default())
    }

    fn five(dir: &tempfile::TempDir, app: &App, project: ProjectId) -> [NodeId; 5] {
        let chats = [(); 5].map(|()| chat(app, project));
        for (chat, at) in chats.iter().zip(1..) {
            made_at(dir, *chat, at);
        }
        settle_all_at_start(app).unwrap();
        chats
    }

    fn new_chat(app: &Arc<App>, project: ProjectId) -> Result<NodeId, RpcError> {
        with_room(
            app,
            project,
            |new| Middle::Takes(*new),
            || Ok(chat(app, project)),
        )
    }

    fn on(app: &App, project: ProjectId) -> HashSet<NodeId> {
        ids(&list(app, project).unwrap()).into_iter().collect()
    }

    #[test]
    fn a_sixth_chat_sends_away_the_idle_one_used_longest_ago() {
        let (dir, app, [a, _]) = canvases();
        let [one, two, three, four, five] = five(&dir, &app, a);
        let mut looks = Looks::default();
        show(&app, a, one, &mut looks).unwrap();
        pin(&app, two, true).unwrap();
        let slot = app.claim_turn(Some(three), 10).unwrap();
        let six = new_chat(&app, a).unwrap();
        assert_eq!(on(&app, a), [one, two, three, five, six].into());
        let gone = app.store.get_node(four).unwrap().unwrap();
        assert!(gone.content.off_canvas && gone.content.state == ItemState::Active);

        drop(slot);
        let seven = new_chat(&app, a).unwrap();
        assert_eq!(on(&app, a), [one, two, five, six, seven].into());
        assert_eq!(look(&app, a, four).unwrap().chats.len(), 5, "it comes back");
        assert!(on(&app, a).is_superset(&[one, two, four].into()));
    }

    #[test]
    fn a_full_canvas_refuses_with_the_reason_and_changes_nothing() {
        let (dir, app, [a, b]) = canvases();
        let [one, two, three, four, five] = five(&dir, &app, a);
        let mut looks = Looks::default();
        show(&app, a, one, &mut looks).unwrap();
        for chat in [two, three] {
            pin(&app, chat, true).unwrap();
        }
        let _slots = [four, five].map(|chat| app.claim_turn(Some(chat), 10).unwrap());
        let before = list(&app, a).unwrap();
        let other = chat(&app, b);
        let refused = [
            new_chat(&app, a).unwrap_err(),
            look(&app, a, other).unwrap_err(),
        ];
        for e in refused {
            assert_eq!(e.code, ErrorCode::CanvasFull);
            let full = CanvasFull {
                looked_at: 1,
                busy: 2,
                pinned: 2,
            };
            assert_eq!(e.full, Some(full));
            let why = "2 work, 2 are pinned, 1 is open. Wait, or unpin or close a chat.";
            assert_eq!(e.message, format!("the canvas is full: {why}"));
        }
        assert_eq!(list(&app, a).unwrap(), before);
        assert_eq!(on(&app, b), [other].into());

        drop(looks);
        new_chat(&app, a).unwrap();
        assert!(!on(&app, a).contains(&one), "nobody is in it any more");
    }

    #[test]
    fn a_canvas_from_before_the_limit_keeps_its_chats_until_the_next_is_added() {
        let (dir, app, [a, _]) = canvases();
        let old = five(&dir, &app, a);
        most(&app, 3);
        look(&app, a, old[0]).unwrap();
        set_off(&app, old[1], false).unwrap();
        assert_eq!(spots(&app, a, &old), FIVE);
        turn_starts(&app, old[2], WordsOf::User).unwrap();
        settle_all_at_start(&app).unwrap();
        let swapped = [(5, 4), (4, 3), (3, 0), (2, 1), (1, 2)].map(Some);
        assert_eq!(spots(&app, a, &old), swapped);
        new_chat(&app, a).unwrap();
        assert_eq!(on(&app, a).len(), 3);
    }

    #[test]
    fn a_turn_brings_its_chat_back() {
        let (dir, app, [a, _]) = canvases();
        let [one, two, three, four, five] = five(&dir, &app, a);
        turn_starts(&app, one, WordsOf::User).unwrap();
        let six = new_chat(&app, a).unwrap();
        assert_eq!(on(&app, a), [one, three, four, five, six].into());
        let mut events = app.events.subscribe();
        for words in [WordsOf::Another, WordsOf::Shell] {
            turn_starts(&app, one, words).unwrap();
        }
        assert!(events.try_recv().is_err(), "it is there: nothing changes");
        turn_starts(&app, two, WordsOf::User).unwrap();
        assert_eq!(on(&app, a), [one, two, four, five, six].into());

        for chat in on(&app, a) {
            pin(&app, chat, true).unwrap();
        }
        let before = list(&app, a).unwrap();
        turn_starts(&app, three, WordsOf::Shell).unwrap();
        assert_eq!(list(&app, a).unwrap(), before, "a shell moves nobody");
        let refused = turn_starts(&app, three, WordsOf::Another).unwrap_err();
        assert_eq!(refused.code, ErrorCode::CanvasFull);
        let refused = turn_starts(&app, three, WordsOf::User).unwrap_err();
        assert_eq!(refused.code, ErrorCode::CanvasFull);
        assert_eq!(set_off(&app, three, false).unwrap_err().code, refused.code);
    }

    fn state(state: ItemState) -> ChatPatch {
        ChatPatch {
            title: None,
            tab_named: None,
            description: None,
            by: Author::Owner,
            collection: None,
            state: Some(state),
            off_canvas: None,
        }
    }

    #[test]
    fn a_chat_out_of_the_archive_needs_room_or_stays_there() {
        let (dir, app, [a, _]) = canvases();
        let [one, two, ..] = five(&dir, &app, a);
        set_state(&app, one, state(ItemState::Archived)).unwrap();
        let six = new_chat(&app, a).unwrap();
        let back = set_state(&app, one, state(ItemState::Active)).unwrap();
        assert!(!back.content.off_canvas);
        assert!(!on(&app, a).contains(&two));

        set_state(&app, one, state(ItemState::Archived)).unwrap();
        look(&app, a, two).unwrap();
        for chat in on(&app, a) {
            pin(&app, chat, true).unwrap();
        }
        assert!(on(&app, a).contains(&six));
        let before = app.store.get_node(one).unwrap();
        let refused = set_state(&app, one, state(ItemState::Active)).unwrap_err();
        assert_eq!(refused.code, ErrorCode::CanvasFull);
        assert_eq!(refused.full.unwrap().pinned, 5);
        assert_eq!(app.store.get_node(one).unwrap(), before);
    }

    #[test]
    fn a_chat_that_was_just_opened_is_not_the_next_to_leave() {
        let (dir, app, [a, _]) = canvases();
        let old = [(); 3].map(|()| chat(&app, a));
        for chat in &old[..2] {
            set_off(&app, *chat, true).unwrap();
        }
        set_state(&app, old[2], state(ItemState::Archived)).unwrap();
        five(&dir, &app, a);
        for chat in old {
            made_at(&dir, chat, 0);
        }
        set_off(&app, old[0], false).unwrap();
        set_off(&app, old[1], false).unwrap();
        set_state(&app, old[2], state(ItemState::Active)).unwrap();
        let new = new_chat(&app, a).unwrap();
        assert!(on(&app, a).is_superset(&[old[0], old[1], old[2], new].into()));
    }

    #[test]
    fn a_chat_stands_on_one_canvas_and_keeps_its_folder() {
        let (dir, app, [a, b]) = canvases();
        let (one, two) = (chat(&app, a), chat(&app, b));
        made_at(&dir, two, 1);
        assert_eq!(ids(&list(&app, a).unwrap()), [one]);
        let mut events = app.events.subscribe();
        let on_b = look(&app, b, one).unwrap();
        assert_eq!(ids(&on_b), [one, two], "the last used is first");
        assert_eq!((on_b.chats[0].folder_id, on_b.project_id), (a, b));
        assert_eq!(ids(&list(&app, a).unwrap()), [0; 0]);
        let mut told = vec![];
        while let Ok(sent) = events.try_recv() {
            if let Event::CanvasChatsUpdated { canvas } = &sent.1.event {
                told.push((canvas.project_id, ids(canvas)));
            }
        }
        assert_eq!(told, [(a, vec![]), (b, vec![one, two])]);
    }

    #[test]
    fn a_closed_chat_comes_back_where_it_was_with_its_pin() {
        let (_dir, app, [a, b]) = canvases();
        let one = chat(&app, a);
        look(&app, b, one).unwrap();
        assert!(pin(&app, one, true).unwrap().chats[0].pinned);
        set_off(&app, one, true).unwrap();
        assert_eq!(ids(&list(&app, b).unwrap()), [0; 0]);
        set_off(&app, one, false).unwrap();
        assert!(list(&app, b).unwrap().chats[0].pinned);
        set_off(&app, one, true).unwrap();
        assert_eq!(ids(&look(&app, b, one).unwrap()), [one], "shown, it opens");
    }

    #[test]
    fn what_a_clear_cuts_loose_stays_on_the_canvas() {
        let (dir, app, [a, b]) = canvases();
        let one = chat(&app, a);
        let node = |parent, role, branch_head, docked| {
            let content = NodeContent {
                branch_head,
                docked,
                ..Default::default()
            };
            let made = (app.store).insert_node(a, Some(parent), role, NodeStatus::Done, content);
            made.unwrap().id
        };
        let reply = node(one, Role::Assistant, false, false);
        node(reply, Role::User, false, false);
        let branch = node(reply, Role::User, true, false);
        let docked = node(reply, Role::User, true, true);
        made_at(&dir, branch, 1);
        look(&app, b, one).unwrap();
        pin(&app, one, true).unwrap();
        let mut events = app.events.subscribe();
        clear_window(&app, one).unwrap();
        let now = list(&app, b).unwrap();
        assert_eq!(ids(&now), [one, branch]);
        assert_eq!(spots(&app, b, &[one, branch]), [(1, 0), (2, 1)].map(Some));
        assert!(!now.chats[1].pinned);
        assert_eq!(ids(&list(&app, a).unwrap()), [0; 0]);
        let mut told = vec![];
        while let Ok(sent) = events.try_recv() {
            if let Event::CanvasChatsUpdated { canvas } = &sent.1.event {
                told.push(canvas.clone());
            }
        }
        assert_eq!(told, [now]);
        set_off(&app, docked, false).unwrap();
        let opened = ids(&list(&app, b).unwrap());
        assert!(opened.contains(&docked), "{opened:?}");
    }

    fn made_at(dir: &tempfile::TempDir, node: NodeId, at: i64) {
        let db = rusqlite::Connection::open(dir.path().join("a.db")).unwrap();
        for sql in [
            "UPDATE nodes SET created_at = ?2 WHERE id = ?1",
            "UPDATE canvas_chats SET used_at = ?2 WHERE chat_id = ?1",
        ] {
            db.execute(sql, [node, at]).unwrap();
        }
    }

    #[test]
    fn writing_and_showing_are_use_and_a_pin_is_not() {
        let (dir, app, [a, _]) = canvases();
        let all = [chat(&app, a), chat(&app, a), chat(&app, a)];
        let order = || -> Vec<usize> {
            let chats = list(&app, a).unwrap().chats;
            chats
                .iter()
                .map(|c| all.iter().position(|id| *id == c.chat_id).unwrap())
                .collect()
        };
        for (at, id) in all.iter().enumerate() {
            made_at(&dir, *id, 10 + at as i64);
        }
        assert_eq!(order(), [2, 1, 0]);
        let before = list(&app, a).unwrap();
        pin(&app, all[0], true).unwrap();
        assert_eq!(pin(&app, all[0], false).unwrap(), before);
        let (role, done) = (Role::Assistant, NodeStatus::Done);
        let reply = (app.store).insert_node(a, Some(all[0]), role, done, NodeContent::default());
        made_at(&dir, reply.unwrap().id, 20);
        assert_eq!(order(), [0, 2, 1]);
        assert_eq!(list(&app, a).unwrap().chats[0].used_at, 20);
        turn_starts(&app, all[1], WordsOf::User).unwrap();
        assert_eq!(order(), [1, 0, 2]);
        let reply = (app.store).insert_node(a, Some(all[2]), role, done, NodeContent::default());
        made_at(&dir, reply.unwrap().id, i64::MAX);
        assert_eq!(
            order(),
            [1, 0, 2],
            "an answer is no use of a chat with a stamp"
        );
        set_off(&app, all[2], true).unwrap();
        look(&app, a, all[2]).unwrap();
        assert_eq!(order(), [2, 1, 0]);
    }

    #[test]
    fn a_canvas_that_goes_gives_its_chats_back_to_their_folder() {
        let (dir, app, [a, b]) = canvases();
        let one = chat(&app, a);
        show(&app, b, one, &mut Looks::default()).unwrap();
        let db = rusqlite::Connection::open(dir.path().join("a.db")).unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        db.execute("DELETE FROM projects WHERE id = ?1", [b])
            .unwrap();
        assert_eq!(ids(&list(&app, a).unwrap()), [one]);
    }

    #[test]
    fn what_is_no_chat_or_no_canvas_is_refused() {
        let (_dir, app, [a, _]) = canvases();
        let one = chat(&app, a);
        let code = |r: Result<CanvasChats, RpcError>| r.unwrap_err().code;
        assert_eq!(code(look(&app, 99, one)), ErrorCode::NotFound);
        assert_eq!(code(look(&app, a, 99)), ErrorCode::NotFound);
        app.store.soft_delete_node(one).unwrap();
        assert_eq!(code(pin(&app, one, true)), ErrorCode::NotFound);
    }

    const FIVE: [Option<(u8, u8)>; 5] = [
        Some((5, 4)),
        Some((4, 3)),
        Some((3, 2)),
        Some((2, 1)),
        Some((1, 0)),
    ];

    fn spots(app: &App, canvas: ProjectId, chats: &[NodeId]) -> Vec<Option<(u8, u8)>> {
        let on = list(app, canvas).unwrap().chats;
        let spot = |chat: &NodeId| {
            let there = on.iter().find(|c| c.chat_id == *chat)?;
            Some((there.number.unwrap(), there.place.unwrap()))
        };
        chats.iter().map(spot).collect()
    }

    fn most(app: &App, most: u64) {
        let most = serde_json::json!(most);
        (app.store.set_setting("global", "max_canvas_chats", &most)).unwrap();
    }

    fn is_off(app: &App, chat: NodeId) -> bool {
        let node = app.store.get_node(chat).unwrap().unwrap();
        node.content.off_canvas
    }

    fn branch_of(app: &App, project: ProjectId, chat: NodeId) -> NodeId {
        let sent = app.store.get_node(chat).unwrap().unwrap();
        let status = NodeStatus::Done;
        app.store.save_node(&Node { status, ..sent }).unwrap();
        let node = |parent, role, branch_head| {
            let content = NodeContent {
                branch_head,
                ..Default::default()
            };
            let made = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
            made.unwrap().id
        };
        let reply = node(Some(chat), Role::Assistant, false);
        let branch = node(Some(reply), Role::User, true);
        mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
        branch
    }

    #[test]
    fn an_old_canvas_keeps_five() {
        let (dir, app, [a, _]) = canvases();
        let old = [(); 8].map(|()| chat(&app, a));
        for (chat, at) in old.iter().zip(1..) {
            made_at(&dir, *chat, at);
        }
        most(&app, 20);
        pin(&app, old[0], true).unwrap();
        let places = arrange(
            &list(&app, a).unwrap().chats,
            Middle::LastUsedIfNoChatHasAPlace,
            5,
        );
        app.store.set_places(a, &places.stand).unwrap();
        let gone = [old[1], old[2], old[3]];
        assert_eq!(gone.map(|chat| is_off(&app, chat)), [false; 3], "a crash");

        for _ in 0..2 {
            settle_all_at_start(&app).unwrap();
            let kept = [old[7], old[6], old[5], old[4], old[0]];
            let want = [(1, 0), (2, 1), (3, 2), (4, 3), (5, 4)].map(Some);
            assert_eq!(spots(&app, a, &kept), want);
            assert_eq!(gone.map(|chat| is_off(&app, chat)), [true; 3]);
        }
        set_off(&app, old[7], true).unwrap();
        settle_all_at_start(&app).unwrap();
        assert_eq!(spots(&app, a, &[old[6]]), [Some((2, 1))]);
        new_chat(&app, a).unwrap();
        new_chat(&app, a).unwrap();
        assert_eq!(on(&app, a).len(), 5, "a stored 20 counts as five");
    }

    #[tokio::test]
    async fn a_look_wakes_the_inbox_and_nobody_else() {
        let (dir, app, [a, _]) = canvases();
        let chats = five(&dir, &app, a);
        let before = list(&app, a).unwrap();
        let mut events = app.events.subscribe();
        let changed = app.inbox_changed.notified();
        assert_eq!(look(&app, a, chats[0]).unwrap(), before);
        let soon = std::time::Duration::from_secs(5);
        tokio::time::timeout(soon, changed).await.unwrap();
        assert!(events.try_recv().is_err());
        set_off(&app, chats[0], false).unwrap();
        assert_eq!(list(&app, a).unwrap(), before, "it was open already");
    }

    #[test]
    fn what_an_agent_opens_stands_on_a_free_arm() {
        let (dir, app, [a, b]) = canvases();
        let chats = five(&dir, &app, a);
        let opened = |on: ProjectId| {
            let make = || Ok(chat(&app, on));
            with_room(&app, on, |_| Middle::Stays, make).unwrap()
        };
        let new = opened(a);
        let now = [None, FIVE[1], FIVE[2], FIVE[3], FIVE[4]];
        assert_eq!(spots(&app, a, &chats), now);
        assert_eq!(spots(&app, a, &[new]), [FIVE[0]]);
        let alone = opened(b);
        assert_eq!(spots(&app, b, &[alone]), [Some((1, 1))]);
    }

    #[test]
    fn a_chat_changes_canvas() {
        let (_dir, app, [a, b]) = canvases();
        let [one, stays] = [a, a].map(|p| new_chat(&app, p).unwrap());
        let there = new_chat(&app, b).unwrap();
        assert_eq!(spots(&app, a, &[one, stays]), [(1, 1), (2, 0)].map(Some));
        assert_eq!(spots(&app, b, &[there]), [Some((1, 0))]);
        look(&app, b, one).unwrap();
        assert_eq!(spots(&app, a, &[one, stays]), [None, Some((2, 0))]);
        assert_eq!(spots(&app, b, &[there, one]), [(1, 1), (2, 0)].map(Some));
        look(&app, a, there).unwrap();
        assert_eq!(spots(&app, a, &[stays, there]), [(2, 1), (1, 0)].map(Some));
        assert_eq!(spots(&app, b, &[one]), [Some((2, 0))]);
    }

    #[test]
    fn an_opened_session_takes_the_middle() {
        let (dir, app, [a, _]) = canvases();
        let chats = five(&dir, &app, a);
        let mut new = 0;
        let store = || {
            new = chat(&app, a);
            made_at(&dir, new, 1);
            Ok(Opened::New(new))
        };
        open_session(&app, a, "s", store).unwrap();
        assert_eq!(spots(&app, a, &[new]), [Some((5, 0))]);
        let now = [None, FIVE[1], FIVE[2], FIVE[3], Some((1, 4))];
        assert_eq!(spots(&app, a, &chats), now);
        assert_eq!(ids(&list(&app, a).unwrap())[0], new, "it was used now");
    }

    #[test]
    fn a_send_in_an_archived_chat_moves_nobody() {
        let (dir, app, [a, _]) = canvases();
        let [archived, closed] = [(); 2].map(|()| chat(&app, a));
        set_off(&app, closed, true).unwrap();
        for chat in [archived, closed] {
            set_state(&app, chat, state(ItemState::Archived)).unwrap();
        }
        let chats = five(&dir, &app, a);
        for chat in chats {
            pin(&app, chat, true).unwrap();
        }
        let before = list(&app, a).unwrap();
        let mut events = app.events.subscribe();
        for chat in [archived, closed] {
            assert!(may_come(&app, chat).unwrap());
            for words in [WordsOf::User, WordsOf::Another, WordsOf::Shell] {
                turn_starts(&app, chat, words).unwrap();
            }
        }
        assert!(events.try_recv().is_err());
        assert_eq!(list(&app, a).unwrap(), before);
        set_off(&app, closed, false).unwrap();
        assert_eq!(list(&app, a).unwrap(), before);
    }

    #[test]
    fn a_branch_cut_loose_on_a_full_canvas_goes_off_it_and_its_reply_goes_on() {
        let (dir, app, [a, _]) = canvases();
        let chats = five(&dir, &app, a);
        let branch = branch_of(&app, a, chats[1]);
        let slot = app.claim_turn(Some(branch), 10).unwrap();
        clear_window(&app, chats[1]).unwrap();
        assert_eq!(spots(&app, a, &chats), FIVE);
        assert!(is_off(&app, branch));
        assert!(app.is_window_busy(branch).unwrap());
        drop(slot);

        let branch = branch_of(&app, a, chats[2]);
        set_off(&app, chats[0], true).unwrap();
        clear_window(&app, chats[2]).unwrap();
        assert_eq!(spots(&app, a, &[branch]), [FIVE[0]]);
        assert_eq!(spots(&app, a, &chats[1..]), FIVE[1..]);
    }

    #[test]
    fn a_wipe_and_its_undo_keep_number_and_place() {
        let (dir, app, [a, _]) = canvases();
        let mut chats = five(&dir, &app, a);
        let (wiped, branch) = (chats[1], branch_of(&app, a, chats[1]));
        let told = wipe(&app, wiped, true).unwrap();
        chats[1] = told.heir_id;
        assert_eq!(spots(&app, a, &chats), FIVE);
        assert!(is_off(&app, branch));
        unwipe(&app, told.wipe_id).unwrap();
        chats[1] = wiped;
        assert_eq!(spots(&app, a, &chats), FIVE);
        assert_eq!(ids(&list(&app, a).unwrap()).len(), 5);

        let told = wipe(&app, wiped, true).unwrap();
        set_off(&app, told.heir_id, true).unwrap();
        let took = new_chat(&app, a).unwrap();
        unwipe(&app, told.wipe_id).unwrap();
        assert!(is_off(&app, wiped), "its window was closed since");
        assert_eq!(spots(&app, a, &[took, wiped]), [Some((4, 0)), None]);
    }

    #[test]
    fn a_chat_wiped_with_its_window_keeps_its_place_until_another_takes_it() {
        let (dir, app, [a, _]) = canvases();
        let chats = five(&dir, &app, a);
        let closes = |chat| wipe(&app, chat, false).unwrap().wipe_id;
        let without = |gone: &[usize]| {
            let mut left = FIVE;
            gone.iter().for_each(|at| left[*at] = None);
            left
        };
        let told = closes(chats[4]);
        assert_eq!(spots(&app, a, &chats), without(&[4]), "the middle is empty");
        unwipe(&app, told).unwrap();
        assert_eq!(spots(&app, a, &chats), FIVE);

        let told = closes(chats[1]);
        let took = new_chat(&app, a).unwrap();
        assert_eq!(
            spots(&app, a, &[took, chats[4]]),
            [(4, 0), (1, 3)].map(Some)
        );
        set_off(&app, chats[0], true).unwrap();
        unwipe(&app, told).unwrap();
        assert_eq!(
            spots(&app, a, &[chats[1], took]),
            [(5, 4), (4, 0)].map(Some)
        );
    }

    #[test]
    fn a_place_that_is_still_free_does_not_count_on_a_canvas_that_holds_fewer_now() {
        let (dir, app, [a, _]) = canvases();
        let chats = five(&dir, &app, a);
        let told = wipe(&app, chats[1], false).unwrap();
        most(&app, 4);
        unwipe(&app, told.wipe_id).unwrap();
        assert!(is_off(&app, chats[1]));
        assert_eq!(
            spots(&app, a, &chats),
            [FIVE[0], None, FIVE[2], FIVE[3], FIVE[4]]
        );
        most(&app, 5);
        look(&app, a, chats[1]).unwrap();
        assert_eq!(spots(&app, a, &[chats[1]]), [Some((4, 0))]);
    }

    #[test]
    fn a_send_that_a_wipe_overtook_does_not_stop_the_undo() {
        let (_dir, app, [a, _]) = canvases();
        let wiped = new_chat(&app, a).unwrap();
        let told = wipe(&app, wiped, true).unwrap();
        let before = list(&app, a).unwrap();
        for words in [WordsOf::User, WordsOf::Another, WordsOf::Shell] {
            turn_starts(&app, wiped, words).unwrap();
        }
        assert_eq!(list(&app, a).unwrap(), before);
        unwipe(&app, told.wipe_id).unwrap();
        assert_eq!(spots(&app, a, &[wiped]), [Some((1, 0))]);
    }

    #[test]
    fn an_undo_of_a_wipe_frees_the_place_of_a_branch() {
        let (_dir, app, [a, _]) = canvases();
        let wiped = new_chat(&app, a).unwrap();
        let branch = branch_of(&app, a, wiped);
        let told = wipe(&app, wiped, true).unwrap();
        let both = [told.heir_id, branch];
        assert_eq!(spots(&app, a, &both), [(1, 0), (2, 1)].map(Some));
        unwipe(&app, told.wipe_id).unwrap();
        assert_eq!(spots(&app, a, &[wiped, branch]), [Some((1, 0)), None]);
        let next = new_chat(&app, a).unwrap();
        assert_eq!(spots(&app, a, &[next, wiped]), [(2, 0), (1, 1)].map(Some));
    }

    #[tokio::test]
    async fn an_undone_delete_takes_a_free_arm_or_comes_back_off_the_canvas() {
        let (dir, app, [a, _]) = canvases();
        let chats = five(&dir, &app, a);
        app.store.soft_delete_node(chats[4]).unwrap();
        set_off(&app, chats[0], true).unwrap();
        let back = restore_branch(&app, chats[4]).await.unwrap();
        assert_eq!((back.len(), back[0].content.off_canvas), (1, false));
        assert_eq!(spots(&app, a, &[chats[4]]), [Some((1, 4))]);

        app.store.soft_delete_node(chats[1]).unwrap();
        for _ in 0..2 {
            new_chat(&app, a).unwrap();
        }
        let before = list(&app, a).unwrap();
        let back = restore_branch(&app, chats[1]).await.unwrap();
        assert!(back[0].content.off_canvas, "the answer says it too");
        assert!(is_off(&app, chats[1]));
        assert_eq!(list(&app, a).unwrap(), before);
    }

    #[derive(Debug, Clone, Copy)]
    enum Step {
        New,
        NewByAgent,
        Show,
        SetOff(bool),
        State(ItemState),
        Turn(WordsOf),
        Pin(bool),
        ClearWithBranch,
        Wipe { keep_window: bool },
        Unwipe,
        Most(u64),
        Restart,
    }

    fn step() -> impl Strategy<Value = Step> {
        let words = prop_oneof![
            Just(WordsOf::User),
            Just(WordsOf::Another),
            Just(WordsOf::Shell)
        ];
        prop_oneof![
            3 => Just(Step::New),
            1 => Just(Step::NewByAgent),
            2 => Just(Step::Show),
            2 => any::<bool>().prop_map(Step::SetOff),
            1 => Just(Step::State(ItemState::Archived)),
            1 => Just(Step::State(ItemState::Active)),
            3 => words.prop_map(Step::Turn),
            1 => any::<bool>().prop_map(Step::Pin),
            2 => Just(Step::ClearWithBranch),
            2 => any::<bool>().prop_map(|keep_window| Step::Wipe { keep_window }),
            1 => Just(Step::Unwipe),
            1 => (1..=5u64).prop_map(Step::Most),
            1 => Just(Step::Restart),
        ]
    }

    struct Walk {
        app: Arc<App>,
        chats: Vec<NodeId>,
        wipes: Vec<WipeId>,
    }

    impl Walk {
        fn take(&mut self, step: Step, canvas: ProjectId, at: usize) -> Result<(), RpcError> {
            let app = &self.app;
            let chat_at = self.chats.get(at % self.chats.len().max(1)).copied();
            match (step, chat_at) {
                (Step::New, _) => self.chats.push(new_chat(app, canvas)?),
                (Step::NewByAgent, _) => {
                    let make = || Ok(chat(app, canvas));
                    let new = with_room(app, canvas, |_| Middle::Stays, make)?;
                    self.chats.push(new);
                }
                (Step::Unwipe, _) => {
                    if let Some(wipe) = self.wipes.pop() {
                        unwipe(app, wipe)?;
                    }
                }
                (Step::Most(n), _) => most(app, n),
                (Step::Restart, _) => settle_all_at_start(app)?,
                (_, None) => {}
                (Step::Show, Some(chat)) => drop(look(app, canvas, chat)?),
                (Step::SetOff(off), Some(chat)) => drop(set_off(app, chat, off)?),
                (Step::State(now), Some(chat)) => drop(set_state(app, chat, state(now))?),
                (Step::Turn(words), Some(chat)) => turn_starts(app, chat, words)?,
                (Step::Pin(pinned), Some(chat)) => drop(pin(app, chat, pinned)?),
                (Step::ClearWithBranch, Some(chat)) => {
                    let node = app.store.get_node(chat).unwrap();
                    if let Some(node) = node
                        && !app.store.is_hidden(chat).unwrap()
                    {
                        let branch = branch_of(app, node.project_id, chat);
                        clear_window(app, chat)?;
                        self.chats.push(branch);
                    }
                }
                (Step::Wipe { keep_window }, Some(chat)) => {
                    let wiped = wipe(app, chat, keep_window)?;
                    self.wipes.push(wiped.wipe_id);
                    self.chats.push(wiped.heir_id);
                }
            }
            Ok(())
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]
        #[test]
        fn whoever_stands_on_a_canvas_and_nobody_else_has_a_number_and_a_place(
            steps in prop::collection::vec((step(), any::<bool>(), 0..64usize), 1..30),
        ) {
            let (dir, app, canvases) = canvases();
            let db = rusqlite::Connection::open(dir.path().join("a.db")).unwrap();
            let mut walk = Walk { app, chats: vec![], wipes: vec![] };
            for (step, second, at) in steps {
                let done = walk.take(step, canvases[usize::from(second)], at);
                let refused = done.err();
                let may = [ErrorCode::CanvasFull, ErrorCode::BadRequest, ErrorCode::NotFound];
                prop_assert!(
                    refused.as_ref().is_none_or(|e| may.contains(&e.code)),
                    "{:?}: {:?}", step, refused
                );
                let mut stand = HashSet::new();
                for canvas in canvases {
                    let on = list(&walk.app, canvas).unwrap().chats;
                    for of in [|c: &CanvasChat| c.number, |c: &CanvasChat| c.place] {
                        let given: HashSet<_> = on.iter().filter_map(of).collect();
                        prop_assert_eq!(given.len(), on.len(), "{:?}: {:?}", step, on);
                    }
                    stand.extend(on.iter().map(|c| c.chat_id));
                }
                let placed = "SELECT chat_id FROM canvas_chats WHERE place IS NOT NULL";
                let mut placed = db.prepare(placed).unwrap();
                let placed = placed.query_map([], |r| r.get(0)).unwrap();
                let mut placed: HashSet<NodeId> = placed.map(Result::unwrap).collect();
                placed.retain(|chat| !walk.app.store.waits_without_window(*chat).unwrap());
                prop_assert_eq!(placed, stand, "{:?}", step);
            }
        }
    }
}
