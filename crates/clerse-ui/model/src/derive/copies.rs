use super::*;
use crate::canvas::scene::SameFile;
use crate::state::Worker;
use clerse_protocol::{CopyChat, FolderCopy};
use clerse_theme::components::{Copies, CopyRow, Who};
use gpui::SharedString;
use repos::RanIn;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

pub(crate) fn branch_of(copy: &FolderCopy) -> String {
    let branch = copy.branch.clone();
    plain_line(&branch.unwrap_or_else(|| file_name(&copy.path)))
}

fn works_in(
    daemon: Option<&DaemonWindow>,
    copy: &FolderCopy,
    counts: fn(&DaemonWindow, NodeId) -> bool,
) -> bool {
    daemon.is_some_and(|w| copy.chats.iter().any(|chat| counts(w, chat.node_id)))
}

fn is_shown(w: &DaemonWindow, chat: NodeId) -> bool {
    [w.head, w.line as NodeId].contains(&chat)
}

pub(super) fn is_shown_or_own_line(w: &DaemonWindow, chat: NodeId) -> bool {
    is_shown(w, chat) || w.own_head == chat
}

pub(super) struct Named(HashMap<NodeId, Who>);

impl Named {
    pub(super) fn of(model: &Model, windows: &[Win]) -> Self {
        let named = |chat: &CopyChat| {
            let id = chat.node_id;
            let head = match model.worker(chat) {
                Worker::Here(head) => head,
                Worker::Gone => return Some((id, Who::Gone)),
                Worker::NotRead => return None,
            };
            let window = windows.iter().find(|w| w.id == id as WinId);
            let title = window.filter(|w| w.pane != Some(pane::WindowKind::Branch));
            let name = title.map_or_else(|| branch_name(head), |w| w.title.clone());
            let name = plain_line(&name).into();
            Some((id, Who::Chat { id, name }))
        };
        let workers = model.copies().flat_map(|copy| &copy.chats);
        Named(workers.filter_map(named).collect())
    }

    pub(super) fn who(&self, chat: NodeId) -> Option<&Who> {
        self.0.get(&chat)
    }

    fn row(&self, copy: &FolderCopy, daemon: Option<&DaemonWindow>, open: &[String]) -> CopyRow {
        let mut workers: Vec<(&CopyChat, Who)> = (copy.chats.iter())
            .filter_map(|chat| {
                let here = daemon
                    .is_some_and(|w| is_shown(w, chat.node_id))
                    .then_some(Who::ThisChat);
                Some((chat, here.or_else(|| self.0.get(&chat.node_id).cloned())?))
            })
            .collect();
        workers.sort_by_key(|(chat, who)| (*who != Who::ThisChat, !chat.works_now));
        let mut chats: Vec<Who> = workers.into_iter().map(|(_, who)| who).collect();
        chats.dedup_by(|later, first| *later == Who::ThisChat && *first == Who::ThisChat);
        if copy.chats.is_empty() {
            chats.push(Who::Gone);
        }
        CopyRow {
            path: copy.path.clone().into(),
            shown: open.contains(&copy.path),
            branch: branch_of(copy).into(),
            chats,
            works_now: copy.chats.iter().any(|chat| chat.works_now),
            files: copy.files.as_ref().map(|files| files.count),
        }
    }

    fn partner(
        &self,
        same: &SameFile,
        daemon: Option<&DaemonWindow>,
    ) -> Option<(NodeId, SharedString)> {
        let other = |id: &&NodeId| daemon.is_none_or(|w| !is_shown(w, **id));
        let mut known = (same.workers.iter().filter(other)).filter_map(|id| self.0.get(id));
        known.find_map(|who| match who {
            Who::Chat { id, name } => Some((*id, name.clone())),
            Who::ThisChat | Who::Gone => None,
        })
    }
}

pub(super) fn show(model: &Model, d: &mut Derived) {
    if model.copies().next().is_none() {
        return;
    }
    let named = Named::of(model, &d.scene.windows);
    let folder: SharedString =
        plain_line(&model.only_repo_or_workspace_name().unwrap_or_default()).into();
    let open = model.open_copy_cards();
    for w in &mut d.scene.windows {
        let daemon = d.daemon_window.get(&w.id);
        let Body::Thread { items, composer } = &mut w.body else {
            continue;
        };
        let lines = items.iter().enumerate().filter_map(|(at, it)| match it {
            Item::SameFile(same) => Some((at, named.partner(same, daemon)?)),
            _ => None,
        });
        for (at, by) in lines.collect::<Vec<_>>() {
            if let Item::SameFile(same) = &mut items[at] {
                same.by = Some(by);
            }
        }
        let Composer::Full { copies, .. } = composer else {
            continue;
        };
        let (mut own, others): (Vec<&FolderCopy>, Vec<_>) = model
            .copies()
            .partition(|copy| works_in(daemon, copy, is_shown));
        if own.is_empty() {
            continue;
        }
        let names: Vec<String> = own.iter().map(|copy| branch_of(copy)).collect();
        own.extend(others);
        *copies = Some(Rc::new(Copies {
            folder: folder.clone(),
            own: names.join(", ").into(),
            rows: own
                .iter()
                .map(|copy| named.row(copy, daemon, &open))
                .collect(),
        }));
    }
}

pub(super) fn same_file_lines_by_reply(
    model: &Model,
    daemon: Option<&DaemonWindow>,
    shown: &[&Node],
) -> Vec<(NodeId, Item)> {
    let (mut lines, mut told) = (vec![], vec![]);
    let in_window = |copy: &&FolderCopy| works_in(daemon, copy, is_shown_or_own_line);
    let mut own_shown_first: Vec<&FolderCopy> = model.copies().filter(in_window).collect();
    own_shown_first.sort_by_key(|copy| !works_in(daemon, copy, is_shown));
    for own in own_shown_first {
        for other in model.copies().filter(|copy| copy.path != own.path) {
            if told.contains(&(&other.path, &own.path)) {
                continue;
            }
            told.push((&own.path, &other.path));
            let files = own.files.iter().flat_map(|files| &files.listed);
            let shared = files.filter(|file| file.also_in.contains(&other.path));
            let mut by_reply: BTreeMap<NodeId, Vec<String>> = BTreeMap::new();
            for file in shared {
                let path = Path::new(&own.path).join(&file.path).display().to_string();
                if let Some(reply) = began(model, shown, &own.path, &path) {
                    by_reply.entry(reply).or_default().push(path);
                }
            }
            lines.extend(by_reply.into_iter().map(|(reply, paths)| {
                let mut workers: Vec<&CopyChat> = other.chats.iter().collect();
                workers.sort_by_key(|chat| !chat.works_now);
                let same = SameFile {
                    file: plain_line(&file_name(&paths[0])),
                    branch: branch_of(other),
                    workers: workers.iter().map(|chat| chat.node_id).collect(),
                    by: None,
                    paths,
                };
                (reply, Item::SameFile(same))
            }));
        }
    }
    lines
}

fn began(model: &Model, shown: &[&Node], copy: &str, path: &str) -> Option<NodeId> {
    let mut ran_in = (shown.first()).map_or_default(|n| RanIn::of(model, n));
    let mut edited = |n: &&&Node| {
        ran_in.follow(model, n);
        let content = &n.content;
        let changed = content.changed_files.iter().flat_map(|c| &c.paths);
        let mut edits = (content.tools.iter())
            .filter(|t| t.kind == ToolKind::Edit)
            .map(|t| ran_in.whole(&edit_path(t)));
        changed.into_iter().any(|p| p == path) || edits.any(|p| p == path)
    };
    let replies = || shown.iter().filter(|n| n.role == Role::Assistant);
    let folder = &file_name(copy);
    let names = |n: &&&Node| n.content.tools.iter().any(|t| says(&t.input, folder));
    let asks_agents = |n: &&&Node| n.content.tools.iter().any(|t| t.kind == ToolKind::Agent);
    let reply = (shown.iter().find(&mut edited))
        .or_else(|| replies().find(names))
        .or_else(|| replies().find(asks_agents))?;
    Some(reply.id)
}

fn says(input: &Value, word: &str) -> bool {
    match input {
        Value::String(text) => text.contains(word),
        Value::Array(all) => all.iter().any(|v| says(v, word)),
        Value::Object(all) => all.values().any(|v| says(v, word)),
        _ => false,
    }
}

fn names_a_file(it: &Item) -> bool {
    match it {
        Item::Changed(_) => true,
        Item::Tool(row) => row.file.is_some(),
        Item::ToolGroup(group) => group.rows.iter().any(|row| row.file.is_some()),
        _ => false,
    }
}

pub(super) fn put_after_changed(rows: &mut Vec<Item>, lines: Vec<Item>) {
    let after = rows.iter().rposition(names_a_file);
    let at = after.map_or(rows.len(), |at| at + 1);
    rows.splice(at..at, lines);
}
