use std::net::SocketAddr;
use std::process::Command;

pub const SOCKET: &str = "/home/far/.local/share/clerse/clerse.sock";

pub struct Machine {
    at: SocketAddr,
}

impl Machine {
    pub fn start() -> Machine {
        unimplemented!("the far machine is not built yet")
    }

    pub fn with_daemon(_fixture: &str) -> Machine {
        unimplemented!("the far machine is not built yet")
    }

    pub fn at(&self) -> SocketAddr {
        self.at
    }

    pub fn ssh(&self, _through: SocketAddr) -> Command {
        unimplemented!("the far machine is not built yet")
    }
}
