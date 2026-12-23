//! SIGTERM and Ctrl+C end the app like a closed window, so what has to be written is.

use std::time::Duration;

use async_signal::{Signal, Signals};
use futures::StreamExt;
use futures::channel::oneshot;
use gpui::App;

/// An app that hangs ends after this all the same.
const PATIENCE: Duration = Duration::from_secs(3);

pub fn quit_when_told(cx: &mut App) {
    let mut signals = match Signals::new([Signal::Term, Signal::Int]) {
        Ok(signals) => signals,
        Err(e) => return eprintln!("clerse: a SIGTERM will end it at once: {e}"),
    };
    let (tx, told) = oneshot::channel();
    let background = cx.background_executor().clone();
    (cx.background_executor())
        .spawn(async move {
            signals.next().await;
            tx.send(()).ok(); // no app left to end
            background.timer(PATIENCE).await;
            std::process::exit(1);
        })
        .detach();
    cx.spawn(async move |cx| {
        if told.await.is_ok() {
            cx.update(|cx| cx.quit()).ok(); // it ended meanwhile
        }
    })
    .detach();
}
