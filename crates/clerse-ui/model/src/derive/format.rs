use super::*;
use clerse_protocol::{Account, AccountId, Driver};
use clerse_theme::components::AgentLook;
use clerse_theme::sprig::plain_words;
use std::borrow::Cow;

pub(super) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn agent_look(driver: Driver) -> AgentLook {
    match driver {
        Driver::Claude => AgentLook::Claude,
        Driver::Codex => AgentLook::Codex,
        Driver::Antigravity => AgentLook::Antigravity,
        Driver::Unknown => AgentLook::Other,
    }
}

pub fn model_display(accounts: &[Account], account: AccountId, raw: &str) -> String {
    let raw = raw.trim();
    let id = raw.split('[').next().unwrap_or(raw);
    let listed = |id: &str| {
        let own = accounts.iter().filter(|a| a.id == account);
        (own.chain(accounts).flat_map(Account::every_model))
            .find(|m| m.id.eq_ignore_ascii_case(id))
            .map(|m| m.name.clone())
    };
    if let Some(name) = listed(raw).or_else(|| listed(id)) {
        return name;
    }
    let lower = id.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("claude-") else {
        return raw.to_string();
    };
    let is_word = |p: &&str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphabetic());
    let Some(family) = rest.split('-').find(is_word) else {
        return raw.to_string();
    };
    let digits = version_parts(rest);
    if digits.is_empty()
        && let Some(name) = listed(family)
    {
        return name;
    }
    let mut name = family[..1].to_ascii_uppercase() + &family[1..];
    if !digits.is_empty() {
        name = format!("{name} {}", digits.join("."));
    }
    name
}

pub fn is_other_model(
    accounts: &[Account],
    account: AccountId,
    pick: &str,
    asked: Option<&str>,
    answered: &str,
) -> bool {
    let name = |model: &str| model_display(accounts, account, model);
    asked != Some(pick) && name(pick) != name(answered)
}

fn version_parts(rest: &str) -> Vec<&str> {
    rest.split('-')
        .filter(|p| (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
        .take(2)
        .collect()
}

pub fn claude_version(id: &str) -> Option<(u8, u8)> {
    let rest = id.split('[').next()?.strip_prefix("claude-")?;
    let mut parts = version_parts(rest).into_iter().map(str::parse);
    let major = parts.next()?.ok()?;
    Some((major, parts.next().unwrap_or(Ok(0)).ok()?))
}

pub fn with_account(accounts: &[Account], account: AccountId, name: String) -> String {
    let own = accounts.iter().find(|a| a.id == account);
    match own {
        Some(a) if accounts.iter().any(|b| b.driver == a.driver && b.id < a.id) => {
            format!("{name} \u{b7} {}", a.name)
        }
        _ => name,
    }
}

pub fn effort_label(level: &str) -> String {
    match level {
        "xhigh" => "Extra high".into(),
        _ => {
            let mut rest = level.chars();
            let first = rest.next().map(|c| c.to_uppercase().to_string());
            first.unwrap_or_default() + rest.as_str()
        }
    }
}

pub(crate) fn short(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        return s;
    }
    let cut: Vec<char> = s.chars().take(n - 1).collect();
    let at = cut.iter().rposition(|c| *c == ' ');
    let keep = match at {
        Some(i) if i as f32 > n as f32 * 0.6 => &cut[..i],
        _ => &cut[..],
    };
    let kept: String = keep.iter().collect();
    format!(
        "{}…",
        kept.trim_end_matches([',', ';', ':', '.', ' ', '\t', '\n'])
    )
}

fn asks_for_description(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .collect();
    let verb = |i: usize| {
        matches!(
            words[i],
            "write" | "update" | "set" | "change" | "add" | "rewrite"
        ) || (words[i] == "fill" && words.get(i + 1) == Some(&"in"))
    };
    (0..words.len())
        .find(|&i| verb(i))
        .is_some_and(|i| words[i + 1..].contains(&"description"))
}

pub fn working_on(messages: &[&str]) -> Option<String> {
    let said: Vec<Cow<str>> = messages
        .iter()
        .map(|m| plain_words(m))
        .filter(|m| !m.trim().is_empty() && !asks_for_description(m))
        .collect();
    let first = said.first()?;
    let mut out = format!("Working on: {}", short(first, 95));
    if said.len() > 1 {
        let last = &said[said.len() - 1];
        out += &format!(" \u{b7} {} turns, latest: {}", said.len(), short(last, 60));
    }
    Some(out.chars().take(200).collect())
}

pub(super) fn is_first_message(stored: &str, first: &str) -> bool {
    let first = plain_words(first);
    let first = first.split_whitespace().collect::<Vec<_>>().join(" ");
    match stored.strip_suffix('\u{2026}') {
        Some(cut) => !cut.is_empty() && first.starts_with(cut),
        None => stored == first,
    }
}

pub(super) fn format_window(t: u64) -> String {
    if t >= 1_000_000 {
        let m = format!("{:.1}", t as f64 / 1_000_000.);
        format!("{}M", m.strip_suffix(".0").unwrap_or(&m))
    } else {
        format_tokens(t)
    }
}

pub fn format_tokens(t: u64) -> String {
    let trim = |x: String| x.strip_suffix(".0").map_or(x.clone(), str::to_string);
    if t >= 1_000_000 {
        format!("{}M", trim(format!("{:.1}", t as f64 / 1e6)))
    } else if t >= 100_000 {
        format!("{}k", (t as f64 / 1e3).round())
    } else if t >= 1000 {
        format!("{}k", trim(format!("{:.1}", t as f64 / 1e3)))
    } else {
        t.to_string()
    }
}

pub fn format_duration(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}

pub fn relative_time(at_ms: i64, now_ms: i64) -> String {
    let mins = (now_ms - at_ms).max(0) / 60_000;
    match mins {
        0 => "just now".into(),
        1..60 => format!("{mins} min ago"),
        60..1440 => format!("{} h ago", mins / 60),
        1440..2880 => "yesterday".into(),
        _ => {
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let (m, d) = month_day(at_ms.div_euclid(86_400_000));
            format!("{} {d}", MONTHS[m as usize - 1])
        }
    }
}

pub(super) const OLD_MS: i64 = 15 * 60_000;

pub fn is_old(at_ms: i64, now_ms: i64) -> bool {
    now_ms - at_ms > OLD_MS
}

pub(super) fn month_day(days: i64) -> (i64, i64) {
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (m, d)
}

pub(super) fn crumb(text: &str, mono: bool, current: bool) -> Crumb {
    Crumb {
        text: text.into(),
        mono,
        current,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_in_a_name_shows_as_it_was_typed() {
        let said = "so \\(x^2\\) is\nmore";
        assert_eq!(title_of(said), "so x^2 is");
        assert!(is_first_message("so x^2 is more", said));
        assert!(is_first_message("so x^2\u{2026}", said));
        let last = "and \\(\\frac{1}{2}\\)";
        assert_eq!(
            working_on(&[said, last]).as_deref(),
            Some("Working on: so x^2 is more \u{b7} 2 turns, latest: and 1/2"),
        );
        assert_eq!(working_on(&["\\(x\\)"]).as_deref(), Some("Working on: x"));
    }

    #[test]
    fn a_piece_of_a_sprig_in_a_name_shows_as_plain_words() {
        clerse_theme::sprig::start(&[clerse_theme::sprig::tiny::TINY], &[]);
        let said = "so {{é}} and \\(x^2\\)\nmore";
        assert_eq!(title_of(said), "so é! and x^2");
        assert!(is_first_message("so é! and x^2 more", said));
        let all = working_on(&[said]);
        assert_eq!(all.as_deref(), Some("Working on: so é! and x^2 more"));
        assert_eq!(crate::btw::words::pinned_name(said), "so é! and x^2");
    }

    #[test]
    fn a_model_shows_the_pages_display_name_not_its_id() {
        let accounts = [crate::fixtures::account(1, "Claude")];
        let model_display = |raw: &str| super::model_display(&accounts, 1, raw);
        assert_eq!(model_display("claude-sonnet-5-5"), "Sonnet 5.5");
        assert_eq!(model_display("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_display("claude-fable-5-2"), "Fable 5.2");
        assert_eq!(
            model_display("sonnet"),
            "Sonnet 5.5",
            "an alias is the picker's row"
        );
        assert_eq!(model_display("haiku"), "Haiku 5.5");
        assert_eq!(
            model_display("Opus 5.5"),
            "Opus 5.5",
            "a display name stays"
        );
        assert_eq!(model_display("claude-sonnet-4-6[1m]"), "Sonnet 4.6");
        assert_eq!(
            model_display("claude-opus-4-1-20250805"),
            "Opus 4.1",
            "a date is no version"
        );
        assert_eq!(model_display("claude-3-5-haiku-20241022"), "Haiku 3.5");
        assert_eq!(model_display("default"), "default", "unknown words stay");
        assert_eq!(model_display("gpt-5.6-sol"), "gpt-5.6-sol");
        assert_eq!(super::model_display(&[], 1, "claude-opus-5-5"), "Opus 5.5");
    }

    #[test]
    fn a_model_has_the_name_its_own_account_gives_it() {
        let mut accounts = crate::fixtures::accounts();
        accounts[1].models[1].name = "Opus 5.6".into();
        accounts[1].older_models = vec![clerse_protocol::Model {
            id: "claude-opus-4-6".into(),
            name: "Opus 4.6 (old)".into(),
            efforts: vec![],
        }];
        let name = |account, raw| model_display(&accounts, account, raw);
        assert_eq!(
            (name(1, "opus"), name(2, "opus")),
            ("Opus 5.5".into(), "Opus 5.6".into())
        );
        assert_eq!(
            name(2, "claude-opus-4-6"),
            "Opus 4.6 (old)",
            "not offered any more"
        );
        assert_eq!(
            name(4, "opus"),
            "Opus 5.5",
            "of an account that does not list it"
        );
        assert_eq!(name(1, "claude-opus-5-6"), "Opus 5.6");
    }

    #[test]
    fn only_a_later_account_of_the_same_cli_is_named_beside_the_model() {
        let accounts = crate::fixtures::accounts();
        let label = |id| with_account(&accounts, id, "M".into());
        assert_eq!(label(1), "M");
        assert_eq!(label(2), "M \u{b7} Claude 2");
        assert_eq!(label(4), "M", "the only Codex");
        assert_eq!(label(9), "M", "an account that is gone");
    }

    #[test]
    fn a_branch_description_names_its_first_message_and_with_more_its_turns_and_latest() {
        assert_eq!(
            working_on(&["Fix the retry loop"]).as_deref(),
            Some("Working on: Fix the retry loop")
        );
        assert_eq!(
            working_on(&["Fix the retry loop", "and the\n\nbackoff", "Now add tests"]).as_deref(),
            Some("Working on: Fix the retry loop \u{b7} 3 turns, latest: Now add tests")
        );
        assert_eq!(working_on(&[]), None);
        assert_eq!(working_on(&["  "]), None);
    }

    #[test]
    fn a_stored_first_message_is_told_from_a_written_description() {
        let first = "Try a table  keyed by tool,\nnot one number";
        assert!(is_first_message(
            "Try a table keyed by tool, not one number",
            first
        ));
        assert!(is_first_message("Try a table keyed by tool\u{2026}", first));
        assert!(
            !is_first_message("Try a table", first),
            "not cut, so written"
        );
        assert!(!is_first_message("Timeouts by tool\u{2026}", first));
        assert!(!is_first_message("\u{2026}", first));
    }

    #[test]
    fn a_message_that_asks_for_the_description_is_not_what_the_branch_works_on() {
        assert!(asks_for_description("please update the description"));
        assert!(asks_for_description("Fill in a description for this"));
        assert!(!asks_for_description("the description was updated"));
        assert!(!asks_for_description("rewrite the parser"));
        assert_eq!(
            working_on(&["Write the description", "Fix the loop"]).as_deref(),
            Some("Working on: Fix the loop")
        );
    }

    #[test]
    fn long_messages_are_cut_at_a_word_with_an_ellipsis() {
        let long = "word ".repeat(40);
        let said = working_on(&[&long]).unwrap();
        assert!(said.ends_with("word…"), "{said}");
        assert!(said.chars().count() <= "Working on: ".len() + 95);
    }
}
