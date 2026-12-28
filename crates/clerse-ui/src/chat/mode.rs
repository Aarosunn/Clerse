//! The permission-mode pill of a chat or branch window (ADR 0023). The daemon owns the stored mode
//! (`chat.set_mode`).

use clerse_protocol::{Account, AccountId, Driver, PermissionMode};
use clerse_theme::components::{ModePill, PillTone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modes {
    pub driver: Driver,
    pub bypass: bool,
    pub asks: bool,
    pub not_its_bypass: bool,
    pub runs: Option<Runs>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Runs {
    pub mode: PermissionMode,
    pub driver: Driver,
    pub asks: bool,
}

impl Modes {
    pub fn all(driver: Driver) -> Self {
        Self {
            driver,
            bypass: true,
            asks: false,
            not_its_bypass: false,
            runs: None,
        }
    }

    pub fn of(accounts: &[Account], account: AccountId) -> Self {
        let known = accounts.iter().find(|a| a.id == account);
        known.map_or(Self::all(Driver::Claude), |a| Self {
            driver: a.driver,
            bypass: a.capabilities.modes.contains(&PermissionMode::Bypass),
            asks: a.auto_asks,
            not_its_bypass: false,
            runs: None,
        })
    }

    fn next_word(&self, mode: PermissionMode) -> &'static str {
        let mode = match self.not_its_bypass {
            true => PermissionMode::Auto,
            false => mode,
        };
        words(mode, self.driver, self.asks).0
    }

    pub fn next_differs(&self, mode: PermissionMode) -> Option<String> {
        let runs = self.runs?;
        let next = self.next_word(mode);
        (words(runs.mode, runs.driver, runs.asks).0 != next)
            .then(|| format!("Next message: {next}"))
    }
}

pub fn next(mode: PermissionMode, bypass: bool) -> Option<PermissionMode> {
    match mode {
        PermissionMode::Auto => bypass.then_some(PermissionMode::Bypass),
        PermissionMode::Bypass => Some(PermissionMode::Auto),
    }
}

pub fn pill(mode: PermissionMode, of: Modes) -> ModePill {
    let mode_next = match of.not_its_bypass {
        true => PermissionMode::Auto,
        false => mode,
    };
    let (label, tone, what) = match of.runs {
        Some(r) => words(r.mode, r.driver, r.asks),
        None => words(mode_next, of.driver, of.asks),
    };
    let click = match of.driver {
        _ if next(mode_next, of.bypass).is_some() => "click to change",
        Driver::Antigravity => "no bypass: its CLI has that only for all chats at once",
        _ => "this account has no other mode",
    };
    let click = match of.next_differs(mode) {
        Some(next) => format!("{next}, {click}"),
        None => click.into(),
    };
    ModePill {
        label: label.into(),
        tone,
        tip: format!("{label}: {what} \u{b7} {click}").into(),
    }
}

fn words(
    mode: PermissionMode,
    driver: Driver,
    asks: bool,
) -> (&'static str, PillTone, &'static str) {
    match (mode, driver) {
        (PermissionMode::Auto, _) if asks => (
            "ask",
            PillTone::Quiet,
            "this login has no auto mode, so more asks",
        ),
        (PermissionMode::Auto, Driver::Antigravity) => (
            "auto",
            PillTone::Quiet,
            "edits, and commands Antigravity takes for safe, run without asking",
        ),
        (PermissionMode::Auto, Driver::Codex) => (
            "auto",
            PillTone::Quiet,
            "commands write in this project, /tmp and $TMPDIR, without network; more asks. Web \
             search is on and does not ask",
        ),
        (PermissionMode::Auto, _) => (
            "auto",
            PillTone::Quiet,
            "safe actions are approved, risky ones ask",
        ),
        (PermissionMode::Bypass, Driver::Claude) => (
            "bypass",
            PillTone::ApprovalsOff,
            "no permission prompts, except for ask rules in Claude's settings",
        ),
        (PermissionMode::Bypass, _) => (
            "bypass",
            PillTone::ApprovalsOff,
            "no permission prompts at all",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PermissionMode::{Auto, Bypass};

    #[test]
    fn a_click_goes_between_auto_and_bypass() {
        assert_eq!(next(Auto, true), Some(Bypass));
        assert_eq!(next(Bypass, true), Some(Auto));
    }

    #[test]
    fn an_account_with_only_auto_has_no_bypass_step() {
        let mut only_auto = crate::fixtures::account(2, "Small");
        only_auto.capabilities.modes = vec![Auto];
        let accounts = [crate::fixtures::account(1, "Claude"), only_auto];
        let has = |id| Modes::of(&accounts, id).bypass;
        assert_eq!((has(1), has(2), has(9)), (true, false, true));
        assert_eq!(next(Auto, false), None);
        assert_eq!(next(Bypass, false), Some(Auto), "out of it always");
        assert!(
            pill(Auto, Modes::of(&accounts, 2))
                .tip
                .ends_with("this account has no other mode")
        );
    }

    #[test]
    fn each_mode_has_its_word_tone_and_tooltip() {
        let auto = pill(Auto, Modes::all(Driver::Claude));
        assert_eq!((auto.label.as_ref(), auto.tone), ("auto", PillTone::Quiet));
        assert_eq!(
            auto.tip.as_ref(),
            "auto: safe actions are approved, risky ones ask \u{b7} click to change"
        );
        let codex = pill(Auto, Modes::all(Driver::Codex)).tip;
        for says in ["/tmp and $TMPDIR", "without network", "Web search is on"] {
            assert!(codex.contains(says), "{codex}");
        }
        let bypass = pill(Bypass, Modes::all(Driver::Codex));
        assert_eq!(bypass.label.as_ref(), "bypass");
        assert_eq!(bypass.tone, PillTone::ApprovalsOff);
        assert!(bypass.tip.starts_with("bypass: no permission prompts"));
    }

    #[test]
    fn only_claudes_bypass_names_the_ask_rules_and_the_running_reply_decides() {
        let claude = "bypass: no permission prompts, except for ask rules in Claude's settings";
        let codex = "bypass: no permission prompts at all";
        let tip = |next: Driver, runs: Option<Driver>| {
            let runs = runs.map(|driver| Runs {
                mode: Bypass,
                driver,
                asks: false,
            });
            let of = Modes {
                runs,
                ..Modes::all(next)
            };
            pill(Bypass, of).tip
        };
        for (next, runs, says) in [
            (Driver::Claude, None, claude),
            (Driver::Codex, None, codex),
            (Driver::Claude, Some(Driver::Codex), codex),
            (Driver::Codex, Some(Driver::Claude), claude),
        ] {
            assert_eq!(
                tip(next, runs).as_ref(),
                format!("{says} \u{b7} click to change")
            );
        }
    }

    #[test]
    fn a_login_without_auto_says_ask() {
        let mut agy = crate::fixtures::account(3, "Antigravity");
        agy.driver = Driver::Antigravity;
        agy.capabilities.modes = vec![Auto];
        let auto = pill(Auto, Modes::of(&[agy.clone()], 3));
        assert_eq!(auto.label.as_ref(), "auto");
        assert!(
            auto.tip
                .contains("Antigravity takes for safe, run without asking")
        );
        assert!(
            auto.tip.contains("no bypass: its CLI has"),
            "says why: {}",
            auto.tip
        );
        agy.auto_asks = true;
        let ask = pill(Auto, Modes::of(&[agy], 3));
        assert_eq!((ask.label.as_ref(), ask.tone), ("ask", PillTone::Quiet));
        assert!(
            ask.tip.starts_with("ask: this login has no auto mode"),
            "{}",
            ask.tip
        );
    }
}
