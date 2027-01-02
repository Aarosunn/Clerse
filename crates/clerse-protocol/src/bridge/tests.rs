use super::*;
use serde_json::{Value, json};
use std::fs::File;

fn reads(line: Value) -> BridgeLine {
    let read: BridgeLine = serde_json::from_value(line.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), line);
    read
}

#[test]
fn the_lines_of_the_bridge_are_those_of_the_page() {
    let key = reads(json!({"clerse_bridge": 1, "release": "0.2.7",
        "build": "0123456789abcdef", "key": "clerse-key-00"}));
    assert!(matches!(key.says, BridgeSays::Key { .. }));
    let no = reads(json!({"clerse_bridge": 1, "release": "0.2.7",
        "no": "no_daemon", "why": "none"}));
    let is = |line: &BridgeLine| match line.says {
        BridgeSays::No { no, .. } => Some(no),
        BridgeSays::Key { .. } => None,
    };
    assert_eq!(is(&no), Some(NoBridge::NoDaemon));
    let newer = json!({"clerse_bridge": 1, "release": "9.0.0", "no": "asleep", "why": "w", "x": 1});
    let newer: BridgeLine = serde_json::from_value(newer).unwrap();
    assert_eq!(is(&newer), Some(NoBridge::Unknown));
}

#[test]
fn who_holds_the_data_is_read_without_making_or_keeping_anything() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join(crate::DB_FILE);
    assert_eq!(holder(&db).unwrap(), Held::Free);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

    let lock = File::create(lock_path(&db)).unwrap();
    std::fs::write(lock_path(&db), r#"{"pid":7,"socket":"/run/c.sock"}"#).unwrap();
    assert_eq!(holder(&db).unwrap(), Held::Free, "nobody holds it");
    lock.try_lock().expect("the look is over");
    let by = Holder {
        pid: 7,
        socket: "/run/c.sock".into(),
    };
    assert_eq!(holder(&db).unwrap(), Held::By(by));
    lock.set_len(0).unwrap();
    assert_eq!(holder(&db).unwrap(), Held::NotNamedYet);
}
