use super::*;

const ROW: &str = "2026-12-08T01:02:03,some_test,haiku";

fn micros(m: u64) -> Usd {
    Usd(m)
}

fn ledger_file(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("cost-ledger.csv");
    std::fs::write(&path, text).unwrap();
    path
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn result_line(total: f64) -> String {
    format!("{{\"type\":\"result\",\"subtype\":\"success\",\"total_cost_usd\":{total}}}\n")
}

const INIT: &str = "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s\"}\n";
const DELTA: &str = "{\"type\":\"stream_event\",\"event\":{\"type\":\"content_block_delta\"}}\n";
const CONTROL: &str = "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\"}}\n";

/// A stand-in for the official binary: prints its argv on stderr and one `result` per call.
fn fake_claude(dir: &Path, total: f64) -> PathBuf {
    let path = dir.join("fake-claude");
    let line = result_line(total);
    std::fs::write(
        &path,
        format!("#!/bin/sh\necho \"argv $*\" >&2\nprintf '%s' '{line}'\n"),
    )
    .unwrap();
    std::fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
    path
}

/// A run on a scratch ledger whose `claude` is never executed.
fn open(path: &Path, test: &str, max_processes: u32) -> Result<RealRun, String> {
    RealRun::open(
        test,
        max_processes,
        "haiku",
        path,
        Path::new("/nonexistent/claude"),
    )
}

/// What a finished process leaves in the run's dir.
fn captured(run: &RealRun, n: u32, stdout: &str) {
    std::fs::write(run.dir().join(format!("claude-{n}.ndjson")), stdout).unwrap();
}

// ---------- ledger text ----------

#[test]
fn a_ledger_with_only_its_header_has_spent_nothing() {
    assert_eq!(spent(&format!("{HEADER}\n")), Ok(Usd(0)));
}

#[test]
fn the_ledger_sum_is_exact_to_the_micro_dollar() {
    // Ten rows of 0.1 drift in f64 (0.9999999999999999); micro-dollars do not.
    let rows: String = (0..10).map(|_| format!("{ROW},0.100000\n")).collect();
    let text = format!("{HEADER}\n{rows}{ROW},48.999999\n{ROW},0.000001\n");
    assert_eq!(spent(&text), Ok(Usd::dollars(50)));
}

#[test]
fn ledger_costs_may_have_fewer_or_more_decimals() {
    let text = format!("{HEADER}\n{ROW},2\n{ROW},0.5\n{ROW},0.0123456\n");
    assert_eq!(
        spent(&text),
        Ok(micros(2_512_346)),
        "0.0123456 rounds to 0.012346"
    );
}

#[test]
fn blank_lines_and_crlf_endings_carry_no_cost() {
    let text = format!("{HEADER}\r\n{ROW},1.5\r\n\r\n{ROW},0.25\n\n");
    assert_eq!(spent(&text), Ok(micros(1_750_000)));
}

#[test]
fn an_empty_ledger_is_an_error_not_zero() {
    let e = spent("").unwrap_err();
    assert!(e.contains("empty"), "{e}");
}

#[test]
fn a_ledger_whose_last_line_has_no_newline_is_an_error() {
    for text in [HEADER.to_owned(), format!("{HEADER}\n{ROW},0.5")] {
        let e = spent(&text).unwrap_err();
        assert!(e.contains("newline"), "{text:?}: {e}");
    }
}

#[test]
fn a_ledger_without_its_header_is_an_error() {
    let e = spent(&format!("{ROW},1.0\n")).unwrap_err();
    assert!(e.contains(HEADER), "{e}");
    assert!(spent("date,test,model\n").is_err(), "a short header");
}

#[test]
fn a_malformed_row_is_an_error_naming_its_line() {
    for bad in [
        "2026-12-08T01:02:03,some_test,0.5".to_owned(), // a field missing
        format!("{ROW},0.5,extra"),
        format!("{ROW},"),
        format!("{ROW},abc"),
        format!("{ROW},-0.5"),
        format!("{ROW},+0.5"),
        format!("{ROW},1.2.3"),
        format!("{ROW},.5"),
        format!("{ROW},5."),
        format!("{ROW},1e3"),
        format!("{ROW},NaN"),
        format!("{ROW},inf"),
        format!("{ROW}, 0.5"),
        ",some_test,haiku,0.5".to_owned(),
        "2026-12-08T01:02:03,,haiku,0.5".to_owned(),
        "2026-12-08T01:02:03,some_test,,0.5".to_owned(),
    ] {
        let text = format!("{HEADER}\n{ROW},0.1\n{bad}\n");
        let e = spent(&text).expect_err(&bad);
        assert!(e.contains("line 3"), "{bad}: {e}");
    }
}

// ---------- the $50 stop ----------

#[test]
fn a_run_may_start_when_its_reserve_ends_exactly_at_the_cap() {
    let spent = Usd::dollars(49);
    assert_eq!(
        check_budget(spent, Usd::dollars(1), Usd::dollars(50)),
        Ok(())
    );
    assert_eq!(
        check_budget(Usd(0), Usd::dollars(1), Usd::dollars(50)),
        Ok(())
    );
}

#[test]
fn a_run_that_could_pass_the_cap_is_refused() {
    let spent = micros(49_000_001);
    let e = check_budget(spent, Usd::dollars(1), Usd::dollars(50)).unwrap_err();
    assert!(e.contains("49.000001"), "names what was spent: {e}");
    assert!(e.contains("50.000000"), "names the cap: {e}");
    assert!(check_budget(Usd::dollars(51), Usd(0), Usd::dollars(50)).is_err());
}

#[test]
fn a_run_reserves_the_process_cap_for_each_process_it_may_start() {
    assert_eq!(PROCESS_CAP, Usd::dollars(1));
    assert_eq!(reserve(1), Usd::dollars(1));
    assert_eq!(reserve(3), Usd::dollars(3));
    assert_eq!(CAP, Usd::dollars(50));
    assert_eq!(DEFAULT_MODEL, "haiku");
}

// ---------- amounts and rows ----------

#[test]
fn reported_costs_round_to_the_micro_dollar() {
    assert_eq!(Usd::from_f64(0.1 + 0.2), Ok(micros(300_000)));
    assert_eq!(Usd::from_f64(0.0123456), Ok(micros(12_346)));
    assert_eq!(Usd::from_f64(0.0), Ok(Usd(0)));
    for bad in [-0.01, f64::NAN, f64::INFINITY] {
        assert!(Usd::from_f64(bad).is_err(), "{bad}");
    }
}

#[test]
fn amounts_print_with_six_decimals() {
    assert_eq!(micros(12_346).to_string(), "0.012346");
    assert_eq!(Usd::dollars(50).to_string(), "50.000000");
    assert_eq!(Usd(0).to_string(), "0.000000");
}

#[test]
fn a_row_is_one_plain_csv_line() {
    let row = format_row("2026-12-08T01:02:03", "a_test", "haiku", micros(12_346));
    assert_eq!(
        row,
        Ok("2026-12-08T01:02:03,a_test,haiku,0.012346\n".to_owned())
    );
    let line = row.unwrap();
    assert_eq!(
        spent(&format!("{HEADER}\n{line}")),
        Ok(micros(12_346)),
        "reads back"
    );
}

#[test]
fn a_row_refuses_fields_that_would_need_csv_quoting() {
    for (date, test, model) in [
        ("d", "a,b", "haiku"),
        ("d", "a\"b", "haiku"),
        ("d", "a\nb", "haiku"),
        ("d", "a\rb", "haiku"),
        ("d", "t", "hai,ku"),
        ("d,x", "t", "haiku"),
        ("", "t", "haiku"),
        ("d", "", "haiku"),
        ("d", "t", ""),
    ] {
        assert!(
            format_row(date, test, model, Usd(0)).is_err(),
            "{test:?} {model:?}"
        );
    }
}

#[test]
fn the_row_date_is_local_time_as_date_prints_it() {
    let date = || {
        let out = std::process::Command::new("date")
            .arg("+%FT%T")
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let before = date();
    let now = local_now();
    let after = date();
    // Same format, so string order is time order: UTC on a non-UTC machine falls outside.
    assert_eq!(now.len(), 19, "{now}");
    assert!(
        before <= now && now <= after,
        "{before} <= {now} <= {after}"
    );
}

// ---------- what a process spent ----------

#[test]
fn a_finished_process_costs_its_last_reported_total() {
    let one_turn = format!("{INIT}{DELTA}{}", result_line(0.0123456));
    assert_eq!(
        process_cost(&one_turn, PROCESS_CAP),
        ProcessCost {
            usd: micros(12_346),
            settled: true
        }
    );
    // A live process's totals are cumulative: the last one is the process's spend. The
    // context answer after a result is not a turn.
    let two_turns = format!(
        "{one_turn}{CONTROL}{INIT}{DELTA}{}{CONTROL}",
        result_line(0.02)
    );
    assert_eq!(
        process_cost(&two_turns, PROCESS_CAP),
        ProcessCost {
            usd: micros(20_000),
            settled: true
        }
    );
}

const RESET: &str = "{\"type\":\"conversation_reset\",\"trigger\":\"clear\"}\n";

#[test]
fn a_clear_inside_a_process_keeps_the_spend_before_it() {
    // `/clear` starts a new session in the same process, and its totals start again from 0
    // (dev/fixtures/claude/session_clear.ndjson): the session before it is added, not lost.
    let stdout = format!(
        "{INIT}{DELTA}{}{RESET}{INIT}{}{INIT}{DELTA}{}",
        result_line(0.004),
        result_line(0.0),
        result_line(0.005)
    );
    assert_eq!(
        process_cost(&stdout, PROCESS_CAP),
        ProcessCost {
            usd: micros(9_000),
            settled: true
        }
    );
    // In flight after a clear: the cap on top of what the earlier session spent.
    let in_flight = format!("{INIT}{}{RESET}{INIT}{DELTA}", result_line(0.004));
    assert_eq!(
        process_cost(&in_flight, PROCESS_CAP),
        ProcessCost {
            usd: PROCESS_CAP.saturating_add(micros(4_000)),
            settled: false
        }
    );
}

#[test]
fn the_recorded_clear_capture_costs_both_of_its_sessions() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../dev/fixtures/claude/session_clear.ndjson");
    // Its results: 0.00438981 (the first turn), 0 (`/clear`), 0.00441356 (the next turn);
    // each session's total rounds to the micro-dollar: 4390 + 4414.
    assert_eq!(
        process_cost(&read(&path), PROCESS_CAP),
        ProcessCost {
            usd: micros(8_804),
            settled: true
        }
    );
}

#[test]
fn a_process_without_a_final_result_costs_the_cap() {
    let first = format!("{INIT}{DELTA}{}", result_line(0.02));
    for (stdout, why) in [
        (String::new(), "started, nothing printed"),
        (format!("{INIT}{DELTA}"), "killed mid-turn"),
        (format!("{first}{INIT}"), "a second turn started"),
        (format!("{first}{DELTA}"), "a second turn streaming"),
        (
            format!("{INIT}{{\"type\":\"result\",\"subtype\":\"error\"}}\n"),
            "a result without a total",
        ),
    ] {
        assert_eq!(
            process_cost(&stdout, PROCESS_CAP),
            ProcessCost {
                usd: PROCESS_CAP,
                settled: false
            },
            "{why}"
        );
    }
}

#[test]
fn an_unsettled_process_with_a_higher_total_costs_that_total() {
    let stdout = format!("{INIT}{}{INIT}", result_line(1.5));
    assert_eq!(process_cost(&stdout, PROCESS_CAP).usd, micros(1_500_000));
}

#[test]
fn a_line_cut_off_by_a_kill_is_skipped() {
    let stdout = format!("{INIT}{}{{\"type\":\"stream_ev", result_line(0.25));
    assert_eq!(
        process_cost(&stdout, PROCESS_CAP),
        ProcessCost {
            usd: micros(250_000),
            settled: true
        }
    );
}

// ---------- gate, model, PATH, wrapper ----------

#[test]
fn the_gate_opens_only_on_clerse_real_1() {
    assert!(enabled(Some("1")));
    for off in [
        None,
        Some(""),
        Some("0"),
        Some("true"),
        Some("yes"),
        Some(" 1"),
    ] {
        assert!(!enabled(off), "{off:?}");
    }
}

#[test]
fn the_model_is_haiku_unless_overridden() {
    assert_eq!(model_from(None), "haiku");
    assert_eq!(model_from(Some(String::new())), "haiku");
    assert_eq!(model_from(Some("sonnet".into())), "sonnet");
}

#[test]
fn claude_is_the_first_executable_in_an_absolute_path_dir() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b, c) = (
        dir.path().join("a"),
        dir.path().join("b"),
        dir.path().join("c"),
    );
    for d in [&a, &b, &c] {
        std::fs::create_dir(d).unwrap();
    }
    std::fs::write(a.join("claude"), "not executable").unwrap();
    for d in [&b, &c] {
        fake_claude(d, 0.0);
        std::fs::rename(d.join("fake-claude"), d.join("claude")).unwrap();
    }
    let path = std::env::join_paths([&a, &b, &c]).unwrap();
    assert_eq!(find_on_path("claude", Some(path)), Some(b.join("claude")));
    assert_eq!(find_on_path("claude", Some(a.into_os_string())), None);
    assert_eq!(find_on_path("claude", None), None);
    let relative = std::env::join_paths([Path::new("rel"), &c]).unwrap();
    assert_eq!(
        find_on_path("claude", Some(relative)),
        Some(c.join("claude")),
        "a relative entry is skipped"
    );
}

#[test]
fn the_run_wrapper_hands_its_argv_to_claude_capped() {
    let s = wrapper_script(
        "/r/dev/scripts/real/claude-capped.sh",
        "/b/claude",
        Usd::dollars(1),
        3,
        "/t/run",
    );
    assert!(s.starts_with("#!/bin/sh\n"), "{s}");
    assert!(
        s.ends_with(
            "\nexec bash '/r/dev/scripts/real/claude-capped.sh' '/b/claude' 1.000000 3 '/t/run' \"$@\"\n"
        ),
        "{s}"
    );
    let quoted = wrapper_script("/c.sh", "/tmp/it's/claude", Usd::dollars(1), 1, "/t");
    assert!(quoted.contains(r"'/tmp/it'\''s/claude'"), "{quoted}");
}

#[test]
fn the_capped_wrapper_keeps_each_process_stdout_and_stops_at_the_max() {
    let scratch = tempfile::tempdir().unwrap();
    let ledger = ledger_file(scratch.path(), &format!("{HEADER}\n"));
    let claude = fake_claude(scratch.path(), 0.25);
    let run = RealRun::open("wrapped", 2, "haiku", &ledger, &claude).unwrap();
    let spawn = || {
        std::process::Command::new(run.claude_bin())
            .args(["-p", "--model", "haiku"])
            .output()
            .unwrap()
    };
    for n in 1..=2 {
        let out = spawn();
        assert!(out.status.success(), "{out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(stdout, result_line(0.25), "stdout passes through");
        let argv = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            argv.trim(),
            "argv --max-budget-usd 1.000000 -p --model haiku"
        );
        let kept = std::fs::read_to_string(run.dir().join(format!("claude-{n}.ndjson")));
        assert_eq!(kept.unwrap(), stdout, "process {n}'s stdout is kept");
    }
    let third = spawn();
    assert!(!third.status.success(), "a third process is refused");
    assert!(
        String::from_utf8_lossy(&third.stderr).contains("at most 2"),
        "{third:?}"
    );
    run.record();
    let text = read(&ledger);
    assert!(text.ends_with(",wrapped,haiku,0.500000\n"), "{text}");
    assert_eq!(text.lines().count(), 2, "{text}");
}

// ---------- runs against a ledger file ----------

#[test]
fn a_started_run_has_its_reserve_on_the_ledger_until_it_is_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let path = ledger_file(dir.path(), &format!("{HEADER}\n{ROW},0.5\n"));
    let run = open(&path, "killed", 3).unwrap();
    let text = read(&path);
    assert!(
        text.contains(",killed (running or killed; reserve charged),haiku,3.000000\n"),
        "{text}"
    );
    assert_eq!(spent(&text), Ok(micros(3_500_000)));
    // SIGKILL runs no destructor: the provisional row is what the ledger keeps. (This leaks
    // the run's lock on a scratch ledger nobody else opens.)
    std::mem::forget(run);
    assert_eq!(read(&path), text);
}

#[test]
fn a_recorded_run_replaces_its_reserve_row_with_what_it_spent() {
    let dir = tempfile::tempdir().unwrap();
    let before = format!("{HEADER}\n{ROW},0.5\n");
    let path = ledger_file(dir.path(), &before);
    let run = open(&path, "two_processes", 2).unwrap();
    captured(&run, 1, &format!("{INIT}{}", result_line(0.0123456)));
    captured(&run, 2, &format!("{INIT}{}", result_line(0.25)));
    run.record();
    let text = read(&path);
    let added = text.strip_prefix(&before).expect("earlier rows untouched");
    assert!(added.ends_with(",two_processes,haiku,0.262346\n"), "{text}");
    assert_eq!(added.lines().count(), 1, "{text}");
}

#[test]
fn a_process_without_a_final_result_is_charged_the_cap_and_named() {
    let dir = tempfile::tempdir().unwrap();
    let path = ledger_file(dir.path(), &format!("{HEADER}\n"));
    let run = open(&path, "timed_out", 2).unwrap();
    captured(&run, 1, &format!("{INIT}{}", result_line(0.25)));
    captured(&run, 2, &format!("{INIT}{DELTA}"));
    run.record();
    let text = read(&path);
    assert!(
        text.ends_with(
            ",timed_out (1 of 2 processes without a final result; cap charged),haiku,1.250000\n"
        ),
        "{text}"
    );
}

#[test]
fn a_run_that_started_no_process_leaves_no_row() {
    let dir = tempfile::tempdir().unwrap();
    let before = format!("{HEADER}\n{ROW},0.5\n");
    let path = ledger_file(dir.path(), &before);
    open(&path, "nothing", 1).unwrap().record();
    assert_eq!(read(&path), before);
}

#[test]
fn a_run_dropped_before_recording_is_recorded_from_its_captures() {
    let dir = tempfile::tempdir().unwrap();
    let path = ledger_file(dir.path(), &format!("{HEADER}\n"));
    let run = open(&path, "panicked", 1).unwrap();
    captured(&run, 1, &format!("{INIT}{}", result_line(0.125)));
    drop(run); // what unwinding does when the test panics before `record`
    let text = read(&path);
    assert!(text.ends_with(",panicked,haiku,0.125000\n"), "{text}");
    assert_eq!(text.lines().count(), 2, "{text}");
}

#[test]
fn a_run_whose_reserve_could_pass_the_cap_is_refused_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let before = format!("{HEADER}\n{ROW},47.500000\n");
    let path = ledger_file(dir.path(), &before);
    let e = open(&path, "too_many", 3).err().unwrap();
    assert!(e.contains("47.500000") && e.contains("3.000000"), "{e}");
    assert_eq!(read(&path), before);
    open(&path, "fits", 2).unwrap().record();
    assert_eq!(read(&path), before, "2 processes fit: 47.5 + 2 <= 50");
}

#[test]
fn a_run_on_a_broken_or_missing_ledger_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.csv");
    assert!(open(&missing, "t", 1).is_err());
    assert!(!missing.exists(), "a missing ledger is not created as $0");
    for broken in [
        format!("{HEADER}\n{ROW},oops\n"),
        format!("{HEADER}\n{ROW},0.5"),
    ] {
        let path = ledger_file(dir.path(), &broken);
        assert!(open(&path, "t", 1).is_err(), "{broken:?}");
        assert_eq!(read(&path), broken, "nothing appended");
    }
}

#[test]
fn what_can_fail_without_spending_is_refused_before_the_ledger_is_touched() {
    let dir = tempfile::tempdir().unwrap();
    let before = format!("{HEADER}\n");
    let path = ledger_file(dir.path(), &before);
    assert!(
        open(&path, "a,b", 1).is_err(),
        "a name the ledger cannot hold"
    );
    assert!(open(&path, "t", 0).is_err(), "no process");
    let relative = RealRun::open("t", 1, "haiku", &path, Path::new("bin/claude"));
    assert!(relative.is_err(), "a relative claude");
    assert_eq!(read(&path), before);
}

#[test]
fn a_run_waits_for_the_one_before_it_and_sees_its_cost() {
    let dir = tempfile::tempdir().unwrap();
    let path = ledger_file(dir.path(), &format!("{HEADER}\n{ROW},48.500000\n"));
    let first = open(&path, "first", 1).unwrap();
    captured(&first, 1, &result_line(0.6));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let path = &path;
        s.spawn(move || tx.send(open(path, "second", 1).err()).unwrap());
        let early = rx.recv_timeout(std::time::Duration::from_millis(300));
        assert!(
            early.is_err(),
            "the second run started while the first was running"
        );
        first.record(); // 49.1 spent: no room left for another $1 run
        let refused = rx.recv().unwrap().expect("the second run is refused");
        // Not 49.5 (the first's reserve row) nor 48.5: it read the ledger after the first's row.
        assert!(refused.contains("49.100000"), "{refused}");
    });
}

#[test]
fn parallel_runs_each_write_one_whole_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = ledger_file(dir.path(), &format!("{HEADER}\n"));
    std::thread::scope(|s| {
        for i in 0..8 {
            let path = &path;
            s.spawn(move || {
                let run = open(path, &format!("run_{i}"), 1).unwrap();
                captured(&run, 1, &result_line(0.25));
                run.record();
            });
        }
    });
    let text = read(&path);
    assert_eq!(spent(&text), Ok(Usd::dollars(2)), "{text}");
    assert_eq!(text.lines().count(), 9, "{text}");
    for i in 0..8 {
        assert_eq!(
            text.matches(&format!(",run_{i},haiku,0.250000\n")).count(),
            1,
            "{text}"
        );
    }
}
