//! Fixture hygiene (CLAUDE.md: fixtures are recorded, never hand-edited; no personal data or
//! credentials in the repo). [`sanitize`] is what every capture goes through before it is written
//! to `dev/fixtures/claude/` (`record.rs`); [`findings`] is the scan the free tier runs over every
//! committed fixture (`main.rs` `committed_fixtures_hold_no_personal_data`), which also checks
//! that each one is a fixed point of [`sanitize`]. Neither reads `~/.claude`: the names a fixture
//! may keep come from the committed built-in lists ([`BUILTIN_LISTS`]).
//!
//! Sanitizer rules, per JSON line. A line it does not change is kept byte for byte, so it is
//! idempotent. A line it rewrites is printed with sorted keys and every number exactly as the CLI
//! wrote it ([`parse_exact`]), whatever serde_json features the build has.
//! - Paths, in every string and key: the recording's project dir → [`PROJECT`], and its
//!   `~/.claude/projects` key → [`PROJECT_KEY`]; `$HOME` → `/home/user`; any other
//!   `/home/<name>` → `/home/user`; `/$USER/` → `/user/` (a path cut in pieces).
//! - Hook lines (`system` subtypes `hook_*`) are dropped: they name the user's hooks and carry
//!   what those print.
//! - Config echo, in `system` and `control_response` lines only (`init`, `commands_changed`, the
//!   CLI's answer to the daemon's `get_context_usage`): every list loses its MCP entries (an
//!   `mcp__` string, or an object so named); `mcp_servers`, `mcpTools` and `mcpInstructions` are
//!   emptied. `slash_commands`, `terminal_slash_commands` and `skills` keep only the names in the
//!   capture's built-in list (its CLI version's entry in [`BUILTIN_LISTS`], else the newest);
//!   `agents` keeps the list's agents; `commands` (`commands_changed`) keeps its `builtin: true`
//!   entries that the list names; `skillFrontmatter` its `source: "built-in"` entries;
//!   `plugins` its `path: "builtin"` ones; `memoryFiles` its `type: "Project"` ones.
//! - Context sizes (the `get_context_usage` answer, see [`context_sizes`]): a category for
//!   something dropped carries only what was kept; `messageBreakdown.attachmentsByType` entries
//!   named `mcp_*` or `hook_*` get 0 tokens. Left alone: the aggregates (`totalTokens`,
//!   `percentage`, `apiUsage`), `slashCommands` counts and the other attachment sizes (sizes of a
//!   mix of the CLI's and the user's config, no names).
//! - `tool_use_result.total_deferred_tools` (a ToolSearch result) is 0: it counts the user's MCP
//!   tools.
//! - `rate_limit_event`: the shape stays, the account's values go ([`placeholder_rate_limit`]).
//! - `credential_expires_at` is dropped wherever it appears; `messaging_socket_path` is
//!   normalised to [`SOCKET`].
//!
//! Scan rules ([`findings`]): any of these is a finding.
//! - In a string or key: `$HOME` (unless empty or `/`), `$USER` or the host name as a word, any
//!   case (unless empty, `user` or `localhost`), or `/home/<name>` other than `/home/user`.
//! - An `mcp__` name anywhere; a line the rules above would still change (a config-echo key, a
//!   hook line, rate-limit values, context sizes, `total_deferred_tools`).
//! - A key that may name the account ([`account_key`]): one containing `organization`,
//!   `account` or `email`, `org_id`, or one ending in `uuid`/`uuids` other than
//!   [`KNOWN_UUID_KEYS`].
//! - An email address.
//! - A token-looking string: a known credential prefix ([`CREDENTIAL_PREFIXES`]), the o-auth
//!   word in any case, or a run of 40+ base64url characters (`A-Z a-z 0-9 _ + = -`) that mixes
//!   upper case, lower case and digits, or is all hex with a digit. Ids stay under that (`msg_…`
//!   28, `toolu_…` 30, a uuid 36 with dashes). Not scanned for tokens or the user name: content
//!   blobs that are random by design, a thinking block's `signature` (and `signature_delta`),
//!   the `data` of a base64 image source or a `redacted_thinking` block, and any field named
//!   `base64` (a Read image's `tool_use_result.file.base64`).

use serde_json::{Map, Number, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Where every capture's project dir points in a fixture (the earlier fixtures use it too).
pub const PROJECT: &str = "/tmp/clerse-fixture-proj";
/// [`PROJECT`]'s key under `~/.claude/projects/` (the CLI's rule: every character that is not
/// ASCII alphanumeric becomes `-`).
pub const PROJECT_KEY: &str = "-tmp-clerse-fixture-proj";
/// `messaging_socket_path` in a fixture (the earlier fixtures' value).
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
/// The CLI's own names per version, oldest first (format and origin: the files' headers). A
/// capture of a version not listed is judged by the newest list; `main.rs`
/// `the_builtin_lists_are_the_recorded_marks` fails until a recorded version has its own list.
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

/// What is personal on the machine that records or checks a fixture.
#[derive(Debug, Default)]
pub struct Personal {
    home: Option<String>,
    user: Option<String>,
    host: Option<String>,
}

impl Personal {
    /// `$HOME`, `$USER` and the host name (`/proc/sys/kernel/hostname`, else `/etc/hostname`).
    pub fn of_this_machine() -> Personal {
        let host = ["/proc/sys/kernel/hostname", "/etc/hostname"]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok())
            .map(|h| h.trim().to_owned());
        Personal::new(std::env::var("HOME").ok(), std::env::var("USER").ok(), host)
    }

    /// Empty or meaningless values (`$HOME` `/`, `$USER` `user`: the placeholder itself, host
    /// `localhost`) are ignored.
    pub fn new(home: Option<String>, user: Option<String>, host: Option<String>) -> Personal {
        Personal {
            home: home.filter(|h| !h.is_empty() && h != "/"),
            user: user.filter(|u| !u.is_empty() && u != "user"),
            host: host.filter(|h| !h.is_empty() && h != "localhost"),
        }
    }
}

/// One CLI version's own names ([`BUILTIN_LISTS`]).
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

/// Every committed built-in list.
pub fn builtin_lists() -> Vec<BuiltinList> {
    BUILTIN_LISTS
        .iter()
        .map(|(v, text)| BuiltinList::parse(v, text))
        .collect()
}

/// The list for `version`, else the newest.
fn builtin_list(version: Option<&str>) -> BuiltinList {
    let (v, text) = BUILTIN_LISTS
        .iter()
        .find(|(v, _)| Some(*v) == version)
        .or(BUILTIN_LISTS.last())
        .expect("at least one built-in list");
    BuiltinList::parse(v, text)
}

/// The capture `text` with the rules in the module doc applied. `project`: the dir the capture
/// ran `claude` in, if any.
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
            // Not JSON (a blank line, a cut-off tail): kept, and still scanned as text.
            None => out.push_str(body),
        }
        out.push_str(end);
    }
    out
}

/// A line's `type` and `subtype` (empty when absent).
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

/// The rules of the module doc on one line; `false`: drop the line.
fn sanitize_line(v: &mut Value, names: &Names, fixer: &PathFixer) -> bool {
    if !line_rules(v, names) {
        return false;
    }
    fix_strings(v, fixer);
    true
}

/// The rules that depend on the line's kind (all but paths and credentials); `false`: a line to
/// drop.
fn line_rules(v: &mut Value, names: &Names) -> bool {
    if is_hook(v) {
        return false;
    }
    if has_config(v) {
        config_rules(v, names);
    }
    match kind(v).0 {
        "rate_limit_event" => placeholder_rate_limit(&mut v["rate_limit_info"]),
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

/// Characters of a `/home/<name>` segment.
fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// Every `/home/<name>` other than `/home/user` → `/home/user`.
fn replace_other_homes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("/home/") {
        let after = &rest[i + "/home/".len()..];
        let name_len = after.find(|c| !is_name_char(c)).unwrap_or(after.len());
        out.push_str(&rest[..i]);
        // `/home/` alone stays as it was.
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

/// The `/home/<name>` segments in `s` that are not `/home/user`.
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

/// The built-in names one capture is judged by: its CLI version's list.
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

/// Credentials, the socket path and home/project paths, in every string and key.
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

/// The config-echo rules on every object in `v`.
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

/// The config-echo rules (module doc) on the lists directly in `obj`.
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

/// The `get_context_usage` answer's sizes for what the config rules dropped: an `mcp_*`
/// category is 0; `custom_agents`, `memory_files` and `skills` carry the tokens of the kept
/// `agents`, `memoryFiles` and `skillFrontmatter` entries (and `skills.totalSkills` /
/// `includedSkills` their count); a `gridRows` square carries its category's tokens;
/// `messageBreakdown.attachmentsByType` entries named `mcp_*` or `hook_*` are 0. Run after
/// [`config_rules`]. Anything without `categories` is left alone.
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
    // Category name → its tokens now, for the grid.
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

/// A `rate_limit_event`'s `rate_limit_info` with its shape kept (every key, `status` and
/// `rateLimitType` as recorded) and the account's values replaced: `utilization` 0.5 (0.95 when
/// its `status` is `allowed_warning`, 1.0 when `rejected`), `resetsAt` per window
/// ([`RESETS_AT`]), `surpassedThreshold` 0.9, `overageStatus` `rejected`, and any other value 0,
/// `redacted` or `false` by type (`overageDisabledReason`, `isUsingOverage`, `overageEnabled`).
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

/// `line` as JSON, every float read correctly rounded (std's `str::parse`), so a rewritten line
/// prints the CLI's own digits. serde_json's default float parser can be one ULP off
/// (`attach.ndjson`: 0.0021376200000000002 read as 0.00213762); its `float_roundtrip` feature
/// would fix that, but features are unified across a workspace build, so it would change how the
/// daemon parses `total_cost_usd` in every test. Strings go through serde_json. `None` if `line`
/// is not one JSON value.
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

    /// Skips white space, then consumes `b` if it is next.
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

    /// A string token, unescaped by serde_json (its end is the first `"` not after a `\`).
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

/// `v` as compact JSON with every object's keys sorted, so a rewritten line does not depend on
/// serde_json's `preserve_order` (also unified across a workspace build).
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

/// Every rule in the module doc that `text` breaks, one line each (`line N: …`).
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

/// The scan of one JSON line: its strings and keys, then each rule of [`line_rules`] that would
/// still change it.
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

/// A key that may hold the account's identity (module doc).
fn account_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    let named = ["organization", "account", "email"]
        .iter()
        .any(|w| k.contains(w));
    let uuid = (k.ends_with("uuid") || k.ends_with("uuids")) && !KNOWN_UUID_KEYS.contains(&key);
    named || k == "org_id" || k == "orgid" || uuid
}

/// Content that is random by design (module doc): not scanned for tokens or the user name.
fn is_blob(key: Option<&str>, parent_type: Option<&str>) -> bool {
    matches!(
        (key, parent_type),
        (Some("signature"), Some("thinking" | "signature_delta"))
            | (Some("data"), Some("base64" | "redacted_thinking"))
            | (Some("base64"), _)
    )
}

/// A finding per config-echo key in `obj` that [`sanitize_config`] would change.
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

/// Byte offset of `word` in `s` (ASCII case-insensitive) with no ASCII letter or digit on
/// either side.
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

/// The first email-looking `local@domain.tld` in `s`.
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

/// The first token-looking part of `s` (module doc).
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

/// Up to 40 characters around `needle` in `s`, for a finding.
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
mod tests {
    use super::*;

    fn me() -> Personal {
        Personal::new(
            Some("/home/alice".into()),
            Some("alice".into()),
            Some("devbox-7".into()),
        )
    }

    fn line(v: Value) -> String {
        format!("{v}\n")
    }

    fn init(extra: Value) -> Value {
        let mut v = json!({"type": "system", "subtype": "init", "session_id": "s"});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    }

    fn sanitized(v: Value, project: Option<&str>) -> Value {
        let out = sanitize(&line(v), &me(), project.map(Path::new));
        serde_json::from_str(out.trim_end()).unwrap()
    }

    // ---------- built-in lists ----------

    #[test]
    fn the_builtin_lists_hold_plain_names() {
        let lists = builtin_lists();
        assert!(!lists.is_empty());
        for l in &lists {
            assert!(l.commands.contains("clear") && l.agents.contains("Explore"));
            for n in l.commands.iter().chain(&l.agents) {
                assert!(!n.contains(':') && !is_mcp(n) && !n.contains(' '), "{n}");
            }
        }
    }

    #[test]
    fn a_version_without_a_list_is_judged_by_the_newest() {
        let newest = BUILTIN_LISTS.last().unwrap().0;
        assert_eq!(builtin_list(Some("2.1.339")).version, "2.1.339");
        assert_eq!(builtin_list(Some("0.0.1")).version, newest);
        assert_eq!(builtin_list(None).version, newest);
    }

    // ---------- sanitize ----------

    #[test]
    fn paths_point_at_the_placeholders() {
        let v = json!({
            "cwd": "/tmp/clerse-real-Ab12Cd/proj",
            "memory": "/home/alice/.claude/projects/-tmp-clerse-real-Ab12Cd-proj/memory/",
            "other": "see /home/bob/x and /home/user/y",
        });
        assert_eq!(
            sanitized(v, Some("/tmp/clerse-real-Ab12Cd/proj")),
            json!({
                "cwd": "/tmp/clerse-fixture-proj",
                "memory": "/home/user/.claude/projects/-tmp-clerse-fixture-proj/memory/",
                "other": "see /home/user/x and /home/user/y",
            })
        );
    }

    #[test]
    fn a_path_cut_after_home_is_sanitized() {
        let v = json!({"delta": {"type": "input_json_delta", "partial_json": "/alice/Dev"}});
        let clean = json!({"delta": {"type": "input_json_delta", "partial_json": "/user/Dev"}});
        assert_eq!(sanitized(v, None), clean);
    }

    #[test]
    fn keys_are_sanitized_too() {
        let v = json!({"/home/alice/a": 1});
        assert_eq!(sanitized(v, None), json!({"/home/user/a": 1}));
    }

    #[test]
    fn a_home_dir_outside_home_is_replaced_literally() {
        let me = Personal::new(Some("/var/home/al".into()), None, None);
        let out = sanitize(&line(json!({"p": "/var/home/al/x"})), &me, None);
        assert_eq!(out, line(json!({"p": "/home/user/x"})));
    }

    #[test]
    fn init_keeps_only_the_builtin_names() {
        let v = init(json!({
            "tools": ["Read", "mcp__claude_ai_Gmail__search", "Task"],
            "mcp_servers": [{"name": "claude-mem", "status": "connected"}],
            "slash_commands": ["clear", "caveman:caveman", "my-skill", "compact", "mcp__x__prompt"],
            "terminal_slash_commands": ["doctor", "plug:thing"],
            "skills": ["dataviz", "my-skill", "figma:figma-use"],
            "agents": ["Explore", "caveman:cavecrew-builder", {"name": "my-agent"}],
            "plugins": [
                {"name": "cc-plugin-privacy", "path": "builtin"},
                {"name": "caveman", "path": "/home/alice/.claude/plugins/caveman"},
            ],
        }));
        assert_eq!(
            sanitized(v, None),
            init(json!({
                "tools": ["Read", "Task"],
                "mcp_servers": [],
                "slash_commands": ["clear", "compact"],
                "terminal_slash_commands": ["doctor"],
                "skills": ["dataviz"],
                "agents": ["Explore"],
                "plugins": [{"name": "cc-plugin-privacy", "path": "builtin"}],
            }))
        );
    }

    #[test]
    fn commands_changed_keeps_builtin_entries_the_list_names() {
        // Recorded on 2.1.339: synced claude.ai skills (`docs`) have no `:` and no `builtin`.
        let v = json!({"type": "system", "subtype": "commands_changed", "commands": [
            {"name": "clear", "aliases": ["reset", "new"], "builtin": true},
            {"name": "not-in-any-list", "builtin": true},
            {"name": "p:x", "aliases": ["x"]},
            {"name": "docs", "aliases": ["anthropic-skills:docs"]},
            {"name": "mcp__claude_ai_GitHub__fix"},
        ]});
        assert_eq!(
            sanitized(v, None)["commands"],
            json!([{"name": "clear", "aliases": ["reset", "new"], "builtin": true}])
        );
    }

    #[test]
    fn config_rules_touch_only_system_and_control_response_lines() {
        // The model's own words may hold a `skills` or `agents` list.
        let v = json!({"type": "assistant", "skills": ["my-skill"], "agents": ["x"]});
        assert_eq!(sanitized(v.clone(), None), v);
        let v = json!({"type": "tool_use", "input": {"commands": ["ls", "pwd"]}});
        assert_eq!(sanitized(v.clone(), None), v);
    }

    #[test]
    fn the_context_answer_keeps_only_the_clis_and_the_projects_entries() {
        // The shape of the CLI's `get_context_usage` answer (context_usage.json).
        let v = json!({"type": "control_response", "response": {"response": {
            "mcpTools": [{"name": "mcp__x__y", "serverName": "x", "tokens": 5}],
            "mcpInstructions": [{"serverName": "x"}],
            "agents": [{"agentType": "caveman:cavecrew", "tokens": 1}, {"agentType": "Explore"}],
            "skills": {"skillFrontmatter": [
                {"name": "mine", "source": "plugin"}, {"name": "dataviz", "source": "built-in"}]},
            "memoryFiles": [
                {"path": "/home/alice/.claude/CLAUDE.md", "tokens": 9, "type": "User"},
                {"path": "/tmp/clerse-real-x/proj/CLAUDE.md", "tokens": 4, "type": "Project"},
                {"path": "/tmp/clerse-real-x/proj/CLAUDE.local.md", "tokens": 2, "type": "Local"},
            ],
            "tools": ["Read", "mcp__a__b"],
        }}});
        assert_eq!(
            sanitized(v, None)["response"]["response"],
            json!({
                "mcpTools": [],
                "mcpInstructions": [],
                "agents": [{"agentType": "Explore"}],
                "skills": {"skillFrontmatter": [{"name": "dataviz", "source": "built-in"}]},
                "memoryFiles": [
                    {"path": "/tmp/clerse-real-x/proj/CLAUDE.md", "tokens": 4, "type": "Project"},
                ],
                "tools": ["Read"],
            })
        );
    }

    #[test]
    fn context_sizes_carry_only_what_is_kept() {
        // Recorded shape (tasks_chat.ndjson's context answer), smaller.
        let cat =
            |id: &str, name: &str, tokens: i64| json!({"id": id, "name": name, "tokens": tokens});
        let sq = |name: &str, tokens: i64| json!({"categoryName": name, "tokens": tokens});
        let v = json!({"type": "control_response", "response": {"response": {
            "categories": [
                cat("mcp_instructions", "MCP server instructions", 1992),
                cat("mcp_tools_deferred", "MCP tools (deferred)", 56868),
                cat("custom_agents", "Custom agents", 302),
                cat("memory_files", "Memory files", 322),
                cat("skills", "Skills", 9939),
                cat("messages", "Messages", 20131),
            ],
            "gridRows": [[sq("MCP server instructions", 1992), sq("Skills", 9939)],
                [sq("Messages", 20131)]],
            "skills": {"includedSkills": 81, "totalSkills": 81, "tokens": 9939, "skillFrontmatter": [
                {"name": "dataviz", "source": "built-in", "tokens": 482},
                {"name": "mine", "source": "plugin", "tokens": 100}]},
            "agents": [{"agentType": "caveman:x", "source": "plugin", "tokens": 109}],
            "memoryFiles": [{"path": "/home/alice/.claude/CLAUDE.md", "tokens": 3, "type": "User"},
                {"path": "/tmp/clerse-fixture-proj/CLAUDE.md", "tokens": 4, "type": "Project"}],
            "messageBreakdown": {"attachmentsByType": [
                {"name": "mcp_instructions_delta", "tokens": 1596},
                {"name": "hook_success", "tokens": 2601},
                {"name": "skill_listing", "tokens": 8467}]},
            "totalTokens": 37240,
        }}});
        let out = sanitized(v, None);
        let r = &out["response"]["response"];
        let tokens: Vec<i64> = r["categories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["tokens"].as_i64().unwrap())
            .collect();
        assert_eq!(tokens, [0, 0, 0, 4, 482, 20131]);
        assert_eq!(
            r["gridRows"],
            json!([
                [sq("MCP server instructions", 0), sq("Skills", 482)],
                [sq("Messages", 20131)]
            ])
        );
        assert_eq!(
            (
                &r["skills"]["includedSkills"],
                &r["skills"]["totalSkills"],
                &r["skills"]["tokens"]
            ),
            (&json!(1), &json!(1), &json!(482))
        );
        let att: Vec<i64> = r["messageBreakdown"]["attachmentsByType"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["tokens"].as_i64().unwrap())
            .collect();
        assert_eq!(att, [0, 0, 8467]);
        assert_eq!(r["totalTokens"], 37240, "aggregates are left alone");
    }

    #[test]
    fn a_context_answer_with_nothing_dropped_is_unchanged() {
        let text = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../dev/fixtures/claude/context_usage.json"),
        )
        .unwrap();
        assert_eq!(sanitize(&text, &me(), None), text);
    }

    #[test]
    fn total_deferred_tools_is_zeroed() {
        let v = json!({"type": "user", "tool_use_result": {"matches": ["TaskCreate"],
            "query": "select:TaskCreate", "total_deferred_tools": 157}});
        assert_eq!(
            sanitized(v, None)["tool_use_result"]["total_deferred_tools"],
            0
        );
    }

    #[test]
    fn rate_limit_events_keep_their_shape_with_placeholder_values() {
        // Recorded in aside_deny.ndjson (values changed).
        let v = json!({"type": "rate_limit_event", "rate_limit_info": {
            "status": "allowed_warning", "resetsAt": 1796041800, "rateLimitType": "five_hour",
            "utilization": 0.92, "overageStatus": "allowed", "overageDisabledReason": "out_of_credits",
            "isUsingOverage": true, "surpassedThreshold": 0.8, "overageEnabled": true,
            "unifiedWindows": {
                "five_hour": {"utilization": 0.92, "resetsAt": 1796041800,
                    "status": "allowed_warning", "surpassedThreshold": 0.8},
                "seven_day": {"utilization": 0.17, "resetsAt": 1796612400, "status": "allowed"}}},
            "uuid": "90dcef7d-577c-4939-81a6-8ed10bc668dc", "session_id": "s"});
        assert_eq!(
            sanitized(v, None),
            json!({"type": "rate_limit_event", "rate_limit_info": {
                "status": "allowed_warning", "resetsAt": 1_800_000_000, "rateLimitType": "five_hour",
                "utilization": 0.95, "overageStatus": "rejected", "overageDisabledReason": "redacted",
                "isUsingOverage": false, "surpassedThreshold": 0.9, "overageEnabled": false,
                "unifiedWindows": {
                    "five_hour": {"utilization": 0.95, "resetsAt": 1_800_000_000,
                        "status": "allowed_warning", "surpassedThreshold": 0.9},
                    "seven_day": {"utilization": 0.5, "resetsAt": 1_800_604_800, "status": "allowed"}}},
                "uuid": "90dcef7d-577c-4939-81a6-8ed10bc668dc", "session_id": "s"})
        );
    }

    #[test]
    fn hook_lines_are_dropped_and_credentials_too() {
        let hook = json!({"type": "system", "subtype": "hook_response", "output": "my notes",
            "hook_name": "SessionStart:startup", "exit_code": 0});
        let text = [hook, json!({"type": "result", "credential_expires_at": 5})]
            .map(line)
            .concat();
        assert_eq!(
            sanitize(&text, &me(), None),
            line(json!({"type": "result"}))
        );
        let v = init(json!({"messaging_socket_path": "/run/user/1000/cc-socks/9f3.sock"}));
        assert_eq!(sanitized(v, None)["messaging_socket_path"], SOCKET);
    }

    #[test]
    fn a_rewritten_line_keeps_every_number_exactly() {
        // Recorded in attach.ndjson; serde_json's default parser reads it one ULP off.
        let raw = r#"{"type":"result","total_cost_usd":0.0021376200000000002,"n":-12,"big":18446744073709551615,"e":1e-7,"credential_expires_at":"x"}"#;
        let out = sanitize(raw, &me(), None);
        assert_eq!(
            out,
            r#"{"big":18446744073709551615,"e":1e-7,"n":-12,"total_cost_usd":0.0021376200000000002,"type":"result"}"#
        );
    }

    #[test]
    fn parse_exact_reads_what_serde_json_reads() {
        for s in [
            r#"{"a":[1,-2,true,false,null,{"b":"c\"d\\eé😀"}],"k":"ünï"}"#,
            "  [ ] ",
            "{}",
            r#"{"x": 0.5, "y": 3.25e2}"#,
        ] {
            assert_eq!(parse_exact(s), serde_json::from_str::<Value>(s).ok(), "{s}");
        }
        for s in ["not json", "{\"a\":1", "[1,]", "{\"a\" 1}", "1 2", ""] {
            assert_eq!(parse_exact(s), None, "{s}");
        }
        let exact = parse_exact("0.0021376200000000002").unwrap();
        assert_eq!(
            exact.as_f64(),
            Some("0.0021376200000000002".parse().unwrap())
        );
    }

    #[test]
    fn unchanged_lines_are_kept_byte_for_byte_and_sanitize_is_idempotent() {
        // Spacing and key order a re-serialization would change.
        let raw = "{\"type\": \"x\", \"b\": 1, \"a\": 2}\nnot json\n\n{\"p\":\"/home/alice\"}";
        let once = sanitize(raw, &me(), None);
        assert_eq!(
            once,
            "{\"type\": \"x\", \"b\": 1, \"a\": 2}\nnot json\n\n{\"p\":\"/home/user\"}"
        );
        assert_eq!(sanitize(&once, &me(), None), once);
    }

    #[test]
    fn a_rewritten_line_has_sorted_keys() {
        let raw = "{\"z\": 1, \"p\": \"/home/alice\", \"a\": {\"y\": 2, \"b\": 3}}";
        assert_eq!(
            sanitize(raw, &me(), None),
            r#"{"a":{"b":3,"y":2},"p":"/home/user","z":1}"#
        );
    }

    // ---------- findings ----------

    fn found(v: Value) -> Vec<String> {
        findings(&line(v), &me())
    }

    #[test]
    fn a_clean_line_has_no_findings() {
        let v = json!({"type": "assistant", "uuid": "9632e90c-70c8-4f8d-83b6-65f8311bfddc",
            "message": {"id": "msg_011ChR7ep6a6qApAqnmXYEBA", "content": [
                {"type": "tool_use", "id": "toolu_01D6qovRJjU4wBhZcuYrtmkG", "name": "Read",
                 "input": {"file_path": "/home/user/.claude/plans/plan-adding-a-file-peaceful-peach-of-c69ad8e5-0e19-4be1"}},
                {"type": "text", "text": "Not about malice or palaces."}]},
            "plugin": "cc-plugin-telemetry@builtin"});
        assert_eq!(found(v), Vec::<String>::new());
    }

    #[test]
    fn home_user_host_and_other_homes_are_found() {
        // $HOME, a /home/<name>, and the user and host names as words.
        assert_eq!(found(json!({"p": "/home/alice/x"})).len(), 3);
        assert_eq!(found(json!({"p": "/home/bob/x"})).len(), 1);
        assert_eq!(found(json!({"git": "Alice Example"})).len(), 1);
        assert_eq!(found(json!({"k": "alice"})).len(), 1);
        assert_eq!(found(json!({"alice": 1})).len(), 1, "keys too");
        assert_eq!(found(json!({"h": "ssh DevBox-7 now"})).len(), 1);
        assert_eq!(found(json!({"h": "devbox-77"})).len(), 0, "only as a word");
    }

    #[test]
    fn mcp_names_and_servers_are_found_anywhere() {
        assert_eq!(
            found(json!({"type": "user", "text": "use mcp__claude_ai_Gmail__x"})).len(),
            1
        );
        let f = found(init(json!({"mcp_servers": [{"name": "s"}]})));
        assert_eq!(f, ["line 1: `mcp_servers` echoes the user's config: s"]);
    }

    #[test]
    fn init_lists_with_names_off_the_list_are_found() {
        let mut f = found(init(json!({
            "slash_commands": ["clear", "caveman:caveman", "my-skill"],
            "plugins": [{"name": "x", "path": "/opt/x"}],
        })));
        f.sort();
        assert_eq!(
            f,
            [
                "line 1: `plugins` echoes the user's config: x",
                "line 1: `slash_commands` echoes the user's config: caveman:caveman, my-skill",
            ],
            "{f:?}"
        );
    }

    #[test]
    fn line_rules_still_to_apply_are_found() {
        let hook = json!({"type": "system", "subtype": "hook_started", "hook_name": "x"});
        assert_eq!(
            found(hook),
            ["line 1: a hook line: it names the user's hooks"]
        );
        let rate = json!({"type": "rate_limit_event",
            "rate_limit_info": {"status": "allowed", "utilization": 0.12}});
        assert_eq!(
            found(rate),
            ["line 1: `rate_limit_event` holds the account's values"]
        );
        let ctx = json!({"type": "control_response", "response": {"response": {
            "categories": [{"id": "mcp_tools", "name": "MCP tools", "tokens": 5}]}}});
        assert_eq!(
            found(ctx),
            ["line 1: context sizes count the user's config"]
        );
        let tool = json!({"type": "user", "tool_use_result": {"total_deferred_tools": 9}});
        assert_eq!(
            found(tool),
            ["line 1: `total_deferred_tools` counts the user's tools"]
        );
    }

    #[test]
    fn keys_that_may_name_the_account_are_found() {
        for k in [
            "organization_name",
            "accountUuid",
            "email",
            "org_id",
            "billing_uuid",
        ] {
            assert_eq!(found(json!({ k: "x" })).len(), 1, "{k}");
        }
        for k in [
            "uuid",
            "user_message_uuid",
            "report_message_uuids",
            "session_id",
        ] {
            assert_eq!(found(json!({ k: "x" })), Vec::<String>::new(), "{k}");
        }
    }

    #[test]
    fn emails_are_found_but_plugin_sources_are_not() {
        assert_eq!(
            found(json!({"a": "write to bob.x+y@mail.example.org."})).len(),
            1
        );
        assert_eq!(found(json!({"a": "cc-plugin-privacy@builtin"})).len(), 0);
        assert_eq!(found(json!({"a": "a @ b.com, x@y"})).len(), 0);
    }

    #[test]
    fn token_looking_strings_are_found() {
        let key = format!("sk-ant-oat01-{}", "x".repeat(10));
        for s in [
            key.as_str(),
            "Authorization uses OAuth here",
            "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEf",
            "deadbeef00deadbeef00deadbeef00deadbeef00",
        ] {
            assert_eq!(found(json!({ "t": s })).len(), 1, "{s}");
        }
        for s in [
            "a-perfectly-ordinary-long-file-name-with-many-words.txt",
            "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbC", // 39: under the run length
            "the 9632e90c-70c8-4f8d-83b6-65f8311bfddc uuid",
        ] {
            assert_eq!(found(json!({ "t": s })), Vec::<String>::new(), "{s}");
        }
    }

    #[test]
    fn blobs_are_not_scanned_for_tokens_or_names() {
        let blob = "EqQBCkYIBxgCKkB/alice+AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEf";
        for v in [
            json!({"type": "thinking", "thinking": "hm", "signature": blob}),
            json!({"type": "signature_delta", "signature": blob}),
            json!({"type": "base64", "media_type": "image/png", "data": blob}),
            json!({"type": "redacted_thinking", "data": blob}),
            json!({"type": "image/png", "base64": blob}),
        ] {
            assert_eq!(found(v.clone()), Vec::<String>::new(), "{v}");
        }
        // The same key elsewhere is ordinary text.
        assert_eq!(found(json!({"type": "text", "signature": blob})).len(), 2);
    }

    #[test]
    fn non_json_lines_are_scanned_as_text() {
        assert_eq!(findings("cut off /home/alice/x", &me()).len(), 3);
    }

    #[test]
    fn placeholders_are_never_findings() {
        let me = Personal::new(
            Some("/".into()),
            Some("user".into()),
            Some("localhost".into()),
        );
        assert_eq!(
            findings(
                &line(json!({"p": "/home/user/x", "u": "user", "h": "localhost"})),
                &me
            ),
            Vec::<String>::new()
        );
    }
}
