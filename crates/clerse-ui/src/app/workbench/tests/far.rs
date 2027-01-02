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

struct FarDaemon {
    dir: tempfile::TempDir,
}

impl FarDaemon {
    fn new() -> FarDaemon {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().display();
        let list = json!({"version": 1, "machines": [{"name": "Server", "ssh": "far"}]});
        std::fs::write(dir.path().join("machines.json"), list.to_string()).unwrap();
        let made = Command::new("mkfifo").arg(dir.path().join("line")).status();
        assert!(made.unwrap().success());
        let key = json!({"clerse_bridge": 1, "release": "0.2.7", "key": "00"});
        let version = json!({"version": "0.2.7", "protocol": clerse_protocol::PROTOCOL,
            "started_at": 5, "pid": 1, "machine": {"id": "a".repeat(32)}});
        let ssh = format!(
            r#"#!/bin/sh
[ "$*" = -V ] && exit
echo >> '{at}/started'
if [ -e '{at}/refuses' ]; then
  echo 'ssh: connect to host far port 22: Connection refused' >&2
  exit 255
fi
echo '{key}'
read -r asked
id=${{asked#*'"id":'}}
echo '{{"id":'"${{id%%[,\}}]*}}"',"result":{version}}}'
read -r _ < '{at}/line'
"#
        );
        let path = dir.path().join("ssh");
        std::fs::write(&path, ssh).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        FarDaemon { dir }
    }

    fn way(&self) -> Way {
        let path = self.dir.path().join("ssh");
        Way::Far(Box::new(Finder::with(
            Machine::new("Server", "far"),
            self.dir.path().join("machines.json"),
            Arc::new(move || Command::new(&path)),
            Patience::default(),
        )))
    }

    fn refuses(&self, refuses: bool) {
        let mark = self.dir.path().join("refuses");
        match refuses {
            true => std::fs::write(mark, "").unwrap(),
            false => std::fs::remove_file(mark).unwrap(),
        }
    }

    fn loses_the_line(&self) {
        std::fs::write(self.dir.path().join("line"), "\n").unwrap();
    }

    fn started(&self) -> usize {
        let all = std::fs::read_to_string(self.dir.path().join("started"));
        all.unwrap_or_default().lines().count()
    }
}

fn is_connected(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.connected)
}

fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<(String, Option<Press>)> {
    wb.read_with(cx, |t, _| {
        let no = t.live_ref().unwrap().model.unreachable();
        no.map(|no| (no.why(), no.offers()))
    })
}

fn connects<'a>(
    far: &FarDaemon,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    let (wb, cx) = open_live(cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.connected = false;
            l.model.is_of_far_machine("Server");
        });
        let run = run_connection(far.way(), w, cx);
        t._tasks.push(run);
    });
    cx.run_until_parked();
    assert!(is_connected(&wb, cx));
    (wb, cx)
}

async fn loses_it(far: &FarDaemon, wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let started = far.started();
    far.loses_the_line();
    let is_lost = |t: &mut Workbench, _: &mut Context<_>| {
        !t.live_ref().unwrap().model.connected || far.started() > started
    };
    cx.condition(wb, is_lost).await;
    cx.run_until_parked();
}

fn a_click_reconnects(far: &FarDaemon, wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let started = far.started();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let out_of_reach = Some(("Can't reach Server.".into(), Some(Press::TryAgain)));
    assert_eq!(says(wb, cx), out_of_reach);
    cx.executor().advance_clock(Duration::from_secs(600));
    cx.run_until_parked();
    assert_eq!((says(wb, cx), far.started()), (out_of_reach, started));
    perform(wb, cx, Action::RestartDaemon(Press::TryAgain));
    assert!(is_connected(wb, cx));
    assert_eq!((says(wb, cx), far.started()), (None, started + 1));
}

#[gpui::test]
async fn a_lost_machine_that_refuses_at_once_says_so_and_a_click_reconnects(
    cx: &mut TestAppContext,
) {
    let far = FarDaemon::new();
    let (wb, cx) = connects(&far, cx);
    far.refuses(true);
    loses_it(&far, &wb, cx).await;
    assert_eq!(far.started(), 2, "one new try by itself");
    assert!(!is_connected(&wb, cx));
    far.refuses(false);
    a_click_reconnects(&far, &wb, cx);
}

#[gpui::test]
async fn a_machine_lost_twice_in_a_minute_says_so_and_a_click_reconnects(cx: &mut TestAppContext) {
    let far = FarDaemon::new();
    let (wb, cx) = connects(&far, cx);
    loses_it(&far, &wb, cx).await;
    assert!(is_connected(&wb, cx), "the first loss is mended by itself");
    assert_eq!(far.started(), 2);
    loses_it(&far, &wb, cx).await;
    assert!(!is_connected(&wb, cx));
    assert_eq!(far.started(), 2, "and the second is not");
    a_click_reconnects(&far, &wb, cx);
}

#[gpui::test]
fn a_file_that_a_far_chat_names_is_not_read_here_and_not_sent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("id_ed25519");
    std::fs::write(&file, "a key of this laptop").unwrap();
    for path in [file, dir.path().join("not-here")] {
        let (wb, cx) = open_live(cx);
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| l.model.is_of_far_machine("Server"));
        });
        tool_ran(&wb, cx, "t0", "Read", json!({"file_path": path}));
        draw(cx);
        sent(&wb, cx);
        wb.update(cx, |t, cx| {
            let l = t.live_ref().unwrap();
            let at = l.node_of_item.iter().filter(|(_, n)| **n == 2);
            t.cursor = at.map(|(k, _)| *k).min_by_key(|k| k.1);
            t.pin_file(cx);
        });
        cx.run_until_parked();
        let calls = sent(&wb, cx);
        assert!(calls.is_empty(), "{calls:?}");
        wb.read_with(cx, |t, _| {
            let said = &t.live_ref().unwrap().model.status;
            assert_eq!(said, "This file is on Server.");
        });
    }
}

#[gpui::test]
fn a_settings_folder_of_a_far_account_is_not_looked_for_here(cx: &mut TestAppContext) {
    use crate::hub::live::{Click, open_settings};
    use crate::hub::model::{AccountField, Section};
    for is_far in [false, true] {
        let (wb, cx) = open_live(cx);
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                if is_far {
                    l.model.is_of_far_machine("Server");
                }
                l.model.view = View::Menu;
                open_settings(&mut l.model.menu, Some(Section::Usage));
            });
            t.menu_click(Click::AccountField(AccountField::Folder), w, cx);
        });
        let ways: [&dyn Fn(&mut Model); 2] =
            [&|m| assert!(m.menu_paste("/not/on/this/disk")), &|m| {
                drop(m.key("x"));
            }];
        for way in ways {
            let form = wb.update(cx, |t, _| {
                let model = &mut t.live_mut().unwrap().model;
                way(model);
                format!("{:?}", model.menu.sheet.adding)
            });
            let is_new = format!("is_new: {}", !is_far);
            assert!(form.contains(&is_new), "{form}");
        }
    }
}

/// A path of a chat comes into these only as `FileAt::Here` or from `on_this_disk`.
const TOUCH_THE_DISK: [(&str, &str); 18] = [
    ("src/app/ui_map.rs", "the map of the window, for tests"),
    ("src/args.rs", "the folder named at the start"),
    ("src/main.rs", "the socket of a tape"),
    (
        "model/src/app/client.rs",
        "socket, key and log of the daemon here",
    ),
    ("model/src/app/gpu.rs", "drivers of this machine"),
    ("model/src/app/machines.rs", "the list of machines"),
    ("model/src/app/prefs.rs", "the settings of the app"),
    ("model/src/app/stats.rs", "its own numbers"),
    ("model/src/app/unsent.rs", "texts not yet sent"),
    (
        "model/src/state/copy.rs",
        "texts put away before they are erased",
    ),
    ("model/src/app/client/remote.rs", "ssh"),
    (
        "model/src/hub/picker.rs",
        "yazi, for a folder of this machine",
    ),
    (
        "src/app/workbench/routing.rs",
        "the system's dialog, the same",
    ),
    (
        "model/src/chat/attach.rs",
        "what the user dropped, pasted or picked",
    ),
    (
        "model/src/state/keys.rs",
        "the settings folder of an account here",
    ),
    (
        "model/src/viewer/copy_folder.rs",
        "the branch of a copy here",
    ),
    ("model/src/viewer/on_disk.rs", "the file of a card here"),
    ("model/src/viewer/rights.rs", "its rights"),
];

#[test]
fn no_other_file_of_the_app_touches_the_disk() {
    const WAYS: [&str; 12] = [
        "std::fs",
        "File::open",
        "OpenOptions",
        ".exists()",
        ".is_dir()",
        ".is_file()",
        ".metadata()",
        "canonicalize(",
        "read_dir(",
        "Command::new",
        "directories: true",
        "reveal_path",
    ];
    fn look(top: &Path, folder: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(top).unwrap().to_str().unwrap().to_owned();
            let is_of_tests = ["tests", "tests.rs", "lib.rs", "test_support.rs"];
            if is_of_tests.iter().any(|end| path.ends_with(end)) {
                continue;
            }
            if path.is_dir() {
                look(top, &path, found);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("\nmod tests {").next().unwrap();
            if WAYS.iter().any(|way| code.contains(way)) {
                found.push(name);
            }
        }
    }
    let top = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = vec![];
    for folder in ["src", "model/src"] {
        look(top, &top.join(folder), &mut found);
    }
    found.sort_unstable();
    let mut known = TOUCH_THE_DISK.map(|(file, _)| file);
    known.sort_unstable();
    assert_eq!(found, known);
}
