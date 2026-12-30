use super::*;
use crate::state::folder_of;
use clerse_protocol::folder_names;
use std::path::Path;

fn is_sent(n: &Node) -> bool {
    n.role == Role::User && n.status != NodeStatus::Draft
}

pub(super) fn above(ctx: &Ctx, n: &Node) -> Vec<Item> {
    let Some(now) = n.content.repos.as_deref().filter(|_| is_sent(n)) else {
        return vec![];
    };
    let Some(before) = messages_before(ctx.model, n).next() else {
        return vec![];
    };
    if before.content.session_epoch != n.content.session_epoch {
        return vec![];
    }
    changes(before.id, ran_with(ctx.model, before), now)
}

pub(super) fn since_the_last_message(model: &Model, shown: &[&Node]) -> Vec<Item> {
    let Some(last) = shown.iter().rfind(|n| is_sent(n)) else {
        return vec![];
    };
    let Some(repos) = model.repos_of(last.id) else {
        return vec![];
    };
    let now: Vec<String> = repos.iter().map(|r| r.path.clone()).collect();
    changes(last.id, ran_with(model, last), &now)
}

fn messages_before<'a>(model: &'a Model, n: &'a Node) -> impl Iterator<Item = &'a Node> {
    let before = |n: &&'a Node| Some(&model.nodes[model.index_of(n.parent_id?)?]);
    let above = std::iter::successors(Some(n), before).skip(1);
    above.filter(|n| is_sent(n))
}

/// A message typed in the terminal has no list, like one from before chats had repos.
fn ran_with<'a>(model: &'a Model, n: &'a Node) -> &'a [String] {
    let known = std::iter::once(n)
        .chain(messages_before(model, n))
        .find_map(|n| n.content.repos.as_deref());
    known.unwrap_or_else(|| {
        let own = model.current_project().and_then(folder_of);
        own.map_or(&[], std::slice::from_ref)
    })
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct RanIn {
    folders: Vec<String>,
    names: Vec<String>,
}

impl RanIn {
    pub(super) fn these(folders: &[String]) -> Self {
        let paths: Vec<&str> = folders.iter().map(String::as_str).collect();
        Self {
            folders: folders.to_vec(),
            names: folder_names(&paths),
        }
    }

    pub(super) fn of(model: &Model, n: &Node) -> Self {
        let in_chat = model.message(model.in_chat(n.id)).unwrap_or(n);
        Self::these(or_home(model, ran_with(model, in_chat)))
    }

    pub(super) fn follow(&mut self, model: &Model, n: &Node) {
        let Some(repos) = n.content.repos.as_deref().filter(|_| is_sent(n)) else {
            return;
        };
        let folders = or_home(model, repos);
        if folders != self.folders {
            *self = Self::these(folders);
        }
    }

    pub(super) fn folders(&self) -> &[String] {
        &self.folders
    }

    pub(super) fn shown(&self, path: String) -> String {
        let inside = |folder: &String| {
            let folder = folder.trim_end_matches('/');
            let rest = path.strip_prefix(folder)?.strip_prefix('/')?;
            (!folder.is_empty() && !rest.is_empty()).then_some(rest)
        };
        let all = self.folders.iter().map(inside).enumerate();
        let inner = all
            .filter_map(|(i, rest)| Some((i, rest?)))
            .min_by_key(|(_, rest)| rest.len());
        match inner {
            None => path,
            Some((0, rest)) => rest.to_string(),
            Some((i, rest)) => format!("{}/{rest}", self.names[i]),
        }
    }

    pub(super) fn whole(&self, path: &str) -> String {
        match self.folders.first() {
            Some(folder) => Path::new(folder).join(path).display().to_string(),
            None => path.to_string(),
        }
    }
}

fn or_home<'a>(model: &'a Model, repos: &'a [String]) -> &'a [String] {
    let Some(project) = model.current_project().filter(|_| repos.is_empty()) else {
        return repos;
    };
    std::slice::from_ref(project.home.as_ref().unwrap_or(&project.path))
}

fn changes(since: NodeId, before: &[String], now: &[String]) -> Vec<Item> {
    if before == now {
        return vec![];
    }
    let new = now.iter().filter(|path| !before.contains(path));
    let all: Vec<&str> = before.iter().chain(new).map(String::as_str).collect();
    let names = folder_names(&all);
    let line = |change, word: &str, there: &[String]| {
        let changed =
            (all.iter().zip(&names)).filter(|(path, _)| !there.iter().any(|p| p == *path));
        let names: Vec<&str> = changed.map(|(_, name)| name.as_str()).collect();
        (!names.is_empty()).then(|| Item::Repos {
            since,
            change,
            words: plain_line(&format!("{word} {}", listed(&names))),
        })
    };
    let added = line(RepoChange::Added, "Added", before);
    let removed = line(RepoChange::Removed, "Removed", now);
    added.into_iter().chain(removed).collect()
}

fn listed(names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => names.concat(),
    }
}

pub(crate) fn gone_words(repos: &[clerse_protocol::Repo]) -> Option<String> {
    let paths: Vec<&str> = repos.iter().map(|r| r.path.as_str()).collect();
    let names = folder_names(&paths);
    let gone = repos.iter().zip(&names).filter(|(r, _)| !r.there);
    let gone: Vec<&str> = gone.map(|(_, name)| name.as_str()).collect();
    let (are, them) = match gone.len() {
        0 => return None,
        1 => ("is", "it"),
        _ => ("are", "them"),
    };
    let names = listed(&gone);
    let words = format!("{names} {are} not there any more. Put {them} back or remove {them}.");
    Some(plain_line(&words))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{heads_branch, model, node};
    use clerse_protocol::{Project, Repo};
    use serde_json::json;

    fn sent_with(id: NodeId, after: Option<NodeId>, repos: Option<&[&str]>) -> Node {
        let mut n = node(id, after, Role::User);
        n.content.text = format!("message {id}");
        n.content.repos = repos.map(|all| all.iter().map(|path| (*path).into()).collect());
        n
    }

    fn did(id: NodeId, kind: &str, paths: &[&str]) -> Node {
        let call = |path: &&str| {
            json!({"id": *path, "name": kind, "kind": kind.to_lowercase(), "result": "ok",
                "input": {"file_path": path, "old_string": "a", "new_string": "b"}})
        };
        let mut n = node(id, Some(id - 1), Role::Assistant);
        n.content.tools = paths
            .iter()
            .map(|path| serde_json::from_value(call(path)).unwrap())
            .collect();
        n
    }

    fn rows(nodes: Vec<Node>, chat: WinId) -> Vec<(String, Option<WinId>)> {
        let mut m = model();
        m.projects[0] = Project {
            path: "/w/app".into(),
            home: Some("/h/app".into()),
            ..m.projects[0].clone()
        };
        m.nodes = nodes;
        let scene = derive(&m, &UiState::default(), 0).scene;
        let win = scene.windows.iter().find(|w| w.id == chat).unwrap();
        let Body::Thread { items, .. } = &win.body else {
            panic!("a chat");
        };
        let rows = items.iter().flat_map(|it| match it {
            Item::Tool(row) => std::slice::from_ref(row),
            Item::ToolGroup(group) => &group.rows,
            _ => &[],
        });
        rows.map(|row| (row.target.clone(), row.also.as_ref().map(|a| a.win)))
            .collect()
    }

    fn targets(nodes: Vec<Node>, chat: WinId) -> Vec<String> {
        let rows = rows(nodes, chat).into_iter();
        rows.map(|(target, _)| target).collect()
    }

    #[test]
    fn rows_follow_their_messages_repos() {
        let read = |id| {
            let paths = ["/w/app/a.rs", "/w/api/a.rs", "/old/api/a.rs", "/h/app/a.md"];
            did(id, "Read", &paths)
        };
        let moved = Some(&["/w/api", "/w/app"][..]);
        let mut woken = sent_with(5, Some(4), None);
        woken.content.woken = true;
        let nodes = vec![
            sent_with(1, None, None),
            read(2),
            sent_with(3, Some(2), moved),
            read(4),
            woken,
            read(6),
            sent_with(7, Some(6), Some(&["/w/app", "/w/api", "/old/api"])),
            read(8),
            sent_with(9, Some(8), Some(&[])),
            read(10),
            heads_branch(sent_with(11, Some(4), None)),
            read(12),
        ];
        let from_before = ["a.rs", "/w/api/a.rs", "/old/api/a.rs", "/h/app/a.md"];
        let after_the_move = ["app/a.rs", "a.rs", "/old/api/a.rs", "/h/app/a.md"];
        let two_of_one_name = ["a.rs", "w/api/a.rs", "old/api/a.rs", "/h/app/a.md"];
        let in_clerse = ["/w/app/a.rs", "/w/api/a.rs", "/old/api/a.rs", "a.md"];
        let all = [
            from_before,
            after_the_move,
            after_the_move,
            two_of_one_name,
            in_clerse,
        ];
        assert_eq!(targets(nodes.clone(), 1), all.concat());
        assert_eq!(targets(nodes, 11), after_the_move, "a branch from there");
    }

    #[test]
    fn a_file_of_a_repo_inside_another_is_named_by_the_inner_one() {
        let paths = [
            "/w/app/a.rs",
            "/w/app/libs/x/a.rs",
            "/w/app/libs/xy",
            "/w/app",
        ];
        for (repos, want) in [
            (
                ["/w/app", "/w/app/libs/x"],
                ["a.rs", "x/a.rs", "libs/xy", "/w/app"],
            ),
            (
                ["/w/app/libs/x", "/w/app"],
                ["app/a.rs", "a.rs", "app/libs/xy", "/w/app"],
            ),
        ] {
            let nodes = vec![sent_with(1, None, Some(&repos)), did(2, "Read", &paths)];
            assert_eq!(targets(nodes, 1), want);
        }
    }

    #[test]
    fn same_name_in_two_repos_is_not_shared() {
        let nodes = vec![
            sent_with(1, None, Some(&["/w/app"])),
            did(2, "Edit", &["/w/app/main.rs"]),
            sent_with(3, None, Some(&["/w/api"])),
            did(4, "Edit", &["main.rs"]),
            sent_with(5, None, Some(&["/w/web", "/w/api"])),
            did(6, "Edit", &["/w/api/main.rs"]),
        ];
        let row = |target: &str, also| vec![(target.to_string(), also)];
        assert_eq!(rows(nodes.clone(), 1), row("main.rs", None));
        assert_eq!(rows(nodes.clone(), 3), row("main.rs", Some(5)));
        assert_eq!(rows(nodes, 5), row("api/main.rs", Some(3)));
    }

    #[test]
    fn the_words_name_every_repo_that_is_gone() {
        let words = |gone: &[&str]| {
            let repo = |path: &&str| Repo {
                path: (*path).into(),
                there: !gone.contains(path),
                not_linked: None,
            };
            gone_words(
                &["/w/api", "/x/api", "/w/web"]
                    .iter()
                    .map(repo)
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(words(&[]), None);
        let one = "web is not there any more. Put it back or remove it.";
        assert_eq!(words(&["/w/web"]).as_deref(), Some(one));
        let two = "x/api and web are not there any more. Put them back or remove them.";
        assert_eq!(words(&["/x/api", "/w/web"]).as_deref(), Some(two));
    }
}
