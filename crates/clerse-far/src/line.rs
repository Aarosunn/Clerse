use std::net::SocketAddr;
use std::ops::Range;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    There,
    Back,
}

pub struct Line {
    at: SocketAddr,
}

impl Line {
    pub fn to(_far: SocketAddr) -> Line {
        unimplemented!("the line is not built yet")
    }

    pub fn seeded(_far: SocketAddr, _seed: u64) -> Line {
        unimplemented!("the line is not built yet")
    }

    pub fn at(&self) -> SocketAddr {
        self.at
    }

    pub fn delay(&self, _round_trip: Duration) {}

    pub fn bandwidth(&self, _bytes_per_second: u64) {}

    pub fn swallow(&self) {}

    pub fn carry_on(&self) {}

    pub fn cut(&self) {}

    pub fn cut_after(&self, _way: Way, _bytes: u64) {}

    pub fn cut_at_random(&self, _way: Way, _within: Range<u64>) -> u64 {
        0
    }
}
