use super::*;

pub const OPEN_DELAY_MS: u64 = 1100;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Adding {
    known: BTreeSet<ProjectId>,
    archived: BTreeSet<ProjectId>,
}

impl Adding {
    pub fn made(&self, p: &Project, name: Option<&str>) -> bool {
        let is_blank = p.home.as_ref() == Some(&p.path);
        is_blank && !self.known.contains(&p.id) && name.is_none_or(|n| n == p.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opening {
    pub project: ProjectId,
    serial: u64,
    timed: bool,
}

fn list_free(st: &MenuState) -> bool {
    st.layer == Layer::None && !st.keys && st.editing == Editing::None
}

pub fn can_add(st: &MenuState) -> bool {
    list_free(st)
}

pub fn begin_add(st: &mut MenuState, live: &Live, path: String) -> Call {
    begin(st, live, |collection_id| Call::ProjectAdd {
        path,
        collection_id,
    })
}

pub(super) fn begin_create(st: &mut MenuState, live: &Live) -> Action {
    let name = std::mem::take(&mut st.text).trim().to_string();
    Action::Send(Box::new(begin(st, live, |collection_id| {
        Call::ProjectCreate {
            name: Some(name).filter(|n| !n.is_empty()),
            collection_id,
        }
    })))
}

fn begin(st: &mut MenuState, live: &Live, call: impl FnOnce(Option<CollectionId>) -> Call) -> Call {
    marks::end_range(st, live);
    st.opening = None;
    let collection_id = match location(live, st) {
        HomeView::Collection(c) if st.layer == Layer::None => Some(c),
        _ => None,
    };
    let call = call(collection_id);
    let before = Adding {
        known: live.projects.iter().map(|p| p.id).collect(),
        archived: (live.projects.iter())
            .filter(|p| p.state == ItemState::Archived)
            .map(|p| p.id)
            .collect(),
    };
    st.adding.push_back((call.clone(), before));
    call
}

pub fn add_answered(st: &mut MenuState, call: &Call) -> Option<Adding> {
    let i = st.adding.iter().position(|(sent, _)| sent == call)?;
    st.adding.remove(i).map(|(_, before)| before)
}

pub fn added(st: &mut MenuState, live: &Live, p: &Project, before: Adding) {
    st.opening = None;
    st.close_reply(&live.pending);
    match st.layer {
        Layer::Settings => close_settings(st),
        Layer::Waiting => close_waiting(st),
        Layer::None => {}
    }
    st.keys = false;
    st.editing = Editing::None;
    st.text.clear();
    st.filter = None;
    st.range = None;
    st.zone = Zone::List;
    st.ws = Some(p.id);
    st.ws_next = None;
    if !before.known.contains(&p.id) {
        if location(live, st) != HomeView::Collection(p.collection_id) {
            st.home_view = HomeView::Recent;
        }
        return;
    }
    st.home_view = HomeView::Recent;
    let coll = (live.collections.iter())
        .find(|c| c.id == p.collection_id)
        .map_or("Inbox", |c| c.name.as_str());
    let restored = if before.archived.contains(&p.id) {
        ", restored from Archive"
    } else {
        ""
    };
    st.say(format!("Already a canvas in {coll}{restored}, opening it"));
    st.opening = Some(Opening {
        project: p.id,
        serial: st.toasts,
        timed: false,
    });
}

pub fn open_timer(st: &mut MenuState) -> Option<u64> {
    let o = st.opening.as_mut().filter(|o| !o.timed)?;
    o.timed = true;
    Some(o.serial)
}

pub fn open_due(st: &mut MenuState, serial: u64) -> Option<Action> {
    let o = st.opening.take_if(|o| o.serial == serial)?;
    list_free(st).then_some(Action::Open {
        project: o.project,
        node: None,
    })
}
