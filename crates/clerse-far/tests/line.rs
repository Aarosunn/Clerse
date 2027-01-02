#![cfg(target_os = "linux")]

use clerse_far::{Line, Way};
use rustix::net::sockopt::{Timeout, set_socket_timeout};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(20);

fn echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut from = stream.unwrap();
            let mut to = from.try_clone().unwrap();
            std::thread::spawn(move || std::io::copy(&mut from, &mut to));
        }
    });
    at
}

fn connect(line: &Line) -> TcpStream {
    let stream = TcpStream::connect(line.at()).unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    stream
}

fn there_and_back(stream: &mut TcpStream, bytes: &[u8]) -> Duration {
    let began = Instant::now();
    stream.write_all(bytes).unwrap();
    let mut back = vec![0; bytes.len()];
    stream.read_exact(&mut back).unwrap();
    assert_eq!(back, bytes);
    began.elapsed()
}

fn until_the_end(stream: &mut TcpStream) -> usize {
    let (mut all, mut some) = (0, [0; 4096]);
    loop {
        match stream.read(&mut some) {
            Ok(0) => return all,
            Ok(n) => all += n,
            Err(e) if e.kind() == ErrorKind::ConnectionReset => return all,
            Err(e) => panic!("after {all} bytes: {e}"),
        }
    }
}

#[test]
fn a_delay_of_200_ms_is_measured() {
    let line = Line::to(echo());
    let mut stream = connect(&line);
    there_and_back(&mut stream, b"ping");
    for ms in [50, 200, 600] {
        line.delay(Duration::from_millis(ms));
        let took = (0..3)
            .map(|_| there_and_back(&mut stream, b"ping"))
            .min()
            .unwrap();
        let asked = Duration::from_millis(ms);
        assert!(took >= asked, "{asked:?}: {took:?}");
        assert!(took < asked * 3, "{asked:?}: {took:?}");
    }
}

#[test]
fn little_bandwidth_makes_much_data_slow() {
    let line = Line::to(echo());
    line.bandwidth(40_000);
    let mut stream = connect(&line);
    let took = there_and_back(&mut stream, &[7; 20_000]);
    assert!(took >= Duration::from_millis(500), "{took:?}");
}

#[test]
fn swallowed_and_cut_are_told_apart() {
    let line = Line::to(echo());
    let mut stream = connect(&line);
    there_and_back(&mut stream, b"before");

    line.swallow();
    stream.write_all(b"held").unwrap();
    let short = Some(Duration::from_millis(300));
    stream.set_read_timeout(short).unwrap();
    let silent = stream.read(&mut [0; 9]).unwrap_err();
    assert_eq!(silent.kind(), ErrorKind::WouldBlock);

    line.carry_on();
    let long = Some(Duration::from_secs(20));
    stream.set_read_timeout(long).unwrap();
    let mut late = [0; 4];
    stream.read_exact(&mut late).unwrap();
    assert_eq!(&late, b"held");

    line.swallow();
    line.cut();
    assert_eq!(until_the_end(&mut stream), 0);
    line.carry_on();
    there_and_back(&mut connect(&line), b"a new connection");
}

fn far_that_sends_on() -> (SocketAddr, Receiver<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let (counts, came) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            sends_on(&stream);
            let counts = counts.clone();
            std::thread::spawn(move || counts.send(until_the_end(&mut stream)));
        }
    });
    (at, came)
}

struct Sender {
    sent_much: Receiver<()>,
    ends: JoinHandle<ErrorKind>,
}

fn sends_on(stream: &TcpStream) -> Sender {
    let mut stream = stream.try_clone().unwrap();
    let limit = Some(Duration::from_secs(20));
    stream.set_write_timeout(limit).unwrap();
    let (much, sent_much) = channel();
    let ends = std::thread::spawn(move || {
        for sent in 0.. {
            if let Err(e) = stream.write_all(&[7; 8192]) {
                return e.kind();
            }
            if sent == 256 {
                let _ = much.send(());
            }
        }
        unreachable!()
    });
    Sender { sent_much, ends }
}

#[test]
fn a_chosen_cut_comes_after_that_many_bytes() {
    for bytes in [0, 12_345, 79_080, 200_000, 1_000_000].repeat(8) {
        let (far, _) = far_that_sends_on();
        let line = Line::to(far);
        line.cut_after(Way::Back, bytes as u64);
        let mut stream = connect(&line);
        let _ = sends_on(&stream).sent_much.recv();
        assert_eq!(until_the_end(&mut stream), bytes);

        let (far, came) = far_that_sends_on();
        let line = Line::to(far);
        line.cut_after(Way::There, bytes as u64);
        let mut stream = connect(&line);
        sends_on(&stream);
        until_the_end(&mut stream);
        assert_eq!(came.recv().unwrap(), bytes);
    }
}

#[test]
fn a_random_cut_comes_again_with_the_same_seed() {
    let cuts = |seed| {
        let line = Line::seeded(far_that_sends_on().0, seed);
        let cut = |_| {
            let told = line.cut_at_random(Way::Back, 1..300_000);
            let mut stream = connect(&line);
            sends_on(&stream);
            assert_eq!(until_the_end(&mut stream) as u64, told);
            told
        };
        (0..5).map(cut).collect::<Vec<_>>()
    };
    let first = cuts(42);
    assert_eq!(first, cuts(42));
    assert_ne!(first, cuts(43));
    assert!(first.windows(2).any(|two| two[0] != two[1]), "{first:?}");
}

#[test]
fn a_counted_cut_ends_when_the_receiver_never_closes() {
    let (far, _) = far_that_sends_on();
    let line = Line::to(far);
    line.cut_after(Way::Back, 79_080);
    let mut stream = connect(&line);
    let sender = sends_on(&stream);
    assert_eq!(until_the_end(&mut stream), 79_080);
    let end = sender.ends.join().unwrap();
    let cut = [ErrorKind::BrokenPipe, ErrorKind::ConnectionReset];
    assert!(cut.contains(&end), "{end}");
}

#[test]
fn a_cut_ends_both_sides_while_they_send() {
    let line = Line::to(far_that_sends_on().0);
    for _ in 0..50 {
        let mut stream = connect(&line);
        let sender = sends_on(&stream);
        stream.read_exact(&mut [0]).unwrap();
        sender.sent_much.recv().unwrap();
        line.cut();
        let end = sender.ends.join().unwrap();
        let cut = [ErrorKind::BrokenPipe, ErrorKind::ConnectionReset];
        assert!(cut.contains(&end), "{end}");
    }
}

#[test]
fn a_line_ends_while_a_counted_cut_still_delivers() {
    let (far, came) = far_that_sends_on();
    let line = Line::to(far);
    line.cut_after(Way::Back, 79_080);
    let _never_reads = connect(&line);
    came.recv().unwrap();
    let (ended, has_ended) = channel();
    std::thread::spawn(move || {
        drop(line);
        ended.send(())
    });
    has_ended.recv_timeout(Duration::from_secs(20)).unwrap();
}

#[test]
fn a_swallowed_line_is_silent_while_the_server_is_down() {
    let another = Line::to(echo());
    for _ in 0..20 {
        let server = TcpListener::bind("127.0.0.2:0").unwrap();
        let at = server.local_addr().unwrap();
        drop(server);
        let line = Line::to(at);
        line.swallow();
        let mut stream = connect(&line);
        there_and_back(&mut connect(&another), b"meanwhile");
        let server = TcpListener::bind(at).unwrap();
        set_socket_timeout(&server, Timeout::Recv, Some(LIMIT)).unwrap();
        line.carry_on();
        let (mut from, _) = server.accept().unwrap();
        from.write_all(b"up again").unwrap();
        let mut said = [0; 8];
        stream.read_exact(&mut said).unwrap();
        assert_eq!(&said, b"up again");
    }
}

const FEW: &str = "CLERSE_FAR_TEST_FEW_DESCRIPTORS";

#[test]
fn a_finished_connection_keeps_no_descriptor() {
    if std::env::var_os(FEW).is_none() {
        let again = Command::new("sh")
            .args(["-c", "ulimit -n 120; exec \"$0\" \"$@\""])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", "a_finished_connection_keeps_no_descriptor"])
            .env(FEW, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&again.stdout);
        assert!(
            again.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    let line = Line::to(echo());
    for _ in 0..200 {
        let mut stream = connect(&line);
        there_and_back(&mut stream, b"ping");
        stream.shutdown(Shutdown::Write).unwrap();
        assert_eq!(until_the_end(&mut stream), 0);
    }
}
