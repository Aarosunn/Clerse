//! Read helpers over the live data: threads, workspaces, the cursor target, `Ctx`.

use super::*;

/// One thread of a workspace: the Hub reads its title (Waiting's place), its chat-ness (the
/// Chats count) and its last activity.
pub(super) struct Th<'a> {
    pub(super) nodes: Vec<&'a Node>,
    pub(super) title: String,
    pub(super) last: i64,
    /// Not a branch.
    pub(super) is_chat: bool,
}

/// What a canvas is busy with, for its status pill. A canvas that both runs and waits shows
/// waiting: it is the one that needs the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Busy {
    /// A request waits for an answer; the nearest deadline among its requests (unix ms), if one has any.
    Waiting { deadline_ms: Option<i64> },
    /// A turn is streaming; when the earliest running one started (its reply node's creation).
    Running { since_ms: i64 },
}

pub(super) struct Ws<'a> {
    pub(super) p: &'a Project,
    pub(super) threads: Vec<Th<'a>>,
    pub(super) last: i64,
    pub(super) busy: Option<Busy>,
}

impl Ws<'_> {
    /// Its chats (branches not counted): every "Chats" number in the Hub.
    pub(super) fn chat_count(&self) -> usize {
        self.threads.iter().filter(|t| t.is_chat).count()
    }
}

pub(super) fn ws_of<'a>(live: &'a Live, p: &'a Project) -> Ws<'a> {
    let nodes = live.nodes.get(&p.id).map_or(&[][..], Vec::as_slice);
    let mut out: Vec<Th> = vec![];
    for t in threads(nodes) {
        let chain: Vec<&Node> = t.nodes.iter().map(|&i| &nodes[i]).collect();
        // A chat's stored title beats the first message. It is on the window's head (the first
        // attempt of its first message, ADR 0024), as the canvas reads it, not on the shown
        // attempt's root (a resend of a root message is a root of its own).
        let root = nodes
            .iter()
            .find(|n| n.id == t.head)
            .filter(|n| n.is_chat());
        let title = root
            .and_then(|n| n.content.title.clone())
            .or_else(|| {
                chain
                    .iter()
                    .find(|n| crate::derive::written(n) && !n.content.text.trim().is_empty())
                    .map(|n| title_of(&n.content.text))
            })
            .unwrap_or_else(|| "New chat".into());
        out.push(Th {
            title,
            is_chat: root.is_some(),
            last: chain
                .iter()
                .map(|n| n.created_at)
                .max()
                .unwrap_or(p.created_at),
            nodes: chain,
        });
    }
    let mut asked = (live.pending.iter())
        .filter(|r| r.project_id == p.id)
        .map(|r| r.deadline_ms)
        .peekable();
    let waiting = (asked.peek().is_some()).then(|| asked.flatten().min());
    // The daemon's word since connecting, else the snapshot's oldest streaming reply.
    let running = live.activity.get(&p.id).copied().unwrap_or_else(|| {
        nodes
            .iter()
            .filter(|n| n.status == NodeStatus::Streaming)
            .map(|n| n.created_at)
            .min()
    });
    let busy = match (waiting, running) {
        (Some(deadline_ms), _) => Some(Busy::Waiting { deadline_ms }),
        (None, Some(since_ms)) => Some(Busy::Running { since_ms }),
        (None, None) => None,
    };
    Ws {
        p,
        // A canvas brought back from Archive by adding its folder or a send counts that as
        // activity: Recent shows it on top (H8afix).
        last: (out.iter().map(|t| t.last))
            .chain(p.restored_at)
            .max()
            .unwrap_or(p.created_at),
        threads: out,
        busy,
    }
}

/// Every workspace, most recently active first.
pub(super) fn workspaces(live: &Live) -> Vec<Ws<'_>> {
    let mut v: Vec<Ws> = live.projects.iter().map(|p| ws_of(live, p)).collect();
    v.sort_by(|a, b| b.last.cmp(&a.last).then(a.p.id.cmp(&b.p.id)));
    v
}

/// Whether the filter's `words` (lower case) are in the canvas's name or in the title of one of
/// its chats, as those show on its tabs.
fn hit(w: &Ws, words: &str) -> bool {
    named(w, words) || chat_hit(w, words).is_some()
}

fn named(w: &Ws, words: &str) -> bool {
    w.p.name.to_lowercase().contains(words)
}

/// The last message of the newest chat of `w` with `words` in its title.
fn chat_hit(w: &Ws, words: &str) -> Option<NodeId> {
    let hits = (w.threads.iter()).filter(|t| t.is_chat && t.title.to_lowercase().contains(words));
    hits.max_by_key(|t| t.last)?.nodes.last().map(|n| n.id)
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
        let words = s.filter.as_deref().unwrap_or("").to_lowercase();
        // The location's canvases that match the filter, any case, newest first.
        let shown: Vec<usize> = (0..all.len())
            .filter(|&i| view.passes(all[i].p) && hit(&all[i], &words))
            .collect();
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

    /// The chat the filter found `w` by, when its name does not have the words.
    pub(super) fn found_chat(&self, w: &Ws) -> Option<NodeId> {
        let words = self.s.filter.as_deref()?.to_lowercase();
        (!named(w, &words)).then(|| chat_hit(w, &words))?
    }

    /// Pending requests, soonest deadline first (menu.js keeps the list in time-left order), then those
    /// that wait for the user, the oldest first.
    pub(super) fn pending(&self) -> Vec<&'a PermissionRequest> {
        let mut v: Vec<&PermissionRequest> = waiting(self.live, self.s).collect();
        v.sort_by_key(|&r| {
            let since = r.deadline_ms.is_none().then_some(r.requested_at);
            (since, r.deadline_ms, &r.request_id)
        });
        v
    }

    /// The pinned request, only if it is still pending. Decisions act on this, never on the
    /// display fallback of [`Ctx::request`].
    pub(super) fn exact(&self) -> Option<&'a PermissionRequest> {
        let id = self.s.request.as_ref()?;
        waiting(self.live, self.s).find(|r| &r.request_id == id)
    }

    /// The request Waiting shows selected: the pinned one, else (it left the list: answered,
    /// timed out) the one now at its row, else the last (menu.js `leave`: the index stays, so
    /// the next request slides into place and opens).
    pub(super) fn request(&self) -> Option<&'a PermissionRequest> {
        let p = self.pending();
        p.iter()
            .copied()
            .find(|r| Some(&r.request_id) == self.s.request.as_ref())
            .or_else(|| p.get(self.s.row.min(p.len().checked_sub(1)?)).copied())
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
