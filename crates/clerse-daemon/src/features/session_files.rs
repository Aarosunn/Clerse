#[cfg(test)]
mod tests {
    use crate::features::transcripts::cwd_key;
    use crate::{SessionFile, SessionFiles};
    use proptest::prelude::*;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    const UUID_1: &str = "11111111-1111-4111-8111-111111111111";
    const UUID_2: &str = "22222222-2222-4222-8222-222222222222";
    const UUID_3: &str = "33333333-3333-4333-8333-333333333333";
    const UUID_MID: &str = "55555555-5555-4555-8555-555555555555";
    const UUID_HI: &str = "ffffffff-ffff-4fff-8fff-ffffffffffff";
    const UUID_LO: &str = "00000000-0000-4000-8000-000000000000";

    const PROJECT: &str = "/tmp/clerse-session-files-proj";

    fn setup_dir() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let pdir = root.join(cwd_key(PROJECT));
        std::fs::create_dir_all(&pdir).unwrap();
        (dir, root, pdir)
    }

    fn write_jsonl(pdir: &Path, id: &str, lines: &[&str]) -> PathBuf {
        let path = pdir.join(format!("{id}.jsonl"));
        let mut body = lines.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        std::fs::write(&path, body).unwrap();
        path
    }

    #[cfg(unix)]
    struct RestoreMode(PathBuf);

    #[cfg(unix)]
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o644));
        }
    }

    fn ts_ms(iso: &str) -> i64 {
        iso.parse::<jiff::Timestamp>().unwrap().as_millisecond()
    }

    #[test]
    fn titles_prefer_user_then_claude_then_first_typed_message_and_sort_newest_first() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"first typed prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"reply"}]}}"#,
                r#"{"type":"custom-title","customTitle":"Earlier name","timestamp":"2026-12-25T10:00:06.000Z"}"#,
                r#"{"type":"custom-title","customTitle":"My renamed session","timestamp":"2026-12-25T10:00:07.000Z"}"#,
                r#"{"type":"ai-title","aiTitle":"Claude auto name","timestamp":"2026-12-25T10:00:08.000Z"}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","entrypoint":"sdk-cli","timestamp":"2026-12-25T12:00:00.000Z","message":{"role":"user","content":"script prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T12:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}"#,
                r#"{"type":"ai-title","aiTitle":"Claude generated title","timestamp":"2026-12-25T12:00:06.000Z"}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T11:00:00.000Z","message":{"role":"user","content":"  Fix the   parser\n\nwith care  "}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T11:00:02.000Z","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}"#,
            ],
        );

        let long_prompt = format!("{} café", "word ".repeat(30));
        let long_row = serde_json::json!({
            "type": "user",
            "timestamp": "2026-12-25T09:00:00.000Z",
            "message": {"role": "user", "content": long_prompt}
        })
        .to_string();
        write_jsonl(&pdir, UUID_LO, &[&long_row]);

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));

        assert_eq!(got.len(), 4);
        assert_eq!(
            got[..3],
            [
                SessionFile {
                    id: UUID_2.into(),
                    title: Some("Claude generated title".into()),
                    last_used: ts_ms("2026-12-25T12:00:06.000Z"),
                    messages: 2,
                    entrypoint: Some("sdk-cli".into()),
                },
                SessionFile {
                    id: UUID_3.into(),
                    title: Some("Fix the parser with care".into()),
                    last_used: ts_ms("2026-12-25T11:00:02.000Z"),
                    messages: 2,
                    entrypoint: None,
                },
                SessionFile {
                    id: UUID_1.into(),
                    title: Some("My renamed session".into()),
                    last_used: ts_ms("2026-12-25T10:00:08.000Z"),
                    messages: 2,
                    entrypoint: Some("cli".into()),
                },
            ]
        );
        assert_eq!(got[3].id, UUID_LO);
        let long_title = got[3].title.as_deref().unwrap();
        assert!(long_title.chars().count() <= 80);
        assert!(long_title.ends_with('…'));
        assert!(long_title.starts_with("word word"));
    }

    #[test]
    fn missing_timestamp_falls_back_to_file_mtime_and_image_only_has_no_title() {
        let (_guard, root, pdir) = setup_dir();
        let file = write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","data":"AAAA"}}]}}"#,
            ],
        );
        let mtime = file
            .metadata()
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 1);
        assert_eq!(got[0].title, None);
        assert!((got[0].last_used - mtime).abs() <= 1);
    }

    #[test]
    fn tool_results_and_multi_row_replies_count_each_message_once() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","isMeta":true,"timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"<local-command-caveat>ignored</local-command-caveat>"}}"#,
                r#"{"type":"user","entrypoint":"clerse","timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Read lib.rs and explain"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:02.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"thinking","thinking":"let me check"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:03.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"text","text":"Reading it now."}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:04.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Read","input":{"file_path":"lib.rs"}}]}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"fn main() {}"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:06.000Z","message":{"id":"msg_2","role":"assistant","content":[{"type":"thinking","thinking":"got it"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:07.000Z","message":{"id":"msg_2","role":"assistant","content":[{"type":"text","text":"It defines main."}]}}"#,
                r#"{"type":"user","isCompactSummary":true,"timestamp":"2026-12-25T10:00:08.000Z","message":{"role":"user","content":"summary of earlier chat"}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:09.000Z","message":{"role":"user","content":[{"type":"text","text":"Now add tests"},{"type":"image","source":{"type":"base64","data":"AAAA"}}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:10.000Z","message":{"id":"msg_3","role":"assistant","content":[{"type":"text","text":"Added."}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:11.000Z","message":{"id":"msg_3","role":"assistant","content":[{"type":"text","text":"All green."}]}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 4);
        assert_eq!(got[0].title.as_deref(), Some("Read lib.rs and explain"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("clerse"));
    }

    #[test]
    fn subagent_sidechain_rows_are_ignored() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","isSidechain":true,"entrypoint":"sdk-cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"subagent first prompt"}}"#,
                r#"{"type":"custom-title","isSidechain":true,"customTitle":"Subagent title"}"#,
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Main prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:02.000Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Agent"}]}}"#,
                r#"{"type":"user","isSidechain":true,"timestamp":"2026-12-25T10:00:03.000Z","message":{"role":"user","content":"Explore the codebase"}}"#,
                r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-12-25T10:00:04.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Found it"}]}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"Found it"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:06.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Done"}]}}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","isSidechain":true,"timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Only a subagent"}}"#,
                r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-12-25T10:00:02.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Subagent reply"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Main prompt"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("cli"));
    }

    #[test]
    fn unknown_rows_and_session_owner_are_skipped() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"session-owner","accountId":"acct_secret_999","email":"secret@example.invalid","entrypoint":"leaked","timestamp":"2026-12-25T23:59:59.000Z"}"#,
                r#"{"type":"file-history-snapshot","messageId":"m0","snapshot":{"trackedFileBackups":{}}}"#,
                r#"{"type":"future-v9-event","nested":{"a":[1,2,3]},"extra":true}"#,
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","unknownField":42,"message":{"role":"user","content":"Hello world"}}"#,
                r#"{"type":"progress","data":{"type":"hook_progress"}}"#,
                r#"{"type":"assistant","timestamp":12345,"entrypoint":null,"message":{"role":"assistant","content":[{"type":"text","text":"Hi!"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Hello world"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("cli"));
        assert_eq!(got[0].last_used, ts_ms("2026-12-25T10:00:00.000Z"));
        let debug = format!("{:?}", got[0]);
        assert!(!debug.contains("acct_secret_999"));
        assert!(!debug.contains("secret@example.invalid"));
        assert!(!debug.contains("leaked"));
    }

    #[test]
    fn cut_last_line_and_broken_json_are_skipped() {
        let (_guard, root, pdir) = setup_dir();

        let path = pdir.join(format!("{UUID_1}.jsonl"));
        let raw = concat!(
            r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Still readable"}}"#,
            "\n",
            "{not valid json at all\n",
            r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Yes"}]}}"#,
            "\n",
            r#"{"type":"user","message":{"role":"user","content":"half written last lin"#,
        );
        std::fs::write(&path, raw).unwrap();

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Still readable"));
        assert_eq!(got[0].last_used, ts_ms("2026-12-25T10:00:05.000Z"));
    }

    #[test]
    fn empty_and_bookkeeping_only_files_are_omitted() {
        let (_guard, root, pdir) = setup_dir();

        std::fs::write(pdir.join(format!("{UUID_1}.jsonl")), "").unwrap();
        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"queue-operation","operation":"enqueue"}"#,
                r#"{"type":"file-history-snapshot","snapshot":{}}"#,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Real session"}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_3);
        assert_eq!(got[0].messages, 1);
    }

    #[test]
    fn symlinks_wrong_names_and_symlinked_project_dir_are_left_alone() {
        let (_guard, root, pdir) = setup_dir();

        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("outside.jsonl");
        std::fs::write(
            &secret,
            r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Outside secret"}}"#,
        )
        .unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&secret, pdir.join(format!("{UUID_2}.jsonl"))).unwrap();

        std::fs::create_dir(pdir.join(format!("{UUID_3}.jsonl"))).unwrap();

        for bad_name in [
            ".credentials.json",
            "sessions-index.json",
            "not-a-uuid.jsonl",
            &format!("{}.jsonl", UUID_1.to_ascii_uppercase()),
            &format!("agent-{UUID_1}.jsonl"),
            &format!("{UUID_1}.json"),
        ] {
            std::fs::write(
                pdir.join(bad_name),
                r#"{"type":"user","message":{"role":"user","content":"Wrong name"}}"#,
            )
            .unwrap();
        }

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Valid regular file"}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_1);

        #[cfg(unix)]
        {
            let linked_proj = "/tmp/clerse-symlinked-proj";
            std::os::unix::fs::symlink(outside.path(), root.join(cwd_key(linked_proj))).unwrap();
            let linked_file = outside.path().join(format!("{UUID_1}.jsonl"));
            std::fs::write(
                &linked_file,
                r#"{"type":"user","message":{"role":"user","content":"Escaped"}}"#,
            )
            .unwrap();
            assert!(cache.list(&root, Path::new(linked_proj)).is_empty());
        }

        assert!(
            cache
                .list(&root, Path::new("/tmp/does-not-exist-proj"))
                .is_empty()
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_between_two_good_ones_does_not_spoil_list() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_LO,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"First good"}}"#,
            ],
        );
        let mid = write_jsonl(
            &pdir,
            UUID_MID,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T11:00:00.000Z","message":{"role":"user","content":"Unreadable middle"}}"#,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_HI,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T12:00:00.000Z","message":{"role":"user","content":"Second good"}}"#,
            ],
        );

        std::fs::set_permissions(&mid, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore = RestoreMode(mid.clone());
        assert!(std::fs::File::open(&mid).is_err());

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        let ids: Vec<&str> = got.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec![UUID_HI, UUID_LO]);
    }

    #[cfg(unix)]
    #[test]
    fn second_listing_reuses_cache_for_unchanged_file_and_rereads_grown_file() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();
        let file = write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Turn one"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Reply one"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let first = cache.list(&root, Path::new(PROJECT));
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].messages, 2);

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore = RestoreMode(file.clone());
        assert!(std::fs::File::open(&file).is_err());

        let second = cache.list(&root, Path::new(PROJECT));
        assert_eq!(second, first);

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        writeln!(
            f,
            r#"{{"type":"user","timestamp":"2026-12-25T10:01:00.000Z","message":{{"role":"user","content":"Turn two"}}}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"type":"assistant","timestamp":"2026-12-25T10:01:05.000Z","message":{{"role":"assistant","content":[{{"type":"text","text":"Reply two"}}]}}}}"#
        )
        .unwrap();
        drop(f);

        let third = cache.list(&root, Path::new(PROJECT));
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].messages, 4);
        assert_eq!(third[0].last_used, ts_ms("2026-12-25T10:01:05.000Z"));

        std::fs::remove_file(&file).unwrap();
        assert!(cache.list(&root, Path::new(PROJECT)).is_empty());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        #[test]
        fn random_cut_and_mixed_bytes_never_panic(
            prefix in prop::collection::vec(any::<u8>(), 0..512),
            cut in 0usize..512,
            suffix in prop::collection::vec(any::<u8>(), 0..512),
        ) {
            let (_guard, root, pdir) = setup_dir();
            let valid = concat!(
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"hello"}}"#,
                "\n",
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"world"}]}}"#,
                "\n",
            ).as_bytes();
            let cut = cut.min(valid.len());
            let mut mixed = Vec::with_capacity(prefix.len() + cut + suffix.len() + 2);
            mixed.extend_from_slice(&prefix);
            mixed.push(b'\n');
            mixed.extend_from_slice(&valid[..cut]);
            mixed.extend_from_slice(&suffix);
            std::fs::write(pdir.join(format!("{UUID_1}.jsonl")), &mixed).unwrap();
            let mut cache = SessionFiles::new();
            let _ = cache.list(&root, Path::new(PROJECT));
        }
    }
}
