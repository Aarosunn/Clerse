use crate::derive::command::{as_read_by_the_shell, wrappers};

pub(super) struct Words<'a> {
    flags: Vec<(&'a str, Option<&'a str>)>,
    pub(super) operands: Vec<&'a str>,
}

fn has(names: &str, name: &str) -> bool {
    names.split_whitespace().any(|n| n == name)
}

impl<'a> Words<'a> {
    pub(super) fn of(words: impl IntoIterator<Item = &'a str>, with_value: &str) -> Self {
        let mut words = words.into_iter();
        let (mut flags, mut operands) = (vec![], vec![]);
        while let Some(word) = words.next() {
            if word == "--" {
                operands.extend(words.by_ref());
            } else if let Some(long) = word.strip_prefix("--") {
                flags.push(match long.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None if has(with_value, long) => (long, words.next()),
                    None => (long, None),
                });
            } else if let Some(letters) = word.strip_prefix('-').filter(|l| !l.is_empty()) {
                for (at, letter) in letters.char_indices() {
                    let (upto, rest) = letters.split_at(at + letter.len_utf8());
                    let letter = &upto[at..];
                    if has(with_value, letter) {
                        let attached = (!rest.is_empty()).then_some(rest);
                        flags.push((letter, attached.or_else(|| words.next())));
                        break;
                    }
                    flags.push((letter, None));
                }
            } else {
                operands.push(word);
            }
        }
        Words { flags, operands }
    }

    fn has(&self, names: &str) -> bool {
        self.flags.iter().any(|(name, _)| has(names, name))
    }

    fn values<'s>(&'s self, names: &'s str) -> impl Iterator<Item = &'a str> + 's {
        let named = self.flags.iter().filter(|(name, _)| has(names, name));
        named.filter_map(|(_, value)| *value)
    }
}

pub(super) fn git_deletes(words: &[&str]) -> bool {
    let with_value = "C c git-dir work-tree namespace e exclude pathspec-from-file";
    let words = Words::of(words.iter().copied(), with_value);
    match words.operands.first() {
        Some(&"clean") => !words.has("n dry-run"),
        Some(&"rm") => !words.has("n dry-run cached"),
        _ => false,
    }
}

pub(super) fn rsync_deletes(name: &str, words: &[&str]) -> bool {
    let flag = |word: &&str| word.starts_with("--del") || *word == "--remove-source-files";
    let words_of = Words::of(words.iter().copied(), RSYNC.with_value);
    name == "rsync" && words.iter().any(flag) && !words_of.has("n dry-run")
}

pub(super) fn sudo_is_root(name: &str, words: &[&str], starts_command: bool) -> bool {
    let with_value = wrappers::named(name).map_or("", |wrapper| wrapper.with_value);
    let words = Words::of(words.iter().copied(), with_value);
    let runs = starts_command || words.has("i login s shell e edit");
    runs && is_root(words.values("u user").last())
}

pub(super) fn su_is_root(words: &[&str]) -> bool {
    let with_value = "c command session-command g group G supp-group s shell w T";
    let words = Words::of(words.iter().copied(), with_value);
    is_root(words.operands.iter().copied().find(|word| *word != "-"))
}

fn is_root(user: Option<&str>) -> bool {
    let named = user.and_then(as_read_by_the_shell);
    named.is_none_or(|user| matches!(&*user, "root" | "0" | "#0"))
}

struct Writer {
    name: &'static str,
    with_value: &'static str,
    into: &'static str,
    operands: Writes,
}

enum Writes {
    Nothing,
    Each,
    LastOfSeveral,
}

const fn writer(name: &'static str, operands: Writes) -> Writer {
    Writer {
        name,
        with_value: "",
        into: "",
        operands,
    }
}

static RSYNC: Writer = Writer {
    with_value: "e rsh f filter exclude include exclude-from include-from files-from log-file T \
                 temp-dir B block-size M remote-option",
    ..writer("rsync", Writes::LastOfSeveral)
};

static WRITERS: [Writer; 10] = [
    writer("tee", Writes::Each),
    Writer {
        with_value: "S suffix t target-directory",
        into: "t target-directory",
        ..writer("cp", Writes::LastOfSeveral)
    },
    Writer {
        with_value: "S suffix t target-directory",
        into: "t target-directory",
        ..writer("mv", Writes::LastOfSeveral)
    },
    Writer {
        with_value: "S suffix t target-directory",
        into: "t target-directory",
        ..writer("ln", Writes::LastOfSeveral)
    },
    Writer {
        with_value: "g group m mode o owner S suffix t target-directory",
        into: "t target-directory",
        ..writer("install", Writes::LastOfSeveral)
    },
    Writer {
        with_value: "d date r reference t",
        ..writer("touch", Writes::Each)
    },
    Writer {
        with_value: "m mode",
        ..writer("mkdir", Writes::Each)
    },
    Writer {
        with_value: "r reference s size",
        ..writer("truncate", Writes::Each)
    },
    Writer {
        with_value: "A b c C d D e E F h H K m o output output-dir P Q r t T u U w x X y Y z",
        into: "o output output-dir",
        ..writer("curl", Writes::Nothing)
    },
    Writer {
        with_value: "a A B D e i I l o O output-document P directory-prefix Q R t T U w X",
        into: "O output-document P directory-prefix",
        ..writer("wget", Writes::Nothing)
    },
];

pub(super) fn written_by<'a>(name: &str, words: &[&'a str]) -> Vec<&'a str> {
    let words = words.iter().copied();
    match name {
        "dd" => words.filter_map(|word| word.strip_prefix("of=")).collect(),
        "sed" => written_by_sed(&Words::of(words, "e expression f file")),
        "rsync" => {
            let is_here = |word: &&str| !word.split('/').next().is_some_and(|w| w.contains(':'));
            let written = written_with(&RSYNC, &Words::of(words, RSYNC.with_value));
            written.into_iter().filter(is_here).collect()
        }
        _ => match WRITERS.iter().find(|writer| writer.name == name) {
            Some(writer) => written_with(writer, &Words::of(words, writer.with_value)),
            None => vec![],
        },
    }
}

fn written_with<'a>(writer: &Writer, words: &Words<'a>) -> Vec<&'a str> {
    let into: Vec<&str> = words.values(writer.into).collect();
    match (&writer.operands, &words.operands[..]) {
        _ if !into.is_empty() => into,
        (Writes::Each, all) => all.to_vec(),
        (Writes::LastOfSeveral, all) if writer.name == "install" && words.has("d directory") => {
            all.to_vec()
        }
        (Writes::LastOfSeveral, [_, .., last]) => vec![last],
        _ => vec![],
    }
}

fn written_by_sed<'a>(words: &Words<'a>) -> Vec<&'a str> {
    if !words.has("i in-place") {
        return vec![];
    }
    let has_script = words.has("e expression f file");
    let named = words
        .operands
        .iter()
        .filter(|word| !matches!(**word, "''" | "\"\""));
    named.skip(usize::from(!has_script)).copied().collect()
}
