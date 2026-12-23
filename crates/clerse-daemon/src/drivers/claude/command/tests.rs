use super::*;
use crate::drivers::process::SCRUBBED_ENV;

/// Launched from the app menu, `PATH` may lack the folder `claude` is in.
#[tokio::test]
async fn claude_off_path_is_found_in_a_usual_folder_or_the_install_is_explained() {
    let dir = tempfile::tempdir().unwrap();
    let (on_path, usual) = (dir.path().join("bin"), dir.path().join(".local/bin"));
    std::fs::create_dir_all(&on_path).unwrap();
    std::fs::create_dir_all(&usual).unwrap();
    let find = || find_cli(CLAUDE, Some(on_path.as_os_str()), [usual.clone()]);

    // None anywhere: spawning the bare name fails, and the chat says how to install it.
    let bin = find();
    assert_eq!(bin, Path::new("claude"));
    let e = Command::new(&bin)
        .env("PATH", &on_path)
        .spawn()
        .unwrap_err();
    assert!(spawn_error(&bin, &e).contains("claude.ai/install.sh"));
    // A path the user named is reported as it is.
    assert!(spawn_error(Path::new("/x/claude"), &e).starts_with("failed to start /x/claude"));

    std::fs::write(usual.join("claude"), "").unwrap();
    assert_eq!(find(), usual.join("claude"));
    std::fs::write(on_path.join("claude"), "").unwrap();
    assert_eq!(find(), on_path.join("claude"), "PATH wins");
}

#[test]
fn a_cli_is_looked_for_by_its_own_name_and_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let [on_path, usual, last] = ["path", "usual", "last"].map(|f| dir.path().join(f));
    let find = || {
        find_cli(
            "codex",
            Some(on_path.as_os_str()),
            [usual.clone(), last.clone()],
        )
    };
    for folder in [&on_path, &usual, &last] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("claude"), "").unwrap();
    }
    assert_eq!(find(), Path::new("codex"), "another CLI is not taken");
    for folder in [&last, &usual, &on_path] {
        std::fs::write(folder.join("codex"), "").unwrap();
        assert_eq!(find(), folder.join("codex"));
    }
}

/// The first account's CLI.
fn claude() -> Cli {
    Cli {
        account: 1,
        driver: Default::default(),
        bin: "claude".into(),
        config_dir: None,
    }
}

/// The value `cmd` sets for `key` (`None`: not set by us, so inherited or absent).
fn env_of(cmd: &Command, key: &str) -> Option<String> {
    (cmd.as_std().get_envs())
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
}

/// The finished command of a turn, a btw, a description and a question.
fn every_command(cli: &Cli) -> [Command; 4] {
    let p = Path::new("/");
    [
        command(cli, p, None, None, PermissionMode::Auto, None, None),
        aside_command(cli, p, None, None, None, None),
        describe_command(cli, p, None, None, None),
        question_command(cli, p, None, None, None, None),
    ]
}

#[test]
fn a_folders_own_settings_are_left_out_of_every_command_with_no_right_given() {
    for mut cmd in every_command(&claude()) {
        let args = |cmd: &Command| -> Vec<String> {
            let args = cmd.as_std().get_args();
            args.map(|a| a.to_string_lossy().into_owned()).collect()
        };
        let before = args(&cmd);
        assert_eq!(env_of(&cmd, ADDED_DIRS_CLAUDE_MD_ENV), None);
        leave_out_own_settings(&mut cmd, Path::new("/my repo"));
        let after = args(&cmd);
        assert_eq!(after[..before.len()], before);
        assert_eq!(
            after[before.len()..],
            ["--add-dir", "/my repo", "--setting-sources", "user"]
        );
        assert_eq!(env_of(&cmd, ADDED_DIRS_CLAUDE_MD_ENV).as_deref(), Some("1"));
    }
}

/// The CLI's own words for it: exit code 2 of this hook stops the reload.
#[test]
fn settings_that_are_used_are_held_as_they_were_at_the_start() {
    let mut cmd = Command::new("claude");
    keep_own_settings(&mut cmd);
    let args: Vec<_> = cmd.as_std().get_args().collect();
    assert_eq!(args[0], "--settings");
    let settings: serde_json::Value = serde_json::from_str(args[1].to_str().unwrap()).unwrap();
    let change = &settings["hooks"]["ConfigChange"][0];
    // Every source: a change that is let through makes the CLI read all of its settings again, the
    // held ones too (seen with 2.1.356, where the user's own file was touched).
    assert_eq!(change["matcher"], "*");
    assert_eq!(change["hooks"][0]["command"], "exit 2");
    assert_eq!(
        settings.as_object().unwrap().len(),
        1,
        "it sets nothing else"
    );
}

/// Account 1 is the CLI's default folder, also when the daemon was started from a shell with
/// another one: the variable is removed, not left to be inherited.
#[test]
fn an_account_without_a_folder_gets_none() {
    for cmd in every_command(&claude()) {
        let removed = |(k, v): (&OsStr, Option<&OsStr>)| k == CONFIG_DIR_ENV && v.is_none();
        assert!(cmd.as_std().get_envs().any(removed), "{cmd:?}");
    }
}

/// Checked on the finished command: the scrub must not take the account's folder away again.
#[test]
fn an_account_with_a_folder_gets_it() {
    let second = Cli {
        config_dir: Some("/x/.claude-2".into()),
        ..claude()
    };
    for cmd in every_command(&second) {
        assert_eq!(
            env_of(&cmd, CONFIG_DIR_ENV).as_deref(),
            Some("/x/.claude-2")
        );
    }
}

/// Every claude process (turn, btw, describe) is labelled `clerse`.
#[test]
fn every_claude_process_is_labelled_clerse() {
    for cmd in &every_command(&claude()) {
        assert_eq!(
            env_of(cmd, "CLAUDE_CODE_ENTRYPOINT").as_deref(),
            Some("clerse")
        );
        for k in SCRUBBED_ENV {
            assert!(
                cmd.as_std().get_envs().any(|(n, v)| n == *k && v.is_none()),
                "{k} not scrubbed"
            );
        }
    }
}

/// The owner can pick another label with `CLERSE_CLAUDE_ENTRYPOINT`; empty means unset.
#[test]
fn the_entrypoint_override_is_honoured() {
    assert_eq!(entrypoint_label(Some("sdk-ts".into())), "sdk-ts");
    assert_eq!(entrypoint_label(Some("".into())), "clerse");
    assert_eq!(entrypoint_label(None), "clerse");
}

/// A daemon started from a terminal inside Claude Code inherits `cli` or `sdk-cli`: the child
/// must still say `clerse` (run for real: `sh` prints what it got).
#[tokio::test]
async fn an_inherited_entrypoint_is_replaced() {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "printf %s \"$CLAUDE_CODE_ENTRYPOINT\""]);
    // Stands for the daemon's own environment: set before the label, like inheritance.
    cmd.env("CLAUDE_CODE_ENTRYPOINT", "sdk-cli");
    let out = finish_command(cmd, Path::new("/")).output().await.unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "clerse");
}

#[test]
fn allowlist_keeps_the_tools_the_permission_bridge_answers() {
    // ask.ndjson: Claude asks the user through `AskUserQuestion`. Unlisted = gone.
    assert!(TOOLS.split(',').any(|t| t == "AskUserQuestion"));
}

#[test]
fn command_scrubs_credentials_and_forks_on_resume() {
    let cmd = command(
        &claude(),
        Path::new("/"),
        Some("haiku"),
        None,
        PermissionMode::Auto,
        Some("S"),
        Some("U"),
    );
    let cmd = cmd.as_std();
    let args: Vec<_> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(args.windows(5).any(|w| w
        == [
            "--resume",
            "S",
            "--resume-session-at",
            "U",
            "--fork-session"
        ]));
    assert!(
        args.windows(2)
            .any(|w| w == ["--permission-prompt-tool", "stdio"])
    );
    assert!(
        args.windows(2).any(|w| w == ["--permission-mode", "auto"]),
        "the window's mode is said, so the user's own default never applies"
    );
    assert!(args.windows(2).any(|w| w == ["--model", "haiku"]));
    assert!(
        !args.iter().any(|a| a == "--effort"),
        "no effort unless asked"
    );
    let removed: Vec<_> = cmd
        .get_envs()
        .filter(|(_, v)| v.is_none())
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    for k in SCRUBBED_ENV {
        assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
    }
}

#[test]
fn effort_and_model_are_separate_argv_elements() {
    let args = |model: Option<&str>, effort| -> Vec<String> {
        command(
            &claude(),
            Path::new("/"),
            model,
            effort,
            PermissionMode::Auto,
            None,
            None,
        )
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
    };
    let a = args(Some("opus"), Some("xhigh"));
    assert!(a.windows(2).any(|w| w == ["--model", "opus"]));
    assert!(a.windows(2).any(|w| w == ["--effort", "xhigh"]));
    let a = args(None, None);
    assert!(!a.iter().any(|x| x == "--model" || x == "--effort"));
}

/// C23d Invariant 1: `aside_command` (btw) and `describe_command` keep their exact fixed
/// permission flags (`--permission-mode manual --permission-prompts none`, never a bridge tool
/// flag, never auto/plan/bypass).
#[test]
fn aside_and_describe_commands_pin_fixed_manual_no_prompt_flags() {
    let argv = |cmd: Command| -> Vec<String> {
        cmd.as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };
    let aside = argv(aside_command(
        &claude(),
        Path::new("/"),
        Some("haiku"),
        Some("low"),
        Some("S"),
        Some("U"),
    ));
    let describe = argv(describe_command(
        &claude(),
        Path::new("/"),
        Some("haiku"),
        Some("S"),
        Some("U"),
    ));
    for (label, args) in [("aside", &aside), ("describe", &describe)] {
        assert!(
            args.windows(2)
                .any(|w| w == ["--permission-mode", "manual"]),
            "{label}: {args:?}"
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["--permission-prompts", "none"]),
            "{label}: {args:?}"
        );
        assert!(
            !args.iter().any(|a| a == "--permission-prompt-tool"),
            "{label} must never attach the permission bridge: {args:?}"
        );
        for forbidden in [
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "bypassPermissions",
            "auto",
            "plan",
            "acceptEdits",
            "dontAsk",
        ] {
            assert!(
                !args.iter().any(|a| a == forbidden),
                "{label}: {forbidden} in {args:?}"
            );
        }
    }
    assert!(
        !aside.iter().any(|a| a == "--no-session-persistence"),
        "aside keeps its transcript for aside.branch: {aside:?}"
    );
    assert!(
        describe.iter().any(|a| a == "--no-session-persistence"),
        "describe never leaves a throwaway transcript: {describe:?}"
    );
    assert!(aside.windows(2).any(|w| w == ["--tools", TOOLS]));
    assert!(describe.windows(2).any(|w| w == ["--tools", ""]));
}

/// C23d Invariant 2: `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`,
/// `acceptEdits`, and `dontAsk` never appear in ANY command the daemon builds; every builder's
/// `--permission-mode` matches the exact allow-list.
#[test]
fn no_command_builder_ever_emits_banned_permission_flags() {
    let all_modes = [
        (PermissionMode::Auto, "auto"),
        (PermissionMode::Bypass, "bypassPermissions"),
    ];
    let mut built: Vec<(&'static str, &'static str, Vec<String>)> = Vec::new();
    for (mode, expected) in all_modes {
        let args = command(
            &claude(),
            Path::new("/"),
            Some("haiku"),
            Some("high"),
            mode,
            Some("S"),
            Some("U"),
        )
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
        built.push(("command", expected, args));
    }
    built.push((
        "aside_command",
        "manual",
        aside_command(
            &claude(),
            Path::new("/"),
            Some("haiku"),
            Some("high"),
            Some("S"),
            Some("U"),
        )
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect(),
    ));
    built.push((
        "describe_command",
        "manual",
        describe_command(
            &claude(),
            Path::new("/"),
            Some("haiku"),
            Some("S"),
            Some("U"),
        )
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect(),
    ));

    for (builder, expected_mode, args) in &built {
        let i = args
            .iter()
            .position(|a| a == "--permission-mode")
            .unwrap_or_else(|| panic!("{builder}: missing --permission-mode in {args:?}"));
        assert_eq!(
            args[i + 1],
            *expected_mode,
            "{builder}: wrong --permission-mode in {args:?}"
        );
        for banned in [
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "acceptEdits",
            "dontAsk",
        ] {
            assert!(
                !args.iter().any(|a| a == banned),
                "{builder}: banned token {banned} in {args:?}"
            );
        }
    }
}

#[test]
fn chat_command_tools_allowlist_stays_unchanged() {
    // ADR 0010 & ADR 0014: no describe tool is added to the chat or btw `--tools` allowlist,
    // keeping the prompt-cache prefix byte-for-byte unchanged.
    const EXPECTED_TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,\
WebFetch,Skill,ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";
    for cmd in [
        command(
            &claude(),
            Path::new("/"),
            None,
            None,
            PermissionMode::Auto,
            None,
            None,
        ),
        aside_command(&claude(), Path::new("/"), None, None, None, None),
    ] {
        let args: Vec<String> = cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let i = args.iter().position(|a| a == "--tools").expect("--tools");
        assert_eq!(args[i + 1], EXPECTED_TOOLS);
    }
}

#[test]
fn describe_command_has_no_tools_uses_chat_model_and_never_prompts() {
    let cmd = describe_command(
        &claude(),
        Path::new("/"),
        Some("sonnet"),
        Some("S"),
        Some("U"),
    );
    let std = cmd.as_std();
    let args: Vec<String> = std
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(args.windows(2).any(|w| w == ["--tools", ""]), "{args:?}");
    assert!(
        args.windows(2).any(|w| w == ["--model", "sonnet"]),
        "{args:?}"
    );
    assert!(
        args.windows(2)
            .any(|w| w == ["--permission-mode", "manual"]),
        "{args:?}"
    );
    assert!(
        args.windows(2)
            .any(|w| w == ["--permission-prompts", "none"]),
        "{args:?}"
    );
    assert!(
        args.iter().any(|a| a == "--no-session-persistence"),
        "{args:?}"
    );
    assert!(
        args.windows(5).any(|w| w
            == [
                "--resume",
                "S",
                "--resume-session-at",
                "U",
                "--fork-session"
            ]),
        "{args:?}"
    );
    assert!(!args.iter().any(|a| a == "--permission-prompt-tool"));
    assert!(!args.iter().any(|a| a == "--effort"));
    for banned in [
        "--dangerously-skip-permissions",
        "--allow-dangerously-skip-permissions",
        "bypassPermissions",
        "auto",
        "acceptEdits",
        "dontAsk",
    ] {
        assert!(!args.iter().any(|a| a == banned), "{banned} in {args:?}");
    }
    let removed: Vec<_> = std
        .get_envs()
        .filter(|(_, v)| v.is_none())
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    for k in SCRUBBED_ENV {
        assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
    }

    let no_model: Vec<String> = describe_command(&claude(), Path::new("/"), None, None, None)
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(!no_model.iter().any(|a| a == "--model"));
}
