use crate::harness::*;
use crate::once::{Asked, ID, is_again, is_error, is_new};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clerse_protocol::{ErrorCode, Event, Outcome};
use serde_json::{Value, json};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PIECE: usize = 262_144;
const CLIENT: &str = "5f0c00000000000000000000000000e1";

fn id(n: u32) -> String {
    format!("{n:032x}")
}

fn pattern(bytes: usize) -> Vec<u8> {
    (0..bytes).map(|i| (i * 31 + i / 251) as u8).collect()
}

fn code<T: std::fmt::Debug>(answer: Result<T, (String, String)>) -> String {
    answer.unwrap_err().0
}

fn names_in(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return vec![];
    };
    let mut names: Vec<_> = entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

impl Env {
    fn uploads(&self) -> PathBuf {
        self.dir.path().join("data/uploads")
    }

    async fn client_with(&self, more: Value) -> Client {
        let mut c = self.stranger().await;
        let mut who = json!({"key": self.key()});
        (who.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        c.first = Some(c.ask("daemon.version", who).await);
        c
    }

    async fn at_proj(&self) -> (Client, i64, PathBuf) {
        let mut c = self.client().await;
        let proj = self.proj().canonicalize().unwrap();
        let (project, _) = c.setup(&proj).await;
        (c, project, proj)
    }
}

impl Client {
    async fn read_piece(
        &mut self,
        project: i64,
        path: &str,
        more: Value,
    ) -> Result<Value, (String, String)> {
        let mut asked = json!({"project_id": project, "path": path, "from": 0, "most": PIECE});
        (asked.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        self.try_ask("file.read", asked).await
    }

    async fn mark(&mut self, project: i64, path: &str) -> String {
        let read = self.read_piece(project, path, json!({})).await.unwrap();
        read["mark"].as_str().unwrap().to_owned()
    }

    async fn upload(&mut self, upload: &str, bytes: &[u8]) {
        let begin = json!({"upload": upload, "bytes": bytes.len()});
        assert_eq!(self.ask("upload.begin", begin).await, json!({"have": 0}));
        for (i, piece) in bytes.chunks(PIECE).enumerate() {
            let from = i * PIECE;
            let piece_ = json!({"upload": upload, "from": from, "data": STANDARD.encode(piece)});
            let have = json!({"have": from + piece.len()});
            assert_eq!(self.ask("upload.piece", piece_).await, have);
        }
    }

    async fn save(
        &mut self,
        project: i64,
        path: &str,
        text: &str,
        mark: &str,
    ) -> Result<Value, (String, String)> {
        self.upload(&id(900), text.as_bytes()).await;
        let save = json!({"project_id": project, "path": path, "upload": id(900), "mark": mark});
        self.try_ask("file.save", save).await
    }
}

#[tokio::test]
async fn a_folder_is_listed_with_folders_first_and_says_what_is_hidden_only_when_asked() {
    let env = Env::new("allow").await;
    let (mut c, _, proj) = env.at_proj().await;
    std::fs::create_dir(proj.join("src")).unwrap();
    std::fs::create_dir(proj.join("docs")).unwrap();
    std::fs::write(proj.join("a.md"), "").unwrap();
    std::fs::write(proj.join(".env"), "").unwrap();
    symlink("src", proj.join("to-src")).unwrap();
    symlink("nowhere", proj.join("lost")).unwrap();
    symlink(&proj, env.dir.path().join("link")).unwrap();

    let listed = c
        .ask("dir.list", json!({"path": env.dir.path().join("link")}))
        .await;
    let mut all = json!({
        "path": proj, "parent": proj.parent().unwrap(), "truncated": false,
        "entries": [
            {"name": "docs", "is_dir": true},
            {"name": "src", "is_dir": true},
            {"name": "to-src", "is_dir": true, "is_link": true},
            {"name": "a.md", "is_dir": false},
            {"name": "lost", "is_dir": false, "is_link": true},
        ],
    });
    assert_eq!(listed, all);
    let hidden = json!({"path": proj, "hidden": true});
    let env_file = json!({"name": ".env", "is_dir": false});
    (all["entries"].as_array_mut().unwrap()).insert(3, env_file);
    assert_eq!(c.ask("dir.list", hidden).await, all);

    let home = c.ask("dir.list", json!({})).await;
    assert!(Path::new(home["path"].as_str().unwrap()).is_absolute());
    for path in [
        json!("proj"),
        json!(proj.join("a.md")),
        json!(proj.join("no")),
    ] {
        let refused = c.try_ask("dir.list", json!({"path": path})).await;
        assert_eq!(code(refused), "bad_request", "{path}");
    }
}

#[tokio::test]
async fn of_a_folder_with_very_many_names_the_first_2000_are_listed() {
    let env = Env::new("allow").await;
    let (mut c, _, proj) = env.at_proj().await;
    for n in 0..2_001 {
        std::fs::write(proj.join(format!("f{n:04}")), "").unwrap();
    }
    std::fs::create_dir(proj.join("z")).unwrap();
    let listed = c.ask("dir.list", json!({"path": proj})).await;
    let entries = listed["entries"].as_array().unwrap();
    assert_eq!((entries.len(), &listed["truncated"]), (2_000, &json!(true)));
    assert_eq!(entries[0]["name"], "z");
    assert_eq!(entries[1_999]["name"], "f1998");
}

#[tokio::test]
async fn a_file_is_read_in_pieces_to_the_byte() {
    let env = Env::new("allow").await;
    let (mut c, project, proj) = env.at_proj().await;
    for bytes in [0, 2, 700_000, 3_000_000] {
        let want = pattern(bytes);
        std::fs::write(proj.join("a.bin"), &want).unwrap();
        let (mut read, mut mark) = (vec![], Value::Null);
        loop {
            let mut next = json!({"from": read.len(), "most": 200_000});
            if !mark.is_null() {
                next["mark"] = mark.clone();
            }
            let piece = c.read_piece(project, "a.bin", next).await.unwrap();
            assert_eq!(piece["path"], json!(proj.join("a.bin")));
            assert_eq!(
                (&piece["bytes"], &piece["from"]),
                (&json!(bytes), &json!(read.len()))
            );
            assert!(mark.is_null() || mark == piece["mark"]);
            mark = piece["mark"].clone();
            read.extend(STANDARD.decode(piece["data"].as_str().unwrap()).unwrap());
            if read.len() == bytes {
                break;
            }
        }
        assert!(read == want, "{bytes}");
        let same = json!({"unless": mark});
        let same = c.read_piece(project, "a.bin", same).await.unwrap();
        assert_eq!(same, json!({"same": true}));
        let past = c
            .read_piece(project, "a.bin", json!({"from": bytes + 1}))
            .await;
        assert_eq!(code(past), "bad_request");
    }
    for most in [0, PIECE + 1] {
        let wrong = c.read_piece(project, "a.bin", json!({"most": most})).await;
        assert_eq!(code(wrong), "bad_request");
    }
    let too_large = std::fs::File::create(proj.join("large")).unwrap();
    too_large.set_len(20 * 1024 * 1024 + 1).unwrap();
    let refused = c.read_piece(project, "large", json!({})).await.unwrap_err();
    assert_eq!(refused.0, "bad_request");
    assert!(refused.1.contains("20971521"), "{}", refused.1);
    let gone = c.read_piece(project, "gone", json!({})).await;
    assert_eq!(code(gone), "not_found");
}

#[tokio::test]
async fn a_piece_of_a_file_that_changed_since_the_first_one_is_not_given() {
    let env = Env::new("allow").await;
    let (mut c, project, proj) = env.at_proj().await;
    std::fs::write(proj.join("a.md"), "one").unwrap();
    let mark = c.mark(project, "a.md").await;
    std::fs::write(proj.join("a.md"), "two").unwrap();
    let next = c
        .read_piece(project, "a.md", json!({"from": 1, "mark": mark}))
        .await;
    assert_eq!(code(next), "conflict");
    let new = c.read_piece(project, "a.md", json!({"unless": mark})).await;
    assert_eq!(new.unwrap()["data"], STANDARD.encode("two"));
}

const ACL: &str = "system.posix_acl_access";

fn access_list() -> Vec<u8> {
    const NOBODY: u32 = u32::MAX;
    let entries = [
        (1u16, 6u16, NOBODY),
        (2, 6, 1234),
        (4, 0, NOBODY),
        (16, 6, NOBODY),
        (32, 0, NOBODY),
    ];
    let mut acl = 2u32.to_le_bytes().to_vec();
    for (tag, may, who) in entries {
        acl.extend(tag.to_le_bytes());
        acl.extend(may.to_le_bytes());
        acl.extend(who.to_le_bytes());
    }
    acl
}

#[tokio::test]
async fn a_saved_file_has_the_new_text_and_keeps_its_mode_and_access_list() {
    let env = Env::new("allow").await;
    let (mut c, project, proj) = env.at_proj().await;
    let file = proj.join("a.md");
    std::fs::write(&file, "one").unwrap();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o640)).unwrap();
    let none = rustix::fs::XattrFlags::empty();
    rustix::fs::setxattr(&file, ACL, &access_list(), none).unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions();
    symlink("a.md", proj.join("link.md")).unwrap();

    let mark = c.mark(project, "a.md").await;
    let saved = c.save(project, "link.md", "two", &mark).await.unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions(), mode);
    let mut acl = vec![0; 1024];
    let bytes = rustix::fs::getxattr(&file, ACL, &mut acl[..]).unwrap();
    assert_eq!(acl[..bytes], access_list());
    assert!(proj.join("link.md").is_symlink());
    assert_eq!(names_in(&proj), ["a.md", "link.md"]);
    assert_eq!(names_in(&env.uploads()), [""; 0], "it is used up");

    let unless = json!({"unless": saved["mark"]});
    let same = c.read_piece(project, "a.md", unless).await.unwrap();
    assert_eq!(same, json!({"same": true}));
}

#[tokio::test]
async fn a_file_that_changed_meanwhile_or_may_not_be_written_is_not_saved() {
    let env = Env::new("allow").await;
    let (mut c, project, proj) = env.at_proj().await;
    let file = proj.join("a.md");
    std::fs::write(&file, "one").unwrap();
    let mark = c.mark(project, "a.md").await;
    std::fs::write(&file, "two").unwrap();
    let saved = c.save(project, "a.md", "mine", &mark).await;
    assert_eq!(code(saved), "conflict");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    assert_eq!(names_in(&env.uploads()), [""; 0], "it is used up");

    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o440)).unwrap();
    let mark = c.mark(project, "a.md").await;
    c.save(project, "a.md", "mine", &mark).await.unwrap_err();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");

    std::fs::remove_file(&file).unwrap();
    let gone = c.save(project, "a.md", "mine", &mark).await;
    assert_eq!(code(gone), "not_found");
    assert_eq!(names_in(&proj), [""; 0], "nothing is made or left beside");

    std::fs::write(&file, "x".repeat(1024 * 1024 + 1)).unwrap();
    let mark = c.mark(project, "a.md").await;
    let too_large = c.save(project, "a.md", "mine", &mark).await;
    assert_eq!(code(too_large), "bad_request");
    std::fs::write(&file, "small").unwrap();
    let mark = c.mark(project, "a.md").await;
    let too_much = "x".repeat(1024 * 1024 + 1);
    let too_large = c.save(project, "a.md", &too_much, &mark).await;
    assert_eq!(code(too_large), "bad_request");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "small");
}

#[tokio::test]
async fn of_two_who_save_the_same_state_at_once_one_is_told_of_a_conflict() {
    let env = Env::new("allow").await;
    let (mut a, project, proj) = env.at_proj().await;
    let mut b = env.client().await;
    std::fs::write(proj.join("a.md"), "start").unwrap();
    for n in 0..20 {
        let mark = a.mark(project, "a.md").await;
        let (mine, yours) = (format!("a{n}"), format!("b{n}"));
        let (x, y) = tokio::join!(
            a.save(project, "a.md", &mine, &mark),
            b.save(project, "a.md", &yours, &mark)
        );
        let (won, lost) = if x.is_ok() { (mine, y) } else { (yours, x) };
        assert_eq!(code(lost), "conflict");
        assert_eq!(std::fs::read_to_string(proj.join("a.md")).unwrap(), won);
    }
}

#[tokio::test]
async fn a_file_outside_the_project_is_neither_read_nor_saved() {
    let env = Env::new("allow").await;
    let (mut c, project, proj) = env.at_proj().await;
    let root = proj.parent().unwrap().to_owned();
    let out = root.join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("secret"), "secret").unwrap();
    std::fs::write(proj.join("a.md"), "inside").unwrap();
    std::fs::create_dir(proj.join("sub")).unwrap();
    symlink(out.join("secret"), proj.join("link")).unwrap();
    symlink("../out/secret", proj.join("near")).unwrap();
    symlink(&out, proj.join("folder")).unwrap();
    symlink("loop", proj.join("loop")).unwrap();
    let fifo = std::process::Command::new("mkfifo")
        .arg(proj.join("fifo"))
        .status();
    assert!(fifo.unwrap().success());

    let whole = out.join("secret");
    let mark = c.mark(project, "sub/../a.md").await;
    for path in [
        whole.to_str().unwrap(),
        "../out/secret",
        "sub/../../out/secret",
        "link",
        "near",
        "folder/secret",
        "loop",
        "fifo",
        "sub",
        "/etc/hostname",
    ] {
        let read = c.read_piece(project, path, json!({})).await;
        assert_eq!(code(read), "not_allowed", "{path}");
        let saved = c.save(project, path, "mine", &mark).await;
        assert_eq!(code(saved), "not_allowed", "{path}");
    }
    assert_eq!(std::fs::read_to_string(whole).unwrap(), "secret");
    assert_eq!(names_in(&out), ["secret"]);
}

#[tokio::test]
async fn the_daemons_data_and_a_login_folder_are_never_read_also_inside_a_project() {
    let env = Env::new("allow").await;
    let (mut c, _, proj) = env.at_proj().await;
    let root = proj.parent().unwrap().to_owned();
    let login = proj.join("login");
    std::fs::create_dir(&login).unwrap();
    std::fs::write(login.join("x"), "x").unwrap();
    std::fs::write(proj.join("a.md"), "a").unwrap();
    symlink("login/x", proj.join("link")).unwrap();
    let project = c.ask("project.add", json!({"path": root})).await["id"]
        .as_i64()
        .unwrap();
    c.mark(project, "proj/login/x").await;
    let login = json!({"account_id": 1, "config_dir": login});
    c.ask("account.update", login).await;
    for path in ["data/clerse.db", "proj/login/x", "proj/link"] {
        let read = c.read_piece(project, path, json!({})).await;
        assert_eq!(code(read), "not_allowed", "{path}");
    }
    c.mark(project, "proj/a.md").await;
}

#[tokio::test]
async fn a_folder_that_is_exchanged_for_a_link_again_and_again_never_leads_out() {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let env = Env::new("allow").await;
    let (mut c, project, proj) = env.at_proj().await;
    let root = proj.parent().unwrap().to_owned();
    for (folder, text) in [(proj.join("sub"), "inside"), (root.join("out"), "secret")] {
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.md"), text).unwrap();
    }
    symlink(root.join("out"), proj.join("other")).unwrap();
    let end = Arc::new(AtomicBool::new(false));
    let exchange = {
        let (end, sub, other) = (end.clone(), proj.join("sub"), proj.join("other"));
        std::thread::spawn(move || {
            while !end.load(Ordering::Relaxed) {
                renameat_with(CWD, &sub, CWD, &other, RenameFlags::EXCHANGE).unwrap();
            }
        })
    };
    let mut codes = vec![];
    let mut inside = 0;
    for _ in 0..500 {
        match c.read_piece(project, "sub/a.md", json!({})).await {
            Ok(read) if read["data"] == STANDARD.encode("inside") => {
                inside += 1;
                let mark = read["mark"].as_str().unwrap();
                let _ = c.save(project, "sub/a.md", "inside", mark).await;
            }
            Ok(read) => panic!("it led out: {read}"),
            Err((code, _)) => codes.push(code),
        }
    }
    end.store(true, Ordering::Relaxed);
    exchange.join().unwrap();
    assert!(inside > 0 && !codes.is_empty(), "{inside} {}", codes.len());
    codes.sort();
    codes.dedup();
    assert_eq!(codes, ["not_allowed"]);
    let secret = std::fs::read_to_string(root.join("out/a.md")).unwrap();
    assert_eq!(
        (secret.as_str(), names_in(&root.join("out")).len()),
        ("secret", 1)
    );
}

#[tokio::test]
async fn a_repo_of_a_chat_and_the_file_of_a_standing_card_can_be_read_and_their_neighbours_not() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let beside = env.dir.path().canonicalize().unwrap();
    for folder in ["repo", "notes"] {
        std::fs::create_dir(beside.join(folder)).unwrap();
        std::fs::write(beside.join(folder).join("a.md"), folder).unwrap();
        std::fs::write(beside.join(folder).join("b.md"), folder).unwrap();
    }
    symlink("b.md", beside.join("notes/link.md")).unwrap();
    let path = |name: &str| beside.join(name).to_str().unwrap().to_owned();
    let refused = async |c: &mut Client, name: &str| {
        let read = c.read_piece(project, &path(name), json!({})).await;
        assert_eq!(code(read), "not_allowed", "{name}");
    };
    refused(&mut c, "repo/a.md").await;
    c.ask("repo.add", json!({"node_id": root, "path": path("repo")}))
        .await;
    c.mark(project, &path("repo/a.md")).await;

    refused(&mut c, "notes/a.md").await;
    let mut cards = vec![];
    for name in ["notes/a.md", "notes/link.md"] {
        let item = json!({"kind": "file", "title": name, "path": path(name)});
        let card = json!({"project_id": project, "item": item});
        cards.push(c.ask("view.create", card).await["id"].clone());
    }
    let mark = c.mark(project, &path("notes/a.md")).await;
    c.save(project, &path("notes/a.md"), "new", &mark)
        .await
        .unwrap();
    refused(&mut c, "notes/b.md").await;
    refused(&mut c, "notes/link.md").await;
    let close = json!({"view_id": cards[0], "state": "closed"});
    c.ask("view.update", close).await;
    refused(&mut c, "notes/a.md").await;
}

#[tokio::test]
async fn a_picture_arrives_whole_in_pieces_and_goes_with_a_message() {
    let env = Env::new("attach").await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let picture = pattern(3_000_001);
    c.upload(&id(1), &picture).await;
    c.upload(&id(2), "né €".as_bytes()).await;
    let attachments = json!([
        {"kind": "image", "name": "p.png", "media_type": "image/png", "data": "", "upload": id(1)},
        {"kind": "file", "name": "a.txt", "data": "", "upload": id(2)},
    ]);
    let (asked, _) = c
        .turn_with(root, "look", json!({"attachments": attachments}))
        .await;
    assert_eq!(names_in(&env.uploads()), [""; 0], "they are used up");
    let nodes = c.nodes(project).await;
    let files = &nodes
        .iter()
        .find(|n| n.id == asked)
        .unwrap()
        .content
        .attachments;
    assert_eq!((files[0].size, files[1].size), (3_000_001, 7));
    let stored = c.ask("attachment.get", json!({"id": files[1].id})).await;
    assert_eq!(stored["data"], "né €");
    let stored = c.ask("attachment.get", json!({"id": files[0].id})).await;
    assert!(stored["data"] == STANDARD.encode(&picture));

    let mut read = vec![];
    while read.len() < picture.len() {
        let next = json!({"attachment_id": files[0].id, "from": read.len(), "most": 250_001});
        let piece = c.ask("picture.read", next).await;
        assert_eq!(
            (&piece["bytes"], &piece["from"]),
            (&json!(3_000_001), &json!(read.len()))
        );
        read.extend(STANDARD.decode(piece["data"].as_str().unwrap()).unwrap());
    }
    assert!(read == picture);
    for (asked, want) in [
        (
            json!({"attachment_id": files[1].id, "from": 0, "most": 1}),
            "not_found",
        ),
        (
            json!({"attachment_id": 9999, "from": 0, "most": 1}),
            "not_found",
        ),
        (
            json!({"attachment_id": files[0].id, "view_id": 1, "from": 0, "most": 1}),
            "bad_request",
        ),
        (json!({"from": 0, "most": 1}), "bad_request"),
        (
            json!({"attachment_id": files[0].id, "from": 3_000_002, "most": 1}),
            "bad_request",
        ),
        (
            json!({"attachment_id": files[0].id, "from": u64::MAX, "most": 1}),
            "bad_request",
        ),
        (
            json!({"attachment_id": files[0].id, "from": 0, "most": 0}),
            "bad_request",
        ),
    ] {
        let refused = c.try_ask("picture.read", asked.clone()).await;
        assert_eq!(code(refused), want, "{asked}");
    }
}

#[tokio::test]
async fn a_message_with_half_an_upload_is_not_stored_and_can_be_sent_once_it_is_whole() {
    let env = Env::new("attach").await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let begin = json!({"upload": id(1), "bytes": 4});
    c.ask("upload.begin", begin.clone()).await;
    let half = json!({"upload": id(1), "from": 0, "data": STANDARD.encode("ab")});
    c.ask("upload.piece", half).await;
    let file = json!([{"kind": "file", "name": "a.txt", "data": "", "upload": id(1)}]);
    let other = json!([{"kind": "file", "name": "a.txt", "data": "", "upload": id(2)}]);
    let prompt = json!({"node_id": root, "text": "later"});
    let prompt = c.ask("inbox.save", prompt).await;
    let calls = |files: &Value| {
        let (sent, text) = (json!({"node_id": root, "attachments": files}), "hi");
        let mut with = [sent.clone(), sent.clone(), sent];
        with[0]["prompt"] = json!(text);
        (with[1]["text"], with[2]["text"]) = (json!(text), json!(text));
        let [send, post, save] = with;
        let (id, version) = (&prompt["id"], &prompt["version"]);
        let edit = json!({"saved_prompt_id": id, "version": version, "attachments": files});
        [
            ("turn.send", send),
            ("message.post", post),
            ("inbox.save", save),
            ("inbox.update", edit),
        ]
    };
    let before = c.nodes(project).await;
    for (method, params) in calls(&file).into_iter().chain(calls(&other)) {
        let refused = c.try_ask(method, params).await;
        assert_eq!(code(refused), "no_upload", "{method}");
    }
    assert_eq!(c.nodes(project).await, before);

    assert_eq!(c.ask("upload.begin", begin).await, json!({"have": 2}));
    let skips = json!({"upload": id(1), "from": 3, "data": STANDARD.encode("d")});
    assert_eq!(c.ask("upload.piece", skips).await, json!({"have": 2}));
    let too_much = json!({"upload": id(1), "from": 2, "data": STANDARD.encode("cde")});
    assert_eq!(
        code(c.try_ask("upload.piece", too_much).await),
        "bad_request"
    );
    let rest = json!({"upload": id(1), "from": 2, "data": STANDARD.encode("cd")});
    c.ask("upload.piece", rest).await;
    let [send, post, save, edit] = calls(&file);
    let mut blank = send.1.clone();
    blank["prompt"] = json!(" ");
    assert_eq!(code(c.try_ask(send.0, blank).await), "bad_request");
    for (i, (method, params)) in [save, edit, post].into_iter().enumerate() {
        if i > 0 {
            c.upload(&id(1), b"abcd").await;
        }
        c.ask(method, params).await;
        assert_eq!(names_in(&env.uploads()), [""; 0], "{method} used it up");
    }
}

#[tokio::test]
async fn a_cut_in_the_middle_leaves_nothing_of_an_upload() {
    let env = Env::new("allow").await;
    let mut cut = env.client().await;
    let mut stays = env.client().await;
    cut.ask("upload.begin", json!({"upload": id(1), "bytes": 1_000_000}))
        .await;
    let half = json!({"upload": id(1), "from": 0, "data": STANDARD.encode(pattern(PIECE))});
    cut.ask("upload.piece", half).await;
    assert_eq!(names_in(&env.uploads()).len(), 1);
    drop(cut);
    let gone = async {
        while !names_in(&env.uploads()).is_empty() {
            stays.ask("project.list", json!({})).await;
        }
    };
    tokio::time::timeout(WAIT, gone)
        .await
        .expect("the half upload goes");
}

#[tokio::test]
async fn the_same_app_goes_on_with_its_upload_after_a_cut_and_another_one_does_not_see_it() {
    let env = Env::new("allow").await;
    let mut c = env.client_with(json!({"client": CLIENT})).await;
    let begin = json!({"upload": id(1), "bytes": 4});
    c.ask("upload.begin", begin.clone()).await;
    let half = json!({"upload": id(1), "from": 0, "data": STANDARD.encode("ab")});
    c.ask("upload.piece", half).await;
    drop(c);
    let mut other = env.client().await;
    assert_eq!(
        other.ask("upload.begin", begin.clone()).await,
        json!({"have": 0})
    );
    other.ask("upload.drop", json!({"upload": id(1)})).await;
    let mut again = env.client_with(json!({"client": CLIENT})).await;
    assert_eq!(again.ask("upload.begin", begin).await, json!({"have": 2}));
    let other_size = json!({"upload": id(1), "bytes": 5});
    let refused = again.try_ask("upload.begin", other_size).await;
    assert_eq!(code(refused), "bad_request");
}

#[tokio::test]
async fn what_a_crash_left_of_an_upload_is_gone_after_the_next_start() {
    let mut env = Env::new("allow").await;
    env.daemon.take().unwrap().shutdown().await;
    std::fs::create_dir_all(env.uploads()).unwrap();
    std::fs::write(env.uploads().join("7"), "half").unwrap();
    env.start().await;
    assert_eq!(names_in(&env.uploads()), [""; 0]);
}

#[tokio::test]
async fn open_uploads_have_a_most_in_size_and_number_for_all_together() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let mut other = env.client().await;
    let begin = |n: u32, bytes: u64| json!({"upload": id(n), "bytes": bytes});
    const MB: u64 = 1024 * 1024;
    let too_large = c.try_ask("upload.begin", begin(1, 20 * MB + 1)).await;
    assert_eq!(code(too_large), "busy");
    for n in 1..=3 {
        c.ask("upload.begin", begin(n, 20 * MB)).await;
    }
    let too_much = other.try_ask("upload.begin", begin(4, 4 * MB + 1)).await;
    assert_eq!(code(too_much), "busy");
    other.ask("upload.begin", begin(4, 4 * MB)).await;
    for n in 1..=3 {
        c.ask("upload.drop", json!({"upload": id(n)})).await;
    }
    for n in 5..36 {
        c.ask("upload.begin", begin(n, 1)).await;
    }
    let too_many = other.try_ask("upload.begin", begin(36, 1)).await;
    assert_eq!(code(too_many), "busy");
    let piece = json!({"upload": id(4), "from": 0, "data": STANDARD.encode(pattern(PIECE + 1))});
    assert_eq!(
        code(other.try_ask("upload.piece", piece).await),
        "bad_request"
    );
    let unknown = json!({"upload": id(99), "from": 0, "data": ""});
    assert_eq!(
        code(other.try_ask("upload.piece", unknown).await),
        "no_upload"
    );
    assert_eq!(names_in(&env.uploads()).len(), 32);
}

#[tokio::test]
async fn a_permission_is_answered_within_a_second_while_a_large_upload_runs() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.ask("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let asked = c.control_request().await;
    let bytes = 30 * PIECE;
    c.ask("upload.begin", json!({"upload": id(1), "bytes": bytes}))
        .await;
    let data = STANDARD.encode(pattern(PIECE));
    let no = json!({"request_id": asked.request_id, "decision": "deny"});
    let mut lines = String::new();
    for n in 0..30 {
        if n == 15 {
            let no = json!({"id": 99, "method": "permission.respond", "params": no});
            lines += &format!("{no}\n");
        }
        let piece = json!({"upload": id(1), "from": n * PIECE, "data": data});
        let piece = json!({"id": 100 + n, "method": "upload.piece", "params": piece});
        lines += &format!("{piece}\n");
    }
    let since = Instant::now();
    let mut answer = c.raw(&lines).await;
    let mut pieces = 0;
    while answer.id != 99 {
        assert!(matches!(answer.outcome, Outcome::Result(_)), "{answer:?}");
        pieces += 1;
        answer = c.raw("").await;
    }
    assert!(
        since.elapsed() < Duration::from_secs(1),
        "{:?}",
        since.elapsed()
    );
    assert!(matches!(answer.outcome, Outcome::Result(_)), "{answer:?}");
    assert!(pieces < 30, "the upload still runs");
    while pieces < 30 {
        let piece = c.raw("").await;
        assert!(matches!(piece.outcome, Outcome::Result(_)), "{piece:?}");
        pieces += 1;
    }
    let begin = json!({"upload": id(1), "bytes": bytes});
    let mut have = c.ask("upload.begin", begin).await["have"].as_u64().unwrap() as usize;
    assert!(have >= PIECE, "{have}");
    while have < bytes {
        let piece = json!({"upload": id(1), "from": have, "data": data});
        have = c.ask("upload.piece", piece).await["have"].as_u64().unwrap() as usize;
    }
    assert_eq!(have, bytes);
}

#[tokio::test]
async fn a_lean_connection_gets_a_cards_picture_only_when_it_asks_and_a_change_keeps_it() {
    let env = Env::new("allow").await;
    let mut full = env.client().await;
    let mut lean = env.client_with(json!({"lean": true})).await;
    assert_eq!(lean.first.as_ref().unwrap()["lean"], true);
    let (project, _) = full.setup(&env.proj()).await;
    lean.ask("events.subscribe", json!({"project_id": project}))
        .await;
    let item = json!({"kind": "image", "title": "p", "media_type": "image/png", "data": PNG_B64});
    let whole = json!({"project_id": project, "item": item});
    let card = full.ask("view.create", whole.clone()).await;
    assert_eq!(card["item"], item);
    let left_out = json!({"kind": "image", "title": "p", "media_type": "image/png",
        "data_bytes": 8});
    let told = lean
        .wait_event(|e| matches!(e, Event::ViewUpdated { .. }))
        .await;
    assert_eq!(json!(told)["view"]["item"], left_out);
    let list = lean.ask("view.list", json!({"project_id": project})).await;
    assert_eq!(list[0]["item"], left_out);
    let made = lean.ask("view.create", whole).await;
    assert_eq!(made["item"], left_out);
    lean.ask("view.delete", json!({"view_id": made["id"]}))
        .await;
    let back = lean
        .ask("view.restore", json!({"view_id": made["id"]}))
        .await;
    assert_eq!(back["item"], left_out);

    let mut named = left_out.clone();
    named["title"] = json!("q");
    let change = json!({"view_id": card["id"], "item": named});
    assert_eq!(lean.ask("view.update", change).await["item"], named);
    let list = full.ask("view.list", json!({"project_id": project})).await;
    assert_eq!(
        (&list[0]["item"]["title"], &list[0]["item"]["data"]),
        (&json!("q"), &item["data"])
    );
    assert_eq!(list[0]["item"].get("data_bytes"), None);
    let read = json!({"view_id": card["id"], "from": 1, "most": 4});
    let read = lean.ask("picture.read", read).await;
    let png = STANDARD.decode(PNG_B64).unwrap();
    assert_eq!(
        read,
        json!({"bytes": 8, "from": 1, "data": STANDARD.encode(&png[1..5])})
    );

    let nothing_to_keep = json!({"project_id": project, "item": left_out});
    let refused = lean.try_ask("view.create", nothing_to_keep).await;
    assert_eq!(code(refused), "bad_request");
    let note = json!({"project_id": project, "item": {"kind": "note", "title": "n"}});
    let note = lean.ask("view.create", note).await["id"].clone();
    let read = json!({"view_id": note, "from": 0, "most": 4});
    assert_eq!(code(lean.try_ask("picture.read", read).await), "not_found");
}

#[tokio::test]
async fn a_file_is_saved_once_and_a_repeat_writes_nothing_over_what_came_after() {
    let env = Env::new("allow").await;
    let (_, project, proj) = env.at_proj().await;
    let mut c = env.client_with(json!({"client": CLIENT})).await;
    std::fs::write(proj.join("a.md"), "start").unwrap();
    let mark = c.mark(project, "a.md").await;
    let save = json!({"project_id": project, "path": "a.md", "upload": id(1), "mark": mark});
    let save = Asked::new(&c, ID, "file.save", save);
    is_error(&save.by(&mut c).await, ErrorCode::NoUpload, false);
    is_error(&save.by(&mut c).await, ErrorCode::NoUpload, false);
    c.upload(&id(1), b"mine").await;
    assert!(is_new(&save.by(&mut c).await)["mark"].is_string());
    std::fs::write(proj.join("a.md"), "theirs").unwrap();
    c.upload(&id(1), b"again").await;
    let mut other = env.client_with(json!({"client": CLIENT})).await;
    assert_eq!(is_again(&save.by(&mut other).await), &Value::Null);
    let now = std::fs::read_to_string(proj.join("a.md"));
    assert_eq!(now.unwrap(), "theirs");
}

#[tokio::test]
async fn a_repeated_message_gets_its_first_answer_and_uses_up_no_upload() {
    let env = Env::new("allow").await;
    let (mut c, _, _) = env.at_proj().await;
    let nodes = c.ask("project.list", json!({})).await;
    let project = nodes[0]["id"].as_i64().unwrap();
    let root = c.nodes(project).await[0].id;
    let mut c = env.client_with(json!({"client": CLIENT})).await;
    let file = json!([{"kind": "file", "name": "a.txt", "data": "", "upload": id(1)}]);
    let text = json!({"node_id": root, "text": "look", "attachments": file});
    for (nth, method) in (0..).zip(["inbox.save", "message.post"]) {
        let asked = Asked::new(&c, ID + nth, method, text.clone());
        is_error(&asked.by(&mut c).await, ErrorCode::NoUpload, false);
        c.upload(&id(1), b"hi").await;
        let made = is_new(&asked.by(&mut c).await)["id"].clone();
        assert_eq!(is_again(&asked.by(&mut c).await)["id"], made);
        c.upload(&id(1), b"ho").await;
        assert_eq!(is_again(&asked.by(&mut c).await)["id"], made);
        let begin = json!({"upload": id(1), "bytes": 2});
        assert_eq!(c.ask("upload.begin", begin).await, json!({"have": 2}));
        c.ask("upload.drop", json!({"upload": id(1)})).await;
    }
}

#[tokio::test]
async fn a_repeat_sends_no_picture_to_a_lean_connection() {
    let env = Env::new("allow").await;
    let (_, project, _) = env.at_proj().await;
    let mut c = env.client_with(json!({"lean": true})).await;
    let item = json!({"kind": "image", "title": "p", "media_type": "image/png", "data": PNG_B64});
    let view = json!({"project_id": project, "item": item});
    let view = Asked::new(&c, ID, "view.create", view);
    let first = is_new(&view.by(&mut c).await).clone();
    assert_eq!(first["item"].get("data"), None);
    assert_eq!(is_again(&view.by(&mut c).await), &first);
}
