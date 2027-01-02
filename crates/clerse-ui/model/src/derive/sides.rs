use clerse_protocol::{Agent, AgentStatus, Shell, ShellStatus, ToolCall};
use clerse_theme::components::{AgentLook, SideMark};

use super::parse_cache::Said;
use super::windows::window_of_a_reply_sent_again;
use super::*;
use crate::canvas::scene::{ToolRow, ToolState};
use crate::chat::pane::WindowKind;
use crate::chat::side::{
    self, AgentFacts, Entry, Facts, Head, ShellFacts, ShellTime, Side, Tab, side_win,
};
use crate::state::side_windows::{SideId, SideKey, SideKind, SideTabs};
use crate::state::{sentence, stops_alone_at};

pub type Sides = HashMap<SideKey, Vec<Entry>>;

#[derive(Clone, Copy)]
struct Place {
    window: NodeId,
    cleared: bool,
}

fn places(ctx: &Ctx) -> IdMap<NodeId, Place> {
    let mut out = IdMap::default();
    for (&window, line) in ctx.lines {
        for s in line {
            for (nodes, cleared) in [(&s.nodes, false), (&s.cleared, true)] {
                let ids = nodes.iter().map(|&i| ctx.model.nodes[i].id);
                out.extend(ids.map(|id| (id, Place { window, cleared })));
            }
        }
    }
    out
}

pub(super) fn lists(ctx: &Ctx, roots: impl Iterator<Item = NodeId>) -> Sides {
    let mut out: HashMap<SideKey, Vec<Started>> = HashMap::new();
    let mut known: Option<IdMap<NodeId, Place>> = None;
    for root in roots {
        let all = ctx.model.agents_of(root);
        let mut place_of = |reply: NodeId, outlives_it: bool| {
            let shown = known.get_or_insert_with(|| places(ctx)).get(&reply);
            shown.copied().or_else(|| {
                let window = outlives_it.then(|| window_of_a_reply_sent_again(ctx, reply))??;
                let cleared = true;
                Some(Place { window, cleared })
            })
        };
        for a in all.iter().filter(|a| a.parent_agent_id.is_none()) {
            let Some(at) = place_of(a.parent_node_id, is_helper(a)) else {
                continue;
            };
            let (kind, owner) = (SideKind::Agents, at.window);
            let key = SideKey { kind, owner };
            if at.cleared && !runs_or_is_open(ctx, key, all, a) {
                continue;
            }
            let look = agent_look(ctx.model.driver_of(a.parent_node_id));
            (out.entry(key).or_default()).push(started(ctx, all, a, look, 0));
        }
        for s in ctx.model.shells_of(root) {
            let runs = s.status == ShellStatus::Running;
            let Some(at) = place_of(s.parent_node_id, runs || has_a_tab(ctx, s)) else {
                continue;
            };
            let (kind, owner) = (SideKind::Shells, at.window);
            let key = SideKey { kind, owner };
            if at.cleared && !runs && !ctx.ui.sides.has(key, s.id) {
                continue;
            }
            let entry = shell_entry(ctx, s);
            (out.entry(key).or_default()).push((rank(kind, entry.mark), vec![entry]));
        }
    }
    (out.into_iter())
        .map(|(key, list)| (key, in_order(list).collect()))
        .collect()
}

fn has_a_tab(ctx: &Ctx, s: &Shell) -> bool {
    let mut open = ctx.ui.sides.iter();
    open.any(|(key, w)| key.kind == SideKind::Shells && w.tabs.contains(&s.id))
}

fn runs_or_is_open(ctx: &Ctx, key: SideKey, all: &[Agent], a: &Agent) -> bool {
    let mut under = all.iter().filter(|c| c.parent_agent_id == Some(a.id));
    a.status == AgentStatus::Running
        || ctx.ui.sides.has(key, a.id)
        || under.any(|c| runs_or_is_open(ctx, key, all, c))
}

type Started = (u8, Vec<Entry>);

fn started(ctx: &Ctx, all: &[Agent], a: &Agent, by: AgentLook, depth: usize) -> Started {
    let accounts = &ctx.model.accounts;
    let own = accounts.iter().find(|x| Some(x.id) == a.account_id);
    let look = own.map_or(by, |x| agent_look(x.driver));
    let own = agent_entry(ctx, a, look, depth);
    let under: Vec<Started> = (all.iter().filter(|c| c.parent_agent_id == Some(a.id)))
        .map(|c| started(ctx, all, c, look, depth + 1))
        .collect();
    let first = (under.iter().map(|(r, _)| *r)).fold(rank(SideKind::Agents, own.mark), u8::min);
    (first, std::iter::once(own).chain(in_order(under)).collect())
}

fn in_order(mut list: Vec<Started>) -> impl Iterator<Item = Entry> {
    list.sort_by_key(|(first, _)| *first);
    list.into_iter().flat_map(|(_, rows)| rows)
}

fn rank(kind: SideKind, m: SideMark) -> u8 {
    match m {
        SideMark::Failed if kind == SideKind::Shells => 0,
        SideMark::Stopped if kind == SideKind::Shells => 4,
        SideMark::Asks => 0,
        SideMark::Stuck => 1,
        SideMark::Running => 2,
        SideMark::Done | SideMark::Failed | SideMark::Stopped => 3,
    }
}

pub(super) fn show_on(ctx: &Ctx, sides: &Sides, w: &mut Win) {
    let (owner, replies) = (w.id as NodeId, w.turn_time.is_some());
    let of = |kind| sides.get(&SideKey { kind, owner });
    w.side.helpers = of(SideKind::Agents).map_or(0, |of| side::working(of));
    w.side.chips = (side::CHIPS.into_iter())
        .filter_map(|kind| {
            let open = ctx.model.side_list() == Some(SideKey { kind, owner });
            side::chip(kind, of(kind)?, open, replies)
        })
        .collect();
}

pub(super) fn open(ui: &UiState, sides: &Sides) -> Vec<(SideKey, SideTabs)> {
    let mut out: Vec<_> = (ui.sides.iter())
        .filter_map(|(key, w)| {
            let list = sides.get(&key)?;
            Some((key, w.only(|t| list.iter().any(|e| e.id == t))?))
        })
        .collect();
    out.sort_by_key(|(k, _)| (k.kind == SideKind::Shells, k.owner));
    out
}

pub(super) fn window(
    ctx: &Ctx,
    d: &mut Derived,
    list: &[Entry],
    (key, open): (SideKey, SideTabs),
    owner: &Win,
    rect: Rect,
) -> Option<Win> {
    let id = side_win(key.kind, open.shown);
    let shown = list.iter().find(|e| e.id == open.shown)?;
    let via = format!("via {}", owner.branch.as_deref().unwrap_or("main"));
    let (body, facts) = match key.kind {
        SideKind::Agents => {
            let a = agent(ctx.model, open.shown)?;
            agent_body(ctx, d, id, a, shown, via)
        }
        SideKind::Shells => shell_body(ctx.model, ctx.model.shell(open.shown)?, shown),
    };
    let tab = |t: &SideId| {
        let e = list.iter().find(|e| e.id == *t)?;
        Some(Tab {
            id: e.id,
            name: match key.kind {
                SideKind::Agents => e.name.clone(),
                SideKind::Shells => shells::tab_name(&e.name),
            },
            tip: match key.kind {
                SideKind::Agents => {
                    format!("{}: {}", e.name, side::state_word(e.mark).to_lowercase())
                }
                SideKind::Shells => format!("{}: {}", e.name, e.now),
            },
            mark: e.mark,
        })
    };
    let lit = ctx.ui.lit_over(ctx.selected_win) == Some(LitOn::Side(key));
    Some(Win {
        section: owner.section,
        status: match shown.mark {
            _ if key.kind == SideKind::Shells => TabStatus::None,
            SideMark::Running => TabStatus::Running,
            SideMark::Asks => TabStatus::Waiting,
            _ => TabStatus::None,
        },
        scroll_end: true,
        pane: Some(match key.kind {
            SideKind::Agents => WindowKind::Agent,
            SideKind::Shells => WindowKind::Shell,
        }),
        side: Side {
            chips: vec![],
            helpers: 0,
            head: Some(Box::new(Head {
                key,
                lit,
                tabs: open.tabs.iter().filter_map(tab).collect(),
                shown: open.shown,
                facts,
                agent: match key.kind {
                    SideKind::Shells => Some(owner.agent()),
                    SideKind::Agents => shown.whose.as_ref().map(|(look, _)| *look),
                },
            })),
        },
        ..Win::new(id, WinKind::Thread, shown.name.clone(), rect, body)
    })
}

fn agent(model: &Model, id: SideId) -> Option<&Agent> {
    model.agent(id)
}

fn call_of<'a>(model: &'a Model, a: &Agent) -> Option<&'a ToolCall> {
    let n = model.message(a.parent_node_id)?;
    n.content.tools.iter().find(|t| t.id == a.tool_call_id)
}

fn asked_of<'a>(model: &'a Model, a: &'a Agent) -> &'a str {
    let task = || Some(model.agent_chat(a.id).first()?.content.text.as_str());
    let told = |s: &&str| !s.trim().is_empty();
    (call_of(model, a))
        .and_then(|t| t.input.get("prompt")?.as_str())
        .filter(told)
        .or_else(|| task().filter(told))
        .unwrap_or(&a.description)
}

fn answer_of<'a>(model: &'a Model, a: &Agent) -> Option<&'a str> {
    if a.status == AgentStatus::Running {
        return None;
    }
    let said = (model.agent_chat(a.id).iter().rev())
        .find(|n| n.role == Role::Assistant && !n.content.text.trim().is_empty())
        .map(|n| n.content.text.as_str());
    let returned = || {
        let call = call_of(model, a)?;
        let told = match a.status {
            AgentStatus::Failed => call.is_error,
            _ => a.child_node_id.is_none(),
        };
        let told = told && a.account_id.is_none();
        (call.result.as_deref()).filter(|r| told && !r.trim().is_empty())
    };
    said.or_else(returned)
}

fn failure_of<'a>(model: &'a Model, a: &Agent) -> Option<&'a str> {
    let reply = (model.agent_chat(a.id).iter()).rfind(|n| n.role == Role::Assistant)?;
    let failed = a.status == AgentStatus::Failed;
    reply.content.error.as_deref().filter(|_| failed)
}

pub fn agent_text(model: &Model, id: SideId, item: usize) -> Option<String> {
    let a = agent(model, id)?;
    let text = match item {
        0 => asked_of(model, a),
        _ => answer_of(model, a)?,
    };
    Some(text.to_string())
}

fn agent_requests<'a>(model: &'a Model, a: &Agent) -> impl Iterator<Item = &'a PermissionRequest> {
    let id = a.id;
    (model.permissions.iter())
        .filter(move |r| r.agent_id == Some(id) && Some(r.project_id) == model.project)
}

pub(super) fn agent_mark(model: &Model, a: &Agent) -> SideMark {
    match a.status {
        AgentStatus::Failed => SideMark::Failed,
        AgentStatus::Stopped => SideMark::Stopped,
        AgentStatus::Done | AgentStatus::Unknown => SideMark::Done,
        AgentStatus::Running if agent_requests(model, a).next().is_some() => SideMark::Asks,
        AgentStatus::Running if a.asks_folder => SideMark::Asks,
        AgentStatus::Running if a.stuck.is_some() => SideMark::Stuck,
        AgentStatus::Running => SideMark::Running,
    }
}

fn model_of(model: &Model, a: &Agent) -> Option<String> {
    let chat = model.message(a.parent_node_id).map(|n| n.account_id);
    let on = a.account_id.or(chat).unwrap_or(FIRST_ACCOUNT);
    let name = (a.model.as_deref()).map(|m| model_display(&model.accounts, on, m));
    let Some(account) = a.account_id else {
        return name;
    };
    if chat == Some(account) {
        return name.map(|name| with_account(&model.accounts, account, name));
    }
    let own = model.accounts.iter().find(|own| own.id == account);
    let whose = own.map_or_else(|| format!("account {account}"), |own| own.name.clone());
    let both = name.into_iter().chain([whose]);
    Some(both.collect::<Vec<_>>().join(" \u{b7} "))
}

fn runs_on(model: &Model, a: &Agent) -> Option<String> {
    let name = model_of(model, a)?;
    Some(match &a.effort {
        Some(effort) => format!("{name} {}", effort_label(effort)),
        None => name,
    })
}

fn first_line(s: &str) -> String {
    plain_line(s.lines().find(|l| !l.trim().is_empty()).unwrap_or(""))
}

fn tools(n: u32) -> String {
    format!("{n} tool{}", if n == 1 { "" } else { "s" })
}

pub(super) fn name_of(a: &Agent) -> String {
    let name = [Some(&a.description), a.agent_type.as_ref()];
    (name.into_iter().flatten().map(|s| first_line(s)))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "Agent".into())
}

fn agent_entry(ctx: &Ctx, a: &Agent, look: AgentLook, depth: usize) -> Entry {
    let model = ctx.model;
    let mark = agent_mark(model, a);
    let silent = quiet::is_silent(model, a);
    let answer = || {
        let said = a.answer.as_deref().filter(|_| mark != SideMark::Stopped);
        said.or_else(|| failure_of(model, a))
            .or_else(|| answer_of(model, a))
            .map(|said| first_line(&shown(said)))
    };
    let now = match mark {
        SideMark::Asks => (agent_requests(model, a).next())
            .map(|r| first_line(r.description.as_ref().unwrap_or(&r.tool_name)))
            .or_else(|| a.stuck.clone())
            .unwrap_or_default(),
        SideMark::Stuck => a.stuck.clone().unwrap_or_default(),
        SideMark::Running if silent => "No sign for 20 minutes".into(),
        SideMark::Running => (a.recent_tools.first().cloned()).unwrap_or_else(|| "Starting".into()),
        SideMark::Failed => answer().unwrap_or_else(|| side::state_word(mark).into()),
        SideMark::Stopped => "Stopped".into(),
        SideMark::Done => answer().unwrap_or_else(|| "Done".into()),
    };
    let ran = a.ended_at.unwrap_or(ctx.clock.now_ms()) - a.started_at;
    let secs = ran / 1000;
    let going = side::unfinished(mark);
    let mut nums = side::ran_for(secs, going);
    if going {
        nums = format!("{} \u{b7} {nums}", tools(a.tool_call_count));
    }
    let whose = runs_on(model, a);
    Entry {
        id: a.id,
        depth,
        name: name_of(a),
        mark,
        whose: Some((look, whose.unwrap_or_else(|| look.name().to_string()))),
        now,
        nums,
        secs,
        since: None,
        unseen: false,
        helper: is_helper(a),
        silent,
    }
}

fn conversation(ctx: &Ctx, d: &mut Derived, id: WinId, a: &Agent) -> Vec<Item> {
    let mut items = vec![];
    let nodes = ctx.model.agent_chat(a.id);
    let ran_in = (nodes.first()).map_or_default(|n| RanIn::of(ctx.model, n));
    for n in nodes.iter().filter(|n| !n.content.replaced) {
        let rows = match n.role {
            Role::User => vec![Item::user(written_by_you(n.id, &n.content.text, false))],
            Role::Assistant => {
                let mut rows = reply_rows(ctx, n, None, &Left::Words, &ran_in);
                rows.extend(quiet::line(ctx.model, n, &ctx.clock).map(Item::Quiet));
                rows
            }
            Role::Unknown => vec![],
        };
        for it in rows {
            d.node_of_item.insert((id, items.len()), n.id);
            items.push(it);
        }
    }
    items
}

fn record(ctx: &Ctx, a: &Agent, mark: SideMark) -> Vec<Item> {
    let model = ctx.model;
    let mut items = vec![Item::user(written_by_you(
        Said::Agent(a.id),
        asked_of(model, a),
        false,
    ))];
    for (i, label) in a.recent_tools.iter().enumerate().rev() {
        let (verb, target) = label.split_once(' ').unwrap_or((label, ""));
        items.push(Item::Tool(ToolRow {
            verb: verb.into(),
            target: target.into(),
            file: None,
            stat: None,
            time: None,
            state: match i {
                0 if mark == SideMark::Running => ToolState::Running,
                0 if mark == SideMark::Asks => ToolState::Waiting,
                _ => ToolState::Done,
            },
            index: a.recent_tools.len() - 1 - i,
            opens: false,
            also: None,
            background: None,
            command: None,
        }));
    }
    if let Some(answer) = answer_of(model, a) {
        items.push(match mark {
            SideMark::Failed => Item::Failed {
                why: first_line(&shown(answer)),
                more: last_words(answer),
            },
            _ => Item::reply(
                parsed(Said::Agent(a.id), 0, answer, false, false),
                vec![],
                false,
            ),
        });
    }
    if mark == SideMark::Stopped {
        items.push(Item::Stopped(None));
    }
    match ctx.ui.tools_min {
        true => items::minimise(items),
        false => items,
    }
}

fn agent_body(
    ctx: &Ctx,
    d: &mut Derived,
    id: WinId,
    a: &Agent,
    e: &Entry,
    via: String,
) -> (Body, Facts) {
    let model = ctx.model;
    let going = side::unfinished(e.mark);
    let mut items = conversation(ctx, d, id, a);
    if items.is_empty() {
        items = record(ctx, a, e.mark);
    }
    for r in agent_requests(model, a) {
        (d.request_of_item).insert((id, items.len()), r.request_id.clone());
        let front = model.front_request() == Some(r.request_id.as_str());
        items.push(Item::Permission(card(
            model,
            r,
            front,
            ctx.ui.asks_open.contains(&r.request_id),
            &ctx.clock,
        )));
    }
    let ran = side::ran_for(e.secs, going);
    let mut nums = format!("{} \u{b7} {ran}", tools(a.tool_call_count));
    if let Some(m) = runs_on(model, a) {
        nums = format!("{nums} \u{b7} {m}");
    }
    let label = model_of(model, a).unwrap_or_else(|| "Model".into());
    let composer = off_box(via, going, label);
    let facts = AgentFacts {
        task: first_line(asked_of(model, a)),
        mark: e.mark,
        stops: stops_alone_at(a).is_some(),
        steps: plan_steps(&a.steps),
        nums,
        why: (e.mark.hot() && !e.now.is_empty() && e.now != side::state_word(e.mark))
            .then(|| e.now.clone()),
    };
    (
        Body::Thread {
            items: items.into(),
            composer,
        },
        Facts::Agent(facts),
    )
}

fn off_box(via: String, going: bool, model: String) -> Composer {
    Composer::Full {
        branch: via,
        placeholder: match going {
            true => "Can't message a running agent yet".into(),
            false => "This agent is finished".into(),
        },
        mode: "normal",
        context_tokens: String::new(),
        agents: Default::default(),
        context_fill: 0.,
        context_base: None,
        model_id: None,
        context: context_data(None, None, None, 0, CONTEXT_MAX as u64, &model).into(),
        model,
        effort: String::new(),
        repos: None,
        copies: None,
    }
}

fn shell_entry(ctx: &Ctx, s: &Shell) -> Entry {
    let word = shell_word(s);
    let ran = shell_ran(s);
    let key = |t: &SideTabs| t.shown == s.id;
    Entry {
        id: s.id,
        depth: 0,
        name: command_line(s),
        mark: shells::shell_mark(s),
        whose: None,
        now: match &ran {
            Some(ran) => format!("{word} \u{b7} {ran}"),
            None => word,
        },
        nums: String::new(),
        secs: 0,
        since: ran.is_none().then_some(s.started_at),
        helper: false,
        silent: false,
        unseen: ctx.model.shell_unseen(s)
            && !(ctx.ui.sides.iter()).any(|(k, t)| k.kind == SideKind::Shells && key(t)),
    }
}

fn shell_body(model: &Model, s: &Shell, e: &Entry) -> (Body, Facts) {
    let out = model.shell_output(s.id);
    let lines = (out.into_iter()).flat_map(super::super::chat::shells::Output::lines);
    let mut items = lines
        .map(|(n, line)| Item::Output { n, line })
        .collect::<Vec<_>>();
    let unread = out.and_then(|o| o.unread());
    items.extend(unread.map(|why| Item::Quiet(sentence(&shown(why)))));
    let mut state = shell_word(s);
    if let Some(first) = state.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let facts = ShellFacts {
        command: format!("$ {}", e.name),
        mark: e.mark,
        state,
        time: shell_ran(s).map_or(
            ShellTime::Since(model.by_our_clock(s.started_at)),
            ShellTime::Ran,
        ),
    };
    let composer = Composer::Absent;
    (
        Body::Thread {
            items: items.into(),
            composer,
        },
        Facts::Shell(facts),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::Event;

    fn rows(model: &Model) -> HashMap<SideId, (AgentLook, String, String)> {
        let d = derive(model, &UiState::default(), 0);
        let key = SideKey {
            kind: SideKind::Agents,
            owner: 1,
        };
        (d.sides[&key].iter().cloned())
            .map(|e| {
                let (look, whose) = e.whose.unwrap();
                (e.id, (look, whose, e.now))
            })
            .collect()
    }

    #[test]
    fn an_agent_on_an_account_of_its_own_is_named_by_that() {
        let rows = rows(&crate::fixtures::sides::any_model());
        let whose = |id: SideId| (rows[&id].0, &rows[&id].1[..]);
        let two = "Opus 5.5 \u{b7} Claude 2 Medium";
        assert_eq!(whose(1), (AgentLook::Claude, two));
        let codex = "GPT-5.6 Sol \u{b7} Codex Extra high";
        assert_eq!(whose(4), (AgentLook::Codex, codex));
        assert_eq!(whose(3), (AgentLook::Claude, "Haiku 5.5"), "its chat's");
        assert_eq!(whose(6), (AgentLook::Codex, "GPT-5.6 Terra"));
    }

    #[test]
    fn a_helpers_window_has_the_look_of_its_own_cli() {
        let model = crate::fixtures::sides::any_model();
        for (id, look) in [
            (1, AgentLook::Claude),
            (3, AgentLook::Claude),
            (4, AgentLook::Codex),
        ] {
            let (kind, owner) = (SideKind::Agents, 1);
            let mut ui = UiState::default();
            ui.sides.open(SideKey { kind, owner }, id);
            let d = derive(&model, &ui, 0);
            let mut side = d.scene.windows.iter().filter(|w| w.side.head.is_some());
            assert_eq!(side.next().unwrap().agent(), look, "helper {id}");
        }
    }

    #[test]
    fn an_agent_that_failed_says_why_and_how_long_it_ran() {
        let mut model = crate::fixtures::sides::any_model();
        let mut a = model.agents_of(1)[0].clone();
        a.status = AgentStatus::Failed;
        a.ended_at = Some(a.started_at + 3_400);
        let key = SideKey {
            kind: SideKind::Agents,
            owner: 1,
        };
        let mut ui = UiState::default();
        ui.sides.open(key, a.id);
        let mut said = |answer: Option<&str>| {
            a.answer = answer.map(Into::into);
            model.apply(Event::AgentUpdated { agent: a.clone() });
            let d = derive(&model, &ui, a.started_at + 3_600_000);
            let e = (d.sides[&key].iter().find(|e| e.id == a.id)).unwrap();
            let mut heads = d.scene.windows.iter().filter_map(|w| w.side.head.as_ref());
            let Facts::Agent(facts) = &heads.next().unwrap().facts else {
                panic!("an agent's window")
            };
            assert!(facts.nums.contains(" \u{b7} 3s"), "{}", facts.nums);
            (e.now.clone(), e.nums.clone(), facts.why.clone())
        };
        let limit = "You\u{2019}ve hit your usage limit.";
        let (now, nums, why) = said(Some(limit));
        assert_eq!((&now[..], &nums[..]), (limit, "3s"));
        assert_eq!(why.as_deref(), Some(limit));
        let (now, _, why) = said(None);
        assert_eq!((&now[..], why), ("Failed", None), "its state says that");
    }

    #[test]
    fn an_agent_on_another_account_than_its_chat_always_names_it() {
        let named = |chat: i64, agent: i64, with: Option<&str>| {
            let mut model = crate::fixtures::sides::any_model();
            let mut a = model.agents_of(1)[0].clone();
            let mut node = model.message(a.parent_node_id).unwrap().clone();
            node.account_id = chat;
            model.apply(Event::NodeUpdated { node });
            a.account_id = Some(agent);
            a.model = with.map(Into::into);
            model_of(&model, &a)
        };
        let opus = Some("claude-opus-5-5");
        for (chat, agent, with, says) in [
            (2, 1, opus, Some("Opus 5.5 \u{b7} Claude")),
            (2, 1, None, Some("Claude")),
            (1, 2, None, Some("Claude 2")),
            (1, 99, None, Some("account 99")),
            (1, 1, opus, Some("Opus 5.5")),
            (2, 2, opus, Some("Opus 5.5 \u{b7} Claude 2")),
            (2, 2, None, None),
        ] {
            assert_eq!(named(chat, agent, with).as_deref(), says, "{chat} {agent}");
        }
    }

    #[test]
    fn a_failed_agent_does_not_answer_with_what_its_call_returned() {
        let mut model = crate::fixtures::sides::any_model();
        let mut reply = model.message(2).unwrap().clone();
        reply.content.tools[3].result = Some(r#"{"agent":4,"status":"running"}"#.into());
        model.apply(Event::NodeUpdated { node: reply });
        assert_eq!(rows(&model)[&4].2, "Failed");
    }
}
