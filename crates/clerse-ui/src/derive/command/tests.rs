use super::*;
use proptest::prelude::*;

fn operator(text: &str, operator: &Operator) -> String {
    let sign = &text[operator.at.clone()];
    let signs: &[&str] = match operator.kind {
        OperatorKind::And => &["&&"],
        OperatorKind::Or => &["||"],
        OperatorKind::Pipe => &["|", "|&"],
        OperatorKind::Semicolon => &[";"],
        OperatorKind::Background => &["&"],
        OperatorKind::LineEnd => &["\n"],
    };
    assert!(signs.contains(&sign), "{sign:?} is no {:?}", operator.kind);
    sign.replace('\n', "newline")
}

fn part(text: &str, split: &Split, part: &Part) -> String {
    let kind = match &part.kind {
        PartKind::Command => "command".to_string(),
        PartKind::Argument => "argument".to_string(),
        PartKind::Flag => "flag".to_string(),
        PartKind::Quoted => "quoted".to_string(),
        PartKind::Variable => "variable".to_string(),
        PartKind::Assignment => "assignment".to_string(),
        PartKind::Keyword => "keyword".to_string(),
        PartKind::Redirection { file: None } => "redirection".to_string(),
        PartKind::Redirection { file: Some(file) } => {
            format!("redirection to {}", &text[file.clone()])
        }
        PartKind::Comment => "comment".to_string(),
        PartKind::Heredoc { lines } => format!("heredoc of {lines}"),
        PartKind::HeredocEnd => "end".to_string(),
    };
    let of = part.of_command.map_or(String::new(), |c| {
        assert_eq!(split.parts[c].kind, PartKind::Command);
        assert_eq!(split.parts[c].step, part.step);
        format!(" of {}", &text[split.parts[c].at.clone()])
    });
    format!("{kind}{of}: {}", &text[part.at.clone()])
}

fn steps(text: &str) -> Vec<(String, Vec<String>)> {
    let split = split(text);
    let step = |(n, step): (usize, &Step)| {
        let led_by = step.led_by.as_ref().map(|o| operator(text, o));
        let inside = step.inside_step.map(|s| format!("inside {s}"));
        let cant_tell = step.cant_tell.then(|| "can't tell".to_string());
        let head: Vec<String> = [led_by, inside, cant_tell].into_iter().flatten().collect();
        let parts = split.parts.iter().filter(|p| p.step == n);
        let parts = parts.map(|p| part(text, &split, p)).collect();
        (head.join(", "), parts)
    };
    split.steps.iter().enumerate().map(step).collect()
}

fn check(text: &str, wanted: &[(&str, &[&str])]) {
    let owned = |(head, parts): &(&str, &[&str])| {
        let parts = parts.iter().map(ToString::to_string).collect();
        (head.to_string(), parts)
    };
    let wanted: Vec<(String, Vec<String>)> = wanted.iter().map(owned).collect();
    assert_eq!(steps(text), wanted, "{text}");
}

fn commands(text: &str) -> Vec<String> {
    let split = split(text);
    let runs = |p: &&Part| p.kind == PartKind::Command;
    let name = |p: &Part| text[p.at.clone()].to_string();
    split.parts.iter().filter(runs).map(name).collect()
}

fn cant_tell(text: &str) -> bool {
    split(text).steps[0].cant_tell
}

#[test]
fn a_simple_command_is_one_step() {
    check(
        "npm test -- --run src/login",
        &[(
            "",
            &[
                "command: npm",
                "argument of npm: test",
                "flag of npm: --",
                "flag of npm: --run",
                "argument of npm: src/login",
            ],
        )],
    );
}

#[test]
fn each_operator_leads_to_the_step_after_it() {
    check(
        "cd site && npm run build 2>&1 | tail -n 20 && du -h dist/* | sort -rh",
        &[
            ("", &["command: cd", "argument of cd: site"]),
            (
                "&&",
                &[
                    "command: npm",
                    "argument of npm: run",
                    "argument of npm: build",
                    "redirection: 2>&1",
                ],
            ),
            (
                "|",
                &["command: tail", "flag of tail: -n", "argument of tail: 20"],
            ),
            (
                "&&",
                &["command: du", "flag of du: -h", "argument of du: dist/*"],
            ),
            ("|", &["command: sort", "flag of sort: -rh"]),
        ],
    );
    check(
        "a || b; c & d |& e\nf",
        &[
            ("", &["command: a"]),
            ("||", &["command: b"]),
            (";", &["command: c"]),
            ("&", &["command: d"]),
            ("|&", &["command: e"]),
            ("newline", &["command: f"]),
        ],
    );
}

#[test]
fn a_heredoc_is_one_part_with_its_lines() {
    check(
        "cat > src/limits.json <<'EOF'\n{\n  \"photo\": \"8 MB\"\n}\nEOF\nnpm run check",
        &[
            (
                "",
                &[
                    "command: cat",
                    "redirection to src/limits.json: > src/limits.json",
                    "redirection: <<'EOF'",
                    "heredoc of 3: {\n  \"photo\": \"8 MB\"\n}\n",
                    "end: EOF",
                ],
            ),
            (
                "newline",
                &[
                    "command: npm",
                    "argument of npm: run",
                    "argument of npm: check",
                ],
            ),
        ],
    );
}

#[test]
fn a_risky_command_keeps_its_flags_and_paths() {
    check(
        "rm -rf dist node_modules && npm ci",
        &[
            (
                "",
                &[
                    "command: rm",
                    "flag of rm: -rf",
                    "argument of rm: dist",
                    "argument of rm: node_modules",
                ],
            ),
            ("&&", &["command: npm", "argument of npm: ci"]),
        ],
    );
}

#[test]
fn a_shell_given_a_text_cant_be_told() {
    check(
        "sh -c \"$(cat scripts/setup.txt)\"",
        &[
            (
                "can't tell",
                &[
                    "command: sh",
                    "flag of sh: -c",
                    "quoted of sh: \"$(cat scripts/setup.txt)\"",
                ],
            ),
            (
                "inside 0",
                &["command: cat", "argument of cat: scripts/setup.txt"],
            ),
        ],
    );
}

#[test]
fn what_cant_be_read_is_marked_and_the_rest_is_not() {
    for cmd in [
        "bash -c 'rm x'",
        "/bin/bash -lc 'rm x'",
        "bash -euo pipefail -c 'rm x'",
        "zsh -ic x",
        "bash",
        "bash -s x",
        "bash <<A\nrm x\nA",
        "bash $x",
        "bash <(curl x)",
        "sudo sh -c 'rm x'",
        "xargs -I{} sh -c 'rm {}'",
        "eval rm x",
        "su -c 'rm x'",
        "$x y",
        "${x} y",
        "$(which rm) y",
        "`which rm` y",
        "\"$x\" y",
        "r$x y",
        "sudo $x y",
        "sudo --not-known rm x",
        "env -S 'rm x'",
        "{rm,x}",
        "/bin/r? x",
        "$'rm' x",
        "'rm",
        "\\",
    ] {
        assert!(cant_tell(cmd), "{cmd}: {:?}", steps(cmd));
    }
    for cmd in [
        "bash x.sh -c",
        "bash -x x.sh",
        "bash -o pipefail x.sh",
        "bash --rcfile y x.sh",
        "bash --version",
        "echo eval $x",
        "\"rm\" x",
        "\\rm x",
        "[ -f x ]",
        "~/bin/x",
        "x=$(y)",
        "command -v bash",
        "sh() { x; }",
        "# eval",
    ] {
        assert!(!cant_tell(cmd), "{cmd}: {:?}", steps(cmd));
    }
    assert!(split("a | bash").steps[1].cant_tell);
    assert!(!split("a | bash").steps[0].cant_tell);
}

#[test]
fn a_shell_opened_by_sudo_and_text_in_a_flag_of_fish_cant_be_told() {
    for (cmd, marked) in [
        ("sudo -s", 0),
        ("sudo -i", 0),
        ("sudo --shell", 0),
        ("sudo --login", 0),
        ("sudo -Hs", 0),
        ("sudo -sH", 0),
        ("sudo -s -H", 0),
        ("sudo -s --", 0),
        ("sudo -i -u x", 0),
        ("sudo -iu x", 0),
        ("sudo -s A=1", 0),
        ("sudo -s > log", 0),
        ("sudo -i <<A\nrm x\nA", 0),
        ("(sudo -s)", 0),
        ("sudo -s; a", 0),
        ("echo 'rm x' | sudo -s", 1),
        ("a && sudo -i", 1),
        ("a $(sudo -s)", 1),
        ("sudo -s 'rm x; y'", 0),
        ("sudo -i 'rm x'", 0),
        ("sudo -s \"rm\tx\"", 0),
        ("sudo -s rm\\ x", 0),
        ("sudo -s 'rm;y'", 0),
        ("sudo -s 'a|b' c", 0),
        ("sudo -s '$x'", 0),
        ("sudo -s A=1 'rm x'", 0),
        ("fish -C 'x'", 0),
        ("fish -iC 'x'", 0),
        ("fish -C 'x' y.fish", 0),
        ("fish --command 'x'", 0),
        ("fish --command='x' y.fish", 0),
        ("fish --init-command 'x'", 0),
        ("fish --init-command 'x' y.fish", 0),
        ("fish --init-command='x' y.fish", 0),
        ("/usr/bin/fish -C 'x'", 0),
        ("a | fish -C 'x' y.fish", 1),
    ] {
        let marks: Vec<bool> = split(cmd).steps.iter().map(|s| s.cant_tell).collect();
        let wanted: Vec<bool> = (0..marks.len()).map(|n| n == marked).collect();
        assert_eq!(marks, wanted, "{cmd}: {:?}", steps(cmd));
    }
}

#[test]
fn a_command_behind_sudo_and_a_file_for_a_shell_are_told() {
    for cmd in [
        "sudo",
        "sudo -u x",
        "sudo -us",
        "sudo -s -l",
        "sudo -sl",
        "sudo -s --help",
        "sudo -s rm x",
        "sudo -i rm x",
        "sudo -Hs /bin/rm 'x; y'",
        "sudo -s \"rm\" x",
        "sudo -s [ -f x ]",
        "sudo -s A=1 rm x",
        "sudo -u s rm x",
        "sudo -s rm x; sudo -u x",
        "sudo 'a b'",
        "bash -C x.sh",
        "bash x.sh -C y",
        "fish x.fish",
        "fish x.fish -C y",
        "fish --no-config x.fish",
    ] {
        let split = split(cmd);
        assert!(
            split.steps.iter().all(|s| !s.cant_tell),
            "{cmd}: {:?}",
            steps(cmd)
        );
    }
}

#[test]
fn flags_belong_to_the_command_behind_sudo_and_the_like() {
    check(
        "A=1 sudo -u x rm -r y",
        &[(
            "",
            &[
                "assignment: A=1",
                "command: sudo",
                "flag of sudo: -u",
                "argument of sudo: x",
                "command: rm",
                "flag of rm: -r",
                "argument of rm: y",
            ],
        )],
    );
    for (cmd, wanted) in [
        ("sudo -ux rm y", "sudo rm"),
        ("sudo -nu x rm y", "sudo rm"),
        ("sudo --user x rm y", "sudo rm"),
        ("sudo --user=x rm y", "sudo rm"),
        ("sudo --user=\"$U\" rm y", "sudo rm"),
        ("sudo -l rm", "sudo"),
        ("/usr/bin/sudo -- rm y", "/usr/bin/sudo rm"),
        ("env -u B A=1 rm y", "env rm"),
        ("env - A=1 rm y", "env rm"),
        ("time -p rm y", "time rm"),
        ("x | xargs -0 -n 1 -P4 rm y", "x xargs rm"),
        ("x | xargs -I {} rm {}", "x xargs rm"),
        ("x | xargs", "x xargs"),
        ("sudo env A=1 time nice -n 5 rm y", "sudo env time nice rm"),
        ("nice -10 rm y", "nice rm"),
        ("timeout -k 5 10 rm y", "timeout rm"),
        ("command -v rm", "command"),
        ("nohup rm y &", "nohup rm"),
        ("doas -u x rm y", "doas rm"),
        ("exec -a x rm y", "exec rm"),
        ("exec > log", "exec"),
        ("time (rm y)", "time rm"),
    ] {
        assert_eq!(commands(cmd).join(" "), wanted, "{cmd}");
    }
}

#[test]
fn a_subcommand_behind_a_flag_belongs_to_its_command() {
    check(
        "git -C dir commit -m \"a && b\"",
        &[(
            "",
            &[
                "command: git",
                "flag of git: -C",
                "argument of git: dir",
                "argument of git: commit",
                "flag of git: -m",
                "quoted of git: \"a && b\"",
            ],
        )],
    );
}

#[test]
fn a_word_is_one_part_with_all_that_is_in_it() {
    check(
        r#"a --b="c d" "e \" $f" 'g'h $i ${j:-"k l"} $((1 + 2)) \"m n\ o - ''"#,
        &[(
            "",
            &[
                "command: a",
                r#"flag of a: --b="c d""#,
                r#"quoted of a: "e \" $f""#,
                "argument of a: 'g'h",
                "variable of a: $i",
                r#"variable of a: ${j:-"k l"}"#,
                "variable of a: $((1 + 2))",
                r#"argument of a: \"m"#,
                r"argument of a: n\ o",
                "argument of a: -",
                "quoted of a: ''",
            ],
        )],
    );
}

#[test]
fn a_substitution_holds_steps_of_its_own() {
    check(
        "a \"$(b $(c | d) -e)\" f && g",
        &[
            (
                "",
                &[
                    "command: a",
                    "quoted of a: \"$(b $(c | d) -e)\"",
                    "argument of a: f",
                ],
            ),
            (
                "inside 0",
                &["command: b", "variable of b: $(c | d)", "flag of b: -e"],
            ),
            ("inside 1", &["command: c"]),
            ("|, inside 1", &["command: d"]),
            ("&&", &["command: g"]),
        ],
    );
    check(
        "diff <(a) `b`x",
        &[
            (
                "",
                &[
                    "command: diff",
                    "variable of diff: <(a)",
                    "argument of diff: `b`x",
                ],
            ),
            ("inside 0", &["command: a"]),
            ("inside 0", &["command: b"]),
        ],
    );
}

#[test]
fn heredocs_belong_to_the_step_that_asked_for_them() {
    check(
        "cat <<A - <<-\"B C\" | wc\nd $(e)\nA\n\tf\n\n\tB C\ng",
        &[
            (
                "",
                &[
                    "command: cat",
                    "redirection: <<A",
                    "argument of cat: -",
                    "redirection: <<-\"B C\"",
                    "heredoc of 1: d $(e)\n",
                    "end: A",
                    "heredoc of 2: \tf\n\n",
                    "end: \tB C",
                ],
            ),
            ("|", &["command: wc"]),
            ("inside 0", &["command: e"]),
            ("newline", &["command: g"]),
        ],
    );
    check(
        "cat <<A\nA\nb <<C\nd",
        &[
            ("", &["command: cat", "redirection: <<A", "end: A"]),
            (
                "newline",
                &["command: b", "redirection: <<C", "heredoc of 1: d"],
            ),
        ],
    );
}

#[test]
fn a_redirection_names_the_file_it_opens() {
    check(
        "2> a b 3<c >&2 2>/dev/null &>>\"d e\" >|f <<<g >&h {fd}<>i 2>&1 >",
        &[(
            "",
            &[
                "redirection to a: 2> a",
                "command: b",
                "redirection to c: 3<c",
                "redirection: >&2",
                "redirection to /dev/null: 2>/dev/null",
                "redirection to \"d e\": &>>\"d e\"",
                "redirection to f: >|f",
                "redirection: <<<g",
                "redirection to h: >&h",
                "redirection to i: {fd}<>i",
                "redirection: 2>&1",
                "redirection: >",
            ],
        )],
    );
}

#[test]
fn a_redirection_from_a_command_names_no_file() {
    check(
        "a < <(b)",
        &[
            ("", &["command: a", "redirection: < <(b)"]),
            ("inside 0", &["command: b"]),
        ],
    );
}

#[test]
fn a_backslash_at_the_end_of_a_line_goes_on() {
    check(
        "a \\\n  -b c\\\nd && \\\ne \\",
        &[
            (
                "",
                &["command: a", "flag of a: -b", "argument of a: c\\\nd"],
            ),
            ("&&", &["command: e", "argument of e: \\"]),
        ],
    );
}

#[test]
fn a_step_goes_on_behind_an_operator_at_the_end_of_a_line() {
    check(
        "\n# a\n\nb && # c\n\n d # e\nf",
        &[
            ("", &["comment: # a"]),
            ("newline", &["command: b"]),
            ("&&", &["comment: # c", "command: d", "comment: # e"]),
            ("newline", &["command: f"]),
        ],
    );
}

#[test]
fn a_loop_names_only_what_it_runs() {
    check(
        "for f in a $(b); do rm $f; done > c",
        &[
            (
                "",
                &[
                    "keyword: for",
                    "argument: f",
                    "keyword: in",
                    "argument: a",
                    "variable: $(b)",
                ],
            ),
            ("inside 0", &["command: b"]),
            (";", &["keyword: do", "command: rm", "variable of rm: $f"]),
            (";", &["keyword: done", "redirection to c: > c"]),
        ],
    );
    for (cmd, wanted) in [
        ("for ((i=0; i<3; i++)); do rm x; done", "rm"),
        ("while ! a; do b; done", "a b"),
        ("if a; then b; elif c; then d; else e; fi", "a b c d e"),
        ("echo if then rm", "echo"),
        ("(cd a && rm b); c", "cd rm c"),
        ("{ rm a; } 2>&1", "rm"),
        ("rm() { a; }; b", "a b"),
        ("rm () {\n a\n}", "a"),
        ("function rm { a; }", "a"),
        ("function rm() { a; }", "a"),
        ("a=(rm x) b", "b"),
        ("a+=(\"$(b)\" rm)\nc", "b c"),
        ("a[1]=x b", "b"),
        ("((a = 1 << 2)) && b", "b"),
        ("[[ -f a && ( b < c || d =~ ^(e|f)$ ) ]] && g", "[[ g"),
        ("[[ a &&\n b ]]\nc", "[[ c"),
        ("[[ a ]]&&b; ([[ a ]])>c; [[ a ]]>b", "[[ b [[ [["),
        ("(case a in b) c;; esac) d; (case a in esac)|e", "c d e"),
        (
            "case $a in b|c) d;; (e|f)\n g;; *) h | i;; esac; j",
            "d g h i j",
        ),
        (
            "case a in\n  b)\n    c\n    ;;\n  d) e ;;\nesac\nf",
            "c e f",
        ),
        ("a $(case b in c) d;; esac) e; f", "a d f"),
    ] {
        assert_eq!(commands(cmd).join(" "), wanted, "{cmd}: {:?}", steps(cmd));
    }
}

#[test]
fn an_empty_text_has_no_steps() {
    for text in ["", " ", "\n\n", " \\\n", "&&", "()"] {
        check(text, &[]);
    }
}

fn is_between(text: &str) -> bool {
    let text = text.replace("\\\n", "");
    (text.chars()).all(|c| c.is_whitespace() || matches!(c, '&' | '|' | ';' | '(' | ')'))
}

fn gives_the_text_back(text: &str) {
    let split = split(text);
    let mut outer: Vec<usize> = vec![];
    let mut done = 0;
    let mut back = String::new();
    for (n, part) in split.parts.iter().enumerate() {
        assert!(!part.at.is_empty() && text.get(part.at.clone()).is_some());
        while outer
            .last()
            .is_some_and(|&o| split.parts[o].at.end <= part.at.start)
        {
            outer.pop();
        }
        match outer.last() {
            Some(&o) => {
                assert!(part.at.end <= split.parts[o].at.end, "{text:?}");
                assert!(split.steps[part.step].inside_step.is_some());
                assert_ne!(split.parts[o].step, part.step, "{text:?}");
            }
            None => {
                let between = &text[done..part.at.start];
                assert!(is_between(between), "{between:?} is lost of {text:?}");
                back += between;
                back += &text[part.at.clone()];
                done = part.at.end;
            }
        }
        outer.push(n);
    }
    assert!(
        is_between(&text[done..]),
        "{:?} is lost of {text:?}",
        &text[done..]
    );
    assert_eq!(back + &text[done..], text);
    for step in &split.steps {
        assert!(step.led_by.iter().all(|o| !operator(text, o).is_empty()));
    }
}

#[test]
fn a_text_of_256_kb_is_read_to_its_end() {
    for line in [
        "a \"$(b | c)\" -d > e && f; ",
        "$(",
        "cat <<A\n$(",
        "é\"'\n",
        "[[ ",
        "(",
    ] {
        gives_the_text_back(&line.repeat((256 << 10) / line.len()));
    }
}

proptest! {
    #[test]
    fn any_text_comes_back_from_its_parts(pieces in proptest::collection::vec(
        prop::sample::select(vec![
            "\"", "'", "`", "$(", "$((", "${", "}", "(", ")", "((", "))", "()", "\\", "#", " ",
            " ", " ", "\n", "\r\n", "\t", "<<A", "<<-A", "<<'A'", "A", "\nA\n", ";", ";;", "|", "&",
            "&&", "<(", ">", "<", "2>&1", "2", "$'", "case ", " esac", " in ", "é", "漢", "$x", "a=",
            "[[ ", " ]]", "for ", "do ", "function ", "sudo ", "env ", "timeout ", "-u", "--", "-c",
            "sh ", "eval ", "{ ", "*",
        ]),
        0..40,
    )) {
        gives_the_text_back(&pieces.concat());
    }

    #[test]
    fn any_letters_come_back_from_their_parts(text in "(?s).{0,200}") {
        gives_the_text_back(&text);
    }
}
