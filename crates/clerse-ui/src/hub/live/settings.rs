//! The settings sheet: its four sections, the two places the keys can be (the section list and
//! the page), the pages and the `?` keys sheet (menu.js `setKey`).

use std::ops::RangeInclusive;

use super::*;
use crate::derive::relative_time;

/// The timeout as the daemon applies it (it takes 1 s to 24 h).
pub(super) fn timeout_of(live: &Live) -> u64 {
    live.timeout_secs
        .unwrap_or(TIMEOUT_DEFAULT)
        .clamp(1, TIMEOUT_MAX)
}

/// The timeout slider's track (menu.js: 10 to 120 s, steps of [`TIMEOUT_STEP`]). A stored value
/// outside it shows as it is, with the thumb at that end; a key or a drag brings it inside.
pub const SLIDER: RangeInclusive<u64> = 10..=120;

/// The Permissions page's rows: the card's three, then one per always-allowed tool.
pub(super) const ROW_TIMEOUT: usize = 0;
pub(super) const ROW_WHEN: usize = 1;
pub(super) const ROW_MODEL: usize = 2;
pub(super) const FIRST_RULE: usize = 3;

/// "When the timeout passes" (menu.js `WHEN`): `(name, what it does, the setting's value)`. The
/// daemon reads `global/permission_on_timeout`; anything but "stop" keeps going.
pub const WHEN: [(&str, &str, &str); 2] = [
    (
        "Deny and keep going",
        "Claude carries on without it.",
        "continue",
    ),
    ("Deny and stop", "The turn stops until you're back.", "stop"),
];
const ON_TIMEOUT: &str = "permission_on_timeout";

/// The stored choice's index in [`WHEN`].
pub(super) fn when_index(live: &Live) -> usize {
    usize::from(live.on_timeout.as_deref() == Some(WHEN[1].2))
}

pub(super) fn on_permissions(st: &MenuState) -> bool {
    st.layer == Layer::Settings && st.sheet.section == Section::Permissions
}

/// The page's last row: the last rule's, else the model's.
pub(super) fn last_row(live: &Live) -> usize {
    (FIRST_RULE + live.allow_rules.len())
        .saturating_sub(1)
        .max(ROW_MODEL)
}

pub(super) fn timeout_set(v: u64) -> Action {
    Action::Send(Call::SettingsSet {
        scope: s("global"),
        key: s("permission_timeout_secs"),
        value: json!(v),
    })
}

/// Pick option `i` of the open choice: it closes, and the setting is sent only when it changes.
pub(super) fn pick_when(st: &mut MenuState, live: &Live, i: usize) -> Option<Action> {
    st.sheet.when = None;
    let (_, _, value) = WHEN.get(i)?;
    (i != when_index(live)).then(|| {
        Action::Send(Call::SettingsSet {
            scope: s("global"),
            key: s(ON_TIMEOUT),
            value: json!(value),
        })
    })
}

/// Remove the always-allowed tool at `i` of the daemon's list (menu.js `remove`): an undoable
/// Hub action (`u` restores the same rule, by id), the toast, and the row collapsing where it
/// was once the daemon's list drops it.
pub(super) fn remove_rule(st: &mut MenuState, live: &Live, i: usize) -> Option<Action> {
    let rule = live.allow_rules.get(i)?;
    let what = format!("{} in {}", rule.tool, project_name(live, rule.project_id));
    st.say(format!("{what} asks again. u undoes"));
    st.sheet.leaving = Some((rule.clone(), i));
    Some(Action::Do {
        label: what,
        undo: vec![Call::AllowRuleRestore { rule_id: rule.id }],
        redo: vec![Call::AllowRuleDelete { rule_id: rule.id }],
    })
}

fn project_name(live: &Live, id: ProjectId) -> String {
    live.projects
        .iter()
        .find(|p| p.id == id)
        .map_or_else(|| format!("workspace {id}"), |p| p.name.clone())
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Section::Daemon => "Daemon",
            Section::Permissions => "Permissions",
            Section::Usage => "Usage",
            Section::Cost => "Cost",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            Section::Daemon => Glyph::Server,
            Section::Permissions => Glyph::Alert,
            Section::Usage => Glyph::Gauge,
            Section::Cost => Glyph::Coins,
        }
    }

    /// The page has rows the keyboard can sit on (menu.js `hasRows`): Permissions and Usage;
    /// Daemon and Cost are read-only.
    pub(super) fn has_rows(self) -> bool {
        matches!(self, Section::Permissions | Section::Usage)
    }

    /// The section `d` places down the list, stopping at the ends (no wrap).
    fn moved(self, d: isize) -> Section {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0) as isize;
        Self::ALL[(i + d).clamp(0, Self::ALL.len() as isize - 1) as usize]
    }
}

/// Where the settings keys are (menu.js `S.set.zone`): the section list, or the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetZone {
    #[default]
    Nav,
    Page,
}

/// The settings sheet's own state. The section stays when the sheet closes: the top bar's button
/// reopens it there.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SheetState {
    pub section: Section,
    pub zone: SheetZone,
    /// The `?` keys sheet is over the page.
    pub keys: bool,
    /// "When the timeout passes" is open: the option under the cursor. It has every key.
    pub when: Option<usize>,
    /// The always-allowed tool `d d` (or `x`) just removed, and its index then: drawn
    /// collapsing in its place once the daemon's list no longer has it, until the next key or
    /// click (menu.js `.rule.out`).
    pub leaving: Option<(AllowRule, usize)>,
    /// Usage page: Claude Code provider block folded (menu.js `S.set.ushut[0]`).
    pub usage_shut: bool,
    /// Cost page: "Where it went" grouping (`Canvas`, `Section`, `Model`; menu.js `S.set.cby`).
    pub cost_by: CostBy,
}

/// Open the sheet on `section`, or on the one it was last on. The keys start in the section list.
/// An existing canvas still waiting out its toast stays shut (its open would close the sheet).
pub fn open_settings(st: &mut MenuState, section: Option<Section>) {
    st.layer = Layer::Settings;
    st.opening = None;
    st.row = 0;
    st.sheet.zone = SheetZone::Nav;
    st.sheet.keys = false;
    st.sheet.when = None;
    st.sheet.leaving = None;
    if let Some(s) = section {
        st.sheet.section = s;
    }
}

/// Close the sheet, from any place in it.
pub(super) fn close_settings(st: &mut MenuState) {
    focus_sheet(st, false);
    st.layer = Layer::None;
    st.row = 0;
    st.sheet.keys = false;
}

/// The sheet as the scene draws it.
pub(super) fn settings(cx: &Ctx) -> Settings {
    let (live, st) = (cx.live, cx.s);
    let section = st.sheet.section;
    let (subtitle, page) = match section {
        Section::Daemon => (String::new(), Page::Daemon(daemon_rows(cx))),
        Section::Permissions => (
            s("How long Claude waits, and what it can do without asking."),
            Page::Permissions(Box::new(permissions(live, st))),
        ),
        Section::Usage => (
            s("Your plan limits, as each provider's CLI reports them."),
            Page::Usage(usage(live, st)),
        ),
        Section::Cost => {
            let (range, c) = cost_section(live, st);
            (range, Page::Cost(Box::new(c)))
        }
    };
    Settings {
        nav: Section::ALL
            .iter()
            .map(|&x| {
                let row = NavRow {
                    glyph: x.glyph(),
                    label: s(x.label()),
                    count: None,
                    alert: false,
                    current: x == section,
                };
                (x, row)
            })
            .collect(),
        title: s(section.label()),
        subtitle,
        page,
    }
}

/// The Daemon page's card (menu.js 738-740): what the sidebar's daemon card sums up, in full.
fn daemon_rows(cx: &Ctx) -> Vec<(String, String)> {
    let live = cx.live;
    [
        (
            "Status",
            s(if live.connected { "Running" } else { "Stopped" }),
        ),
        ("Canvases and chats", daemon_counts(cx)),
        ("Socket", live.socket.clone()),
        ("Data", live.data_dir.clone()),
    ]
    .map(|(l, v)| (s(l), v))
    .into()
}

/// The Permissions page (menu.js `makePerms`): the timeout, what a timeout does and the model,
/// then the always-allowed tools the daemon keeps. misc-7's toggles and per-tool timeouts have no
/// backend and are gone (SPEC §7.7: never invented). The focus mark shows only while the keys are
/// on the page.
fn permissions(live: &Live, st: &MenuState) -> Permissions {
    let row = (st.sheet.zone == SheetZone::Page).then(|| st.row.min(last_row(live)));
    let value = timeout_of(live);
    let editing = st.editing == Editing::Model;
    Permissions {
        timeout: SliderSetting {
            label: s("Approval timeout"),
            description: s("10 to 120 s"),
            min: *SLIDER.start() as u32,
            max: *SLIDER.end() as u32,
            step: TIMEOUT_STEP as u32,
            value: value.clamp(*SLIDER.start(), *SLIDER.end()) as u32,
            shown: value as u32,
            unit: s("s"),
            focused: row == Some(ROW_TIMEOUT),
        },
        when_passes: DropdownSetting {
            label: s("When the timeout passes"),
            options: WHEN.iter().map(|(n, d, _)| (s(n), s(d))).collect(),
            selected: when_index(live),
            focused: row == Some(ROW_WHEN),
            open: st.sheet.when,
        },
        model: Some(TextSetting {
            label: s("Model"),
            description: s("Passed to claude for every new turn. Global, not per branch."),
            value: if editing {
                st.text.clone()
            } else if let Some(i) = st.ui.model {
                // Picked in the dropdown: shown, not saved.
                s(MODELS[i])
            } else {
                live.model
                    .clone()
                    .filter(|m| !m.is_empty())
                    .unwrap_or_else(|| s("claude's default"))
            },
            editing,
            focused: row == Some(ROW_MODEL),
            menu: st.ui.open.map(|cursor| drop_menu(&st.ui, cursor)),
        }),
        rules: rule_rows(live, st, row),
    }
}

/// The always-allowed tools, newest first, with the one just removed collapsing where it was.
fn rule_rows(live: &Live, st: &MenuState, row: Option<usize>) -> Vec<AllowedRow> {
    let tz = &live.tz.0;
    let local = |ms: i64| {
        tz.to_datetime(jiff::Timestamp::from_millisecond(ms).unwrap_or(jiff::Timestamp::UNIX_EPOCH))
    };
    let now = local(live.now_ms);
    let row_of = |r: &AllowRule, i: usize, leaving: bool| {
        let at = local(r.created_at);
        let since = if at.date() == now.date() {
            at.strftime("%-H:%M")
        } else if at.year() == now.year() {
            at.strftime("%b %-d")
        } else {
            at.strftime("%b %-d %Y")
        };
        AllowedRow {
            id: r.id,
            glyph: match r.tool.as_str() {
                "Bash" => Glyph::Terminal,
                "Edit" | "Write" => Glyph::FileDiff,
                "WebFetch" => Glyph::BookOpen,
                "WebSearch" => Glyph::Search,
                _ => Glyph::Wrench,
            },
            tool: r.tool.clone(),
            project: project_name(live, r.project_id),
            since: since.to_string(),
            focused: !leaving && row == Some(FIRST_RULE + i),
            leaving,
        }
    };
    let mut rows: Vec<AllowedRow> = live
        .allow_rules
        .iter()
        .enumerate()
        .map(|(i, r)| row_of(r, i, false))
        .collect();
    if let Some((r, i)) = &st.sheet.leaving
        && !live.allow_rules.iter().any(|x| x.id == r.id)
    {
        rows.insert((*i).min(rows.len()), row_of(r, 0, true));
    }
    rows
}

/// Shown on a Usage row once its `resets_at` has passed with no newer CLI report.
const RESET_STALE: &str = "Reset, no report since";

/// The Usage page (menu.js 739-746, Claude only): `Current session` (`five_hour`) and `This week`
/// (`seven_day`) when the CLI has reported them, else empty.
fn usage(live: &Live, st: &MenuState) -> Usage {
    let shut = st.sheet.usage_shut;
    let focused = st.sheet.zone == SheetZone::Page;
    let mut rows = Vec::new();
    let mut updated = String::new();
    if let Some(u) = &live.claude_usage {
        if let Some(w) = u.windows.get("five_hour") {
            let expired = w.resets_at <= live.now_ms;
            rows.push(UsageRow {
                label: s("Current session"),
                resets: if expired {
                    s(RESET_STALE)
                } else {
                    reset_in(w.resets_at, live.now_ms)
                },
                percent: if expired { 0 } else { pct_of(w.utilization) },
            });
        }
        if let Some(w) = u.windows.get("seven_day") {
            let expired = w.resets_at <= live.now_ms;
            rows.push(UsageRow {
                label: s("This week"),
                resets: if expired {
                    s(RESET_STALE)
                } else {
                    reset_at(w.resets_at, &live.tz.0)
                },
                percent: if expired { 0 } else { pct_of(w.utilization) },
            });
        }
        if !rows.is_empty() {
            updated = format!("updated {}", relative_time(u.received_at, live.now_ms));
        }
    }
    let summary = if shut && !rows.is_empty() {
        rows.iter()
            .map(|r| format!("{}%", r.percent))
            .collect::<Vec<_>>()
            .join(" \u{00b7} ")
    } else {
        String::new()
    };
    Usage {
        provider: s(AGENT),
        updated,
        summary,
        shut,
        focused,
        rows,
    }
}

fn pct_of(u: f64) -> u8 {
    if u.is_finite() {
        (u.clamp(0.0, 1.0) * 100.0).round() as u8
    } else {
        0
    }
}

/// Five-hour window reset text (`Resets in {h} h {m} min`, menu.js 557).
fn reset_in(resets_at: i64, now_ms: i64) -> String {
    let diff = resets_at - now_ms;
    if diff <= 0 {
        return s(RESET_STALE);
    }
    let mins = (diff / 60_000).max(1);
    match (mins / 60, mins % 60) {
        (0, m) => format!("Resets in {m} min"),
        (h, 0) => format!("Resets in {h} h"),
        (h, m) => format!("Resets in {h} h {m} min"),
    }
}

/// Seven-day window reset text (`Resets Mon 9:00` in the user's time zone, menu.js 557).
fn reset_at(resets_at: i64, tz: &jiff::tz::TimeZone) -> String {
    let at = tz.to_datetime(
        jiff::Timestamp::from_millisecond(resets_at).unwrap_or(jiff::Timestamp::UNIX_EPOCH),
    );
    format!("Resets {}", at.strftime("%a %-H:%M"))
}

const EM_DASH: &str = "\u{2014}";
const COST_TOP_ROWS: usize = 5;

/// Exact USD with thousands commas for table cells and tooltips (menu.js `cents` 585).
pub(super) fn format_cents(v: f64) -> String {
    let v = if v.is_finite() && v > 0.0 { v } else { 0.0 };
    let total_cents = (v * 100.0).round() as u64;
    let dollars = total_cents / 100;
    let cents = total_cents % 100;
    format!("${}.{cents:02}", with_commas(dollars))
}

fn with_commas(n: u64) -> String {
    let digits = n.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Headline USD: `$1.2k` at >= 1000, rounded whole dollars at >= 1, exact cents for small real
/// spend under $1 so a first cheap turn does not read `$0` (menu.js `money` 586).
pub(super) fn format_money(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return s("$0");
    }
    if v >= 1_000.0 {
        format!("${:.1}k", v / 1_000.0)
    } else if v >= 1.0 {
        format!("${}", v.round() as u64)
    } else {
        format_cents(v)
    }
}

/// Compact token count (menu.js `ctok` 587).
pub(super) fn format_tokens(v: u64) -> String {
    if v >= 1_000_000_000 {
        format!("{:.1}B", v as f64 / 1e9)
    } else if v >= 1_000_000 {
        format!("{:.1}M", v as f64 / 1e6)
    } else if v >= 1_000 {
        format!("{}k", (v as f64 / 1e3).round() as u64)
    } else {
        v.to_string()
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn format_range(first: jiff::civil::Date, last: jiff::civil::Date) -> String {
    format!(
        "{} \u{2013} {}, {}",
        first.strftime("%b %-d"),
        last.strftime("%b %-d"),
        last.year()
    )
}

fn default_date_range(now_ms: i64, tz: &jiff::tz::TimeZone) -> String {
    let last = tz
        .to_datetime(
            jiff::Timestamp::from_millisecond(now_ms).unwrap_or(jiff::Timestamp::UNIX_EPOCH),
        )
        .date();
    let first = last.checked_sub(jiff::Span::new().days(29)).unwrap_or(last);
    format_range(first, last)
}

/// The Cost page and its date-range subtitle (menu.js `costHtml` 589-626, Claude only).
fn cost_section(live: &Live, st: &MenuState) -> (String, Cost) {
    let by = st.sheet.cost_by;
    let empty_cost = || Cost {
        empty: true,
        total: s("$0"),
        provider_sub: s("100%"),
        token_cells: [
            CostTokenCell {
                label: s("Input \u{00b7} uncached"),
                value: s(EM_DASH),
                sub: String::new(),
            },
            CostTokenCell {
                label: s("Input \u{00b7} cached"),
                value: s(EM_DASH),
                sub: String::new(),
            },
            CostTokenCell {
                label: s("Output"),
                value: s(EM_DASH),
                sub: String::new(),
            },
        ],
        y_max: s("$0"),
        max_day_usd: 0.0,
        avg_cents: s("$0.00"),
        days: vec![],
        by,
        rows: vec![],
    };

    let Some(rep) = &live.cost_report else {
        return (default_date_range(live.now_ms, &live.tz.0), empty_cost());
    };
    let parsed_dates: Vec<Option<jiff::civil::Date>> = rep
        .days
        .iter()
        .map(|d| d.day.parse::<jiff::civil::Date>().ok())
        .collect();
    let range = match (
        parsed_dates.first().copied().flatten(),
        parsed_dates.last().copied().flatten(),
    ) {
        (Some(first), Some(last)) => format_range(first, last),
        _ => default_date_range(live.now_ms, &live.tz.0),
    };
    if !rep.total_usd.is_finite() || rep.total_usd <= 0.0 || rep.days.is_empty() {
        return (range, empty_cost());
    }

    let tot = rep.total_usd;
    let n = rep.days.len();
    let avg = tot / n as f64;
    let max_day_usd = rep
        .days
        .iter()
        .map(|d| d.usd)
        .fold(0.0_f64, |a, b| if b.is_finite() { a.max(b) } else { a });

    let (provider_sub, token_cells) = match &rep.tokens {
        Some(t) => {
            let inp = t.input_uncached.saturating_add(t.input_cached);
            let uncached_sub = if inp > 0 {
                format!(
                    "{}% of input",
                    (t.input_uncached as f64 / inp as f64 * 100.0).round() as u64
                )
            } else {
                String::new()
            };
            let cached_sub = if inp > 0 {
                let pct = (t.input_cached as f64 / inp as f64 * 100.0).round() as u64;
                match t.cache_saved_usd.filter(|&s| s.is_finite() && s >= 0.5) {
                    Some(saved) => {
                        format!("{pct}% of input \u{00b7} saved {}", format_money(saved))
                    }
                    None => format!("{pct}% of input"),
                }
            } else {
                String::new()
            };
            (
                format!("100% \u{00b7} {} tokens", format_tokens(t.total())),
                [
                    CostTokenCell {
                        label: s("Input \u{00b7} uncached"),
                        value: format_tokens(t.input_uncached),
                        sub: uncached_sub,
                    },
                    CostTokenCell {
                        label: s("Input \u{00b7} cached"),
                        value: format_tokens(t.input_cached),
                        sub: cached_sub,
                    },
                    CostTokenCell {
                        label: s("Output"),
                        value: format_tokens(t.output),
                        sub: String::new(),
                    },
                ],
            )
        }
        None => (
            s("100%"),
            [
                CostTokenCell {
                    label: s("Input \u{00b7} uncached"),
                    value: s(EM_DASH),
                    sub: String::new(),
                },
                CostTokenCell {
                    label: s("Input \u{00b7} cached"),
                    value: s(EM_DASH),
                    sub: String::new(),
                },
                CostTokenCell {
                    label: s("Output"),
                    value: s(EM_DASH),
                    sub: String::new(),
                },
            ],
        ),
    };

    let days: Vec<CostDayBar> = rep
        .days
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let usd = if d.usd.is_finite() && d.usd > 0.0 {
                d.usd
            } else {
                0.0
            };
            let date = parsed_dates[i];
            let axis = if (n - 1 - i).is_multiple_of(7) {
                date.map_or_else(|| d.day.clone(), |dt| dt.strftime("%b %-d").to_string())
            } else {
                String::new()
            };
            let tip_date =
                date.map_or_else(|| d.day.clone(), |dt| dt.strftime("%a, %b %-d").to_string());
            let vs_avg_pct = if avg > 0.0 {
                ((usd / avg - 1.0) * 100.0).round() as i64
            } else {
                0
            };
            CostDayBar {
                usd,
                cents: format_cents(usd),
                axis,
                tip_date,
                vs_avg_pct,
            }
        })
        .collect();

    let rows = cost_rows(rep, tot, by);

    (
        range,
        Cost {
            empty: false,
            total: format_money(tot),
            provider_sub,
            token_cells,
            y_max: format_money(max_day_usd),
            max_day_usd,
            avg_cents: format_cents(avg),
            days,
            by,
            rows,
        },
    )
}

/// Top 5 rows plus an optional folded "Other" tail (menu.js 600-609).
fn cost_rows(rep: &clerse_protocol::CostReport, tot: f64, by: CostBy) -> Vec<CostRow> {
    let make = |name: String,
                detail: String,
                usd: f64,
                tokens: Option<u64>,
                show_icon: bool,
                other: bool| CostRow {
        name,
        detail,
        cost: format_cents(usd),
        share: format!("{:.1}%", if tot > 0.0 { usd / tot * 100.0 } else { 0.0 }),
        tokens: tokens.map_or_else(|| s(EM_DASH), format_tokens),
        show_icon,
        other,
    };
    let tail_tokens = |iter: &[Option<u64>]| -> Option<u64> {
        let mut any = false;
        let mut sum = 0_u64;
        for &t in iter {
            if let Some(v) = t {
                any = true;
                sum = sum.saturating_add(v);
            }
        }
        any.then_some(sum)
    };
    match by {
        CostBy::Canvas => {
            let mut rows: Vec<CostRow> = rep
                .by_canvas
                .iter()
                .take(COST_TOP_ROWS)
                .map(|c| {
                    let chats = plural(c.chats as usize, "chat", "chats");
                    let detail = if c.branches > 0 {
                        format!(
                            "{chats} \u{00b7} {}",
                            plural(c.branches as usize, "branch", "branches")
                        )
                    } else {
                        chats
                    };
                    make(c.name.clone(), detail, c.usd, c.tokens, false, false)
                })
                .collect();
            if rep.by_canvas.len() > COST_TOP_ROWS {
                let rest = &rep.by_canvas[COST_TOP_ROWS..];
                let usd: f64 = rest.iter().map(|c| c.usd).sum();
                let toks: Vec<Option<u64>> = rest.iter().map(|c| c.tokens).collect();
                rows.push(make(
                    s("Other"),
                    format!(
                        "{} more {}",
                        rest.len(),
                        if rest.len() == 1 {
                            "canvas"
                        } else {
                            "canvases"
                        }
                    ),
                    usd,
                    tail_tokens(&toks),
                    false,
                    true,
                ));
            }
            rows
        }
        CostBy::Section => {
            let mut rows: Vec<CostRow> = rep
                .by_chat
                .iter()
                .take(COST_TOP_ROWS)
                .map(|c| {
                    let detail = if c.branches > 0 {
                        format!(
                            "{} \u{00b7} {}",
                            c.project_name,
                            plural(c.branches as usize, "branch", "branches")
                        )
                    } else {
                        c.project_name.clone()
                    };
                    make(c.name.clone(), detail, c.usd, c.tokens, false, false)
                })
                .collect();
            if rep.by_chat.len() > COST_TOP_ROWS {
                let rest = &rep.by_chat[COST_TOP_ROWS..];
                let usd: f64 = rest.iter().map(|c| c.usd).sum();
                let toks: Vec<Option<u64>> = rest.iter().map(|c| c.tokens).collect();
                rows.push(make(
                    s("Other"),
                    format!(
                        "{} more {}",
                        rest.len(),
                        if rest.len() == 1 { "chat" } else { "chats" }
                    ),
                    usd,
                    tail_tokens(&toks),
                    false,
                    true,
                ));
            }
            rows
        }
        CostBy::Model => {
            let mut rows: Vec<CostRow> = rep
                .by_model
                .iter()
                .take(COST_TOP_ROWS)
                .map(|m| make(m.model.clone(), s(AGENT), m.usd, m.tokens, true, false))
                .collect();
            if rep.by_model.len() > COST_TOP_ROWS {
                let rest = &rep.by_model[COST_TOP_ROWS..];
                let usd: f64 = rest.iter().map(|m| m.usd).sum();
                let toks: Vec<Option<u64>> = rest.iter().map(|m| m.tokens).collect();
                rows.push(make(
                    s("Other"),
                    format!(
                        "{} more {}",
                        rest.len(),
                        if rest.len() == 1 { "model" } else { "models" }
                    ),
                    usd,
                    tail_tokens(&toks),
                    false,
                    true,
                ));
            }
            rows
        }
    }
}

/// menu.js `SETTINGS_KEYS`.
pub(super) fn settings_keys() -> KeysSheet {
    let group = |title: &str, rows: &[(&str, &str)]| KeyGroup {
        title: s(title),
        rows: rows.iter().map(|(k, d)| (s(k), s(d))).collect(),
    };
    KeysSheet {
        title: s("Keys: Settings"),
        groups: vec![
            group(
                "Sections",
                &[
                    ("j k", "Pick a section"),
                    ("l", "Into the page (Permissions)"),
                    ("c", "Cost: by canvas, section or model"),
                    ("esc", "Close settings"),
                ],
            ),
            group(
                "On a page",
                &[
                    ("j k", "Pick a setting"),
                    ("h l", "Shorter or longer timeout"),
                    ("\u{21b5}", "Open the choice; in Usage, fold or open"),
                    ("d d", "Remove an always-allowed tool"),
                    ("u", "Put it back"),
                    ("h l", "Usage: fold or open a provider"),
                    ("esc", "Back to the sections"),
                ],
            ),
            group(
                "Everywhere",
                &[
                    ("ctrl h", "Focus the sections"),
                    ("ctrl l", "Focus the page"),
                    ("?", "Show or hide these keys"),
                ],
            ),
        ],
    }
}

/// The rows of the open model dropdown.
pub(super) fn drop_menu(ui: &MenuUi, cursor: usize) -> DropMenu {
    DropMenu {
        rows: MODELS
            .iter()
            .enumerate()
            .map(|(i, o)| (s(o), ui.model == Some(i)))
            .collect(),
        cursor,
    }
}

/// ctrl-h and ctrl-l, caught before every other key while the sheet shows (menu.js `onKey`): the
/// keys go to the section list or the page. A page that has no rows stays where it is, and
/// ctrl-l on the page does nothing. Leaving the page drops what it had open (see
/// [`drop_open_controls`]).
pub(super) fn focus_sheet(st: &mut MenuState, page: bool) {
    if page {
        if st.sheet.section.has_rows() && st.sheet.zone != SheetZone::Page {
            st.sheet.zone = SheetZone::Page;
            st.row = 0;
        }
    } else {
        st.sheet.zone = SheetZone::Nav;
        drop_open_controls(st);
    }
}

/// Close the dropdowns and drop a half-typed model: what a key could still be going to while the
/// keys have moved elsewhere (to the section list, under the keys sheet).
pub(super) fn drop_open_controls(st: &mut MenuState) {
    st.ui.apply(UiAction::Close);
    st.sheet.when = None;
    if st.editing == Editing::Model {
        st.editing = Editing::None;
        st.text.clear();
    }
}

/// A key on the sheet (after an open dropdown or the model field took theirs).
pub(super) fn settings_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    // `d d` needs its two presses in a row; a removed rule's collapse ends with any key.
    let armed = st.armed.take();
    st.sheet.leaving = None;
    // An open "When the timeout passes" has every key (menu.js `key`: `if (open)`).
    if let Some(cur) = st.sheet.when {
        match key {
            "j" | "down" => st.sheet.when = Some((cur + 1).min(WHEN.len() - 1)),
            "k" | "up" => st.sheet.when = Some(cur.saturating_sub(1)),
            "enter" => return pick_when(st, live, cur),
            "escape" => st.sheet.when = None,
            _ => {}
        }
        return None;
    }
    if key == "?" {
        st.sheet.keys = !st.sheet.keys;
        return None;
    }
    // The keys sheet takes every key; Esc closes it, not the sheet.
    if st.sheet.keys {
        if key == "escape" {
            st.sheet.keys = false;
        }
        return None;
    }
    match st.sheet.zone {
        SheetZone::Nav => {
            match key {
                "j" | "down" => st.sheet.section = st.sheet.section.moved(1),
                "k" | "up" => st.sheet.section = st.sheet.section.moved(-1),
                // menu.js 1130: `c` on Cost cycles Canvas -> Section -> Model.
                "c" if st.sheet.section == Section::Cost => {
                    st.sheet.cost_by = st.sheet.cost_by.next();
                }
                "l" | "right" | "enter" => focus_sheet(st, true),
                "escape" => close_settings(st),
                _ => {}
            }
            None
        }
        SheetZone::Page if key == "escape" => {
            focus_sheet(st, false);
            None
        }
        SheetZone::Page if st.sheet.section == Section::Usage => usage_key(st, key),
        SheetZone::Page => permissions_key(st, live, key, armed),
    }
}

/// A key on the Usage page (menu.js `setKey` 1136-1144): Claude-only has one provider, so
/// j / k are no-ops; Enter or Space folds/opens, h folds, l opens.
fn usage_key(st: &mut MenuState, key: &str) -> Option<Action> {
    match key {
        "j" | "down" | "k" | "up" => {}
        "enter" | " " => st.sheet.usage_shut = !st.sheet.usage_shut,
        "h" | "left" => st.sheet.usage_shut = true,
        "l" | "right" => st.sheet.usage_shut = false,
        _ => {}
    }
    None
}

/// A key on the Permissions page (menu.js `makePerms` `key`).
fn permissions_key(
    st: &mut MenuState,
    live: &Live,
    key: &str,
    armed: Option<char>,
) -> Option<Action> {
    // A rule removed under the cursor leaves it on the row that took its place.
    let last = last_row(live);
    st.row = st.row.min(last);
    match key {
        "j" | "down" => {
            st.row = (st.row + 1).min(last);
            None
        }
        "k" | "up" => {
            st.row = st.row.saturating_sub(1);
            None
        }
        "h" | "l" | "left" | "right" if st.row == ROW_TIMEOUT => {
            let v = timeout_of(live);
            let v = if matches!(key, "h" | "left") {
                v.saturating_sub(TIMEOUT_STEP)
            } else {
                v + TIMEOUT_STEP
            };
            Some(timeout_set(v.clamp(*SLIDER.start(), *SLIDER.end())))
        }
        "m" => {
            st.ui.apply(UiAction::Open);
            None
        }
        "enter" if st.row == ROW_WHEN => {
            st.sheet.when = Some(when_index(live));
            None
        }
        "enter" if st.row == ROW_MODEL => {
            st.editing = Editing::Model;
            st.text = live.model.clone().unwrap_or_default();
            None
        }
        "d" if st.row >= FIRST_RULE && armed == Some('d') => {
            remove_rule(st, live, st.row - FIRST_RULE)
        }
        "d" if st.row >= FIRST_RULE => {
            st.armed = Some('d');
            None
        }
        // menu.js `setKey`: `u` on the page takes back the Hub's newest action (a removed rule
        // comes back), ctrl-r does it again.
        "u" => Some(Action::Undo),
        "ctrl-r" => Some(Action::Redo),
        _ => None,
    }
}
