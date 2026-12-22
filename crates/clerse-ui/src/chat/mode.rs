//! The permission-mode pill of a chat or branch window (ADR 0023, artifact `.pmode`): which word,
//! tone and tooltip each mode gets, and what a click changes it to. The daemon owns the stored mode
//! (`chat.set_mode`); nothing here keeps state.

use clerse_protocol::{Account, AccountId, Driver, PermissionMode};
use clerse_theme::components::{ModePill, PillTone};

/// Whether a chat on `account` can be in Bypass. An account that is not known (yet) is taken for
/// Claude's.
pub fn has_bypass(accounts: &[Account], account: AccountId) -> bool {
    (accounts.iter().find(|a| a.id == account))
        .is_none_or(|a| a.capabilities.modes.contains(&PermissionMode::Bypass))
}

/// The mode a click on the pill asks for; `bypass`: the chat's account has it. `None`: nothing to
/// change to.
pub fn next(mode: PermissionMode, bypass: bool) -> Option<PermissionMode> {
    match mode {
        PermissionMode::Auto => bypass.then_some(PermissionMode::Bypass),
        PermissionMode::Bypass => Some(PermissionMode::Auto),
    }
}

/// The pill for `mode`: lowercase word, the quiet tone for auto, the brick look for bypass
/// (approvals off), and the artifact's tooltip style. `driver`: whose chat it is, as auto is another
/// thing in each (ADR 0029). Without `bypass` it says why a click does nothing.
pub fn pill(mode: PermissionMode, driver: Driver, bypass: bool) -> ModePill {
    let (label, tone, what) = match (mode, driver) {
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
    };
    let click = if next(mode, bypass).is_some() {
        "click to change"
    } else {
        "this account has no other mode"
    };
    ModePill {
        label: label.into(),
        tone,
        tip: format!("{label}: {what} \u{b7} {click}").into(),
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
        let has = |id| has_bypass(&accounts, id);
        assert_eq!((has(1), has(2), has(9)), (true, false, true));
        assert_eq!(next(Auto, false), None);
        assert_eq!(next(Bypass, false), Some(Auto), "out of it always");
        assert!(
            pill(Auto, Driver::Claude, false)
                .tip
                .ends_with("this account has no other mode")
        );
    }

    #[test]
    fn each_mode_has_its_word_tone_and_tooltip() {
        let auto = pill(Auto, Driver::Claude, true);
        assert_eq!((auto.label.as_ref(), auto.tone), ("auto", PillTone::Quiet));
        assert_eq!(
            auto.tip.as_ref(),
            "auto: safe actions are approved, risky ones ask \u{b7} click to change"
        );
        let codex = pill(Auto, Driver::Codex, true).tip;
        for says in ["/tmp and $TMPDIR", "without network", "Web search is on"] {
            assert!(codex.contains(says), "{codex}");
        }
        let bypass = pill(Bypass, Driver::Codex, true);
        assert_eq!(bypass.label.as_ref(), "bypass");
        assert_eq!(bypass.tone, PillTone::ApprovalsOff);
        assert!(bypass.tip.starts_with("bypass: no permission prompts"));
    }
}
