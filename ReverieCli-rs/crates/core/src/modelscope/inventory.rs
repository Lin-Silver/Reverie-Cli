use super::*;

pub(crate) async fn fetch(cfg: &Value, proxy: &str) -> crate::Result<Option<Value>> {
    let Some(token) = key(cfg) else {
        return Ok(None);
    };
    if cfg["enabled"] == false {
        return Ok(None);
    }
    let base = base_url(cfg);
    let models =
        crate::provider_catalog::fetch("ModelScope", &base, &token, proxy, &BUILTIN).await?;
    Ok(Some(
        json!({"connection_key":inventory_key(&base, &token),"models":models}),
    ))
}
