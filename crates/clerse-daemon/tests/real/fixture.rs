//! [`sanitize`] takes personal data out of a capture, [`findings`] says what is left of it. The rules:
//! `dev/fixtures/claude/README.md`. Neither reads `~/.claude`.

use serde_json::{Map, Number, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const PROJECT: &str = "/tmp/clerse-fixture-proj";
/// The CLI's key of [`PROJECT`] under `~/.claude/projects/`.
pub const PROJECT_KEY: &str = "-tmp-clerse-fixture-proj";
pub const SOCKET: &str = "/run/user/1000/cc-socks/0.sock";
const HOME_PLACEHOLDER: &str = "/home/user";
const CREDENTIAL_PREFIXES: &[&str] = &[
    "sk-ant-",
    "sk-proj-",
    "ghp_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
    "ya29.",
];
/// Shortest base64url run that counts as token-looking.
const TOKEN_RUN: usize = 40;
/// The CLI's own names per version, oldest first (origin: the files' headers). A version that is not
/// listed is judged by the newest.
pub const BUILTIN_LISTS: &[(&str, &str)] =
    &[("2.1.339", include_str!("claude-commands-2.1.339.txt"))];
/// Keys ending in `uuid` that hold the CLI's own message and session ids.
const KNOWN_UUID_KEYS: &[&str] = &[
    "uuid",
    "parent_uuid",
    "user_message_uuid",
    "report_message_uuids",
];
/// `resetsAt` placeholders per rate-limit window (unix seconds); any other window gets the first.
const RESETS_AT: &[(&str, i64)] = &[("five_hour", 1_800_000_000), ("seven_day", 1_800_604_800)];
/// The first of [`RESETS_AT`] as the CLI writes it.
const RESETS_SAID: &str = "resets 8am (UTC)";

#[derive(Debug, Default)]
pub struct Personal {
    home: Option<String>,
    user: Option<String>,
    host: Option<String>,
}

impl Personal {
    pub fn of_this_machine() -> Personal {
        let host = ["/proc/sys/kernel/hostname", "/etc/hostname"]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok())
            .map(|h| h.trim().to_owned());
        Personal::new(std::env::var("HOME").ok(), std::env::var("USER").ok(), host)
    }

    pub fn new(home: Option<String>, user: Option<String>, host: Option<String>) -> Personal {
        Personal {
            home: home.filter(|h| !h.is_empty() && h != "/"),
            user: user.filter(|u| !u.is_empty() && u != "user"),
            host: host.filter(|h| !h.is_empty() && h != "localhost"),
        }
    }
}

#[derive(Debug)]
pub struct BuiltinList {
    pub version: &'static str,
    pub commands: HashSet<&'static str>,
    pub agents: HashSet<&'static str>,
}

impl BuiltinList {
    fn parse(version: &'static str, text: &'static str) -> BuiltinList {
        let mut list = BuiltinList {
            version,
            commands: HashSet::new(),
            agents: HashSet::new(),
        };
        let mut section = "";
        for line in text.lines().map(str::trim) {
            match line {
                "" => {}
                _ if line.starts_with('#') => {}
                "[commands]" | "[agents]" => section = line,
                name if section == "[commands]" => {
                    list.commands.insert(name);
                }
                name if section == "[agents]" => {
                    list.agents.insert(name);
                }
                other => panic!("{version} built-in list: {other:?} outside a section"),
            }
        }
        list
    }
}

pub fn builtin_lists() -> Vec<BuiltinList> {
    BUILTIN_LISTS
        .iter()
        .map(|(v, text)| BuiltinList::parse(v, text))
        .collect()
}

fn builtin_list(version: Option<&str>) -> BuiltinList {
    let (v, text) = BUILTIN_LISTS
        .iter()
        .find(|(v, _)| Some(*v) == version)
        .or(BUILTIN_LISTS.last())
        .expect("at least one built-in list");
    BuiltinList::parse(v, text)
}

/// `project`: the folder the capture ran `claude` in.
pub fn sanitize(text: &str, me: &Personal, project: Option<&Path>) -> String {
    let fixer = PathFixer::new(me, project);
    let names = Names::of(text);
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (body, end) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        match parse_exact(body) {
            Some(original) => {
                let mut v = original.clone();
                if !sanitize_line(&mut v, &names, &fixer) {
                    continue;
                }
                if v == original {
                    out.push_str(body);
                } else {
                    write_sorted(&v, &mut out);
                }
            }
            None => out.push_str(body),
        }
        out.push_str(end);
    }
    out
}

fn kind(v: &Value) -> (&str, &str) {
    (
        v["type"].as_str().unwrap_or(""),
        v["subtype"].as_str().unwrap_or(""),
    )
}

fn is_hook(v: &Value) -> bool {
    let (ty, subtype) = kind(v);
    ty == "system" && subtype.starts_with("hook_")
}

/// Lines whose config-echo keys are the CLI's config, not the model's words.
fn has_config(v: &Value) -> bool {
    matches!(kind(v).0, "system" | "control_response")
}

/// `false`: drop the line.
fn sanitize_line(v: &mut Value, names: &Names, fixer: &PathFixer) -> bool {
    if !line_rules(v, names) {
        return false;
    }
    fix_strings(v, fixer);
    true
}

/// All rules but those on paths and credentials. `false`: drop the line.
fn line_rules(v: &mut Value, names: &Names) -> bool {
    if is_hook(v) {
        return false;
    }
    if has_config(v) {
        config_rules(v, names);
    }
    match kind(v).0 {
        "rate_limit_event" => placeholder_rate_limit(&mut v["rate_limit_info"]),
        "assistant" | "result" if v["api_error"] == "usage_limit_reached" => reached_limit(v),
        "control_response" => {
            if let Some(answer) = v.pointer_mut("/response/response") {
                context_sizes(answer);
            }
        }
        "user" => {
            if let Some(n) = v.pointer_mut("/tool_use_result/total_deferred_tools")
                && n.is_number()
            {
                *n = 0.into();
            }
        }
        _ => {}
    }
    true
}

/// Path replacements, longest first.
struct PathFixer {
    literal: Vec<(String, String)>,
}

impl PathFixer {
    fn new(me: &Personal, project: Option<&Path>) -> PathFixer {
        let mut literal = Vec::new();
        if let Some(p) = project.and_then(Path::to_str).filter(|p| !p.is_empty()) {
            literal.push((p.to_owned(), PROJECT.to_owned()));
            literal.push((project_key(p), PROJECT_KEY.to_owned()));
        }
        if let Some(h) = &me.home {
            literal.push((h.clone(), HOME_PLACEHOLDER.to_owned()));
        }
        if let Some(u) = &me.user {
            // The rest of a path that came in pieces (`input_json_delta`), cut after `/home`.
            literal.push((format!("/{u}/"), "/user/".to_owned()));
        }
        literal.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
        PathFixer { literal }
    }

    fn fix(&self, s: &str) -> Option<String> {
        let mut out = s.to_owned();
        for (from, to) in &self.literal {
            if out.contains(from.as_str()) {
                out = out.replace(from.as_str(), to);
            }
        }
        out = replace_other_homes(&out);
        (out != s).then_some(out)
    }
}

/// The CLI's `~/.claude/projects/<key>` for a project path.
fn project_key(path: &str) -> String {
    path.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

fn replace_other_homes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("/home/") {
        let after = &rest[i + "/home/".len()..];
        let name_len = after.find(|c| !is_name_char(c)).unwrap_or(after.len());
        out.push_str(&rest[..i]);
        out.push_str(if name_len == 0 {
            "/home/"
        } else {
            HOME_PLACEHOLDER
        });
        rest = &after[name_len..];
    }
    out.push_str(rest);
    out
}

fn other_homes(s: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find("/home/") {
        let after = &rest[i + "/home/".len()..];
        let name_len = after.find(|c| !is_name_char(c)).unwrap_or(after.len());
        let name = &after[..name_len];
        if !name.is_empty() && name != "user" {
            found.push(&rest[i..i + "/home/".len() + name_len]);
        }
        rest = &after[name_len..];
    }
    found
}

fn is_mcp(name: &str) -> bool {
    name.starts_with("mcp__")
}

/// The name of a list entry: a string, or an object's `name` (an agent row: `agentType`).
fn entry_name(v: &Value) -> Option<&str> {
    v.as_str()
        .or_else(|| v["name"].as_str())
        .or_else(|| v["agentType"].as_str())
}

struct Names {
    list: BuiltinList,
}

impl Names {
    fn of(text: &str) -> Names {
        let version = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| kind(v) == ("system", "init"))
            .and_then(|v| v["claude_code_version"].as_str().map(str::to_owned));
        Names {
            list: builtin_list(version.as_deref()),
        }
    }
}

fn fix_strings(v: &mut Value, fixer: &PathFixer) {
    match v {
        Value::String(s) => {
            if let Some(fixed) = fixer.fix(s) {
                *s = fixed;
            }
        }
        Value::Array(items) => {
            for item in items {
                fix_strings(item, fixer);
            }
        }
        Value::Object(obj) => {
            obj.remove("credential_expires_at");
            if let Some(x) = obj.get_mut("messaging_socket_path")
                && x.is_string()
            {
                *x = Value::String(SOCKET.to_owned());
            }
            let fields = std::mem::take(obj);
            for (k, mut x) in fields {
                fix_strings(&mut x, fixer);
                obj.insert(fixer.fix(&k).unwrap_or(k), x);
            }
        }
        _ => {}
    }
}

fn config_rules(v: &mut Value, names: &Names) {
    match v {
        Value::Array(items) => {
            for item in items {
                config_rules(item, names);
            }
        }
        Value::Object(obj) => {
            sanitize_config(obj, names);
            for x in obj.values_mut() {
                config_rules(x, names);
            }
        }
        _ => {}
    }
}

fn sanitize_config(obj: &mut Map<String, Value>, names: &Names) {
    let list = &names.list;
    for (key, value) in obj.iter_mut() {
        let Value::Array(items) = value else {
            continue;
        };
        items.retain(|x| !entry_name(x).is_some_and(is_mcp));
        match key.as_str() {
            "mcp_servers" | "mcpTools" | "mcpInstructions" => items.clear(),
            "slash_commands" | "terminal_slash_commands" | "skills" => {
                items.retain(|x| entry_name(x).is_none_or(|n| list.commands.contains(n)));
            }
            "agents" => items.retain(|x| entry_name(x).is_none_or(|n| list.agents.contains(n))),
            "commands" => items.retain(|x| {
                !x.is_object()
                    || (x["builtin"] == true
                        && entry_name(x).is_some_and(|n| list.commands.contains(n)))
            }),
            "skillFrontmatter" => items.retain(|x| !x.is_object() || x["source"] == "built-in"),
            "plugins" => items.retain(|x| !x.is_object() || x["path"] == "builtin"),
            "memoryFiles" => items.retain(|x| x["type"] == "Project"),
            _ => {}
        }
    }
}

/// After [`config_rules`]: a category carries the tokens of what those have kept.
fn context_sizes(answer: &mut Value) {
    let Some(obj) = answer.as_object_mut() else {
        return;
    };
    if !obj.contains_key("categories") {
        return;
    }
    let tokens = |list: Option<&Value>| -> Option<(i64, i64)> {
        let items = list?.as_array()?;
        let sum = items.iter().filter_map(|x| x["tokens"].as_i64()).sum();
        Some((items.len() as i64, sum))
    };
    let agents = tokens(obj.get("agents")).map(|(_, t)| t);
    let memory = tokens(obj.get("memoryFiles")).map(|(_, t)| t);
    let skills = tokens(obj.get("skills").and_then(|s| s.get("skillFrontmatter")));
    if let (Some(s), Some((count, sum))) =
        (obj.get_mut("skills").and_then(Value::as_object_mut), skills)
    {
        for (k, n) in [
            ("totalSkills", count),
            ("includedSkills", count),
            ("tokens", sum),
        ] {
            if let Some(x) = s.get_mut(k) {
                *x = n.into();
            }
        }
    }
    let mut changed: HashMap<String, i64> = HashMap::new();
    for c in obj
        .get_mut("categories")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        let id = c.get("id").and_then(Value::as_str).unwrap_or("");
        let now = match id {
            _ if id.starts_with("mcp_") => Some(0),
            "custom_agents" => agents,
            "memory_files" => memory,
            "skills" => skills.map(|(_, t)| t),
            _ => None,
        };
        if let Some(n) = now {
            c.insert("tokens".into(), n.into());
            if let Some(name) = c.get("name").and_then(Value::as_str) {
                changed.insert(name.to_owned(), n);
            }
        }
    }
    for square in obj
        .get_mut("gridRows")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_array_mut)
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        let name = square.get("categoryName").and_then(Value::as_str);
        if let Some(&n) = name.and_then(|n| changed.get(n)) {
            square.insert("tokens".into(), n.into());
        }
    }
    for a in obj
        .get_mut("messageBreakdown")
        .and_then(|m| m.get_mut("attachmentsByType"))
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        let name = a.get("name").and_then(Value::as_str).unwrap_or("");
        if (name.starts_with("mcp_") || name.starts_with("hook_")) && a.contains_key("tokens") {
            a.insert("tokens".into(), 0.into());
        }
    }
}

/// Its text names the time zone of the machine and what else the account can spend: "You've hit your 5-hour
/// limit · resets 3pm (Area/City) · …".
fn reached_limit(v: &mut Value) {
    if let Some(info) = v.pointer_mut("/api_error_params/rate_limit_info") {
        placeholder_rate_limit(info);
    }
    for at in ["/result", "/message/content/0/text"] {
        if let Some(Value::String(text)) = v.pointer_mut(at) {
            let mut parts = text.split(" \u{b7} ");
            let what = parts.next().unwrap_or_default();
            *text = match parts.any(|p| p.starts_with("resets ")) {
                true => format!("{what} \u{b7} {RESETS_SAID}"),
                false => what.to_owned(),
            };
        }
    }
}

fn placeholder_rate_limit(info: &mut Value) {
    let Some(obj) = info.as_object_mut() else {
        return;
    };
    let window = obj
        .get("rateLimitType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    placeholder_window(obj, &window);
}

fn placeholder_window(obj: &mut Map<String, Value>, window: &str) {
    let status = obj
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    for (key, v) in obj.iter_mut() {
        *v = match (key.as_str(), &mut *v) {
            ("status" | "rateLimitType", _) => continue,
            ("unifiedWindows", Value::Object(windows)) => {
                for (name, w) in windows.iter_mut() {
                    if let Some(w) = w.as_object_mut() {
                        placeholder_window(w, name);
                    }
                }
                continue;
            }
            ("utilization", _) => json!(match status.as_str() {
                "allowed_warning" => 0.95,
                "rejected" => 1.0,
                _ => 0.5,
            }),
            ("resetsAt", _) => {
                let at = RESETS_AT.iter().find(|(w, _)| *w == window);
                json!(at.unwrap_or(&RESETS_AT[0]).1)
            }
            ("surpassedThreshold", _) => json!(0.9),
            ("overageStatus", _) => json!("rejected"),
            (_, Value::Object(inner)) => {
                placeholder_window(inner, window);
                continue;
            }
            (_, Value::Number(_)) => json!(0),
            (_, Value::String(_)) => json!("redacted"),
            (_, Value::Bool(_)) => json!(false),
            _ => continue,
        };
    }
}

/// Every float correctly rounded. serde_json's default parser can be one ULP off (`attach.ndjson`), and its
/// `float_roundtrip` feature would be on for the whole workspace build.
fn parse_exact(line: &str) -> Option<Value> {
    let mut p = Parser { src: line, at: 0 };
    let v = p.value()?;
    p.skip_ws();
    (p.at == line.len()).then_some(v)
}

struct Parser<'a> {
    src: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.at).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, b: u8) -> bool {
        self.skip_ws();
        let next = self.peek() == Some(b);
        if next {
            self.at += 1;
        }
        next
    }

    fn value(&mut self) -> Option<Value> {
        self.skip_ws();
        match self.peek()? {
            b'{' => {
                self.at += 1;
                let mut obj = Map::new();
                if self.eat(b'}') {
                    return Some(Value::Object(obj));
                }
                loop {
                    self.skip_ws();
                    let key = self.string()?;
                    if !self.eat(b':') {
                        return None;
                    }
                    obj.insert(key, self.value()?);
                    if !self.eat(b',') {
                        return self.eat(b'}').then_some(Value::Object(obj));
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                if self.eat(b']') {
                    return Some(Value::Array(items));
                }
                loop {
                    items.push(self.value()?);
                    if !self.eat(b',') {
                        return self.eat(b']').then_some(Value::Array(items));
                    }
                }
            }
            b'"' => self.string().map(Value::String),
            b't' => self.word("true", Value::Bool(true)),
            b'f' => self.word("false", Value::Bool(false)),
            b'n' => self.word("null", Value::Null),
            _ => self.number(),
        }
    }

    fn word(&mut self, w: &str, v: Value) -> Option<Value> {
        self.src[self.at..].starts_with(w).then(|| {
            self.at += w.len();
            v
        })
    }

    fn string(&mut self) -> Option<String> {
        let start = self.at;
        if self.peek()? != b'"' {
            return None;
        }
        self.at += 1;
        loop {
            match self.peek()? {
                b'\\' => self.at += 2,
                b'"' => break,
                _ => self.at += 1,
            }
        }
        self.at += 1;
        serde_json::from_str(self.src.get(start..self.at)?).ok()
    }

    fn number(&mut self) -> Option<Value> {
        let start = self.at;
        while matches!(
            self.peek(),
            Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
        ) {
            self.at += 1;
        }
        let text = &self.src[start..self.at];
        if !text.contains(['.', 'e', 'E']) {
            if let Ok(n) = text.parse::<i64>() {
                return Some(n.into());
            }
            if let Ok(n) = text.parse::<u64>() {
                return Some(n.into());
            }
        }
        Number::from_f64(text.parse().ok()?).map(Value::Number)
    }
}

/// Keys sorted: serde_json's `preserve_order` too is on or off for the whole build.
fn write_sorted(v: &Value, out: &mut String) {
    match v {
        Value::Object(obj) => {
            let mut keys: Vec<&String> = obj.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                write_sorted(&obj[k], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_sorted(x, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

pub fn findings(text: &str, me: &Personal) -> Vec<String> {
    let names = Names::of(text);
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let mut found = Vec::new();
        match serde_json::from_str::<Value>(line) {
            Ok(v) => scan_line(&v, &names, me, &mut found),
            Err(_) => scan_text(line, false, me, &mut found),
        }
        out.extend(found.into_iter().map(|f| format!("line {}: {f}", i + 1)));
    }
    out
}

fn scan_line(v: &Value, names: &Names, me: &Personal, out: &mut Vec<String>) {
    let config = has_config(v);
    scan_value(v, None, None, config, names, me, out);
    if is_hook(v) {
        out.push("a hook line: it names the user's hooks".into());
    }
    let mut after_config = v.clone();
    if config {
        config_rules(&mut after_config, names);
    }
    let mut clean = after_config.clone();
    line_rules(&mut clean, names);
    let differs = |pointer: &str| after_config.pointer(pointer) != clean.pointer(pointer);
    match kind(v).0 {
        "rate_limit_event" if differs("/rate_limit_info") => {
            out.push("`rate_limit_event` holds the account's values".into());
        }
        "assistant" | "result" if after_config != clean => {
            out.push("a reached limit names the account's time zone and credits".into());
        }
        "control_response" if differs("/response/response") => {
            out.push("context sizes count the user's config".into());
        }
        "user" if differs("/tool_use_result/total_deferred_tools") => {
            out.push("`total_deferred_tools` counts the user's tools".into());
        }
        _ => {}
    }
}

fn scan_value(
    v: &Value,
    key: Option<&str>,
    parent_type: Option<&str>,
    config: bool,
    names: &Names,
    me: &Personal,
    out: &mut Vec<String>,
) {
    match v {
        Value::String(s) => scan_text(s, is_blob(key, parent_type), me, out),
        Value::Array(items) => {
            for item in items {
                scan_value(item, key, parent_type, config, names, me, out);
            }
        }
        Value::Object(obj) => {
            if config {
                scan_config(obj, names, out);
            }
            let ty = obj.get("type").and_then(Value::as_str);
            for (k, x) in obj {
                scan_text(k, false, me, out);
                if account_key(k) {
                    out.push(format!("a key that may name the account: `{k}`"));
                }
                scan_value(x, Some(k), ty, config, names, me, out);
            }
        }
        _ => {}
    }
}

fn account_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    let named = ["organization", "account", "email"]
        .iter()
        .any(|w| k.contains(w));
    let uuid = (k.ends_with("uuid") || k.ends_with("uuids")) && !KNOWN_UUID_KEYS.contains(&key);
    named || k == "org_id" || k == "orgid" || uuid
}

/// Random by design: not scanned for tokens or names.
fn is_blob(key: Option<&str>, parent_type: Option<&str>) -> bool {
    matches!(
        (key, parent_type),
        (Some("signature"), Some("thinking" | "signature_delta"))
            | (Some("data"), Some("base64" | "redacted_thinking"))
            | (Some("base64"), _)
    )
}

fn scan_config(obj: &Map<String, Value>, names: &Names, out: &mut Vec<String>) {
    let mut clean = obj.clone();
    sanitize_config(&mut clean, names);
    for (key, value) in obj {
        let kept = clean.get(key);
        if kept == Some(value) {
            continue;
        }
        let dropped: Vec<String> = match (value, kept) {
            (Value::Array(all), Some(Value::Array(kept))) => all
                .iter()
                .filter(|x| !kept.contains(x))
                .map(|x| entry_name(x).map_or_else(|| x.to_string(), str::to_owned))
                .collect(),
            _ => vec![value.to_string()],
        };
        out.push(format!(
            "`{key}` echoes the user's config: {}",
            dropped.join(", ")
        ));
    }
}

fn scan_text(s: &str, blob: bool, me: &Personal, out: &mut Vec<String>) {
    if let Some(h) = &me.home
        && s.contains(h.as_str())
    {
        out.push(format!("the home dir {h}: {}", excerpt(s, h)));
    }
    for home in other_homes(s) {
        out.push(format!("a home dir {home}: {}", excerpt(s, home)));
    }
    if s.contains("mcp__") {
        out.push(format!("an MCP name: {}", excerpt(s, "mcp__")));
    }
    if let Some(email) = email(s) {
        out.push(format!("an email address: {email}"));
    }
    if blob {
        return;
    }
    for (what, word) in [("user name", &me.user), ("host name", &me.host)] {
        if let Some(w) = word
            && let Some(at) = word_at(s, w)
        {
            out.push(format!(
                "the {what} {w}: {}",
                excerpt(s, &s[at..at + w.len()])
            ));
        }
    }
    if let Some(t) = token_like(s) {
        out.push(format!("a token-looking string: {}", excerpt(s, t)));
    }
}

fn word_at(s: &str, word: &str) -> Option<usize> {
    let hay = s.to_ascii_lowercase();
    let word = word.to_ascii_lowercase();
    let bytes = hay.as_bytes();
    let mut from = 0;
    while let Some(i) = hay[from..].find(&word) {
        let at = from + i;
        let end = at + word.len();
        let free = |j: Option<&u8>| !j.is_some_and(u8::is_ascii_alphanumeric);
        if free(at.checked_sub(1).and_then(|j| bytes.get(j))) && free(bytes.get(end)) {
            return Some(at);
        }
        from = at + 1;
        while !hay.is_char_boundary(from) {
            from += 1;
        }
    }
    None
}

fn email(s: &str) -> Option<&str> {
    let local_char = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let domain_char = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    for (at, _) in s.match_indices('@') {
        let start = s[..at]
            .char_indices()
            .rev()
            .take_while(|(_, c)| local_char(*c))
            .last()
            .map(|(i, _)| i);
        let end = s[at + 1..]
            .find(|c| !domain_char(c))
            .map_or(s.len(), |i| at + 1 + i);
        let domain = s[at + 1..end].trim_end_matches(['.', '-']);
        let tld = domain.rsplit('.').next().unwrap_or("");
        let dotted = domain.contains('.') && tld.len() >= 2;
        if let Some(start) = start
            && dotted
            && tld.chars().all(|c| c.is_ascii_alphabetic())
        {
            return Some(&s[start..at + 1 + domain.len()]);
        }
    }
    None
}

fn token_like(s: &str) -> Option<&str> {
    if let Some(p) = CREDENTIAL_PREFIXES.iter().find(|p| s.contains(**p)) {
        return Some(p);
    }
    if let Some(i) = s.to_ascii_lowercase().find("oauth") {
        return Some(&s[i..i + "oauth".len()]);
    }
    let run_char = |c: char| c.is_ascii_alphanumeric() || "_+=-".contains(c);
    s.split(|c| !run_char(c))
        .filter(|run| run.len() >= TOKEN_RUN)
        .find(|run| {
            let has = |f: fn(&char) -> bool| run.chars().any(|c| f(&c));
            let mixed = has(char::is_ascii_uppercase)
                && has(char::is_ascii_lowercase)
                && has(char::is_ascii_digit);
            let hex = run.chars().all(|c| c.is_ascii_hexdigit()) && has(char::is_ascii_digit);
            mixed || hex
        })
}

fn excerpt(s: &str, needle: &str) -> String {
    let at = s.find(needle).unwrap_or(0);
    let mut start = at.saturating_sub(20);
    while !s.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (at + needle.len() + 20).min(s.len());
    while !s.is_char_boundary(end) {
        end += 1;
    }
    format!("…{}…", &s[start..end])
}

#[cfg(test)]
mod tests;
