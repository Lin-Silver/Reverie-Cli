//! Trusted view state boundary. Tool execution is supplied by the ordinary host executor.
use crate::{
    Kernel, Result,
    views::{MAX_VIEW_PROVENANCE_BYTES, ViewCallPlan, ViewStore},
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

pub(super) struct ViewState {
    store: ViewStore,
    session: String,
    view: String,
    number: Option<u64>,
    action: String,
    payload: Value,
}

pub(super) struct ViewInvocation {
    pub store: ViewStore,
    pub session_id: String,
    pub view_id: String,
    pub call_id: String,
    pub plan: ViewCallPlan,
    pub arguments: Value,
}

fn text<'a>(payload: &'a Value, key: &str) -> Result<&'a str> {
    payload[key]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.contains('\0'))
        .ok_or_else(|| format!("{key} is required and must be a non-empty string.").into())
}

fn revision(payload: &Value, key: &str, zero: bool) -> Result<Option<u64>> {
    match payload.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|value| (*value > 0 || zero) && *value <= 9_007_199_254_740_991)
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "View {key} must be a {} safe integer.",
                    if zero { "non-negative" } else { "positive" }
                )
                .into()
            }),
    }
}

impl Kernel {
    pub(crate) fn view_store(&self) -> Result<ViewStore> {
        ViewStore::new(&self.project_root, &self.project_data_dir)
    }

    fn view_owner(&mut self, payload: &Value) -> Result<String> {
        let session = self
            .session_store()?
            .selected()?
            .ok_or("Select a session before opening a view.")?;
        self.session_store()?.page(&session, None, 1)?;
        if let Some(requested) = payload.get("sessionId")
            && !requested.is_null()
            && requested.as_str() != Some(&session)
        {
            return Err("View belongs to a different session.".into());
        }
        Ok(session)
    }

    pub(crate) fn handle_views(
        &mut self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        self.prepare_view_state(action, payload)?
            .execute(CancellationToken::new())
    }

    pub(super) fn prepare_view_state(
        &mut self,
        action: &str,
        payload: &Value,
    ) -> Result<ViewState> {
        Ok(ViewState {
            view: text(payload, "viewId")?.into(),
            number: revision(payload, "revision", false)?,
            session: self.view_owner(payload)?,
            store: self.view_store()?,
            action: action.into(),
            payload: payload.clone(),
        })
    }

    /// Resolves immutable narrowing only. The caller must create a legitimate run,
    /// revalidate live ownership, mode and schema, then begin_call before invoking
    /// the ordinary executor, including its policy, approval and cancellation path.
    pub(super) fn prepare_view_call(&mut self, payload: &Value) -> Result<ViewInvocation> {
        let view = text(payload, "viewId")?;
        let call = text(payload, "callId")?;
        if call.len() > MAX_VIEW_PROVENANCE_BYTES {
            return Err("View callId exceeds 256 bytes.".into());
        }
        let tool = text(payload, "toolName")?;
        let number = revision(payload, "revision", false)?;
        let arguments = payload
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let session = self.view_owner(payload)?;
        let store = self.view_store()?;
        let plan = store.preflight_call(&session, view, number, tool, &arguments)?;
        Ok(ViewInvocation {
            store,
            session_id: session,
            view_id: view.into(),
            call_id: call.into(),
            plan,
            arguments,
        })
    }
}

impl ViewState {
    pub(super) fn execute(self, cancel: CancellationToken) -> Result<(&'static str, Value)> {
        let Self {
            store,
            session,
            view,
            number,
            action,
            payload,
        } = self;
        let store = store.with_cancellation(cancel);
        match action.as_str() {
            "getView" => Ok((
                "view.resolved",
                store.resolve_view(&session, &view, number)?,
            )),
            "setViewState" => {
                let state = payload
                    .get("state")
                    .filter(|value| value.is_object())
                    .ok_or("setViewState requires a state object.")?;
                let base = revision(&payload, "baseRevision", true)?;
                Ok((
                    "view.state",
                    json!({"revision":store.write_state(&session, &view, number, state, base)?}),
                ))
            }
            "updateViewModelContext" => {
                let summary = payload["summary"]
                    .as_str()
                    .ok_or("View summary must be a string.")?;
                store.write_model_context(&session, &view, number, summary, "component")?;
                Ok(("view.model_context", json!({"status":"stored"})))
            }
            _ => Err("Unsupported view state action.".into()),
        }
    }
}

#[cfg(test)]
mod tests;
