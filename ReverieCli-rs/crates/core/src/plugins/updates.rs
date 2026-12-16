//! Explicit startup/refresh checks. The host supplies controlled component health, never business execution.
use super::{PluginLease, PluginStore};
use crate::{Result, markets};
use reverie_protocol::{ActivatePluginRequest, MarketRequest, PluginSourceKind};
use serde_json::{Value, json};
use std::{collections::BTreeSet, future::Future, path::Path, pin::Pin, sync::Arc};
use tokio_util::sync::CancellationToken;

pub type HealthFuture = Pin<Box<dyn Future<Output = Result<()>> + Send>>;
pub type UpdateHealth =
    Arc<dyn Fn(Arc<PluginLease>, CancellationToken) -> HealthFuture + Send + Sync>;
pub type UpdateNotify = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Debug)]
pub struct HealthReviewRequired;

impl std::fmt::Display for HealthReviewRequired {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Runtime registration changed; review the candidate capabilities and connection targets before activation.")
    }
}

impl std::error::Error for HealthReviewRequired {}

impl PluginStore {
    pub async fn check_updates(
        &self,
        app: &Path,
        project: &Path,
        health: &UpdateHealth,
        notify: &UpdateNotify,
        cancel: &CancellationToken,
    ) -> Result<Value> {
        let lock_path = self.root().join("auto-update.lock");
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Ok(
                    json!({"status":"already_checking","checks":[],"plugins":self.state(Some(project))?}),
                );
            }
            Err(error) => return Err(error.into()),
        }
        let initial = self.state(Some(project))?;
        let mut refreshed = BTreeSet::new();
        let mut checks = Vec::new();
        for record in initial.records.iter().filter(|record| {
            record.trusted && record.auto_update && !record.active_sha256.is_empty()
        }) {
            if cancel.is_cancelled() {
                return Ok(
                    json!({"status":"cancelled","checks":checks,"plugins":self.state(Some(project))?}),
                );
            }
            notify(json!({"plugin_id":record.id,"phase":"checking"}));
            let checked: Result<Value> = async {
                let source = self.automatic_update_source(&record.id, &record.active_sha256, &|| cancel.is_cancelled())?;
                if matches!(source.kind, PluginSourceKind::Market) {
                    let entry = source.entry_id.as_deref().ok_or("Marketplace update has no entry identity.")?;
                    let (market, _) = markets::recorded_entry(app, entry)?;
                    if refreshed.insert(market.id.clone()) {
                        let request: MarketRequest = serde_json::from_value(json!({"market_id":market.id}))?;
                        markets::refresh(app, request, cancel).await?;
                    }
                }
                let before = self.state(Some(project))?;
                let current = before.records.iter().find(|item| item.id == record.id).ok_or("Extension was removed during its update check.")?;
                if current.active_sha256 != record.active_sha256 || !current.trusted || !current.auto_update {
                    return Err("Extension activation or approval changed during its update check.".into());
                }
                notify(json!({"plugin_id":record.id,"phase":"preparing"}));
                let prepared = self.prepare_update(app, &record.id, Some(before.revision), cancel).await?;
                let candidate = prepared["candidate"]["sha256"].as_str().ok_or("Prepared update has no content identity.")?;
                if candidate == record.active_sha256 { return Ok(json!({"plugin_id":record.id,"status":"unchanged","sha256":candidate})); }
                let state = self.state(Some(project))?;
                let latest = state.records.iter().find(|item| item.id == record.id).ok_or("Extension was removed during its update check.")?;
                let profile = prepared["candidate"]["approval_profile_sha256"].as_str().ok_or("Prepared update has no approval identity.")?;
                if latest.active_sha256 != record.active_sha256 || !latest.trusted || !latest.auto_update {
                    return Err("Extension activation or approval changed before update health validation.".into());
                }
                if prepared["candidate"]["approval_required"] == true || profile != latest.approval_profile_sha256 {
                    return Ok(json!({"plugin_id":record.id,"status":"awaiting_approval","candidate_sha256":candidate}));
                }
                if !latest.enabled {
                    return Ok(json!({"plugin_id":record.id,"status":"awaiting_project_enable","candidate_sha256":candidate}));
                }
                let owner = self.update_lease(project, &record.id, candidate, state.revision, &|| cancel.is_cancelled())?;
                notify(json!({"plugin_id":record.id,"phase":"health","candidate_sha256":candidate}));
                let child = cancel.child_token();
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => { child.cancel(); return Err("Extension update health check cancelled.".into()); },
                    result = health(owner, child.clone()) => {
                        child.cancel();
                        if let Err(error) = result {
                            if error.is::<HealthReviewRequired>() {
                                return Ok(json!({"plugin_id":record.id,"status":"awaiting_approval",
                                    "candidate_sha256":candidate,"reason":error.to_string()}));
                            }
                            return Err(error);
                        }
                    },
                }
                if cancel.is_cancelled() { return Err("Extension update check cancelled before activation.".into()); }
                self.activate_cancellable(ActivatePluginRequest {
                    plugin_id:record.id.clone(), candidate_sha256:candidate.into(), approved_sha256:None,
                    approved_profile_sha256:None, expected_revision:Some(state.revision),
                }, &|| cancel.is_cancelled())?;
                Ok(json!({"plugin_id":record.id,"status":"activated","previous_sha256":record.active_sha256,"sha256":candidate}))
            }.await;
            match checked {
                Ok(result) => {
                    notify(result.clone());
                    checks.push(result);
                }
                Err(error) if cancel.is_cancelled() => {
                    checks.push(json!({"plugin_id":record.id,"status":"cancelled_before_activation","error":error.to_string()}));
                    return Ok(
                        json!({"status":"cancelled","checks":checks,"plugins":self.state(Some(project))?}),
                    );
                }
                Err(error) => {
                    let observed = self.state(Some(project));
                    let active = observed
                        .as_ref()
                        .ok()
                        .and_then(|state| state.records.iter().find(|item| item.id == record.id))
                        .map(|item| item.active_sha256.as_str());
                    let result = json!({"plugin_id":record.id,"status":"failed","error":error.to_string(),
                        "previous_sha256":record.active_sha256,"active_sha256":active,
                        "previous_retained":active.map(|active| active == record.active_sha256)});
                    notify(result.clone());
                    checks.push(result);
                }
            }
        }
        Ok(json!({"status":"completed","checks":checks,"plugins":self.state(Some(project))?}))
    }
}

#[cfg(test)]
mod tests;
