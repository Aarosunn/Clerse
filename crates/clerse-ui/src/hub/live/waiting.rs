use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Cmd,
    Script,
    Path,
    Url,
    Search,
    Question,
    Other,
}

pub(super) fn kind(r: &PermissionRequest) -> Kind {
    let said = |key| r.input.get(key).is_some_and(Value::is_string);
    let lines = || str_of(&r.input, "command").contains('\n');
    match r.kind {
        ToolKind::Command if said("command") && lines() => Kind::Script,
        ToolKind::Command if said("command") => Kind::Cmd,
        ToolKind::Edit => Kind::Path,
        ToolKind::Web if said("url") => Kind::Url,
        ToolKind::Web if said("query") => Kind::Search,
        ToolKind::Question => Kind::Question,
        _ => Kind::Other,
    }
}

pub(super) fn limited(r: &PermissionRequest) -> bool {
    kind(r) == Kind::Question
}

pub(super) fn glyph(r: &PermissionRequest) -> Glyph {
    match kind(r) {
        Kind::Cmd | Kind::Script => Glyph::Terminal,
        Kind::Path => Glyph::Diff,
        Kind::Url | Kind::Search => Glyph::Search,
        Kind::Question => Glyph::Message,
        Kind::Other => Glyph::Wrench,
    }
}

/// "Always allow" is a rule for the whole tool in that canvas (PROTOCOL.md, `permission.respond`):
/// the button names the tool.
fn what(r: &PermissionRequest) -> String {
    plain_line(&r.tool_name)
}

fn command(r: &PermissionRequest) -> String {
    plain_text(&str_of(&r.input, "command"))
}

fn path_of(r: &PermissionRequest) -> String {
    if let [one] = &r.files[..] {
        return one.path.clone();
    }
    let p = str_of(&r.input, "file_path");
    if p.is_empty() {
        str_of(&r.input, "notebook_path")
    } else {
        p
    }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn paths(r: &PermissionRequest, home: Option<&str>) -> Vec<String> {
    let path = |f: &FilePatch| crate::state::tildify(&f.path, home);
    r.files.iter().map(path).collect()
}

pub(super) fn summary(r: &PermissionRequest, home: Option<&str>) -> String {
    let cmd = command(r);
    let text = match kind(r) {
        Kind::Cmd => cmd,
        Kind::Script => cmd
            .lines()
            .find(|l| {
                let t = l.trim_start();
                !t.is_empty() && !t.starts_with('#') && !t.starts_with("set -")
            })
            .unwrap_or(&cmd)
            .to_string(),
        Kind::Path if r.files.len() > 1 => {
            let names = paths(r, home).join(", ");
            format!("{}: {names}", file_count(r.files.len()))
        }
        Kind::Path => {
            let p = crate::state::tildify(&path_of(r), home);
            let parts: Vec<&str> = p.split('/').collect();
            if parts.len() > 3 {
                format!("{}/…/{}", parts[..2].join("/"), parts[parts.len() - 1])
            } else {
                p
            }
        }
        Kind::Url => {
            let url = str_of(&r.input, "url");
            let u = url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"))
                .unwrap_or(&url);
            let u = u
                .split(['?', '#'])
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            let seg: Vec<&str> = u.split('/').collect();
            if seg.len() > 2 {
                format!("{}/…/{}", seg[0], seg[seg.len() - 1])
            } else {
                u.to_string()
            }
        }
        Kind::Search => str_of(&r.input, "query"),
        Kind::Question => questions(r).first().map_or_else(
            || format!("{} has a question", agent_name(r.driver)),
            |q| q.question.clone(),
        ),
        Kind::Other => {
            let t = target(&r.input);
            if t.is_empty() {
                serde_json::to_string(&r.input).unwrap_or_default()
            } else {
                t
            }
        }
    };
    if text.trim().is_empty() {
        what(r)
    } else {
        plain_line(&text)
    }
}

pub(super) fn name(r: &PermissionRequest, home: Option<&str>) -> String {
    let text = summary(r, home);
    if text == what(r) {
        text
    } else {
        format!("{} {text}", what(r))
    }
}

pub(super) fn copy_text(r: &PermissionRequest) -> String {
    let text = match kind(r) {
        Kind::Cmd | Kind::Script => str_of(&r.input, "command"),
        Kind::Path if !r.files.is_empty() => paths(r, None).join("\n"),
        Kind::Path => path_of(r),
        Kind::Url => str_of(&r.input, "url"),
        Kind::Search => str_of(&r.input, "query"),
        Kind::Question => questions(r)
            .iter()
            .map(|q| q.question.clone())
            .collect::<Vec<_>>()
            .join("\n"),
        Kind::Other => pretty(&r.input),
    };
    if text.is_empty() && limited(r) {
        pretty(&r.input)
    } else {
        text
    }
}

fn tok(text: impl Into<String>, tone: Tone) -> Tok {
    Tok {
        text: text.into(),
        tone,
    }
}

pub(super) fn code(r: &PermissionRequest, home: Option<&str>, expanded: bool) -> Code {
    let plain =
        |text: &str| -> Vec<Vec<Tok>> { text.lines().map(|l| vec![tok(l, Tone::Plain)]).collect() };
    let (lines, numbered) = match kind(r) {
        Kind::Cmd => (steps(&command(r)), false),
        Kind::Script => (
            command(r)
                .split('\n')
                .map(|l| shell::line(l, true))
                .collect(),
            true,
        ),
        Kind::Path => (edit_lines(r, home, expanded), false),
        Kind::Url => {
            let url = plain_line(&str_of(&r.input, "url"));
            let verb = match r.driver {
                Driver::Claude => "Fetch",
                Driver::Codex | Driver::Antigravity | Driver::Unknown => "Reach",
            };
            let scheme = ["https://", "http://"]
                .into_iter()
                .find(|s| url.starts_with(s))
                .unwrap_or("");
            let rest = &url[scheme.len()..];
            let host = rest.find('/').unwrap_or(rest.len());
            (
                vec![vec![
                    tok(format!("{verb} {scheme}"), Tone::Dim),
                    tok(&rest[..host], Tone::Lit),
                    tok(&rest[host..], Tone::Dim),
                ]],
                false,
            )
        }
        Kind::Search => (
            vec![vec![
                tok("Search ", Tone::Dim),
                tok(plain_line(&str_of(&r.input, "query")), Tone::Lit),
            ]],
            false,
        ),
        Kind::Question => (
            questions(r)
                .iter()
                .flat_map(|q| {
                    let option = |o| tok(format!("  {}", option_text(o)), Tone::Dim);
                    let options = q.options.iter().map(|o| vec![option(o)]);
                    plain(&plain_text(&q.question))
                        .into_iter()
                        .chain(options.collect::<Vec<_>>())
                })
                .collect(),
            false,
        ),
        Kind::Other if r.driver != Driver::Claude => (plain(&other_ask(r)), false),
        Kind::Other => (plain(&plain_text(&pretty(&r.input))), false),
    };
    let lines = if lines.is_empty() && limited(r) {
        plain(&plain_text(&pretty(&r.input)))
    } else {
        lines
    };
    Code {
        lines,
        numbered,
        expanded,
        change: ask_files(r).iter().any(|f| !f.rows.is_empty()),
    }
}

fn details(r: &PermissionRequest) -> Vec<String> {
    let mut lines = ask_details(r);
    lines.splice(..0, r.agent_id.map(|_| by_agent(None)));
    match kind(r) {
        Kind::Url if r.driver == Driver::Claude => lines.extend(input_beside(&r.input, &["url"])),
        Kind::Search if r.driver == Driver::Claude => {
            lines.extend(input_beside(&r.input, &["query"]));
        }
        _ => {}
    }
    lines
}

fn edit_lines(r: &PermissionRequest, home: Option<&str>, change: bool) -> Vec<Vec<Tok>> {
    let path = |path: &str, end: String| {
        let p = crate::state::tildify(path, home);
        let cut = p.rfind('/').map_or(0, |i| i + 1);
        let mut line = vec![tok(&p[..cut], Tone::Dim), tok(&p[cut..], Tone::Lit)];
        if !end.is_empty() {
            line.push(tok(end, Tone::Dim));
        }
        if r.files.is_empty() {
            line.insert(0, tok(format!("{} ", what(r)), Tone::Dim));
        }
        line
    };
    let files = ask_files(r);
    if files.is_empty() {
        return vec![path(&plain_line(&path_of(r)), String::new())];
    }
    let mut lines = vec![];
    for f in files.iter() {
        let mut end = f.change.map_or(String::new(), |c| format!(" {c}"));
        if f.added + f.removed > 0 {
            end += &format!(" +{} \u{2212}{}", f.added, f.removed);
        }
        lines.push(path(&f.path, end));
        if change {
            let lang = CodeLang::of_path(&f.path);
            lines.extend(f.rows.iter().map(|row| diff_line(row, lang)));
        }
    }
    lines
}

fn diff_line(row: &DiffLine, lang: CodeLang) -> Vec<Tok> {
    use crate::viewer::highlight::{self, highlight};
    let sign = match row.kind {
        DiffKind::Gap => return vec![tok(row.text.clone(), Tone::Dim)],
        DiffKind::Added => tok("+ ", Tone::Added),
        DiffKind::Removed => tok("\u{2212} ", Tone::Removed),
        DiffKind::Context => tok("  ", Tone::Plain),
    };
    let tone = |t| match t {
        highlight::Tok::Comment => Tone::Comment,
        highlight::Tok::Str => Tone::Str,
        highlight::Tok::Keyword => Tone::Keyword,
        highlight::Tok::Type | highlight::Tok::Macro | highlight::Tok::Attr => Tone::Flag,
        highlight::Tok::Number => Tone::Var,
        highlight::Tok::Heading => Tone::Command,
        highlight::Tok::Plain
        | highlight::Tok::Prompt
        | highlight::Tok::Ok
        | highlight::Tok::Bad => Tone::Plain,
    };
    let text = highlight(&row.text, lang).into_iter();
    std::iter::once(sign)
        .chain(text.map(|(t, said)| tok(said, tone(t))))
        .collect()
}

fn steps(cmd: &str) -> Vec<Vec<Tok>> {
    let mut parts = vec![];
    let mut start = 0;
    for (i, _) in cmd.match_indices(' ') {
        let next = &cmd[i + 1..];
        if next.starts_with("&&") || next.starts_with('|') || next.starts_with(';') {
            parts.push(&cmd[start..i]);
            start = i + 1;
        }
    }
    parts.push(&cmd[start..]);
    parts
        .into_iter()
        .enumerate()
        .map(|(i, step)| {
            let mut line = shell::line(step, true);
            if i > 0 {
                line.insert(0, tok("  ", Tone::Plain));
            }
            line
        })
        .collect()
}

fn tag(r: &PermissionRequest) -> Option<String> {
    (kind(r) == Kind::Script).then(|| {
        let n = str_of(&r.input, "command").split('\n').count();
        format!("{n} lines")
    })
}

/// `None` for a request without `created_at`, from an older daemon.
pub(super) fn countdown(r: &PermissionRequest, now: i64) -> Option<Countdown> {
    let span = r.deadline_ms - r.requested_at?;
    if span <= 0 {
        return None;
    }
    let left = (r.deadline_ms - now).clamp(0, span);
    Some(Countdown {
        request: r.request_id.clone(),
        fraction: left as f32 / span as f32,
        left_ms: left as u64,
    })
}

fn place(cx: &Ctx, r: &PermissionRequest) -> String {
    match cx.owner(r) {
        (Some(w), Some(t)) => format!("{} / {}", w.p.name, t.title),
        (Some(w), None) => w.p.name.clone(),
        (None, _) => format!("workspace {}", r.project_id),
    }
}

fn project_name(cx: &Ctx, r: &PermissionRequest) -> String {
    cx.owner(r).0.map_or_else(
        || format!("workspace {}", r.project_id),
        |w| w.p.name.clone(),
    )
}

fn buttons(r: &PermissionRequest) -> Vec<Btn> {
    let mut v = vec![];
    if !limited(r) && r.allow.takes(Decision::Allow) {
        v.push(btn("y", "allow once", BtnStyle::Raised));
    }
    if !limited(r) && r.allow.takes(Decision::AllowAlways) {
        let always = match r.driver {
            Driver::Claude => format!("always allow {} here", what(r)),
            _ => format!("always, in this project: {}", what(r)),
        };
        v.push(btn("a", &always, BtnStyle::Ghost));
    }
    v.push(btn("n", "deny", BtnStyle::Ghost));
    v.push(btn("N", "deny, say why", BtnStyle::Ghost));
    v.push(btn("↵", "open thread", BtnStyle::Ghost));
    v
}

pub(super) fn waiting_keys() -> KeysSheet {
    let rows = [
        ("j k", "Move between requests"),
        ("y", "Allow once"),
        ("a", "Always allow that tool in this canvas"),
        ("n", "Deny"),
        ("N", "Deny and say why"),
        ("e", "Show a change, or all of a long request"),
        ("c", "Copy the request"),
        ("↵", "Open the thread"),
        ("u", "Take the last answer back"),
        ("esc", "Close Waiting"),
        ("?", "Show or hide these keys"),
    ];
    KeysSheet {
        title: s("Keys: Waiting"),
        groups: vec![KeyGroup {
            title: s("Waiting"),
            rows: rows.iter().map(|(k, d)| (s(k), s(d))).collect(),
        }],
    }
}

pub(super) fn waiting_sheet(cx: &Ctx) -> Waiting {
    let (live, st) = (cx.live, cx.s);
    let home = live.home.as_deref();
    let pending = cx.pending();
    let sel = cx.request().map(|r| r.request_id.clone());
    let rows: Vec<WaitRow> = pending
        .iter()
        .map(|r| {
            let left = secs_left(r, live.now_ms);
            let open = (Some(&r.request_id) == sel.as_ref()).then(|| WaitOpen {
                bar: countdown(r, live.now_ms),
                agent: agent_name(r.driver),
                details: details(r),
                reason: (r.description.clone())
                    .or_else(|| {
                        let command = matches!(kind(r), Kind::Cmd | Kind::Script);
                        command.then(|| str_of(&r.input, "description"))
                    })
                    .filter(|d| !d.trim().is_empty())
                    .map(|d| plain_text(&d)),
                code: code(r, home, st.expanded.contains(&r.request_id)),
                copied: st
                    .copied
                    .as_ref()
                    .filter(|(id, _)| *id == r.request_id)
                    .map(|&(_, n)| n),
                buttons: buttons(r),
                reply: (st.editing == Editing::Why && st.request.as_ref() == Some(&r.request_id))
                    .then(|| st.text.clone()),
            });
            WaitRow {
                glyph: glyph(r),
                text: summary(r, home),
                tag: tag(r),
                place: place(cx, r),
                clock: when::clock(left),
                soon: left < 60,
                open,
            }
        })
        .collect();
    let n = rows.len();
    Waiting {
        title: s("Waiting"),
        count: (n > 0).then_some(n as u32),
        keys_hint: hint("?", "keys"),
        rows,
        empty: (n == 0).then(|| s("Nothing waiting")),
        say: st.toast.clone(),
    }
}

pub fn open_waiting(st: &mut MenuState, live: &Live) {
    st.cover_list();
    st.layer = Layer::Waiting;
    st.toast = None;
    st.request = None;
    st.row = 0;
    pin(st, live);
}

pub(super) fn close_waiting(st: &mut MenuState) {
    st.layer = Layer::None;
    st.keys = false;
    st.toast = None;
    st.row = 0;
}

pub fn timed_out(st: &mut MenuState, r: &PermissionRequest, home: Option<&str>) {
    if st.layer == Layer::Waiting {
        let spills = if st.editing == Editing::Spill {
            SPILLS
        } else {
            ""
        };
        st.say(format!("Timed out, denied: {}{spills}", name(r, home)));
    }
}

const SPILLS: &str = " \u{b7} what you wrote goes to the chat\u{2019}s box";

pub fn request_left(
    st: &mut MenuState,
    r: &PermissionRequest,
    home: Option<&str>,
) -> Option<String> {
    if st.editing == Editing::Why && st.request.as_ref() == Some(&r.request_id) {
        st.editing = Editing::Spill;
        st.spill = Some((r.node_id, std::mem::take(&mut st.text)));
        st.say(format!("No longer asked: {}{SPILLS}", name(r, home)));
    }
    let held = (st.held.iter()).position(|h| h.request.request_id == r.request_id)?;
    match st.held.remove(held).call {
        Call::PermissionRespond { message, .. } => message,
        _ => None,
    }
}

pub(super) fn spill_key(st: &mut MenuState, live: &Live, key: &str) {
    let Some((_, words)) = st.spill.as_mut().filter(|_| typed(key)) else {
        st.editing = Editing::None;
        pin(st, live);
        return;
    };
    type_into(words, key);
    say_spill(st);
}

pub(super) fn spill_paste(st: &mut MenuState, text: impl Iterator<Item = char>) {
    if let Some((_, words)) = &mut st.spill {
        words.extend(text);
        say_spill(st);
    }
}

fn say_spill(st: &mut MenuState) {
    let Some((_, words)) = &st.spill else { return };
    let end: Vec<char> = words.chars().rev().take(40).collect();
    let end: String = end.into_iter().rev().collect();
    st.say(format!("In the chat\u{2019}s box: {end}"));
}

pub(super) fn beside_reply(st: &mut MenuState, live: &Live, b: KeyBtn) -> bool {
    if b == KeyBtn::Why {
        return true;
    }
    st.editing = Editing::None;
    if b == KeyBtn::Deny {
        deny_why(st, live);
        return true;
    }
    let words = std::mem::take(&mut st.text);
    let asked = Ctx::new(live, st).exact().map(|r| r.node_id);
    if let Some(node) = asked.filter(|_| !words.trim().is_empty()) {
        st.spill = Some((node, words));
    }
    false
}

pub(super) fn select(st: &mut MenuState, live: &Live, i: usize) {
    let Some(id) = Ctx::new(live, st)
        .pending()
        .get(i)
        .map(|r| r.request_id.clone())
    else {
        return;
    };
    if st.editing == Editing::Spill {
        st.editing = Editing::None;
    }
    if st.request.as_ref() != Some(&id) && st.editing == Editing::Why {
        st.editing = Editing::None;
        st.text.clear();
    }
    st.request = Some(id);
    st.row = i;
}

pub(super) fn waiting_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    if st.keys {
        if matches!(key, "?" | "escape") {
            st.keys = false;
        }
        return None;
    }
    match key {
        "?" => {
            st.keys = true;
            None
        }
        "escape" => {
            close_waiting(st);
            None
        }
        "j" | "down" | "k" | "up" => {
            let d = if matches!(key, "j" | "down") { 1 } else { -1 };
            let cx = Ctx::new(live, st);
            let ids: Vec<String> = cx.pending().iter().map(|r| r.request_id.clone()).collect();
            let cur = cx.request().map(|r| r.request_id.clone());
            drop(cx);
            if let Some(next) = moved(&ids, cur.as_ref(), d) {
                st.row = ids.iter().position(|x| *x == next).unwrap_or(0);
                st.request = Some(next);
            }
            None
        }
        "y" | "a" | "n" | "N" => decide(st, live, key),
        "e" => {
            let id = Ctx::new(live, st).request()?.request_id.clone();
            if !st.expanded.remove(&id) {
                st.expanded.insert(id);
            }
            None
        }
        "c" => {
            let (id, text) = Ctx::new(live, st)
                .request()
                .map(|r| (r.request_id.clone(), copy_text(r)))?;
            let n = st.serial();
            st.copied = Some((id, n));
            Some(Action::Copy(text))
        }
        "enter" => Ctx::new(live, st).request().map(|r| Action::Open {
            project: r.project_id,
            node: Some(r.node_id),
        }),
        "u" | "ctrl-r" => undo_key(st, live, key, false),
        "tab" => Some(Action::Close),
        _ => None,
    }
}

fn decide(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let Some(r) = cx.exact() else {
        drop(cx);
        pin(st, live);
        return None;
    };
    let home = live.home.as_deref();
    let (decision, word, said) = match key {
        "y" if !limited(r) && r.allow.takes(Decision::Allow) => (
            Decision::Allow,
            "Allowed once",
            format!("Allowed once: {}", name(r, home)),
        ),
        "a" if !limited(r) && r.allow.takes(Decision::AllowAlways) => (
            Decision::AllowAlways,
            "Allowed always",
            format!(
                "Always allowed {} in {}: {}",
                what(r),
                project_name(&cx, r),
                name(r, home)
            ),
        ),
        "n" => (
            Decision::Deny,
            "Denied",
            format!("Denied: {}", name(r, home)),
        ),
        "N" => {
            drop(cx);
            st.editing = Editing::Why;
            st.text.clear();
            return None;
        }
        _ => return None,
    };
    let row = cx
        .pending()
        .iter()
        .position(|x| x.request_id == r.request_id);
    let held = hold(r, decision, None, word);
    drop(cx);
    leave(st, live, held, said, row);
    None
}

pub(super) fn deny_why(st: &mut MenuState, live: &Live) -> Option<Action> {
    let msg = std::mem::take(&mut st.text).trim().to_string();
    let cx = Ctx::new(live, st);
    let r = cx.exact()?;
    let said = if msg.is_empty() {
        format!("Denied: {}", name(r, live.home.as_deref()))
    } else {
        format!("Denied, told {} \"{msg}\"", agent_name(r.driver))
    };
    let row = cx
        .pending()
        .iter()
        .position(|x| x.request_id == r.request_id);
    let held = hold(
        r,
        Decision::Deny,
        (!msg.is_empty()).then_some(msg),
        "Denied",
    );
    drop(cx);
    leave(st, live, held, said, row);
    None
}

fn leave(st: &mut MenuState, live: &Live, held: Held, said: String, row: Option<usize>) {
    st.say(format!("{said} · u undoes"));
    st.held.push(held);
    st.unheld = None;
    st.row = row.unwrap_or(st.row);
    pin(st, live);
}
