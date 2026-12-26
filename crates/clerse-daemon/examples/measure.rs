use clerse_daemon::{SessionFiles, SessionRead, read_session_messages};
use std::path::Path;
use std::time::Instant;
fn hwm() -> String {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines().find(|l| l.starts_with("VmHWM")).unwrap().to_owned()
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (root, project) = (Path::new(&a[1]), Path::new(&a[2]));
    let mut ids: Vec<(String, u32)> = vec![];
    if a.len() > 3 {
        ids.push((a[3].clone(), 0));
    } else {
        for s in SessionFiles::new().list(root, project).unwrap() {
            ids.push((s.id, s.messages));
        }
    }
    for (id, listed) in ids {
        let start = Instant::now();
        let SessionRead::Messages(read) = read_session_messages(root, project, &id, None).unwrap() else { panic!() };
        let took = start.elapsed();
        println!("listed {listed} read {} missing {} {took:?} {}", read.messages.len(), read.something_missing, hwm());
    }
    if a.len() > 3 {
        let start = Instant::now();
        let n = SessionFiles::new().list(root, project).unwrap();
        println!("list: {:?} {}", n.iter().map(|s| s.messages).collect::<Vec<_>>(), format!("{:?}", start.elapsed()));
    }
}
