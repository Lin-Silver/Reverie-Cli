use super::*;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[derive(Clone)]
pub struct ExecutionSlots {
    semaphore: Arc<Semaphore>,
}

impl Default for ExecutionSlots {
    fn default() -> Self {
        Self::new()
    }
}

impl ExecutionSlots {
    pub fn new() -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(4)),
        }
    }
    pub fn available(&self) -> usize {
        self.semaphore.available_permits()
    }
    pub async fn acquire(&self, cancel: &CancellationToken) -> Result<ExecutionLease> {
        let permit = tokio::select! {biased;
            _=cancel.cancelled()=>return Err("Cancelled while waiting for an execution slot.".into()),
            permit=self.semaphore.clone().acquire_owned()=>permit.map_err(|_|"Execution slots are closed.")?,
        };
        Ok(ExecutionLease {
            slots: self.clone(),
            permit: Some(permit),
        })
    }
}

pub struct ExecutionLease {
    slots: ExecutionSlots,
    permit: Option<OwnedSemaphorePermit>,
}

impl ExecutionLease {
    pub async fn yield_while<F: Future>(
        &mut self,
        future: F,
        cancel: &CancellationToken,
    ) -> Result<F::Output> {
        drop(self.permit.take());
        let output = future.await;
        self.permit = self.slots.acquire(cancel).await?.permit.take();
        Ok(output)
    }
}
