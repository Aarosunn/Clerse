//! Opening a thread, and what is checked before anything is sent to it: its rights, MCP servers
//! and trusted folders.

use super::super::command::path_text;
use super::super::wire::{Access, Open, Opened, Rights, ThreadOptions};
use super::receive::thread_of;
use super::{Connection, STOPPED, ThreadEvents, take, warn};
use crate::drivers::rpc::inbox::inbox;
use crate::drivers::rpc::link::Error;
use crate::features::agent_tools::SERVER;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

impl Connection {
    /// Opens a thread. Its messages, and those of its subagents, go to the returned
    /// [`ThreadEvents`] from the first one on.
    ///
    /// [`Error::OtherRights`] if Codex does not give exactly the access asked for, or if a new thread
    /// marks a folder as trusted: that would let the folder's own settings change later chats.
    pub async fn open_thread(
        &self,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<(Opened, ThreadEvents), Error> {
        let trusted = match open {
            Open::New { .. } => self.trusted_folders(options).await?,
            Open::Resume { .. } | Open::Fork { .. } => None, // these never mark one (recorded)
        };
        let mut asked = options.clone();
        if options.access == Access::Aside {
            self.turn_tools_off(&mut asked).await?;
        }
        let (method, params) = open.request(&asked);
        let limits = &self.shared.link.limits;
        let (slot, messages) = inbox(limits);
        let mut events = ThreadEvents {
            thread_id: String::new(),
            messages,
            shared: self.shared.clone(),
        };
        // Its messages follow the reply at once, so the reader itself must put it in place.
        let shared = self.shared.clone();
        let narrow = open.widen(options.access, "").is_some();
        let opens = move |result: &Value| {
            if let Some(thread_id) = thread_of(result) {
                if narrow {
                    shared.state().narrow.insert(thread_id.to_owned());
                }
                shared.give_thread(thread_id, slot);
            }
        };
        let reply = (self.shared.link)
            .call(method, params, Some(Box::new(opens)), limits.open)
            .await?;
        let mut opened = Opened::parse(&reply).ok_or(Error::BadReply { method })?;
        events.thread_id = opened.thread_id.clone();
        // From here on an error drops `events`, which gives the thread up.
        let settings;
        let rights = match open.widen(options.access, &opened.thread_id) {
            Some(params) => {
                settings = self.shared.change(&opened.thread_id, params).await?;
                Rights::settings(&settings)
            }
            None => Rights::opened(&reply),
        };
        let mut differs = options.access.differs(&rights);
        opened.cwd = rights.cwd.clone();
        if let Some(before) = trusted {
            let now = self.trusted_folders(options).await?.unwrap_or_default();
            let marked = now.difference(&before);
            differs.extend(marked.map(|f| format!("it now trusts {f} in your Codex settings")));
        }
        if options.access == Access::Aside {
            differs.extend(self.servers_on(&opened.thread_id).await?);
        }
        if !differs.is_empty() {
            return Err(Error::OtherRights(differs));
        }
        opened.access = Some(options.access);
        Ok((opened, events))
    }

    /// The user's Codex config as it holds in a folder. It can have keys of theirs: take what is
    /// needed, never log or keep it.
    async fn config(&self, options: &ThreadOptions) -> Result<Value, Error> {
        let params = json!({ "cwd": path_text(&options.cwd) });
        let mut reply = self.request("config/read", params).await?;
        Ok(take(&mut reply, "config"))
    }

    /// Asks for a thread without the tools that the sandbox does not hold: those of MCP servers (the
    /// user's own, those of apps and plugins, and ours), the web search and the making of images.
    /// Whether that worked, [`Self::servers_on`] says for the servers; for the other two nothing does.
    async fn turn_tools_off(&self, options: &mut ThreadOptions) -> Result<(), Error> {
        let config = match self.config(options).await {
            Ok(config) => config,
            Err(e) if e.not_served() => Value::Null,
            Err(e) => return Err(e),
        };
        let servers = config["mcp_servers"].as_object().into_iter().flatten();
        let mut off: Map<_, _> = servers
            .map(|(name, _)| (name.clone(), json!({ "enabled": false })))
            .collect();
        // No config names ours, and Codex takes no server without a command. This one does nothing,
        // should it be started all the same.
        off.entry(SERVER)
            .or_insert_with(|| json!({ "command": "true", "enabled": false }));
        let features = json!({
            "apps": false,
            "plugins": false,
            "image_generation": false,
            "standalone_web_search": false,
        });
        options.config.insert("mcp_servers".into(), off.into());
        options.config.insert("features".into(), features);
        options
            .config
            .insert("web_search".into(), "disabled".into());
        Ok(())
    }

    /// What a thread has of MCP servers, in words. Empty: no tool, and none to come.
    pub(super) async fn servers_on(&self, thread: &str) -> Result<Vec<String>, Error> {
        let params = json!({ "threadId": thread, "detail": "toolsAndAuthOnly" });
        let servers = match self.shared.list("mcpServerStatus/list", params).await {
            Ok(servers) => servers,
            Err(e) if e.not_served() => {
                return Ok(vec!["it does not say which MCP servers it uses".into()]);
            }
            Err(e) => return Err(e),
        };
        // Without tools it may be starting: with an error instead of them, or by its status. One
        // without a status is not said to be off.
        let no_tools = |s: &Value| s["tools"].as_object().is_some_and(Map::is_empty);
        let off = |s: &Value| {
            no_tools(s)
                && s["toolsError"].is_null()
                && (s["runtimeStatus"].as_str()).is_some_and(|now| STOPPED.contains(&now))
        };
        let on = servers.iter().filter(|s| !off(s));
        Ok(on
            .map(|s| match &s["runtimeStatus"] {
                Value::Null if no_tools(s) => {
                    format!("the MCP server {} may be on: Codex does not say", s["name"])
                }
                Value::Null => format!("the MCP server {} is on", s["name"]),
                now => format!("the MCP server {} is not off but {now}", s["name"]),
            })
            .collect())
    }

    /// The folders the user's Codex config trusts. `None`: this Codex cannot say.
    async fn trusted_folders(
        &self,
        options: &ThreadOptions,
    ) -> Result<Option<BTreeSet<String>>, Error> {
        let config = match self.config(options).await {
            Ok(config) => config,
            Err(e) if e.not_served() => {
                let what = "cannot check that a new chat leaves its folder untrusted";
                self.shared.unchecked.call_once(|| warn(what, &e));
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let folders = config["projects"].as_object().into_iter().flatten();
        let trusted = folders.filter(|(_, folder)| folder["trust_level"] == "trusted");
        Ok(Some(trusted.map(|(path, _)| path.clone()).collect()))
    }
}
