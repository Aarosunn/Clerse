use super::{Done, MOST_TYPED};
use clerse_protocol::{ErrorCode, RpcError, ShellName};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::oneshot::{self, error::TryRecvError};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const COUNTS_AT_LEAST: usize = 256;

type Typed = Result<(), ErrorCode>;

#[derive(Default)]
pub(super) struct Keys(HashMap<ShellName, Row>);

struct Row {
    last: oneshot::Receiver<Typed>,
    room: Arc<Semaphore>,
}

pub(super) struct Turn {
    before: Option<oneshot::Receiver<Typed>>,
    tells: oneshot::Sender<Typed>,
    _room: OwnedSemaphorePermit,
}

impl Row {
    fn is_over(&mut self) -> bool {
        self.last.try_recv() != Err(TryRecvError::Empty)
    }
}

impl Keys {
    pub(super) fn next_turn(&mut self, shell: &ShellName, bytes: usize) -> Result<Turn, RpcError> {
        self.0.retain(|_, row| !row.is_over());
        let row = self.0.get_mut(shell);
        let room = (row.as_ref()).map_or_else(
            || Arc::new(Semaphore::new(MOST_TYPED)),
            |row| row.room.clone(),
        );
        let counts = bytes.max(COUNTS_AT_LEAST) as u32;
        let _room = room.clone().try_acquire_many_owned(counts).map_err(|_| {
            let why = "What was typed before is still on its way to this terminal.";
            RpcError::new(ErrorCode::Busy, why)
        })?;
        let (tells, last) = oneshot::channel();
        let before = match row {
            Some(row) => Some(std::mem::replace(&mut row.last, last)),
            None => {
                self.0.insert(shell.clone(), Row { last, room });
                None
            }
        };
        Ok(Turn {
            before,
            tells,
            _room,
        })
    }
}

impl Turn {
    pub(super) async fn types(self, keys: impl Future<Output = Done>) -> Done {
        let before = match self.before {
            Some(before) => before.await.unwrap_or(Err(ErrorCode::Internal)),
            None => Ok(()),
        };
        let done = match before {
            Ok(()) => keys.await,
            Err(code) => {
                let why = "What was typed just before did not arrive, so this was not typed.";
                Err(RpcError::new(code, why))
            }
        };
        let typed = done.as_ref().copied().map_err(|why| why.code);
        let _nobody_is_behind = self.tells.send(typed);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_single_keys_have_a_limit_too_and_each_terminal_its_own() {
        let mut keys = Keys::default();
        let [one, other] = ["1", "2"].map(|name| ShellName(name.into()));
        let most = MOST_TYPED / COUNTS_AT_LEAST;
        let waiting: Vec<_> = (0..most).map(|_| keys.next_turn(&one, 1)).collect();
        assert!(waiting.iter().all(Result::is_ok));
        let too_many = keys.next_turn(&one, 1).err().map(|why| why.code);
        assert_eq!(too_many, Some(ErrorCode::Busy));
        assert!(keys.next_turn(&other, MOST_TYPED).is_ok());
        drop(waiting);
        assert!(keys.next_turn(&one, MOST_TYPED).is_ok());
        assert_eq!(keys.0.len(), 1, "a row that is over is forgotten");
    }
}
