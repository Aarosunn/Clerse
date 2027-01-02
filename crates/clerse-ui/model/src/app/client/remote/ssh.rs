use rustix::process::Pid;
use std::process::Command;

pub(super) type Version = (u32, u32);

pub(super) fn version_in(_: &str) -> Option<Version> {
    None
}

pub(super) fn to_the_bridge(mut ssh: Command, name: &str, _: Option<Version>) -> Command {
    ssh.arg(name);
    ssh
}

pub(in crate::app::client) struct Line(Pid);

impl Line {
    pub(in crate::app::client) fn end(&self) {}

    pub(in crate::app::client) fn process(&self) -> Pid {
        self.0
    }
}
