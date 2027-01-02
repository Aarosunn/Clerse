use super::typing::{HALF_A_SECOND, cards_are_read, change, edit_at, notes_made, pass, says};
use super::*;
use crate::app::client::remote::{Finder, Met, Patience};
use crate::app::client::{Conn, Connection};
use crate::app::machines::Machine;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clerse_protocol::{
    Can, ErrorCode, Hex32, MachineId, Node, NodeId, NodeStatus, Outcome, RpcError,
};
use futures::executor::block_on_stream;
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

const LIMIT: Duration = Duration::from_secs(30);
const LOOKS_AGAIN: Duration = Duration::from_secs(5);
const INSTALLS: &str = "cd; mkdir -p .local/lib/clerse/0123456789abcdef && \
                        cd .local/lib/clerse && ln -s 0123456789abcdef current && \
                        ln -s /opt/clerse/clerse-daemon current/";

/// A machine with a real daemon. Its folder `at` has the same path as one of the laptop.
struct Server {
    far: clerse_far::Machine,
    list: tempfile::TempDir,
    laptop: tempfile::TempDir,
}

struct Line {
    conn: Conn,
    heard: Receiver<Incoming>,
}

impl Line {
    fn of((conn, said): Connection) -> Line {
        let (tx, heard) = channel();
        std::thread::spawn(move || block_on_stream(said).try_for_each(|said| tx.send(said)));
        Line { conn, heard }
    }

    fn ask(&mut self, call: Call) -> Value {
        let asked = self.conn.send(call).unwrap();
        loop {
            match self.heard.recv_timeout(LIMIT).expect("the daemon answers") {
                Incoming::Nodes(id, nodes) if id == asked => return json!(nodes),
                Incoming::Msg(said) => {
                    if let ServerMsg::Response(r) = *said
                        && r.id == asked
                    {
                        return match r.outcome {
                            Outcome::Result(v) => v,
                            Outcome::Error(e) => panic!("{e:?}"),
                        };
                    }
                }
                Incoming::Closed(why) => panic!("{why}"),
                _ => {}
            }
        }
    }
}

impl Server {
    fn new() -> Server {
        let server = Server {
            far: clerse_far::Machine::with_daemon("allow"),
            list: tempfile::tempdir().unwrap(),
            laptop: tempfile::tempdir_in("/tmp").unwrap(),
        };
        let list = json!({"version": 1, "machines": [{"name": "Server", "ssh": "far"}]});
        std::fs::write(server.list(), list.to_string()).unwrap();
        server.on(INSTALLS);
        server.on(&format!("mkdir -p '{}'", server.at().display()));
        server
    }

    fn list(&self) -> PathBuf {
        self.list.path().join("machines.json")
    }

    fn at(&self) -> &Path {
        self.laptop.path()
    }

    fn on(&self, command: &str) -> String {
        let mut ssh = self.far.ssh(self.far.at());
        let out = ssh.arg(command).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{command}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn there(&self, name: &str) -> String {
        self.on(&format!("cat '{}'", self.at().join(name).display()))
    }

    fn write_there(&self, name: &str, text: &str) {
        let to = self.at().join(name);
        self.on(&format!("printf %s '{text}' > '{}'", to.display()));
    }

    fn connects(&self) -> Line {
        let mut options: Vec<_> = (self.far.ssh(self.far.at()).get_args())
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(options.pop().as_deref(), Some("far".as_ref()));
        let ssh = move || {
            let mut ssh = Command::new("ssh");
            ssh.args(&options).env_remove("SSH_AUTH_SOCK");
            ssh
        };
        let machine = Machine::new("Server", "far");
        let mut finder = Finder::with(machine, self.list(), Arc::new(ssh), Patience::default());
        match finder.find() {
            Ok(connection) => Line::of(connection),
            Err(no) => panic!("no connection: {no:?}"),
        }
    }

    fn with_project(self) -> Server {
        let added = self.connects().ask(Call::ProjectAdd {
            path: self.at().display().to_string(),
            collection_id: None,
        });
        assert_eq!(added["id"], 1, "the id of the workspace of `live_model`");
        self
    }
}

struct Desk<'a> {
    wb: Entity<Workbench>,
    cx: &'a mut VisualTestContext,
    heard: Receiver<Incoming>,
}

impl<'a> Desk<'a> {
    fn of(server: &Server, (wb, cx): (Entity<Workbench>, &'a mut VisualTestContext)) -> Desk<'a> {
        let Line { conn, heard } = server.connects();
        wb.update_in(cx, |t, w, cx| {
            t.folder_picker = || panic!("a folder of this laptop is picked");
            t.with_live(w, cx, |l| {
                l.model.is_of_far_machine("Server");
                l.model.meet(conn.met.as_ref().expect("a far machine"));
                l.conn = Some(conn);
                l.dirty = true;
            });
        });
        let mut desk = Desk { wb, cx, heard };
        desk.goes_on();
        desk
    }

    fn with_card(server: &Server, name: &str, cx: &'a mut TestAppContext) -> Desk<'a> {
        let path = server.at().join(name).display().to_string();
        let (wb, cx) = open_card(server.at(), |_| dropped(&path), cx);
        cards_are_read(&wb, cx);
        wb.update(cx, |t, _| t.frozen_ms = Some(1000.));
        cx.update(|w, _| w.activate_window());
        Desk::of(server, (wb, cx))
    }

    fn goes_on(&mut self) {
        draw(self.cx);
        while let Ok(said) = self.heard.try_recv() {
            incoming(&self.wb, self.cx, said);
            draw(self.cx);
        }
    }

    fn until(&mut self, what: &str, is: impl Fn(&mut Desk<'a>) -> bool) {
        self.goes_on();
        while !is(self) {
            let said = self.heard.recv_timeout(LIMIT);
            let said = said.unwrap_or_else(|_| panic!("not {what}: {:?}", self.card()));
            incoming(&self.wb, self.cx, said);
            self.goes_on();
        }
    }

    fn card(&mut self) -> Option<Vec<String>> {
        self.cx.debug_bounds(CARD).map(|_| self.shows())
    }

    fn shows(&mut self) -> Vec<String> {
        rows_without_blanks(self.cx)
    }

    fn until_it_shows(&mut self, rows: &[&str]) {
        self.until(&format!("shown: {rows:?}"), |desk| desk.shows() == rows);
    }

    fn pass(&mut self, by: Duration) {
        pass(&self.wb, self.cx, by);
        self.goes_on();
    }

    fn nothing_is_unsaved(&mut self) -> bool {
        (self.wb).read_with(self.cx, |t, _| {
            t.live_ref().unwrap().model.typed_in_file(1).is_none()
        })
    }

    fn type_at(&mut self, letter: char, text: &str) {
        edit_at(self.cx, letter);
        self.cx.simulate_input(text);
    }

    fn sent(&mut self) -> Vec<Call> {
        let take = |t: &mut Workbench, _: &mut gpui::Context<_>| {
            std::mem::take(&mut t.live_mut().unwrap().outbox)
        };
        self.wb.update(self.cx, take)
    }
}

#[gpui::test]
fn a_card_of_a_server_shows_and_saves_its_file_and_not_the_one_of_the_same_path_here(
    cx: &mut TestAppContext,
) {
    let server = Server::new().with_project();
    let here = server.at().join("a.md");
    std::fs::write(&here, "laptop **Quick** secret").unwrap();
    server.write_there("a.md", "server **Zebra** word");
    let mut desk = Desk::with_card(&server, "a.md", cx);
    desk.until_it_shows(&["serverZebraword"]);
    desk.type_at('Z', "Y");
    desk.pass(HALF_A_SECOND);
    desk.until("saved", Desk::nothing_is_unsaved);
    assert_eq!(server.there("a.md"), "server **ZYebra** word");
    let on_the_laptop = std::fs::read_to_string(&here).unwrap();
    assert_eq!(on_the_laptop, "laptop **Quick** secret");
    let all = server.on(&format!("ls -A '{}'", server.at().display()));
    assert_eq!(all, "a.md\n", "nothing is left beside the file");
}

#[gpui::test]
fn a_card_of_a_server_shows_a_change_there_and_says_why_it_cannot(cx: &mut TestAppContext) {
    let server = Server::new().with_project();
    std::fs::write(server.at().join("a.md"), "of the laptop").unwrap();
    server.write_there("a.md", "one");
    let mut desk = Desk::with_card(&server, "a.md", cx);
    desk.until_it_shows(&["one"]);
    server.write_there("a.md", "one more");
    desk.pass(LOOKS_AGAIN);
    desk.until_it_shows(&["onemore"]);
    server.on(&format!("rm '{}'", server.at().join("a.md").display()));
    desk.pass(LOOKS_AGAIN);
    desk.until_it_shows(&["Notlive:thefileisgone", "1**Quick**words"]);
}

#[gpui::test]
fn a_file_of_a_server_changed_meanwhile_is_merged_or_asked_about(cx: &mut TestAppContext) {
    let server = Server::new().with_project();
    server.write_there("a.md", "first\n\n**Zebra** word");
    let mut desk = Desk::with_card(&server, "a.md", cx);
    desk.until_it_shows(&["first", "Zebraword"]);
    desk.type_at('Z', "Y");
    server.write_there("a.md", "by another\n\n**Zebra** word");
    desk.pass(HALF_A_SECOND);
    desk.until("saved", Desk::nothing_is_unsaved);
    let both = "by another\n\n**ZYebra** word";
    assert_eq!(server.there("a.md"), both);
    desk.cx.simulate_keystrokes("escape");
    desk.pass(LOOKS_AGAIN);
    desk.until_it_shows(&["byanother", "ZYebraword"]);

    desk.sent();
    desk.type_at('Z', "X");
    let theirs = "by another\n\n**Zoo** word";
    server.write_there("a.md", theirs);
    desk.pass(HALF_A_SECOND);
    desk.until("kept", Desk::nothing_is_unsaved);
    assert_eq!(server.there("a.md"), theirs, "nothing is overwritten");
    let notes = notes_made(&desk.sent());
    assert_eq!(notes, ["by another\n\n**ZXYebra** word"]);
}

fn noise() -> Vec<u8> {
    let mut state = 1u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbImage::from_fn(600, 500, |_, _| image::Rgb([next(), next(), next()]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

#[gpui::test]
fn a_picture_dropped_for_a_server_arrives_whole_and_in_pieces(cx: &mut TestAppContext) {
    let server = Server::new().with_project();
    let chat = server.connects().ask(Call::BranchCreate {
        project_id: 1,
        parent_id: None,
        message_id: None,
        options: Default::default(),
        repos: None,
    });
    let chat: NodeId = serde_json::from_value(chat["id"].clone()).unwrap();
    let picture = noise();
    assert!(picture.len() > 600_000);
    let file = server.at().join("noise.png");
    std::fs::write(&file, &picture).unwrap();

    let mut desk = Desk::of(&server, open_live(cx));
    desk.wb.update_in(desk.cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.send_all(vec![Call::NodeList { project_id: 1 }]);
        });
    });
    desk.until("the chat", |desk| {
        let node = |t: &Workbench, _: &gpui::App| t.live_ref().unwrap().model.nodes[0].status;
        desk.wb.read_with(desk.cx, node) == NodeStatus::Draft
    });
    desk.sent();
    desk.wb.update_in(desk.cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.select(Some(chat)));
        t.attach_paths(std::slice::from_ref(&file), false, w, cx);
    });
    desk.goes_on();
    desk.wb
        .update_in(desk.cx, |t, w, cx| t.on_submit("what is it?".into(), w, cx));
    desk.until("the message", |desk| {
        (desk.wb).read_with(desk.cx, |t, _| t.live_ref().unwrap().model.nodes.len() > 1)
    });
    let sent = desk.sent();
    let pieces: Vec<_> = (sent.iter())
        .filter_map(|call| match call {
            Call::UploadPiece { from, data, .. } => Some((*from, STANDARD.decode(data).unwrap())),
            _ => None,
        })
        .collect();
    assert!(pieces.len() > 2, "{} pieces", pieces.len());
    assert!(pieces.iter().all(|(_, piece)| piece.len() <= 256 * 1024));
    let whole: Vec<_> = pieces.into_iter().flat_map(|(_, piece)| piece).collect();
    assert!(whole == picture, "the pieces make the picture");

    let mut other = server.connects();
    let nodes = other.ask(Call::NodeList { project_id: 1 });
    let nodes: Vec<Node> = serde_json::from_value(nodes).unwrap();
    let message = nodes.iter().find(|n| n.content.text == "what is it?");
    let stored = &message.expect("it is stored").content.attachments[0];
    assert_eq!(
        (&*stored.name, stored.size),
        ("noise.png", picture.len() as u64)
    );
    let stored = other.ask(Call::AttachmentGet { id: stored.id });
    assert!(stored["data"] == STANDARD.encode(&picture), "byte for byte");
}

#[gpui::test]
fn the_picture_of_a_card_of_a_server_is_read_in_pieces(cx: &mut TestAppContext) {
    let server = Server::new().with_project();
    let data = STANDARD.encode(noise());
    let mut item = dropped("noise.png");
    item.kind = ViewKind::Image;
    item.text = None;
    item.path = None;
    item.media_type = Some("image/png".into());
    item.data = Some(data.clone());
    let create = Call::ViewCreate {
        project_id: 1,
        node_id: None,
        linked_id: None,
        state: ViewState::Open,
        item,
    };
    server.connects().ask(create);
    let mut desk = Desk::of(&server, open_live(cx));
    desk.sent();
    desk.wb.update_in(desk.cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.send_all(vec![Call::ViewList { project_id: 1 }]);
        });
    });
    desk.until("the picture", |desk| {
        let has_it = |t: &Workbench, _: &gpui::App| {
            let views = &t.live_ref().unwrap().model.views;
            (views.iter()).any(|v| v.item.data.as_ref() == Some(&data))
        };
        desk.wb.read_with(desk.cx, has_it)
    });
    let is_piece = |c: &&Call| matches!(c, Call::PictureRead { .. });
    let pieces = desk.sent().iter().filter(is_piece).count();
    assert!(pieces > 2, "{pieces} pieces");
}

#[gpui::test]
fn a_folder_of_a_server_is_picked_in_its_own_folders(cx: &mut TestAppContext) {
    let server = Server::new();
    std::fs::create_dir(server.at().join("of-laptop")).unwrap();
    server.on("mkdir -p ~/work/app ~/.hidden; echo > ~/work/file");
    let mut desk = Desk::of(&server, open_live(cx));
    desk.cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    desk.wb.update_in(desk.cx, Workbench::pick_project);
    desk.until("the home folder", |desk| {
        desk.cx.debug_bounds("far-folder-work").is_some()
    });
    assert!(desk.cx.debug_bounds("far-folder-.hidden").is_none());
    click_on(desk.cx, "far-folder-work");
    desk.until("the folder in it", |desk| {
        desk.cx.debug_bounds("far-folder-app").is_some()
    });
    assert!(desk.cx.debug_bounds("far-folder-file").is_none());
    click_on(desk.cx, "far-folder-app");
    desk.until("an empty folder", |desk| {
        desk.cx.debug_bounds("far-folder-app").is_none()
    });
    desk.cx.simulate_keystrokes("enter");
    desk.until("the workspace", |desk| {
        desk.wb.read_with(desk.cx, |t, _| {
            let projects = &t.live_ref().unwrap().model.projects;
            projects.iter().any(|p| p.path == "/home/far/work/app")
        })
    });
}

fn meets(wb: &Entity<Workbench>, cx: &mut VisualTestContext, digit: &str) {
    let met = Met {
        machine: MachineId(Hex32::try_from(digit.repeat(32)).unwrap()),
        can: vec![Can::Files],
        at: None,
        clock_ahead: 0,
    };
    change(wb, cx, |m| {
        if m.is_of_this_machine() {
            m.is_of_far_machine("Server");
        }
        m.meet(&met);
    });
}

fn goes(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    cx.run_until_parked();
    let of_files = |c: &Call| {
        matches!(
            c,
            Call::UploadBegin { .. }
                | Call::UploadPiece { .. }
                | Call::FileRead { .. }
                | Call::FileSave { .. }
                | Call::TurnSend { .. }
                | Call::PermissionRespond { .. }
        )
    };
    let mut calls = wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox));
    calls.retain(of_files);
    calls
}

fn answers(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    answer: Result<Value, RpcError>,
) {
    comes(wb, cx, call, answer);
    cx.run_until_parked();
}

fn comes(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    answer: Result<Value, RpcError>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, answer);
            l.send_all(next);
        });
    });
}

fn have(call: &Call) -> Value {
    match call {
        Call::UploadBegin { .. } => json!({"have": 0}),
        Call::UploadPiece { from, data, .. } => {
            let bytes = STANDARD.decode(data).unwrap().len() as u64;
            json!({"have": from + bytes})
        }
        other => panic!("{other:?}"),
    }
}

fn sends_a_picture<'a>(
    bytes: &[u8],
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    meets(&wb, cx, "a");
    let picture = crate::chat::attach::image_input("a.png", "image/png", bytes).unwrap();
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.outbox.clear();
            l.send_all(vec![Call::TurnSend {
                node_id: 2,
                prompt: "look".into(),
                options: Default::default(),
                attachments: vec![picture],
                goes_on: true,
            }]);
        });
    });
    (wb, cx)
}

#[gpui::test]
fn a_permission_answer_waits_for_no_more_than_one_piece_of_an_upload(cx: &mut TestAppContext) {
    let bytes = vec![7; 3 * 1024 * 1024];
    let (wb, cx) = sends_a_picture(&bytes, cx);
    incoming(&wb, cx, request("r1", 1));
    let begin = goes(&wb, cx);
    assert!(
        matches!(begin[..], [Call::UploadBegin { .. }]),
        "the upload begins, and the message waits for it"
    );
    answers(&wb, cx, &begin[0], Ok(have(&begin[0])));
    let mut asked_at = None;
    for nth in 0.. {
        let pieces = goes(&wb, cx);
        if let [Call::TurnSend { attachments, .. }] = &pieces[..] {
            assert!(attachments[0].upload.is_some());
            break;
        }
        let [Call::UploadPiece { from, data, .. }] = &pieces[..] else {
            panic!("not one piece, but {} calls", pieces.len());
        };
        assert!(data.len() <= 4 * (256 * 1024usize).div_ceil(3));
        if nth == 3 {
            asked_at = Some(*from);
            wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    let answer = Call::PermissionRespond {
                        request_id: "r1".into(),
                        decision: Decision::Deny,
                        updated_input: None,
                        message: None,
                    };
                    l.send_all(vec![answer]);
                });
            });
            let next = goes(&wb, cx);
            assert!(
                matches!(next[..], [Call::PermissionRespond { .. }]),
                "it goes next, with one piece ahead of it"
            );
        }
        answers(&wb, cx, &pieces[0], Ok(have(&pieces[0])));
    }
    assert!(asked_at.is_some_and(|from| from < bytes.len() as u64 / 2));
}

#[gpui::test]
fn a_refused_upload_is_said_and_gives_the_message_back(cx: &mut TestAppContext) {
    let (wb, cx) = sends_a_picture(b"a picture", cx);
    let begin = goes(&wb, cx);
    assert!(matches!(begin[..], [Call::UploadBegin { .. }]), "{begin:?}");
    let why = "the disk is full. Free some space, then try again.";
    let full = RpcError::new(ErrorCode::Internal, why);
    answers(&wb, cx, &begin[0], Err(full));
    assert_eq!(
        goes(&wb, cx),
        [],
        "the message does not go without its picture"
    );
    let shown = says(&wb, cx);
    assert!(shown.to_lowercase().contains("the disk is full"), "{shown}");
    draw(cx);
    let (text, files) = wb.read_with(cx, |t, cx| {
        let input = t.input.read(cx);
        (
            input.text().to_string(),
            t.live_ref().unwrap().model.attachments.len(),
        )
    });
    assert_eq!((&*text, files), ("look", 1));
}

#[gpui::test]
fn a_message_whose_upload_is_forgotten_goes_again_once_with_its_upload(cx: &mut TestAppContext) {
    let (wb, cx) = sends_a_picture(b"a picture", cx);
    let forgotten = || RpcError::new(ErrorCode::NoUpload, "The file did not arrive whole.");
    let mut uploads = vec![];
    for _ in 0..2 {
        let begin = goes(&wb, cx);
        let [Call::UploadBegin { upload, .. }] = &begin[..] else {
            panic!("{begin:?}");
        };
        uploads.push(upload.clone());
        answers(&wb, cx, &begin[0], Ok(have(&begin[0])));
        let piece = goes(&wb, cx);
        answers(&wb, cx, &piece[0], Ok(have(&piece[0])));
        let message = goes(&wb, cx);
        let [Call::TurnSend { attachments, .. }] = &message[..] else {
            panic!("{message:?}");
        };
        assert_eq!(attachments[0].upload.as_ref(), Some(upload));
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let next = l.model.on_answer(0, &message[0], Err(forgotten()));
                l.send_all(next);
            });
        });
        cx.run_until_parked();
    }
    assert_eq!(uploads[0], uploads[1], "under the same id");
    assert_eq!(goes(&wb, cx), [], "not for ever");
    let text = wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string());
    assert_eq!(text, "look");
}

#[gpui::test]
fn an_answer_of_the_machine_before_is_not_shown_for_the_same_path_of_the_next(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md").display().to_string();
    std::fs::write(&path, "of the laptop").unwrap();
    let (wb, cx) = open_card(Path::new("/w"), |_| dropped(&path), cx);
    wb.update(cx, |t, _| t.frozen_ms = Some(1000.));
    goes(&wb, cx);
    meets(&wb, cx, "a");
    let of_a = goes(&wb, cx);
    assert!(matches!(of_a[..], [Call::FileRead { .. }]), "{of_a:?}");
    let text = |text: &str| {
        let data = STANDARD.encode(text);
        json!({"path": path, "mark": text, "bytes": text.len(), "from": 0, "data": data})
    };
    comes(&wb, cx, &of_a[0], Ok(text("of a")));
    meets(&wb, cx, "b");
    assert_eq!(
        rows_without_blanks(cx),
        ["1**Quick**words"],
        "no file is shown, but what the card held"
    );
    pass(&wb, cx, LOOKS_AGAIN);
    let of_b = goes(&wb, cx);
    answers(&wb, cx, &of_b[0], Ok(text("of b")));
    draw(cx);
    assert_eq!(rows_without_blanks(cx), ["ofb"]);
}

#[gpui::test]
fn a_message_brings_the_file_of_the_server_that_its_docked_card_shows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md").display().to_string();
    std::fs::write(&path, "of the laptop").unwrap();
    let (wb, cx) = open_live(cx);
    meets(&wb, cx, "a");
    let card = clerse_protocol::View {
        linked_id: Some(1),
        state: ViewState::Minimised,
        ..a_view(1, dropped(&path))
    };
    view_answer(&wb, cx, card);
    let asked = sent_from_the_reply(&wb, cx);
    let [look @ Call::FileRead { path: of, .. }] = &asked[..] else {
        panic!("the file of the server is asked for first: {asked:?}");
    };
    assert_eq!(*of, path);
    let text = "of the server";
    let piece = json!({
        "path": path, "mark": "m", "bytes": text.len(), "from": 0, "data": STANDARD.encode(text)
    });
    answers(&wb, cx, look, Ok(piece));
    let calls = sent_but_the_layout(&wb, cx);
    let [
        Call::ViewUpdate {
            item: Some(item), ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}");
    };
    assert_eq!(item.text.as_deref(), Some(text));
}

#[gpui::test]
fn a_sent_picture_of_a_server_is_read_in_pieces(cx: &mut TestAppContext) {
    let mut message = node(1, None, Role::User);
    message.content.attachments = vec![clerse_protocol::AttachmentRef {
        id: 7,
        kind: clerse_protocol::AttachmentKind::Image,
        name: "7.png".into(),
        media_type: Some("image/png".into()),
        size: 8,
        view_id: None,
    }];
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    meets(&wb, cx, "a");
    answers(
        &wb,
        cx,
        &Call::NodeList { project_id: 1 },
        Ok(json!([message, node(2, Some(1), Role::Assistant)])),
    );
    draw(cx);
    let picture = noise();
    let mut pieces = 0;
    let mut have = 0;
    while have < picture.len() {
        let calls = wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox));
        assert!(
            !calls
                .iter()
                .any(|c| matches!(c, Call::AttachmentGet { .. }))
        );
        let is_read = |c: &Call| matches!(c, Call::PictureRead { .. });
        let reads: Vec<_> = calls.into_iter().filter(is_read).collect();
        let [Call::PictureRead { from, most, .. }] = reads[..] else {
            panic!("{reads:?}");
        };
        assert_eq!(from, have as u64);
        let piece = &picture[have..picture.len().min(have + most as usize)];
        let data = STANDARD.encode(piece);
        let piece = json!({"bytes": picture.len(), "from": from, "data": data});
        have += data.len() / 4 * 3 - data.matches('=').count();
        answers(&wb, cx, &reads[0], Ok(piece));
        pieces += 1;
    }
    assert!(pieces > 2);
    draw(cx);
    let shown = wb.read_with(cx, |t, cx| t.pictures.read(cx).shown(7).is_some());
    assert!(shown);
}
