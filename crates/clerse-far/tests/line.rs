#![cfg(target_os = "linux")]

use clerse_far::Line;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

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
    let limit = Some(Duration::from_secs(20));
    stream.set_read_timeout(limit).unwrap();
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
