use super::session_files::{
    GivenNames, Message, Says, Thread, Typed, entrypoint, open_session, read_rows, timestamp_ms,
    what_it_says, without_paste_tags,
};
use crate::data::store::OurLabels;
use crate::drivers::claude::{
    CliEvent, SessionRow, classify, kept_and_whole, session_events, stopped_by_words,
};
use crate::execution::first_part::first_part;
use clerse_protocol::{
    AttachmentInput, AttachmentKind, Compaction, EndReason, IMAGE_TYPES, NodeContent, Thinking,
    ToolCall, ToolKind, ToolOutput, TurnUsage,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufReader};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SessionRead {
    Messages(SessionMessages),
    AfterNotInChat,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SessionMessages {
    pub name: Option<String>,
    pub grown: Vec<SessionMessage>,
    pub new: Vec<SessionMessage>,
    pub left: Vec<LeftRow>,
    pub something_missing: bool,
    pub read_up_to: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LeftRow {
    pub uuid: Option<String>,
    pub entrypoint: Option<String>,
    pub is_typed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SessionMessage {
    pub uuid: Option<String>,
    pub at: Option<i64>,
    pub entrypoint: Option<String>,
    pub said: SessionSaid,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SessionSaid {
    Person {
        text: String,
        attachments: Vec<AttachmentInput>,
    },
    Reply(Box<SessionReply>),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct SessionReply {
    pub content: NodeContent,
    pub whole_outputs: BTreeMap<String, ToolOutput>,
}

pub(crate) fn read_session_messages(
    transcripts_dir: &Path,
    project_dir: &Path,
    id: &str,
    after: Option<&str>,
) -> io::Result<SessionRead> {
    let file = open_session(transcripts_dir, project_dir, id)?;
    let Reading { names, thread, .. } = read_rows(BufReader::new(file), Reading::add)?;
    let chat = thread.into_chat();
    let known = after.and_then(|uuid| chat.known(uuid));
    if after.is_some() && known.is_none() {
        return Ok(SessionRead::AfterNotInChat);
    }
    let read_up_to = (chat.places.into_iter()).max_by_key(|(_, place)| place.written);
    let is_new = |written: usize| known.is_none_or(|known| written > known);
    let left = (chat.left.into_iter())
        .filter(|row| is_new(row.written))
        .map(|row| LeftRow {
            is_typed: matches!(row.said, Kept::Person { .. }),
            uuid: row.uuid,
            entrypoint: row.entrypoint,
        })
        .collect();
    let (new, grown): (Vec<_>, Vec<_>) = (chat.messages.into_iter())
        .filter(|message| is_new(message.last))
        .partition(|message| is_new(message.first));
    Ok(SessionRead::Messages(SessionMessages {
        name: names.first(),
        grown: grown.into_iter().map(SessionMessage::of).collect(),
        new: new.into_iter().map(SessionMessage::of).collect(),
        left,
        something_missing: chat.gaps.into_iter().any(is_new),
        read_up_to: read_up_to.map(|(uuid, _)| uuid),
    }))
}

#[derive(Default)]
struct Reading {
    names: GivenNames,
    thread: Thread<KeptRow>,
    edits: Edits,
}

impl Reading {
    fn add(&mut self, row: SessionRow) {
        self.names.add(&row);
        let mut results = None;
        self.thread.add(&row, what_it_says(&row), |says| KeptRow {
            uuid: row.uuid.as_str().map(str::to_owned),
            written: row.written,
            at: timestamp_ms(&row.timestamp),
            entrypoint: entrypoint(&row),
            said: self.edits.said(&row, says, &mut results),
        });
    }
}

#[derive(Clone)]
struct KeptRow {
    uuid: Option<String>,
    written: usize,
    at: Option<i64>,
    entrypoint: Option<String>,
    said: Kept,
}

#[derive(Clone)]
enum Kept {
    Person {
        text: String,
        attachments: Vec<AttachmentInput>,
    },
    Answer {
        message: Option<String>,
        usage: Option<TurnUsage>,
        thought_ms: i64,
        events: Vec<CliEvent>,
    },
    ApiError {
        status: Option<u16>,
        text: String,
    },
    Compacted(Compaction),
    Interrupted,
    Results(Vec<CliEvent>),
}

#[derive(Default)]
struct Edits(HashMap<String, Value>);

impl Edits {
    fn said(&mut self, row: &SessionRow, says: Says, results: &mut Option<Vec<CliEvent>>) -> Kept {
        match says {
            Says::Compacted => Kept::Compacted(compaction(row)),
            Says::Interrupted => Kept::Interrupted,
            Says::Person(parts) => Kept::typed(parts),
            Says::Results(mine) => {
                let all = results.get_or_insert_with(|| self.results(row));
                let is_mine = |result: &CliEvent| {
                    call_of(result).is_some_and(|id| mine.iter().any(|result| result.call == id))
                };
                let (mine, others) = std::mem::take(all).into_iter().partition(is_mine);
                *all = others;
                Kept::Results(mine)
            }
            Says::Reply { .. } if row.is_api_error_message == true => Kept::ApiError {
                status: (row.api_error_status.as_u64()).and_then(|n| u16::try_from(n).ok()),
                text: spoken(session_events(row)),
            },
            Says::Reply { message, .. } => {
                let events = session_events(row);
                self.0.extend(events.iter().filter_map(edit));
                Kept::Answer {
                    message: message.map(str::to_owned),
                    usage: TurnUsage::from_cli_usage(&row.message["usage"]),
                    thought_ms: millis(&row.thinking_duration_ms),
                    events,
                }
            }
        }
    }

    fn results(&self, row: &SessionRow) -> Vec<CliEvent> {
        let mut results = session_events(row);
        let is_only = results.len() == 1;
        let mut edits = results.iter().filter(|result| match result {
            CliEvent::ToolResult {
                tool_use_id,
                is_error: false,
                files,
                ..
            } => (self.0.get(tool_use_id).zip(files.first()))
                .is_some_and(|(path, file)| is_only || *path == *file.path),
            _ => false,
        });
        let edit = match (edits.next(), edits.next()) {
            (Some(edit), None) => call_of(edit).map(str::to_owned),
            _ => None,
        };
        for result in &mut results {
            if let CliEvent::ToolResult {
                tool_use_id, files, ..
            } = result
                && edit.as_ref() != Some(tool_use_id)
            {
                files.clear();
            }
        }
        results
    }
}

fn edit(event: &CliEvent) -> Option<(String, Value)> {
    match event {
        CliEvent::ToolUse {
            id,
            kind: ToolKind::Edit,
            input,
            ..
        } => {
            let path = input.get("file_path").or(input.get("notebook_path"));
            Some((id.clone(), path.cloned().unwrap_or_default()))
        }
        _ => None,
    }
}

impl Kept {
    fn typed(parts: Vec<Typed>) -> Self {
        let (text, attachments) = typed(parts);
        Self::Person { text, attachments }
    }
}

pub(super) fn typed(parts: Vec<Typed>) -> (String, Vec<AttachmentInput>) {
    let mut texts = vec![];
    let mut attachments = vec![];
    for part in parts {
        match part {
            Typed::Text(text) => texts.push(without_paste_tags(text)),
            Typed::Command(text) => texts.push(without_paste_tags(&text)),
            Typed::Attachment(block) => match picture(block, attachments.len() + 1) {
                Some(picture) => attachments.push(picture),
                None => {
                    let kind = block["type"].as_str().unwrap_or("attachment");
                    texts.push(format!("[{kind}]"));
                }
            },
        }
    }
    (texts.join("\n\n"), attachments)
}

fn compaction(row: &SessionRow) -> Compaction {
    let about = &row.compact_metadata;
    let finished_at = timestamp_ms(&row.timestamp).unwrap_or(0);
    Compaction {
        started_at: finished_at.saturating_sub(millis(&about["durationMs"])),
        finished_at: Some(finished_at),
        before_tokens: about["preTokens"].as_u64(),
        after_tokens: about["postTokens"].as_u64(),
        ..Default::default()
    }
}

fn millis(duration: &Value) -> i64 {
    let duration = duration.as_u64().unwrap_or(0);
    i64::try_from(duration).unwrap_or(0)
}

fn spoken(events: Vec<CliEvent>) -> String {
    let texts = events.into_iter().filter_map(|event| match event {
        CliEvent::AssistantText(text) => Some(text),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n\n")
}

fn picture(block: &Value, number: usize) -> Option<AttachmentInput> {
    let source = &block["source"];
    let media_type = source["media_type"].as_str()?;
    let is_picture = source["type"] == "base64" && IMAGE_TYPES.contains(&media_type);
    is_picture.then_some(AttachmentInput {
        kind: AttachmentKind::Image,
        name: format!("Image {number}"),
        media_type: Some(media_type.to_owned()),
        data: source["data"].as_str()?.to_owned(),
        upload: None,
    })
}

impl SessionMessage {
    pub(crate) fn is_foreign(&self, ours: &OurLabels) -> bool {
        !ours.has(self.entrypoint.as_deref())
    }

    fn of(message: Message<KeptRow>) -> Self {
        let is_said = |row: &&KeptRow| !matches!(row.said, Kept::Compacted(_) | Kept::Interrupted);
        let newest = message.rows.iter().max_by_key(|row| row.written);
        let mut said = message.rows.iter().filter(is_said);
        Self {
            uuid: newest.and_then(|row| row.uuid.clone()),
            at: said.clone().find_map(|row| row.at),
            entrypoint: said.find_map(|row| row.entrypoint.clone()),
            said: SessionSaid::of(message.rows),
        }
    }
}

impl SessionSaid {
    fn of(rows: Vec<KeptRow>) -> Self {
        let mut reply = SessionReply::default();
        let mut usage = HashMap::new();
        let mut last_results = vec![];
        for KeptRow { at, said, .. } in rows {
            let now = at.max(reply.content.finished_at);
            match said {
                Kept::Person { text, attachments } => return Self::Person { text, attachments },
                Kept::Answer {
                    message,
                    usage: used,
                    thought_ms,
                    events,
                } => {
                    usage.extend(used.map(|used| (message, used)));
                    let content = &mut reply.content;
                    (content.end, content.api_status, content.error) = (None, None, None);
                    last_results.clear();
                    for event in events {
                        reply.add(event, now, thought_ms);
                    }
                }
                Kept::ApiError { status, text } => {
                    reply.content.end = Some(classify(true, status, &text));
                    reply.content.api_status = status;
                    reply.content.error = Some(text);
                }
                Kept::Compacted(compaction) => {
                    reply.compact(compaction);
                    continue;
                }
                Kept::Interrupted => {
                    reply.interrupt(&last_results);
                    continue;
                }
                Kept::Results(events) => {
                    last_results.extend(events.iter().filter_map(call_of).map(str::to_owned));
                    for event in events {
                        reply.add(event, now, 0);
                    }
                }
            }
            reply.content.finished_at = now;
        }
        reply.content.usage = usage.into_values().reduce(sum);
        Self::Reply(Box::new(reply))
    }
}

fn length(of: usize) -> u32 {
    u32::try_from(of).unwrap_or(u32::MAX)
}

fn sum(a: TurnUsage, b: TurnUsage) -> TurnUsage {
    let sum = |of: fn(&TurnUsage) -> u64| of(&a).saturating_add(of(&b));
    TurnUsage {
        input_tokens: sum(|u| u.input_tokens),
        cache_creation_input_tokens: sum(|u| u.cache_creation_input_tokens),
        cache_read_input_tokens: sum(|u| u.cache_read_input_tokens),
        output_tokens: sum(|u| u.output_tokens),
    }
}

fn call_of(result: &CliEvent) -> Option<&str> {
    match result {
        CliEvent::ToolResult { tool_use_id, .. } => Some(tool_use_id),
        _ => None,
    }
}

impl SessionReply {
    fn interrupt(&mut self, last_results: &[String]) {
        let content = &mut self.content;
        content.end = Some(EndReason::Cancelled);
        content.error = Some("cancelled".into());
        for call in (content.tools.iter_mut()).filter(|call| last_results.contains(&call.id)) {
            let result = call.result.as_deref().filter(|_| call.is_error);
            if let Some(stopped) = result.and_then(stopped_by_words) {
                call.stopped = Some(stopped);
                call.result = Some(String::new());
            }
        }
    }

    fn compact(&mut self, compaction: Compaction) {
        let content = &mut self.content;
        content.context_tokens = None;
        content.compactions.push(Compaction {
            text_offset: length(content.text.len()),
            tools_before: length(content.tools.len()),
            ..compaction
        });
    }

    fn add(&mut self, event: CliEvent, now: Option<i64>, thought_ms: i64) {
        let content = &mut self.content;
        let text_offset = length(content.text.len());
        match event {
            CliEvent::AssistantModel(model) => content.model = Some(model),
            CliEvent::Filled(tokens) => content.context_tokens = Some(tokens),
            CliEvent::AssistantText(text) => {
                if !content.text.is_empty() {
                    content.text.push_str("\n\n");
                }
                content.text.push_str(&text);
            }
            CliEvent::AssistantThinking(text) => content.thinking.push(Thinking {
                text,
                text_offset,
                tools_before: length(content.tools.len()),
                started_at: now.map_or(0, |now| now.saturating_sub(thought_ms)),
                finished_at: now,
            }),
            CliEvent::ToolUse {
                id,
                name,
                kind,
                input,
            } => content.tools.push(ToolCall {
                id,
                name,
                kind,
                input,
                started_at: now,
                text_offset: Some(text_offset),
                ..Default::default()
            }),
            CliEvent::ToolResult {
                tool_use_id,
                content: output,
                is_error,
                stopped,
                files,
            } => {
                let calls = &mut content.tools;
                let Some(call) = calls.iter_mut().rfind(|call| call.id == tool_use_id) else {
                    return;
                };
                let (output, whole) = kept_and_whole(output, call.kind == ToolKind::Command);
                let edit = first_part(if is_error { vec![] } else { files });
                call.has_more = whole.is_some() || edit.whole.is_some();
                if call.has_more {
                    let whole = ToolOutput {
                        text: whole.unwrap_or_else(|| output.clone()),
                        files: edit.whole.unwrap_or_default(),
                    };
                    self.whole_outputs.insert(tool_use_id, whole);
                }
                call.result = Some(output);
                call.is_error = is_error;
                call.stopped = stopped;
                call.files = edit.sent;
                call.finished_at = now;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::features::session_files::SessionFiles;
    use crate::features::session_messages::{
        SessionMessage, SessionMessages, SessionRead, SessionReply, SessionSaid,
        read_session_messages,
    };
    use crate::features::transcripts::cwd_key;
    use clerse_protocol::{
        AttachmentInput, AttachmentKind, Compaction, EndReason, ToolKind, ToolStop, TurnUsage,
    };
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    const ID: &str = "11111111-1111-4111-8111-111111111111";
    const PROJECT: &str = "/tmp/clerse-session-messages-proj";

    struct Session {
        _guard: tempfile::TempDir,
        root: PathBuf,
        file: PathBuf,
    }

    impl Session {
        fn of_bytes(bytes: &[u8]) -> Self {
            let guard = tempfile::tempdir().unwrap();
            let root = guard.path().canonicalize().unwrap();
            let folder = root.join(cwd_key(PROJECT));
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join(format!("{ID}.jsonl"));
            std::fs::write(&file, bytes).unwrap();
            Self {
                _guard: guard,
                root,
                file,
            }
        }

        fn of(rows: &[Value]) -> Self {
            Self::of_bytes(lines(rows).as_bytes())
        }

        fn listed(&self) -> usize {
            let listed = SessionFiles::default()
                .list(&self.root, Path::new(PROJECT), &|| false)
                .unwrap();
            listed.first().map_or(0, |s| s.messages as usize)
        }

        fn after(&self, uuid: &str) -> SessionRead {
            read_session_messages(&self.root, Path::new(PROJECT), ID, Some(uuid)).unwrap()
        }

        fn read(&self) -> SessionMessages {
            let read = read_session_messages(&self.root, Path::new(PROJECT), ID, None).unwrap();
            let SessionRead::Messages(read) = read else {
                panic!("a whole session is always found");
            };
            assert_eq!(read.new.len(), self.listed(), "the number in the list");
            assert_eq!(read.grown, []);
            read
        }

        fn read_to_its_mark(&self) {
            let read = self.read();
            if let Some(mark) = &read.read_up_to {
                let SessionRead::Messages(again) = self.after(mark) else {
                    panic!("{mark} is in the chat");
                };
                for message in again.grown.iter().chain(&again.new) {
                    assert_eq!(
                        message.uuid, None,
                        "only a row without a uuid is told again"
                    );
                    assert!(read.new.contains(message));
                }
            }
        }

        fn read_whole(&self) -> Vec<SessionMessage> {
            let read = self.read();
            assert!(!read.something_missing);
            read.new
        }
    }

    fn lines(rows: &[Value]) -> String {
        rows.iter().map(|row| format!("{row}\n")).collect()
    }

    fn row(kind: &str, uuid: &str, parent: Option<&str>, more: Value) -> Value {
        let second = uuid.bytes().map(u32::from).sum::<u32>() % 60;
        let mut row = json!({
            "type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
            "timestamp": format!("2026-12-25T10:00:{second:02}.000Z"),
        });
        let more = more.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(more);
        row
    }

    fn typed(uuid: &str, parent: Option<&str>, content: impl Into<Value>) -> Value {
        let message = json!({"role": "user", "content": content.into()});
        row("user", uuid, parent, json!({ "message": message }))
    }

    fn answer(uuid: &str, parent: &str, message: &str, block: Value) -> Value {
        let message = json!({
            "id": message, "role": "assistant", "model": "claude-opus-5-6", "content": [block],
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 100, "output_tokens": 5},
        });
        let more = json!({ "message": message });
        row("assistant", uuid, Some(parent), more)
    }

    fn says(uuid: &str, parent: &str, message: &str, text: &str) -> Value {
        answer(uuid, parent, message, json!({"type": "text", "text": text}))
    }

    fn calls(uuid: &str, parent: &str, message: &str, call: &str, name: &str) -> Value {
        let block = json!({"type": "tool_use", "id": call, "name": name, "input": {"n": call}});
        answer(uuid, parent, message, block)
    }

    fn gives(uuid: &str, parent: &str, call: &str, output: &str) -> Value {
        let block = json!({"type": "tool_result", "tool_use_id": call, "content": output});
        typed(uuid, Some(parent), json!([block]))
    }

    fn queued(uuid: &str, parent: &str, mode: &str, prompt: &str) -> Value {
        let attachment = json!({
            "type": "queued_command", "commandMode": mode,
            "prompt": [{"type": "text", "text": prompt}],
        });
        let more = json!({ "attachment": attachment });
        row("attachment", uuid, Some(parent), more)
    }

    fn answered_by_the_cli(uuid: &str, parent: &str, text: &str) -> Value {
        let mut row = says(uuid, parent, uuid, text);
        row["isApiErrorMessage"] = json!(false);
        row["message"]["model"] = json!("<synthetic>");
        row["message"]["usage"] = json!({"input_tokens": 0, "output_tokens": 0});
        row
    }

    const REFUSED: &str = "The user doesn't want to proceed with this tool use. The tool use was \
        rejected (eg. if it was a file edit, the new_string was NOT written to the file).";

    fn rejects(uuid: &str, parent: &str, call: &str, text: &str) -> Value {
        let mut row = gives(uuid, parent, call, text);
        row["message"]["content"][0]["is_error"] = json!(true);
        row["toolUseResult"] = json!("User rejected tool use");
        row
    }

    fn stop(uuid: &str, parent: &str) -> Value {
        let marker = "[Request interrupted by user for tool use]";
        typed(
            uuid,
            Some(parent),
            json!([{"type": "text", "text": marker}]),
        )
    }

    fn on_time(mut row: Value, time: &str) -> Value {
        row["timestamp"] = json!(format!("2026-12-25T{time}Z"));
        row
    }

    fn ms(time: &str) -> i64 {
        let time: jiff::Timestamp = format!("2026-12-25T{time}Z").parse().unwrap();
        time.as_millisecond()
    }

    fn compacted(uuid: &str, parent: &str) -> [Value; 2] {
        let more = json!({
            "subtype": "compact_boundary", "logicalParentUuid": parent,
            "compactMetadata": {"preTokens": 366_726, "postTokens": 8611, "durationMs": 55_000},
        });
        let boundary = on_time(row("system", uuid, None, more), "11:01:00");
        let words = "This session goes on from an earlier one";
        let mut summary = typed(&format!("{uuid}-summary"), Some(uuid), words);
        summary["isCompactSummary"] = json!(true);
        [boundary, on_time(summary, "11:01:00")]
    }

    fn compaction(text_offset: u32, tools_before: u32) -> Compaction {
        Compaction {
            text_offset,
            tools_before,
            started_at: ms("11:00:05"),
            finished_at: Some(ms("11:01:00")),
            failed: false,
            before_tokens: Some(366_726),
            after_tokens: Some(8611),
        }
    }

    fn at(uuid: &str) -> i64 {
        let time = row("user", uuid, None, json!({}))["timestamp"].clone();
        let time: jiff::Timestamp = time.as_str().unwrap().parse().unwrap();
        time.as_millisecond()
    }

    fn reply(message: &SessionMessage) -> &SessionReply {
        match &message.said {
            SessionSaid::Reply(reply) => reply,
            SessionSaid::Person { text, .. } => panic!("the person said {text:?}"),
        }
    }

    fn shown(messages: &[SessionMessage]) -> Vec<(&str, String)> {
        let one = |m: &SessionMessage| match &m.said {
            SessionSaid::Person { text, .. } => format!("> {text}"),
            SessionSaid::Reply(reply) => reply.content.text.clone(),
        };
        (messages.iter())
            .map(|m| (m.uuid.as_deref().unwrap(), one(m)))
            .collect()
    }

    fn results(reply: &SessionReply) -> Vec<(&str, Option<&str>)> {
        (reply.content.tools.iter())
            .map(|t| (t.id.as_str(), t.result.as_deref()))
            .collect()
    }

    fn by(program: impl Into<Value>, mut row: Value) -> Value {
        row["entrypoint"] = program.into();
        row
    }

    fn programs(messages: &[SessionMessage]) -> Vec<(&str, Option<&str>)> {
        (messages.iter())
            .map(|m| (m.uuid.as_deref().unwrap(), m.entrypoint.as_deref()))
            .collect()
    }

    #[test]
    fn a_reply_reads_as_one_that_clerse_ran() {
        let thinking = json!({"type": "thinking", "thinking": "Look first."});
        let mut thought = answer("a1", "u1", "m1", thinking);
        thought["thinkingDurationMs"] = json!(1500);
        let mut edited = gives("r2", "a4", "c2", "ok");
        edited["toolUseResult"] = json!({"filePath": "/p/a.rs", "structuredPatch": [
            {"oldStart": 1, "newStart": 1, "oldLines": 1, "newLines": 1, "lines": ["-a", "+b"]}
        ]});
        let mut fixed = says("a5", "r2", "m3", "Fixed.");
        fixed["timestamp"] = json!("2026-12-25T10:01:00.000Z");
        let long = "x".repeat(200_000);
        let session = Session::of(&[
            typed("u1", None, "Fix the parser"),
            thought,
            says("a2", "a1", "m1", "Reading."),
            calls("a3", "a2", "m1", "c1", "Bash"),
            gives("r1", "a3", "c1", &long),
            calls("a4", "r1", "m2", "c2", "Edit"),
            edited,
            fixed,
            typed("u2", Some("a5"), "Thanks"),
        ]);

        let read = session.read_whole();
        assert_eq!(
            shown(&read),
            [
                ("u1", "> Fix the parser".into()),
                ("a5", "Reading.\n\nFixed.".into()),
                ("u2", "> Thanks".into()),
            ]
        );
        assert_eq!((read[0].at, read[1].at), (Some(at("u1")), Some(at("a1"))));

        let SessionReply {
            content,
            whole_outputs,
        } = reply(&read[1]);
        assert_eq!(content.model.as_deref(), Some("claude-opus-5-6"));
        assert_eq!((content.cost_usd, content.session_cost_usd), (None, None));
        assert_eq!(content.context_tokens, Some(115));
        let three_requests = TurnUsage {
            input_tokens: 30,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 300,
            output_tokens: 15,
        };
        assert_eq!(content.usage, Some(three_requests));
        let a_minute_past_ten = "2026-12-25T10:01:00Z".parse::<jiff::Timestamp>().unwrap();
        assert_eq!(
            content.finished_at,
            Some(a_minute_past_ten.as_millisecond())
        );

        let thought = &content.thinking[0];
        assert_eq!(thought.text, "Look first.");
        assert_eq!(thought.finished_at, Some(at("a1")));
        assert_eq!(Some(thought.started_at + 1500), Some(at("a1")));

        let [bash, edit] = &content.tools[..] else {
            panic!("two calls: {:?}", results(reply(&read[1])));
        };
        assert_eq!((bash.kind, bash.text_offset), (ToolKind::Command, Some(8)));
        assert_eq!(
            (bash.started_at, bash.finished_at),
            (Some(at("a3")), Some(at("r1")))
        );
        assert_eq!(bash.input, json!({"n": "c1"}));
        assert!(bash.has_more && bash.result.as_ref().unwrap().len() < long.len());
        assert_eq!(whole_outputs["c1"].text, long);
        assert!(!edit.has_more && !whole_outputs.contains_key("c2"));
        assert_eq!(edit.files[0].path, "/p/a.rs");
        assert_eq!(edit.files[0].hunks[0].lines, ["-a", "+b"]);
    }

    #[test]
    fn a_failed_edit_changed_no_file_and_of_a_big_one_the_whole_is_kept() {
        let edit = |uuid, parent, call, lines: usize| {
            let lines = vec!["+a line of thirty-two bytes, or so"; lines];
            let mut row = gives(uuid, parent, call, "done");
            row["toolUseResult"] = json!({"filePath": "/p/a.rs", "structuredPatch": [
                {"oldStart": 1, "newStart": 1, "lines": lines}
            ]});
            row
        };
        let mut failed = edit("r1", "a1", "c1", 1);
        failed["message"]["content"][0]["is_error"] = json!(true);
        let session = Session::of(&[
            calls("a1", "u0", "m1", "c1", "Edit"),
            failed,
            calls("a2", "r1", "m2", "c2", "Edit"),
            edit("r2", "a2", "c2", 5000),
        ]);
        let read = session.read().new;
        let read = reply(&read[0]);
        let [failed, big] = &read.content.tools[..] else {
            panic!("two calls: {:?}", results(read));
        };
        assert!(failed.is_error && failed.files.is_empty() && !failed.has_more);
        assert!(!big.is_error && big.has_more);
        assert!(big.files[0].cut.is_some() && big.files[0].hunks[0].lines.len() < 5000);
        let whole = &read.whole_outputs["c2"];
        assert_eq!(whole.text, "done");
        assert_eq!(whole.files[0].hunks[0].lines.len(), 5000);
    }

    #[test]
    fn a_missing_time_or_a_clock_set_back_gives_no_time_before_the_start() {
        let mut early = gives("r1", "a1", "c1", "ok");
        early["timestamp"] = json!("2026-12-25T09:00:00.000Z");
        let mut without = says("a2", "r1", "m2", "Done");
        without.as_object_mut().unwrap().remove("timestamp");
        let session = Session::of(&[
            typed("u1", None, "Go"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            early,
            without,
        ]);
        let read = session.read_whole();
        let content = &reply(&read[1]).content;
        assert_eq!(read[1].at, Some(at("a1")));
        assert_eq!(content.tools[0].finished_at, Some(at("a1")));
        assert_eq!(content.finished_at, Some(at("a1")));
    }

    #[test]
    fn an_old_row_that_stands_again_at_the_end_is_read_once_where_it_was_first() {
        let hello = says("a1", "u1", "m1", "Hello");
        let session = Session::of(&[
            typed("u1", None, "Hi"),
            hello.clone(),
            typed("u2", Some("a1"), "And now?"),
            hello,
        ]);
        let said = [("u1", "> Hi"), ("a1", "Hello"), ("u2", "> And now?")];
        assert_eq!(
            shown(&session.read_whole()),
            said.map(|(uuid, text)| (uuid, text.to_owned()))
        );
    }

    #[test]
    fn tools_that_ran_side_by_side_all_have_their_results() {
        let session = Session::of(&[
            typed("u1", None, "Read three files"),
            calls("a1", "u1", "m1", "c1", "Read"),
            calls("a2", "a1", "m1", "c2", "Read"),
            gives("r1", "a1", "c1", "one"),
            calls("a3", "a1", "m1", "c3", "Read"),
            gives("r3", "a3", "c3", "three"),
            gives("r2", "a2", "c2", "two"),
            says("a4", "r2", "m2", "Done"),
        ]);
        let read = session.read_whole();
        assert_eq!(read.len(), 2);
        assert_eq!(
            results(reply(&read[1])),
            [
                ("c1", Some("one")),
                ("c2", Some("two")),
                ("c3", Some("three"))
            ]
        );
        assert_eq!(reply(&read[1]).content.text, "Done");
    }

    #[test]
    fn a_row_with_several_results_gives_each_to_its_call() {
        let mut both = gives("r1", "a2", "unknown", "?");
        let more = gives("r1", "a2", "c1", "one")["message"]["content"][0].clone();
        let last = gives("r1", "a2", "c2", "two")["message"]["content"][0].clone();
        let blocks = both["message"]["content"].as_array_mut().unwrap();
        blocks.extend([more, last]);
        let session = Session::of(&[
            typed("u1", None, "Read two files"),
            calls("a1", "u1", "m1", "c1", "Read"),
            calls("a2", "a1", "m1", "c2", "Read"),
            both,
        ]);
        let read = session.read_whole();
        assert_eq!(
            results(reply(&read[1])),
            [("c1", Some("one")), ("c2", Some("two"))]
        );
    }

    #[test]
    fn after_a_rewind_only_the_newest_line_counts() {
        let session = Session::of(&[
            typed("u1", None, "Start"),
            says("a1", "u1", "m1", "Started"),
            typed("u2", Some("a1"), "The wrong way"),
            calls("a2", "u2", "m2", "c2", "Bash"),
            gives("r2", "a2", "c2", "wrong"),
            says("a3", "r2", "m3", "Went wrong"),
            typed("u3", Some("a1"), "The right way"),
            says("a4", "u3", "m4", "Went right"),
        ]);
        let read = session.read_whole();
        let texts: Vec<String> = shown(&read).into_iter().map(|(_, text)| text).collect();
        assert_eq!(
            texts,
            ["> Start", "Started", "> The right way", "Went right"]
        );

        let first_again = Session::of(&[
            typed("u1", None, "First try"),
            says("a1", "u1", "m1", "No"),
            typed("u2", None, "Second try"),
        ]);
        assert_eq!(
            shown(&first_again.read_whole()),
            [("u2", "> Second try".into())]
        );
    }

    #[test]
    fn what_was_said_before_a_compaction_still_belongs_to_the_chat() {
        let more = json!({"subtype": "compact_boundary", "logicalParentUuid": "a1"});
        let mut summary = typed("s1", Some("b1"), "This session goes on from an earlier one");
        summary["isCompactSummary"] = json!(true);
        let session = Session::of(&[
            typed("u1", None, "Before"),
            says("a1", "u1", "m1", "Was said"),
            row("system", "b1", None, more),
            summary,
            typed("u2", Some("s1"), "After"),
            says("a2", "u2", "m2", "Goes on"),
        ]);
        assert_eq!(
            shown(&session.read_whole()),
            [
                ("u1", "> Before".into()),
                ("b1", "Was said".into()),
                ("u2", "> After".into()),
                ("a2", "Goes on".into()),
            ]
        );
    }

    #[test]
    fn a_message_typed_into_a_running_reply_stands_where_it_was_typed() {
        let session = Session::of(&[
            typed("u1", None, "Fix it"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            gives("r1", "a1", "c1", "ok"),
            queued("q1", "r1", "prompt", "And test it"),
            queued("q2", "q1", "task-notification", "A build is over"),
            says("a2", "q2", "m2", "Both done"),
        ]);
        let read = session.read_whole();
        assert_eq!(
            shown(&read),
            [
                ("u1", "> Fix it".into()),
                ("r1", String::new()),
                ("q1", "> And test it".into()),
                ("a2", "Both done".into()),
            ]
        );
        assert_eq!(results(reply(&read[1])), [("c1", Some("ok"))]);
    }

    #[test]
    fn a_command_and_a_paste_read_as_they_were_typed() {
        let command = "<command-message>review</command-message>\n\
            <command-name>/review</command-name>\n<command-args>src/lib.rs</command-args>";
        let paste = "Why?\n\n<pasted_content id=\"2daa\">\nerror: no foo\n\
            </pasted_content id=\"2daa\">\n";
        let session = Session::of(&[
            typed("u1", None, command),
            typed(
                "o1",
                Some("u1"),
                "<local-command-stdout>ok</local-command-stdout>",
            ),
            typed("u2", Some("o1"), "<command-name>/model</command-name>\n"),
            typed("u3", Some("u2"), paste),
        ]);
        assert_eq!(
            shown(&session.read_whole()),
            [
                ("u1", "> /review src/lib.rs".into()),
                ("u2", "> /model".into()),
                ("u3", "> Why?\n\nerror: no foo\n".into()),
            ]
        );
    }

    #[test]
    fn a_picture_comes_with_its_message() {
        let source = json!({"type": "base64", "media_type": "image/png", "data": "AAAA"});
        let pdf = json!({"type": "base64", "media_type": "application/pdf", "data": "BBBB"});
        let session = Session::of(&[
            typed(
                "u1",
                None,
                json!([
                    {"type": "text", "text": "<ide_opened_file>a.rs</ide_opened_file>"},
                    {"type": "text", "text": "What is this?"},
                    {"type": "image", "source": source},
                ]),
            ),
            typed(
                "u2",
                Some("u1"),
                json!([{"type": "image", "source": source}]),
            ),
            typed(
                "u3",
                Some("u2"),
                json!([{"type": "document", "source": pdf}]),
            ),
        ]);
        let picture = AttachmentInput {
            kind: AttachmentKind::Image,
            name: "Image 1".into(),
            media_type: Some("image/png".into()),
            data: "AAAA".into(),
            upload: None,
        };
        let said: Vec<SessionSaid> = (session.read_whole().into_iter()).map(|m| m.said).collect();
        let person = |text: &str, attachments| SessionSaid::Person {
            text: text.into(),
            attachments,
        };
        assert_eq!(
            said,
            [
                person("What is this?", vec![picture.clone()]),
                person("", vec![picture]),
                person("[document]", vec![]),
            ]
        );
    }

    #[test]
    fn rows_of_subagents_and_unknown_rows_are_no_part_of_the_chat() {
        let mut task = typed("s1", None, "Look around");
        task["isSidechain"] = json!(true);
        let mut found = says("s2", "s1", "m9", "Found it");
        found["isSidechain"] = json!(true);
        let session = Session::of(&[
            json!({"type": "session-owner", "accountUuid": "secret"}),
            typed("u1", None, "Search"),
            row("progress", "p1", Some("u1"), json!({"data": {}})),
            calls("a1", "p1", "m1", "c1", "Agent"),
            task,
            found,
            gives("r1", "a1", "c1", "Found it"),
            json!({"type": "future", "message": {"content": [{"type": "text", "text": "?"}]}}),
            says("a2", "r1", "m2", "It is there"),
            row("future", "f1", None, json!({"message": {"content": "?"}})),
        ]);
        let read = session.read_whole();
        assert_eq!(
            shown(&read),
            [("u1", "> Search".into()), ("a2", "It is there".into()),]
        );
        assert_eq!(results(reply(&read[1])), [("c1", Some("Found it"))]);
    }

    #[test]
    fn the_rows_that_name_a_session_are_no_part_of_the_chat() {
        let id = "6f1c1a52-0000-4000-8000-000000000001";
        let title = json!({"type": "custom-title", "customTitle": "br-One", "sessionId": id});
        let agent = json!({"type": "agent-name", "agentName": "br-One", "sessionId": id});
        let [asked, said] = [typed("u1", None, "Hi"), says("a1", "u1", "m1", "Hello")];
        let next = typed("u2", Some("a1"), "And now?");
        let without = Session::of(&[asked.clone(), said.clone(), next.clone()]).read_whole();
        let with = [
            title.clone(),
            asked,
            title.clone(),
            agent.clone(),
            said,
            title,
            agent,
            next,
        ];
        assert_eq!(Session::of(&with).read_whole(), without);
        assert_eq!(without.len(), 3);
    }

    #[test]
    fn an_error_of_the_api_is_no_text_of_the_reply() {
        let mut failed = answered_by_the_cli("a1", "u1", "API Error: 529 Overloaded");
        failed["isApiErrorMessage"] = json!(true);
        failed["apiErrorStatus"] = json!(529);
        let mut rows = vec![typed("u1", None, "Hi"), failed];
        let read = Session::of(&rows).read_whole();
        let content = &reply(&read[1]).content;
        assert_eq!(content.error.as_deref(), Some("API Error: 529 Overloaded"));
        assert_eq!((content.text.as_str(), &content.model), ("", &None));
        assert_eq!((content.usage, content.context_tokens), (None, None));
        assert_eq!(
            (content.end, content.api_status),
            (Some(EndReason::Overloaded), Some(529))
        );

        rows.push(says("a2", "a1", "m2", "Hello"));
        let read = Session::of(&rows).read_whole();
        let content = &reply(&read[1]).content;
        assert_eq!((content.text.as_str(), &content.error), ("Hello", &None));
        assert_eq!((content.end, content.api_status), (None, None));
    }

    #[test]
    fn an_error_says_why_the_reply_ended_as_in_a_reply_that_clerse_ran() {
        let limit = "You've hit your 5-hour limit";
        for (text, status, end) in [
            (limit, json!(429), EndReason::RateLimited),
            ("Not logged in", Value::Null, EndReason::Auth),
            ("Connection lost", Value::Null, EndReason::CliError),
        ] {
            let mut failed = answered_by_the_cli("a2", "a1", text);
            failed["isApiErrorMessage"] = json!(true);
            failed["apiErrorStatus"] = status.clone();
            let session = Session::of(&[
                typed("u1", None, "Hi"),
                says("a1", "u1", "m1", "Well"),
                failed,
            ]);
            let read = session.read_whole();
            let content = &reply(&read[1]).content;
            assert_eq!(content.text, "Well");
            assert_eq!(content.error.as_deref(), Some(text));
            assert_eq!(content.end, Some(end), "{text}");
            assert_eq!(json!(content.api_status), status);
        }
    }

    #[test]
    fn what_the_cli_writes_when_a_session_goes_on_is_no_part_of_the_reply() {
        let filler = "No response requested.";
        let session = Session::of(&[
            on_time(typed("u1", None, "Fix it"), "10:00:00"),
            on_time(calls("a1", "u1", "m1", "c1", "Bash"), "10:00:01"),
            on_time(gives("r1", "a1", "c1", "ok"), "10:00:02"),
            on_time(answered_by_the_cli("n1", "r1", filler), "10:22:00"),
            on_time(typed("u2", Some("n1"), "Go on"), "10:22:00"),
            on_time(says("a2", "u2", "m2", filler), "10:22:05"),
            on_time(typed("u3", Some("a2"), "/model"), "10:23:00"),
            on_time(answered_by_the_cli("n2", "u3", "Current model"), "10:23:00"),
        ]);
        let read = session.read_whole();
        assert_eq!(
            shown(&read),
            [
                ("u1", "> Fix it".into()),
                ("r1", String::new()),
                ("u2", "> Go on".into()),
                ("a2", filler.into()),
                ("u3", "> /model".into()),
                ("n2", "Current model".into()),
            ]
        );
        assert_eq!(reply(&read[1]).content.finished_at, Some(ms("10:00:02")));

        let mut failed = answered_by_the_cli("a1", "u1", "API Error");
        failed["isApiErrorMessage"] = json!(true);
        let rows = [
            typed("u1", None, "Hi"),
            failed,
            answered_by_the_cli("n1", "a1", filler),
            typed("u2", Some("n1"), "Go on"),
        ];
        let read = Session::of(&rows).read_whole();
        let error = reply(&read[1]).content.error.as_deref();
        assert_eq!((read.len(), error), (3, Some("API Error")));
        let unanswered = [
            rows[0].clone(),
            answered_by_the_cli("n1", "u1", filler),
            rows[3].clone(),
        ];
        assert_eq!(Session::of(&unanswered).read_whole().len(), 2);
    }

    #[test]
    fn a_compaction_stands_in_the_reply_where_it_happened() {
        let [boundary, summary] = compacted("b1", "r1");
        let mut rows = vec![
            on_time(typed("u1", None, "Fix it"), "11:00:00"),
            on_time(says("a0", "u1", "m0", "Reading."), "11:00:01"),
            on_time(calls("a1", "a0", "m1", "c1", "Bash"), "11:00:02"),
            on_time(gives("r1", "a1", "c1", "ok"), "11:00:03"),
            boundary,
            summary,
        ];
        let read = Session::of(&rows).read_whole();
        let content = &reply(&read[1]).content;
        assert_eq!(content.compactions, [compaction(8, 1)]);
        assert_eq!(content.context_tokens, None);
        assert_eq!(content.finished_at, Some(ms("11:00:03")));
        assert_eq!(read[1].uuid.as_deref(), Some("b1"));

        rows.push(on_time(says("a2", "b1-summary", "m2", "Done"), "11:01:09"));
        let read = Session::of(&rows).read_whole();
        assert_eq!(read.len(), 2);
        let content = &reply(&read[1]).content;
        assert_eq!(content.text, "Reading.\n\nDone");
        assert_eq!(content.compactions, [compaction(8, 1)]);
        assert_eq!(content.context_tokens, Some(115));
        assert_eq!(content.finished_at, Some(ms("11:01:09")));
    }

    #[test]
    fn a_compaction_before_the_first_answer_stands_at_the_start_of_that_reply() {
        let [boundary, summary] = compacted("b1", "u1");
        let session = Session::of(&[
            on_time(typed("u1", None, "/compact"), "11:00:00"),
            boundary,
            summary,
            on_time(typed("u2", Some("b1-summary"), "Go on"), "11:02:00"),
            on_time(says("a1", "u2", "m1", "Done"), "11:02:05"),
            on_time(says("a2", "a1", "m2", "Really"), "11:02:06"),
        ]);
        let is_right = |message: &SessionMessage| {
            assert_eq!(message.at, Some(ms("11:02:05")));
            assert_eq!(reply(message).content.compactions, [compaction(0, 0)]);
        };
        let read = session.read_whole();
        assert_eq!(read.len(), 3);
        is_right(&read[2]);

        let SessionRead::Messages(read) = session.after("u2") else {
            panic!("u2 is in the chat");
        };
        assert_eq!((read.grown.len(), read.new.len()), (0, 1));
        is_right(&read.new[0]);
    }

    #[test]
    fn a_compaction_after_a_known_reply_makes_it_grow() {
        let [boundary, summary] = compacted("b1", "a1");
        let session = Session::of(&[
            on_time(typed("u1", None, "Hi"), "11:00:00"),
            on_time(says("a1", "u1", "m1", "Hello"), "11:00:01"),
            boundary,
            summary,
            on_time(typed("u2", Some("b1-summary"), "Go on"), "11:02:00"),
        ]);
        let SessionRead::Messages(read) = session.after("a1") else {
            panic!("a1 is in the chat");
        };
        assert_eq!(shown(&read.new), [("u2", "> Go on".into())]);
        assert_eq!(shown(&read.grown), [("b1", "Hello".into())]);
        let grown = &reply(&read.grown[0]).content;
        assert_eq!(grown.compactions, [compaction(5, 0)]);
        assert_eq!(grown.finished_at, Some(ms("11:00:01")));
    }

    #[test]
    fn a_cut_line_or_a_missing_parent_leaves_the_rest_readable_and_is_told() {
        let rows = [
            typed("u1", None, "One"),
            says("a1", "u1", "m1", "First"),
            typed("u2", Some("a1"), "Two"),
            says("a2", "u2", "m2", "Second"),
        ];
        let last_cut = lines(&rows[..3]) + &rows[3].to_string()[..40];
        let read = Session::of_bytes(last_cut.as_bytes()).read();
        assert!(read.something_missing);
        assert_eq!(read.new.len(), 3);

        let middle_broken = [&lines(&rows[..1]), "{no json\n", &lines(&rows[2..])].concat();
        let read = Session::of_bytes(middle_broken.as_bytes()).read();
        assert!(read.something_missing);
        assert_eq!(
            shown(&read.new),
            [
                ("u1", "> One".into()),
                ("u2", "> Two".into()),
                ("a2", "Second".into()),
            ]
        );

        let read = Session::of(&[rows[0].clone(), rows[2].clone()]).read();
        assert!(read.something_missing);
        assert_eq!(read.new.len(), 2);

        let itself = Session::of(&[rows[0].clone(), typed("u2", Some("u2"), "Two")]).read();
        assert!(itself.something_missing);
        assert_eq!(itself.new.len(), 2);
    }

    #[test]
    fn half_an_emoji_does_not_cost_the_message() {
        let row = lines(&[typed("u1", None, "Cut @@ here")]);
        let half = row.replace("@@", "\\ud83d").into_bytes();
        let foreign = row.replace("@@", "\u{1}").into_bytes();
        let foreign = foreign.into_iter().map(|b| if b == 1 { 0xff } else { b });
        for bytes in [half, foreign.collect()] {
            let read = Session::of_bytes(&bytes).read();
            assert_eq!(shown(&read.new), [("u1", "> Cut \u{fffd} here".into())]);
            assert!(read.something_missing, "a letter of the prompt is lost");
        }

        let rows = [
            typed("u1", None, "Hi"),
            typed("u2", Some("u1"), "Gone @@"),
            typed("u3", Some("u1"), "Right"),
        ];
        let gone = lines(&rows).replace("@@", "\\ud83d");
        assert_eq!(Session::of_bytes(gone.as_bytes()).read_whole().len(), 2);
    }

    #[test]
    fn a_late_result_does_not_hide_what_was_typed_before_it() {
        let rows = [
            typed("u1", None, "Fix it"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            calls("a2", "a1", "m1", "c2", "Bash"),
            calls("a3", "a2", "m1", "c3", "Bash"),
            gives("r1", "a1", "c1", "one"),
            queued("q1", "r1", "prompt", "And test it"),
            gives("r2", "a2", "c2", "two"),
            calls("b1", "q1", "m2", "d1", "Bash"),
            calls("b2", "b1", "m2", "d2", "Bash"),
            gives("s1", "b1", "d1", "four"),
            queued("q2", "s1", "prompt", "And push it"),
            gives("s2", "b2", "d2", "five"),
            gives("r3", "a3", "c3", "three"),
        ];
        let first = Session::of(&rows[..7]);
        assert_eq!(
            shown(&first.read_whole()),
            [
                ("u1", "> Fix it".into()),
                ("r2", String::new()),
                ("q1", "> And test it".into()),
            ]
        );
        assert_ne!(first.after("q1"), SessionRead::AfterNotInChat);

        let mut answered = rows[..5].to_vec();
        answered.extend([says("b1", "r1", "m2", "Done"), rows[6].clone()]);
        let read = Session::of(&answered).read_whole();
        assert_eq!(reply(&read[1]).content.text, "Done");

        let read = Session::of(&rows).read_whole();
        assert_eq!(read.len(), 5);
        assert_eq!(shown(&read)[4], ("q2", "> And push it".into()));
        let one = [
            ("c1", Some("one")),
            ("c2", Some("two")),
            ("c3", Some("three")),
        ];
        assert_eq!(results(reply(&read[1])), one);
        let two = [("d1", Some("four")), ("d2", Some("five"))];
        assert_eq!(results(reply(&read[3])), two);
    }

    fn typed_before_a_late_result(late: Value) -> [Value; 6] {
        [
            typed("u1", None, "Fix it"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            calls("a2", "a1", "m1", "c2", "Bash"),
            gives("r1", "a1", "c1", "one"),
            queued("q1", "r1", "prompt", "And test it"),
            late,
        ]
    }

    #[test]
    fn what_was_typed_before_a_late_result_stays_however_the_chat_goes_on() {
        let rows = typed_before_a_late_result(gives("r2", "a2", "c2", "two"));
        for (goes_on, then) in [
            (vec![stop("i1", "r2")], vec![]),
            (
                vec![stop("i1", "r2"), typed("u2", Some("i1"), "Go on")],
                vec!["> Go on"],
            ),
            (vec![says("b1", "r2", "m2", "Done")], vec!["Done"]),
            (vec![typed("u2", Some("r2"), "Go on")], vec!["> Go on"]),
        ] {
            let session = Session::of(&[&rows[..], &goes_on].concat());
            let read = session.read_whole();
            let texts: Vec<String> = shown(&read).into_iter().map(|(_, text)| text).collect();
            assert_eq!(
                texts,
                [vec!["> Fix it", "", "> And test it"], then].concat()
            );
            let both = [("c1", Some("one")), ("c2", Some("two"))];
            assert_eq!(results(reply(&read[1])), both);
            assert_ne!(session.after("q1"), SessionRead::AfterNotInChat);
        }
    }

    #[test]
    fn a_late_result_whose_parent_is_lost_is_told() {
        let rows = typed_before_a_late_result(gives("r2", "lost", "c2", "two"));
        let read = Session::of(&rows).read();
        assert_eq!(read.new.len(), 3);
        assert!(read.something_missing);
    }

    #[test]
    fn a_late_result_does_not_bring_in_another_line() {
        let read = Session::of(&[
            typed("u1", None, "Start"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            typed("u2", Some("u1"), "Another way"),
            gives("r1", "a1", "c1", "one"),
            typed("u3", Some("r1"), "Go on"),
        ])
        .read_whole();
        let uuids: Vec<&str> = shown(&read).iter().map(|(uuid, _)| *uuid).collect();
        assert_eq!(uuids, ["u1", "r1", "u3"]);
    }

    #[test]
    fn a_stop_counts_for_the_reply_whose_result_it_hangs_from() {
        let mut rows = typed_before_a_late_result(rejects("r2", "a2", "c2", REFUSED)).to_vec();
        let skipped = json!({"attachment": {"type": "date"}});
        rows.push(row("attachment", "x1", Some("r2"), skipped));
        let without_q1 = [&rows[..4], &rows[5..]].concat();
        for (rows, messages) in [(rows, 3), (without_q1, 2)] {
            for hangs_from in ["r2", "x1"] {
                let read = Session::of(&[&rows[..], &[stop("i1", hangs_from)]].concat());
                let read = read.read_whole();
                assert_eq!(read.len(), messages);
                let content = &reply(&read[1]).content;
                assert_eq!(content.end, Some(EndReason::Cancelled));
                assert_eq!(content.error.as_deref(), Some("cancelled"));
                assert_eq!(content.tools[0].stopped, None);
                let stopped = &content.tools[1];
                assert_eq!(stopped.stopped, Some(ToolStop::BeforeRun));
                assert_eq!(stopped.result.as_deref(), Some(""));
            }
        }
    }

    #[test]
    fn what_is_typed_in_the_row_of_a_stop_costs_no_reply() {
        let source = json!({"type": "base64", "media_type": "image/png", "data": "QUJD"});
        for (block, text, pictures) in [
            (json!({"type": "text", "text": "Go on"}), "Go on", 0),
            (json!({"type": "image", "source": source}), "", 1),
            (json!({"type": "sketch"}), "[sketch]", 0),
        ] {
            let mut stopped = stop("i1", "a1");
            let blocks = stopped["message"]["content"].as_array_mut().unwrap();
            blocks.push(block);
            let read = Session::of(&[
                typed("u1", None, "One"),
                says("a1", "u1", "m1", "First"),
                stopped,
            ])
            .read_whole();
            assert_eq!(read.len(), 3, "{text}");
            assert_eq!(reply(&read[1]).content.text, "First");
            let SessionSaid::Person {
                text: typed,
                attachments,
            } = &read[2].said
            else {
                panic!("{:?}", read[2]);
            };
            assert_eq!((typed.as_str(), attachments.len()), (text, pictures));
        }
    }

    #[test]
    fn a_stop_with_typed_words_still_stops_the_reply() {
        let words = json!({"type": "text", "text": "Go on"});
        let mut words_last = stop("i1", "r1");
        let blocks = words_last["message"]["content"].as_array_mut().unwrap();
        blocks.push(words);
        let mut words_first = words_last.clone();
        let blocks = words_first["message"]["content"].as_array_mut().unwrap();
        blocks.reverse();
        for stopped in [words_last, words_first] {
            let read = Session::of(&[
                typed("u1", None, "One"),
                calls("a1", "u1", "m1", "c1", "Bash"),
                rejects("r1", "a1", "c1", REFUSED),
                stopped,
            ])
            .read_whole();
            assert_eq!(read.len(), 3);
            let content = &reply(&read[1]).content;
            assert_eq!(content.end, Some(EndReason::Cancelled));
            assert_eq!(content.tools[0].stopped, Some(ToolStop::BeforeRun));
            assert_eq!(content.tools[0].result.as_deref(), Some(""));
            assert_eq!(shown(&read)[2], ("i1", "> Go on".into()));
        }
    }

    #[test]
    fn a_stop_in_the_row_of_the_result_stops_the_reply() {
        let mut refused = rejects("r1", "a1", "c1", REFUSED);
        let marker = stop("i1", "a1")["message"]["content"][0].clone();
        let blocks = refused["message"]["content"].as_array_mut().unwrap();
        blocks.push(marker);
        let read = Session::of(&[
            typed("u1", None, "One"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            refused,
        ])
        .read_whole();
        let content = &reply(&read[1]).content;
        assert_eq!(content.end, Some(EndReason::Cancelled));
        assert_eq!(content.tools[0].stopped, Some(ToolStop::BeforeRun));
    }

    #[test]
    fn results_in_one_row_go_to_the_replies_that_called() {
        let opens = |uuid, parent, message, call, path: &str| {
            let input = json!({"file_path": path});
            let block = json!({"type": "tool_use", "id": call, "name": "Edit", "input": input});
            answer(uuid, parent, message, block)
        };
        let result = |call, text| gives("r1", "b1", call, text)["message"]["content"][0].clone();
        let both = [result("c1", "one"), result("c2", "two")];
        let mut both = typed("r1", Some("b1"), &both[..]);
        both["toolUseResult"] = json!({"filePath": "/p/b.rs", "structuredPatch": []});
        for (first, files) in [("/p/a.rs", [0, 1]), ("/p/b.rs", [0, 0])] {
            let read = Session::of(&[
                typed("u1", None, "One"),
                opens("a1", "u1", "m1", "c1", first),
                queued("q1", "a1", "prompt", "Two"),
                opens("b1", "q1", "m2", "c2", "/p/b.rs"),
                both.clone(),
                says("b2", "r1", "m3", "Done"),
            ])
            .read_whole();
            assert_eq!(read.len(), 4);
            let replies = [reply(&read[1]), reply(&read[3])];
            assert_eq!(results(replies[0]), [("c1", Some("one"))]);
            assert_eq!(results(replies[1]), [("c2", Some("two"))]);
            assert_eq!(replies.map(|r| r.content.tools[0].files.len()), files);
        }
    }

    #[test]
    fn after_the_mark_of_a_read_only_later_rows_are_told() {
        let reply = [typed("u1", None, "One"), says("a1", "u1", "m1", "First")];
        let late = typed_before_a_late_result(gives("r2", "a2", "c2", "two"));
        let filler = answered_by_the_cli("f1", "a1", "No response requested.");
        for (rows, end) in [
            (reply.to_vec(), "a1"),
            ([&reply[..], &compacted("b1", "a1")].concat(), "b1-summary"),
            ([&reply[..], &[stop("i1", "a1")]].concat(), "i1"),
            ([&reply[..], &[filler]].concat(), "f1"),
            (late.to_vec(), "r2"),
        ] {
            let all = Session::of(&rows).read();
            assert_eq!(all.read_up_to.as_deref(), Some(end));
            let nothing = SessionMessages {
                grown: vec![],
                new: vec![],
                ..all
            };
            assert_eq!(
                Session::of(&rows).after(end),
                SessionRead::Messages(nothing)
            );
        }

        let cut = r#"{"parentUuid":"a1","uuid":"u2","message":{"ro"#;
        let before = lines(&reply) + cut;
        let mark = Session::of_bytes(before.as_bytes()).read().read_up_to;
        assert_eq!(mark.as_deref(), Some("a1"));
        let again = before + "\n" + &lines(&[typed("u2", Some("a1"), "Two")]);
        let SessionRead::Messages(read) = Session::of_bytes(again.as_bytes()).after("a1") else {
            panic!("the mark is in the chat");
        };
        assert_eq!(shown(&read.new), [("u2", "> Two".into())]);
    }

    #[test]
    fn a_message_without_a_uuid_comes_again_after_the_mark() {
        let mut nameless = typed("u2", Some("u1"), "Two");
        nameless.as_object_mut().unwrap().remove("uuid");
        let session = Session::of(&[typed("u1", None, "One"), nameless]);
        let read = session.read();
        assert_eq!(read.read_up_to.as_deref(), Some("u1"));
        let SessionRead::Messages(again) = session.after("u1") else {
            panic!("the mark is in the chat");
        };
        assert_eq!((again.grown, &again.new[..]), (vec![], &read.new[1..]));
        session.read_to_its_mark();
    }

    #[test]
    fn a_prompt_written_again_after_its_answer_stands_before_it() {
        let cut = r#"{"parentUuid":"a1","uuid":"u2","message":{"ro"#;
        let first = lines(&[typed("u1", None, "One"), says("a1", "u1", "m1", "First")]);
        let answer = lines(&[says("a3", "u2", "m3", "Second")]);
        let again = lines(&[typed("u2", Some("a1"), "Two")]);
        let more = lines(&[says("a4", "a3", "m3", "More")]);
        for (more, last) in [("", "Second"), (&more, "Second\n\nMore")] {
            let bytes = [&first, cut, "\n", &answer, cut, "\n", &again, more].concat();
            let session = Session::of_bytes(bytes.as_bytes());
            let read = session.read_whole();
            let texts: Vec<String> = shown(&read).into_iter().map(|(_, text)| text).collect();
            assert_eq!(texts, ["> One", "First", "> Two", last]);
            session.read_to_its_mark();
            assert_eq!(session.after("a3"), SessionRead::AfterNotInChat);
            let SessionRead::Messages(read) = session.after("a1") else {
                panic!("nothing before a1 has changed");
            };
            assert_eq!((read.grown.len(), read.new.len()), (0, 2));
        }
    }

    #[test]
    fn a_call_written_again_after_its_result_has_it() {
        let cut = r#"{"parentUuid":"u1","uuid":"a1","message":{"ro"#;
        let first = lines(&[typed("u1", None, "One")]);
        let again = lines(&[
            gives("r1", "a1", "c1", "one"),
            calls("a1", "u1", "m1", "c1", "Bash"),
        ]);
        let done = lines(&[says("a2", "r1", "m2", "Done")]);
        for (last, uuid) in [("", "a1"), (&done, "a2")] {
            let bytes = [&first, cut, "\n", &again, last].concat();
            let session = Session::of_bytes(bytes.as_bytes());
            let read = session.read_whole();
            assert_eq!((read.len(), read[1].uuid.as_deref()), (2, Some(uuid)));
            assert_eq!(results(reply(&read[1])), [("c1", Some("one"))]);
            session.read_to_its_mark();
        }
    }

    #[test]
    fn a_reply_written_again_after_the_known_row_is_told() {
        let cut = |uuid: &str| format!("{{\"uuid\":\"{uuid}\",\"message\":{{\"ro\n");
        let last = lines(&[
            gives("r1", "a1", "c1", "one"),
            typed("u1", None, "One"),
            calls("a1", "u1", "m1", "c1", "Bash"),
        ]);
        let bytes = cut("u1") + &cut("a1") + &last;
        let SessionRead::Messages(read) = Session::of_bytes(bytes.as_bytes()).after("u1") else {
            panic!("nothing before u1 has changed");
        };
        assert_eq!(read.new.len() + read.grown.len(), 1);
    }

    #[test]
    fn what_is_typed_in_the_row_of_a_result_is_a_message() {
        let source = json!({"type": "base64", "media_type": "image/png", "data": "QUJD"});
        let marker = stop("i1", "a1")["message"]["content"][0].clone();
        let words = json!({"type": "text", "text": "Go on"});
        for (more, text, pictures) in [
            (vec![marker, words], "Go on", 0),
            (vec![json!({"type": "image", "source": source})], "", 1),
        ] {
            let is_stopped = more.len() == 2;
            let mut row = rejects("r1", "a1", "c1", REFUSED);
            row["message"]["content"]
                .as_array_mut()
                .unwrap()
                .extend(more);
            let read = Session::of(&[
                typed("u1", None, "One"),
                calls("a1", "u1", "m1", "c1", "Bash"),
                row,
            ])
            .read_whole();
            assert_eq!(read.len(), 3);
            let tool = &reply(&read[1]).content.tools[0];
            assert_eq!(tool.stopped.is_some(), is_stopped);
            assert!(tool.is_error);
            let SessionSaid::Person {
                text: typed,
                attachments,
            } = &read[2].said
            else {
                panic!("{:?}", read[2]);
            };
            assert_eq!((typed.as_str(), attachments.len()), (text, pictures));
        }
    }

    #[test]
    fn what_is_typed_beside_a_result_goes_with_its_line() {
        let mut row = gives("r1", "a1", "c1", "one");
        let words = json!({"type": "text", "text": "The wrong way"});
        row["message"]["content"]
            .as_array_mut()
            .unwrap()
            .push(words);
        let read = Session::of(&[
            typed("u1", None, "One"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            row,
            typed("u2", Some("a1"), "Two"),
        ])
        .read_whole();
        assert_eq!(read.len(), 3);
        assert_eq!(results(reply(&read[1])), [("c1", Some("one"))]);
        assert_eq!(shown(&read)[2], ("u2", "> Two".into()));
    }

    fn two_replies_with_open_calls() -> [Value; 4] {
        [
            typed("u1", None, "One"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            queued("q1", "a1", "prompt", "Two"),
            calls("b1", "q1", "m2", "c2", "Bash"),
        ]
    }

    #[test]
    fn the_row_of_a_result_for_two_lines_is_in_the_chat() {
        let result = |call| gives("r1", "b1", call, "ok")["message"]["content"][0].clone();
        for order in [["c1", "c2"], ["c2", "c1"]] {
            let shared = typed("r1", Some("b1"), &order.map(result)[..]);
            let then = [shared, typed("u3", Some("a1"), "Another way")];
            let session = Session::of(&[&two_replies_with_open_calls()[..], &then].concat());
            let read = session.read_whole();
            assert_eq!(read.len(), 3);
            assert_eq!(results(reply(&read[1])), [("c1", Some("ok"))]);
            assert_eq!(read[1].uuid.as_deref(), Some("r1"));
            assert_ne!(session.after("r1"), SessionRead::AfterNotInChat);
        }
    }

    #[test]
    fn a_stop_ends_the_replies_whose_calls_were_refused() {
        let ok = |call| gives("r1", "b1", call, "ok")["message"]["content"][0].clone();
        let no = |call| rejects("r1", "b1", call, REFUSED)["message"]["content"][0].clone();
        let marker = || stop("i1", "r1")["message"]["content"][0].clone();
        let row = |blocks: &[Value]| typed("r1", Some("b1"), blocks);
        let alone = |uuid, parent, block| typed(uuid, Some(parent), json!([block]));
        for (rows, stopped) in [
            (vec![row(&[no("c1"), ok("c2"), marker()])], [true, false]),
            (vec![row(&[ok("c2"), no("c1"), marker()])], [true, false]),
            (vec![row(&[ok("c1"), no("c2"), marker()])], [false, true]),
            (vec![row(&[no("c1"), no("c2"), marker()])], [true, true]),
            (
                vec![row(&[no("c1"), ok("c2")]), stop("i1", "r1")],
                [true, false],
            ),
            (
                vec![row(&[ok("c2"), no("c1")]), stop("i1", "r1")],
                [true, false],
            ),
            (
                vec![
                    alone("r1", "b1", no("c1")),
                    alone("r2", "r1", ok("c2")),
                    stop("i1", "r2"),
                ],
                [true, false],
            ),
            (
                vec![
                    alone("r1", "b1", no("c1")),
                    says("b2", "r1", "m2", "I go on"),
                    stop("i1", "b2"),
                ],
                [false, true],
            ),
            (vec![row(&[ok("c1"), ok("c2"), marker()])], [false, true]),
            (vec![row(&[ok("c2"), ok("c1"), marker()])], [false, true]),
        ] {
            let all = [&two_replies_with_open_calls()[..], &rows].concat();
            let read = Session::of(&all).read_whole();
            let replies = [reply(&read[1]), reply(&read[3])];
            let ends = replies.map(|r| r.content.end == Some(EndReason::Cancelled));
            assert_eq!(ends, stopped, "{rows:?}");
            for (reply, is_stopped) in replies.into_iter().zip(ends) {
                let tool = &reply.content.tools[0];
                assert_eq!(tool.stopped.is_some(), is_stopped && tool.is_error);
            }
        }
    }

    #[test]
    fn a_stop_for_a_call_that_is_not_in_the_chat_ends_no_other_reply() {
        let ok = |call| gives("r1", "b1", call, "ok")["message"]["content"][0].clone();
        let no = |call| rejects("r1", "b1", call, REFUSED)["message"]["content"][0].clone();
        let marker = || stop("i1", "r1")["message"]["content"][0].clone();
        let row = |blocks: &[Value]| typed("r1", Some("b1"), blocks);
        let rewound = || typed("u3", Some("a1"), "Another way");
        for (rows, is_stopped) in [
            (vec![row(&[ok("c1"), no("c2"), marker()]), rewound()], false),
            (vec![row(&[no("c2"), ok("c1"), marker()]), rewound()], false),
            (vec![row(&[ok("c1"), marker()]), rewound()], false),
            (vec![row(&[no("c1"), marker()]), rewound()], true),
            (vec![row(&[ok("c1"), no("c9"), marker()])], false),
            (vec![row(&[no("c9"), ok("c1"), marker()])], false),
            (vec![row(&[ok("c1"), no("c9")]), stop("i1", "r1")], false),
        ] {
            let all = [&two_replies_with_open_calls()[..], &rows].concat();
            let read = Session::of(&all).read_whole();
            let first = &reply(&read[1]).content;
            assert_eq!(first.end.is_some(), is_stopped, "{rows:?}");
            assert_eq!(first.tools[0].stopped.is_some(), is_stopped);
            for other in read.iter().skip(3) {
                assert_eq!(reply(other).content.end, None, "{rows:?}");
            }
        }
    }

    #[test]
    fn a_stop_beside_the_line_leaves_the_refused_calls_of_the_line_alone() {
        let mut beside = gives("r2", "a2", "c2", "ok");
        let marker = stop("i1", "r2")["message"]["content"][0].clone();
        let blocks = beside["message"]["content"].as_array_mut().unwrap();
        blocks.push(marker);
        let read = Session::of(&[
            typed("u1", None, "One"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            calls("a2", "a1", "m1", "c2", "Bash"),
            rejects("r1", "a1", "c1", REFUSED),
            beside,
            typed("u2", Some("r1"), "Two"),
        ])
        .read_whole();
        let content = &reply(&read[1]).content;
        assert_eq!((content.end, content.tools[0].stopped), (None, None));
        assert_eq!(content.tools[0].result.as_deref(), Some(REFUSED));
    }

    #[test]
    fn a_refused_call_of_another_line_does_not_take_the_stop_of_this_one() {
        let ok = gives("r1", "b1", "c1", "ok")["message"]["content"][0].clone();
        let no = rejects("r1", "b1", "c2", REFUSED)["message"]["content"][0].clone();
        let beside = typed("r1", Some("b1"), &[ok, no][..]);
        let then = [beside, stop("i2", "a1")];
        let read = Session::of(&[&two_replies_with_open_calls()[..], &then].concat()).read_whole();
        assert_eq!(read.len(), 2);
        let end = reply(&read[1]).content.end;
        assert_eq!(end, Some(EndReason::Cancelled));
    }

    #[test]
    fn a_stop_ends_the_reply_whose_refused_call_cannot_be_read() {
        let read = Session::of(&[
            typed("u1", None, "One"),
            says("a1", "u1", "m1", "First"),
            rejects("r1", "a1", "c9", REFUSED),
            stop("i1", "r1"),
        ])
        .read();
        let end = reply(&read.new[1]).content.end;
        assert_eq!(end, Some(EndReason::Cancelled));
        assert!(read.something_missing);
    }

    #[test]
    fn a_stop_before_the_answer_to_a_new_prompt_ends_no_earlier_reply() {
        let read = Session::of(&[
            typed("u1", None, "One"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            rejects("r1", "a1", "c1", REFUSED),
            typed("u2", Some("r1"), "Two"),
            stop("i1", "u2"),
        ])
        .read_whole();
        assert_eq!(read.len(), 3);
        let content = &reply(&read[1]).content;
        assert_eq!((content.end, content.tools[0].stopped), (None, None));
        assert_eq!(content.tools[0].result.as_deref(), Some(REFUSED));
    }

    #[test]
    fn after_the_uuid_of_the_last_reply_nothing_is_told_again() {
        let reply = [typed("u1", None, "One"), says("a1", "u1", "m1", "First")];
        for end in [vec![stop("i1", "a1")], compacted("b1", "a1").to_vec()] {
            let session = Session::of(&[&reply[..], &end].concat());
            let uuid = session.read_whole()[1].uuid.clone().unwrap();
            let SessionRead::Messages(read) = session.after(&uuid) else {
                panic!("{uuid} is in the chat");
            };
            assert_eq!((read.grown, read.new), (vec![], vec![]));
        }
    }

    #[test]
    fn a_row_with_spaces_behind_a_cut_one_is_read() {
        let first = lines(&[typed("u1", None, "One"), says("a1", "u1", "m1", "First")]);
        let cut = r#"{"parentUuid":"a1","message":{"content":"Lost wo"#;
        let whole = typed("u2", Some("a1"), "Two").to_string();
        for space in [" ", "\t", "  \r"] {
            let whole = whole.replacen('{', &format!("{{{space}"), 1);
            let read = Session::of_bytes([&first, cut, &whole].concat().as_bytes()).read();
            assert_eq!(shown(&read.new).last(), Some(&("u2", "> Two".into())));
            assert!(read.something_missing);
        }
    }

    #[test]
    fn a_notebook_gets_its_files_beside_another_result() {
        let opens = |uuid, parent, call, name: &str, field: &str| {
            let input = json!({field: "/p/a.ipynb"});
            let block = json!({"type": "tool_use", "id": call, "name": name, "input": input});
            answer(uuid, parent, "m1", block)
        };
        let result = |call| gives("r1", "a2", call, "ok")["message"]["content"][0].clone();
        let mut both = typed("r1", Some("a2"), &[result("c1"), result("c2")][..]);
        both["toolUseResult"] = json!({"filePath": "/p/a.ipynb", "structuredPatch": []});
        let read = Session::of(&[
            typed("u1", None, "Go"),
            opens("a1", "u1", "c1", "Read", "file_path"),
            opens("a2", "a1", "c2", "NotebookEdit", "notebook_path"),
            both,
        ])
        .read_whole();
        let tools = &reply(&read[1]).content.tools;
        let files: Vec<_> = tools.iter().map(|call| call.files.len()).collect();
        assert_eq!(files, [0, 1]);
    }

    #[test]
    fn a_lost_parent_beside_the_line_is_told() {
        let read = Session::of(&[
            typed("u1", None, "Go"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            calls("a2", "a1", "m1", "c2", "Bash"),
            gives("r2", "lost", "c2", "two"),
            gives("r1", "a1", "c1", "one"),
            says("b1", "a1", "m2", "Done"),
        ])
        .read();
        let both = [("c1", Some("one")), ("c2", Some("two"))];
        assert_eq!(results(reply(&read.new[1])), both);
        assert!(read.something_missing);
    }

    #[test]
    fn a_cut_row_that_is_written_again_is_read() {
        let cut = r#"{"parentUuid":"a1","uuid":"u2","message":{"ro"#;
        let first = lines(&[typed("u1", None, "One"), says("a1", "u1", "m1", "First")]);
        let again = lines(&[typed("u2", Some("a1"), "Two")]);
        let last = lines(&[says("a3", "u2", "m3", "Second")]);
        for end in ["", "\n"] {
            let bytes = [&first, cut, end, &again, &last].concat();
            let read = Session::of_bytes(bytes.as_bytes()).read_whole();
            let texts: Vec<String> = shown(&read).into_iter().map(|(_, text)| text).collect();
            assert_eq!(texts, ["> One", "First", "> Two", "Second"]);
        }
    }

    #[test]
    fn an_object_inside_a_cut_row_does_not_end_it() {
        let cut = r#"{"parentUuid":"a1","message":{"content":[{"type":"text"}]},"uuid":"a2","ti"#;
        let before = lines(&[typed("u1", None, "One"), says("a1", "u1", "m1", "First")]);
        let after = lines(&[
            typed("u2", Some("a2"), "The wrong way"),
            typed("u3", Some("a2"), "Two"),
        ]);
        let read = Session::of_bytes((before + cut + &after).as_bytes()).read();
        let texts: Vec<String> = shown(&read.new).into_iter().map(|(_, text)| text).collect();
        assert_eq!(texts, ["> One", "First", "> Two"]);
        assert!(read.something_missing);
    }

    #[test]
    fn many_rows_behind_a_cut_one_on_one_line_are_all_read() {
        let mut parent = None;
        let mut line = r#"{"parentUuid":null,"message":{"content":"Lost wo"#.to_owned();
        for n in 0..3000 {
            let uuid = format!("u{n}");
            line += &typed(&uuid, parent.as_deref(), "Go").to_string();
            parent = Some(uuid);
        }
        let read = Session::of_bytes(line.as_bytes()).read();
        assert_eq!(read.new.len(), 3000);
        assert!(read.something_missing);
    }

    #[test]
    fn only_a_call_that_edits_gets_the_files_of_its_row() {
        for (name, files) in [("Read", 0), ("Bash", 0), ("Edit", 1), ("NotebookEdit", 1)] {
            let mut result = gives("r1", "a1", "c1", "ok");
            result["toolUseResult"] = json!({"filePath": "/p/a.rs", "structuredPatch": []});
            let read = Session::of(&[
                typed("u1", None, "Go"),
                calls("a1", "u1", "m1", "c1", name),
                result,
            ])
            .read_whole();
            assert_eq!(
                reply(&read[1]).content.tools[0].files.len(),
                files,
                "{name}"
            );
        }
    }

    #[test]
    fn a_whole_row_behind_a_cut_one_is_read() {
        let first = [typed("u1", None, "One"), says("a1", "u1", "m1", "First")];
        let last = [
            typed("u2", Some("a1"), "Two"),
            says("a3", "u2", "m3", "Second"),
        ];
        let half = says("a2", "a1", "m2", "Lost words").to_string();
        let four = [
            ("u1", "> One".to_owned()),
            ("a1", "First".to_owned()),
            ("u2", "> Two".to_owned()),
            ("a3", "Second".to_owned()),
        ];
        let cut_in_the_text = half.find("st words").unwrap();
        for cut in [&half[..cut_in_the_text], "\0\0\0"] {
            let bytes = lines(&first) + cut + &lines(&last);
            let session = Session::of_bytes(bytes.as_bytes());
            let read = session.read();
            assert_eq!(shown(&read.new), four);
            assert!(read.something_missing);
            assert_ne!(session.after("u2"), SessionRead::AfterNotInChat);
        }

        let one_line = lines(&[first, last].concat()).replace('\n', "");
        let read = Session::of_bytes(one_line.as_bytes()).read_whole();
        assert_eq!(shown(&read), four);
        let and_a_cut = one_line + &half[..cut_in_the_text];
        let read = Session::of_bytes(and_a_cut.as_bytes()).read();
        assert_eq!(shown(&read.new), four);
        assert!(read.something_missing);
    }

    #[test]
    fn a_cut_row_still_says_what_it_hangs_from() {
        let cut_row = |before: &str, row: &Value| {
            let parent = &row["parentUuid"];
            format!("{{{before}\"parentUuid\":{parent},\"isSidechain\":false,\"message\":{{\"ro\n")
        };
        let rows = [
            typed("u1", None, "Start"),
            says("a1", "u1", "m1", "Started"),
            typed("u2", Some("a1"), "The wrong way"),
            says("a2", "u2", "m2", "Went wrong"),
            typed("u3", Some("a1"), "The right way"),
            says("a3", "u3", "m3", "Went right"),
        ];
        let read = |before: &str, cut: &Value| {
            let bytes = [lines(&rows[..4]), cut_row(before, cut), lines(&rows[5..])].concat();
            let read = Session::of_bytes(bytes.as_bytes()).read();
            assert!(read.something_missing);
            let texts = shown(&read.new).into_iter().map(|(_, text)| text);
            texts.collect::<Vec<_>>()
        };
        let first_again = typed("u3", None, "Start again");
        for before in ["", r#""type":"user","n":1,"#] {
            assert_eq!(read(before, &rows[4]), ["> Start", "Started\n\nWent right"]);
            assert_eq!(read(before, &first_again), ["Went right"]);
        }
    }

    #[test]
    fn the_files_of_a_row_belong_to_the_edit_that_changed_them() {
        let opens = |uuid, parent, call, name: &str, path: &str| {
            let input = json!({"file_path": path});
            let block = json!({"type": "tool_use", "id": call, "name": name, "input": input});
            answer(uuid, parent, "m1", block)
        };
        let mut both = gives("r1", "a3", "c1", "text");
        let result = |call| gives("r1", "a3", call, "ok")["message"]["content"][0].clone();
        let blocks = both["message"]["content"].as_array_mut().unwrap();
        blocks.extend([result("c2"), result("c3")]);
        both["toolUseResult"] = json!({"filePath": "/p/a.rs", "structuredPatch": [
            {"oldStart": 1, "newStart": 1, "lines": ["-a", "+b"]}
        ]});
        let mut second_failed = both.clone();
        second_failed["message"]["content"][2]["is_error"] = json!(true);
        for (first, second, results, changed) in [
            ("/p/b.rs", "/p/a.rs", &both, [0, 0, 1]),
            ("/p/a.rs", "/p/b.rs", &both, [0, 1, 0]),
            ("/p/a.rs", "/p/a.rs", &both, [0, 0, 0]),
            ("/p/b.rs", "/p/a.rs", &second_failed, [0, 0, 0]),
        ] {
            let session = Session::of(&[
                typed("u1", None, "Go"),
                opens("a1", "u1", "c1", "Read", "/p/a.rs"),
                opens("a2", "a1", "c2", "Edit", first),
                opens("a3", "a2", "c3", "Edit", second),
                results.clone(),
            ]);
            let read = session.read_whole();
            let tools = &reply(&read[1]).content.tools;
            let files: Vec<_> = tools.iter().map(|call| call.files.len()).collect();
            assert_eq!(files, changed, "{first} and {second}");
        }
    }

    #[test]
    fn a_prompt_keeps_its_spaces() {
        let text = "    let a = 1;\n    let b = 2;\n\n";
        let session = Session::of(&[
            typed("u1", None, text),
            typed("u2", Some("u1"), json!([{"type": "text", "text": text}])),
        ]);
        let read = session.read_whole();
        let shown = shown(&read);
        assert_eq!(shown[0].1, format!("> {text}"));
        assert_eq!(shown[1].1, format!("> {text}"));
    }

    #[test]
    fn a_tool_that_the_person_stopped_is_no_failed_tool() {
        let running = format!(
            "{REFUSED} Correction to the text above: this call was stopped while running, not \
             refused before it ran."
        );
        let rows = [
            typed("u1", None, "Go"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            rejects("r1", "a1", "c1", REFUSED),
            calls("a2", "r1", "m2", "c2", "Bash"),
            calls("a3", "a2", "m2", "c3", "Bash"),
            calls("a4", "a3", "m2", "c4", "Bash"),
            rejects("r2", "a2", "c2", &running),
            rejects("r3", "a3", "c3", REFUSED),
            rejects("r4", "a4", "c4", "exit code 1"),
            stop("i1", "r4"),
            typed("u2", Some("i1"), "Go on"),
        ];
        let read = Session::of(&rows).read_whole();
        assert_eq!((read.len(), read[1].uuid.as_deref()), (3, Some("i1")));
        let content = &reply(&read[1]).content;
        let seen: Vec<_> = (content.tools.iter())
            .map(|call| (call.is_error, call.stopped, call.result.as_deref().unwrap()))
            .collect();
        assert_eq!(
            seen,
            [
                (true, None, REFUSED),
                (true, Some(ToolStop::DuringRun), ""),
                (true, Some(ToolStop::BeforeRun), ""),
                (true, None, "exit code 1"),
            ]
        );
        assert_eq!(content.end, Some(EndReason::Cancelled));
        assert_eq!(content.error.as_deref(), Some("cancelled"));

        let SessionRead::Messages(read) = Session::of(&rows).after("r4") else {
            panic!("r4 is in the chat");
        };
        assert_eq!((read.grown.len(), read.new.len()), (1, 1));

        let unanswered = [
            rows[0].clone(),
            typed("i1", Some("u1"), "[Request interrupted by user]"),
        ];
        assert_eq!(Session::of(&unanswered).read_whole().len(), 1);
    }

    #[test]
    fn a_row_that_says_nothing_can_be_the_known_row_when_it_is_the_last() {
        let [boundary, summary] = compacted("b1", "a1");
        let mut rows = vec![
            typed("u1", None, "Hi"),
            says("a1", "u1", "m1", "Hello"),
            typed("u2", Some("a1"), "Gone"),
            row(
                "system",
                "x1",
                Some("u2"),
                json!({"subtype": "turn_duration"}),
            ),
            boundary,
            summary,
        ];
        let after = |rows: &[Value], uuid: &str| match Session::of(rows).after(uuid) {
            SessionRead::Messages(read) => Some((read.grown.len(), read.new.len())),
            SessionRead::AfterNotInChat => None,
        };
        assert_eq!(after(&rows, "b1-summary"), Some((0, 0)));
        assert_eq!(after(&rows, "x1"), None);
        rows.push(says("a2", "b1-summary", "m2", "Done"));
        assert_eq!(after(&rows, "b1-summary"), Some((1, 0)));
    }

    #[test]
    fn only_what_comes_after_a_known_row_is_read() {
        let rows = [
            typed("u1", None, "One"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            gives("r1", "a1", "c1", "ok"),
            says("a2", "r1", "m2", "First"),
            typed("u2", Some("a2"), "Gone"),
            typed("u3", Some("a2"), "Two"),
            says("a3", "u3", "m3", "Second"),
        ];
        let session = Session::of(&rows);
        let two = [("u3", "> Two".to_owned()), ("a3", "Second".to_owned())];
        let messages = |uuid: &str| match session.after(uuid) {
            SessionRead::Messages(read) => read,
            SessionRead::AfterNotInChat => panic!("{uuid} is in the chat"),
        };

        let read = messages("a2");
        assert_eq!(shown(&read.new), two);
        assert!(read.grown.is_empty() && !read.something_missing);
        let read = messages("a3");
        assert!(read.grown.is_empty() && read.new.is_empty());

        let read = messages("a1");
        assert_eq!(shown(&read.new), two);
        assert_eq!(read.grown.len(), 1);
        let whole = reply(&read.grown[0]);
        assert_eq!(whole.content.text, "First");
        assert_eq!(results(whole), [("c1", Some("ok"))]);

        for not_there in ["u2", "never-was"] {
            assert_eq!(session.after(not_there), SessionRead::AfterNotInChat);
        }

        let left = |read: SessionMessages| -> Vec<_> {
            let rows = read.left.into_iter();
            rows.map(|row| (row.uuid.unwrap(), row.is_typed)).collect()
        };
        assert_eq!(left(messages("a2")), [("u2".to_owned(), true)]);
        assert_eq!(left(messages("a3")), []);
        assert_eq!(left(session.read()), [("u2".to_owned(), true)]);
    }

    #[test]
    fn a_reply_that_grew_after_a_message_was_typed_into_it_is_told_apart_from_new_ones() {
        let session = Session::of(&[
            typed("u1", None, "Fix it"),
            calls("a1", "u1", "m1", "c1", "Bash"),
            calls("a2", "a1", "m1", "c2", "Bash"),
            gives("r1", "a1", "c1", "one"),
            queued("q1", "r1", "prompt", "And test it"),
            gives("r2", "a2", "c2", "two"),
            says("a3", "q1", "m2", "Both done"),
        ]);
        let SessionRead::Messages(read) = session.after("q1") else {
            panic!("q1 is in the chat");
        };
        assert_eq!(shown(&read.new), [("a3", "Both done".into())]);
        assert_eq!(shown(&read.grown), [("r2", String::new())]);
        assert_eq!(
            results(reply(&read.grown[0])),
            [("c1", Some("one")), ("c2", Some("two"))]
        );
    }

    #[test]
    fn each_message_names_the_program_of_its_own_row() {
        let session = Session::of(&[
            by("cli", typed("u1", None, "One")),
            by("cli", says("a1", "u1", "m1", "First")),
            by("clerse", typed("u2", Some("a1"), "Two")),
            by("clerse", says("a2", "u2", "m2", "Second")),
            by("cli", typed("u3", Some("a2"), "Three")),
            by("sdk-cli", says("a3", "u3", "m3", "Third")),
            typed("u4", Some("a3"), "Four"),
            says("a4", "u4", "m4", "Fourth"),
            by(7, typed("u5", Some("a4"), "Five")),
            by(7, says("a5", "u5", "m5", "Fifth")),
            by("clerse", typed("u6", Some("a5"), "Six")),
        ]);
        assert_eq!(
            programs(&session.read_whole()),
            [
                ("u1", Some("cli")),
                ("a1", Some("cli")),
                ("u2", Some("clerse")),
                ("a2", Some("clerse")),
                ("u3", Some("cli")),
                ("a3", Some("sdk-cli")),
                ("u4", None),
                ("a4", None),
                ("u5", None),
                ("a5", None),
                ("u6", Some("clerse")),
            ]
        );
    }

    #[test]
    fn a_reply_with_tools_side_by_side_names_the_program_of_its_first_row_that_has_one() {
        let session = Session::of(&[
            by("sdk-cli", typed("u1", None, "Fix it")),
            calls("a1", "u1", "m1", "c1", "Bash"),
            by(7, calls("a2", "a1", "m1", "c2", "Bash")),
            by("clerse", gives("r1", "a1", "c1", "one")),
            by("cli", gives("r2", "a2", "c2", "two")),
            by("cli", says("a3", "r2", "m2", "Both done")),
        ]);
        let read = session.read_whole();
        assert_eq!(
            programs(&read),
            [("u1", Some("sdk-cli")), ("a3", Some("clerse"))]
        );
        assert_eq!(
            results(reply(&read[1])),
            [("c1", Some("one")), ("c2", Some("two"))]
        );
    }

    #[test]
    fn a_message_typed_into_a_running_reply_names_its_own_program() {
        let session = Session::of(&[
            by("cli", typed("u1", None, "Fix it")),
            by("cli", calls("a1", "u1", "m1", "c1", "Bash")),
            by("cli", gives("r1", "a1", "c1", "one")),
            by("clerse", queued("q1", "r1", "prompt", "And test it")),
            by("cli", says("a2", "q1", "m2", "Done")),
        ]);
        assert_eq!(
            programs(&session.read_whole()),
            [
                ("u1", Some("cli")),
                ("r1", Some("cli")),
                ("q1", Some("clerse")),
                ("a2", Some("cli")),
            ]
        );
    }

    #[test]
    fn after_a_known_row_new_and_grown_messages_name_their_programs() {
        let session = Session::of(&[
            by("cli", typed("u1", None, "One")),
            by("clerse", calls("a1", "u1", "m1", "c1", "Bash")),
            by("cli", gives("r1", "a1", "c1", "ok")),
            by("cli", says("a2", "r1", "m2", "First")),
            by("cli", typed("u2", Some("a2"), "Two")),
            by("sdk-cli", says("a3", "u2", "m3", "Second")),
        ]);
        let SessionRead::Messages(read) = session.after("a1") else {
            panic!("a1 is in the chat");
        };
        assert_eq!(programs(&read.grown), [("a2", Some("clerse"))]);
        assert_eq!(
            programs(&read.new),
            [("u2", Some("cli")), ("a3", Some("sdk-cli"))]
        );
    }

    #[test]
    fn a_compaction_in_the_terminal_does_not_name_the_program_of_the_reply_after_it() {
        let [boundary, summary] = compacted("b1", "u1");
        let session = Session::of(&[
            by("cli", typed("u1", None, "/compact")),
            by("cli", boundary),
            by("cli", summary),
            by("clerse", typed("u2", Some("b1-summary"), "Go on")),
            by("clerse", says("a1", "u2", "m1", "Done")),
        ]);
        let read = session.read_whole();
        assert_eq!(
            programs(&read),
            [
                ("u1", Some("cli")),
                ("u2", Some("clerse")),
                ("a1", Some("clerse")),
            ]
        );
        assert_eq!(reply(&read[2]).content.compactions.len(), 1);
    }

    #[test]
    fn what_was_missing_before_the_known_row_is_not_told_again() {
        let rows = [
            typed("u1", None, "One"),
            typed("u2", Some("lost"), "Two"),
            says("a2", "u2", "m2", "Second"),
        ];
        let missing = |bytes: String| match Session::of_bytes(bytes.as_bytes()).after("u2") {
            SessionRead::Messages(read) => read.something_missing,
            SessionRead::AfterNotInChat => panic!("u2 is in the chat"),
        };
        assert!(!missing(lines(&rows)));
        assert!(missing(lines(&rows) + "{\"type\":\"user\",\"uu"));
    }

    #[test]
    fn only_a_proper_file_of_the_folder_is_opened() {
        let session = Session::of(&[typed("u1", None, "Hi")]);
        let read = |id: &str| read_session_messages(&session.root, Path::new(PROJECT), id, None);
        assert!(read(ID).is_ok());

        let folder = session.file.parent().unwrap();
        std::fs::copy(&session.file, folder.join("notes.jsonl")).unwrap();
        std::fs::copy(&session.file, session.root.join("other.jsonl")).unwrap();
        for id in ["notes", "../other", "", &ID.replace('1', "A")] {
            assert!(read(id).is_err(), "{id}");
        }

        let folder_id = ID.replace('1', "2");
        std::fs::create_dir(folder.join(format!("{folder_id}.jsonl"))).unwrap();
        assert!(read(&folder_id).is_err());
        assert!(read(&ID.replace('1', "3")).is_err(), "no such file");
        #[cfg(unix)]
        {
            let link_id = ID.replace('1', "4");
            let link = folder.join(format!("{link_id}.jsonl"));
            std::os::unix::fs::symlink(&session.file, link).unwrap();
            assert!(read(&link_id).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_session_behind_a_link_that_leads_nowhere_is_unread_not_gone() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("projects");
        std::os::unix::fs::symlink(dir.path().join("unplugged"), &link).unwrap();
        let unread = |root: &Path| {
            let read = read_session_messages(root, Path::new(PROJECT), ID, None);
            read.unwrap_err().kind()
        };
        assert_eq!(unread(&link), ErrorKind::Other);
        assert_eq!(unread(&dir.path().join("none")), ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn a_session_in_a_linked_projects_folder_is_listed_and_read() {
        let session = Session::of(&[typed("u1", None, "Hi"), says("a1", "u1", "m1", "Hello")]);
        let elsewhere = tempfile::tempdir().unwrap();
        let link = elsewhere.path().join("projects");
        std::os::unix::fs::symlink(&session.root, &link).unwrap();

        let listed =
            |root: &Path| SessionFiles::default().list(root, Path::new(PROJECT), &|| false);
        let there = listed(&session.root).unwrap();
        assert_eq!(there.len(), 1);
        assert_eq!(listed(&link).unwrap(), there);

        let read = |root: &Path| read_session_messages(root, Path::new(PROJECT), ID, None);
        let through_the_link = read(&link).unwrap();
        assert_eq!(through_the_link, SessionRead::Messages(session.read()));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        #[test]
        fn cut_and_mixed_rows_never_panic_and_count_as_in_the_list(
            order in prop::collection::vec(0usize..13, 0..24),
            cut in any::<prop::sample::Index>(),
            noise in prop::collection::vec(any::<u8>(), 0..64),
        ) {
            let nameless = |mut row: Value| {
                row.as_object_mut().unwrap().remove("uuid");
                row
            };
            let [boundary, summary] = compacted("b1", "a3");
            let rows = [
                nameless(stop("i2", "a3")),
                nameless(boundary.clone()),
                boundary,
                summary,
                stop("i1", "a3"),
                typed("u1", None, "One"),
                calls("a1", "u1", "m1", "c1", "Bash"),
                calls("a2", "a1", "m1", "c2", "Bash"),
                gives("r1", "a1", "c1", "ok"),
                gives("r2", "a2", "c2", "ok"),
                says("a3", "r2", "m2", "Done"),
                typed("u2", Some("a3"), "Two"),
                typed("u3", Some("a1"), "Three"),
            ];
            let picked: Vec<Value> = order.iter().map(|at| rows[*at].clone()).collect();
            let mut bytes = lines(&picked).into_bytes();
            let cut = cut.index(bytes.len() + 1);
            bytes.splice(cut..cut, noise);
            Session::of_bytes(&bytes).read_to_its_mark();
            bytes.truncate(cut);
            Session::of_bytes(&bytes).read_to_its_mark();
        }
    }
}
