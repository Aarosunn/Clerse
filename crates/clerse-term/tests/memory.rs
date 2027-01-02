#![cfg(target_os = "linux")]

use clerse_term::{Size, Terminal};

const HISTORY: usize = 1_000_000;
const MARGIN: usize = 6_000_000;
const LONGEST_SEQUENCE_OF_THE_ENGINE: usize = 8 * 1024 * 1024;

fn most_memory_so_far() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let most = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let most = most.unwrap().trim().strip_suffix(" kB").unwrap();
    most.parse::<usize>().unwrap() * 1024
}

#[test]
fn no_flood_grows_the_memory_past_the_limit_of_the_history_and_a_margin() {
    let size = Size {
        columns: 80,
        rows: 24,
    };
    let before = most_memory_so_far();
    let mut terminal = Terminal::new(size, HISTORY).unwrap();
    let mut flood = |name: &str, times: usize, margin: usize, printed: &str| {
        for start in (0..times).step_by(1000) {
            let numbered = (start..start + 1000).map(|n| {
                let colour = format!("{};{};{}", n % 256, n / 256 % 256, n / 65536);
                let printed = printed.replace("{n}", &n.to_string());
                printed.replace("{colour}", &colour)
            });
            let chunk: String = numbered.collect();
            assert_eq!(terminal.write(chunk.as_bytes()), b"");
        }
        assert_eq!(terminal.look().unwrap().0.rows.len(), 24);
        terminal.last_command().unwrap();
        let grown = most_memory_so_far() - before;
        assert!(grown < HISTORY + margin, "{name}: {grown} bytes");
    };
    flood("lines", 200_000, MARGIN, "line {n}\r\n");
    let emoji = "\x1b[1;38;5;9m👩‍👩‍👧‍👦\x1b[m\r\n";
    flood("emoji", 200_000, MARGIN, emoji);
    flood("accents on one letter", 1_000_000, MARGIN, "\u{301}");
    let link = "\x1b]8;;http://a/{n}\x07a\x1b]8;;\x07\r\n";
    flood("links", 100_000, MARGIN, link);
    let colours = "\x1b[38;2;{colour}ma";
    flood("colours", 100_000, MARGIN, colours);
    let command = "\x1b]133;A\x07$ \x1b]133;B\x07a\r\n\x1b]133;C\x07";
    flood("commands", 100_000, MARGIN, command);
    let kilobyte = "a".repeat(1024);
    for (name, begin, margin) in [
        ("a picture without an end", "\x1b_Ga=T;", MARGIN),
        ("a title without an end", "\x1b\\\x1b]2;", MARGIN),
        (
            "a clipboard without an end",
            "\x07\x1b]52;c;",
            MARGIN + LONGEST_SEQUENCE_OF_THE_ENGINE,
        ),
    ] {
        flood(name, 1000, margin, begin);
        flood(name, 30_000, margin, &kilobyte);
    }
}
