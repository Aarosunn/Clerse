//! Commands that run the command after them, and which of their flags take a value. The flags are
//! those of the manuals of GNU, BSD and `sudo`. A flag that is not here is not guessed.

pub(super) struct Wrapper {
    name: &'static str,
    plain: &'static str,
    with_value: &'static str,
    without_command: &'static str,
    pub(super) operands: usize,
}

pub(super) enum Next {
    Command,
    Value,
    NoCommand,
    Unknown,
}

const fn wrapper(name: &'static str) -> Wrapper {
    Wrapper {
        name,
        plain: "",
        with_value: "",
        without_command: "",
        operands: 0,
    }
}

static WRAPPERS: [Wrapper; 10] = [
    Wrapper {
        plain: "A B b E H i k N n P S s askpass bell background preserve-env set-home login \
                reset-timestamp no-update non-interactive preserve-groups stdin shell",
        with_value: "C D g p R r T t U u close-from chdir group prompt chroot role \
                     command-timeout type other-user user host",
        without_command: "e K l V v edit remove-timestamp list validate",
        ..wrapper("sudo")
    },
    Wrapper {
        plain: "n",
        with_value: "C u",
        without_command: "L",
        ..wrapper("doas")
    },
    Wrapper {
        plain: "0 i v null ignore-environment debug",
        with_value: "a C P u argv0 chdir unset",
        ..wrapper("env")
    },
    Wrapper {
        plain: "a l p q v append portability quiet verbose",
        with_value: "f o format output",
        ..wrapper("time")
    },
    Wrapper {
        plain: "0 o p r t x null open-tty interactive no-run-if-empty verbose exit replace",
        with_value: "a d E I J L n P R S s arg-file delimiter max-args max-procs max-chars",
        ..wrapper("xargs")
    },
    wrapper("nohup"),
    Wrapper {
        plain: "0 1 2 3 4 5 6 7 8 9",
        with_value: "n adjustment",
        ..wrapper("nice")
    },
    Wrapper {
        plain: "f p v foreground preserve-status verbose",
        with_value: "k s kill-after signal",
        operands: 1,
        ..wrapper("timeout")
    },
    Wrapper {
        plain: "p",
        without_command: "V v",
        ..wrapper("command")
    },
    Wrapper {
        plain: "c l",
        with_value: "a",
        ..wrapper("exec")
    },
];

pub(super) fn named(name: &str) -> Option<&'static Wrapper> {
    WRAPPERS.iter().find(|w| w.name == name)
}

impl Wrapper {
    pub(super) fn after_flag(&self, flag: &str) -> Next {
        let has = |flags: &str, flag: &str| flags.split_whitespace().any(|f| f == flag);
        if let Some(long) = flag.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            return match name {
                "" => Next::Command,
                "help" | "version" => Next::NoCommand,
                name if name.len() == 1 => Next::Unknown,
                name if has(self.with_value, name) && value.is_none() => Next::Value,
                name if has(self.with_value, name) || has(self.plain, name) => Next::Command,
                name if has(self.without_command, name) => Next::NoCommand,
                _ => Next::Unknown,
            };
        }
        let mut letters = flag[1..].split_inclusive(|_| true);
        while let Some(letter) = letters.next() {
            match letter {
                _ if has(self.plain, letter) => {}
                _ if has(self.with_value, letter) && letters.next().is_none() => {
                    return Next::Value;
                }
                _ if has(self.with_value, letter) => return Next::Command,
                _ if has(self.without_command, letter) => return Next::NoCommand,
                _ => return Next::Unknown,
            }
        }
        Next::Command
    }
}
