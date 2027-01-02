use super::session_files::{Says, open_session, what_it_says};
use super::session_messages::typed;
use crate::drivers::claude::{RowRead, SessionRow, session_rows};
use crate::drivers::event::FromPhone;
use clerse_protocol::AttachmentInput;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::PathBuf;

const NEWEST_PART: u64 = 64 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Sessions {
    pub projects: PathBuf,
    pub cwd: PathBuf,
}

#[derive(Clone, PartialEq, Debug)]
enum Said {
    NotThere,
    NotTyped,
    Typed(String, Vec<AttachmentInput>),
}

#[derive(PartialEq, Debug)]
pub(crate) enum Read {
    NotFromPhone,
    Part(FromPhone),
    Whole(FromPhone),
}

pub(crate) async fn read(sessions: &Sessions, message: &FromPhone) -> Read {
    let (sessions, asked) = (sessions.clone(), message.clone());
    read_by(message, move || said_in(&sessions, &asked)).await
}

async fn read_by(
    message: &FromPhone,
    look: impl FnOnce() -> io::Result<Vec<Said>> + Send + 'static,
) -> Read {
    let said = tokio::task::spawn_blocking(look).await;
    let said = match said {
        Ok(Ok(said)) => said,
        Ok(Err(e)) => {
            eprintln!("clerse-daemon: a message from the phone is not readable yet: {e}");
            vec![Said::NotThere]
        }
        Err(_) => {
            eprintln!("clerse-daemon: reading a message from the phone broke off: its task died");
            vec![Said::NotThere]
        }
    };
    all_said(message, said)
}

fn said_in(sessions: &Sessions, message: &FromPhone) -> io::Result<Vec<Said>> {
    let session = message.session.as_deref().unwrap_or_default();
    let mut file = BufReader::new(open_session(&sessions.projects, &sessions.cwd, session)?);
    let from = file.get_ref().metadata()?.len().saturating_sub(NEWEST_PART);
    file.seek(SeekFrom::Start(from))?;
    let mut said = vec![Said::NotThere; message.ids.len()];
    let mut line = vec![];
    while file.read_until(b'\n', &mut line)? > 0 {
        let words = str::from_utf8(&line).unwrap_or_default();
        let is_named = |id: &String| words.contains(id.as_str());
        if message.ids.iter().any(is_named) {
            for row in session_rows(&line) {
                let at = message.ids.iter().position(|id| is_about(&row, id));
                if let Some(at) = at.filter(|_| row.read == RowRead::Whole) {
                    said[at] = said_by(&row);
                }
            }
        }
        line.clear();
    }
    Ok(said)
}

fn is_about(row: &SessionRow, id: &str) -> bool {
    row.uuid == id || row.attachment["source_uuid"] == id
}

fn said_by(row: &SessionRow) -> Said {
    let origins = [&row.origin, &row.attachment["origin"]].map(|origin| origin["kind"].as_str());
    if origins.into_iter().flatten().any(|kind| kind != "human") {
        return Said::NotTyped;
    }
    let person = what_it_says(row).into_iter().find_map(|says| match says {
        Says::Person(parts) => Some(typed(parts)),
        _ => None,
    });
    person.map_or(Said::NotTyped, |(text, files)| Said::Typed(text, files))
}

fn all_said(message: &FromPhone, said: Vec<Said>) -> Read {
    if said.iter().all(|said| *said == Said::NotTyped) {
        return Read::NotFromPhone;
    }
    let is_whole = !said.contains(&Said::NotThere);
    let (mut texts, mut files) = (vec![], vec![]);
    for said in said {
        match said {
            Said::NotTyped => {}
            Said::NotThere => texts.push(FromPhone::NOT_READ.to_owned()),
            Said::Typed(text, more) => {
                texts.extend(Some(text).filter(|text| !text.is_empty()));
                files.extend(more);
            }
        }
    }
    let message = FromPhone {
        text: Some(texts.join("\n\n")),
        files,
        ..message.clone()
    };
    match is_whole {
        true => Read::Whole(message),
        false => Read::Part(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_log_of_a_look_for_a_phone_message_that_died_has_no_words() {
        let message = FromPhone {
            ids: vec!["q1".into()],
            session: None,
            text: None,
            files: vec![],
        };
        crate::log::take_said();
        let read = read_by(&message, || panic!("cut inside quokka")).await;
        let line = "clerse-daemon: reading a message from the phone broke off: its task died";
        assert_eq!(crate::log::take_said(), [line]);
        assert_eq!(read, all_said(&message, vec![Said::NotThere]));
    }
}
