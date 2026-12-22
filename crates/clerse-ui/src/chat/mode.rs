//! The permission-mode pill of a chat or branch window (ADR 0023, artifact `.pmode`): which word,
//! tone and tooltip each mode gets, and what a click changes it to. The daemon owns the stored mode
//! (`chat.set_mode`); nothing here keeps state.

use clerse_protocol::PermissionMode;
use clerse_theme::components::{ModePill, PillTone};

/// The mode a click on the pill asks for.
pub fn next(mode: PermissionMode) -> PermissionMode {
    match mode {
        PermissionMode::Auto => PermissionMode::Bypass,
        PermissionMode::Bypass => PermissionMode::Auto,
    }
}

/// The pill for `mode`: lowercase word, the quiet tone for auto, the brick look for bypass
/// (approvals off), and the artifact's tooltip style.
pub fn pill(mode: PermissionMode) -> ModePill {
    let (label, tone, what) = match mode {
        PermissionMode::Auto => (
            "auto",
            PillTone::Quiet,
            "safe actions are approved, risky ones ask",
        ),
        PermissionMode::Bypass => (
            "bypass",
            PillTone::ApprovalsOff,
            "no permission prompts at all",
        ),
    };
    ModePill {
        label: label.into(),
        tone,
        tip: format!("{label}: {what} \u{b7} click to change").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PermissionMode::{Auto, Bypass};

    #[test]
    fn a_click_goes_between_auto_and_bypass() {
        assert_eq!((next(Auto), next(Bypass)), (Bypass, Auto));
    }

    #[test]
    fn each_mode_has_its_word_tone_and_tooltip() {
        let auto = pill(Auto);
        assert_eq!((auto.label.as_ref(), auto.tone), ("auto", PillTone::Quiet));
        assert_eq!(
            auto.tip.as_ref(),
            "auto: safe actions are approved, risky ones ask \u{b7} click to change"
        );
        let bypass = pill(Bypass);
        assert_eq!(bypass.label.as_ref(), "bypass");
        assert_eq!(bypass.tone, PillTone::ApprovalsOff);
        assert!(bypass.tip.starts_with("bypass: no permission prompts"));
    }
}
