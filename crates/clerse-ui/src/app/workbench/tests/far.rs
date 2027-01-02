use super::*;
use crate::app::client::remote::{Finder, Patience};
use crate::app::machines::Machine;
use crate::chat::connection::{Way, run_connection};
use crate::hub::live::Action;
use crate::state::no_daemon::Press;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

fn refused_by_ssh(dir: &Path) -> Way {
    let path = dir.join("ssh");
    let says = "ssh: connect to host far port 22: Connection refused";
    let does = format!(
        "#!/bin/sh\n[ \"$*\" = -V ] && exit\necho >> '{}/started'\necho '{says}' >&2\nexit 255\n",
        dir.display()
    );
    std::fs::write(&path, does).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let machine = Machine::new("Server", "far");
    let list = dir.join("machines.json");
    let ssh = Arc::new(move || Command::new(&path));
    Way::Far(Box::new(Finder::with(
        machine,
        list,
        ssh,
        Patience::default(),
    )))
}

fn perform(wb: &Entity<Workbench>, cx: &mut VisualTestContext, action: Action) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let calls = l.model.perform(action);
            l.send_all(calls);
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_machine_out_of_reach_is_tried_again_by_a_click_and_by_nothing_else(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let way = refused_by_ssh(dir.path());
    let started = || {
        let all = std::fs::read_to_string(dir.path().join("started"));
        all.unwrap_or_default().lines().count()
    };
    let (wb, cx) = open_live(cx);
    wb.update_in(cx, |t, w, cx| {
        let run = run_connection(way, w, cx);
        t._tasks.push(run);
    });
    cx.run_until_parked();
    let says = |cx: &mut VisualTestContext| {
        wb.update(cx, |t, _| {
            let no = t.live_ref().unwrap().model.unreachable();
            no.map(|no| (no.why(), no.offers()))
        })
    };
    let out_of_reach = Some(("Can't reach Server.".into(), Some(Press::TryAgain)));
    assert_eq!(says(cx), out_of_reach);
    assert_eq!(started(), 1);

    cx.executor().advance_clock(Duration::from_secs(600));
    cx.run_until_parked();
    assert_eq!(started(), 1, "nobody clicked");

    perform(&wb, cx, Action::RestartDaemon(Press::TryAgain));
    assert_eq!(started(), 2);
    assert_eq!(says(cx), out_of_reach);
    cx.executor().advance_clock(Duration::from_secs(600));
    cx.run_until_parked();
    assert_eq!(started(), 2, "one click, one try");
}

#[gpui::test]
fn a_folder_of_another_machine_is_not_looked_for_on_this_one(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update_in(cx, |t, w, cx| {
        t.folder_picker = || panic!("the folder picker opened");
        t.with_live(w, cx, |l| l.model.is_of_far_machine("Server"));
        t.pick_project(w, cx);
    });
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        let said = &t.live_ref().unwrap().model.status;
        assert_eq!(said, "The folders are on Server: type the path.");
    });
    perform(&wb, cx, Action::AddByPath);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let model = &mut l.model;
            assert_eq!(model.path_input.text, "", "no folder of this machine");
            model.home = Some("/home/me".into());
            model.path_input.set("~/app");
            let asked = model.key("enter");
            let path = |call: &Call| match call {
                Call::ProjectAdd { path, .. } => Some(path.clone()),
                _ => None,
            };
            assert_eq!(asked.iter().find_map(path).as_deref(), Some("~/app"));
        });
    });
}
