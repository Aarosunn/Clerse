use super::chat::MAX_TITLE;
use super::transcripts;
use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const READ_BUF_CAP: usize = 64 * 1024;
const MAX_KEPT_LINE_BUF: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile {
    pub id: String,
    pub title: Option<String>,
    pub last_used: i64,
    pub messages: u32,
    pub entrypoint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    size: u64,
    modified: SystemTime,
}

impl FileStamp {
    fn from_meta(meta: &Metadata) -> Option<Self> {
        Some(Self {
            size: meta.len(),
            modified: meta.modified().ok()?,
        })
    }
}

struct CachedFile {
    stamp: FileStamp,
    session: Option<SessionFile>,
}

#[derive(Default)]
pub struct SessionFiles {
    projects: HashMap<(PathBuf, String), HashMap<String, CachedFile>>,
}

impl SessionFiles {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn list(&mut self, transcripts_dir: &Path, project_dir: &Path) -> Vec<SessionFile> {
        let Some(cwd) = project_dir.to_str() else {
            return Vec::new();
        };
        let key = transcripts::cwd_key(cwd);
        let cache_key = (transcripts_dir.to_path_buf(), key.clone());
        let Ok(dir) = transcripts::validated_project_dir(transcripts_dir, &key) else {
            self.projects.remove(&cache_key);
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            self.projects.remove(&cache_key);
            return Vec::new();
        };

        let project_cache = self.projects.entry(cache_key).or_default();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut line_buf = Vec::new();

        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };
            let file_name = entry.file_name();
            let Some(stem) = file_name.to_str().and_then(|n| n.strip_suffix(".jsonl")) else {
                continue;
            };
            let Some(id) = transcripts::parse_canonical_uuid(stem) else {
                continue;
            };
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                continue;
            }
            let stamp = FileStamp::from_meta(&meta);
            if let Some(s) = stamp
                && let Some(cached) = project_cache.get(&id)
                && cached.stamp == s
            {
                seen.insert(id);
                if let Some(session) = &cached.session {
                    out.push(session.clone());
                }
                continue;
            }

            if let Ok((read_stamp, parsed)) = read_session_file(&path, &id, &mut line_buf) {
                if let Some(s) = read_stamp.or(stamp) {
                    project_cache.insert(
                        id.clone(),
                        CachedFile {
                            stamp: s,
                            session: parsed.clone(),
                        },
                    );
                    seen.insert(id);
                }
                if let Some(session) = parsed {
                    out.push(session);
                }
            }
            if line_buf.capacity() > MAX_KEPT_LINE_BUF {
                line_buf = Vec::new();
            }
        }

        project_cache.retain(|id, _| seen.contains(id));
        out.sort_by(|a, b| b.last_used.cmp(&a.last_used).then_with(|| a.id.cmp(&b.id)));
        out
    }
}

fn open_regular(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(file)
}

fn read_session_file(
    path: &Path,
    id: &str,
    line_buf: &mut Vec<u8>,
) -> io::Result<(Option<FileStamp>, Option<SessionFile>)> {
    let file = open_regular(path)?;
    let meta = file.metadata()?;
    let stamp = FileStamp::from_meta(&meta);
    let fallback_ms = meta.modified().map_or(0, system_time_ms);
    let mut reader = BufReader::with_capacity(READ_BUF_CAP, file);
    let session = parse_session(&mut reader, line_buf, id, fallback_ms)?;
    Ok((stamp, session))
}

fn parse_session<R: BufRead>(
    reader: &mut R,
    line_buf: &mut Vec<u8>,
    id: &str,
    fallback_ms: i64,
) -> io::Result<Option<SessionFile>> {
    let mut acc = SessionAcc::default();
    loop {
        line_buf.clear();
        let n = reader.read_until(b'\n', line_buf)?;
        if n == 0 {
            break;
        }
        let line = line_buf.trim_ascii();
        if line.is_empty() || line[0] != b'{' {
            continue;
        }
        let seed = RowSeed {
            need_first_title: acc.first_user_title.is_none(),
            need_entrypoint: acc.entrypoint.is_none(),
        };
        let mut de = serde_json::Deserializer::from_slice(line);
        let Ok(row) = seed.deserialize(&mut de) else {
            continue;
        };
        if de.end().is_err() {
            continue;
        }
        acc.apply(row);
    }
    Ok(acc.finish(id, fallback_ms))
}

#[derive(Default)]
struct SessionAcc {
    custom_title: Option<String>,
    ai_title: Option<String>,
    first_user_title: Option<String>,
    last_used: Option<i64>,
    messages: u32,
    in_reply: bool,
    entrypoint: Option<String>,
}

impl SessionAcc {
    fn apply(&mut self, row: ParsedRow) {
        if row.is_sidechain || matches!(row.kind, RowKind::SessionOwner) {
            return;
        }
        if let Some(ts) = row.timestamp_ms {
            self.last_used = Some(self.last_used.map_or(ts, |prev| prev.max(ts)));
        }
        if self.entrypoint.is_none()
            && let Some(ep) = row.entrypoint
        {
            self.entrypoint = Some(ep);
        }
        match row.kind {
            RowKind::CustomTitle => {
                if let Some(title) = row.custom_title.or(row.title) {
                    self.custom_title = Some(title);
                }
            }
            RowKind::AiTitle => {
                if let Some(title) = row.ai_title.or(row.title) {
                    self.ai_title = Some(title);
                }
            }
            RowKind::User => {
                if row.is_meta || row.is_compact_summary {
                    return;
                }
                if let UserContent::Typed(text) = row.content {
                    self.messages = self.messages.saturating_add(1);
                    self.in_reply = false;
                    if self.first_user_title.is_none() {
                        self.first_user_title = text;
                    }
                }
            }
            RowKind::Assistant => {
                if !self.in_reply {
                    self.messages = self.messages.saturating_add(1);
                    self.in_reply = true;
                }
            }
            RowKind::SessionOwner | RowKind::Other => {}
        }
    }

    fn finish(self, id: &str, fallback_ms: i64) -> Option<SessionFile> {
        if self.messages == 0 {
            return None;
        }
        Some(SessionFile {
            id: id.to_owned(),
            title: self
                .custom_title
                .or(self.ai_title)
                .or(self.first_user_title),
            last_used: self.last_used.unwrap_or(fallback_ms),
            messages: self.messages,
            entrypoint: self.entrypoint,
        })
    }
}

#[derive(Clone, Copy)]
enum RowKind {
    User,
    Assistant,
    CustomTitle,
    AiTitle,
    SessionOwner,
    Other,
}

enum UserContent {
    Empty,
    ToolResult,
    Typed(Option<String>),
}

struct ParsedRow {
    kind: RowKind,
    is_sidechain: bool,
    is_meta: bool,
    is_compact_summary: bool,
    timestamp_ms: Option<i64>,
    entrypoint: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    title: Option<String>,
    content: UserContent,
}

impl RowKind {
    fn parse(v: &str) -> Self {
        match v {
            "user" => Self::User,
            "assistant" => Self::Assistant,
            "custom-title" => Self::CustomTitle,
            "ai-title" => Self::AiTitle,
            "session-owner" => Self::SessionOwner,
            _ => Self::Other,
        }
    }
}

fn parse_timestamp(v: &str) -> Option<i64> {
    v.parse::<jiff::Timestamp>()
        .ok()
        .map(jiff::Timestamp::as_millisecond)
}

fn non_empty(v: &str) -> Option<String> {
    let t = v.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

macro_rules! json_key_enum {
    ($vis:vis enum $name:ident { $($variant:ident => $($lit:literal)|+),+ $(,)? }) => {
        $vis enum $name {
            $($variant,)+
            Ignore,
        }
        impl<'de> de::Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct V;
                impl Visitor<'_> for V {
                    type Value = $name;
                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("a JSON object key")
                    }
                    fn visit_str<E: de::Error>(self, v: &str) -> Result<$name, E> {
                        Ok(match v {
                            $($($lit)|+ => $name::$variant,)+
                            _ => $name::Ignore,
                        })
                    }
                }
                d.deserialize_identifier(V)
            }
        }
    };
}

json_key_enum! {
    enum RowField {
        Type => "type",
        Timestamp => "timestamp",
        Entrypoint => "entrypoint",
        IsSidechain => "isSidechain",
        IsMeta => "isMeta",
        IsCompactSummary => "isCompactSummary",
        CustomTitle => "customTitle" | "custom_title",
        AiTitle => "aiTitle" | "ai_title",
        Title => "title",
        Message => "message",
    }
}

struct RowSeed {
    need_first_title: bool,
    need_entrypoint: bool,
}

impl<'de> DeserializeSeed<'de> for RowSeed {
    type Value = ParsedRow;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<ParsedRow, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for RowSeed {
    type Value = ParsedRow;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<ParsedRow, A::Error> {
        let mut kind: Option<RowKind> = None;
        let mut is_sidechain = false;
        let mut is_meta = false;
        let mut is_compact_summary = false;
        let mut timestamp_ms = None;
        let mut entrypoint = None;
        let mut custom_title = None;
        let mut ai_title = None;
        let mut title = None;
        let mut content = UserContent::Empty;

        while let Some(field) = map.next_key::<RowField>()? {
            match field {
                RowField::Type => {
                    kind = Some(map.next_value_seed(str_or(RowKind::Other, RowKind::parse))?);
                }
                RowField::Timestamp => {
                    timestamp_ms = map.next_value_seed(str_or(None, parse_timestamp))?;
                }
                RowField::Entrypoint => {
                    if self.need_entrypoint && entrypoint.is_none() {
                        entrypoint = map.next_value_seed(str_or(None, non_empty))?;
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                RowField::IsSidechain => is_sidechain = map.next_value_seed(BoolSeed)?,
                RowField::IsMeta => is_meta = map.next_value_seed(BoolSeed)?,
                RowField::IsCompactSummary => is_compact_summary = map.next_value_seed(BoolSeed)?,
                RowField::CustomTitle => {
                    custom_title = map.next_value_seed(str_or(None, clean_title))?;
                }
                RowField::AiTitle => ai_title = map.next_value_seed(str_or(None, clean_title))?,
                RowField::Title => title = map.next_value_seed(str_or(None, clean_title))?,
                RowField::Message => {
                    let skip = is_sidechain
                        || is_meta
                        || is_compact_summary
                        || matches!(
                            kind,
                            Some(
                                RowKind::Assistant
                                    | RowKind::CustomTitle
                                    | RowKind::AiTitle
                                    | RowKind::SessionOwner
                                    | RowKind::Other
                            )
                        );
                    if skip {
                        let _ = map.next_value::<IgnoredAny>()?;
                    } else {
                        content = map.next_value_seed(MessageSeed {
                            capture_text: self.need_first_title,
                        })?;
                    }
                }
                RowField::Ignore => {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
        }

        Ok(ParsedRow {
            kind: kind.unwrap_or(RowKind::Other),
            is_sidechain,
            is_meta,
            is_compact_summary,
            timestamp_ms,
            entrypoint,
            custom_title,
            ai_title,
            title,
            content,
        })
    }
}

fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
    while seq.next_element::<IgnoredAny>()?.is_some() {}
    Ok(())
}

fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
    Ok(())
}

macro_rules! ignore_scalars {
    ($out:expr) => {
        fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
            Ok($out)
        }
        fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
            Ok($out)
        }
        fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
            Ok($out)
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok($out)
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok($out)
        }
    };
}

struct StrOr<T, F> {
    default: T,
    parse: F,
}

fn str_or<T, F: FnOnce(&str) -> T>(default: T, parse: F) -> StrOr<T, F> {
    StrOr { default, parse }
}

impl<'de, T, F: FnOnce(&str) -> T> DeserializeSeed<'de> for StrOr<T, F> {
    type Value = T;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<T, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de, T, F: FnOnce(&str) -> T> Visitor<'de> for StrOr<T, F> {
    type Value = T;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string")
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<T, E> {
        Ok((self.parse)(v))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<T, E> {
        Ok(self.default)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<T, E> {
        Ok(self.default)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<T, E> {
        Ok(self.default)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<T, E> {
        Ok(self.default)
    }
    fn visit_unit<E: de::Error>(self) -> Result<T, E> {
        Ok(self.default)
    }
    fn visit_none<E: de::Error>(self) -> Result<T, E> {
        Ok(self.default)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<T, A::Error> {
        drain_seq(seq)?;
        Ok(self.default)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        drain_map(map)?;
        Ok(self.default)
    }
}

struct BoolSeed;
impl<'de> DeserializeSeed<'de> for BoolSeed {
    type Value = bool;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<bool, D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for BoolSeed {
    type Value = bool;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a boolean")
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<bool, E> {
        Ok(v)
    }
    ignore_scalars!(false);
    fn visit_str<E: de::Error>(self, _: &str) -> Result<bool, E> {
        Ok(false)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<bool, A::Error> {
        drain_seq(seq)?;
        Ok(false)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<bool, A::Error> {
        drain_map(map)?;
        Ok(false)
    }
}

json_key_enum! {
    enum MessageKey {
        Content => "content",
    }
}

struct MessageSeed {
    capture_text: bool,
}
impl<'de> DeserializeSeed<'de> for MessageSeed {
    type Value = UserContent;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<UserContent, D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for MessageSeed {
    type Value = UserContent;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a message object")
    }
    ignore_scalars!(UserContent::Empty);
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<UserContent, E> {
        Ok(UserContent::Empty)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<UserContent, E> {
        Ok(UserContent::Empty)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<UserContent, A::Error> {
        drain_seq(seq)?;
        Ok(UserContent::Empty)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UserContent, A::Error> {
        let mut out = UserContent::Empty;
        while let Some(key) = map.next_key::<MessageKey>()? {
            match key {
                MessageKey::Content => {
                    out = map.next_value_seed(ContentSeed {
                        capture_text: self.capture_text,
                    })?;
                }
                MessageKey::Ignore => {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(out)
    }
}

struct ContentSeed {
    capture_text: bool,
}
impl<'de> DeserializeSeed<'de> for ContentSeed {
    type Value = UserContent;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<UserContent, D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for ContentSeed {
    type Value = UserContent;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("message content")
    }
    ignore_scalars!(UserContent::Empty);
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<UserContent, E> {
        Ok(UserContent::Empty)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<UserContent, A::Error> {
        drain_map(map)?;
        Ok(UserContent::Empty)
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<UserContent, E> {
        if v.trim().is_empty() {
            return Ok(UserContent::Empty);
        }
        let text = self.capture_text.then(|| clean_title(v)).flatten();
        Ok(UserContent::Typed(text))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UserContent, A::Error> {
        let mut has_any = false;
        let mut has_tool_result = false;
        let mut first_text: Option<String> = None;
        while let Some(block) = seq.next_element_seed(BlockSeed {
            capture_text: self.capture_text && !has_tool_result && first_text.is_none(),
        })? {
            has_any = true;
            match block {
                BlockKind::ToolResult => has_tool_result = true,
                BlockKind::Text(t) => {
                    if first_text.is_none() {
                        first_text = t;
                    }
                }
                BlockKind::Other => {}
            }
        }
        if !has_any {
            Ok(UserContent::Empty)
        } else if has_tool_result {
            Ok(UserContent::ToolResult)
        } else {
            Ok(UserContent::Typed(first_text))
        }
    }
}

enum BlockKind {
    ToolResult,
    Text(Option<String>),
    Other,
}

#[derive(Clone, Copy)]
enum BlockType {
    ToolResult,
    Text,
    Other,
}

impl BlockType {
    fn parse(v: &str) -> Self {
        match v {
            "tool_result" => Self::ToolResult,
            "text" => Self::Text,
            _ => Self::Other,
        }
    }
}

json_key_enum! {
    enum BlockKey {
        Type => "type",
        Text => "text",
    }
}

struct BlockSeed {
    capture_text: bool,
}
impl<'de> DeserializeSeed<'de> for BlockSeed {
    type Value = BlockKind;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<BlockKind, D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for BlockSeed {
    type Value = BlockKind;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a content block")
    }
    ignore_scalars!(BlockKind::Other);
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<BlockKind, E> {
        Ok(BlockKind::Other)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<BlockKind, E> {
        Ok(BlockKind::Other)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<BlockKind, A::Error> {
        drain_seq(seq)?;
        Ok(BlockKind::Other)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<BlockKind, A::Error> {
        let mut kind: Option<BlockType> = None;
        let mut text = None;
        while let Some(key) = map.next_key::<BlockKey>()? {
            match key {
                BlockKey::Type => {
                    kind = Some(map.next_value_seed(str_or(BlockType::Other, BlockType::parse))?);
                }
                BlockKey::Text => {
                    let want = self.capture_text
                        && !matches!(kind, Some(BlockType::ToolResult | BlockType::Other));
                    if want {
                        text = map.next_value_seed(str_or(None, clean_title))?;
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                BlockKey::Ignore => {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(match kind {
            Some(BlockType::ToolResult) => BlockKind::ToolResult,
            Some(BlockType::Text) => BlockKind::Text(text),
            Some(BlockType::Other) | None => BlockKind::Other,
        })
    }
}

fn clean_title(raw: &str) -> Option<String> {
    let mut prefix = String::new();
    let mut chars = 0usize;
    let mut truncated = false;
    for word in raw.split_whitespace() {
        if !prefix.is_empty() {
            if chars >= MAX_TITLE {
                truncated = true;
                break;
            }
            prefix.push(' ');
            chars += 1;
        }
        for c in word.chars() {
            if chars >= MAX_TITLE {
                truncated = true;
                break;
            }
            prefix.push(c);
            chars += 1;
        }
        if truncated {
            break;
        }
    }
    if prefix.is_empty() {
        return None;
    }
    if !truncated {
        return Some(prefix);
    }
    let keep = MAX_TITLE - 1;
    let cut: String = prefix.chars().take(keep).collect();
    let at_word_end = prefix.chars().nth(keep) == Some(' ');
    let slice = if at_word_end {
        cut.as_str()
    } else {
        match cut.rfind(' ') {
            Some(i) if cut[..i].chars().count() > MAX_TITLE * 6 / 10 => &cut[..i],
            _ => cut.as_str(),
        }
    };
    let trimmed = slice.trim_end_matches([',', ';', ':', '.', ' ']);
    let base = if trimmed.is_empty() {
        cut.as_str()
    } else {
        trimmed
    };
    Some(format!("{base}…"))
}

fn system_time_ms(t: SystemTime) -> i64 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use crate::features::transcripts::cwd_key;
    use crate::{SessionFile, SessionFiles};
    use proptest::prelude::*;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    const UUID_1: &str = "11111111-1111-4111-8111-111111111111";
    const UUID_2: &str = "22222222-2222-4222-8222-222222222222";
    const UUID_3: &str = "33333333-3333-4333-8333-333333333333";
    const UUID_MID: &str = "55555555-5555-4555-8555-555555555555";
    const UUID_HI: &str = "ffffffff-ffff-4fff-8fff-ffffffffffff";
    const UUID_LO: &str = "00000000-0000-4000-8000-000000000000";

    const PROJECT: &str = "/tmp/clerse-session-files-proj";

    fn setup_dir() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let pdir = root.join(cwd_key(PROJECT));
        std::fs::create_dir_all(&pdir).unwrap();
        (dir, root, pdir)
    }

    fn write_jsonl(pdir: &Path, id: &str, lines: &[&str]) -> PathBuf {
        let path = pdir.join(format!("{id}.jsonl"));
        let mut body = lines.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        std::fs::write(&path, body).unwrap();
        path
    }

    #[cfg(unix)]
    struct RestoreMode(PathBuf);

    #[cfg(unix)]
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o644));
        }
    }

    fn ts_ms(iso: &str) -> i64 {
        iso.parse::<jiff::Timestamp>().unwrap().as_millisecond()
    }

    #[test]
    fn titles_prefer_user_then_claude_then_first_typed_message_and_sort_newest_first() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"first typed prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"reply"}]}}"#,
                r#"{"type":"custom-title","customTitle":"Earlier name","timestamp":"2026-12-25T10:00:06.000Z"}"#,
                r#"{"type":"custom-title","customTitle":"My renamed session","timestamp":"2026-12-25T10:00:07.000Z"}"#,
                r#"{"type":"ai-title","aiTitle":"Claude auto name","timestamp":"2026-12-25T10:00:08.000Z"}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","entrypoint":"sdk-cli","timestamp":"2026-12-25T12:00:00.000Z","message":{"role":"user","content":"script prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T12:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}"#,
                r#"{"type":"ai-title","aiTitle":"Claude generated title","timestamp":"2026-12-25T12:00:06.000Z"}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T11:00:00.000Z","message":{"role":"user","content":"  Fix the   parser\n\nwith care  "}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T11:00:02.000Z","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}"#,
            ],
        );

        let long_prompt = format!("{} café", "word ".repeat(30));
        let long_row = serde_json::json!({
            "type": "user",
            "timestamp": "2026-12-25T09:00:00.000Z",
            "message": {"role": "user", "content": long_prompt}
        })
        .to_string();
        write_jsonl(&pdir, UUID_LO, &[&long_row]);

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));

        assert_eq!(got.len(), 4);
        assert_eq!(
            got[..3],
            [
                SessionFile {
                    id: UUID_2.into(),
                    title: Some("Claude generated title".into()),
                    last_used: ts_ms("2026-12-25T12:00:06.000Z"),
                    messages: 2,
                    entrypoint: Some("sdk-cli".into()),
                },
                SessionFile {
                    id: UUID_3.into(),
                    title: Some("Fix the parser with care".into()),
                    last_used: ts_ms("2026-12-25T11:00:02.000Z"),
                    messages: 2,
                    entrypoint: None,
                },
                SessionFile {
                    id: UUID_1.into(),
                    title: Some("My renamed session".into()),
                    last_used: ts_ms("2026-12-25T10:00:08.000Z"),
                    messages: 2,
                    entrypoint: Some("cli".into()),
                },
            ]
        );
        assert_eq!(got[3].id, UUID_LO);
        let long_title = got[3].title.as_deref().unwrap();
        assert!(long_title.chars().count() <= 80);
        assert!(long_title.ends_with('…'));
        assert!(long_title.starts_with("word word"));
    }

    #[test]
    fn missing_timestamp_falls_back_to_file_mtime_and_image_only_has_no_title() {
        let (_guard, root, pdir) = setup_dir();
        let file = write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","data":"AAAA"}}]}}"#,
            ],
        );
        let mtime = file
            .metadata()
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 1);
        assert_eq!(got[0].title, None);
        assert!((got[0].last_used - mtime).abs() <= 1);
    }

    #[test]
    fn tool_results_and_multi_row_replies_count_each_message_once() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","isMeta":true,"timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"<local-command-caveat>ignored</local-command-caveat>"}}"#,
                r#"{"type":"user","entrypoint":"clerse","timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Read lib.rs and explain"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:02.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"thinking","thinking":"let me check"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:03.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"text","text":"Reading it now."}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:04.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Read","input":{"file_path":"lib.rs"}}]}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"fn main() {}"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:06.000Z","message":{"id":"msg_2","role":"assistant","content":[{"type":"thinking","thinking":"got it"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:07.000Z","message":{"id":"msg_2","role":"assistant","content":[{"type":"text","text":"It defines main."}]}}"#,
                r#"{"type":"user","isCompactSummary":true,"timestamp":"2026-12-25T10:00:08.000Z","message":{"role":"user","content":"summary of earlier chat"}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:09.000Z","message":{"role":"user","content":[{"type":"text","text":"Now add tests"},{"type":"image","source":{"type":"base64","data":"AAAA"}}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:10.000Z","message":{"id":"msg_3","role":"assistant","content":[{"type":"text","text":"Added."}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:11.000Z","message":{"id":"msg_3","role":"assistant","content":[{"type":"text","text":"All green."}]}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 4);
        assert_eq!(got[0].title.as_deref(), Some("Read lib.rs and explain"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("clerse"));
    }

    #[test]
    fn rows_the_cli_writes_itself_are_no_messages() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout>Set model</local-command-stdout>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"<ide_opened_file>lib.rs</ide_opened_file>"},{"type":"text","text":"Fix the parser"}]}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Started."}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<task-notification>\n<task-id>b1</task-id>\n</task-notification>"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"The build is done."}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<button> stays grey, why?"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Read"}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}"#,
            ],
        );

        let got = SessionFiles::new().list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 4);
        assert_eq!(got[0].title.as_deref(), Some("Fix the parser"));
    }

    #[test]
    fn a_command_counts_once_and_is_the_title_only_when_nothing_else_was_typed() {
        let (_guard, root, pdir) = setup_dir();
        let reply = r#"{"type":"assistant","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}"#;

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<command-name>/model</command-name>\n            <command-message>model</command-message>\n            <command-args></command-args>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout>Set model</local-command-stdout>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"Fix the parser"}}"#,
                reply,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<command-message>review</command-message>\n<command-name>/review</command-name>\n<command-args>src/lib.rs</command-args>"}}"#,
                reply,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<bash-input>git status</bash-input>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<bash-stdout>clean</bash-stdout><bash-stderr></bash-stderr>"}}"#,
                reply,
            ],
        );

        let got = SessionFiles::new().list(&root, Path::new(PROJECT));
        let seen: Vec<_> = (got.iter())
            .map(|s| (s.id.as_str(), s.messages, s.title.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                (UUID_1, 3, Some("Fix the parser")),
                (UUID_2, 2, Some("/review src/lib.rs")),
                (UUID_3, 2, Some("! git status")),
            ]
        );
    }

    #[test]
    fn subagent_sidechain_rows_are_ignored() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","isSidechain":true,"entrypoint":"sdk-cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"subagent first prompt"}}"#,
                r#"{"type":"custom-title","isSidechain":true,"customTitle":"Subagent title"}"#,
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Main prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:02.000Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Agent"}]}}"#,
                r#"{"type":"user","isSidechain":true,"timestamp":"2026-12-25T10:00:03.000Z","message":{"role":"user","content":"Explore the codebase"}}"#,
                r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-12-25T10:00:04.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Found it"}]}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"Found it"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:06.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Done"}]}}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","isSidechain":true,"timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Only a subagent"}}"#,
                r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-12-25T10:00:02.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Subagent reply"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Main prompt"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("cli"));
    }

    #[test]
    fn unknown_rows_and_session_owner_are_skipped() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"session-owner","accountId":"acct_secret_999","email":"secret@example.invalid","entrypoint":"leaked","timestamp":"2026-12-25T23:59:59.000Z"}"#,
                r#"{"type":"file-history-snapshot","messageId":"m0","snapshot":{"trackedFileBackups":{}}}"#,
                r#"{"type":"future-v9-event","nested":{"a":[1,2,3]},"extra":true}"#,
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","unknownField":42,"message":{"role":"user","content":"Hello world"}}"#,
                r#"{"type":"progress","data":{"type":"hook_progress"}}"#,
                r#"{"type":"assistant","timestamp":12345,"entrypoint":null,"message":{"role":"assistant","content":[{"type":"text","text":"Hi!"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Hello world"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("cli"));
        assert_eq!(got[0].last_used, ts_ms("2026-12-25T10:00:00.000Z"));
        let debug = format!("{:?}", got[0]);
        assert!(!debug.contains("acct_secret_999"));
        assert!(!debug.contains("secret@example.invalid"));
        assert!(!debug.contains("leaked"));
    }

    #[test]
    fn cut_last_line_and_broken_json_are_skipped() {
        let (_guard, root, pdir) = setup_dir();

        let path = pdir.join(format!("{UUID_1}.jsonl"));
        let raw = concat!(
            r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Still readable"}}"#,
            "\n",
            "{not valid json at all\n",
            r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Yes"}]}}"#,
            "\n",
            r#"{"type":"user","message":{"role":"user","content":"half written last lin"#,
        );
        std::fs::write(&path, raw).unwrap();

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Still readable"));
        assert_eq!(got[0].last_used, ts_ms("2026-12-25T10:00:05.000Z"));
    }

    #[test]
    fn empty_and_bookkeeping_only_files_are_omitted() {
        let (_guard, root, pdir) = setup_dir();

        std::fs::write(pdir.join(format!("{UUID_1}.jsonl")), "").unwrap();
        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"queue-operation","operation":"enqueue"}"#,
                r#"{"type":"file-history-snapshot","snapshot":{}}"#,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Real session"}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_3);
        assert_eq!(got[0].messages, 1);
    }

    #[test]
    fn symlinks_wrong_names_and_symlinked_project_dir_are_left_alone() {
        let (_guard, root, pdir) = setup_dir();

        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("outside.jsonl");
        std::fs::write(
            &secret,
            r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Outside secret"}}"#,
        )
        .unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&secret, pdir.join(format!("{UUID_2}.jsonl"))).unwrap();

        std::fs::create_dir(pdir.join(format!("{UUID_3}.jsonl"))).unwrap();

        for bad_name in [
            ".credentials.json",
            "sessions-index.json",
            "not-a-uuid.jsonl",
            &format!("{}.jsonl", UUID_1.to_ascii_uppercase()),
            &format!("agent-{UUID_1}.jsonl"),
            &format!("{UUID_1}.json"),
        ] {
            std::fs::write(
                pdir.join(bad_name),
                r#"{"type":"user","message":{"role":"user","content":"Wrong name"}}"#,
            )
            .unwrap();
        }

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Valid regular file"}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_1);

        #[cfg(unix)]
        {
            let linked_proj = "/tmp/clerse-symlinked-proj";
            std::os::unix::fs::symlink(outside.path(), root.join(cwd_key(linked_proj))).unwrap();
            let linked_file = outside.path().join(format!("{UUID_1}.jsonl"));
            std::fs::write(
                &linked_file,
                r#"{"type":"user","message":{"role":"user","content":"Escaped"}}"#,
            )
            .unwrap();
            assert!(cache.list(&root, Path::new(linked_proj)).is_empty());
        }

        assert!(
            cache
                .list(&root, Path::new("/tmp/does-not-exist-proj"))
                .is_empty()
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_between_two_good_ones_does_not_spoil_list() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_LO,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"First good"}}"#,
            ],
        );
        let mid = write_jsonl(
            &pdir,
            UUID_MID,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T11:00:00.000Z","message":{"role":"user","content":"Unreadable middle"}}"#,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_HI,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T12:00:00.000Z","message":{"role":"user","content":"Second good"}}"#,
            ],
        );

        std::fs::set_permissions(&mid, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore = RestoreMode(mid.clone());
        assert!(std::fs::File::open(&mid).is_err());

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT));
        let ids: Vec<&str> = got.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec![UUID_HI, UUID_LO]);
    }

    #[cfg(unix)]
    #[test]
    fn second_listing_reuses_cache_for_unchanged_file_and_rereads_grown_file() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();
        let file = write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Turn one"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Reply one"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::new();
        let first = cache.list(&root, Path::new(PROJECT));
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].messages, 2);

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore = RestoreMode(file.clone());
        assert!(std::fs::File::open(&file).is_err());

        let second = cache.list(&root, Path::new(PROJECT));
        assert_eq!(second, first);

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        writeln!(
            f,
            r#"{{"type":"user","timestamp":"2026-12-25T10:01:00.000Z","message":{{"role":"user","content":"Turn two"}}}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"type":"assistant","timestamp":"2026-12-25T10:01:05.000Z","message":{{"role":"assistant","content":[{{"type":"text","text":"Reply two"}}]}}}}"#
        )
        .unwrap();
        drop(f);

        let third = cache.list(&root, Path::new(PROJECT));
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].messages, 4);
        assert_eq!(third[0].last_used, ts_ms("2026-12-25T10:01:05.000Z"));

        std::fs::remove_file(&file).unwrap();
        assert!(cache.list(&root, Path::new(PROJECT)).is_empty());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        #[test]
        fn random_cut_and_mixed_bytes_never_panic(
            prefix in prop::collection::vec(any::<u8>(), 0..512),
            cut in 0usize..512,
            suffix in prop::collection::vec(any::<u8>(), 0..512),
        ) {
            let (_guard, root, pdir) = setup_dir();
            let valid = concat!(
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"hello"}}"#,
                "\n",
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"world"}]}}"#,
                "\n",
            ).as_bytes();
            let cut = cut.min(valid.len());
            let mut mixed = Vec::with_capacity(prefix.len() + cut + suffix.len() + 2);
            mixed.extend_from_slice(&prefix);
            mixed.push(b'\n');
            mixed.extend_from_slice(&valid[..cut]);
            mixed.extend_from_slice(&suffix);
            std::fs::write(pdir.join(format!("{UUID_1}.jsonl")), &mixed).unwrap();
            let mut cache = SessionFiles::new();
            let _ = cache.list(&root, Path::new(PROJECT));
        }
    }
}
