use crate::App;
use crate::drivers::Purpose;
use crate::drivers::remote::Remote;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::reply;
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::{accounts, mode};
use crate::in_time::{InOrder, LockOrder, in_order, lock};
use clerse_protocol::{
    ChatRemoteControl, Driver, ErrorCode, Event, Node, NodeId, ProjectId, RemoteControl, RpcError,
};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;

const ENDS_WITHIN: Duration = Duration::from_secs(5);
const REPLACED: &str = "The chat went on in another process, and remote control ended.";
const NO_PROCESS: &str = "Send a message first: Claude Code is not running in this chat.";
const OLD_MODE: &str = "Claude Code still runs in the old permission mode. Remote control works \
                        after your next message.";
const NOT_CLAUDE: &str = "Remote control is Claude Code's own: only a chat with Claude has it.";
pub(crate) const PHONE_IS_LEFT: &str =
    "A message from your phone got no answer: its chat had ended or could not go on.";
const STILL_ON: &str = "Remote control of this chat is still on. Switch it off, then try again.";

#[derive(Clone)]
pub(crate) struct Attended {
    pub reply: NodeId,
    pub project_id: ProjectId,
    pub purpose: Purpose,
    pub remote: Remote,
}

impl Attended {
    fn is_in(&self, app: &App, head: NodeId) -> bool {
        app.window_of(self.reply) == Some(head)
    }
}

#[derive(Default)]
pub(crate) struct Remotes(Mutex<Vec<Attended>>);

impl Remotes {
    fn all(&self) -> InOrder<MutexGuard<'_, Vec<Attended>>> {
        in_order(LockOrder::Remotes, || lock(&self.0))
    }
}

fn tell(app: &App, node_id: NodeId, project_id: ProjectId, remote_control: RemoteControl) {
    let chat = ChatRemoteControl {
        node_id,
        remote_control,
    };
    app.emit(project_id, Event::ChatRemoteControlUpdated { chat });
}

pub(crate) fn attends(app: &Arc<App>, now: Attended) {
    let Some(head) = app.window_of(now.reply) else {
        return;
    };
    let mut all = app.remotes.all();
    let is_known = |a: &&Attended| a.remote.is_same(&now.remote);
    if let Some(known) = all.iter_mut().find(|a| a.remote.is_same(&now.remote))
        && known.is_in(app, head)
    {
        *known = now;
        return;
    }
    let is_new = !all.iter().any(|a| is_known(&a));
    let before = all.extract_if(.., |a| is_known(&&*a) || a.is_in(app, head));
    let mut stands = RemoteControl::Off;
    for older in before.collect::<Vec<_>>() {
        let was = older.remote.state();
        let state = match was.is_on() {
            true => replaced(app, &older),
            false => was,
        };
        if !older.remote.is_same(&now.remote) {
            stands = state;
        }
    }
    now.remote.set(stands.clone());
    if is_new && !now.remote.has_ended() {
        let changes = now.remote.changes();
        let told = stands.clone();
        app.spawn(follow(app.clone(), now.remote.clone(), changes, told));
    }
    if !now.remote.has_ended() || stands != RemoteControl::Off {
        all.push(now);
    }
}

fn replaced(app: &Arc<App>, older: &Attended) -> RemoteControl {
    let state = RemoteControl::Lost {
        reason: REPLACED.into(),
        for_good: true,
    };
    if let Some(head) = app.window_of(older.reply) {
        tell(app, head, older.project_id, state.clone());
    }
    let (app_c, remote) = (app.clone(), older.remote.clone());
    app.spawn(async move { off_or_end(&app_c, &remote).await });
    state
}

async fn follow(
    app: Arc<App>,
    remote: Remote,
    mut changes: watch::Receiver<RemoteControl>,
    mut told: RemoteControl,
) {
    let mut has_ended = false;
    while !has_ended {
        tokio::select! {
            biased;
            () = remote.ended() => has_ended = true,
            Ok(()) = changes.changed() => {}
        }
        let mut all = app.remotes.all();
        let state = remote.state();
        let Some(at) = all.iter().position(|a| a.remote.is_same(&remote)) else {
            continue;
        };
        if told != state {
            if let Some(head) = app.window_of(all[at].reply) {
                tell(&app, head, all[at].project_id, state.clone());
            }
            told = state;
        }
        if has_ended && remote.has_phone_message() {
            reply::notice(&app, all[at].project_id, PHONE_IS_LEFT.into());
        }
        if has_ended && told == RemoteControl::Off {
            all.remove(at);
        }
    }
}

fn node_and_head(app: &App, node_id: NodeId) -> Result<(Node, NodeId), RpcError> {
    let node = app.store.get_node(node_id).map_err(internal)?;
    let node = node.ok_or_else(|| not_found(format!("no node {node_id}")))?;
    not_hidden(app, node_id)?;
    Ok((node, mode::window_head(&app.store, node_id)?))
}

fn of_window(app: &App, head: NodeId) -> Option<Attended> {
    let all = app.remotes.all();
    all.iter().find(|a| a.is_in(app, head)).cloned()
}

pub(crate) fn get(app: &App, node_id: NodeId) -> Result<ChatRemoteControl, RpcError> {
    let (_, head) = node_and_head(app, node_id)?;
    let remote_control = of_window(app, head).map_or_else(Default::default, |a| a.remote.state());
    Ok(ChatRemoteControl {
        node_id: head,
        remote_control,
    })
}

fn is_in_the_windows_mode(app: &App, its: &Attended, head: NodeId) -> Result<bool, RpcError> {
    let reply = app.store.get_node(its.reply).map_err(internal)?;
    let reply = reply.ok_or_else(|| not_found(format!("no node {}", its.reply)))?;
    let mode = mode::for_account(&app.store, head, reply.account_id)?;
    Ok(its.purpose == Purpose::Chat { mode })
}

pub(crate) fn keeps_an_old_mode(app: &App, reply: NodeId) -> bool {
    let Some(head) = app.window_of(reply) else {
        return false;
    };
    let Some(its) = of_window(app, head).filter(|a| a.remote.is_on()) else {
        return false;
    };
    let _modes = app.mode_changes();
    match is_in_the_windows_mode(app, &its, head) {
        Ok(is_in_it) => !is_in_it,
        Err(e) => {
            eprintln!(
                "clerse-daemon: the mode of chat {head} is unread, so its process ends: {e:?}"
            );
            true
        }
    }
}

pub(crate) fn switch_on(app: &App, node_id: NodeId) -> Result<ChatRemoteControl, RpcError> {
    let _modes = app.mode_changes();
    let _order = app.clear_changes();
    let (node, head) = node_and_head(app, node_id)?;
    refuse_agents_chat(&node)?;
    let last = app.store.line_tip(head).map_err(internal)?;
    let last = last.map(|tip| app.store.get_node(tip)).transpose();
    let last = last.map_err(internal)?.flatten().unwrap_or(node);
    if accounts::row(app, last.account_id)?.driver != Driver::Claude {
        return Err(bad_request(NOT_CLAUDE));
    }
    let its = of_window(app, head).filter(|a| !a.remote.has_ended());
    let its = its.ok_or_else(|| bad_request(NO_PROCESS))?;
    if !is_in_the_windows_mode(app, &its, head)? {
        return Err(bad_request(OLD_MODE));
    }
    if app.live.ends_once_it_rests(&its.remote) {
        return Err(bad_request(NO_PROCESS));
    }
    its.remote.switch_on();
    Ok(ChatRemoteControl {
        node_id: head,
        remote_control: its.remote.state(),
    })
}

pub(crate) fn switch_off(
    app: &Arc<App>,
    node_id: NodeId,
) -> Result<impl Future<Output = Result<ChatRemoteControl, RpcError>> + Send + use<>, RpcError> {
    let (node, head) = node_and_head(app, node_id)?;
    refuse_agents_chat(&node)?;
    let its = of_window(app, head);
    let asked = its.map(|a| {
        let answer = a.remote.is_on().then(|| a.remote.switch_off());
        if answer.is_none() {
            a.remote.set(RemoteControl::Off);
        }
        (a.remote, answer)
    });
    let app = app.clone();
    Ok(async move {
        if let Some((remote, answer)) = asked {
            if let Some(answer) = answer {
                answer.await.map_err(internal)?;
            }
            if remote.has_ended() {
                forget(&app, &remote);
            }
        }
        Ok(ChatRemoteControl {
            node_id: head,
            remote_control: RemoteControl::Off,
        })
    })
}

fn forget(app: &App, ended: &Remote) {
    ended.set(RemoteControl::Off);
    let mut all = app.remotes.all();
    for its in all.extract_if(.., |a| a.remote.is_same(ended)) {
        if let Some(head) = app.window_of(its.reply) {
            tell(app, head, its.project_id, RemoteControl::Off);
        }
    }
}

async fn off_or_end(app: &App, remote: &Remote) {
    let Err(why) = remote.switch_off().await else {
        return;
    };
    eprintln!("clerse-daemon: remote control stays on, so its process ends: {why}");
    app.live.end_remote(remote);
    if timeout(ENDS_WITHIN, remote.ended()).await.is_err() {
        eprintln!("clerse-daemon: a process with remote control on has not ended yet");
    }
}

fn on_among(app: &App, is_its: impl Fn(NodeId) -> bool) -> Vec<Remote> {
    let all = app.remotes.all();
    let on = all.iter().filter(|a| a.remote.is_on() && is_its(a.reply));
    on.map(|a| a.remote.clone()).collect()
}

pub(crate) fn is_on_among(app: &App, is_its: impl Fn(NodeId) -> bool) -> bool {
    !on_among(app, is_its).is_empty()
}

pub(crate) async fn off_among(app: &Arc<App>, is_its: impl Fn(NodeId) -> bool) {
    let mut asked = JoinSet::new();
    for remote in on_among(app, is_its) {
        let app = app.clone();
        asked.spawn(async move { off_or_end(&app, &remote).await });
    }
    asked.join_all().await;
}

pub(crate) async fn off_in(app: &Arc<App>, head: NodeId) {
    off_among(app, |reply| app.window_of(reply) == Some(head)).await;
}

pub(crate) fn takes_phone_message(app: &App, head: NodeId) -> bool {
    of_window(app, head).is_some_and(|a| !a.remote.has_ended() && a.remote.is_phone_message_taken())
}

pub(crate) fn refuse_on(app: &App, head: NodeId) -> Result<(), RpcError> {
    match is_on_among(app, |reply| app.window_of(reply) == Some(head)) {
        true => Err(still_on()),
        false => Ok(()),
    }
}

pub(crate) fn still_on() -> RpcError {
    RpcError::new(ErrorCode::Busy, STILL_ON)
}
