//! How the tests went, on the line of the command that ran them: "12 passed", "2 failed, 10 passed".
//!
//! Two rules, and when either is in doubt the line says nothing of it:
//! - The command is one that runs tests ([`runs_tests`]): one of its parts (between `&&`, `|`, `;`)
//!   starts with a test tool, or with a task runner and a task named after tests or checks. Printing
//!   an old log is not that.
//! - The counts come from the end summary of a tool we know, read as a whole line of its form. What
//!   a test or a log says of "passed" elsewhere is not counted.

use super::*;
use clerse_protocol::CUT_MARK;
use std::cell::RefCell;
use std::sync::Arc;

struct Kept {
    /// When the result came and its length: another result has another.
    of: (Option<i64>, usize),
    counts: Option<Arc<str>>,
    seen: bool,
}

thread_local! {
    static KEPT: RefCell<HashMap<(NodeId, usize), Kept>> = RefCell::default();
}

/// The counts for the line of `t`, tool call `index` of reply `id`: read once per result, and kept
/// while the line is shown. None while it runs, and for a call that was stopped.
pub(super) fn test_counts(id: NodeId, index: usize, t: &ToolCall) -> Option<Arc<str>> {
    let result = t.result.as_deref()?;
    let of = (t.finished_at, result.len());
    KEPT.with_borrow_mut(|kept| {
        if let Some(k) = kept.get_mut(&(id, index)).filter(|k| k.of == of) {
            k.seen = true;
            return k.counts.clone();
        }
        let counts = read(&str_of(&t.input, "command"), result, t.is_error).map(Arc::from);
        let new = Kept {
            of,
            counts: counts.clone(),
            seen: true,
        };
        kept.insert((id, index), new);
        counts
    })
}

/// Drop what the latest `derive()` did not ask for.
pub(super) fn sweep_test_counts() {
    KEPT.with_borrow_mut(|kept| kept.retain(|_, k| std::mem::take(&mut k.seen)));
}

/// What the line says of `output`, all that `command` wrote.
fn read(command: &str, output: &str, is_error: bool) -> Option<String> {
    let parts = parts_of(command);
    if !parts.iter().any(|p| runs_tests(p)) {
        return None;
    }
    let output = without_colours(output);
    let c = match output.split_once(&format!("\n{CUT_MARK}\n")) {
        None if !ended(&output) => return None,
        None => {
            let piece = |p: &Vec<&str>| matches!(p.first(), Some(&("tail" | "head")));
            summary(&output, !parts.iter().any(piece))?
        }
        // The daemon left the middle out. The first line after that may be the rest of one.
        Some((start, end)) => {
            let (_, end) = end.split_once('\n')?;
            if !ended(start) || !ended(end) || !summaries(start).is_empty() {
                return None;
            }
            summary(end, false)?
        }
    };
    match (c.failed, c.passed) {
        // It failed at something else, which the line has to say.
        (0, _) if is_error => None,
        (0, 0) => None,
        (0, passed) => Some(format!("{passed} passed")),
        (failed, 0) => Some(format!("{failed} failed")),
        (failed, passed) => Some(format!("{failed} failed, {passed} passed")),
    }
}

/// The command ended by itself, and `output` has all it wrote: nobody left a part of it out.
fn ended(output: &str) -> bool {
    let first = output.lines().next().unwrap_or_default();
    let gap = |line: &str| {
        let line = line.trim_start();
        let says = line.contains("truncated") || line.contains("omitted");
        line.starts_with("<persisted-output>")
            || line.contains("tokens truncated\u{2026}")
            || line.contains("chars truncated\u{2026}")
            || says && ["...", "\u{2026}", "["].iter().any(|s| line.starts_with(s))
    };
    // The daemon's words for a command of Codex that did not (`ToolEnd::result`).
    first != "still running in the background" && !output.lines().any(gap)
}

/// `text` without its terminal sequences (`ESC [ … letter`).
fn without_colours(text: &str) -> String {
    let mut pieces = text.split("\u{1b}[");
    let mut out = pieces.next().unwrap_or_default().to_string();
    for p in pieces {
        let end = p.find(|c: char| ('@'..='~').contains(&c));
        out.push_str(end.map_or("", |i| &p[i + 1..]));
    }
    out
}

/// The commands `command` is made of, each as its words. Separators in quotes do not count.
fn parts_of(command: &str) -> Vec<Vec<&str>> {
    let mut command = command.trim();
    // `/bin/zsh -lc '…'`: what Codex runs is wrapped like this.
    if let Some((shell, rest)) = command.split_once(' ')
        && matches!(name_of(shell), "sh" | "bash" | "zsh")
        && let Some((flags, script)) = rest.trim_start().split_once(' ')
        && flags.starts_with('-')
        && flags.ends_with('c')
    {
        command = script.trim().trim_matches(['\'', '"']);
    }
    let mut quote = None;
    let apart = |c: char| {
        match quote {
            Some(q) if q == c => quote = None,
            None if matches!(c, '\'' | '"') => quote = Some(c),
            _ => {}
        }
        quote.is_none() && matches!(c, '&' | '|' | ';' | '\n' | '(' | ')')
    };
    let parts = command.split(apart);
    parts.map(|p| p.split_whitespace().collect()).collect()
}

/// The program a word names: "/usr/bin/pytest" is pytest.
fn name_of(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// The simple command `words` runs tests: a test tool, `cargo test`, `npm run test`, `just check`
/// and the like, also behind variables (`CI=1 …`) and programs that only start another (`rtk`,
/// `timeout 60`, `npx`, `python -m`).
fn runs_tests(words: &[&str]) -> bool {
    let [program, rest @ ..] = words else {
        return false;
    };
    // The first word that is no flag and no toolchain (`cargo +nightly test`).
    let named = |words: &[&str]| words.iter().position(|w| !w.starts_with(['-', '+']));
    let first = named(rest).map_or("", |i| rest[i]);
    let after = &rest[named(rest).map_or(rest.len(), |i| i + 1)..];
    // "test:unit", "check-ui"
    let task = |w: &str| {
        let mut of = w.split(|c: char| !c.is_alphanumeric());
        of.any(|p| matches!(p, "test" | "tests" | "check"))
    };
    match name_of(program) {
        p if p.contains('=') => runs_tests(rest),
        "pytest" | "py.test" | "jest" | "vitest" | "mocha" | "rspec" | "ctest" | "gotestsum" => {
            true
        }
        "cargo" => matches!(first, "test" | "t" | "nextest"),
        "go" | "dotnet" => first == "test",
        "node" => rest.contains(&"--test"),
        "just" | "make" => rest.iter().any(|w| task(w)),
        "npm" | "pnpm" | "yarn" | "bun" => match first {
            "t" => true,
            "run" | "run-script" => after.first().is_some_and(|w| task(w)),
            "exec" => runs_tests(after),
            script => task(script) || runs_tests(&[script]),
        },
        "rtk" | "proxy" | "time" | "timeout" | "env" | "nice" | "npx" | "bunx" | "uv"
        | "poetry" | "pipenv" | "bundle" | "run" | "exec" | "python" | "python3" | "xvfb-run" => {
            let own = |w: &&str| w.starts_with('-') || w.starts_with(|c: char| c.is_ascii_digit());
            runs_tests(&rest[rest.iter().take_while(|w| own(w)).count()..])
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Counts {
    failed: u64,
    passed: u64,
}

impl std::ops::Add for Counts {
    type Output = Counts;
    fn add(self, o: Counts) -> Counts {
        Counts {
            failed: self.failed + o.failed,
            passed: self.passed + o.passed,
        }
    }
}

/// All the end summaries in `text`, added up. `whole`: it is all that was written. If it is not,
/// there may have been more of them: then it has to be a single one, of a tool that writes one per
/// run (cargo writes one per test binary, dotnet one per project).
fn summary(text: &str, whole: bool) -> Option<Counts> {
    let all = summaries(text);
    let alone = |s: &[(Counts, bool)]| matches!(s, [(_, true)]);
    if !whole && !alone(&all) {
        return None;
    }
    all.into_iter().map(|(c, _)| c).reduce(|a, b| a + b)
}

/// The end summaries in `text`, each with whether its tool writes only one per run.
fn summaries(text: &str) -> Vec<(Counts, bool)> {
    let lines = || text.lines().map(str::trim_end);
    let one_line = |l| {
        nextest(l)
            .or_else(|| pytest(l))
            .or_else(|| js(l))
            .or_else(|| gotestsum(l))
            .or_else(|| rspec(l))
            .or_else(|| ctest(l))
    };
    let single = lines().filter_map(one_line).chain(on_lines(lines()));
    let mut all: Vec<_> = single.map(|c| (c, true)).collect();
    // nextest shows what a failed test wrote, which has a summary of cargo's for that one test.
    let cargo = !lines().any(|l| nextest(l).is_some());
    let many = lines().filter_map(|l| dotnet(l).or_else(|| libtest(l).filter(|_| cargo)));
    all.extend(many.map(|c| (c, false)));
    all
}

fn number(s: &str) -> Option<u64> {
    s.parse::<u32>().ok().map(Into::into)
}

/// "3 failed", "12 passed", "1 skipped": every part a number and a word we know, else None. A tool
/// that gives the total instead of what passed has the rest passed.
fn tally<'a>(parts: impl Iterator<Item = &'a str>) -> Option<Counts> {
    let (mut failed, mut left_out, mut passed, mut total) = (0, 0, None, None);
    for part in parts {
        let (n, word) = part.trim().split_once(' ')?;
        let n = number(n)?;
        match word {
            "passed" => passed = Some(n),
            // An error of pytest: a test that could not run.
            "failed" | "failure" | "failures" | "error" | "errors" | "timed out"
            | "exec failed" => failed += n,
            "total" | "tests" | "test" | "examples" | "example" => total = Some(n),
            "skipped" | "pending" | "todo" => left_out += n,
            "xfailed" | "xpassed" | "deselected" | "warning" | "warnings" | "rerun"
            | "expected fail" | "subtests passed" => {}
            _ => return None,
        }
    }
    let passed = match (passed, total) {
        (None, Some(total)) => u64::checked_sub(total, failed + left_out)?,
        (passed, _) => passed.unwrap_or(0),
    };
    Some(Counts { failed, passed })
}

/// `test result: ok. 12 passed; 0 failed; 1 ignored; …`, one per test binary.
fn libtest(line: &str) -> Option<Counts> {
    let (_, counts) = line.strip_prefix("test result: ")?.split_once(". ")?;
    tally(counts.split("; ").take(2))
}

/// `     Summary [   3.204s] 212 tests run: 211 passed (1 slow), 1 failed, 0 skipped`
fn nextest(line: &str) -> Option<Counts> {
    let (_, said) = line
        .trim_start()
        .strip_prefix("Summary [")?
        .split_once(']')?;
    let (_, counts) = said.split_once(" run: ")?;
    let mut plain = String::new();
    for (i, piece) in counts.split(['(', ')']).enumerate() {
        plain.push_str(if i % 2 == 0 { piece } else { "" });
    }
    tally(plain.split(','))
}

/// `===== 2 failed, 10 passed, 1 warning in 0.12s =====`, with `-q` without the bars.
fn pytest(line: &str) -> Option<Counts> {
    let (counts, time) = line.trim_matches(['=', ' ']).rsplit_once(" in ")?;
    let secs = time.split(' ').next()?.strip_suffix('s')?;
    secs.parse::<f64>().ok()?;
    tally(counts.split(", "))
}

/// jest: `Tests:       1 failed, 10 passed, 11 total`; vitest: `      Tests  1 failed | 10 passed (11)`.
fn js(line: &str) -> Option<Counts> {
    if let Some(counts) = line.strip_prefix("Tests: ") {
        return tally(counts.strip_suffix(" total").map(|_| counts)?.split(", "));
    }
    let (counts, total) = line
        .trim_start()
        .strip_prefix("Tests  ")?
        .rsplit_once(" (")?;
    number(total.strip_suffix(')')?)?;
    tally(counts.split(" | "))
}

/// `DONE 12 tests, 1 skipped, 2 failures in 0.50s`: `go test` itself gives no counts.
fn gotestsum(line: &str) -> Option<Counts> {
    let (counts, _) = line.strip_prefix("DONE ")?.rsplit_once(" in ")?;
    tally(counts.split(", "))
}

/// `12 examples, 2 failures, 1 pending`
fn rspec(line: &str) -> Option<Counts> {
    let (_, rest) = line.split_once(" example")?;
    rest.trim_start_matches('s').strip_prefix(", ")?;
    tally(line.split(", "))
}

/// `Failed!  - Failed:     2, Passed:    10, Skipped:     0, Total:    12, …` or
/// `Test summary: total: 12, failed: 2, succeeded: 10, skipped: 0, …`
fn dotnet(line: &str) -> Option<Counts> {
    let heads = ["Passed!  - ", "Failed!  - ", "Test summary: "];
    let said = (heads.iter()).find_map(|h| line.trim_start().strip_prefix(h))?;
    let of = |names: [&str; 2]| {
        let mut fields = said.split(", ").filter_map(|f| f.split_once(':'));
        let (_, n) = fields.find(|(name, _)| names.contains(name))?;
        number(n.trim())
    };
    Some(Counts {
        failed: of(["Failed", "failed"])?,
        passed: of(["Passed", "succeeded"])?,
    })
}

/// `80% tests passed, 2 tests failed out of 10`
fn ctest(line: &str) -> Option<Counts> {
    let (percent, rest) = line.split_once("% tests passed, ")?;
    number(percent)?;
    let (failed, total) = rest.split_once(" tests failed out of ")?;
    let failed = number(failed)?;
    Some(Counts {
        failed,
        passed: number(total)?.checked_sub(failed)?,
    })
}

/// The summaries that take several lines: `node --test` (`# pass 10`, `# fail 2`; its other
/// reporter writes "ℹ"), bun (` 10 pass`, ` 2 fail`, `Ran 12 tests across 3 files.`) and mocha
/// (`  10 passing (25ms)`, `  2 failing`).
fn on_lines<'a>(lines: impl Iterator<Item = &'a str>) -> impl Iterator<Item = Counts> {
    let (mut all, mut mocha) = (Vec::<Counts>::new(), false);
    let (mut node, mut bun) = (None, (None, 0));
    for line in lines {
        let of_node = line.strip_prefix("# ").or(line.strip_prefix("\u{2139} "));
        if let Some((word, n)) = of_node.and_then(|l| l.split_once(' ')) {
            match (word, number(n)) {
                ("pass", n) => node = n,
                ("fail", Some(failed)) => {
                    all.extend(node.take().map(|passed| Counts { failed, passed }));
                }
                _ => {}
            }
        } else if let Some((n, word)) = line.trim_start().split_once(' ')
            && let (true, Some(n)) = (line.starts_with(' '), number(n))
        {
            match word {
                "pass" => bun = (Some(n), 0),
                "fail" => bun.1 = n,
                "failing" if std::mem::take(&mut mocha) => {
                    if let Some(last) = all.last_mut() {
                        last.failed = n;
                    }
                }
                w if w.starts_with("passing (") && w.ends_with(')') => {
                    mocha = true;
                    all.push(Counts {
                        failed: 0,
                        passed: n,
                    });
                }
                _ => {}
            }
        } else if line.starts_with("Ran ") && line.contains(" across ") {
            let failed = bun.1;
            all.extend(bun.0.take().map(|passed| Counts { failed, passed }));
        }
    }
    all.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ends of outputs as each tool's documentation and source have them: written down here, not
    /// recorded.
    #[test]
    fn the_end_summary_of_each_tool_is_read() {
        let table: &[(&str, &str, &str)] = &[
            (
                "cargo test -p clerse-daemon",
                "running 12 tests\ntest a ... ok\n\ntest result: ok. 12 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.02s\n\n   Doc-tests clerse\n\nrunning 3 tests\n\ntest result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.31s\n",
                "15 passed",
            ),
            (
                "cd crates && RUST_LOG=off cargo +nightly test 2>&1",
                "Exit code 101\nrunning 31 tests\ntest result: FAILED. 30 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s\n\nerror: test failed, to rerun pass `--lib`",
                "1 failed, 30 passed",
            ),
            (
                "rtk cargo nextest run --workspace | tail -5",
                "\u{1b}[32;1m     Summary\u{1b}[0m [   3.204s] \u{1b}[1m212\u{1b}[0m tests run: \u{1b}[1m212\u{1b}[0m \u{1b}[32;1mpassed\u{1b}[0m (2 slow, 1 leaky), \u{1b}[1m4\u{1b}[0m \u{1b}[33;1mskipped\u{1b}[0m",
                "212 passed",
            ),
            (
                "just check",
                "        FAIL [   0.005s] ui a::b\n  stdout ---\n\nrunning 1 test\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.00s\n\n     Summary [   0.100s] 5/9 tests run: 2 passed, 2 failed, 1 timed out, 0 skipped\n        FAIL [   0.005s] ui a::b\nerror: test run failed",
                "3 failed, 2 passed",
            ),
            (
                "timeout 60 python -m pytest tests",
                "FAILED tests/test_a.py::test_x - assert 1 == 2\n========= 2 failed, 10 passed, 1 skipped, 3 warnings in 1.23s =========",
                "2 failed, 10 passed",
            ),
            (
                "uv run pytest -q",
                "............\n12 passed in 0.12s",
                "12 passed",
            ),
            (
                "pytest",
                "======== 7 passed, 1 error in 75.02s (0:01:15) ========",
                "1 failed, 7 passed",
            ),
            (
                "npx jest",
                "Test Suites: 1 failed, 3 passed, 4 total\nTests:       2 failed, 1 skipped, 10 passed, 13 total\nSnapshots:   0 total\nTime:        1.5 s\nRan all test suites.",
                "2 failed, 10 passed",
            ),
            (
                "npm run test:unit",
                "Tests:       2 failed, 2 total",
                "2 failed",
            ),
            (
                "pnpm vitest run",
                " Test Files  1 failed | 2 passed (3)\n      Tests  2 failed | 10 passed | 1 skipped (13)\n   Start at  10:00:00\n   Duration  1.02s",
                "2 failed, 10 passed",
            ),
            (
                "gotestsum ./...",
                "=== FAIL: pkg TestX (0.00s)\n\nDONE 13 tests, 1 skipped, 2 failures in 0.504s",
                "2 failed, 10 passed",
            ),
            (
                "node --test",
                "# tests 13\n# suites 0\n# pass 10\n# fail 2\n# cancelled 0\n# skipped 1\n# todo 0\n# duration_ms 52.1",
                "2 failed, 10 passed",
            ),
            (
                "npm test",
                "\u{2139} tests 12\n\u{2139} suites 0\n\u{2139} pass 12\n\u{2139} fail 0\n\u{2139} cancelled 0",
                "12 passed",
            ),
            (
                "bun test",
                " 10 pass\n 2 fail\n 24 expect() calls\nRan 12 tests across 3 files. [15.00ms]",
                "2 failed, 10 passed",
            ),
            (
                "yarn mocha",
                "  10 passing (25ms)\n  1 pending\n  2 failing\n\n  1) store keeps the parent:",
                "2 failed, 10 passed",
            ),
            (
                "bundle exec rspec",
                "Finished in 0.02 seconds (files took 0.1 seconds to load)\n13 examples, 2 failures, 1 pending\n\nFailed examples:",
                "2 failed, 10 passed",
            ),
            (
                "dotnet test",
                "Failed!  - Failed:     2, Passed:    10, Skipped:     1, Total:    13, Duration: 3 s - App.Tests.dll (net8.0)\nPassed!  - Failed:     0, Passed:     5, Skipped:     0, Total:     5, Duration: 9 ms - Lib.Tests.dll (net8.0)",
                "2 failed, 15 passed",
            ),
            (
                "dotnet test",
                "Test summary: total: 12, failed: 0, succeeded: 12, skipped: 0, duration: 1.2s",
                "12 passed",
            ),
            (
                "make -C build test",
                "80% tests passed, 2 tests failed out of 10\n\nTotal Test time (real) =   0.05 sec",
                "2 failed, 8 passed",
            ),
            (
                "/bin/zsh -lc 'cd build && ctest'",
                "100% tests passed, 0 tests failed out of 10",
                "10 passed",
            ),
        ];
        for (command, output, says) in table {
            assert_eq!(
                read(command, output, false).as_deref(),
                Some(*says),
                "{command}: {output}"
            );
        }
    }

    #[test]
    fn a_command_that_runs_no_tests_has_no_counts() {
        let log = "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";
        for command in [
            "cat log.txt",
            "echo 'x && cargo test y'",
            "rtk grep passed test.log",
            "grep -rn \"cargo test\" docs",
            "tail -3 test/log.txt",
            "git commit -m 'cargo test'",
            "cargo build",
            "npm install test",
            "make",
            "",
        ] {
            assert_eq!(read(command, log, false), None, "{command}");
        }
    }

    #[test]
    fn an_output_in_doubt_has_no_counts() {
        let ok = "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";
        let none = |command: &str, output: String| {
            assert_eq!(read(command, &output, false), None, "{command}: {output}");
        };
        for says in [
            "12 passed",
            "all 12 passed in the end",
            "note: 12 passed in 3 tries",
            "checked: Tests: 12 passed, 12 total",
            "# pass 12",
            " 12 pass\n 0 fail",
            "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.00s",
            "no tests ran in 0.01s",
            "ok  \texample.com/pkg\t0.012s",
        ] {
            none("just test", says.into());
        }
        // Cut, by the daemon or by the CLI.
        none("cargo test", format!("{ok}\n[truncated by clerse]"));
        none(
            "cargo test",
            format!("{ok}\n\n... [90 lines truncated] ...\n\n{ok}"),
        );
        none(
            "cargo test",
            format!("<persisted-output>\nPreview:\n{ok}\n"),
        );
        // A middle left out, of a tool that can have had more summaries there; or its own is cut.
        let cut = |start: &str, end: &str| format!("{start}\n[truncated by clerse]\n{end}");
        none(
            "cargo test",
            cut("running 12 tests", &format!("a ... ok\n{ok}")),
        );
        let net = "Passed!  - Failed:     0, Passed:     5, Skipped:     0, Total:     5";
        none("dotnet test", cut("a", &format!("b\n{net}")));
        none("pytest", cut("a", "12 passed in 0.12s"));
        none("pytest", cut("3 passed in 0.10s", "b\n12 passed in 0.12s"));
        none(
            "just test",
            cut("a", "b\n3 passed in 0.10s\n12 passed in 0.12s"),
        );
        none("npm test", cut("a", "# pass 10\n# fail 2"));
        none("yarn mocha", cut("a", "ing (3ms)\n  2 failing"));
        // Cargo has more summaries than the last lines show.
        none("cargo test 2>&1 | tail -4", ok.into());
        none(
            "cargo test",
            format!("still running in the background\n{ok}"),
        );
        // The tests passed, the command did not: its line keeps the reason.
        assert_eq!(read("cargo test && cargo clippy", ok, true), None);
    }

    /// The daemon keeps the start and the end of a long output.
    #[test]
    fn the_summary_is_read_from_the_end_that_was_kept() {
        let end = "PASS ui b\n     Summary [   3.2s] 212 tests run: 210 passed, 2 failed, 0 skipped\n        FAIL [   0.005s] ui a::b\nerror: test run failed";
        let output = format!("Exit code 100\n    Starting 212 tests\n[truncated by clerse]\n{end}");
        let says = read("cargo nextest run", &output, true);
        assert_eq!(says.as_deref(), Some("2 failed, 210 passed"));
        let output = "a\n[truncated by clerse]\nb\n  10 passing (25ms)\n  2 failing\n";
        let says = read("npx mocha", output, true);
        assert_eq!(says.as_deref(), Some("2 failed, 10 passed"));
    }

    #[test]
    fn a_result_is_read_once_and_dropped_when_no_longer_shown() {
        let t = |end, result: &str| ToolCall {
            input: serde_json::json!({ "command": "pytest" }),
            result: Some(result.into()),
            finished_at: Some(end),
            ..Default::default()
        };
        let first = test_counts(1, 0, &t(5, "12 passed in 0.1s")).unwrap();
        sweep_test_counts();
        let again = test_counts(1, 0, &t(5, "12 passed in 0.1s")).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        // Another result of the same call is read.
        let other = test_counts(1, 0, &t(6, "13 passed in 0.1s"));
        assert_eq!(other.as_deref(), Some("13 passed"));
        sweep_test_counts();
        sweep_test_counts();
        assert_eq!(KEPT.with_borrow(HashMap::len), 0);
    }
}
