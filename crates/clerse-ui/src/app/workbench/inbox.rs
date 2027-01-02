use super::*;
use crate::app::ui_state::Menu;
use crate::canvas::scene::Sender;
use crate::chat::window::{AgentTalk, Waits, WaitsFrom};
use crate::hub::live::Action;
use crate::state::Wrote;
use clerse_protocol::Call;
use clerse_theme::components::WaitsHit;

impl Workbench {
    pub(super) fn waits_in(&self, win: WinId) -> Option<Waits> {
        let l = self.live_ref()?;
        let chat = l.daemon_window.get(&win)?.head;
        let inbox = l.model.inbox(chat)?;
        let rows = inbox.waiting.iter().map(|m| WaitsFrom {
            id: m.id,
            sender: l.model.sender(m.chat),
            says: m.says.clone(),
        });
        let (rows, halted) = (rows.collect::<Vec<_>>(), inbox.halted.clone());
        (halted.is_some() || !rows.is_empty()).then_some(Waits {
            chat,
            halted,
            asks: l.model.asks_about_folder(chat),
            rows,
        })
    }

    pub(super) fn senders_in(&self, body: &Body) -> HashMap<NodeId, Sender> {
        let (Some(l), Body::Thread { items, .. }) = (self.live_ref(), body) else {
            return HashMap::new();
        };
        let mut senders = HashMap::new();
        for it in items {
            if let Item::User { from: Some(by), .. } = it
                && let Some(chat) = by.chat
            {
                (senders.entry(chat)).or_insert_with(|| l.model.sender(Some(chat)));
            }
        }
        senders
    }

    pub(crate) fn agent_talk(&self) -> AgentTalk {
        let set = self.live_ref().and_then(|l| l.model.agent_talk);
        set.unwrap_or_default()
    }

    pub(super) fn show_what_he_wrote(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        for Wrote { node, own } in std::mem::take(&mut l.model.wrote) {
            let head = l.model.own_line(node).map_or(node, |line| line.head);
            if let Some(w) = self.windows.get(&l.win_of_line(head as WinId)) {
                w.update(cx, |t, cx| {
                    t.shows_sent(own);
                    cx.notify();
                });
            }
        }
    }

    pub(super) fn in_the_middle(&self, win: WinId) -> bool {
        let l = self.live_ref();
        let head = l.and_then(|l| Some((l, l.daemon_window.get(&win)?.head)));
        head.and_then(|(l, head)| l.model.place_of(head))
            .is_none_or(|place| place == 0)
    }

    pub(super) fn sync_receives(&mut self) {
        let Some((Menu::Attach, line)) = self.controls.open else {
            return;
        };
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let chat = (l.daemon_window.get(&l.win_of_line(line))).map(|w| w.head);
        self.controls.receives = chat.map(|chat| l.model.inbox(chat).and_then(|i| i.receives));
        let asks = chat.and_then(|chat| l.model.inbox_request(chat));
        l.ask(asks.into_iter().collect());
    }

    pub(crate) fn switch_receiving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.composer_win else {
            return;
        };
        self.with_live(window, cx, |l| {
            let chat = (l.daemon_window.get(&l.win_of_line(line))).map(|w| w.head);
            let switch = chat.and_then(|chat| l.model.switch_receiving(chat));
            l.send_all(switch.into_iter().collect());
        });
    }

    pub(super) fn waits_hit(
        &mut self,
        chat: NodeId,
        hit: WaitsHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let call = match hit {
            WaitsHit::Open(sender) => return self.go_to_sender(sender, window, cx),
            WaitsHit::Remove(message_id) => Call::MessageDelete { message_id },
            WaitsHit::GoOn => Call::MessageGoOn { node_id: chat },
            WaitsHit::More => return,
        };
        self.with_live(window, cx, |l| l.send_all(vec![call]));
    }

    fn go_to_sender(&mut self, chat: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let sender = self.live_ref().map(|l| l.model.sender(Some(chat)));
        let Some(Sender::Chat { id, project, .. }) = sender else {
            return;
        };
        self.leave_box(window, cx);
        self.with_live(window, cx, |l| {
            let node = Some(id);
            let calls = l.model.perform(Action::Open { project, node });
            l.send_all(calls);
        });
        self.view_goes_to(id as WinId);
        cx.notify();
    }
}
