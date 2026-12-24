use reverie_core::{
    Kernel,
    host::{EventSink, KernelHost},
};
use reverie_protocol::{Reply, Request};
use serde_json::{Map, Value, json};
use std::{
    env,
    io::{self, BufRead, Write},
    sync::{Arc, Mutex},
};

fn write(output: &Mutex<io::Stdout>, reply: &Reply) -> io::Result<()> {
    let mut output = output
        .lock()
        .map_err(|_| io::Error::other("Bridge output lock was poisoned."))?;
    serde_json::to_writer(&mut *output, reply)?;
    output.write_all(b"\n")?;
    output.flush()
}

pub fn run() -> io::Result<()> {
    let host = Arc::new(KernelHost::new(Kernel::new(env::current_dir()?)?));
    let runtime = tokio::runtime::Runtime::new()?;
    let output = Arc::new(Mutex::new(io::stdout()));
    let failure = Arc::new(Mutex::new(None::<String>));
    let mut tasks: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    write(
        &output,
        &Reply::new(
            None,
            "ready",
            Map::from_iter([
                ("protocol_version".into(), json!(1)),
                (
                    "browser_protocol".into(),
                    json!(reverie_core::browser::BROWSER_PROTOCOL),
                ),
                (
                    "browser_actions".into(),
                    json!(reverie_core::browser::ActionKind::ALL),
                ),
            ]),
        ),
    )?;
    let startup_output = output.clone();
    let startup_failure = failure.clone();
    let startup_host = Arc::downgrade(&host);
    let startup_sink: EventSink = Arc::new(move |event| {
        let reply = Reply::new(
            None,
            "prompt.event",
            Map::from_iter([("event".into(), event)]),
        );
        if let Err(error) = write(&startup_output, &reply) {
            if let Ok(mut failure) = startup_failure.lock() {
                *failure = Some(error.to_string());
            }
            if let Some(host) = startup_host.upgrade() {
                host.cancel_all();
            }
        }
    });
    match runtime.block_on(async { host.start_plugin_updates(startup_sink.clone()) }) {
        Ok(Some(task)) => tasks.push(task),
        Ok(None) => {}
        Err(error) => startup_sink(
            json!({"type":"plugin.startup_check","automatic":true,"error":error.to_string()}),
        ),
    }
    for line in io::stdin().lock().lines() {
        let mut index = 0;
        while index < tasks.len() {
            if tasks[index].is_finished() {
                runtime
                    .block_on(tasks.swap_remove(index))
                    .map_err(io::Error::other)?;
            } else {
                index += 1;
            }
        }
        let line = line?;
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            continue;
        }
        let request = match serde_json::from_str::<Value>(line) {
            Ok(value) if value.is_object() => {
                let id = value.get("id").cloned().unwrap_or(Value::Null);
                match serde_json::from_value::<Request>(value) {
                    Ok(request) => request,
                    Err(error) => {
                        write(&output, &Reply::error(id, error))?;
                        continue;
                    }
                }
            }
            Ok(_) => {
                write(
                    &output,
                    &Reply::error(Value::Null, "Bridge message must be a JSON object."),
                )?;
                continue;
            }
            Err(error) => {
                write(&output, &Reply::error(Value::Null, error))?;
                continue;
            }
        };
        if KernelHost::is_deferred_connector_action(&request.action) {
            write(
                &output,
                &Reply::error(
                    request.id,
                    "Connector integration is deferred until after 3.0.",
                ),
            )?;
            continue;
        }
        let event_output = output.clone();
        let event_id = request.id.clone();
        let event_host = Arc::downgrade(&host);
        let event_failure = failure.clone();
        let sink: EventSink = Arc::new(move |event| {
            let reply = Reply::new(
                if event["automatic"].as_bool() == Some(true) {
                    None
                } else {
                    Some(event_id.clone())
                },
                "prompt.event",
                Map::from_iter([("event".into(), event)]),
            );
            if let Err(error) = write(&event_output, &reply) {
                if let Ok(mut failed) = event_failure.lock() {
                    *failed = Some(error.to_string());
                }
                if let Some(host) = event_host.upgrade() {
                    host.cancel_all();
                }
            }
        });
        if matches!(request.action.as_str(), "runPrompt" | "resumePrompt") {
            let pending = match if request.action == "resumePrompt" {
                host.begin_resume(&request.payload)
            } else {
                host.begin_prompt(&request.payload)
            } {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host.complete_prompt(request.id, pending, sink).await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if matches!(
            request.action.as_str(),
            "forkSession" | "rewindSession" | "deleteSession" | "deleteSessions"
        ) {
            let pending = match host.begin_session_views(&request.action, &request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host.complete_session_views(request.id, pending).await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if matches!(
            request.action.as_str(),
            "getView" | "setViewState" | "updateViewModelContext"
        ) {
            let pending = match host.begin_view_state(&request.action, &request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host.complete_view_state(request.id, pending).await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if request.action == "callPluginTool" {
            let pending = match host.begin_plugin_call(&request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host
                    .complete_plugin_call(request.id, pending, sink)
                    .await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if request.action == "callViewTool" {
            let pending = match host.begin_view_call(&request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host
                    .complete_view_call(request.id, pending, sink)
                    .await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if KernelHost::is_custom_action(&request.action) {
            let pending = match host.begin_custom_operation(&request.action, &request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = pending.complete(request.id).await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if request.action == "compactContext" {
            let pending = match host.begin_compaction(&request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host
                    .complete_compaction(request.id, pending, sink)
                    .await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if request.action == "refreshMarket" {
            let pending = match host.begin_market_refresh(&request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host.complete_market_refresh(request.id, pending).await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if KernelHost::is_extension_async_action(&request.action) {
            let pending = match host.begin_plugin_operation(&request.action, &request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host
                    .complete_plugin_operation(request.id, pending, sink)
                    .await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if request.action == "aioDecision" {
            let pending = match host.begin_aio_decision(&request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host
                    .complete_aio_decision(request.id, pending, sink)
                    .await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if matches!(
            request.action.as_str(),
            "refreshImageModelSources" | "refreshVideoModelSources"
        ) {
            let pending = match host.begin_media_refresh(&request.action, &request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_output = output.clone();
            let task_failure = failure.clone();
            let task_host = host.clone();
            tasks.push(runtime.spawn(async move {
                let reply = pending.complete(request.id).await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if request.action == "refreshModelSources" {
            let pending = match host.begin_model_refresh(&request.payload) {
                Ok(p) => p,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_output = output.clone();
            let task_failure = failure.clone();
            let task_host = host.clone();
            tasks.push(runtime.spawn(async move {
                let reply = pending.complete(request.id).await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if matches!(
            request.action.as_str(),
            "rollbackCheckpoint"
                | "probeProviders"
                | "getMemoryManagement"
                | "correctMemory"
                | "deleteMemory"
                | "previewLegacyMemoryImport"
                | "importLegacyMemory"
        ) || KernelHost::is_mode_async_action(&request.action)
        {
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host.dispatch(request, sink).await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else if KernelHost::is_context_action(&request.action) {
            let pending = match host.begin_context_job(&request.action, &request.payload) {
                Ok(pending) => pending,
                Err(error) => {
                    write(&output, &Reply::error(request.id, error))?;
                    continue;
                }
            };
            let task_host = host.clone();
            let task_output = output.clone();
            let task_failure = failure.clone();
            tasks.push(runtime.spawn(async move {
                let reply = task_host
                    .complete_context_job(request.id, pending, sink)
                    .await;
                if let Err(error) = write(&task_output, &reply) {
                    if let Ok(mut failure) = task_failure.lock() {
                        *failure = Some(error.to_string());
                    }
                    task_host.cancel_all();
                }
            }));
        } else {
            let shutdown = request.action == "shutdown";
            let initialize = request.action == "initialize";
            if shutdown {
                host.shutdown();
                runtime.block_on(async {
                    for task in tasks.drain(..) {
                        task.await.map_err(io::Error::other)?;
                    }
                    Ok::<_, io::Error>(())
                })?;
            }
            let reply = runtime.block_on(host.dispatch(request, sink.clone()));
            write(&output, &reply)?;
            if initialize && reply.kind == "state" {
                match runtime.block_on(async { host.start_plugin_updates(sink.clone()) }) {
                    Ok(Some(task)) => tasks.push(task),
                    Ok(None) => {}
                    Err(error) => sink(
                        json!({"type":"plugin.startup_check","automatic":true,"error":error.to_string()}),
                    ),
                }
            }
            if shutdown {
                break;
            }
        }
    }
    host.cancel_all();
    runtime.block_on(async {
        for task in tasks {
            task.await.map_err(io::Error::other)?;
        }
        host.close_extensions().await;
        Ok::<_, io::Error>(())
    })?;
    if let Some(error) = failure
        .lock()
        .map_err(|_| io::Error::other("Bridge error lock was poisoned."))?
        .take()
    {
        return Err(io::Error::other(error));
    }
    Ok(())
}
