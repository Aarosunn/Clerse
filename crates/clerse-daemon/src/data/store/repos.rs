use super::erased_plans::ROOT_BRANCHES;
use super::{DbResult, NODE_SELECT, Store, canvas_chats, chat_of, done_on, node_from_row};
use clerse_protocol::{NodeContent, NodeId, Project, ProjectId};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FirstRepos {
    These(Vec<String>),
    LastUsed,
}

impl Store {
    pub(crate) fn add_repo(&self, node: NodeId, path: &str) -> DbResult<bool> {
        self.in_one(|db| {
            done_on(db, &["repo.add"], &[])?;
            add_on(db, chat_of(db, node)?, path)
        })
    }

    pub(crate) fn remove_repo(&self, node: NodeId, path: &str) -> DbResult<bool> {
        self.in_one(|db| {
            let chat = chat_of(db, node)?;
            let sql = "DELETE FROM chat_repos WHERE chat_id = ?1 AND path = ?2";
            done_on(db, &["repo.remove"], &[])?;
            Ok(db.execute(sql, params![chat, path])? > 0)
        })
    }

    pub(crate) fn repos(&self, node: NodeId) -> DbResult<(NodeId, Vec<String>)> {
        let db = self.db();
        let chat = chat_of(&db, node)?;
        Ok((chat, repos_on(&db, chat)?))
    }

    pub(crate) fn repos_in(&self, project: ProjectId) -> DbResult<Vec<(NodeId, Vec<String>)>> {
        let db = self.db();
        let mut stmt = db.prepare_cached(&format!(
            "WITH {ROOT_BRANCHES}
             SELECT n.id, r.path FROM nodes n LEFT JOIN chat_repos r ON r.chat_id = n.id
             WHERE n.project_id = ?1 AND n.parent_id IS NULL AND n.resend_of IS NULL
               AND n.agent_id IS NULL AND n.deleted_at IS NULL
               AND n.id NOT IN (SELECT id FROM root_branches)
             ORDER BY n.id, r.position"
        ))?;
        let mut rows = stmt.query([project])?;
        let mut chats: Vec<(NodeId, Vec<String>)> = vec![];
        while let Some(row) = rows.next()? {
            let (chat, path): (_, Option<String>) = (row.get(0)?, row.get(1)?);
            match chats.last_mut().filter(|(last, _)| *last == chat) {
                Some((_, paths)) => paths.extend(path),
                None => chats.push((chat, path.into_iter().collect())),
            }
        }
        Ok(chats)
    }
}

fn add_on(db: &Connection, chat: NodeId, path: &str) -> DbResult<bool> {
    let sql = "INSERT INTO chat_repos (chat_id, path, position)
         SELECT ?1, ?2, coalesce(max(position) + 1, 0) FROM chat_repos WHERE chat_id = ?1
         ON CONFLICT (chat_id, path) DO NOTHING";
    Ok(db.execute(sql, params![chat, path])? > 0)
}

fn repos_on(db: &Connection, chat: NodeId) -> DbResult<Vec<String>> {
    db.prepare_cached("SELECT path FROM chat_repos WHERE chat_id = ?1 ORDER BY position")?
        .query_map([chat], |r| r.get(0))?
        .collect()
}

pub(super) fn copy_on(db: &Connection, from: NodeId, to: NodeId) -> DbResult<()> {
    db.execute(
        "INSERT INTO chat_repos (chat_id, path, position)
         SELECT ?2, path, position FROM chat_repos WHERE chat_id = ?1",
        [from, to],
    )?;
    Ok(())
}

pub(super) fn projects_folder_on(
    db: &Connection,
    project: ProjectId,
    chat: NodeId,
) -> DbResult<()> {
    db.execute(
        "INSERT INTO chat_repos (chat_id, path, position)
         SELECT ?2, path, 0 FROM projects WHERE id = ?1 AND path IS NOT home",
        [project, chat],
    )?;
    Ok(())
}

pub(super) fn begin_on(
    db: &Connection,
    project: ProjectId,
    chat: NodeId,
    first: &FirstRepos,
) -> DbResult<()> {
    match first {
        FirstRepos::These(paths) => {
            for path in paths {
                add_on(db, chat, path)?;
            }
            Ok(())
        }
        FirstRepos::LastUsed => match canvas_chats::sent_in_last(db, project)? {
            Some(last) => copy_on(db, last, chat),
            None => projects_folder_on(db, project, chat),
        },
    }
}

pub(super) fn asked_with(db: &Connection, reply: NodeId) -> DbResult<Option<Vec<String>>> {
    let message = format!("{NODE_SELECT} WHERE id = (SELECT parent_id FROM nodes WHERE id = ?1)");
    let message = db.query_row(&message, [reply], node_from_row).optional()?;
    Ok(message.and_then(|message| message.content.repos))
}

pub(crate) fn works_in<'a>(project: &'a Project, repos: Option<&'a [String]>) -> &'a Path {
    let own = match repos {
        Some([first, ..]) => first,
        Some([]) => project.home.as_ref().unwrap_or(&project.path),
        None => &project.path,
    };
    Path::new(own)
}

pub(super) fn sent_with(
    db: &Connection,
    parent: Option<NodeId>,
    message: &NodeContent,
) -> DbResult<Option<Vec<String>>> {
    if let Some(agent) = message.agent_id {
        let starter = "SELECT parent_node_id FROM agents WHERE id = ?1";
        return asked_with(db, db.query_row(starter, [agent], |r| r.get(0))?);
    }
    match parent.filter(|_| message.woken) {
        Some(reply) => asked_with(db, reply),
        None => Ok(message.repos.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Along, Starts, now_ms};
    use super::*;
    use clerse_protocol::{Agent, FIRST_ACCOUNT, NodeStatus, PermissionMode, Writer, WrittenBy};

    fn store() -> (tempfile::TempDir, Store, ProjectId) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("canvas.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        (dir, store, project)
    }

    fn new_chat(s: &Store, project: ProjectId, repos: FirstRepos) -> NodeId {
        let (empty, starts) = (NodeContent::default(), Starts::Chat(repos));
        let chat = s.insert_draft(None, project, None, empty, starts);
        chat.unwrap().id
    }

    fn with(repos: &[&str]) -> FirstRepos {
        FirstRepos::These(repos.iter().map(|path| (*path).to_owned()).collect())
    }

    fn repos(s: &Store, node: NodeId) -> Vec<String> {
        s.repos(node).unwrap().1
    }

    fn send(s: &Store, draft: NodeId) -> NodeId {
        let now = repos(s, draft);
        let sent = |n: &mut clerse_protocol::Node| {
            n.status = NodeStatus::Done;
            n.content.repos = Some(now);
            n.content.permission_mode = Some(PermissionMode::Auto);
        };
        let turn = s.send_draft(draft, sent, NodeContent::default(), Along::default());
        turn.unwrap().unwrap().1.id
    }

    fn goes_on(s: &Store, after: NodeId, message: NodeContent) -> [NodeId; 2] {
        let project = s.get_node(after).unwrap().unwrap().project_id;
        let (empty, along) = (NodeContent::default(), Along::default());
        let turn = s.insert_turn(FIRST_ACCOUNT, project, Some(after), message, empty, along);
        let (message, reply) = turn.unwrap();
        [message.id, reply.id]
    }

    fn sent_with(s: &Store, message: NodeId) -> Option<Vec<String>> {
        s.get_node(message).unwrap().unwrap().content.repos
    }

    #[test]
    fn a_deleted_chat_has_its_repos_again_after_the_undo_and_a_purged_one_leaves_none() {
        let (_dir, s, project) = store();
        let [chat, other] = [&["/a", "/b"][..], &["/c"]].map(|r| new_chat(&s, project, with(r)));
        let before = s.repos_in(project).unwrap();
        assert_eq!(before[0], (chat, vec!["/a".to_owned(), "/b".to_owned()]));
        s.soft_delete_node(chat).unwrap();
        assert_eq!(s.repos_in(project).unwrap(), before[1..]);
        s.restore_node(chat).unwrap();
        assert_eq!(s.repos_in(project).unwrap(), before);
        s.soft_delete_node(chat).unwrap();
        s.purge_deleted(now_ms() + 1).unwrap();
        let left = "SELECT group_concat(chat_id) FROM chat_repos";
        let left: String = s.db().query_row(left, [], |r| r.get(0)).unwrap();
        assert_eq!(left, other.to_string());
    }

    #[test]
    fn a_repo_that_comes_back_is_the_last() {
        let (_dir, s, project) = store();
        let chat = new_chat(&s, project, with(&["/a", "/b", "/c"]));
        assert!(!s.add_repo(chat, "/a").unwrap(), "it is there");
        assert_eq!(repos(&s, chat), ["/a", "/b", "/c"]);
        assert!(s.remove_repo(chat, "/a").unwrap());
        assert!(!s.remove_repo(chat, "/a").unwrap(), "it is gone");
        assert!(s.add_repo(chat, "/a").unwrap());
        assert_eq!(repos(&s, chat), ["/b", "/c", "/a"]);
    }

    #[test]
    fn the_chat_sent_in_last_is_one_that_stands_on_the_canvas() {
        let (_dir, s, project) = store();
        let elsewhere = s.add_project("/q", "q").unwrap().id;
        let like_the_last = || {
            let new = new_chat(&s, project, FirstRepos::LastUsed);
            repos(&s, new)
        };
        assert_eq!(like_the_last(), ["/p"], "nothing was sent here");
        let first = new_chat(&s, project, with(&["/first"]));
        let first_reply = send(&s, first);
        let second = new_chat(&s, project, with(&["/second"]));
        send(&s, second);
        let guest = new_chat(&s, elsewhere, with(&["/guest"]));
        send(&s, guest);
        assert_eq!(like_the_last(), ["/second"], "the guest is elsewhere");
        s.use_on_canvas(guest, project).unwrap();
        assert_eq!(like_the_last(), ["/guest"]);
        let (empty, auto) = (NodeContent::default(), Starts::Branch(PermissionMode::Auto));
        let branch = s.insert_draft(None, project, Some(first_reply), empty, auto);
        send(&s, branch.unwrap().id);
        assert_eq!(like_the_last(), ["/first"], "its branch was sent in");
        let closed = s.patch_node(first, |n| {
            n.content.off_canvas = true;
            Ok::<(), ()>(())
        });
        closed.unwrap().unwrap().unwrap();
        assert_eq!(like_the_last(), ["/guest"], "the first is closed");
    }

    #[test]
    fn what_the_user_did_not_send_makes_no_chat_the_one_sent_in_last() {
        let (_dir, s, project) = store();
        let [other, users] = [&["/other"], &["/users"]].map(|r| new_chat(&s, project, with(r)));
        let old = send(&s, other);
        send(&s, users);
        let like_the_last = || {
            let new = new_chat(&s, project, FirstRepos::LastUsed);
            repos(&s, new)
        };
        let ran = || NodeContent {
            permission_mode: Some(PermissionMode::Auto),
            ..Default::default()
        };
        let by = |writer| {
            let (chat, reply) = (None, None);
            Some(WrittenBy {
                writer,
                chat,
                reply,
            })
        };
        let mut last = old;
        for not_the_users in [
            NodeContent {
                woken: true,
                ..ran()
            },
            NodeContent {
                shell_id: Some(1),
                ..ran()
            },
            NodeContent {
                written_by: by(Writer::Chat),
                ..ran()
            },
            NodeContent {
                written_by: by(Writer::Clerse),
                ..ran()
            },
        ] {
            [_, last] = goes_on(&s, last, not_the_users.clone());
            assert_eq!(like_the_last(), ["/users"], "{not_the_users:?}");
        }
        goes_on(&s, last, ran());
        assert_eq!(like_the_last(), ["/other"], "the user sent there");
    }

    #[test]
    fn a_message_nobody_wrote_was_sent_with_the_repos_of_the_one_before() {
        let (_dir, s, project) = store();
        let chat = new_chat(&s, project, with(&["/a"]));
        let reply = send(&s, chat);
        s.add_repo(chat, "/b").unwrap();
        let (before, now) = (
            Some(vec!["/a".into()]),
            Some(vec!["/a".into(), "/b".into()]),
        );

        let woken = NodeContent {
            woken: true,
            ..Default::default()
        };
        let [woken, _] = goes_on(&s, reply, woken);
        assert_eq!(sent_with(&s, woken), before);
        let written = NodeContent {
            repos: now.clone(),
            ..Default::default()
        };
        let [written, last] = goes_on(&s, reply, written);
        assert_eq!(sent_with(&s, written), now);

        let empty = NodeContent::default;
        let agent = Agent::started(project, reply, "ours", 1);
        let (_, task, _) = s.insert_agent(&agent, empty(), empty()).unwrap();
        assert_eq!(sent_with(&s, task.id), before, "an agent's task");
        let theirs = s.save_agent(&Agent::started(project, reply, "theirs", 1), None);
        let task = NodeContent {
            agent_id: Some(theirs.unwrap().id),
            ..empty()
        };
        let along = Along::default();
        let task = s.insert_turn(FIRST_ACCOUNT, project, None, task, empty(), along);
        assert_eq!(sent_with(&s, task.unwrap().0.id), before, "the CLI's own");

        s.remove_repo(chat, "/a").unwrap();
        let aside = s.insert_aside(project, Some(last), None, "why?").unwrap();
        let asks = NodeContent {
            repos: now.clone(),
            ..empty()
        };
        let (asks, auto) = ((asks, &[][..]), PermissionMode::Auto);
        let branch = s.insert_aside_branch(&aside, last, asks, empty(), "s".into(), auto);
        assert_eq!(sent_with(&s, branch.unwrap().0.id), now, "a side question");
    }
}
