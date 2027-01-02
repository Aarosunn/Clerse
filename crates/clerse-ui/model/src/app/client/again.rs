use clerse_protocol::{Call, Can, DaemonVersion, NodeId, Place};

use super::Conn;
use crate::chat::live::Live;
use crate::state::unsent::What;

pub(super) fn place_of(version: &DaemonVersion) -> Option<Place> {
    let once = version.can.contains(&Can::Once);
    version.at.clone().filter(|_| once)
}

#[derive(Debug, PartialEq)]
pub enum Settled {
    ByTheList,
    ByTheAnswer,
}

impl Live {
    pub fn connected(&mut self, conn: Conn) {
        self.conn = Some(conn);
        let calls = self.model.on_connected();
        self.send_all(calls);
    }

    pub fn unanswered(&self) -> impl Iterator<Item = (u64, &Call)> {
        self.conn.iter().flat_map(Conn::unanswered)
    }

    pub fn sent_unanswered(&self) -> Vec<(NodeId, What)> {
        self.model.sent_unanswered(self.unanswered())
    }

    pub fn sent_before(&mut self, sent: What) -> Settled {
        if let What::Sent {
            call,
            request,
            stood,
            newest,
            card,
        } = sent
        {
            self.model.sent_before(call, request, stood, newest, card);
        }
        Settled::ByTheList
    }
}

#[cfg(test)]
mod tests;
