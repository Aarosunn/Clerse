use crate::App;
use crate::errors::{bad_request, internal, not_found};
use crate::features::agents::refuse_agents_chat;
use crate::features::canvas::{OnCanvas, Room, make_room};
use crate::features::chat::{ChatPatch, update_chat};
use clerse_protocol::{
    Author, CanvasChats, CanvasFull, ErrorCode, Event, ItemState, Node, NodeId, ProjectId, RpcError,
};
use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};

pub(crate) const MAX_CHATS: RangeInclusive<u64> = 1..=20;
const DEFAULT_MAX_CHATS: u64 = 5;

#[derive(Default)]
pub(crate) struct LookedAt(Mutex<Vec<Weak<AtomicI64>>>);

#[derive(Default)]
pub(crate) struct Looks(Option<Arc<AtomicI64>>);

impl LookedAt {
    fn look(&self, looks: &mut Looks, chat: NodeId) {
        let own = looks.0.get_or_insert_with(|| {
            let own = Arc::new(AtomicI64::new(chat));
            crate::in_time::lock(&self.0).push(Arc::downgrade(&own));
            own
        });
        own.store(chat, Relaxed);
    }

    fn chats(&self) -> HashSet<NodeId> {
        let mut all = crate::in_time::lock(&self.0);
        all.retain(|one| one.strong_count() > 0);
        let one = |one: &Weak<AtomicI64>| Some(one.upgrade()?.load(Relaxed));
        all.iter().filter_map(one).collect()
    }
}

fn working_chats(app: &App) -> Result<HashSet<NodeId>, RpcError> {
    let chat = |node| app.store.agents_chat(node).map_err(internal);
    app.working_nodes().into_iter().map(chat).collect()
}

fn who_leaves(app: &App, canvas: ProjectId, comes: NodeId) -> Result<Vec<NodeId>, RpcError> {
    let most: Option<u64> = app.store.global("max_canvas_chats").map_err(internal)?;
    let most = most.unwrap_or(DEFAULT_MAX_CHATS).max(*MAX_CHATS.start()) as usize;
    let (looked_at, working) = (app.looked_at.chats(), working_chats(app)?);
    let chats = list(app, canvas)?.chats.into_iter().map(|c| OnCanvas {
        chat: c.chat_id,
        used_at: c.used_at,
        pinned: c.pinned,
        busy: working.contains(&c.chat_id),
        looked_at: looked_at.contains(&c.chat_id),
    });
    match make_room(&chats.collect::<Vec<_>>(), comes, most) {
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

fn let_go(app: &Arc<App>, chats: Vec<NodeId>) -> Result<(), RpcError> {
    chats
        .into_iter()
        .try_for_each(|chat| patch(app, chat, true).map(drop))
}

pub(crate) fn with_room<T>(
    app: &Arc<App>,
    project: ProjectId,
    make: impl FnOnce() -> Result<T, RpcError>,
) -> Result<T, RpcError> {
    let _order = app.canvases_stored();
    const NOT_THERE_YET: NodeId = 0;
    let leave = who_leaves(app, project, NOT_THERE_YET)?;
    let made = make()?;
    let_go(app, leave)?;
    announce(app, project)?;
    Ok(made)
}

pub(crate) fn restore(
    app: &Arc<App>,
    chat: NodeId,
    mut patch: ChatPatch,
) -> Result<Node, RpcError> {
    let _order = app.canvases_stored();
    let id = app.store.first_attempt(chat).map_err(internal)?;
    let node = app.store.get_node(id).map_err(internal)?;
    let comes = |n: &Node| n.content.state == ItemState::Archived && !n.content.off_canvas;
    if !node.as_ref().is_some_and(comes) {
        return update_chat(app, chat, patch);
    }
    let canvas = app.store.canvas_of(id).map_err(internal)?;
    let leave = match who_leaves(app, canvas, id) {
        Err(e) if e.code == ErrorCode::CanvasFull => {
            patch.off_canvas = Some(true);
            vec![]
        }
        leave => leave?,
    };
    let node = update_chat(app, chat, patch)?;
    let_go(app, leave)?;
    announce(app, canvas)?;
    Ok(node)
}

pub(crate) fn undelete<T>(
    app: &Arc<App>,
    node: NodeId,
    bring_back: impl FnOnce() -> Result<T, RpcError>,
) -> Result<T, RpcError> {
    let _order = app.canvases_stored();
    let chat = app.store.first_attempt(node).map_err(internal)?;
    let stands =
        |n: Node| n.is_chat() && n.content.state != ItemState::Archived && !n.content.off_canvas;
    if !(app.store.get_node(chat).map_err(internal)?).is_some_and(stands) {
        return bring_back();
    }
    let canvas = app.store.canvas_of(chat).map_err(internal)?;
    let leave = match who_leaves(app, canvas, chat) {
        Err(e) if e.code == ErrorCode::CanvasFull => None,
        leave => Some(leave?),
    };
    let back = bring_back()?;
    match leave {
        Some(leave) => let_go(app, leave)?,
        None => drop(patch(app, chat, true)?),
    }
    announce(app, canvas)?;
    Ok(back)
}

pub(crate) fn turn_starts(app: &Arc<App>, chat: NodeId, by_shell: bool) -> Result<(), RpcError> {
    let _order = app.canvases_stored();
    let chat = app.store.first_attempt(chat).map_err(internal)?;
    let node = app.store.get_node(chat).map_err(internal)?;
    if !node.is_some_and(|n| n.content.off_canvas) {
        return Ok(());
    }
    let canvas = app.store.canvas_of(chat).map_err(internal)?;
    match come(app, canvas, chat) {
        Err(e) if by_shell && e.code == ErrorCode::CanvasFull => return Ok(()),
        came => came?,
    };
    announce(app, canvas)?;
    Ok(())
}

fn come(app: &Arc<App>, canvas: ProjectId, chat: NodeId) -> Result<Node, RpcError> {
    let leave = who_leaves(app, canvas, chat)?;
    let node = patch(app, chat, false)?;
    let_go(app, leave)?;
    Ok(node)
}

pub(crate) fn list(app: &App, project: ProjectId) -> Result<CanvasChats, RpcError> {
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
    let leave = who_leaves(app, project, chat)?;
    (app.store.use_on_canvas(chat, project)).map_err(internal)?;
    if node.content.off_canvas {
        patch(app, chat, false)?;
    }
    app.looked_at.look(looks, chat);
    let_go(app, leave)?;
    if from != project {
        announce(app, from)?;
    }
    announce(app, project)
}

pub(crate) fn set_off(app: &Arc<App>, chat: NodeId, off: bool) -> Result<Node, RpcError> {
    let _order = app.canvases_stored();
    let chat = app.store.first_attempt(chat).map_err(internal)?;
    let node = app.store.get_node(chat).map_err(internal)?;
    let comes = !off && node.is_some_and(|n| n.is_chat() && n.content.off_canvas);
    let node = match comes {
        true => come(app, app.store.canvas_of(chat).map_err(internal)?, chat)?,
        false => patch(app, chat, off)?,
    };
    announce(app, app.store.canvas_of(node.id).map_err(internal)?)?;
    Ok(node)
}

fn patch(app: &Arc<App>, chat: NodeId, off_canvas: bool) -> Result<Node, RpcError> {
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

pub(crate) fn announce_around(app: &App, node: NodeId) -> Result<(), RpcError> {
    let chat = app.store.agents_chat(node).map_err(internal)?;
    announce(app, app.store.canvas_of(chat).map_err(internal)?)?;
    Ok(())
}

fn announce(app: &App, project: ProjectId) -> Result<CanvasChats, RpcError> {
    let canvas = list(app, project)?;
    let told = canvas.clone();
    app.emit_to_all(Event::CanvasChatsUpdated { canvas: told });
    Ok(canvas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::features::chat::restore_branch;
    use clerse_protocol::{ErrorCode, NodeContent, NodeStatus, Role};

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
        chats
    }

    fn new_chat(app: &Arc<App>, project: ProjectId) -> Result<NodeId, RpcError> {
        with_room(app, project, || Ok(chat(app, project)))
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
        let (_dir, app, [a, _]) = canvases();
        let old: Vec<_> = (0..8).map(|_| chat(&app, a)).collect();
        look(&app, a, old[0]).unwrap();
        set_off(&app, old[1], false).unwrap();
        turn_starts(&app, old[2], false).unwrap();
        assert_eq!(on(&app, a).len(), 8);
        app.store
            .set_setting("global", "max_canvas_chats", &serde_json::json!(7))
            .unwrap();
        new_chat(&app, a).unwrap();
        assert_eq!(on(&app, a).len(), 7);
    }

    #[test]
    fn a_turn_brings_its_chat_back() {
        let (dir, app, [a, _]) = canvases();
        let [one, two, three, four, five] = five(&dir, &app, a);
        made_at(&dir, one, 10);
        let six = new_chat(&app, a).unwrap();
        assert_eq!(on(&app, a), [one, three, four, five, six].into());
        let mut events = app.events.subscribe();
        turn_starts(&app, one, false).unwrap();
        assert!(events.try_recv().is_err(), "it is there: nothing changes");
        turn_starts(&app, two, false).unwrap();
        assert_eq!(on(&app, a), [one, two, four, five, six].into());

        for chat in on(&app, a) {
            pin(&app, chat, true).unwrap();
        }
        let before = list(&app, a).unwrap();
        turn_starts(&app, three, true).unwrap();
        assert_eq!(list(&app, a).unwrap(), before, "a shell moves nobody");
        let refused = turn_starts(&app, three, false).unwrap_err();
        assert_eq!(refused.code, ErrorCode::CanvasFull);
        assert_eq!(set_off(&app, three, false).unwrap_err().code, refused.code);
    }

    #[test]
    fn a_chat_out_of_the_archive_comes_back_closed_when_none_can_leave() {
        let (dir, app, [a, _]) = canvases();
        let [one, two, ..] = five(&dir, &app, a);
        let state = |state| ChatPatch {
            title: None,
            tab_named: None,
            description: None,
            by: Author::Owner,
            collection: None,
            state: Some(state),
            off_canvas: None,
        };
        update_chat(&app, one, state(ItemState::Archived)).unwrap();
        let six = new_chat(&app, a).unwrap();
        assert!(
            !restore(&app, one, state(ItemState::Active))
                .unwrap()
                .content
                .off_canvas
        );
        assert!(!on(&app, a).contains(&two));

        update_chat(&app, one, state(ItemState::Archived)).unwrap();
        look(&app, a, two).unwrap();
        for chat in on(&app, a) {
            pin(&app, chat, true).unwrap();
        }
        assert!(on(&app, a).contains(&six));
        assert!(
            restore(&app, one, state(ItemState::Active))
                .unwrap()
                .content
                .off_canvas
        );
    }

    #[tokio::test]
    async fn a_deleted_chat_comes_back_with_room_made_or_closed_when_none_can_leave() {
        let (dir, app, [a, _]) = canvases();
        let [one, two, ..] = five(&dir, &app, a);
        let is_off = |id| app.store.get_node(id).unwrap().unwrap().content.off_canvas;
        app.store.soft_delete_node(one).unwrap();
        let six = new_chat(&app, a).unwrap();
        restore_branch(&app, one).await.unwrap();
        assert!(!is_off(one) && is_off(two));
        assert!(on(&app, a).is_superset(&[one, six].into()));

        app.store.soft_delete_node(one).unwrap();
        look(&app, a, two).unwrap();
        for chat in on(&app, a) {
            pin(&app, chat, true).unwrap();
        }
        let full = list(&app, a).unwrap();
        assert_eq!(restore_branch(&app, one).await.unwrap().len(), 1);
        assert!(is_off(one));
        assert_eq!(list(&app, a).unwrap(), full);
    }

    #[test]
    fn a_chat_stands_on_one_canvas_and_keeps_its_folder() {
        let (_dir, app, [a, b]) = canvases();
        let (one, two) = (chat(&app, a), chat(&app, b));
        assert_eq!(ids(&list(&app, a).unwrap()), [one]);
        let mut events = app.events.subscribe();
        let on_b = look(&app, b, one).unwrap();
        assert_eq!(ids(&on_b), [one, two], "the last used is first");
        assert_eq!((on_b.chats[0].folder_id, on_b.project_id), (a, b));
        assert_eq!(ids(&list(&app, a).unwrap()), [0; 0]);
        let mut told = vec![];
        while let Ok(sent) = events.try_recv() {
            if let Event::CanvasChatsUpdated { canvas } = &*sent.1 {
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
        let (_dir, app, [a, b]) = canvases();
        let one = chat(&app, a);
        let node = |parent, role, branch_head| {
            let content = NodeContent {
                branch_head,
                ..Default::default()
            };
            let made = (app.store).insert_node(a, Some(parent), role, NodeStatus::Done, content);
            made.unwrap().id
        };
        let reply = node(one, Role::Assistant, false);
        node(reply, Role::User, false);
        let branch = node(reply, Role::User, true);
        look(&app, b, one).unwrap();
        pin(&app, one, true).unwrap();
        let mut events = app.events.subscribe();
        crate::features::clear::clear_window(&app, one).unwrap();
        let now = list(&app, b).unwrap();
        assert_eq!(ids(&now), [one, branch]);
        assert!(!now.chats[1].pinned);
        assert_eq!(ids(&list(&app, a).unwrap()), [0; 0]);
        let mut told = vec![];
        while let Ok(sent) = events.try_recv() {
            if let Event::CanvasChatsUpdated { canvas } = &*sent.1 {
                told.push(canvas.clone());
            }
        }
        assert_eq!(told, [now]);
    }

    fn made_at(dir: &tempfile::TempDir, node: NodeId, at: i64) {
        let db = rusqlite::Connection::open(dir.path().join("a.db")).unwrap();
        let sql = "UPDATE nodes SET created_at = ?2 WHERE id = ?1";
        db.execute(sql, [node, at]).unwrap();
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
        pin(&app, all[0], true).unwrap();
        pin(&app, all[0], false).unwrap();
        assert_eq!(order(), [2, 1, 0]);
        let (role, done) = (Role::Assistant, NodeStatus::Done);
        let reply = (app.store).insert_node(a, Some(all[0]), role, done, NodeContent::default());
        made_at(&dir, reply.unwrap().id, 20);
        assert_eq!(order(), [0, 2, 1]);
        look(&app, a, all[1]).unwrap();
        assert_eq!(order(), [1, 0, 2]);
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
}
