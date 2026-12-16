//! Order durable model output and sink delivery against an acknowledged Stop.
use super::{EventSink, Result, lock};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Condvar, Mutex},
    thread::{self, ThreadId},
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct OutputFence {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    pending: usize,
    entered: HashMap<ThreadId, usize>,
}

impl OutputFence {
    // The caller acquires SessionStore first and releases it before delivering.
    pub(super) fn capture(
        &self,
        cancel: &CancellationToken,
        persist: impl FnOnce() -> Result<()>,
    ) -> Result<Option<Delivery<'_>>> {
        let mut state = lock(&self.state)?;
        if cancel.is_cancelled() {
            return Ok(None);
        }
        persist()?;
        state.pending += 1;
        Ok(Some(Delivery {
            fence: self,
            entered: None,
        }))
    }

    pub(super) fn commit<T>(
        &self,
        cancel: &CancellationToken,
        persist: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let _state = lock(&self.state)?;
        if cancel.is_cancelled() {
            return Err("Run cancelled.".into());
        }
        persist()
    }

    pub(super) fn cancel(&self, cancel: &CancellationToken) -> Result<()> {
        let _state = lock(&self.state)?;
        cancel.cancel();
        Ok(())
    }

    pub(super) fn drain(&self) -> Result<()> {
        let thread = thread::current().id();
        let mut state = lock(&self.state)?;
        // A synchronous sink may Stop its own run; only callbacks already
        // entered on this thread are exempt, never merely reserved deliveries.
        while state.pending > state.entered.get(&thread).copied().unwrap_or(0) {
            state = self
                .changed
                .wait(state)
                .map_err(|_| "Kernel output lock was poisoned.")?;
        }
        Ok(())
    }
}

pub(super) struct Delivery<'a> {
    fence: &'a OutputFence,
    entered: Option<ThreadId>,
}

impl Delivery<'_> {
    pub(super) fn deliver(
        mut self,
        cancel: &CancellationToken,
        sink: &EventSink,
        event: Value,
    ) -> Result<()> {
        {
            let mut state = lock(&self.fence.state)?;
            if cancel.is_cancelled() {
                return Ok(());
            }
            let thread = thread::current().id();
            *state.entered.entry(thread).or_default() += 1;
            self.entered = Some(thread);
        }
        // No store, active-map, commit or output mutex is held across the sink.
        sink(event);
        Ok(())
    }
}

impl Drop for Delivery<'_> {
    fn drop(&mut self) {
        let mut state = self
            .fence
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        state.pending -= 1;
        if let Some(thread) = self.entered {
            let count = state.entered.get_mut(&thread).unwrap();
            *count -= 1;
            if *count == 0 {
                state.entered.remove(&thread);
            }
        }
        self.fence.changed.notify_all();
    }
}
