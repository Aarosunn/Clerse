use rustix::net::sockopt::set_socket_linger;
use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::ops::Range;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::{JoinHandle, scope};
use std::time::{Duration, Instant};

const CHUNK: usize = 16 * 1024;
const CHUNKS_UNDER_WAY: usize = 256;
const LAST_DELIVERY: Duration = Duration::from_secs(60);
const SEED: &str = "CLERSE_FAR_SEED";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    There,
    Back,
}

pub struct Line {
    at: SocketAddr,
    road: Arc<Road>,
    door: Option<JoinHandle<()>>,
    seed: u64,
    chance: Mutex<SplitMix64>,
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
    cut_after: [Option<u64>; 2],
    cuts: u64,
    ended: bool,
    open: Vec<Weak<TcpStream>>,
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    fn within(&mut self, range: Range<u64>) -> u64 {
        assert!(!range.is_empty(), "{range:?} holds no number");
        range.start + self.next() % (range.end - range.start)
    }
}

struct Chunk {
    due: Instant,
    bytes: Vec<u8>,
}

impl Line {
    pub fn to(far: SocketAddr) -> Line {
        let given = std::env::var(SEED).ok();
        let given = given.map(|seed| seed.parse().expect("CLERSE_FAR_SEED is a number"));
        Line::seeded(
            far,
            given.unwrap_or_else(|| RandomState::new().hash_one(SEED)),
        )
    }

    pub fn seeded(far: SocketAddr, seed: u64) -> Line {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let road = Arc::new(Road::default());
        let door = std::thread::spawn({
            let road = road.clone();
            move || {
                scope(|connections| {
                    for near in listener.incoming().flatten() {
                        let Some((near, cuts)) = road.open(near) else {
                            return;
                        };
                        let road = &road;
                        connections.spawn(move || carry(road, cuts, near, far));
                    }
                });
            }
        });
        Line {
            at,
            road,
            door: Some(door),
            seed,
            chance: Mutex::new(SplitMix64(seed)),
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

    pub fn cut_after(&self, way: Way, bytes: u64) {
        self.road
            .set(|now| now.cut_after[way as usize] = Some(bytes));
    }

    pub fn cut_at_random(&self, way: Way, within: Range<u64>) -> u64 {
        let bytes = self.chance.lock().unwrap().within(within);
        eprintln!("cut after {bytes} bytes {way:?}, {SEED}={}", self.seed);
        self.cut_after(way, bytes);
        bytes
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

    fn open(&self, near: TcpStream) -> Option<(Arc<TcpStream>, u64)> {
        let mut now = self.now();
        (!now.ended).then(|| (now.keep(near), now.cuts))
    }

    fn reaches(&self, far: TcpStream, cuts: u64) -> Option<Arc<TcpStream>> {
        let mut now = self.now();
        (now.cuts == cuts).then(|| now.keep(far))
    }

    fn cut(&self) {
        self.set(|now| now.cut(None));
    }

    fn cut_but_deliver_to(&self, receiver: &TcpStream, cuts: u64) {
        self.set(|now| {
            if now.cuts == cuts {
                now.cut(Some(receiver));
            }
        });
    }

    fn end_unless_cut(&self, source: &TcpStream, cuts: u64) {
        if self.now().cuts == cuts {
            let _ = source.shutdown(Shutdown::Both);
        }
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

    fn before_the_cut(&self, way: Way, bytes: usize, cuts: u64) -> Option<(usize, bool)> {
        let mut now = self.now();
        if now.cuts != cuts {
            return None;
        }
        let left = &mut now.cut_after[way as usize];
        match *left {
            Some(most) if most <= bytes as u64 => {
                *left = None;
                Some((most as usize, true))
            }
            Some(most) => {
                *left = Some(most - bytes as u64);
                Some((bytes, false))
            }
            None => Some((bytes, false)),
        }
    }
}

impl Now {
    fn keep(&mut self, side: TcpStream) -> Arc<TcpStream> {
        let side = Arc::new(side);
        self.open.retain(|other| other.strong_count() > 0);
        self.open.push(Arc::downgrade(&side));
        side
    }

    fn cut(&mut self, still_receives: Option<&TcpStream>) {
        self.cuts += 1;
        for side in self.open.iter().filter_map(Weak::upgrade) {
            if still_receives.is_some_and(|other| std::ptr::eq(other, &*side)) {
                let _ = side.shutdown(Shutdown::Write);
            } else {
                end_with_a_reset(&side);
            }
        }
    }
}

fn end_with_a_reset(side: &TcpStream) {
    set_socket_linger(side, Some(Duration::ZERO)).expect("a socket of the line");
    let _ = side.shutdown(Shutdown::Both);
}

fn carry(road: &Road, cuts: u64, near: Arc<TcpStream>, far: SocketAddr) {
    if !road.is_open_at(Instant::now(), cuts) {
        return;
    }
    let Ok(far) = TcpStream::connect(far) else {
        return;
    };
    let Some(far) = road.reaches(far, cuts) else {
        return;
    };
    for side in [&near, &far] {
        side.set_nodelay(true).expect("a socket of the line");
    }
    scope(|ways| {
        for (way, from, to) in [
            (Way::There, near.clone(), far.clone()),
            (Way::Back, far, near),
        ] {
            let (sends, arriving) = sync_channel(CHUNKS_UNDER_WAY);
            let source = from.clone();
            ways.spawn(move || take(road, cuts, &source, &sends));
            ways.spawn(move || give(road, cuts, way, arriving, from, &to));
        }
    });
}

fn take(road: &Road, cuts: u64, mut from: &TcpStream, sends: &SyncSender<Chunk>) {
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

fn give(
    road: &Road,
    cuts: u64,
    way: Way,
    arriving: Receiver<Chunk>,
    from: Arc<TcpStream>,
    mut to: &TcpStream,
) {
    while let Ok(Chunk { due, bytes }) = arriving.recv() {
        if !road.is_open_at(due, cuts) {
            return;
        }
        let is_end_of_stream = bytes.is_empty();
        if is_end_of_stream {
            let _ = to.shutdown(Shutdown::Write);
            return;
        }
        let Some((most, is_cut)) = road.before_the_cut(way, bytes.len(), cuts) else {
            return;
        };
        let receiver_is_gone = to.write_all(&bytes[..most]).is_err();
        if is_cut {
            road.cut_but_deliver_to(to, cuts);
            drop((arriving, from));
            return deliver(to);
        }
        if receiver_is_gone {
            return road.end_unless_cut(&from, cuts);
        }
    }
}

fn deliver(mut to: &TcpStream) {
    let limit = Instant::now() + LAST_DELIVERY;
    let mut thrown_away = [0; CHUNK];
    while !has_everything(to) {
        let left = limit.saturating_duration_since(Instant::now());
        if left.is_zero() || to.set_read_timeout(Some(left)).is_err() {
            break;
        }
        let sends_no_more = to.read(&mut thrown_away).is_ok_and(|n| n == 0);
        if sends_no_more {
            return;
        }
    }
    end_with_a_reset(to);
}

fn has_everything(receiver: &TcpStream) -> bool {
    let (Ok(SocketAddr::V4(here)), Ok(SocketAddr::V4(there))) =
        (receiver.local_addr(), receiver.peer_addr())
    else {
        return false;
    };
    let named = |at: SocketAddrV4| {
        let address = u32::from_ne_bytes(at.ip().octets());
        format!("{address:08X}:{:04X}", at.port())
    };
    let (here, there) = (named(here), named(there));
    let sockets = std::fs::read_to_string("/proc/net/tcp").unwrap();
    let ours = sockets.lines().find_map(|socket| {
        let mut fields = socket.split_whitespace().skip(1);
        let is_ours = fields.next()? == here && fields.next()? == there;
        is_ours.then(|| fields.nth(1))?
    });
    ours.is_some_and(|queues| queues.starts_with("00000000:"))
}
