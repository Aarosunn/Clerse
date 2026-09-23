//! Client API: the only way clients talk to the core.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct Pong {
    pub message: String,
}

// ponytail: placeholder command proving the UI -> shell -> core round trip.
pub fn ping(message: &str) -> Pong {
    Pong {
        message: format!("pong: {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_echoes_message() {
        assert_eq!(ping("hi").message, "pong: hi");
    }
}
