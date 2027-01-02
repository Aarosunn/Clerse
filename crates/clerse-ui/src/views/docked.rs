use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clerse_protocol::{Call, ProjectId, ViewId};
use futures::future::{Either, FutureExt, Shared, select};
use futures::{StreamExt, pin_mut};
use gpui::{AsyncWindowContext, BackgroundExecutor, Context, Task, WeakEntity, Window};

use crate::app::client::store_text_on_its_own_connection;
use crate::app::workbench::Workbench;
use crate::state::docked_turns::{ToDo, ToUpload, Work};
use crate::state::far_files::FarLine;
use crate::state::{FileAt, Model};
use crate::viewer::docked::{Shows, far_file_now, file_now};
use crate::viewer::far;

const LONGEST_READ: Duration = Duration::from_secs(3);

pub(crate) type ReadFile = fn(PathBuf, &BackgroundExecutor) -> Task<Shows>;

pub(crate) fn read_file(path: PathBuf, executor: &BackgroundExecutor) -> Task<Shows> {
    executor.spawn(async move { file_now(&path) })
}

impl Workbench {
    pub(crate) fn look_at_docked_files(&mut self, cx: &mut Context<Self>) {
        if self.looking_at_docked_files.is_some() {
            return;
        }
        let Some(l) = self.live_mut() else { return };
        let (looks, line) = (l.model.docked_files_to_read(), l.model.far_line());
        if looks.is_empty() {
            return;
        }
        let look = cx.background_executor().spawn(async move {
            let mut reads = vec![];
            for look in looks {
                reads.extend(look.read(&line).await);
            }
            reads
        });
        self.looking_at_docked_files = Some(cx.spawn(async move |t, cx| {
            let reads = look.await;
            t.update(cx, |t, cx| {
                if let Some(done) = t.looking_at_docked_files.take() {
                    done.detach();
                }
                if let Some(l) = t.live_mut()
                    && l.model.docked_files_read(reads)
                {
                    l.dirty = true;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    pub(crate) fn work_for_docked_turns(&mut self, window: &Window, cx: &mut Context<Self>) {
        let work = self.live_mut();
        let Some(mut work) = work.and_then(|l| l.model.docked_turns.work.take()) else {
            return;
        };
        let wait = cx.spawn_in(window, async move |t, cx| {
            let mut going: HashMap<FileAt, Shared<Task<Shows>>> = HashMap::new();
            while let Some(ToDo { turn, view, what }) = work.next().await {
                match what {
                    Work::Read(path) => {
                        going.retain(|_, read| read.clone().now_or_never().is_none());
                        let Ok(start) = t.read_with(cx, |t, _| t.read_docked_file) else {
                            return;
                        };
                        let read = going.entry(FileAt::Here(path.clone()));
                        let read =
                            read.or_insert_with(|| start(path, cx.background_executor()).shared());
                        read_for_a_turn(&t, turn, view, read.clone(), cx);
                    }
                    Work::ReadFar(file) => {
                        going.retain(|_, read| read.clone().now_or_never().is_none());
                        let Ok(Some(line)) = far_line(&t, cx) else {
                            return;
                        };
                        let read = going.entry(FileAt::Far(file.clone()));
                        let start = async move { far_file_now(&line, &file).await };
                        let read =
                            read.or_insert_with(|| cx.background_executor().spawn(start).shared());
                        read_for_a_turn(&t, turn, view, read.clone(), cx);
                    }
                    Work::StoreBeside(project, text) => {
                        store_for_a_turn(&t, turn, view, project, text, cx);
                    }
                }
            }
        });
        self._tasks.push(wait);
    }
}

fn far_line(t: &WeakEntity<Workbench>, cx: &AsyncWindowContext) -> gpui::Result<Option<FarLine>> {
    t.read_with(cx, |t, _| t.live_ref().map(|l| l.model.far_line()))
}

impl Workbench {
    pub(crate) fn work_over_the_far_line(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else { return };
        let jobs = l.model.far_files.work.take();
        let uploads = l.model.docked_turns.uploads.take();
        let (Some(mut jobs), Some(mut uploads)) = (jobs, uploads) else {
            return;
        };
        let go = cx.spawn(async move |t, cx| {
            while let Some(job) = jobs.next().await {
                let goes = |t: &mut Workbench, _: &mut Context<Workbench>| {
                    if let Some(l) = t.live_mut() {
                        let calls = l.model.far_job(job);
                        l.ask(calls);
                    }
                };
                if t.update(cx, goes).is_err() {
                    return;
                }
            }
        });
        let upload = cx.spawn_in(window, async move |t, cx| {
            while let Some(all) = uploads.next().await {
                let Ok(Some(line)) = far_line(&t, cx) else {
                    return;
                };
                upload_for_a_turn(&t, all, line, cx);
            }
        });
        self._tasks.extend([go, upload]);
    }
}

fn upload_for_a_turn(
    t: &WeakEntity<Workbench>,
    all: ToUpload,
    line: FarLine,
    cx: &AsyncWindowContext,
) {
    let (t, turn) = (t.clone(), all.turn);
    let upload = cx.background_executor().spawn(async move {
        let machine = all.machine.clone();
        for file in all.files() {
            let (id, bytes) = file.ok_or("a file of the message cannot be read")?;
            let sent = far::upload(&line, &machine, &id, bytes).await;
            sent.map_err(far::plain)?;
        }
        Ok(())
    });
    let answer = async move |cx: &mut AsyncWindowContext| {
        let done: Result<(), String> = upload.await;
        send_what_follows(&t, |m| m.files_uploaded(turn, done), cx);
    };
    cx.spawn(answer).detach();
}

fn read_for_a_turn(
    t: &WeakEntity<Workbench>,
    turn: u64,
    view: ViewId,
    read: Shared<Task<Shows>>,
    cx: &AsyncWindowContext,
) {
    let t = t.clone();
    let answer = async move |cx: &mut AsyncWindowContext| {
        let late = cx.background_executor().timer(LONGEST_READ);
        pin_mut!(late);
        let found = match select(read, late).await {
            Either::Left((shows, _)) => Some(shows),
            Either::Right(_) => None,
        };
        let goes_on = |m: &mut Model| match found {
            Some(shows) => m.docked_file_read(turn, view, shows),
            None => m.docked_file_late(turn, view),
        };
        send_what_follows(&t, goes_on, cx);
    };
    cx.spawn(answer).detach();
}

fn store_for_a_turn(
    t: &WeakEntity<Workbench>,
    turn: u64,
    view: ViewId,
    project: ProjectId,
    text: Arc<str>,
    cx: &AsyncWindowContext,
) {
    let t = t.clone();
    let answer = async move |cx: &mut AsyncWindowContext| {
        let way = t.read_with(cx, |t, _| {
            let l = t.live_ref()?;
            let socket = l.conn.as_ref()?.socket().map(ToOwned::to_owned);
            Some((socket, l.model.far_machine().cloned(), l.model.far_line()))
        });
        let Ok(Some(way)) = way else { return };
        let store = async move {
            match way {
                (Some(socket), ..) => {
                    store_text_on_its_own_connection(&socket, project, view, &text)
                }
                (None, Some(machine), line) => {
                    far::store_text(&line, &machine, project, view, &text).await
                }
                (None, None, _) => Err("the card is on another machine".into()),
            }
        };
        let stored = cx.background_executor().spawn(store).await;
        let goes_on = |m: &mut Model| m.docked_card_stored_beside(turn, view, stored);
        send_what_follows(&t, goes_on, cx);
    };
    cx.spawn(answer).detach();
}

fn send_what_follows(
    t: &WeakEntity<Workbench>,
    goes_on: impl FnOnce(&mut Model) -> Vec<Call>,
    cx: &mut AsyncWindowContext,
) {
    t.update_in(cx, |t, window, cx| {
        t.with_live(window, cx, |l| {
            let calls = goes_on(&mut l.model);
            l.send_all(calls);
            l.dirty = true;
        });
    })
    .ok();
}
