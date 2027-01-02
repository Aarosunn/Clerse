use crate::app::machines::Machine;
use crate::state::no_daemon::{FarState, NoDaemon};

pub(super) fn of_ssh(_: &Machine, _: Option<i32>, _: &str) -> NoDaemon {
    NoDaemon::Far {
        is: FarState::Offline,
        why: "not built".into(),
    }
}
