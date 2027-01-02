use super::far::{FarDaemon, is_connected, perform, says};
use super::*;
use crate::app::client::remote::{Finder, Patience};
use crate::app::machines::Machine;
use crate::chat::connection::{Way, run_connection};
use crate::hub::live::Action;
use crate::state::no_daemon::Press;
use clerse_protocol::PROTOCOL;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

const TEN_MINUTES: Duration = Duration::from_secs(600);
const BUSY: &str = r#"{"clerse_install":1,"is":"busy","work":{"turns":1}}"#;
const DONE: &str = r#"{"clerse_install":1,"is":"done"}"#;

struct Installs {
    far: FarDaemon,
}

impl Installs {
    fn new() -> Installs {
        let far = FarDaemon::new();
        let at = far.path("");
        let at = at.display();
        let ssh = format!(
            r#"#!/bin/sh
for last; do :; done
case "$last" in
  *clerse_looked*|*clerse_copied*|*clerse_placed*) HOME='{at}/home' exec sh -c "$last" ;;
  *'clerse-daemon" install'*)
    echo "$last" >> '{at}/installs'
    echo > '{at}/installed'
    cat '{at}/installer'
    exit ;;
esac
[ "$*" = -V ] || [ -e '{at}/installed' ] || exit 127
exec '{at}/ssh' "$@"
"#
        );
        std::fs::create_dir(far.path("home")).unwrap();
        std::fs::create_dir(far.path("programs")).unwrap();
        std::fs::copy("/usr/bin/true", far.path("programs/clerse-daemon")).unwrap();
        let path = far.path("ssh-that-installs");
        std::fs::write(&path, ssh).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        Installs { far }
    }

    fn says(&self, line: &str) {
        std::fs::write(self.far.path("installer"), format!("{line}\n")).unwrap();
    }

    fn has_daemon(&self, was: &str, is: &str) {
        let ssh = std::fs::read_to_string(self.far.path("ssh")).unwrap();
        assert!(ssh.contains(was), "{was}");
        std::fs::write(self.far.path("ssh"), ssh.replace(was, is)).unwrap();
        std::fs::write(self.far.path("installed"), "").unwrap();
    }

    fn commands(&self) -> Vec<String> {
        let all = std::fs::read_to_string(self.far.path("installs"));
        all.unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn way(&self) -> Way {
        let path: PathBuf = self.far.path("ssh-that-installs");
        let finder = Finder::with(
            Machine::new("Server", "far"),
            self.far.path("machines.json"),
            Arc::new(move || Command::new(&path)),
            Patience::default(),
        );
        Way::Far(Box::new(
            finder.that_installs_from(self.far.path("programs")),
        ))
    }

    fn window<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Workbench>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        let (wb, cx) = open_live(cx);
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.connected = false;
                l.model.is_of_far_machine("Server");
            });
            let run = run_connection(self.way(), w, cx);
            t._tasks.push(run);
        });
        cx.run_until_parked();
        (wb, cx)
    }
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

fn works(wb: &Entity<Workbench>, cx: &mut VisualTestContext, running_since: Option<i64>) {
    let event = Event::ProjectActivity {
        project_id: 1,
        running_since,
    };
    wb.update_in(cx, |t, w, cx| {
        t.hear(w, cx, [Incoming::msg(ServerMsg::event(event))]);
    });
    cx.run_until_parked();
}

fn later(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(TEN_MINUTES);
    cx.run_until_parked();
}

#[gpui::test]
fn clerse_is_put_on_a_machine_after_a_click_and_not_before(cx: &mut TestAppContext) {
    let far = Installs::new();
    far.says(DONE);
    let (wb, cx) = far.window(cx);
    let (why, offers) = says(&wb, cx).expect("it asks");
    assert!(why.starts_with("Clerse is not on Server yet."), "{why}");
    assert_eq!(offers, Some(Press::Install));
    later(cx);
    assert!(!far.far.path("home/.local").exists(), "nobody clicked");

    perform(&wb, cx, Action::RestartDaemon(Press::Install));
    assert!(is_connected(&wb, cx), "{:?}", says(&wb, cx));
    assert_eq!(far.commands().len(), 1);
    assert!(far.far.path("home/.local/lib/clerse").exists());
}

#[gpui::test]
fn an_update_that_waits_says_so_and_comes_when_the_reply_ends(cx: &mut TestAppContext) {
    let far = Installs::new();
    far.has_daemon("0.2.7", "0.0.1");
    far.says(BUSY);
    let (wb, cx) = far.window(cx);
    assert!(
        is_connected(&wb, cx),
        "an older release of the same protocol will do"
    );
    assert_eq!(status(&wb, cx), "An update waits: 1 reply runs.");
    assert_eq!(far.commands().len(), 1);
    later(cx);
    assert_eq!(far.commands().len(), 2, "every ten minutes");

    works(&wb, cx, Some(5));
    assert_eq!(far.commands().len(), 2, "not at a start");
    far.says(DONE);
    works(&wb, cx, None);
    assert_eq!(far.commands().len(), 3, "as soon as the reply ends");
    later(cx);
    assert_eq!(far.commands().len(), 3, "and never again");
    assert!(
        far.commands()
            .iter()
            .all(|command| !command.contains("--force"))
    );
}

#[gpui::test]
fn an_older_protocol_that_works_is_ended_only_by_a_click(cx: &mut TestAppContext) {
    let far = Installs::new();
    let of = |protocol: u32| format!("\"protocol\":{protocol}");
    far.has_daemon(&of(PROTOCOL), &of(PROTOCOL - 1));
    far.says(BUSY);
    let (wb, cx) = far.window(cx);
    assert_eq!(says(&wb, cx).unwrap().1, Some(Press::RestartNow));
    later(cx);
    assert_eq!(far.commands().len(), 2, "it looks again by itself");
    assert!(
        far.commands()
            .iter()
            .all(|command| !command.contains("--force"))
    );

    far.has_daemon(&of(PROTOCOL - 1), &of(PROTOCOL));
    far.says(DONE);
    perform(&wb, cx, Action::RestartDaemon(Press::RestartNow));
    assert!(is_connected(&wb, cx), "{:?}", says(&wb, cx));
    assert!(far.commands()[2].contains("--force"));
}
