use super::*;
use std::time::Duration;

fn id(text: &str) -> UploadId {
    serde_json::from_value(serde_json::json!(text.repeat(32))).unwrap()
}

#[tokio::test(start_paused = true)]
async fn an_upload_goes_ten_minutes_after_its_last_piece() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::for_test(crate::data::store::Store::open(&dir.path().join("c.db")).unwrap());
    let uploads = dir.path().join("uploads");
    Arc::get_mut(&mut app).unwrap().uploads = Uploads::emptied(uploads.clone());
    let files = || std::fs::read_dir(&uploads).unwrap().count();
    tokio::spawn(remove_old(app.clone()));
    let by = app.uploads.owner(None);
    let minutes = |n: u64| tokio::time::advance(Duration::from_secs(60 * n));
    for name in ["a", "b"] {
        app.uploads.begin(by.clone(), id(name), 2).unwrap();
    }
    minutes(9).await;
    assert_eq!(app.uploads.add(by.clone(), id("b"), 0, "aA=="), Ok(1));
    minutes(1).await;
    tokio::task::yield_now().await;
    assert_eq!(files(), 1);
    minutes(8).await;
    tokio::task::yield_now().await;
    assert_eq!(files(), 1);
    minutes(1).await;
    tokio::task::yield_now().await;
    assert_eq!(files(), 0);
}

#[tokio::test]
async fn what_a_connection_begins_only_after_its_end_does_not_stay() {
    let dir = tempfile::tempdir().unwrap();
    let uploads = Uploads::emptied(dir.path().join("uploads"));
    let files = || {
        std::fs::read_dir(dir.path().join("uploads"))
            .unwrap()
            .count()
    };
    let (ended, stays) = (uploads.owner(None), uploads.owner(None));
    uploads.begin(ended.clone(), id("a"), 2).unwrap();
    uploads.begin(stays, id("a"), 2).unwrap();
    uploads.connection_ended(&ended);
    assert_eq!(files(), 1);
    uploads.begin(ended, id("b"), 2).unwrap_err();
    assert_eq!(files(), 1);
}

#[test]
fn to_use_up_no_upload_waits_for_none() {
    let uploads = Uploads::default();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let held = uploads.standing();
        scope.spawn(|| {
            uploads.remove(&Owner::Connection(1), []);
            tx.send(()).unwrap();
        });
        let done = rx.recv_timeout(Duration::from_secs(5));
        drop(held);
        done.expect("it waited for the lock");
    });
}
