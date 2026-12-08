//! Read helpers over the live data: threads, workspaces, the cursor target, `Ctx`.

use super::*;

/// One thread of a workspace: the Hub reads its title (search, the inbox), its chat-ness (the
/// Chats count), its last activity and its file tools (the inbox's Changes).
pub(super) struct Th<'a> {
    pub(super) nodes: Vec<&'a Node>,
    pub(super) title: String,
    pub(super) last: i64,
}

impl Th<'_> {
    /// A chat is a thread that starts at a root; a branch (starts at a fork) is not one.
    pub(super) fn is_chat(&self) -> bool {
        self.nodes.first().is_some_and(|n| n.parent_id.is_none())
    }

    pub(super) fn tools(&self) -> impl Iterator<Item = (&Node, &ToolCall)> {
        self.nodes.iter().flat_map(|n| {
            n.content
                .tools
                .iter()
                .filter(|t| attach_kind(&t.name).is_some())
                .map(move |t| (*n, t))
        })
    }
}

pub(super) struct Ws<'a> {
    pub(super) p: &'a Project,
    pub(super) threads: Vec<Th<'a>>,
    pub(super) last: i64,
    pub(super) dot: Dot,
}

impl Ws<'_> {
    /// Its chats (branches not counted): every "Chats" number in the Hub.
    pub(super) fn chat_count(&self) -> usize {
        self.threads.iter().filter(|t| t.is_chat()).count()
    }
}

pub(super) fn ws_of<'a>(live: &'a Live, p: &'a Project) -> Ws<'a> {
    let nodes = live.nodes.get(&p.id).map_or(&[][..], Vec::as_slice);
    let none = BTreeSet::new();
    let forks = live.fork_heads.get(&p.id).unwrap_or(&none);
    let mut out: Vec<Th> = vec![];
    for t in threads(nodes, forks) {
        let chain: Vec<&Node> = t.nodes.iter().map(|&i| &nodes[i]).collect();
        // A chat's stored title (on its root node) beats the first message.
        let root = chain.first().copied().filter(|n| n.parent_id.is_none());
        let title = root
            .and_then(|n| n.content.title.clone())
            .or_else(|| {
                chain
                    .iter()
                    .find(|n| n.role == Role::User && !n.content.text.trim().is_empty())
                    .map(|n| title_of(&n.content.text))
            })
            .unwrap_or_else(|| "New chat".into());
        out.push(Th {
            title,
            last: chain
                .iter()
                .map(|n| n.created_at)
                .max()
                .unwrap_or(p.created_at),
            nodes: chain,
        });
    }
    let dot = if live.pending.iter().any(|r| r.project_id == p.id) {
        Dot::Waiting
    } else if nodes.iter().any(|n| n.status == NodeStatus::Streaming) {
        Dot::Running
    } else {
        Dot::Idle
    };
    Ws {
        p,
        last: out.iter().map(|t| t.last).max().unwrap_or(p.created_at),
        threads: out,
        dot,
    }
}

/// Every workspace, most recently active first.
pub(super) fn workspaces(live: &Live) -> Vec<Ws<'_>> {
    let mut v: Vec<Ws> = live.projects.iter().map(|p| ws_of(live, p)).collect();
    v.sort_by(|a, b| b.last.cmp(&a.last).then(a.p.id.cmp(&b.p.id)));
    v
}

/// The list `/` filters on the current screen.
#[derive(PartialEq)]
pub(super) enum Target {
    Ws,
    Pending,
}

pub(super) fn target_of(s: &MenuState) -> Target {
    match s.screen {
        MenuScreen::Home => Target::Ws,
        MenuScreen::Inbox => Target::Pending,
    }
}

pub(super) fn hit(label: &str, filter: &str) -> bool {
    filter.is_empty() || label.to_lowercase().contains(&filter.to_lowercase())
}

/// The derived view of `Live` under a `MenuState`: filtered lists and resolved cursors.
pub(super) struct Ctx<'a> {
    pub(super) live: &'a Live,
    pub(super) s: &'a MenuState,
    /// All workspaces (for the sidebar and counts).
    pub(super) all: Vec<Ws<'a>>,
    /// Indices into `all` that the table / column shows.
    pub(super) shown: Vec<usize>,
    /// Cursor workspace, an index into `all`.
    pub(super) sel: Option<usize>,
    /// Where Home is ([`location`]: a collection that is gone reads Recent).
    pub(super) view: HomeView,
}

impl<'a> Ctx<'a> {
    pub(super) fn new(live: &'a Live, s: &'a MenuState) -> Self {
        let all = workspaces(live);
        let view = location(live, s);
        let ws_filter = if target_of(s) == Target::Ws {
            s.filter.as_str()
        } else {
            ""
        };
        // A workspace matches by its name or by one of its chats' titles.
        let mut shown: Vec<usize> = (0..all.len())
            .filter(|&i| {
                let w = &all[i];
                hit(&w.p.name, ws_filter)
                    || w.threads
                        .iter()
                        .any(|t| hit(&format!("{} {}", w.p.name, t.title), ws_filter))
            })
            .filter(|&i| view.passes(all[i].p))
            .collect();
        sort_shown(&all, &mut shown, s.ui.sort);
        let sel = shown
            .iter()
            .copied()
            .find(|&i| Some(all[i].p.id) == s.ws)
            .or_else(|| {
                shown
                    .iter()
                    .copied()
                    .find(|&i| Some(all[i].p.id) == s.ws_next)
            })
            .or_else(|| shown.first().copied())
            // A filter that hides the workspace on another screen still keeps it selected.
            .or_else(|| (0..all.len()).find(|&i| Some(all[i].p.id) == s.ws));
        Ctx {
            live,
            s,
            all,
            shown,
            sel,
            view,
        }
    }

    pub(super) fn ws(&self) -> Option<&Ws<'a>> {
        self.sel.map(|i| &self.all[i])
    }

    /// Pending requests, nearest deadline first.
    pub(super) fn pending(&self) -> Vec<&'a PermissionRequest> {
        let f = if target_of(self.s) == Target::Pending {
            self.s.filter.as_str()
        } else {
            ""
        };
        let mut v: Vec<&PermissionRequest> = waiting(self.live, self.s)
            .filter(|r| hit(&ask(r).row, f))
            .filter(|r| self.s.ikind.is_none_or(|k| ask(r).kind == k))
            .collect();
        v.sort_by(|a, b| {
            a.deadline_ms
                .cmp(&b.deadline_ms)
                .then(a.request_id.cmp(&b.request_id))
        });
        v
    }

    /// The pinned request, only if it is still pending. Decisions act on this, never on the
    /// display fallback of [`Ctx::request`].
    pub(super) fn exact(&self) -> Option<&'a PermissionRequest> {
        let id = self.s.request.as_ref()?;
        waiting(self.live, self.s).find(|r| &r.request_id == id)
    }

    pub(super) fn request(&self) -> Option<&'a PermissionRequest> {
        let p = self.pending();
        p.iter()
            .copied()
            .find(|r| Some(&r.request_id) == self.s.request.as_ref())
            .or_else(|| p.first().copied())
    }

    /// The workspace and thread a request belongs to (either may be unknown: a project not in
    /// `project.list` yet, or its nodes not loaded).
    pub(super) fn owner(&self, r: &PermissionRequest) -> (Option<&Ws<'a>>, Option<&Th<'a>>) {
        let w = self.all.iter().find(|w| w.p.id == r.project_id);
        let t = w.and_then(|w| {
            w.threads
                .iter()
                .find(|t| t.nodes.iter().any(|n| n.id == r.node_id))
        });
        (w, t)
    }
}
