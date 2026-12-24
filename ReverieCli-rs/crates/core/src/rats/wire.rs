use super::*;
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
};

const RETRY_BUDGET: Duration = Duration::from_secs(5);
const IO_POLL: Duration = Duration::from_millis(40);

fn raw_value<'a>(source: &'a str, wanted: &str) -> RatsResult<&'a str> {
    let bytes = source.as_bytes();
    let skip = |mut i: usize| {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        i
    };
    let mut i = skip(0);
    if bytes.get(i) != Some(&b'{') {
        return Err(failure("malformed_response"));
    }
    i += 1;
    let mut found = None;
    let mut seen = BTreeSet::new();
    loop {
        i = skip(i);
        if bytes.get(i) == Some(&b'}') {
            break;
        }
        let mut keys = serde_json::Deserializer::from_str(&source[i..]).into_iter::<String>();
        let key = keys
            .next()
            .ok_or_else(|| failure("malformed_response"))?
            .map_err(|_| failure("malformed_response"))?;
        if !seen.insert(key.clone()) {
            return Err(failure("malformed_response"));
        }
        i += keys.byte_offset();
        i = skip(i);
        if bytes.get(i) != Some(&b':') {
            return Err(failure("malformed_response"));
        }
        i = skip(i + 1);
        let start = i;
        let mut values = serde_json::Deserializer::from_str(&source[i..]).into_iter::<Value>();
        values
            .next()
            .ok_or_else(|| failure("malformed_response"))?
            .map_err(|_| failure("malformed_response"))?;
        i += values.byte_offset();
        if key == wanted {
            if found.is_some() {
                return Err(failure("malformed_response"));
            }
            found = Some(&source[start..i]);
        }
        i = skip(i);
        match bytes.get(i) {
            Some(b',') => i += 1,
            Some(b'}') => break,
            _ => return Err(failure("malformed_response")),
        }
    }
    found.ok_or_else(|| failure("result_hash_mismatch"))
}

pub(super) fn verify_response(raw: &[u8], status: u16, request_id: &str) -> RatsResult<Value> {
    if raw.len() > 1024 * 1024 {
        return Err(failure("response_too_large"));
    }
    let source = std::str::from_utf8(raw).map_err(|_| failure("malformed_response"))?;
    let payload: Value = serde_json::from_str(source).map_err(|_| failure("malformed_response"))?;
    if payload["protocol"] != PROTOCOL {
        return Err(failure("protocol_mismatch"));
    }
    if text(&payload["id"]).is_empty() {
        return Err(failure("response_id_missing"));
    }
    if payload["id"] != request_id {
        return Err(failure("response_id_mismatch"));
    }
    let failed = status >= 400 || payload["ok"] != true;
    let digest = text(&payload["result_sha256"]);
    if digest.is_empty() {
        return Err(failure("result_hash_missing"));
    }
    let raw = raw_value(source, if failed { "error" } else { "result" })?;
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || digest != sha(raw.as_bytes())
    {
        return Err(failure("result_hash_mismatch"));
    }
    if failed {
        let row = &payload["error"];
        let mut error = failure(if text(&row["code"]).is_empty() {
            "request_failed"
        } else {
            diagnostic_label(text(&row["code"]))
        });
        error.status = status;
        error.audit_id = text(&payload["audit_id"]).into();
        error.result_sha256 = digest.into();
        error.retryable = row["retryable"].as_bool().unwrap_or(false);
        error.retry = text(&row["retry"]).into();
        return Err(error);
    }
    if !payload["result"].is_object() {
        return Err(failure("malformed_response"));
    }
    Ok(payload["result"].clone())
}

fn io_error(error: &std::io::Error, cancel: &impl Fn() -> bool) -> RatsError {
    if cancel() {
        failure("cancelled")
    } else {
        let _ = error;
        failure("transport_error")
    }
}
fn io_remaining(end: Instant, cancel: &impl Fn() -> bool) -> RatsResult<Duration> {
    check(cancel)?;
    let remaining = end.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(failure("transport_error"));
    }
    Ok(remaining)
}
fn tcp_exchange(
    port: u16,
    body: &[u8],
    headers: &[(String, String)],
    end: Instant,
    cancel: &impl Fn() -> bool,
) -> RatsResult<(u16, Vec<u8>)> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let timeout = io_remaining(end, cancel)?.min(Duration::from_millis(100));
    let mut stream =
        TcpStream::connect_timeout(&address, timeout).map_err(|e| io_error(&e, cancel))?;
    let mut request = format!(
        "POST /rtp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        if name.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
            return Err(failure("invalid_header"));
        }
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    let mut bytes = request.into_bytes();
    bytes.extend_from_slice(body);
    let mut offset = 0;
    while offset < bytes.len() {
        stream
            .set_write_timeout(Some(io_remaining(end, cancel)?.min(IO_POLL)))
            .map_err(|e| io_error(&e, cancel))?;
        match stream.write(&bytes[offset..]) {
            Ok(0) => return Err(failure("transport_error")),
            Ok(n) => offset += n,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(io_error(&e, cancel)),
        }
    }
    let mut received = Vec::new();
    let mut block = [0u8; 8192];
    let (mut parsed_status, mut header_end, mut length, mut chunked) = (0, None, None, false);
    loop {
        stream
            .set_read_timeout(Some(io_remaining(end, cancel)?.min(IO_POLL)))
            .map_err(|e| io_error(&e, cancel))?;
        let read = stream.read(&mut block);
        // Even the last read can return after the deadline or a cancellation.
        io_remaining(end, cancel)?;
        match read {
            Ok(0) => break,
            Ok(n) => received.extend_from_slice(&block[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(e) => return Err(io_error(&e, cancel)),
        }
        if header_end.is_none() {
            if let Some(index) = received.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = std::str::from_utf8(&received[..index])
                    .map_err(|_| failure("malformed_response"))?;
                let mut lines = headers.split("\r\n");
                parsed_status = lines
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| failure("malformed_response"))?;
                for line in lines {
                    if let Some((name, value)) = line.split_once(':') {
                        match name.trim().to_ascii_lowercase().as_str() {
                            "content-length" => {
                                let parsed = value
                                    .trim()
                                    .parse::<usize>()
                                    .map_err(|_| failure("malformed_response"))?;
                                if length.replace(parsed).is_some() {
                                    return Err(failure("malformed_response"));
                                }
                            }
                            "transfer-encoding" => {
                                if value.trim().eq_ignore_ascii_case("chunked") {
                                    chunked = true;
                                } else {
                                    return Err(failure("malformed_response"));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                header_end = Some(index + 4);
            } else if received.len() > 32768 {
                return Err(failure("malformed_response"));
            }
        }
        if let Some(start) = header_end {
            if length.is_some_and(|n| n > 1024 * 1024)
                || received.len().saturating_sub(start) > 1024 * 1024 + 32768
            {
                return Err(failure("response_too_large"));
            }
            if chunked {
                if decode_chunked(&received[start..])?.is_some() {
                    break;
                }
            } else if length.is_some_and(|n| received.len() - start >= n) {
                break;
            }
        }
    }
    let start = header_end.ok_or_else(|| failure("malformed_response"))?;
    if chunked && length.is_some() {
        return Err(failure("malformed_response"));
    }
    let bytes = if chunked {
        decode_chunked(&received[start..])?.ok_or_else(|| failure("malformed_response"))?
    } else {
        let bytes = &received[start..];
        if length.is_some_and(|n| bytes.len() != n) {
            return Err(failure("malformed_response"));
        }
        bytes.to_vec()
    };
    if bytes.len() > 1024 * 1024 {
        return Err(failure("response_too_large"));
    }
    Ok((parsed_status, bytes))
}
pub(super) fn decode_chunked(bytes: &[u8]) -> RatsResult<Option<Vec<u8>>> {
    let mut i = 0;
    let mut output = Vec::new();
    loop {
        let Some(end) = bytes[i..].windows(2).position(|w| w == b"\r\n") else {
            return Ok(None);
        };
        let line =
            std::str::from_utf8(&bytes[i..i + end]).map_err(|_| failure("malformed_response"))?;
        let length = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| failure("malformed_response"))?;
        i += end + 2;
        if length == 0 {
            return if bytes.get(i..i + 2) == Some(b"\r\n") {
                Ok(Some(output))
            } else {
                Ok(None)
            };
        }
        if length > 1024 * 1024 - output.len() {
            return Err(failure("response_too_large"));
        }
        if bytes.len() < i + length + 2 {
            return Ok(None);
        }
        output.extend_from_slice(&bytes[i..i + length]);
        i += length;
        if bytes.get(i..i + 2) != Some(b"\r\n") {
            return Err(failure("malformed_response"));
        }
        i += 2;
    }
}

#[derive(Default)]
pub(super) struct RequestOptions<'a> {
    pub token: &'a str,
    pub control: bool,
    pub timeout: Option<Duration>,
    pub deadline_ms: Option<u64>,
    pub idempotency_key: &'a str,
    pub one_attempt: bool,
}
impl RequestOptions<'_> {
    pub(super) fn attempt_deadline(&self, start: Instant, now: Instant, attempt: usize) -> Instant {
        let timeout = self.timeout.unwrap_or(Duration::from_millis(1500));
        let mut budget = now.duration_since(start) + timeout;
        // A first tool call may use its full 12 s. Retries share the original 5 s window.
        if attempt > 1 {
            budget = budget.min(RETRY_BUDGET);
        }
        if let Some(ms) = self.deadline_ms {
            budget = budget.min(Duration::from_millis(ms));
        }
        start + budget
    }
}
impl RatsRuntime {
    pub(super) fn request(
        &self,
        descriptor: &Descriptor,
        role: &str,
        args: Value,
        capabilities: &Capabilities,
        options: RequestOptions<'_>,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        let operation = capabilities.operation(role);
        if options
            .deadline_ms
            .is_some_and(|d| d > capabilities.limit("deadline_ms"))
            || options.idempotency_key.len() as u64 > capabilities.limit("idempotency_key_bytes")
            || options.idempotency_key.contains(['\r', '\n'])
        {
            return Err(failure("invalid_request_options"));
        }
        let start = Instant::now();
        let caller_budget = options
            .deadline_ms
            .map_or(Duration::MAX, Duration::from_millis);
        let retry_end = start + caller_budget.min(RETRY_BUDGET);
        let mut attempt = 0;
        loop {
            attempt += 1;
            let end = options.attempt_deadline(start, Instant::now(), attempt);
            check(cancel)?;
            if Instant::now() >= end {
                return Err(failure(if start.elapsed() >= caller_budget {
                    "deadline_exceeded"
                } else {
                    "transport_error"
                }));
            }
            identity::process_matches(descriptor.pid, &descriptor.executable)?;
            let request_id = format!("reverie-cli-{}", uuid::Uuid::new_v4().simple());
            let mut envelope =
                json!({"id":request_id,"protocol":PROTOCOL,"op":operation,"args":args});
            if let Some(deadline) = options.deadline_ms {
                envelope["deadline_ms"] = json!(deadline);
            }
            if !options.idempotency_key.is_empty() {
                envelope["idempotency_key"] = json!(options.idempotency_key);
            }
            let body = serde_json::to_vec(&envelope).map_err(|_| failure("invalid_request"))?;
            if body.len() as u64 > capabilities.limit("request_bytes")
                || body.len() > 1024 * 1024
                || request_id.len() as u64 > capabilities.limit("request_id_bytes")
            {
                return Err(failure("request_too_large"));
            }
            if role == "session.open"
                && text(&args["client"]).len() as u64 > capabilities.limit("client_name_bytes")
            {
                return Err(failure("request_too_large"));
            }
            let auth =
                capabilities
                    .auth
                    .get(role)
                    .map(String::as_str)
                    .unwrap_or(if options.control {
                        "control"
                    } else if options.token.is_empty() {
                        "none"
                    } else {
                        "session"
                    });
            let token = if auth == "control" {
                descriptor.control_token.as_str()
            } else {
                options.token
            };
            let headers = if auth == "none" || token.is_empty() {
                vec![]
            } else {
                vec![(
                    if auth == "control" {
                        capabilities.control_header.clone()
                    } else {
                        capabilities.session_header.clone()
                    },
                    token.into(),
                )]
            };
            let result = tcp_exchange(descriptor.port, &body, &headers, end, cancel)
                .and_then(|(status, raw)| {
                    let value = verify_response(&raw, status, &request_id)?;
                    io_remaining(end, cancel)?;
                    Ok(value)
                })
                .map_err(|e| {
                    if e.code != "cancelled" && start.elapsed() >= caller_budget {
                        failure("deadline_exceeded")
                    } else {
                        e
                    }
                });
            match result {
                Ok(value) => {
                    self.diagnostic(
                        "rtp.request",
                        &descriptor.provider_id,
                        &descriptor.service_id,
                        role,
                        "",
                        start.elapsed(),
                    );
                    return Ok(value);
                }
                Err(mut error) => {
                    self.diagnostic(
                        "rtp.request",
                        &descriptor.provider_id,
                        &descriptor.service_id,
                        role,
                        &error.code,
                        start.elapsed(),
                    );
                    error.attempts = attempt;
                    let delay = Duration::from_millis(120 * (1u64 << (attempt - 1)));
                    let resume = Instant::now() + delay;
                    if options.one_attempt
                        || attempt >= 3
                        || !capabilities.may_retry(role, &error)
                        || resume >= retry_end
                    {
                        return Err(error);
                    }
                    while Instant::now() < resume {
                        check(cancel)?;
                        let left = resume.saturating_duration_since(Instant::now());
                        thread::sleep(left.min(Duration::from_millis(5)));
                    }
                }
            }
        }
    }
}
