use super::*;
use crate::agents::{finished, started};
use crate::harness::assistant_text_line;

const ERASED: &str = "The wiped chat cannot come back: it was erased for good.";

async fn erase_now(c: &mut Client, node: i64) -> Value {
    let now = json!({"node_id": node, "now": true});
    c.ask("chat.wipe", now).await
}

fn done(trashed: u32, stays: &[(&str, bool)]) -> Value {
    let mut done = json!({"log_emptied": true, "old_words_gone": true,
        "sessions_trashed": trashed, "sessions_left": stays.len()});
    if !stays.is_empty() {
        let named = |&(why, tried_again)| json!({"why": why, "tried_again": tried_again});
        done["stays"] = stays.iter().map(named).collect();
    }
    done
}

fn files_with(env: &Env, word: &str) -> Vec<String> {
    let data = env.dir.path().join("data");
    let mut files = names_in(&data);
    files.retain(|file| {
        let path = data.join(file);
        let bytes = if path.is_file() {
            std::fs::read(path).unwrap()
        } else {
            vec![]
        };
        bytes.windows(word.len()).any(|at| at == word.as_bytes())
    });
    files
}

fn assert_no_word_is_left(env: &Env) {
    for word in [RARE, "Harbour"] {
        assert_eq!(files_with(env, word), Vec::<String>::new(), "{word}");
    }
}

async fn world_with_an_agent() -> World {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, lines: &[String]| {
        let path = dir.path().join(name);
        std::fs::write(&path, lines.join("\n")).unwrap();
        path.display().to_string()
    };
    let rare = |line: String| line.replace("Compute 12*13", RARE).replace("156", RARE);
    let lines = [started(), finished()].concat().into_iter().map(rare);
    let first = write("first.ndjson", &lines.collect::<Vec<_>>());
    let says = [init_line(), assistant_text_line("ok"), result_line("ok")];
    let forked = write("forked.ndjson", &says);
    let extra = format!("FAKE_CLAUDE_UUIDS=1 FAKE_CLAUDE_RESUMED_FIXTURE='{forked}'");
    world_in(Env::build(dir, &first, &extra).await).await
}

async fn ask_beside(w: &mut World, question: &str) -> String {
    let ask = json!({"node_id": w.last, "prompt": question});
    let aside = w.c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    w.c.aside_done(aside).await;
    let session = "SELECT claude_session_id FROM asides WHERE id = ?1";
    w.env.db().value(session, [aside])
}

#[tokio::test]
async fn wipe_now_leaves_no_word() {
    let mut w = world_with_an_agent().await;
    let side_question = ask_beside(&mut w, RARE).await;
    let on_disk = OnDisk::of(&mut w).await;
    on_disk.write();
    let its_file = format!("{side_question}.jsonl");
    std::fs::write(on_disk.project.join(&its_file), SAID).unwrap();
    assert!(!files_with(&w.env, RARE).is_empty());
    let chats_process = fake_pids(&w.env)[1];
    assert!(!is_dead(chats_process), "it is kept for the next message");

    let wiped = erase_now(&mut w.c, w.last).await;
    let heir = wiped["heir_id"].as_i64().unwrap();
    let wipe = &wiped["wipe_id"];
    let whole = json!({"wipe_id": wipe, "heir_id": heir, "erased": done(2, &[])});
    assert_eq!(wiped, whole);
    assert_no_word_is_left(&w.env);
    assert!(is_dead(chats_process));
    let chats_file = format!("{}.jsonl", on_disk.chat);
    let mut in_the_trash = vec![on_disk.chat.clone(), chats_file, its_file];
    in_the_trash.sort();
    assert_eq!(
        names_in(&w.env.dir.path().join("Trash/files")),
        in_the_trash
    );
    let left = [on_disk.branch.clone(), format!("{}.jsonl", on_disk.branch)];
    assert_eq!(names_in(&on_disk.project), left);
    assert_eq!(sessions_to_move(&w), Vec::<String>::new());

    let after = seen(&mut w.c, w.pid).await;
    let nodes = ids(&after["node.list"], "id");
    assert!(!nodes.contains(&w.chat) && !nodes.contains(&w.last));
    assert_eq!(node(&after, heir)["status"], "draft");
    let branch = &node(&after, w.branch)["content"];
    assert_eq!(branch["detached_from"], heir);
    assert_eq!(branch["text"], "another way");
    let card = &after["view.list"][0];
    assert_eq!(
        (&card["id"], &card["node_id"]),
        (&json!(w.card), &json!(heir))
    );
    assert_eq!(card["item"]["text"], "x");
    let sections = json!([section(heir, w.branch)]);
    assert_eq!(after["canvas.get"]["sections"], sections);
}

#[tokio::test]
async fn wipe_now_takes_the_window_along() {
    let mut w = world_with_uuids().await;
    let chat = w.c.new_chat(w.pid).await;
    w.c.turn(chat, "Lagoon").await;
    w.c.parked().await;
    let whole = json!({"node_id": chat, "keep_window": false, "now": true});
    let wiped = w.c.ask("chat.wipe", whole).await;
    let no_folder = done(0, &[("other", true)]);
    assert_eq!(wiped["erased"], no_folder, "its project has no folder yet");
    assert_eq!(files_with(&w.env, "Lagoon"), Vec::<String>::new());
    let shown = seen(&mut w.c, w.pid).await;
    let chats = ids(&shown["canvas.chats"]["chats"], "chat_id");
    for gone in [chat, wiped["heir_id"].as_i64().unwrap()] {
        assert!(!ids(&shown["node.list"], "id").contains(&gone));
        assert!(!chats.contains(&gone));
    }
}

#[tokio::test]
async fn each_wipe_tells_the_canvas_the_chat_stood_on_and_no_other() {
    for (keep_window, now) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut w = world().await;
        let second = second_canvas(&mut w).await;
        let [chat, stays] = [w.c.new_chat(w.pid).await, w.c.new_chat(w.pid).await];
        for shown in [chat, stays] {
            let show = json!({"project_id": second, "node_id": shown});
            w.c.call("canvas.show", show).await;
        }
        let mut other = listener(&w.env, w.pid).await;
        let before = w.env.db().events("canvas_chats_updated").len();
        let wipe = json!({"node_id": chat, "keep_window": keep_window, "now": now});
        let wiped = w.c.ask("chat.wipe", wipe).await;
        let case = format!("keep_window: {keep_window}, now: {now}");
        assert_eq!(wiped["erased"].is_object(), now, "{case}");

        let canvas = w.c.ask("canvas.chats", json!({"project_id": second})).await;
        let told = told(&mut other, "canvas_chats_updated").await;
        assert_eq!(told["canvas"], canvas, "{case}");
        let left = ids(&canvas["chats"], "chat_id");
        assert!(left.contains(&stays) && !left.contains(&chat), "{case}");
        let after = w.env.db().events("canvas_chats_updated").len();
        assert_eq!(after - before, 1, "{case}");
    }
}

#[tokio::test]
async fn wipe_now_has_no_undo() {
    let mut w = world().await;
    let wiped = erase_now(&mut w.c, w.chat).await;
    for restarts in [false, true] {
        if restarts {
            w.env.restart().await;
            w.c = listener(&w.env, w.pid).await;
        }
        assert_eq!(waiting(&mut w.c).await, json!([]), "restarts: {restarts}");
        let undo = json!({"wipe_id": wiped["wipe_id"]});
        let no = w.c.try_ask("chat.unwipe", undo).await;
        let refused = ("bad_request".into(), ERASED.into());
        assert_eq!(no.unwrap_err(), refused, "restarts: {restarts}");
    }
}

#[tokio::test]
async fn wipe_now_names_what_is_not_done() {
    for lacks in ["a trash", "an idle log", "the mark"] {
        let mut w = world_with_uuids().await;
        let on_disk = OnDisk::of(&mut w).await;
        on_disk.write();
        let trash = w.env.dir.path().join("Trash");
        let other = w.env.db();
        let mut expected = done(1, &[]);
        match lacks {
            "a trash" => {
                std::fs::write(&trash, "no folder").unwrap();
                expected = done(0, &[("other", true)]);
            }
            "an idle log" => {
                other.run("BEGIN");
                other.value::<i64>("SELECT count(*) FROM nodes", []);
                expected["log_emptied"] = json!(false);
            }
            _ => {
                other.run("DELETE FROM settings WHERE key = 'old_words_gone'");
                expected["old_words_gone"] = json!(false);
            }
        }
        let wiped = erase_now(&mut w.c, w.chat).await;
        assert_eq!(wiped["erased"], expected, "without {lacks}");
        let words = "SELECT count(*) FROM nodes WHERE content_json LIKE '%zanzibar%'";
        assert_eq!(w.env.db().value::<i64>(words, []), 0, "without {lacks}");
        assert_eq!(waiting(&mut w.c).await, json!([]), "without {lacks}");
        if lacks == "a trash" {
            assert_whole(&on_disk.project, &on_disk.chat);
            assert_eq!(sessions_to_move(&w), [&*on_disk.chat]);
            std::fs::remove_file(&trash).unwrap();
        }
        if lacks == "an idle log" {
            assert_eq!(files_with(&w.env, RARE), ["clerse.db-wal"]);
        }
        drop(other);

        w.env.restart().await;
        assert_no_word_is_left(&w.env);
        on_disk.assert_only_the_chats_are_in_the_trash(&w);
        let mark = "SELECT count(*) FROM settings WHERE key = 'old_words_gone'";
        assert_eq!(w.env.db().value::<i64>(mark, []), 1);
    }
}

#[tokio::test]
async fn wipe_now_leaves_a_needed_session() {
    let mut w = world_with_uuids().await;
    let on_disk = OnDisk::of(&mut w).await;
    on_disk.write();
    draft_below(&mut w.c, w.pid, w.last).await;
    let wiped = erase_now(&mut w.c, w.chat).await;
    assert_eq!(wiped["erased"], done(0, &[("needed", true)]));
    assert_no_word_is_left(&w.env);
    assert_whole(&on_disk.project, &on_disk.chat);
    assert_eq!(sessions_to_move(&w), [&*on_disk.chat]);
}

#[tokio::test]
async fn wipe_now_tells_each_changed_card_once_and_logs_no_word() {
    let mut w = world().await;
    let versions = "UPDATE views SET item_json = json_set(item_json, '$.versions', json_array(?2))
        WHERE id = ?1";
    assert_eq!(w.env.db().change(versions, (w.card, RARE)), 1);
    let mut other = listener(&w.env, w.pid).await;
    let wiped = erase_now(&mut w.c, w.chat).await;
    let (wipe, heir) = (&wiped["wipe_id"], &wiped["heir_id"]);
    let event = json!({"event": "chat_wiped", "wipe_id": wipe, "project_id": w.pid,
        "node_id": w.chat, "heir_id": heir, "undone": false, "chats": [w.branch, heir],
        "canvases": [w.pid]});
    assert_eq!(told(&mut other, "chat_wiped").await, event);
    let cards = views_told_before(&mut other, "canvas_chats_updated").await;
    assert_eq!(json!(cards), json!(views(&mut w.c, w.pid).await));
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["node_id"], *heir);
    assert_eq!(cards[0]["item"].get("versions"), None);

    assert_eq!(w.env.db().events("chat_wiped").len(), 1);
    let logged = "SELECT payload_json FROM events";
    for (payload,) in w.env.db().rows::<(String,)>(logged, []) {
        for word in [RARE, "Harbour"] {
            assert!(!payload.contains(word), "{payload}");
        }
    }
}

#[tokio::test]
async fn wipe_now_tells_the_cards_that_show_the_chat_with_what_they_keep() {
    let mut s = shown_elsewhere().await;
    s.w.card(s.w.reply, None, s.diff.clone()).await;
    let mut other = listener(&s.w.env, s.w.pid).await;
    erase_now(&mut s.w.c, s.w.chat).await;
    let mut told = views_told_before(&mut other, "canvas_chats_updated").await;
    assert_eq!(told, views(&mut s.w.c, s.w.pid).await);
    told.retain(|card| card["item"]["kind"] != "figure");
    assert_eq!(told.len(), 4);
    s.assert_have_content(&told);
}

async fn refuses_both_ways(c: &mut Client, pid: i64, node: i64) {
    let why = refused(c, pid, node).await;
    assert_eq!(refused_now(c, pid, node).await, why);
}

async fn refused_now(c: &mut Client, pid: i64, node: i64) -> (String, String) {
    let before = seen(c, pid).await;
    let now = json!({"node_id": node, "now": true});
    let no = c.try_ask("chat.wipe", now).await;
    assert_eq!(seen(c, pid).await, before);
    assert_eq!(waiting(c).await, json!([]));
    no.unwrap_err()
}

#[tokio::test]
async fn wipe_now_refuses_as_wipe_does() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, chat) = c.setup(&env.proj()).await;
    c.start(chat, "write").await.unwrap();
    c.control_request().await;
    refuses_both_ways(&mut c, pid, chat).await;
    let runs = c.call("daemon.version", json!({})).await["turns"].clone();
    assert_eq!(runs, 1, "the reply goes on");

    let (_env, mut c, reply) = in_background(&[]).await;
    turn_is_over(&mut c).await;
    let agent = agents(&mut c, reply).await.remove(0);
    refuses_both_ways(&mut c, agent.project_id, reply).await;
    let [task, _] = chat_of(&mut c, agent.id).await;
    refuses_both_ways(&mut c, agent.project_id, task.id).await;

    let mut w = world().await;
    runs_a_command(&w.env, w.pid, w.chat, w.branch);
    refuses_both_ways(&mut w.c, w.pid, w.branch).await;
    let session = sid_of(&w.c.nodes(w.pid).await, w.last);
    let terminal = Terminal::start();
    let login = w.env.dir.path().to_owned();
    write_open(&login, 7, &terminal.has_open(&session).to_string());
    refuses_both_ways(&mut w.c, w.pid, w.chat).await;
    std::fs::remove_dir_all(login.join("sessions")).unwrap();

    std::fs::write(login.join("sessions"), "no folder").unwrap();
    let (code, why) = refused_now(&mut w.c, w.pid, w.chat).await;
    assert_eq!(code, "busy");
    assert!(why.contains("cannot be told whether"), "{why}");
    assert!(!files_with(&w.env, RARE).is_empty());
    std::fs::remove_file(login.join("sessions")).unwrap();
    let no_uuid = done(0, &[("other", false)]);
    assert_eq!(erase_now(&mut w.c, w.chat).await["erased"], no_uuid);
}
