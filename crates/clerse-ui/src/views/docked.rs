use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use futures::future::{Either, FutureExt, Shared, select};
use futures::{StreamExt, pin_mut};
use gpui::{BackgroundExecutor, Context, Task, Window};

use crate::app::workbench::Workbench;
use crate::state::docked_turns::ToRead;
use crate::viewer::docked::{Look, Shows, file_now};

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
        let looks = l.model.docked_files_to_read();
        if looks.is_empty() {
            return;
        }
        let look = cx.background_executor().spawn(async move {
            let reads = looks.into_iter().filter_map(Look::read);
            reads.collect::<Vec<_>>()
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

    pub(crate) fn read_docked_files(&mut self, window: &Window, cx: &mut Context<Self>) {
        let reads = self.live_mut();
        let Some(mut reads) = reads.and_then(|l| l.model.docked_turns.reads.take()) else {
            return;
        };
        let wait = cx.spawn_in(window, async move |t, cx| {
            let mut going: HashMap<PathBuf, Shared<Task<Shows>>> = HashMap::new();
            while let Some(ToRead { turn, view, path }) = reads.next().await {
                going.retain(|_, read| read.clone().now_or_never().is_none());
                let Ok(start) = t.read_with(cx, |t, _| t.read_docked_file) else {
                    return;
                };
                let read = going.entry(path.clone());
                let read = read.or_insert_with(|| start(path, cx.background_executor()).shared());
                let (read, t) = (read.clone(), t.clone());
                let answer = async move |cx: &mut gpui::AsyncWindowContext| {
                    let late = cx.background_executor().timer(LONGEST_READ);
                    pin_mut!(late);
                    let found = match select(read, late).await {
                        Either::Left((shows, _)) => Some(shows),
                        Either::Right(_) => None,
                    };
                    t.update_in(cx, |t, window, cx| {
                        t.with_live(window, cx, |l| {
                            let calls = match found {
                                Some(shows) => l.model.docked_file_read(turn, view, shows),
                                None => l.model.docked_file_late(turn, view),
                            };
                            l.send_all(calls);
                        });
                    })
                    .ok();
                };
                cx.spawn(answer).detach();
            }
        });
        self._tasks.push(wait);
    }
}
