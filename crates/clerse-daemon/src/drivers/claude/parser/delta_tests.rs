use super::*;

#[test]
fn the_typed_delta_path_reads_lines_as_the_json_tree_does() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/claude");
    let mut lines: Vec<String> = std::fs::read_dir(fixtures)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ndjson"))
        .flat_map(|p| {
            let text = std::fs::read_to_string(p).unwrap();
            text.lines().map(str::to_owned).collect::<Vec<_>>()
        })
        .collect();
    for (parent, delta) in [
        ("null", r#"{"type":"text_delta","text":"a \"b\" é"}"#),
        (r#""toolu_1""#, r#"{"type":"text_delta","text":"sub"}"#),
        (r#""""#, r#"{"type":"text_delta","text":"sub"}"#),
        ("null", r#"{"type":"input_json_delta","partial_json":"{"}"#),
        ("null", r#"{"type":"text_delta"}"#),
    ] {
        lines.push(format!(
            r#"{{"type":"stream_event","parent_tool_use_id":{parent},"event":{{"type":"content_block_delta","index":0,"delta":{delta}}}}}"#
        ));
    }
    let mut typed = 0;
    for line in &lines {
        if let Some(events) = parse_block_delta(line) {
            assert_eq!(
                events,
                parse_tree(serde_json::from_str(line).unwrap()),
                "{line}"
            );
            typed += 1;
        }
    }
    assert!(typed > 5, "recorded deltas take the typed path: {typed}");
}

#[test]
fn an_exit_code_is_read_from_the_summary() {
    use ShellStatus::{Done, Failed, Stopped};
    for (status, summary, expected) in [
        (
            "completed",
            "Background command \"Build\" completed (exit code 0)",
            (Done, Some(0)),
        ),
        (
            "failed",
            "Background command \"Wait\" failed with exit code 3",
            (Failed, Some(3)),
        ),
        // The description is the model's: a number in it is not the code.
        (
            "failed",
            "Background command \"failed with exit code 7\" ended",
            (Failed, None),
        ),
        (
            "completed",
            "\"completed (exit code 9)\" completed",
            (Done, None),
        ),
        ("completed", "", (Done, None)),
        ("stopped", "was stopped", (Stopped, None)),
    ] {
        assert_eq!(task_end(status, summary), expected, "{status} {summary}");
    }
}

#[test]
fn only_a_backgrounded_task_with_a_file_of_its_own_name_is_told() {
    let started = |back: bool| {
        let line = serde_json::json!({"type": "system", "subtype": "task_started",
            "task_id": "b1", "tool_use_id": "toolu_1", "description": "Wait",
            "is_backgrounded": back, "task_type": "local_bash"});
        parse_line(&line.to_string())
            .iter()
            .any(|e| matches!(e, CliEvent::BackgroundStarted { shell: true, .. }))
    };
    assert!(started(true) && !started(false));
    for (path, named) in [
        ("/tmp/c/tasks/b1.output", true),
        ("/tmp/c/tasks/b2.output", false),
        ("tasks/b1.output", false),
        ("/etc/passwd", false),
    ] {
        assert_eq!(output_path(&path.into(), "b1").is_some(), named, "{path}");
    }
}
