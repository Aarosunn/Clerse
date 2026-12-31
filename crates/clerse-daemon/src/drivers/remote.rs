use clerse_protocol::RemoteControl;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::timeout;

const OFF_WITHIN: Duration = Duration::from_secs(5);
const ENDED: &str = "Claude Code ended, and remote control with it.";
const NO_ANSWER: &str = "Claude Code did not answer.";

type Done = oneshot::Sender<Result<(), String>>;

pub(crate) enum Switch {
    On,
    Off(Done),
}

pub(crate) type Switches = mpsc::UnboundedReceiver<Switch>;

#[derive(Clone)]
pub(crate) struct Remote {
    switch: mpsc::UnboundedSender<Switch>,
    state: Arc<watch::Sender<RemoteControl>>,
    phone: Arc<AtomicU8>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum OnPhone {
    Nothing,
    Waits,
    IsTaken,
}

impl Remote {
    pub(crate) fn new() -> (Self, Switches) {
        let (switch, switches) = mpsc::unbounded_channel();
        let (state, phone) = Default::default();
        let remote = Self {
            switch,
            state,
            phone,
        };
        (remote, switches)
    }

    pub(crate) fn without_process(state: RemoteControl) -> Self {
        let (remote, _) = Self::new();
        remote.set(state);
        remote
    }

    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.switch.same_channel(&other.switch)
    }

    pub(crate) fn has_ended(&self) -> bool {
        self.switch.is_closed()
    }

    pub(crate) async fn ended(&self) {
        self.switch.closed().await;
    }

    pub(crate) fn state(&self) -> RemoteControl {
        let state = self.state.borrow().clone();
        match state.is_on() && self.has_ended() {
            true => RemoteControl::Lost {
                reason: ENDED.into(),
                for_good: true,
            },
            false => state,
        }
    }

    pub(crate) fn is_on(&self) -> bool {
        self.state().is_on()
    }

    pub(crate) fn set(&self, new: RemoteControl) {
        self.state.send_if_modified(|state| {
            let changed = *state != new;
            *state = new;
            changed
        });
    }

    pub(crate) fn phone_message(&self, now: OnPhone) {
        self.phone.store(now as u8, Ordering::Relaxed);
    }

    pub(crate) fn has_phone_message(&self) -> bool {
        self.phone.load(Ordering::Relaxed) != OnPhone::Nothing as u8
    }

    pub(crate) fn is_phone_message_taken(&self) -> bool {
        self.phone.load(Ordering::Relaxed) == OnPhone::IsTaken as u8
    }

    pub(crate) fn changes(&self) -> watch::Receiver<RemoteControl> {
        self.state.subscribe()
    }

    pub(crate) fn switch_on(&self) {
        if !self.is_on() {
            self.set(RemoteControl::Connecting);
        }
        self.tell(Switch::On);
    }

    fn tell(&self, to: Switch) {
        if self.switch.send(to).is_err() {
            eprintln!("clerse-daemon: remote control is not switched: Claude Code has ended");
        }
    }

    pub(crate) fn switch_off(&self) -> impl Future<Output = Result<(), String>> + Send + use<> {
        let (done, answer) = oneshot::channel();
        self.tell(Switch::Off(done));
        async move {
            match timeout(OFF_WITHIN, answer).await {
                Ok(Ok(answer)) => answer,
                Ok(Err(_ended)) => Ok(()),
                Err(_) => Err(NO_ANSWER.into()),
            }
        }
    }
}
