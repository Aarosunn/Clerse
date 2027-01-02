use super::*;

#[tokio::test]
async fn after_an_orderly_restart_the_numbers_go_on_and_nothing_is_lost() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    let view = note(&mut c, project, "before the end").await;
    env.restart().await;
    let mut c = env.client().await;
    let came = back(&mut c, since(project, &here)).await;
    assert_all_missed(&came);
    assert_eq!(came.told(), [format!("view_updated {view}")]);
    assert_ne!(came.answer.at.run, here.run);
    assert!(came.answer.at.n > here.n);
    let later = note(&mut c, project, "after the start").await;
    let came = back(&mut env.client().await, since(project, &here)).await;
    assert_eq!(
        came.told(),
        [view, later].map(|view| format!("view_updated {view}"))
    );
}

#[tokio::test]
async fn after_a_crash_all_is_read_anew_once() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    let mut crashed = env.as_after_a_crash();
    crashed.start().await;
    let came = back(&mut crashed.client().await, since(project, &here)).await;
    assert_eq!(came.answer.common, Some(CatchUp::Old));
    assert_eq!(came.answer.projects[0].is, CatchUp::Old);
    let came = back(&mut crashed.client().await, since(project, &came.answer.at)).await;
    assert_all_missed(&came);
}

const LEFT_OVER: &str = "
    UPDATE nodes SET status = 'streaming' WHERE id = :reply;
    INSERT INTO asides (id, project_id, node_id, status, question, content_json, created_at, updated_at)
        VALUES (70, :project, :reply, 'streaming', 'why', '{\"text\":\"\"}', 1, 1);
    INSERT INTO agents (id, project_id, chat_id, parent_node_id, tool_call_id, status, info_json, started_at)
        VALUES (71, :project, :chat, :reply, 'a', 'running', '{}', 1);
    INSERT INTO shells (id, project_id, chat_id, parent_node_id, tool_call_id, command, title, status, started_at)
        VALUES (72, :project, :chat, :reply, 's', 'sleep 9', '', 'running', 1);
    INSERT INTO messages (window_head, writer, text, created_at, changed_at)
        VALUES (:chat, 'owner', 'next', 1, 1);
    UPDATE schedules SET next_at = 1;
    UPDATE folder_answers SET unresolved = 1;
    DELETE FROM canvas_chats;";

#[tokio::test]
async fn what_a_start_alters_is_told() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    let reply = c.turn(chat, "one").await;
    c.parked().await;
    let tomorrow = clerse_now() + 24 * 60 * 60 * 1000;
    let once = json!({"node_id": chat, "text": "later", "when": {"kind": "once", "at": tomorrow}});
    c.ask("schedule.add", once).await;
    let no = json!({"project_id": project, "answer": "no"});
    c.ask("folder.answer", no).await;
    env.daemon.take().unwrap().shutdown().await;
    let last: i64 = env.db().value("SELECT max(last_n) FROM event_runs", []);
    let run: String = env.db().value(
        "SELECT run FROM event_runs WHERE last_n = (SELECT max(last_n) FROM event_runs)",
        [],
    );
    let here: Place = serde_json::from_value(json!({"run": run, "n": last})).unwrap();
    let ids = [(":project", project), (":chat", chat), (":reply", reply)];
    let left_over = ids.iter().fold(LEFT_OVER.to_owned(), |sql, (name, id)| {
        sql.replace(name, &id.to_string())
    });
    env.db().run(&left_over);
    env.start().await;

    let came = back(&mut env.client().await, since(project, &here)).await;
    assert_all_missed(&came);
    let mut told = came.told();
    let mut wanted = vec![
        "aside_updated 70".to_owned(),
        "agent_updated 71".to_owned(),
        "shell_updated 72".to_owned(),
        "schedules_updated".to_owned(),
        format!("node_updated {reply}"),
        format!("project_activity {project}"),
        format!("chat_inbox_updated {chat}"),
        format!("canvas_chats_updated {project}"),
        format!("folder_answered {project}"),
    ];
    told.sort();
    wanted.sort();
    assert_eq!(told, wanted);
    for as_it_is_now in [
        "daemon_restarted",
        "\"paused\":\"restart\"",
        "\"missed_at\":1",
        "\"status\":\"stopped\"",
    ] {
        assert!(came.lines.contains(as_it_is_now), "{as_it_is_now}");
    }
}

#[tokio::test]
async fn a_change_whose_row_cannot_be_written_is_read_anew_also_after_a_restart() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    let here = stands_at(&env).await;
    env.db().refuse("INSERT ON event_changes");
    note(&mut c, project, "no room").await;
    env.db().stop_refusing();
    let after = stands_at(&env).await;
    for restarts in [false, true] {
        if restarts {
            env.restart().await;
        }
        let came = back(&mut env.client().await, since(project, &here)).await;
        assert_eq!(came.answer.projects[0].is, CatchUp::Old, "{restarts}");
        let came = back(&mut env.client().await, since(project, &after)).await;
        assert_all_missed(&came);
    }
}

#[tokio::test]
async fn rows_of_things_long_gone_go_and_older_places_are_too_old() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    let [stays, goes] = [
        note(&mut c, project, "stays").await,
        note(&mut c, project, "goes").await,
    ];
    let before = stands_at(&env).await;
    c.ask("view.delete", json!({"view_id": goes})).await;
    note(&mut c, project, "one change later").await;
    let after = stands_at(&env).await;
    let rows = |env: &Env| -> BTreeSet<String> {
        let all = "SELECT what FROM event_changes WHERE what LIKE 'view:%'";
        let all = env.db().rows::<(String,)>(all, []).into_iter();
        all.map(|(what,)| what).collect()
    };
    let (stays, goes) = (format!("view:{stays}"), format!("view:{goes}"));
    env.restart().await;
    assert!(rows(&env).contains(&goes), "not yet 30 days");
    let days = |days: i64| clerse_now() - days * 24 * 60 * 60 * 1000;
    env.db()
        .change("UPDATE event_changes SET at = ?1", [days(31)]);
    env.restart().await;
    let left = rows(&env);
    assert!(left.contains(&stays) && !left.contains(&goes), "{left:?}");
    for (place, is) in [(&before, CatchUp::Old), (&after, CatchUp::Missed)] {
        let came = back(&mut env.client().await, since(project, place)).await;
        assert_eq!(came.answer.projects[0].is, is);
    }
}
