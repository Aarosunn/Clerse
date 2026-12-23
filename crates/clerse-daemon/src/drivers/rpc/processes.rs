use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

pub(crate) type Login = (PathBuf, Option<PathBuf>);

type Place<C> = Arc<tokio::sync::Mutex<Weak<C>>>;

pub(crate) struct Processes<C>(Mutex<HashMap<Login, Place<C>>>);

impl<C> Default for Processes<C> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<C> Processes<C> {
    pub(crate) async fn get<E, F: Future<Output = Result<C, E>>>(
        &self,
        login: Login,
        alive: impl Fn(&C) -> bool,
        start: impl FnOnce() -> F,
    ) -> Result<Arc<C>, E> {
        let place = {
            let mut places = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            places.entry(login).or_default().clone()
        };
        let mut running = place.lock().await;
        if let Some(process) = running.upgrade().filter(|p| alive(p)) {
            return Ok(process);
        }
        let process = Arc::new(start().await?);
        *running = Arc::downgrade(&process);
        Ok(process)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct Process {
        number: usize,
        alive: AtomicBool,
    }

    #[tokio::test]
    async fn each_login_has_one_process_while_it_is_held_and_alive() {
        let processes = Processes::<Process>::default();
        let started = AtomicUsize::new(0);
        let get = |bin: &str| {
            let login = (PathBuf::from(bin), None);
            let start = || async {
                tokio::task::yield_now().await;
                let number = started.fetch_add(1, Ordering::Relaxed);
                let alive = AtomicBool::new(true);
                Ok::<_, ()>(Process { number, alive })
            };
            processes.get(login, |p| p.alive.load(Ordering::Relaxed), start)
        };
        let (a, b, other) = tokio::join!(get("codex"), get("codex"), get("agy"));
        let (a, b, other) = (a.unwrap(), b.unwrap(), other.unwrap());
        assert!(Arc::ptr_eq(&a, &b));
        assert_ne!(a.number, other.number);
        a.alive.store(false, Ordering::Relaxed);
        let again = get("codex").await.unwrap();
        assert_eq!(again.number, 2);
        drop((a, b, again));
        assert_eq!(get("codex").await.unwrap().number, 3);
        assert_eq!(get("agy").await.unwrap().number, other.number);
    }
}
