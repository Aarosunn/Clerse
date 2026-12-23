//! New canvas, folder first (H8a): what the Hub does with the answer to the
//! `project.add` its folder picker sent (menu.js `fdlgOpen` 909-919, `newCanvas` 857).
//!
//! One canvas per folder: the daemon matches the path and answers the canvas it has (restoring
//! an archived one). The Hub tells the three outcomes apart by the answer's id against what it
//! knew when it sent the call ([`Adding`]), not against its list at the answer: the restore's
//! `project_updated` can arrive before the answer.
//!
//! - New: it is the cursor's row, at the top of Recent (its last activity is its creation) or
//!   in the viewed collection it was filed in; Archive gives way to Recent; the filter closes. No
//!   toast, not undoable, not opened.
//! - Existing (active or restored from Archive): Recent with no filter, the cursor on it, the
//!   toast, and [`OPEN_DELAY_MS`] later it opens and the Hub closes ([`Opening`]).

use super::*;

/// menu.js 918: the toast shows this long before the existing canvas opens.
pub const OPEN_DELAY_MS: u64 = 1100;

/// The Hub's `project.add` in flight: which canvases it knew, and which of them were archived,
/// when it sent the call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Adding {
    known: BTreeSet<ProjectId>,
    archived: BTreeSet<ProjectId>,
}

/// An existing canvas the Hub opens once its toast has shown a while. `serial` is that toast's:
/// the view's timer opens it only if no later add replaced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opening {
    pub project: ProjectId,
    serial: u64,
    /// The view started the timer for it ([`open_timer`]).
    timed: bool,
}

/// Nothing is open over the list: no sheet (Waiting, Settings, the list's own `?` sheet) and no
/// text field taking the keys.
fn list_free(st: &MenuState) -> bool {
    st.layer == Layer::None && !st.keys && st.editing == Editing::None
}

/// New (the sidebar's or the empty list's button, `ctrl-o`) asks the folder picker only while
/// nothing is open over the list ([`list_free`]; a click ends the filter first, `ctrl-o` is not
/// typed into it).
pub fn can_add(st: &MenuState) -> bool {
    list_free(st)
}

/// The folder picker answered `path` from the Hub: the `project.add` to send, filing a new
/// canvas in the viewed collection. Recent and Archive, and a sheet over the list (Waiting,
/// Settings), file it in the Inbox, the daemon's default (menu.js
/// `S.coll || 'Inbox'`). The call is kept with what the Hub knows now until its answer
/// ([`add_answered`]); a live range ends, as the cursor is about to jump, and an existing canvas
/// still waiting to open stays shut.
pub fn begin_add(st: &mut MenuState, live: &Live, path: String) -> Call {
    marks::end_range(st, live);
    st.opening = None;
    let collection_id = match location(live, st) {
        HomeView::Collection(c) if st.layer == Layer::None => Some(c),
        _ => None,
    };
    let call = Call::ProjectAdd {
        path,
        collection_id,
    };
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

/// The Hub's `project.add` `call` was answered, refused or never sent: its snapshot, which is
/// then used up. `None` when the Hub did not send it.
pub fn add_answered(st: &mut MenuState, call: &Call) -> Option<Adding> {
    let i = st.adding.iter().position(|(sent, _)| sent == call)?;
    st.adding.remove(i).map(|(_, before)| before)
}

/// The daemon answered the Hub's `project.add` with `p`; `before` is what [`begin_add`] took.
/// Whatever opened over the list meanwhile closes (a sheet, a text field), and the list has the
/// keys, on `p`.
pub fn added(st: &mut MenuState, live: &Live, p: &Project, before: Adding) {
    st.opening = None;
    st.close_reply(&live.pending);
    match st.layer {
        Layer::Settings => close_settings(st),
        Layer::Waiting => close_waiting(st),
        Layer::None => {}
    }
    // The list's own keys sheet too.
    st.keys = false;
    st.editing = Editing::None;
    st.text.clear();
    st.filter = None;
    st.range = None;
    st.zone = Zone::List;
    st.ws = Some(p.id);
    st.ws_next = None;
    if !before.known.contains(&p.id) {
        // menu.js 861: the viewed collection stays when the canvas is in it; anywhere else
        // (Archive, another collection) cannot list it: Recent does.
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

/// The toast serial of an [`Opening`] whose timer the view has not started yet; asking marks it
/// started, so each opening gets one timer.
pub fn open_timer(st: &mut MenuState) -> Option<u64> {
    let o = st.opening.as_mut().filter(|o| !o.timed)?;
    o.timed = true;
    Some(o.serial)
}

/// The timer of the opening with toast `serial` ran out: open its canvas, unless the Hub
/// dropped it since (it closed, or a later add replaced it) or something opened over the list
/// meanwhile ([`list_free`]): the user moved on, and the opening is dropped.
pub fn open_due(st: &mut MenuState, serial: u64) -> Option<Action> {
    let o = st.opening.take_if(|o| o.serial == serial)?;
    list_free(st).then_some(Action::Open {
        project: o.project,
        node: None,
    })
}
