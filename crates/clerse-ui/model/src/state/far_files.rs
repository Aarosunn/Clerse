//! Files and folders of the daemon's machine over its line, one piece under way for all together
//! (`REMOTE.md` §6, §7).

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clerse_protocol::{Call, MachineId, RpcError, UploadId, View, ViewId};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::channel::oneshot;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{Fetched, Model};
use crate::viewer::is_not_read_yet;

const SMALLEST: u32 = 4 * 1024;
const FIRST: u32 = 16 * 1024;
pub const LARGEST: u32 = 256 * 1024;
const QUICK: Duration = Duration::from_millis(250);
const SLOW: Duration = Duration::from_millis(500);
pub const LOOK_EVERY: Duration = Duration::from_secs(5);

/// What the ticker looks at again and again, for a far canvas only each `LOOK_EVERY`.
#[derive(Debug, Clone, Copy)]
pub enum Look {
    DockedFiles,
    Copies,
}

#[derive(Debug, Clone)]
pub enum What {
    Call(Call),
    Read(Call),
    Upload {
        upload: UploadId,
        bytes: Arc<[u8]>,
        from: usize,
    },
}

impl What {
    fn is_piece(&self) -> bool {
        !matches!(self, What::Call(_))
    }

    fn of_at_most(self, size: u32) -> Call {
        match self {
            What::Call(call) => call,
            What::Read(mut call) => {
                if let Call::FileRead { most, .. } | Call::PictureRead { most, .. } = &mut call {
                    *most = size;
                }
                call
            }
            What::Upload {
                upload,
                bytes,
                from,
            } => {
                let rest = &bytes[from.min(bytes.len())..];
                let piece = &rest[..rest.len().min(size as usize)];
                Call::UploadPiece {
                    upload,
                    from: from as u64,
                    data: STANDARD.encode(piece),
                }
            }
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum NoAnswer {
    Lost,
    Refused(RpcError),
}

type Answer = oneshot::Sender<Result<Value, RpcError>>;

#[derive(Debug)]
pub struct Job {
    machine: MachineId,
    what: What,
    answer: Answer,
}

#[derive(Debug, Clone)]
pub struct FarLine(UnboundedSender<Job>);

impl Default for FarLine {
    fn default() -> Self {
        FarLine(unbounded().0)
    }
}

impl FarLine {
    pub async fn ask<T: DeserializeOwned>(
        &self,
        machine: &MachineId,
        what: What,
    ) -> Result<T, NoAnswer> {
        let (answer, answered) = oneshot::channel();
        let job = Job {
            machine: machine.clone(),
            what,
            answer,
        };
        self.0.unbounded_send(job).map_err(|_| NoAnswer::Lost)?;
        let said = answered.await.map_err(|_| NoAnswer::Lost)?;
        let said = said.map_err(NoAnswer::Refused)?;
        serde_json::from_value(said).map_err(|e| {
            let code = clerse_protocol::ErrorCode::Unknown;
            let why = format!("the daemon's answer could not be read: {e}");
            NoAnswer::Refused(RpcError::new(code, why))
        })
    }
}

#[derive(Debug)]
struct Asked {
    call: Call,
    answer: Answer,
    piece_since: Option<Instant>,
}

#[derive(Debug)]
struct AskedFor {
    updated_at: i64,
    is_refused: bool,
}

#[derive(Debug)]
pub struct FarFiles {
    line: FarLine,
    pub work: Option<UnboundedReceiver<Job>>,
    waiting: VecDeque<Job>,
    asked: Vec<Asked>,
    size: u32,
    looked: [Option<Instant>; 2],
    card_picture_under_way: Option<ViewId>,
    card_pictures_asked: HashMap<ViewId, AskedFor>,
}

impl Default for FarFiles {
    fn default() -> Self {
        let (jobs, work) = unbounded();
        FarFiles {
            line: FarLine(jobs),
            work: Some(work),
            waiting: VecDeque::new(),
            asked: vec![],
            size: FIRST,
            looked: [None; 2],
            card_picture_under_way: None,
            card_pictures_asked: HashMap::new(),
        }
    }
}

fn next_size(size: u32, was_full: bool, took: Duration) -> u32 {
    let next = match took {
        _ if took > SLOW => size / 2,
        _ if took < QUICK && was_full => size * 2,
        _ => size,
    };
    next.clamp(SMALLEST, LARGEST)
}

fn was_full(call: &Call, answer: &Result<Value, RpcError>, size: u32) -> bool {
    let number = |name: &str| answer.as_ref().ok()?.get(name)?.as_u64();
    match call {
        Call::UploadPiece { data, .. } => data.len() / 4 * 3 >= size as usize,
        _ => number("bytes")
            .zip(number("from"))
            .is_some_and(|(all, from)| all.saturating_sub(from) >= u64::from(size)),
    }
}

impl FarFiles {
    pub fn is_due(&mut self, look: Look, now: Instant) -> bool {
        let last = &mut self.looked[look as usize];
        let is_due = last.is_none_or(|last| now.saturating_duration_since(last) >= LOOK_EVERY);
        if is_due {
            *last = Some(now);
        }
        is_due
    }

    fn goes(&mut self, job: Job) -> Option<Call> {
        if job.answer.is_canceled() {
            return None;
        }
        let piece_since = job.what.is_piece().then(Instant::now);
        let call = job.what.of_at_most(self.size);
        self.asked.push(Asked {
            call: call.clone(),
            answer: job.answer,
            piece_since,
        });
        Some(call)
    }

    fn next_piece(&mut self) -> Vec<Call> {
        while self.asked.iter().all(|a| a.piece_since.is_none())
            && let Some(job) = self.waiting.pop_front()
        {
            if let Some(call) = self.goes(job) {
                return vec![call];
            }
        }
        vec![]
    }

    fn take(&mut self, call: &Call) -> Option<Asked> {
        let i = self.asked.iter().position(|a| a.call == *call)?;
        Some(self.asked.remove(i))
    }

    pub(super) fn answered(
        &mut self,
        call: &Call,
        said: &Result<Value, RpcError>,
    ) -> Option<Vec<Call>> {
        let asked = self.take(call)?;
        if let Some(since) = asked.piece_since {
            let full = was_full(call, said, self.size);
            self.size = next_size(self.size, full, since.elapsed());
        }
        drop(asked.answer.send(said.clone()));
        let is_for_the_canvas_too = matches!(call, Call::ViewList { .. });
        (!is_for_the_canvas_too).then(|| self.next_piece())
    }

    pub(super) fn lost(&mut self, call: &Call) -> bool {
        self.take(call).is_some()
    }

    pub(super) fn is_another_machine(&mut self) {
        self.connection_lost();
        self.card_pictures_asked.clear();
    }

    pub(super) fn connection_lost(&mut self) {
        self.waiting.clear();
        self.asked.clear();
        self.size = FIRST;
    }
}

impl Model {
    pub fn far_line(&self) -> FarLine {
        self.far_files.line.clone()
    }

    pub fn far_job(&mut self, job: Job) -> Vec<Call> {
        if !self.connected || self.far_machine() != Some(&job.machine) {
            return vec![];
        }
        if job.what.is_piece() {
            self.far_files.waiting.push_back(job);
            return self.far_files.next_piece();
        }
        self.far_files.goes(job).into_iter().collect()
    }

    /// The next picture of a card to read, one after the other: a file that is opened meanwhile
    /// waits for one piece, not for all pictures. With it the `updated_at` it is read for.
    pub fn card_picture_to_read(&mut self) -> Option<(ViewId, i64)> {
        let far = &self.far_files;
        if !self.connected || self.far_machine().is_none() || far.card_picture_under_way.is_some() {
            return None;
        }
        let is_to_read = |v: &&View| {
            let asked = far.card_pictures_asked.get(&v.id);
            let asked = asked.filter(|asked| asked.updated_at == v.updated_at);
            v.item.data_bytes.is_some()
                && asked.is_none_or(|asked| !asked.is_refused && is_not_read_yet(&v.item))
        };
        let next = self.views.iter().find(is_to_read)?;
        let next = (next.id, next.updated_at);
        self.far_files.card_picture_under_way = Some(next.0);
        Some(next)
    }

    pub fn card_picture_read(
        &mut self,
        machine: &MachineId,
        (id, at): (ViewId, i64),
        got: Fetched,
    ) {
        self.far_files.card_picture_under_way = None;
        let is_of_it = self.far_machine() == Some(machine);
        let card = self
            .views
            .iter_mut()
            .find(|v| v.id == id && v.updated_at == at);
        let Some(card) = card.filter(|_| is_of_it && got != Fetched::Lost) else {
            return;
        };
        let asked = AskedFor {
            updated_at: at,
            is_refused: !matches!(got, Fetched::Data(_)),
        };
        self.far_files.card_pictures_asked.insert(id, asked);
        match got {
            Fetched::Data(data) => {
                card.item.data = Some(data);
                self.views_rev += 1;
            }
            _ => {
                let why = format!("the picture of {} cannot be read", card.item.title);
                self.notice(why);
            }
        }
    }

    /// The card as the daemon told it, with the picture we have of it until the new one is read.
    pub(super) fn with_picture(&self, mut told: View) -> View {
        if is_not_read_yet(&told.item)
            && let Some(held) = self.views.iter().find(|v| v.id == told.id)
            && held.item.data_bytes == told.item.data_bytes
            && held.item.media_type == told.item.media_type
        {
            told.item.data.clone_from(&held.item.data);
        }
        told
    }

    pub fn is_of_far_files(&self, call: &Call) -> bool {
        self.far_files.asked.iter().any(|a| a.call == *call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::model;
    use clerse_protocol::{Can, ErrorCode, Hex32, MachineId};
    use futures::FutureExt;
    use serde_json::json;

    fn id(digit: &str) -> MachineId {
        MachineId(Hex32::try_from(digit.repeat(32)).unwrap())
    }

    fn meets(m: &mut Model, digit: &str, can: Vec<Can>) {
        m.meet(&crate::app::client::remote::Met {
            machine: id(digit),
            can,
            at: None,
            clock_ahead: 0,
        });
    }

    fn far(can: Vec<Can>) -> Model {
        let mut m = model();
        m.is_of_far_machine("Server");
        meets(&mut m, "a", can);
        m
    }

    fn read(path: &str) -> What {
        What::Read(Call::FileRead {
            project_id: 1,
            path: path.into(),
            from: 0,
            most: 0,
            mark: None,
            unless: None,
        })
    }

    type Asked = futures::future::BoxFuture<'static, Result<Value, NoAnswer>>;

    fn ask(m: &mut Model, of: &str, what: What) -> (Asked, Vec<Call>) {
        let (line, of) = (m.far_line(), id(of));
        let mut asked = async move { line.ask(&of, what).await }.boxed();
        let none_yet = asked.as_mut().now_or_never();
        assert!(none_yet.is_none());
        let job = m.far_files.work.as_mut().unwrap().try_recv().unwrap();
        let calls = m.far_job(job);
        (asked, calls)
    }

    fn sizes(calls: &[Call]) -> Vec<u32> {
        let most = |c: &Call| match c {
            Call::FileRead { most, .. } => *most,
            other => panic!("{other:?}"),
        };
        calls.iter().map(most).collect()
    }

    #[test]
    fn one_piece_is_under_way_for_all_files_together() {
        let mut m = far(vec![Can::Files]);
        let (a, first) = ask(&mut m, "a", read("a"));
        assert_eq!(sizes(&first), [FIRST]);
        let (b, none) = ask(&mut m, "a", read("b"));
        let (given_up, also_none) = ask(&mut m, "a", read("c"));
        assert_eq!((none, also_none), (vec![], vec![]));
        let list = Call::DirList {
            path: None,
            hidden: false,
        };
        let (_list, at_once) = ask(&mut m, "a", What::Call(list.clone()));
        assert_eq!(at_once, [list], "what is small waits for no piece");
        drop(given_up);
        let next = m.on_answer(1, &first[0], Ok(json!("a")));
        assert_eq!(a.now_or_never(), Some(Ok(json!("a"))));
        assert!(matches!(&next[..], [Call::FileRead { path, .. }] if path == "b"));
        let gone = RpcError::new(ErrorCode::NotFound, "the file is gone");
        assert_eq!(m.on_answer(2, &next[0], Err(gone.clone())), []);
        assert_eq!(b.now_or_never(), Some(Err(NoAnswer::Refused(gone))));
        assert_eq!(m.status, model().status, "only who asked is told");
    }

    #[test]
    fn a_piece_is_as_large_as_the_line_is_quick() {
        let ms = Duration::from_millis;
        assert_eq!(next_size(FIRST, true, ms(249)), 2 * FIRST);
        assert_eq!(next_size(FIRST, true, ms(250)), FIRST);
        assert_eq!(next_size(FIRST, true, ms(500)), FIRST);
        assert_eq!(next_size(FIRST, true, ms(501)), FIRST / 2);
        assert_eq!(next_size(FIRST, false, ms(1)), FIRST, "it was a small one");
        assert_eq!(next_size(LARGEST, true, ms(1)), LARGEST);
        assert_eq!(next_size(SMALLEST, true, ms(9_000)), SMALLEST);
    }

    #[test]
    fn nothing_is_asked_of_a_machine_that_is_another_or_cannot_or_is_out_of_reach() {
        let mut cannot = far(vec![Can::Numbers]);
        let mut is_another = far(vec![Can::Files]);
        meets(&mut is_another, "b", vec![Can::Files]);
        let mut here = model();
        let mut out_of_reach = far(vec![Can::Files]);
        out_of_reach.on_closed("lost");
        for m in [&mut cannot, &mut is_another, &mut here, &mut out_of_reach] {
            let (asked, calls) = ask(m, "a", read("a"));
            assert_eq!(calls, []);
            assert_eq!(asked.now_or_never(), Some(Err(NoAnswer::Lost)));
        }
    }

    #[test]
    fn a_lost_connection_ends_what_was_asked_and_what_waits_and_says_nothing_of_its_own() {
        let mut m = far(vec![Can::Files]);
        let (a, first) = ask(&mut m, "a", read("a"));
        let (b, _) = ask(&mut m, "a", read("b"));
        m.on_lost(1, &first[0]);
        m.on_closed("lost");
        assert_eq!(a.now_or_never(), Some(Err(NoAnswer::Lost)));
        assert_eq!(b.now_or_never(), Some(Err(NoAnswer::Lost)));
        m.on_connected();
        let (_c, again) = ask(&mut m, "a", read("a"));
        assert_eq!(sizes(&again), [FIRST]);
    }
}
