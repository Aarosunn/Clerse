use super::*;
use crate::state::folder_of;
use clerse_theme::components::folder_names;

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
        let names: Vec<&str> = changed.map(|(_, name)| name.as_ref()).collect();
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
    let gone: Vec<&str> = gone.map(|(_, name)| name.as_ref()).collect();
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
    use clerse_protocol::Repo;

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
