use crate::{
    Result,
    recovery::{
        FileOperation, FilePermissions, FileSnapshot, MutationPreparation, OperationIdentity,
        RecoveryOwner, RecoveryStore, RootLease, capture,
    },
};
use reverie_platform::{FileWriteObserver, FileWritePlan};
use serde_json::{Value, json};
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// Borrows the owning Run's actual lease, commit gate and cancellation token.
pub(super) struct TrackedWrite<'a> {
    pub store: &'a RecoveryStore,
    pub owner: &'a RecoveryOwner,
    pub lease: &'a RootLease,
    pub run_id: &'a str,
    pub call_id: &'a str,
    pub tool: &'a str,
    pub arguments: &'a Value,
    pub commit_gate: &'a Mutex<()>,
    pub cancel: &'a CancellationToken,
}

impl TrackedWrite<'_> {
    fn identity(&self) -> OperationIdentity {
        OperationIdentity::new(
            self.owner.clone(),
            self.run_id,
            self.call_id,
            &json!({"tool":self.tool,"arguments":self.arguments}),
        )
    }

    /// Called before platform dispatch; an existing operation is never executed again.
    pub fn previous(&self) -> Result<Option<FileOperation>> {
        let identity = self.identity();
        let Some(operation) = self
            .store
            .operations(self.owner)?
            .into_iter()
            .find(|operation| {
                operation.identity.run_id == self.run_id
                    && operation.identity.call_id == self.call_id
            })
        else {
            return Ok(None);
        };
        if operation.identity != identity || operation.execution_root != self.lease.root() {
            return Err(
                "Recovery call identity was reused with a different tool, arguments or root."
                    .into(),
            );
        }
        capture(self.lease, &operation.relative_path)?;
        let observed = self.store.observe_operation(self.owner, &operation.id)?;
        if operation.state != "applied"
            || !matches!(observed.position.as_str(), "after" | "before_and_after")
        {
            return Err(
                "The previous file mutation requires explicit recovery; it will not be replayed."
                    .into(),
            );
        }
        Ok(Some(operation))
    }
}

fn snapshot(state: &reverie_platform::FileWriteState) -> FileSnapshot {
    FileSnapshot::present(
        state.bytes.clone(),
        FilePermissions::from_native(&state.permissions),
    )
}

impl FileWriteObserver for TrackedWrite<'_> {
    fn publish(&self, plan: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        if self.cancel.is_cancelled() {
            return Err("Run cancelled before preparing a tracked file mutation.".into());
        }
        if plan.root != self.lease.root() {
            return Err("Platform file plan belongs to a different execution root.".into());
        }
        let relative = plan.path.strip_prefix(self.lease.root())?;
        let before = capture(self.lease, relative)?;
        let supplied = plan
            .before
            .as_ref()
            .map(snapshot)
            .unwrap_or_else(FileSnapshot::absent);
        if before != supplied {
            return Err("Platform and recovery file preimages disagree.".into());
        }
        let guard = match self.store.begin_mutation(
            self.lease,
            self.identity(),
            relative,
            before,
            snapshot(&plan.after),
        )? {
            MutationPreparation::Prepared(guard) => *guard,
            MutationPreparation::Existing(operation) => {
                return Err(format!("Recorded mutation {} is {}; inspect it before platform dispatch, never replay it.", operation.id, operation.state).into());
            }
        };
        let gate = match self.commit_gate.lock() {
            Ok(gate) => gate,
            Err(_) => {
                guard.failed("Run commit gate was poisoned before publication.")?;
                return Err("Run commit gate is unavailable.".into());
            }
        };
        if self.cancel.is_cancelled() {
            guard.failed("Run cancelled before file publication.")?;
            return Err("Run cancelled before file publication.".into());
        }
        if let Err(error) = guard.verify_before() {
            guard.failed(&error.to_string())?;
            return Err(error);
        }
        if let Err(error) = publish() {
            guard.failed(&error.to_string())?;
            return Err(error);
        }
        let actual = match capture(self.lease, relative) {
            Ok(actual) => actual,
            Err(error) => {
                guard.failed(&error.to_string())?;
                return Err(error);
            }
        };
        guard.complete(actual)?;
        drop(gate);
        Ok(())
    }
}

#[cfg(test)]
#[path = "recovery_write_tests.rs"]
mod tests;
