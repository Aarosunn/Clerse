use clerse_protocol::{
    AccountUsage, AllowRule, Call, Can, CanvasChats, CatchUp, ChatRepos, Collection, DaemonVersion,
    Event, FolderAnswered, MachineId, Place, Project, ProjectId, ReadUpTo, Resumed, RunId,
    Schedule,
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, Default)]
pub struct Told {
    pub machine: Option<MachineId>,
    pub at: Option<Place>,
}

impl Told {
    pub fn by(version: &DaemonVersion) -> Told {
        let numbers = version.can.contains(&Can::Numbers);
        Told {
            machine: version.machine.as_ref().map(|m| m.id.clone()),
            at: version.at.clone().filter(|_| numbers),
        }
    }
}

#[derive(Default)]
pub struct Updates {
    machine: Option<MachineId>,
    common: Option<Stands>,
    canvas: Option<(ProjectId, Stands)>,
    copies: HashMap<ProjectId, Place>,
    left: Option<(ProjectId, Place)>,
    layout: Option<(ProjectId, Place)>,
    held: VecDeque<Call>,
    here: Option<Here>,
    pub(crate) views_unsure: bool,
    pub(crate) asked_again: Vec<Call>,
    pub(crate) activity: HashMap<ProjectId, Option<i64>>,
}

struct Stands {
    place: Place,
    moves: bool,
}

struct Here {
    run: RunId,
    last: u64,
    common: Option<Reading>,
    canvas: Option<(ProjectId, Reading)>,
    copies: HashMap<u64, (ProjectId, u64)>,
    large: Option<u64>,
    coming: Option<Coming>,
}

struct Reading {
    after: u64,
    left: Vec<(Call, Option<u64>)>,
}

impl Reading {
    fn is_over(&mut self, req: u64, read: bool) -> bool {
        if let Some(i) = self.left.iter().position(|(_, asked)| *asked == Some(req)) {
            match read {
                true => _ = self.left.swap_remove(i),
                false => self.left[i].1 = None,
            }
        }
        self.left.is_empty()
    }
}

pub(crate) struct Coming {
    left: u32,
    at: Place,
    pub(crate) common: bool,
    pub(crate) open: Option<(ProjectId, bool)>,
    pub(crate) copy: Option<ProjectId>,
    pub(crate) for_copy: Vec<Event>,
    pub(crate) wiped: bool,
    pub(crate) unread: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Comes {
    Over,
    Now,
    Missed,
}

pub(crate) fn common_lists() -> [Call; 7] {
    [
        Call::ProjectList {},
        Call::CollectionList {},
        Call::AccountList {},
        Call::UsageLimits {},
        Call::AllowRuleList {},
        Call::ScheduleList {},
        Call::FolderList {},
    ]
}

pub(crate) fn canvas_lists(project_id: ProjectId) -> [Call; 6] {
    [
        Call::CanvasChats { project_id },
        Call::AsideList { project_id },
        Call::CanvasGet { project_id },
        Call::RepoList { project_id },
        Call::NodeList { project_id },
        Call::ViewList { project_id },
    ]
}

pub(crate) fn reads(call: &Call, answer: &Value) -> bool {
    fn all<'a, T: Deserialize<'a>>(answer: &'a Value) -> bool {
        Vec::<T>::deserialize(answer).is_ok()
    }
    match call {
        Call::ProjectList {} => all::<Project>(answer),
        Call::CollectionList {} => all::<Collection>(answer),
        Call::AccountList {} => all::<clerse_protocol::Account>(answer),
        Call::UsageLimits {} => all::<AccountUsage>(answer),
        Call::AllowRuleList {} => all::<AllowRule>(answer),
        Call::ScheduleList {} => all::<Schedule>(answer),
        Call::FolderList {} => all::<FolderAnswered>(answer),
        Call::RepoList { .. } => all::<ChatRepos>(answer),
        Call::CanvasChats { .. } => CanvasChats::deserialize(answer).is_ok(),
        _ => true,
    }
}

fn is_large(call: &Call) -> bool {
    matches!(
        call,
        Call::NodeList { .. }
            | Call::ViewList { .. }
            | Call::ChatNodes { .. }
            | Call::EventsResume {
                project_id: None,
                ..
            }
    )
}

impl Updates {
    pub(crate) fn connects(&mut self, told: Told) {
        self.closes();
        if told.at.is_none() || told.machine != self.machine {
            *self = Self {
                machine: told.machine,
                ..Self::default()
            };
        }
        self.here = told.at.map(|at| Here {
            run: at.run,
            last: at.n,
            common: None,
            canvas: None,
            copies: HashMap::new(),
            large: None,
            coming: None,
        });
    }

    pub(crate) fn closes(&mut self) {
        self.here = None;
        self.held.clear();
        let canvas = self.canvas.iter_mut().map(|(_, stands)| stands);
        for stands in self.common.iter_mut().chain(canvas) {
            stands.moves = false;
        }
    }

    pub(crate) fn are_numbered(&self) -> bool {
        self.here.is_some()
    }

    pub(crate) fn common(&self) -> Option<&Place> {
        self.common.as_ref().map(|s| &s.place)
    }

    pub(crate) fn canvas(&self, project: ProjectId) -> Option<&Place> {
        let (_, stands) = self.canvas.as_ref().filter(|(id, _)| *id == project)?;
        Some(&stands.place)
    }

    pub(crate) fn can_go_on(&self, project: Option<ProjectId>) -> bool {
        self.common.is_some() && project.is_some_and(|id| self.canvas(id).is_some())
    }

    pub(crate) fn resume_of(&self, project_id: ProjectId) -> Option<Call> {
        let after = self.copies.get(&project_id)?.clone();
        Some(Call::EventsResume {
            project_id: None,
            common: None,
            projects: vec![ReadUpTo { project_id, after }],
        })
    }

    pub(crate) fn reads_common(&mut self) {
        self.common = None;
        if let Some(here) = &mut self.here {
            here.common = Some(here.reads(common_lists()));
        }
    }

    pub(crate) fn reads_canvas(&mut self, project: ProjectId) {
        self.drops_canvas();
        if let Some(here) = &mut self.here {
            here.canvas = Some((project, here.reads(canvas_lists(project))));
        }
    }

    pub(crate) fn drops_canvas(&mut self) {
        if let Some((id, stands)) = self.canvas.take() {
            self.left = Some((id, stands.place));
        }
    }

    pub(crate) fn leaves_canvas(&mut self, project: ProjectId, as_copy: bool) {
        self.drops_canvas();
        if let Some((id, place)) = self.left.take()
            && as_copy
            && id == project
        {
            self.copies.insert(id, place);
        }
        if let Some(here) = &mut self.here {
            here.canvas = None;
        }
        self.held.retain(|c| {
            *c != Call::ViewList {
                project_id: project,
            }
        });
        self.layout = None;
        self.views_unsure = false;
        self.asked_again.clear();
    }

    pub(crate) fn drops_copy(&mut self, project: ProjectId) {
        self.copies.remove(&project);
    }

    pub(crate) fn drops_copies(&mut self) {
        self.copies.clear();
    }

    pub(crate) fn holds_back(&mut self, calls: Vec<Call>) -> Vec<Call> {
        let Some(here) = &self.here else {
            return calls;
        };
        let mut waits = here.large.is_some() || here.coming.is_some();
        let (mut go, held) = (vec![], &mut self.held);
        for call in calls {
            if !is_large(&call) || !std::mem::replace(&mut waits, true) {
                go.push(call);
            } else if !held.contains(&call) {
                held.push_back(call);
            }
        }
        go
    }

    pub(crate) fn next_large(&mut self) -> Option<Call> {
        let here = self.here.as_ref()?;
        let free = here.large.is_none() && here.coming.is_none();
        free.then(|| self.held.pop_front())?
    }

    pub(crate) fn sent(&mut self, req: u64, call: &Call) {
        let Some(here) = &mut self.here else { return };
        if is_large(call) {
            here.large = Some(req);
        }
        if let Call::NodeList { project_id } = call {
            here.copies.insert(req, (*project_id, here.last));
        }
        let canvas = here.canvas.iter_mut().map(|(_, reading)| reading);
        for reading in here.common.iter_mut().chain(canvas) {
            let wanted = |(c, asked): &&mut (Call, Option<u64>)| asked.is_none() && c == call;
            if let Some((_, asked)) = reading.left.iter_mut().find(wanted) {
                *asked = Some(req);
            }
        }
    }

    pub(crate) fn answered(&mut self, req: u64, call: &Call, read: bool, open: Option<ProjectId>) {
        let Some(here) = &mut self.here else { return };
        here.large.take_if(|large| *large == req);
        let place = |n| Place {
            run: here.run.clone(),
            n,
        };
        let stands = |n| Stands {
            place: place(n),
            moves: true,
        };
        if let Some((id, n)) = here.copies.remove(&req)
            && read
            && Some(id) != open
        {
            self.copies.insert(id, place(n));
        }
        match call {
            Call::CanvasGet { project_id } if read && Some(*project_id) == open => {
                self.layout = Some((*project_id, place(here.last)));
            }
            Call::ViewList { project_id } if read && Some(*project_id) == open => {
                self.views_unsure = false;
            }
            Call::ViewCreate { .. }
            | Call::ViewUpdate { .. }
            | Call::ViewDelete { .. }
            | Call::ViewRestore { .. } => self.views_unsure |= !read,
            _ => {}
        }
        if let Some(reading) = here.common.take_if(|r| r.is_over(req, read)) {
            self.common = Some(stands(reading.after));
        }
        if let Some((id, reading)) = here.canvas.take_if(|(_, r)| r.is_over(req, read)) {
            self.canvas = Some((id, stands(reading.after)));
        }
    }

    pub(crate) fn what_comes(&self, call: &Call, answer: &Resumed) -> Option<Coming> {
        let Call::EventsResume {
            project_id,
            common,
            projects,
        } = call
        else {
            return None;
        };
        let asked = projects.first().map(|p| p.project_id);
        let mut all = answer.projects.iter();
        let is_missed = all.any(|p| Some(p.project_id) == asked && p.is == CatchUp::Missed);
        let (own, copy) = (project_id.is_some(), project_id.is_none());
        Some(Coming {
            left: answer.missed,
            at: answer.at.clone(),
            common: common.is_some() && answer.common == Some(CatchUp::Missed),
            open: asked
                .filter(|id| own && self.canvas(*id).is_some())
                .map(|id| (id, is_missed)),
            copy: asked.filter(|id| copy && is_missed && self.copies.contains_key(id)),
            for_copy: vec![],
            wiped: false,
            unread: false,
        })
    }

    pub(crate) fn resumed(&mut self, answer: &Resumed, coming: Coming) {
        if let Some(here) = &mut self.here {
            here.run.clone_from(&answer.at.run);
            here.last = here.last.max(answer.at.n);
            here.coming = Some(coming);
        }
    }

    pub(crate) fn coming(&mut self) -> Option<&mut Coming> {
        self.here.as_mut()?.coming.as_mut()
    }

    pub(crate) fn is_catching_up(&self) -> bool {
        self.here.as_ref().is_some_and(|h| h.coming.is_some())
    }

    pub(crate) fn comes(&self, n: Option<u64>) -> Comes {
        match &self.here {
            Some(here) if here.coming.is_some() => Comes::Missed,
            Some(here) if n.is_some_and(|n| n <= here.last) => Comes::Over,
            _ => Comes::Now,
        }
    }

    pub(crate) fn taken(&mut self, n: Option<u64>) {
        let Some(here) = &mut self.here else { return };
        if let Some(coming) = &mut here.coming {
            coming.left = coming.left.saturating_sub(1);
            return;
        }
        let Some(n) = n.filter(|n| *n > here.last) else {
            return;
        };
        here.last = n;
        let canvas = self.canvas.iter_mut().map(|(_, stands)| stands);
        for stands in self.common.iter_mut().chain(canvas).filter(|s| s.moves) {
            stands.place = Place {
                run: here.run.clone(),
                n,
            };
        }
    }

    pub(crate) fn not_read(&mut self) {
        let Some(here) = &mut self.here else { return };
        here.common = None;
        here.canvas = None;
        here.copies.clear();
        if let Some(coming) = &mut here.coming {
            coming.left = coming.left.saturating_sub(1);
            coming.unread = true;
        }
        self.common = None;
        self.copies.clear();
        self.drops_canvas();
    }

    pub(crate) fn is_all_in(&mut self) -> Option<Coming> {
        let mut coming = self.here.as_mut()?.coming.take_if(|c| c.left == 0)?;
        coming.open.take_if(|(id, _)| self.canvas(*id).is_none());
        coming.copy.take_if(|id| !self.copies.contains_key(id));
        let stands = || Stands {
            place: coming.at.clone(),
            moves: true,
        };
        if coming.common {
            self.common = Some(stands());
        }
        if let Some((id, true)) = coming.open {
            self.canvas = Some((id, stands()));
        }
        if let Some(id) = coming.copy {
            self.copies.insert(id, coming.at.clone());
        }
        Some(coming)
    }

    pub(crate) fn with_seen(&self, call: &Call, open: Option<ProjectId>) -> Call {
        let mut call = call.clone();
        if self.here.is_none() {
            return call;
        }
        let of = |place: &Option<(ProjectId, Place)>, project| {
            let (_, place) = place.as_ref().filter(|(id, _)| Some(*id) == project)?;
            Some(place.clone())
        };
        match &mut call {
            Call::CanvasSet {
                project_id, seen, ..
            } => *seen = of(&self.layout, Some(*project_id)),
            Call::ViewUpdate {
                item: Some(_),
                seen,
                ..
            } => {
                let here = open.and_then(|id| self.canvas(id)).cloned();
                *seen = here.or_else(|| of(&self.left, open));
            }
            _ => {}
        }
        call
    }
}

impl Here {
    fn reads(&self, lists: impl IntoIterator<Item = Call>) -> Reading {
        Reading {
            after: self.last,
            left: lists.into_iter().map(|call| (call, None)).collect(),
        }
    }
}

#[cfg(test)]
mod tests;
