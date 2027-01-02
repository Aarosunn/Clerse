use std::time::Duration;

use futures::channel::oneshot;
use futures::future::select;
use gpui::{AsyncWindowContext, Subscription, Task, WeakEntity};

use super::Way;
use crate::app::client::install::{Updated, Updater};
use crate::app::workbench::Workbench;

pub(super) const AGAIN: Duration = Duration::from_secs(10 * 60);

pub(super) fn keep_up(
    way: &mut Way,
    this: &WeakEntity<Workbench>,
    cx: &AsyncWindowContext,
) -> Task<()> {
    let Way::Far(finder) = way else {
        return Task::ready(());
    };
    let (news, updater, this) = (finder.take_news(), finder.updater(), this.clone());
    cx.spawn(async move |cx| {
        if let Some(news) = news {
            say(&this, news, cx);
        }
        if let Some(updater) = updater {
            update(&updater, &this, cx).await;
        }
    })
}

async fn update(updater: &Updater, this: &WeakEntity<Workbench>, cx: &mut AsyncWindowContext) {
    loop {
        let Some((_looks, ended)) = when_work_ends(this, cx) else {
            return;
        };
        let updater = updater.clone();
        let updated = cx
            .background_executor()
            .spawn(async move { updater.update() });
        match updated.await {
            Updated::Done => return,
            Updated::Waits(what) => say(this, what, cx),
            Updated::No(why) => {
                say(this, why, cx);
                return;
            }
        }
        let wait = cx.background_executor().timer(AGAIN);
        select(ended, wait).await;
    }
}

fn say(this: &WeakEntity<Workbench>, what: String, cx: &mut AsyncWindowContext) {
    let said = this.update_in(cx, |v, window, cx| {
        v.with_live(window, cx, |l| {
            if l.model.status != what {
                l.model.notice(what);
            }
        });
    });
    said.ok();
}

fn when_work_ends(
    this: &WeakEntity<Workbench>,
    cx: &mut AsyncWindowContext,
) -> Option<(Subscription, oneshot::Receiver<()>)> {
    let working = |v: &Workbench| {
        let model = v.live_ref().map(|l| l.model.working_projects());
        model.unwrap_or_default()
    };
    let (tx, rx) = oneshot::channel();
    let mut tx = Some(tx);
    let looks = this.update(cx, |v, cx| {
        let mut before = working(v);
        cx.observe_self(move |v, _| {
            let now = working(v);
            let has_ended = !before.is_subset(&now);
            before = now;
            if let Some(tx) = tx.take_if(|_| has_ended) {
                tx.send(()).ok();
            }
        })
    });
    Some((looks.ok()?, rx))
}
