use crate::data::store::Count;
use clerse_protocol::{MessageId, Pause, Writer};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LastReply {
    Fine,
    Stopped,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Next {
    Nothing,
    Pause(Pause, Option<String>),
    Take {
        id: MessageId,
        along: Vec<MessageId>,
        counts: Count,
    },
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Waits {
    pub(crate) id: MessageId,
    pub(crate) writer: Writer,
    pub(crate) goes_along: bool,
    pub(crate) is_of_command: bool,
    pub(crate) is_scheduled: bool,
}

pub(crate) fn next(
    paused: Option<Pause>,
    in_row: u32,
    waiting: &[Waits],
    last: LastReply,
    most_in_row: u32,
) -> Next {
    let starts = waiting.iter().filter(|m| !m.goes_along);
    let Some(first) = starts.min_by_key(|m| (m.writer != Writer::Owner, m.id)) else {
        return Next::Nothing;
    };
    if paused.is_some() {
        return Next::Nothing;
    }
    match last {
        LastReply::Fine => {}
        LastReply::Stopped => return Next::Pause(Pause::Stopped, None),
        LastReply::Failed(why) => return Next::Pause(Pause::Failed, Some(why)),
    }
    let counts = match first.writer {
        Writer::Owner if first.is_scheduled => Count::Stays,
        Writer::Owner => Count::Anew,
        Writer::Chat | Writer::Clerse | Writer::Unknown => Count::OneMore,
    };
    if counts == Count::OneMore && in_row >= most_in_row {
        return Next::Pause(Pause::Row, None);
    }
    let goes_too = |m: &&Waits| {
        let both_notes = (first.writer, m.writer) == (Writer::Clerse, Writer::Clerse);
        m.goes_along || both_notes && m.id != first.id && !m.is_of_command
    };
    Next::Take {
        id: first.id,
        along: waiting.iter().filter(goes_too).map(|m| m.id).collect(),
        counts,
    }
}
