//! The permission-mode pill of a chat or branch window (ADR 0023, artifact `.pmode`): which word,
//! tone and tooltip each mode gets, and what a click changes it to. The daemon owns the stored mode
//! (`chat.set_mode`); nothing here keeps state.

use clerse_protocol::{Account, AccountId, Driver, PermissionMode};
use clerse_theme::components::{ModePill, PillTone};

/// What the account of a chat makes of the modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modes {
    pub driver: Driver,
    /// It has Bypass.
    pub bypass: bool,
    /// Its login has no Auto: a chat in it runs in the CLI's asking mode (`Account::auto_asks`).
    pub asks: bool,
    /// The chat's Bypass is for another CLI: the next turn runs in Auto.
    pub not_its_bypass: bool,
    /// A reply runs in the chat.
    pub runs: Option<Runs>,
}

/// What a reply that runs was started with. No pick changes that: all are for the next message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Runs {
    pub mode: PermissionMode,
    pub driver: Driver,
    /// [`Modes::asks`] of its account.
    pub asks: bool,
}

impl Modes {
    /// Those of a login of `driver` that lacks nothing.
    pub fn all(driver: Driver) -> Self {
        Self {
            driver,
            bypass: true,
            asks: false,
            not_its_bypass: false,
            runs: None,
        }
    }

    /// An account that is not known (yet) is taken for Claude's.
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

    /// The word for the next message in a chat that is in `mode`.
    fn next_word(&self, mode: PermissionMode) -> &'static str {
        let mode = match self.not_its_bypass {
            true => PermissionMode::Auto,
            false => mode,
        };
        words(mode, self.driver, self.asks).0
    }

    /// What the box says of the next message in a chat that is in `mode`, when a reply runs in
    /// another one: the pill says that one's.
    pub fn next_differs(&self, mode: PermissionMode) -> Option<String> {
        let runs = self.runs?;
        let next = self.next_word(mode);
        (words(runs.mode, runs.driver, runs.asks).0 != next)
            .then(|| format!("Next message: {next}"))
    }
}

/// The mode a click on the pill asks for; `bypass`: the chat's account has it. `None`: nothing to
/// change to.
pub fn next(mode: PermissionMode, bypass: bool) -> Option<PermissionMode> {
    match mode {
        PermissionMode::Auto => bypass.then_some(PermissionMode::Bypass),
        PermissionMode::Bypass => Some(PermissionMode::Auto),
    }
}

/// The pill of a chat that is in `mode`: lowercase word, the quiet tone for auto, the brick look for
/// bypass (approvals off), and the artifact's tooltip style. `of`: the chat's account, as auto is
/// another thing with each CLI (ADR 0029). While a reply runs it is that one's mode; the next
/// message's stands in the tooltip and in the box. Without Bypass it says why a click does nothing.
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

/// The word, the tone and the meaning of `mode` with an account of `driver`; `asks`:
/// [`Modes::asks`].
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

    /// The word is the mode the CLI really runs in, not the one that was wished for.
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
