//! Supervise runtime futures, not business jobs. Closing the group aborts and
//! drains root and nested workers before the native host terminates.
use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::{
    sync::Notify,
    task::{AbortHandle, JoinHandle},
};
#[derive(Default)]
struct State {
    closed: bool,
    next: u64,
    active: HashMap<u64, AbortHandle>,
}
#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    changed: Notify,
}
#[derive(Default, Clone)]
pub struct BackgroundTasks {
    inner: Arc<Inner>,
}
struct Completion {
    inner: Arc<Inner>,
    id: u64,
}
impl Drop for Completion {
    fn drop(&mut self) {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .active
            .remove(&self.id);
        self.inner.changed.notify_waiters();
    }
}
// Struct fields drop in declaration order: the inner future's process/device
// guards must finish dropping before completion can report this task drained.
struct Tracked<F> {
    future: Pin<Box<F>>,
    _completion: Completion,
}
impl<F: Future<Output = ()>> Future for Tracked<F> {
    type Output = ();
    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        self.get_mut().future.as_mut().poll(context)
    }
}
impl BackgroundTasks {
    pub fn spawn(
        &self,
        executor: &tokio::runtime::Handle,
        future: impl Future<Output = ()> + Send + 'static,
    ) -> JoinHandle<()> {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.closed {
            drop(state);
            drop(future);
            return executor.spawn(async {});
        }
        state.next += 1;
        let id = state.next;
        let completion = Completion {
            inner: self.inner.clone(),
            id,
        };
        // Hold the barrier through insertion so an instantly completed task cannot
        // leave an orphan handle in the group.
        let handle = executor.spawn(Tracked {
            future: Box::pin(future),
            _completion: completion,
        });
        state.active.insert(id, handle.abort_handle());
        handle
    }
    pub fn spawn_in(
        &self,
        set: &mut tokio::task::JoinSet<()>,
        future: impl Future<Output = ()> + Send + 'static,
    ) -> AbortHandle {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.closed {
            drop(state);
            drop(future);
            return set.spawn(async {});
        }
        state.next += 1;
        let id = state.next;
        let completion = Completion {
            inner: self.inner.clone(),
            id,
        };
        let handle = set.spawn(Tracked {
            future: Box::pin(future),
            _completion: completion,
        });
        state.active.insert(id, handle.clone());
        handle
    }
    pub fn stop(&self) {
        let handles = {
            let mut state = self
                .inner
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            state.closed = true;
            state.active.values().cloned().collect::<Vec<_>>()
        };
        for handle in handles {
            handle.abort();
        }
        self.inner.changed.notify_waiters();
    }
    pub async fn drained(&self) {
        loop {
            let changed = self.inner.changed.notified();
            if self
                .inner
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .active
                .is_empty()
            {
                return;
            }
            changed.await;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Resource(Arc<AtomicBool>);
    impl Drop for Resource {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    #[tokio::test]
    async fn stop_drops_nested_worker_resources_before_drain_returns() {
        let tasks = BackgroundTasks::default();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let nested = tasks.clone();
        let executor = tokio::runtime::Handle::current();
        let child_executor = executor.clone();
        let (ready, started) = tokio::sync::oneshot::channel();
        tasks.spawn(&executor, async move {
            nested.spawn(&child_executor, async move {
                let _resource = Resource(flag);
                let _ = ready.send(());
                std::future::pending::<()>().await;
            });
            std::future::pending::<()>().await;
        });
        started.await.unwrap();
        tasks.stop();
        tokio::time::timeout(std::time::Duration::from_secs(1), tasks.drained())
            .await
            .unwrap();
        assert!(stopped.load(Ordering::SeqCst));
        let forbidden = Arc::new(AtomicBool::new(false));
        let flag = forbidden.clone();
        tasks
            .spawn(&executor, async move {
                flag.store(true, Ordering::SeqCst);
            })
            .await
            .unwrap();
        assert!(!forbidden.load(Ordering::SeqCst));
    }
}
