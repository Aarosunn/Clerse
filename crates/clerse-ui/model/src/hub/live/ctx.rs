use super::*;

pub(super) struct Th<'a> {
    pub(super) nodes: Vec<&'a Node>,
    pub(super) title: String,
    pub(super) last: i64,
    pub(super) is_chat: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Busy {
    Waiting { deadline_ms: Option<i64> },
    Running { since_ms: i64 },
    Helpers(Helpers),
}

pub(super) struct Ws<'a> {
    pub(super) p: &'a Project,
    pub(super) threads: Vec<Th<'a>>,
    pub(super) last: i64,
    pub(super) busy: Option<Busy>,
}

impl Ws<'_> {
    pub(super) fn chat_count(&self) -> usize {
        self.threads.iter().filter(|t| t.is_chat).count()
    }
}

pub(super) fn ws_of<'a>(live: &'a Live<'_>, p: &'a Project) -> Ws<'a> {
    let nodes = live.nodes.of(p.id).unwrap_or(&[]);
    let mut out: Vec<Th> = vec![];
    for t in threads(nodes) {
        let chain: Vec<&Node> = t.nodes.iter().map(|&i| &nodes[i]).collect();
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
        .chain((live.folder_waiters_in(p.id).next().is_some()).then_some(None))
        .peekable();
    let waiting = (asked.peek().is_some()).then(|| asked.flatten().min());
    let on_canvas = (live.nodes.on_canvas.as_ref()).is_some_and(|(open, _)| *open == p.id);
    let replies = || {
        let running = nodes.iter().filter(|n| n.status == NodeStatus::Streaming);
        running.map(|n| n.created_at).min()
    };
    let helpers = live.helpers;
    let busy = match waiting {
        Some(deadline_ms) => Some(Busy::Waiting { deadline_ms }),
        None if on_canvas && helpers.work > 0 && replies().is_none() => {
            Some(Busy::Helpers(helpers))
        }
        None => {
            let running = live.activity.get(&p.id).copied().unwrap_or_else(replies);
            running.map(|since_ms| Busy::Running { since_ms })
        }
    };
    Ws {
        p,
        last: (out.iter().map(|t| t.last))
            .chain(p.restored_at)
            .max()
            .unwrap_or(p.created_at),
        threads: out,
        busy,
    }
}

pub(super) fn workspaces<'a>(live: &'a Live<'_>) -> Vec<Ws<'a>> {
    let mut v: Vec<Ws> = live.projects.iter().map(|p| ws_of(live, p)).collect();
    v.sort_by(|a, b| b.last.cmp(&a.last).then(a.p.id.cmp(&b.p.id)));
    v
}

fn hit(w: &Ws, words: &str) -> bool {
    named(w, words) || chat_hit(w, words).is_some()
}

fn named(w: &Ws, words: &str) -> bool {
    w.p.name.to_lowercase().contains(words)
}

fn chat_hit(w: &Ws, words: &str) -> Option<NodeId> {
    let hits = (w.threads.iter()).filter(|t| t.is_chat && t.title.to_lowercase().contains(words));
    hits.max_by_key(|t| t.last)?.nodes.last().map(|n| n.id)
}

#[derive(Clone, Copy)]
pub(super) enum Wait<'a> {
    Request(&'a PermissionRequest),
    Folder(FolderWaiter<'a>),
}

impl Wait<'_> {
    pub(super) fn id(self) -> String {
        match self {
            Wait::Request(r) => r.request_id.clone(),
            Wait::Folder(w) => format!("folder:{}", w.at().0),
        }
    }

    pub(super) fn at(self) -> (ProjectId, NodeId) {
        match self {
            Wait::Request(r) => (r.project_id, r.node_id),
            Wait::Folder(w) => w.at(),
        }
    }

    fn times(self) -> (Option<i64>, Option<i64>) {
        match self {
            Wait::Request(r) => (r.requested_at, r.deadline_ms),
            Wait::Folder(w) => (Some(w.since()), None),
        }
    }
}

pub(super) struct Ctx<'a> {
    pub(super) live: &'a Live<'a>,
    pub(super) s: &'a MenuState,
    pub(super) all: Vec<Ws<'a>>,
    pub(super) shown: Vec<usize>,
    pub(super) sel: Option<usize>,
    pub(super) view: HomeView,
}

impl<'a> Ctx<'a> {
    pub(super) fn new(live: &'a Live<'a>, s: &'a MenuState) -> Self {
        let all = workspaces(live);
        let view = location(live, s);
        let words = s.filter.as_deref().unwrap_or("").to_lowercase();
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

    pub(super) fn found_chat(&self, w: &Ws) -> Option<NodeId> {
        let words = self.s.filter.as_deref()?.to_lowercase();
        (!named(w, &words)).then(|| chat_hit(w, &words))?
    }

    pub(super) fn pending(&self) -> Vec<Wait<'a>> {
        let folders = folders_asked(&self.live.folder_waits, &self.live.asking_chats);
        let folders = folders.into_iter().map(Wait::Folder);
        let requests = waiting(&self.live.pending, self.s).map(Wait::Request);
        let mut v: Vec<Wait> = requests.chain(folders).collect();
        v.sort_by_cached_key(|w| {
            let (asked, deadline) = w.times();
            (deadline.is_none().then_some(asked), deadline, w.id())
        });
        v
    }

    pub(super) fn exact(&self) -> Option<&'a PermissionRequest> {
        let id = self.s.request.as_ref()?;
        waiting(&self.live.pending, self.s).find(|r| &r.request_id == id)
    }

    pub(super) fn request(&self) -> Option<Wait<'a>> {
        let p = self.pending();
        p.iter()
            .copied()
            .find(|w| Some(w.id()) == self.s.request)
            .or_else(|| p.get(self.s.row.min(p.len().checked_sub(1)?)).copied())
    }

    pub(super) fn owner(
        &self,
        (project, node): (ProjectId, NodeId),
    ) -> (Option<&Ws<'a>>, Option<&Th<'a>>) {
        let w = self.all.iter().find(|w| w.p.id == project);
        let t = w.and_then(|w| {
            w.threads
                .iter()
                .find(|t| t.nodes.iter().any(|n| n.id == node))
        });
        (w, t)
    }
}
