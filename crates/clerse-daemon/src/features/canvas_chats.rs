use crate::App;
use crate::errors::{bad_request, internal, not_found};
use crate::features::agents::refuse_agents_chat;
use crate::features::chat::{ChatPatch, update_chat};
use clerse_protocol::{Author, CanvasChats, Event, ItemState, Node, NodeId, ProjectId, RpcError};
use std::sync::Arc;

pub(crate) fn list(app: &App, project: ProjectId) -> Result<CanvasChats, RpcError> {
    app.store.canvas_chats(project).map_err(internal)
}

pub(crate) fn show(
    app: &Arc<App>,
    project: ProjectId,
    chat: NodeId,
) -> Result<CanvasChats, RpcError> {
    let _order = app.canvases_stored();
    let node = chat_at(app, chat)?;
    let chat = node.id;
    let canvas = app.store.get_project(project).map_err(internal)?;
    if canvas.is_none_or(|p| p.state == ItemState::Archived) {
        return Err(not_found(format!("no canvas {project}")));
    }
    let from = app.store.canvas_of(chat).map_err(internal)?;
    (app.store.use_on_canvas(chat, project)).map_err(internal)?;
    if node.content.off_canvas {
        patch(app, chat, false)?;
    }
    if from != project {
        announce(app, from)?;
    }
    announce(app, project)
}

pub(crate) fn set_off(app: &Arc<App>, chat: NodeId, off: bool) -> Result<Node, RpcError> {
    let _order = app.canvases_stored();
    let node = patch(app, chat, off)?;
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

    #[test]
    fn a_chat_stands_on_one_canvas_and_keeps_its_folder() {
        let (_dir, app, [a, b]) = canvases();
        let (one, two) = (chat(&app, a), chat(&app, b));
        assert_eq!(ids(&list(&app, a).unwrap()), [one]);
        let mut events = app.events.subscribe();
        let on_b = show(&app, b, one).unwrap();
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
        show(&app, b, one).unwrap();
        assert!(pin(&app, one, true).unwrap().chats[0].pinned);
        set_off(&app, one, true).unwrap();
        assert_eq!(ids(&list(&app, b).unwrap()), [0; 0]);
        set_off(&app, one, false).unwrap();
        assert!(list(&app, b).unwrap().chats[0].pinned);
        set_off(&app, one, true).unwrap();
        assert_eq!(ids(&show(&app, b, one).unwrap()), [one], "shown, it opens");
    }

    #[test]
    fn what_a_clear_cuts_loose_stays_on_the_canvas() {
        let (_dir, app, [a, b]) = canvases();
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
        show(&app, b, one).unwrap();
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
        set_off(&app, docked, false).unwrap();
        let opened = ids(&list(&app, b).unwrap());
        assert!(opened.contains(&docked), "{opened:?}");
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
        let before = list(&app, a).unwrap();
        pin(&app, all[0], true).unwrap();
        assert_eq!(pin(&app, all[0], false).unwrap(), before);
        let (role, done) = (Role::Assistant, NodeStatus::Done);
        let reply = (app.store).insert_node(a, Some(all[0]), role, done, NodeContent::default());
        made_at(&dir, reply.unwrap().id, 20);
        assert_eq!(order(), [0, 2, 1]);
        assert_eq!(list(&app, a).unwrap().chats[0].used_at, 20);
        show(&app, a, all[1]).unwrap();
        assert_eq!(order(), [1, 0, 2]);
    }

    #[test]
    fn a_canvas_that_goes_gives_its_chats_back_to_their_folder() {
        let (dir, app, [a, b]) = canvases();
        let one = chat(&app, a);
        show(&app, b, one).unwrap();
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
        assert_eq!(code(show(&app, 99, one)), ErrorCode::NotFound);
        assert_eq!(code(show(&app, a, 99)), ErrorCode::NotFound);
        app.store.soft_delete_node(one).unwrap();
        assert_eq!(code(pin(&app, one, true)), ErrorCode::NotFound);
    }
}
