use super::*;
use clerse_protocol::keeper::{Env, Open};
use clerse_protocol::{ShellName, TerminalBytes, TerminalShown};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const WAIT: Duration = Duration::from_secs(30);

fn the_real_program() -> PathBuf {
    let built = std::process::Command::new(env!("CARGO"))
        .args(["build", "--offline", "--locked", "-p", "clerse-shells"])
        .arg("--message-format=json")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{said}");
    let parts = built.stdout.split(|byte| *byte == b'\n');
    let named = parts.filter_map(|part| serde_json::from_slice::<Value>(part).ok());
    let mut program = named.filter_map(|part| part["executable"].as_str().map(PathBuf::from));
    program.next_back().expect("cargo names the program")
}

fn that_ends_soon_when_empty(program: &Path, folder: &Path) -> PathBuf {
    let start = folder.join("start");
    let text = format!(
        "#!/bin/sh\nexec '{}' \"$@\" --empty-ms 200\n",
        program.display()
    );
    std::fs::write(&start, text).unwrap();
    std::fs::set_permissions(&start, std::fs::Permissions::from_mode(0o700)).unwrap();
    start
}

struct ClosesIt<'a>(&'a Path, ShellName);

impl Drop for ClosesIt<'_> {
    fn drop(&mut self) {
        if let Ok(mut keeper) = std::os::unix::net::UnixStream::connect(self.0.join(SOCKET)) {
            let shell = self.1.clone();
            let call = Call::Close {
                shell,
                anyway: true,
            };
            let line = encode(&Request { id: 1, call });
            if keeper.write_all(line.as_bytes()).is_ok() {
                std::io::BufRead::lines(std::io::BufReader::new(keeper)).next();
            }
        }
    }
}

#[tokio::test]
async fn the_real_keeper_starts_opens_shows_and_ends() {
    let program = tokio::task::spawn_blocking(the_real_program).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let (database, socket) = (data.join("canvas.db"), data.join("s"));
    let claimed = crate::lock::claim_data(&database, &socket);
    let _holds_the_data = claimed.await.unwrap();
    let start = that_ends_soon_when_empty(&program, dir.path());
    let keeper = Arc::new(Keeper::new(data.clone(), Some(start)));
    let (hears, mut news) = mpsc::unbounded_channel();
    let (line, serves) = Line::to(keeper.clone(), Hears::All(hears));
    tokio::spawn(serves);

    let none = line.asks(Call::List {}, WAIT).await;
    assert_eq!(none.err(), Some(Fail::NoKeeper));
    let shell = ShellName("0123456789abcdef".repeat(2));
    let open = Open {
        shell: shell.clone(),
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "read word; echo \"<$word>\"; read word".into()],
        folder: data.to_str().unwrap().into(),
        env: Env(vec![]),
        cols: 80,
        rows: 24,
    };
    let _in_the_end = ClosesIt(&data, shell.clone());
    let held = loop {
        match line.asks(Call::Open(open.clone()), WAIT).await {
            Ok(answer) => break read::<HeldShell>(answer.value).unwrap(),
            Err(Fail::NoKeeper) => keeper.start().await.unwrap(),
            Err(Fail::NotAsked | Fail::NotAnswered) => {}
            Err(why) => panic!("{why:?}"),
        }
    };
    assert_eq!((held.cols, held.rows), (80, 24));
    let write = Call::Write {
        shell: shell.clone(),
        data: TerminalBytes(b"word\n".to_vec()),
        answer: false,
    };
    line.asks(write, WAIT).await.map(drop).unwrap();
    let (mut shown, mut from) = (vec![], 0);
    while !String::from_utf8_lossy(&shown).contains("<word>") {
        let wanted = Call::Read {
            shell: shell.clone(),
            from,
            wait: true,
            most: None,
            skip: false,
        };
        let answer = line.asks(wanted, WAIT).await.map(|answer| answer.value);
        let part: TerminalShown = read(answer.unwrap()).unwrap();
        assert!(part.end > from, "it shows the word");
        from = part.end;
        shown.extend(part.pieces.into_iter().flat_map(|piece| piece.data.0));
    }
    let close = Call::Close {
        shell,
        anyway: true,
    };
    while news.try_recv().is_ok() {}
    line.asks(close, WAIT).await.map(drop).unwrap();
    let ended = async { while !matches!(news.recv().await, Some(News::Ended) | None) {} };
    timeout(WAIT, ended).await.expect("the keeper ends");
    let none_lives = async {
        loop {
            match line.asks(Call::List {}, WAIT).await {
                Err(Fail::NoKeeper) => return,
                Err(Fail::NotAsked | Fail::NotAnswered | Fail::NotReached) => {}
                other => panic!("{:?}", other.err()),
            }
        }
    };
    timeout(WAIT, none_lives).await.expect("its lock is free");
}
