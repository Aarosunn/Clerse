#[cfg(test)]
mod tests {
    use super::*;

    const STYLE: &str = "\x1b[1;4:3;38;5;200;48:2::1:2:3m";
    const ONE_OF_EACH: [&str; 41] = [
        "\x1b[0m",
        STYLE,
        "\x1b[3;91;58;2;9;8;7m",
        "\x1b7",
        "\x1b8",
        "\x1b[s",
        "\x1b[u",
        "\x1b[?1048h",
        "\x1b[?1048l",
        "\x1b[?47h",
        "\x1b[?47l",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1b[?1;25;2004h",
        "\x1b[?1;25;2004l",
        "\x1b[?7l",
        "\x1b[4h",
        "\x1b[?6h",
        "\x1b[?6l",
        "\x1b[?12l",
        "\x1b[?69h",
        "\x1b[?69l",
        "\x1b[5;70s",
        "\x1b[3;20r",
        "\x1b[r",
        "\x1b[?1002h",
        "\x1b[?1006h",
        "\x1b[?1000l",
        "\x1b[?1006l",
        "\x1b=",
        "\x1b(0",
        "\x1b)A",
        "\x0e",
        "\x0f",
        "\x1bo",
        "\x1b[4 q",
        "\x1b[>5u",
        "\x1b[<u",
        "\x1b[=8;2u",
        "\x1b[>4;2m",
        "\x1b[!p",
    ];

    fn reader(printed: &str) -> Before {
        let mut before = Before::default();
        before.read(printed.as_bytes());
        before
    }

    fn start(printed: &str) -> String {
        String::from_utf8(reader(printed).start()).unwrap()
    }

    fn assert_starts(expected: &[(&str, &str)]) {
        for (printed, expected) in expected {
            assert_eq!(start(printed), *expected, "after {printed:?}");
        }
    }

    #[test]
    fn plain_text_needs_no_start() {
        assert_starts(&[("", ""), ("ls\r\nü漢😀\r\n", "")]);
    }

    #[test]
    fn colors_and_style_last_until_they_are_reset() {
        assert_starts(&[
            ("\x1b[1;31mred", "\x1b[0m\x1b[1m\x1b[38;5;1m"),
            ("\x1b[1;31mred\x1b[0m", ""),
            ("\x1b[1;31mred\x1b[m", ""),
            ("\x1b[31;m", "\x1b[0m\x1b[38;5;1m"),
            ("\x1b[31m\x1b[;1m", "\x1b[0m\x1b[1m"),
            ("\x1b[1;31m\x1b[39m", "\x1b[0m\x1b[1m"),
            ("\x1b[1;31m\x1b[22m", "\x1b[0m\x1b[38;5;1m"),
            ("\x1b[41;97m", "\x1b[0m\x1b[38;5;15m\x1b[48;5;1m"),
            ("\x1b[41;97m\x1b[49m", "\x1b[0m\x1b[38;5;15m"),
            ("\x1b[107m", "\x1b[0m\x1b[48;5;15m"),
            ("\x1b[38;5;200;1m", "\x1b[0m\x1b[1m\x1b[38;5;200m"),
            ("\x1b[38:5:200;1m", "\x1b[0m\x1b[1m\x1b[38;5;200m"),
            ("\x1b[48;2;1;2;3;1m", "\x1b[0m\x1b[1m\x1b[48;2;1;2;3m"),
            ("\x1b[48:2:1:2:3;1m", "\x1b[0m\x1b[1m\x1b[48;2;1;2;3m"),
            ("\x1b[48:2::1:2:3;1m", "\x1b[0m\x1b[1m\x1b[48;2;1;2;3m"),
            ("\x1b[58;5;9m", "\x1b[0m\x1b[58;5;9m"),
            ("\x1b[58;5;9m\x1b[59m", ""),
            ("\x1b[4m", "\x1b[0m\x1b[4:1m"),
            ("\x1b[21m", "\x1b[0m\x1b[4:2m"),
            ("\x1b[4:3m", "\x1b[0m\x1b[4:3m"),
            ("\x1b[4:3m\x1b[4:0m", ""),
            ("\x1b[4:3m\x1b[24m", ""),
        ]);
        for (on, off) in [
            (1, 22),
            (2, 22),
            (3, 23),
            (5, 25),
            (7, 27),
            (8, 28),
            (9, 29),
            (53, 55),
        ] {
            let switched_on = format!("\x1b[{on}m");
            assert_eq!(start(&switched_on), format!("\x1b[0m\x1b[{on}m"));
            assert_eq!(start(&format!("{switched_on}\x1b[{off}m")), "");
        }
    }

    #[test]
    fn a_mode_keeps_its_last_value() {
        for mode in ["?1", "?7", "?25", "?1004", "?1007", "?2004", "?66", "4"] {
            let on = format!("\x1b[{mode}h");
            let off = format!("\x1b[{mode}l");
            assert_eq!(start(&on), on);
            assert_eq!(start(&off), off);
            assert_eq!(start(&format!("{on}{off}")), off);
            assert_eq!(start(&format!("{off}{on}")), on);
        }
        assert_starts(&[
            ("\x1b=", "\x1b[?66h"),
            ("\x1b=\x1b>", "\x1b[?66l"),
            ("\x1b[?2004;1h", "\x1b[?1h\x1b[?2004h"),
            ("\x1b[?4h\x1b[1h", ""),
        ]);
    }

    #[test]
    fn the_picture_is_never_held_back() {
        assert_starts(&[("\x1b[?2026h", ""), ("\x1b[?1;2026h", "\x1b[?1h")]);
    }

    #[test]
    fn the_mouse_has_one_mode_and_one_format() {
        assert_starts(&[
            ("\x1b[?1000h\x1b[?1006h", "\x1b[?1000h\x1b[?1006h"),
            ("\x1b[?1000;1002;1003;1015;1006h", "\x1b[?1003h\x1b[?1006h"),
            ("\x1b[?1000;1006h\x1b[?1000l", "\x1b[?1006h"),
            ("\x1b[?1003;1006h\x1b[?1006;1003l", ""),
        ]);
    }

    #[test]
    fn the_full_screen_comes_before_what_belongs_to_it() {
        assert_starts(&[
            ("\x1b[?1049h", "\x1b[?1049h"),
            ("\x1b[?1047h", "\x1b[?1049h"),
            ("\x1b[?47h", "\x1b[?1049h"),
            ("\x1b[?1049h\x1b[?1049l", ""),
            ("\x1b[?1047h\x1b[?1047l", ""),
            ("\x1b[?47h\x1b[?47l", ""),
            (
                "\x1b[>1u\x1b[?1049h\x1b[>3u\x1b[2;9r\x1b[7m",
                "\x1b[>1u\x1b[?1049h\x1b[>3u\x1b[0m\x1b[7m\x1b[2;9r",
            ),
            ("\x1b[>1u\x1b[?1049h\x1b[>3u\x1b[?1049l", "\x1b[>1u"),
        ]);
    }

    #[test]
    fn leaving_the_full_screen_brings_the_old_style_back() {
        let in_vim = "\x1b[3m\x1b[?1049h\x1b[0;7m";
        assert_starts(&[
            (in_vim, "\x1b[0m\x1b[3m\x1b[?1049h\x1b[0m\x1b[7m"),
            (&format!("{in_vim}\x1b[?1049l"), "\x1b[0m\x1b[3m\x1b7"),
            (
                &format!("{in_vim}\x1b[?47l"),
                "\x1b[0m\x1b[3m\x1b7\x1b[0m\x1b[7m",
            ),
        ]);
    }

    #[test]
    fn a_saved_cursor_brings_its_style_and_letter_set_back() {
        for (save, restore) in [
            ("\x1b7", "\x1b8"),
            ("\x1b[s", "\x1b[u"),
            ("\x1b[?1048h", "\x1b[?1048l"),
        ] {
            let saved = format!("\x1b[3m\x1b(0\x1b[?6h{save}");
            let state = "\x1b[0m\x1b[3m\x1b(0\x1b[?6h\x1b7";
            assert_eq!(start(&saved), state);
            let changed = format!("{saved}\x1b[0m\x1b(B\x1b[?6l");
            assert_eq!(start(&changed), format!("{state}\x1b[0m\x1b(B\x1b[?6l"),);
            assert_eq!(start(&format!("{changed}{restore}")), state);
            assert_eq!(start(&format!("\x1b[3m{restore}")), "");
        }
    }

    #[test]
    fn the_scroll_area_lasts_until_it_is_the_whole_screen() {
        assert_starts(&[
            ("\x1b[3;20r", "\x1b[3;20r"),
            ("\x1b[3r", "\x1b[3;0r"),
            ("\x1b[3;20r\x1b[r", ""),
            ("\x1b[3;20r\x1b[1r", ""),
            ("\x1b[3;20r\x1b[9;9r", "\x1b[3;20r"),
            ("\x1b[3;20r\x1b[0;1r", "\x1b[3;20r"),
            ("\x1b[3;20r\x1b[1;2;3r", "\x1b[3;20r"),
            ("\x1b[5;70s", ""),
            ("\x1b[?69h\x1b[5;70s", "\x1b[?69h\x1b[5;70s"),
            ("\x1b[?69h\x1b[5;70s\x1b[s", "\x1b[?69h"),
            ("\x1b[?69h\x1b[5;70s\x1b[?69h", "\x1b[?69h\x1b[5;70s"),
            ("\x1b[?69h\x1b[5;70s\x1b[?69l", ""),
        ]);
    }

    #[test]
    fn a_new_size_ends_the_scroll_area() {
        let mut before = reader("\x1b[?1h\x1b[3;20r\x1b[?69h\x1b[5;70s");
        before.resized();
        assert_eq!(before.start(), b"\x1b[?1h\x1b[?69h");
    }

    #[test]
    fn letter_sets_and_which_one_is_used() {
        assert_starts(&[
            ("\x1b(0", "\x1b(0"),
            ("\x1b(0\x1b(B", ""),
            ("\x1b)0\x0e", "\x1b)0\x0e"),
            ("\x1b)0\x0e\x0f", "\x1b)0"),
            ("\x1b*A\x1bn", "\x1b*A\x1bn"),
            ("\x1b+A\x1bo", "\x1b+A\x1bo"),
            ("\x1b(0\x1b(K", "\x1b(0"),
            ("\x1b[3\x0e1m", "\x1b[0m\x1b[38;5;1m\x0e"),
            ("\x1b]0;\x0e\x07", ""),
        ]);
    }

    #[test]
    fn the_shape_of_the_cursor() {
        assert_starts(&[
            ("\x1b[5 q", "\x1b[5 q"),
            ("\x1b[5 q\x1b[0 q", ""),
            ("\x1b[5 q\x1b[ q", ""),
            ("\x1b[5 q\x1b[7 q", "\x1b[5 q"),
            ("\x1b[5 q\x1b[?12l", "\x1b[6 q"),
            ("\x1b[?12l", "\x1b[?12l"),
            ("\x1b[?12h\x1b[4 q", "\x1b[4 q"),
        ]);
        for number in 1..=6 {
            let shape = format!("\x1b[{number} q");
            assert_eq!(start(&shape), shape);
        }
    }

    #[test]
    fn each_screen_has_its_own_cursor_shape() {
        let in_vim = "\x1b[6 q\x1b[?1049h\x1b[2 q";
        assert_starts(&[
            (in_vim, in_vim),
            ("\x1b[6 q\x1b[?1049h", "\x1b[6 q\x1b[?1049h"),
            (
                "\x1b[6 q\x1b[?1049h\x1b[0 q\x1b[?12l",
                "\x1b[6 q\x1b[?1049h\x1b[0 q\x1b[?12l",
            ),
            (&format!("{in_vim}\x1b[?1049l"), "\x1b[6 q"),
            (&format!("{in_vim}\x1b[?47l"), "\x1b[2 q"),
        ]);
    }

    #[test]
    fn keyboard_modes_are_a_stack_of_eight() {
        assert_starts(&[
            ("\x1b[>5u", "\x1b[>5u"),
            ("\x1b[>5u\x1b[<u", ""),
            ("\x1b[=5u", "\x1b[>5u"),
            ("\x1b[=5u\x1b[=0u", ""),
            ("\x1b[=5u\x1b[=2;2u", "\x1b[>7u"),
            ("\x1b[=5u\x1b[=4;3u", "\x1b[>1u"),
            ("\x1b[=5u\x1b[=4;9u", "\x1b[>5u"),
            ("\x1b[>1u\x1b[>u\x1b[>3u", "\x1b[>1u\x1b[>0u\x1b[>3u"),
            ("\x1b[>1u\x1b[>2u\x1b[>3u\x1b[<2u", "\x1b[>1u"),
            ("\x1b[>1u\x1b[>2u\x1b[<65535u", ""),
            ("\x1b[>32u", ""),
            ("\x1b[>4;2m", "\x1b[>4;2m"),
            ("\x1b[>4;2m\x1b[>4;0m", ""),
            ("\x1b[>4;2m\x1b[>4m", ""),
            ("\x1b[>4;2m\x1b[>m", ""),
            ("\x1b[>4;2m\x1b[>4n", ""),
        ]);
        let nine: String = (1..=9).map(|flags| format!("\x1b[>{flags}u")).collect();
        let last_eight: String = (2..=9).map(|flags| format!("\x1b[>{flags}u")).collect();
        assert_eq!(start(&nine), last_eight);
    }

    #[test]
    fn a_full_reset_clears_all_and_a_soft_reset_its_part() {
        let all = ONE_OF_EACH[..ONE_OF_EACH.len() - 1].concat();
        assert_eq!(start(&format!("{all}\x1bc")), "");
        let soft = "\x1b[1m\x1b7\x1b[?1;45;66;1045h\x1b[?7;25;12l\x1b[2;4h\x1b[?6h\
                    \x1b[?69h\x1b[5;70s\x1b[3;20r\x1b(0\x0e\x1b[4 q\x1b[>4;2m";
        assert_eq!(start(&format!("{soft}\x1b[!p")), "");
        let stays = "\x1b[>1u\x1b[?1049h\x1b[>5u\x1b[?1004h\x1b[?2004h\x1b[?1002h\x1b[?1006h";
        assert_eq!(start(&format!("{stays}\x1b[!p")), stays);
    }

    #[test]
    fn a_new_reader_of_the_start_comes_to_the_same_state() {
        for one in ONE_OF_EACH {
            for two in ONE_OF_EACH {
                for three in ONE_OF_EACH {
                    let printed = [STYLE, one, two, three].concat();
                    let state = start(&printed);
                    assert_eq!(start(&state), state, "after {printed:?}");
                }
            }
        }
    }

    #[test]
    fn what_is_unknown_or_broken_changes_nothing() {
        for skipped in [
            "\x1b[31",
            "\x1b[31\x18",
            "\x1b[31\x1a",
            "\x1b[31\x1b\\",
            "\x1b[?31m",
            "\x1b[31$m",
            "\x1b[ 31m",
            "\x1b[3?1h",
            "\x1b[1:2h",
            "\x1b[99m",
            "\x1b[4:m",
            "\x1b[1:31m",
            "\x1b[!0p",
            "\x1b]0;\x1b\\",
            "\x1b]0;[1m\x07",
            "\x1bP[1m\x07c\x1b\\",
            "\x1b_[1m\x1b\\",
            "\x1b^[1m\x1b\\",
            "\x1bX[1m\x1b\\",
            "\x1b#8\x1b%G\x1b$(0",
        ] {
            let before = reader(&format!("\x1b[?1h{skipped}\x1b\\"));
            assert_eq!(before.start(), b"\x1b[?1h", "after {skipped:?}");
        }
    }

    #[test]
    fn a_sequence_that_is_not_over_is_opened_again() {
        assert_starts(&[
            ("\x1b", "\x1b"),
            ("\x1b(", "\x1b  "),
            ("\x1b[3", "\x1b[??"),
            ("\x1b]0;a", "\x1b]x"),
            ("\x1bPq", "\x1bPx"),
            ("\x1b_G", "\x1b_x"),
            ("\x1b^a", "\x1b^x"),
            ("\x1bXa", "\x1bXx"),
            ("\x1b[?1h\x1b]0;a", "\x1b[?1h\x1b]x"),
        ]);
    }

    #[test]
    fn what_a_program_can_make_it_remember_has_a_limit() {
        let mut before = Before::default();
        let mut read = |printed: String| before.read(printed.as_bytes());
        for number in 0..100_000 {
            read(format!(
                "\x1b[?{number}h\x1b[{number}h\x1b[>{}u",
                number % 32
            ));
        }
        read(format!("\x1b[{}m", "1;".repeat(100_000)));
        read(format!("\x1b[{}m", "9".repeat(100_000)));
        read(format!("\x1b{}B", "(".repeat(100_000)));
        assert!(
            !std::mem::needs_drop::<Before>(),
            "it holds memory of its own"
        );
        assert!(size_of::<Before>() <= 512, "{}", size_of::<Before>());
        let start = before.start();
        assert!(start.len() <= 512, "{}", start.len());
        assert!(!String::from_utf8(start).unwrap().contains("[1m"));
    }

    #[test]
    fn as_many_numbers_as_the_engine_reads() {
        let bold_after = |zeros: usize| start(&format!("\x1b[{}1m", "0;".repeat(zeros)));
        assert_eq!(bold_after(23), "\x1b[0m\x1b[1m");
        assert_eq!(bold_after(24), "");
    }
}
