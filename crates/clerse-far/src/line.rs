use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const CHUNK: usize = 16 * 1024;
const CHUNKS_UNDER_WAY: usize = 256;

pub struct Line {
    at: SocketAddr,
    road: Arc<Road>,
    door: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Road {
    now: Mutex<Now>,
    changed: Condvar,
}

#[derive(Default)]
struct Now {
    round_trip: Duration,
    bytes_per_second: Option<u64>,
    swallows: bool,
    cuts: u64,
    ended: bool,
    open: Vec<TcpStream>,
}

struct Chunk {
    due: Instant,
    bytes: Vec<u8>,
}

impl Line {
    pub fn to(far: SocketAddr) -> Line {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let road = Arc::new(Road::default());
        let door = std::thread::spawn({
            let road = road.clone();
            move || {
                for near in listener.incoming() {
                    if road.now().ended {
                        return;
                    }
                    if let (Ok(near), Ok(far)) = (near, TcpStream::connect(far)) {
                        connect(&road, near, far);
                    }
                }
            }
        });
        Line {
            at,
            road,
            door: Some(door),
        }
    }

    pub fn at(&self) -> SocketAddr {
        self.at
    }

    pub fn delay(&self, round_trip: Duration) {
        self.road.set(|now| now.round_trip = round_trip);
    }

    pub fn bandwidth(&self, bytes_per_second: u64) {
        let rate = Some(bytes_per_second.max(1));
        self.road.set(|now| now.bytes_per_second = rate);
    }

    pub fn swallow(&self) {
        self.road.set(|now| now.swallows = true);
    }

    pub fn carry_on(&self) {
        self.road.set(|now| now.swallows = false);
    }

    pub fn cut(&self) {
        self.road.cut();
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.road.set(|now| now.ended = true);
        self.road.cut();
        let woken = TcpStream::connect(self.at).is_ok();
        if let Some(door) = self.door.take().filter(|_| woken) {
            let _ = door.join();
        }
    }
}

impl Road {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap()
    }

    fn set(&self, change: impl FnOnce(&mut Now)) {
        change(&mut self.now());
        self.changed.notify_all();
    }

    fn cut(&self) {
        self.set(|now| {
            now.cuts += 1;
            for side in now.open.drain(..) {
                let _ = side.shutdown(Shutdown::Both);
            }
        });
    }

    fn is_open_at(&self, due: Instant, cuts: u64) -> bool {
        let mut now = self.now();
        loop {
            let left = due.saturating_duration_since(Instant::now());
            if now.cuts != cuts {
                return false;
            } else if now.swallows {
                now = self.changed.wait(now).unwrap();
            } else if left.is_zero() {
                return true;
            } else {
                now = self.changed.wait_timeout(now, left).unwrap().0;
            }
        }
    }
}

fn connect(road: &Arc<Road>, near: TcpStream, far: TcpStream) {
    let same = |side: &TcpStream| side.try_clone().expect("a descriptor for the line");
    for side in [&near, &far] {
        side.set_nodelay(true).expect("a socket of the line");
    }
    let cuts = {
        let mut now = road.now();
        now.open.extend([same(&near), same(&far)]);
        now.cuts
    };
    for (from, to) in [(same(&near), same(&far)), (far, near)] {
        let (sends, arriving) = sync_channel(CHUNKS_UNDER_WAY);
        let source = same(&from);
        let of_reader = road.clone();
        std::thread::spawn(move || take(&of_reader, cuts, from, &sends));
        let of_writer = road.clone();
        std::thread::spawn(move || give(&of_writer, cuts, &arriving, to, &source));
    }
}

fn take(road: &Road, cuts: u64, mut from: TcpStream, sends: &SyncSender<Chunk>) {
    let mut bytes = vec![0; CHUNK];
    loop {
        let rate = road.now().bytes_per_second;
        let room = rate.map_or(CHUNK as u64, |rate| (rate / 20).clamp(1, CHUNK as u64));
        let n = from.read(&mut bytes[..room as usize]).unwrap_or(0);
        let rate = road.now().bytes_per_second;
        if let Some(rate) = rate {
            let took = Duration::from_secs_f64(n as f64 / rate as f64);
            if !road.is_open_at(Instant::now() + took, cuts) {
                return;
            }
        }
        let chunk = Chunk {
            due: Instant::now() + road.now().round_trip / 2,
            bytes: bytes[..n].to_vec(),
        };
        if sends.send(chunk).is_err() || n == 0 {
            return;
        }
    }
}

fn give(road: &Road, cuts: u64, arriving: &Receiver<Chunk>, mut to: TcpStream, source: &TcpStream) {
    for Chunk { due, bytes } in arriving {
        if !road.is_open_at(due, cuts) {
            return;
        }
        let is_end_of_stream = bytes.is_empty();
        if is_end_of_stream {
            let _ = to.shutdown(Shutdown::Write);
            return;
        }
        let receiver_is_gone = to.write_all(&bytes).is_err();
        if receiver_is_gone {
            let _ = source.shutdown(Shutdown::Both);
            return;
        }
    }
}
