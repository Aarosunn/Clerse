//! The permission-mode pill of a chat or branch window (ADR 0013, artifact `.pmode`): which word,
//! tone and tooltip each mode gets, and what a click or `ctrl-l` changes it to. The daemon owns the
//! stored mode (`chat.set_mode`); nothing here keeps state.

use clerse_protocol::PermissionMode;
use clerse_theme::components::{ModePill, PillTone};

/// The mode a click on the pill asks for: ask, auto, plan, bypass, and round again.
pub fn next(mode: PermissionMode) -> PermissionMode {
    match mode {
        PermissionMode::Ask => PermissionMode::Auto,
        PermissionMode::Auto => PermissionMode::Plan,
        PermissionMode::Plan => PermissionMode::Bypass,
        PermissionMode::Bypass => PermissionMode::Ask,
    }
}

/// The mode `ctrl-l` (the artifact's `/plan`) asks for: Plan, or back to ask from Plan.
pub fn toggle_plan(mode: PermissionMode) -> PermissionMode {
    if mode == PermissionMode::Plan {
        PermissionMode::Ask
    } else {
        PermissionMode::Plan
    }
}

/// The pill for `mode`: lowercase word, the quiet tone for ask and auto, the tinted one for plan
/// and the brick look for bypass (approvals off), and the artifact's tooltip style.
pub fn pill(mode: PermissionMode) -> ModePill {
    let (label, tone, what) = match mode {
        PermissionMode::Ask => ("ask", PillTone::Quiet, "every tool use asks first"),
        PermissionMode::Auto => (
            "auto",
            PillTone::Quiet,
            "safe actions are approved, risky ones ask",
        ),
        PermissionMode::Plan => (
            "plan",
            PillTone::Plan,
            "read-only, Claude proposes before changing anything",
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
    use PermissionMode::{Ask, Auto, Bypass, Plan};

    #[test]
    fn a_click_cycles_ask_auto_plan_bypass_and_round() {
        let order = [Ask, Auto, Plan, Bypass, Ask];
        for pair in order.windows(2) {
            assert_eq!(next(pair[0]), pair[1]);
        }
    }

    #[test]
    fn ctrl_l_toggles_plan_and_leaves_it_for_ask() {
        assert_eq!(toggle_plan(Ask), Plan);
        assert_eq!(toggle_plan(Auto), Plan);
        assert_eq!(toggle_plan(Bypass), Plan);
        assert_eq!(toggle_plan(Plan), Ask);
    }

    #[test]
    fn each_mode_has_its_word_and_tone() {
        let got: Vec<_> = [Ask, Auto, Plan, Bypass]
            .map(|m| {
                let p = pill(m);
                (p.label.to_string(), p.tone)
            })
            .into();
        assert_eq!(
            got,
            [
                ("ask".to_string(), PillTone::Quiet),
                ("auto".to_string(), PillTone::Quiet),
                ("plan".to_string(), PillTone::Plan),
                ("bypass".to_string(), PillTone::ApprovalsOff),
            ]
        );
    }

    #[test]
    fn the_tooltip_names_the_mode_and_says_click_changes_it() {
        assert_eq!(
            pill(Ask).tip.as_ref(),
            "ask: every tool use asks first \u{b7} click to change"
        );
        assert!(
            pill(Bypass)
                .tip
                .starts_with("bypass: no permission prompts")
        );
    }
}
