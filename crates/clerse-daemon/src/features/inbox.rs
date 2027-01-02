use crate::App;
use crate::data::store::{About, NewMessage, Step, Taken};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start::{check_model, check_prompt, not_hidden};
use crate::features::agents::refuse_agents_chat;
use crate::features::attachments::checked;
use crate::features::{mode, quiet, same_folder, shells, spawned};
use crate::in_time;
use clerse_protocol::{
    AttachmentInput, ChatInbox, ChatMessage, Event, FolderAsked, MessageId, Node, NodeId,
    NodeStatus, Pause, RpcError, TurnOptions, Writer, WrittenBy,
};
use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) const MOST_IN_ROW: u64 = 100;
const IN_ROW: u32 = 10;
pub(crate) const MOST_WORDS: usize = 20_000;
const MOST_FROM_CHATS: usize = 20;

pub(crate) fn most_in_row(app: &App) -> Result<u32, RpcError> {
    let set: Option<u32> = (app.store.global("agent_messages_in_row")).map_err(internal)?;
    Ok(set.unwrap_or(IN_ROW).max(1))
}

#[derive(Default)]
pub(crate) struct FolderAsks(Mutex<HashMap<NodeId, AskedFor>>);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AskedFor {
    pub(crate) message: MessageId,
    pub(crate) folder: FolderAsked,
}

impl FolderAsks {
    fn set(&self, head: NodeId, asked: Option<AskedFor>) -> Option<AskedFor> {
        let mut all = in_time::lock(&self.0);
        match asked {
            Some(asked) => all.insert(head, asked),
            None => all.remove(&head),
        }
    }

    fn take_all_but(&self, heads: &[NodeId]) -> Vec<NodeId> {
        let mut all = in_time::lock(&self.0);
        let gone = all.extract_if(|head, _| !heads.contains(head));
        gone.map(|(head, _)| head).collect()
    }

    fn about(&self, inbox: &ChatInbox) -> Option<FolderAsked> {
        let asked = in_time::lock(&self.0).get(&inbox.node_id).cloned()?;
        let waits = inbox.waiting.iter().any(|m| m.id == asked.message);
        (inbox.paused.is_none() && waits).then_some(asked.folder)
    }
}

pub(crate) fn asks_folder(
    app: &App,
    head: NodeId,
    asked: Option<AskedFor>,
    again: bool,
) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    let again = again && asked.is_some();
    if app.inbox_asks.set(head, asked.clone()) != asked || again {
        announce(app, head)?;
    }
    Ok(())
}

pub(crate) fn only_these_ask(app: &App, heads: &[NodeId]) {
    for gone in app.inbox_asks.take_all_but(heads) {
        tell(app, gone, "the question about its folder");
    }
}

pub(crate) fn read(app: &App, head: NodeId) -> Result<ChatInbox, RpcError> {
    let inbox = app.store.chat_inbox(head).map_err(internal)?;
    Ok(ChatInbox {
        asks_about: app.inbox_asks.about(&inbox),
        ..inbox
    })
}

pub(crate) fn get(app: &App, node: NodeId) -> Result<ChatInbox, RpcError> {
    read(app, window(app, node)?.id)
}

pub(crate) fn waiting(app: &App) -> Result<Vec<ChatInbox>, RpcError> {
    let heads = app.store.windows_with_messages().map_err(internal)?;
    heads.into_iter().map(|head| read(app, head)).collect()
}

pub(crate) fn sent(app: &App, node: NodeId) -> Result<Vec<ChatMessage>, RpcError> {
    let head = window(app, node)?.id;
    app.store.sent_messages(head).map_err(internal)
}

pub(crate) fn post(
    app: &App,
    node: NodeId,
    text: &str,
    options: &TurnOptions,
    attachments: Vec<AttachmentInput>,
) -> Result<ChatMessage, RpcError> {
    check_prompt(text)?;
    if let Some(model) = &options.model {
        check_model(model)?;
    }
    let attach = checked(attachments)?;
    let _order = app.clear_changes();
    let head = window(app, node)?.id;
    let by = WrittenBy {
        writer: Writer::Owner,
        chat: None,
        reply: None,
    };
    let new = NewMessage {
        head,
        by,
        about: None,
        text,
        goes_along: false,
        options,
        attach: &attach,
        schedule: None,
    };
    let id = app.store.add_message(&new).map_err(internal)?;
    open(app, head)?;
    announce(app, head)?;
    app.inbox_changed.notify_waiters();
    message(app, id)
}

pub(crate) struct Stored {
    pub(crate) message: MessageId,
    pub(crate) chat: NodeId,
    pub(crate) is_paused: bool,
}

pub(crate) fn write_to(
    app: &App,
    from: NodeId,
    text: &str,
    to: impl FnOnce() -> Result<Node, RpcError>,
) -> Result<Stored, RpcError> {
    let _order = app.clear_changes();
    let writer = may_write(app, from, text)?;
    let head = to()?.id;
    let there = may_receive(app, writer, head)?;
    let new = NewMessage {
        head,
        by: WrittenBy {
            writer: Writer::Chat,
            chat: Some(writer),
            reply: Some(from),
        },
        about: None,
        text,
        goes_along: false,
        options: &TurnOptions::default(),
        attach: &[],
        schedule: None,
    };
    let message = app.store.add_message(&new).map_err(internal)?;
    app.inbox_changed.notify_waiters();
    for changed in [writer, head] {
        if let Err(e) = announce(app, changed) {
            eprintln!(
                "clerse-daemon: no window is told of the new message {message} in the inbox of \
                 chat {changed}: {}",
                e.message
            );
        }
    }
    Ok(Stored {
        message,
        chat: head,
        is_paused: there.paused.is_some(),
    })
}

pub(crate) fn may_write(app: &App, from: NodeId, text: &str) -> Result<NodeId, RpcError> {
    check_prompt(text)?;
    if text.chars().count() > MOST_WORDS {
        return Err(bad_request(format!(
            "a message to another chat has at most {MOST_WORDS} characters: write the rest to a \
             file and name its path"
        )));
    }
    let writer = window(app, from)?.id;
    let most = most_in_row(app)?;
    if app.store.chat_inbox(writer).map_err(internal)?.in_row >= most {
        return Err(bad_request(format!(
            "{most} messages in a row without a word of the user: this chat writes no more until \
             the user has said something here. End your turn and say what you wanted to send"
        )));
    }
    Ok(writer)
}

pub(crate) fn may_receive(app: &App, writer: NodeId, head: NodeId) -> Result<ChatInbox, RpcError> {
    if writer == head {
        return Err(bad_request("a chat cannot write to itself"));
    }
    let there = app.store.chat_inbox(head).map_err(internal)?;
    if !there.receives {
        return Err(bad_request(
            "that chat takes no messages of other chats: the user has switched it off there",
        ));
    }
    let from_chats = there.waiting.iter().filter(|m| m.by.writer == Writer::Chat);
    if from_chats.count() >= MOST_FROM_CHATS {
        return Err(bad_request(format!(
            "{MOST_FROM_CHATS} messages of other chats wait there already: it takes no more until \
             it has read some"
        )));
    }
    Ok(there)
}

pub(crate) fn title(head: Node) -> String {
    let title = head.content.title;
    title.unwrap_or_else(|| format!("number {}", head.id))
}

pub(crate) fn delete(app: &App, id: MessageId) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    let head = message(app, id)?.node_id;
    if !app.store.remove_message(id).map_err(internal)? {
        return Err(bad_request("that message does not wait any more"));
    }
    app.inbox_changed.notify_waiters();
    announce(app, head)?;
    Ok(())
}

pub(crate) fn go_on(app: &App, node: NodeId) -> Result<ChatInbox, RpcError> {
    let _order = app.clear_changes();
    let head = window(app, node)?.id;
    open(app, head)?;
    app.inbox_changed.notify_waiters();
    announce(app, head)
}

pub(crate) fn receive(app: &App, node: NodeId, on: bool) -> Result<ChatInbox, RpcError> {
    let _order = app.clear_changes();
    let head = window(app, node)?.id;
    (app.store.set_inbox_receives(head, on)).map_err(internal)?;
    announce(app, head)
}

pub(crate) fn pause(
    app: &App,
    head: NodeId,
    pause: Pause,
    why: Option<&str>,
) -> Result<(), RpcError> {
    app.store.pause_inbox(head, pause, why).map_err(internal)?;
    announce(app, head)?;
    Ok(())
}

pub(crate) fn stop(
    app: &App,
    node: Option<NodeId>,
    waited_before: &[NodeId],
) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    let only = node.map(|id| mode::window_head(&app.store, id));
    let only = only.transpose()?;
    let mut helpers = Ok(());
    for &head in waited_before
        .iter()
        .filter(|h| only.is_none_or(|o| o == **h))
    {
        let replied = app.cancel_turns(Some(head));
        helpers = helpers.and(app.stop_helpers_in_window_of(head));
        let inbox = app.store.chat_inbox(head).map_err(internal)?;
        let waits = inbox.waiting.iter().any(|m| !m.goes_along);
        if inbox.paused.is_none() && (replied || waits) {
            pause(app, head, Pause::Stopped, None)?;
        }
    }
    helpers
}

pub(crate) fn reply_stopped(app: &App, heads: &[NodeId]) -> Result<(), RpcError> {
    for &head in heads {
        let paused = app.store.stop_inbox(head).map_err(internal)?;
        let inbox = app.store.chat_inbox(head).map_err(internal)?;
        if paused && !inbox.waiting.is_empty() {
            let _order = app.clear_changes();
            announce(app, head)?;
        }
    }
    Ok(())
}

pub(crate) fn owner_spoke(app: &App, head: NodeId) {
    let told = app.store.open_inbox(head, None).map_err(internal);
    let told = told.and_then(|changed| match changed {
        true => announce(app, head).map(drop),
        false => Ok(()),
    });
    if let Err(e) = told {
        eprintln!(
            "clerse-daemon: the inbox of chat {head} stays paused: {}",
            e.message
        );
    }
}

fn open(app: &App, head: NodeId) -> Result<(), RpcError> {
    let last = last_reply(app, head)?;
    let told_to_end = app.is_told_to_end(head);
    let ended = last.filter(|n| told_to_end || n.status != NodeStatus::Streaming);
    (app.store.open_inbox(head, ended.map(|n| n.id))).map_err(internal)?;
    Ok(())
}

pub(crate) fn last_reply(app: &App, head: NodeId) -> Result<Option<Node>, RpcError> {
    let Some(tip) = app.store.line_tip(head).map_err(internal)? else {
        return Ok(None);
    };
    app.store.get_node(tip).map_err(internal)
}

pub(crate) fn announce(app: &App, head: NodeId) -> Result<ChatInbox, RpcError> {
    let inbox = read(app, head)?;
    app.emit_to_all(Event::ChatInboxUpdated {
        inbox: inbox.clone(),
    });
    Ok(inbox)
}

pub(crate) fn message(app: &App, id: MessageId) -> Result<ChatMessage, RpcError> {
    let found = app.store.message(id).map_err(internal)?;
    let (message, _) = found.ok_or_else(|| not_found(format!("no message {id}")))?;
    not_hidden(app, message.node_id)?;
    Ok(message)
}

pub(crate) fn window(app: &App, id: NodeId) -> Result<Node, RpcError> {
    let no_chat = || not_found(format!("no chat {id}"));
    let node = app.store.get_node(id).map_err(internal)?;
    refuse_agents_chat(&node.ok_or_else(no_chat)?)?;
    not_hidden(app, id)?;
    let head = mode::window_head(&app.store, id)?;
    (app.store.get_node(head).map_err(internal)?).ok_or_else(no_chat)
}

pub(crate) fn may_go(app: &App, taken: &Taken) -> Result<bool, RpcError> {
    let inbox = app.store.chat_inbox(taken.head).map_err(internal)?;
    let not_owed = notes_not_owed(app, taken.head)?;
    let goes = |id: &MessageId| {
        inbox.waiting.iter().any(|m| m.id == *id) && !not_owed.iter().any(|gone| gone == id)
    };
    Ok(inbox.paused.is_none() && goes(&taken.id) && taken.along.iter().all(goes))
}

pub(crate) fn is_current(app: &App, head: NodeId, reply: NodeId) -> Result<bool, RpcError> {
    let line = app.store.window_line_ids(head).map_err(internal)?;
    let reply = app.store.get_node(reply).map_err(internal)?;
    let epoch = app.store.window_epoch(head).map_err(internal)?;
    Ok(reply.is_some_and(|n| line.contains(&n.id) && n.content.session_epoch == epoch))
}

pub(crate) fn has_note(app: &App, head: NodeId) {
    notes_changed(app, head);
    app.inbox_changed.notify_waiters();
}

pub(crate) fn notes_changed(app: &App, head: NodeId) {
    tell(app, head, "the notes");
}

fn tell(app: &App, head: NodeId, what: &str) {
    if let Err(e) = announce(app, head) {
        let why = e.message;
        eprintln!("clerse-daemon: no window is told of {what} in the inbox of chat {head}: {why}");
    }
}

pub(crate) fn lost_notes(app: &App, heads: &[NodeId]) {
    for &head in heads {
        let is_hidden = app.store.is_hidden(head).is_ok_and(|hidden| hidden);
        if !is_hidden {
            notes_changed(app, head);
        }
    }
}

pub(crate) fn notes_along(
    app: &App,
    head: NodeId,
    line: &[Step],
) -> Result<Vec<(MessageId, String)>, RpcError> {
    let mut along = vec![];
    let notes = app.store.waiting_notes(head).map_err(internal)?;
    for (id, about) in notes.into_iter().filter(|(_, about)| about.goes_along()) {
        let is_true = match about {
            About::Quiet(runs, silence) => quiet::is_silent_on(app, line, runs, silence)?,
            About::SameFolder(other, _) => same_folder::is_there(app, other)?,
            About::HelperDone(_) | About::CommandDone(_) => true,
        };
        if is_true && let Some((note, _)) = app.store.message(id).map_err(internal)? {
            along.push((id, note.text));
        }
    }
    Ok(along)
}

fn notes_not_owed(app: &App, head: NodeId) -> Result<Vec<MessageId>, RpcError> {
    let mut not_owed = vec![];
    for (id, about) in app.store.waiting_notes(head).map_err(internal)? {
        let is_owed = match about {
            About::HelperDone(helper) => {
                let helper = app.store.agent(helper).map_err(internal)?;
                helper.map(|helper| spawned::is_owed(app, head, &helper))
            }
            About::CommandDone(shell) => {
                let shell = app.store.shell(shell).map_err(internal)?;
                shell.map(|shell| shells::is_owed(app, head, &shell))
            }
            About::Quiet(runs, silence) => Some(quiet::is_owed(app, head, runs, silence)),
            About::SameFolder(..) => Some(Ok(true)),
        };
        if !is_owed.transpose()?.unwrap_or(false) {
            not_owed.push(id);
        }
    }
    Ok(not_owed)
}

pub(crate) fn remove_notes_not_owed(app: &App, head: NodeId) -> Result<(), RpcError> {
    remove(app, head, &notes_not_owed(app, head)?)
}

pub(crate) fn remove_notes(
    app: &App,
    head: NodeId,
    which: impl Fn(&About) -> bool,
) -> Result<(), RpcError> {
    let notes = app.store.waiting_notes(head).map_err(internal)?;
    let gone = notes.into_iter().filter(|(_, about)| which(about));
    remove(app, head, &gone.map(|(id, _)| id).collect::<Vec<_>>())
}

fn remove(app: &App, head: NodeId, notes: &[MessageId]) -> Result<(), RpcError> {
    for &id in notes {
        app.store.remove_message(id).map_err(internal)?;
    }
    if !notes.is_empty() {
        announce(app, head)?;
    }
    Ok(())
}
