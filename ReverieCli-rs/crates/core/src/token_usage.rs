//! Project-scoped statistics for exact, provider-reported Rust chat usage.
//! Prices are local estimates. No prompt text or credentials are stored.
mod prices;
use crate::{Kernel, Result, config, session::SessionStore};
use chrono::{NaiveDate, SecondsFormat, Utc};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, path::Path};

// Bound materialized dimensions and the single-response CSV, not the
// number of validated calls that can contribute to a summary.
const MAX_ROWS: usize = 20_000;
const MAX_FIELD: i64 = 100_000_000_000;
const FIELDS: [&str; 5] = ["start", "end", "project", "session", "model"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TotalSource {
    Reported,
    Derived,
    Unrecorded,
}

impl TotalSource {
    fn label(self) -> &'static str {
        match self {
            Self::Reported => "api",
            Self::Derived => "derived",
            Self::Unrecorded => "unknown",
        }
    }

    fn stored(label: Option<&str>) -> Result<Self> {
        match label {
            Some("api") => Ok(Self::Reported),
            Some("derived") => Ok(Self::Derived),
            None => Ok(Self::Unrecorded),
            Some(_) => Err("Unrecognized token total provenance.".into()),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Counters {
    input: i64,
    cached: Option<i64>,
    reasoning: Option<i64>,
    output: i64,
    total: i64,
    total_source: TotalSource,
}

impl Counters {
    fn uncached(&self) -> i64 {
        // Match the legacy CSV and report: charge missing cache telemetry
        // to ordinary input, while leaving the actual cache value unknown.
        self.input - self.cached.unwrap_or(0)
    }
}

fn number(value: &Value) -> Option<i64> {
    value.as_i64().filter(|n| (0..=MAX_FIELD).contains(n))
}

fn chat_counters(usage: &Value) -> Option<Counters> {
    let input = number(&usage["prompt_tokens"])?;
    let output = number(&usage["completion_tokens"])?;
    let (total, total_source) = total_from(&usage["total_tokens"], input, output)?;
    let cached = number(&usage["prompt_tokens_details"]["cached_tokens"]).filter(|n| *n <= input);
    // Chat includes reasoning in completion_tokens; never add it to total.
    let reasoning =
        number(&usage["completion_tokens_details"]["reasoning_tokens"]).filter(|n| *n <= output);
    (total >= input + output).then_some(Counters {
        input,
        cached,
        reasoning,
        output,
        total,
        total_source,
    })
}

fn provider_counters(transport: &str, usage: &Value) -> Option<Counters> {
    let optional = |field: &str| match usage.get(field) {
        Some(n) if !n.is_null() => number(n),
        _ => Some(0),
    };
    let (input, output, cached, reasoning, total) = match transport {
        "openai-chat" => return chat_counters(usage),
        "openai-responses" => (
            number(&usage["input_tokens"])?,
            number(&usage["output_tokens"])?,
            number(&usage["input_tokens_details"]["cached_tokens"]),
            number(&usage["output_tokens_details"]["reasoning_tokens"]),
            &usage["total_tokens"],
        ),
        // Anthropic reports cache reads and writes outside of ordinary input.
        "anthropic" => (
            number(&usage["input_tokens"])?
                + optional("cache_creation_input_tokens")?
                + optional("cache_read_input_tokens")?,
            number(&usage["output_tokens"])?,
            number(&usage["cache_read_input_tokens"]),
            None,
            &Value::Null,
        ),
        "gemini" => (
            number(&usage["promptTokenCount"])? + optional("toolUsePromptTokenCount")?,
            number(&usage["candidatesTokenCount"])? + optional("thoughtsTokenCount")?,
            number(&usage["cachedContentTokenCount"]),
            number(&usage["thoughtsTokenCount"]),
            &usage["totalTokenCount"],
        ),
        _ => return None,
    };
    let (total, total_source) = total_from(total, input, output)?;
    (total >= input + output).then_some(Counters {
        input,
        output,
        total,
        total_source,
        cached: cached.filter(|n| *n <= input),
        reasoning: reasoning.filter(|n| *n <= output),
    })
}

fn total_from(raw: &Value, input: i64, output: i64) -> Option<(i64, TotalSource)> {
    if raw.is_null() {
        Some((input + output, TotalSource::Derived))
    } else {
        Some((number(raw)?, TotalSource::Reported))
    }
}

enum UsageOrigin {
    Chat(i64),
    McpSampling(String),
}

impl SessionStore {
    pub(crate) fn record_chat_usage(
        &mut self,
        session: &str,
        run: &str,
        iteration: i64,
        model: &Value,
        usage: &Value,
    ) -> Result<()> {
        self.record_provider_usage(session, run, UsageOrigin::Chat(iteration), model, usage)
    }

    pub(crate) fn record_mcp_sampling_usage(
        &mut self,
        binding: &crate::mcp::client_requests::ClientRequestBinding,
        model: &Value,
        usage: &Value,
    ) -> Result<()> {
        // The host has already matched the live project, lease, run and call.
        // Preserve typed JSON-RPC identities without retaining remote ID text.
        let identity = crate::permissions::fingerprint(&json!([
            binding.call_id,
            binding.server_id,
            binding.generation,
            binding.parent_request_id,
            binding.server_request_id
        ]))?;
        self.record_provider_usage(
            &binding.session_id,
            &binding.run_id,
            UsageOrigin::McpSampling(identity),
            model,
            usage,
        )
    }

    fn record_provider_usage(
        &mut self,
        session: &str,
        run: &str,
        origin: UsageOrigin,
        model: &Value,
        usage: &Value,
    ) -> Result<()> {
        let provider =
            crate::provider::transport_name(model["provider"].as_str().unwrap_or("openai-chat"))?;
        let Some(c) = provider_counters(provider, usage) else {
            return Ok(());
        };
        let Some(name) = model["model"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 512)
        else {
            return Ok(());
        };
        let display = model["model_display_name"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 512)
            .unwrap_or(name);
        // Validate ownership and insert on one locked snapshot. The shared
        // borrow lets us reuse the transcript's exact path/assistant guard.
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let Some(metadata) = tx
            .query_row(
                "SELECT c.metadata FROM task_runs r JOIN conversations c ON c.id=r.session_id
                 WHERE r.id=? AND r.session_id=? AND r.state='running' AND c.deleted=0",
                params![run, session],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        else {
            return Ok(());
        };
        self.require_transcript_owner(&serde_json::from_str(&metadata)?)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS native_chat_usage (
                run_id TEXT NOT NULL REFERENCES task_runs(id),
                iteration INTEGER NOT NULL,
                session_id TEXT NOT NULL REFERENCES conversations(id),
                occurred_at TEXT NOT NULL, model TEXT NOT NULL, model_name TEXT NOT NULL,
                input_tokens INTEGER NOT NULL, cached_tokens INTEGER,
                output_tokens INTEGER NOT NULL, total_tokens INTEGER NOT NULL,
                PRIMARY KEY(run_id, iteration)
            );",
        )?;
        let iteration = match &origin {
            UsageOrigin::Chat(n) => *n,
            UsageOrigin::McpSampling(identity) => {
                // Keep the legacy (run, iteration) primary key and nonnegative
                // chat slots intact. Allocate callback slots under this same
                // immediate transaction so a replay cannot bill a second time.
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS native_mcp_sampling_usage (
                        run_id TEXT NOT NULL, iteration INTEGER NOT NULL CHECK (iteration < 0),
                        request_hash TEXT NOT NULL,
                        PRIMARY KEY(run_id,iteration), UNIQUE(run_id,request_hash),
                        FOREIGN KEY(run_id,iteration) REFERENCES native_chat_usage(run_id,iteration)
                            ON DELETE CASCADE
                    );",
                )?;
                if tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM native_mcp_sampling_usage
                     WHERE run_id=? AND request_hash=?)",
                    params![run, identity],
                    |row| row.get::<_, bool>(0),
                )? {
                    return Ok(());
                }
                tx.query_row(
                    "SELECT COALESCE(MIN(iteration),0) FROM native_chat_usage
                     WHERE run_id=? AND iteration<0",
                    [run],
                    |row| row.get::<_, i64>(0),
                )?
                .checked_sub(1)
                .ok_or("MCP sampling usage limit exceeded.")?
            }
        };
        let inserted = tx.execute(
            "INSERT INTO native_chat_usage
             SELECT r.id,?,r.session_id,?,?,?,?,?,?,?
             FROM task_runs r JOIN conversations c ON c.id=r.session_id
             WHERE r.id=? AND r.session_id=? AND r.state='running' AND c.deleted=0
             ON CONFLICT(run_id,iteration) DO NOTHING",
            params![
                iteration,
                Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
                name,
                display,
                c.input,
                c.cached,
                c.output,
                c.total,
                run,
                session
            ],
        )?;
        if inserted == 1
            && let UsageOrigin::McpSampling(identity) = origin
        {
            tx.execute(
                "INSERT INTO native_mcp_sampling_usage (run_id,iteration,request_hash)
                 VALUES (?,?,?)",
                params![run, iteration, identity],
            )?;
        }
        // Older development builds insert by column position. Keep their
        // ledger schema intact; absent detail is unknown, not a reported zero.
        if inserted == 1
            && let Some(reasoning) = c.reasoning
        {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS native_chat_reasoning (
                    run_id TEXT NOT NULL, iteration INTEGER NOT NULL,
                    reasoning_tokens INTEGER NOT NULL,
                    PRIMARY KEY(run_id,iteration),
                    FOREIGN KEY(run_id,iteration) REFERENCES native_chat_usage(run_id,iteration)
                        ON DELETE CASCADE
                );",
            )?;
            tx.execute(
                "INSERT INTO native_chat_reasoning(run_id,iteration,reasoning_tokens)
                 VALUES (?,?,?)",
                params![run, iteration, reasoning],
            )?;
        }
        if inserted == 1 && provider != "openai-chat" {
            tx.execute_batch("CREATE TABLE IF NOT EXISTS native_chat_transport (
                run_id TEXT NOT NULL,iteration INTEGER NOT NULL,provider TEXT NOT NULL,
                cache_creation INTEGER, PRIMARY KEY(run_id,iteration),
                FOREIGN KEY(run_id,iteration) REFERENCES native_chat_usage(run_id,iteration) ON DELETE CASCADE
            )")?;
            tx.execute(
                "INSERT INTO native_chat_transport VALUES (?,?,?,?)",
                params![
                    run,
                    iteration,
                    provider,
                    number(&usage["cache_creation_input_tokens"])
                ],
            )?;
        }
        if inserted == 1 {
            // Preserve older writers and historical reads by attaching provenance
            // only to the event written here, without changing the base ledger.
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS native_chat_total_source (
                    run_id TEXT NOT NULL, iteration INTEGER NOT NULL,
                    source TEXT NOT NULL CHECK (source IN ('api', 'derived')),
                    PRIMARY KEY(run_id,iteration),
                    FOREIGN KEY(run_id,iteration) REFERENCES native_chat_usage(run_id,iteration)
                        ON DELETE CASCADE
                )",
            )?;
            tx.execute(
                "INSERT INTO native_chat_total_source VALUES (?,?,?)",
                params![run, iteration, c.total_source.label()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[derive(Default, Serialize)]
struct Totals {
    calls: i64,
    input_tokens: i64,
    uncached_input_tokens: i64,
    cached_input_tokens: i64,
    output_tokens: i64,
    total_tokens: i64,
    api_calls: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    mcp_sampling_calls: Option<i64>,
    mixed_calls: i64,
    local_calls: i64,
    historical_calls: i64,
    unknown_cache_calls: i64,
    // Known reasoning is a subset of output, never an additional billed count.
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_tokens: Option<i64>,
    unknown_reasoning_calls: i64,
    // Cache creation has a known input-subset meaning only for Anthropic.
    anthropic_calls: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    anthropic_cache_creation_tokens: Option<i64>,
    unknown_anthropic_cache_creation_calls: i64,
    unpriced_calls: i64,
    costs: BTreeMap<String, f64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    total_sources: BTreeMap<&'static str, i64>,
}

impl Totals {
    fn record(&mut self, row: &Row, cost: Option<(&str, f64)>) -> Result<()> {
        row.validate_report_counters()?;
        // Treat absence as unreported, never as a measured zero. Stage these
        // additional counters before ordinary aggregation so overflow cannot
        // mutate any existing total or attach an invented reasoning value.
        let reasoning_tokens = match row.counters.reasoning {
            Some(count) => Some(
                self.reasoning_tokens
                    .unwrap_or(0)
                    .checked_add(count)
                    .ok_or("Reasoning token count exceeds numeric range.")?,
            ),
            None => self.reasoning_tokens,
        };
        let unknown_reasoning_calls = self
            .unknown_reasoning_calls
            .checked_add(i64::from(row.counters.reasoning.is_none()))
            .ok_or("Reasoning coverage count exceeds numeric range.")?;
        let (
            anthropic_calls,
            anthropic_cache_creation_tokens,
            unknown_anthropic_cache_creation_calls,
        ) = if row.provider == "anthropic" {
            (
                self.anthropic_calls
                    .checked_add(1)
                    .ok_or("Anthropic call count exceeds numeric range.")?,
                match row.cache_creation {
                    Some(count) => Some(
                        self.anthropic_cache_creation_tokens
                            .unwrap_or(0)
                            .checked_add(count)
                            .ok_or("Anthropic cache creation count exceeds numeric range.")?,
                    ),
                    None => self.anthropic_cache_creation_tokens,
                },
                self.unknown_anthropic_cache_creation_calls
                    .checked_add(i64::from(row.cache_creation.is_none()))
                    .ok_or("Anthropic cache creation coverage exceeds numeric range.")?,
            )
        } else {
            (
                self.anthropic_calls,
                self.anthropic_cache_creation_tokens,
                self.unknown_anthropic_cache_creation_calls,
            )
        };
        self.calls += 1;
        self.api_calls += 1;
        *self
            .total_sources
            .entry(row.counters.total_source.label())
            .or_default() += 1;
        if row.mcp_sampling {
            *self.mcp_sampling_calls.get_or_insert(0) += 1;
        }
        if let Some((currency, amount)) = cost {
            let subtotal = self.costs.entry(currency.to_owned()).or_default();
            *subtotal += amount;
            if !subtotal.is_finite() {
                return Err("Token price estimate exceeds numeric range.".into());
            }
        } else {
            self.unpriced_calls += 1;
        }
        self.unknown_cache_calls += i64::from(row.counters.cached.is_none());
        for (target, delta) in [
            (&mut self.input_tokens, row.counters.input),
            (
                &mut self.cached_input_tokens,
                row.counters.cached.unwrap_or(0),
            ),
            (&mut self.uncached_input_tokens, row.counters.uncached()),
            (&mut self.output_tokens, row.counters.output),
            (&mut self.total_tokens, row.counters.total),
        ] {
            *target = target
                .checked_add(delta)
                .ok_or("Token count exceeds numeric range.")?;
        }
        self.reasoning_tokens = reasoning_tokens;
        self.unknown_reasoning_calls = unknown_reasoning_calls;
        self.anthropic_calls = anthropic_calls;
        self.anthropic_cache_creation_tokens = anthropic_cache_creation_tokens;
        self.unknown_anthropic_cache_creation_calls = unknown_anthropic_cache_creation_calls;
        Ok(())
    }
}

struct Row {
    timestamp: String,
    session: String,
    session_name: String,
    model: String,
    display: String,
    provider: String,
    cache_creation: Option<i64>,
    mcp_sampling: bool,
    counters: Counters,
}

impl Row {
    fn validate_report_counters(&self) -> Result<()> {
        let c = &self.counters;
        let invalid = "Stored token counters are inconsistent; statistics cannot be confirmed.";
        if c.input < 0 || c.output < 0 || c.total < 0 {
            return Err(invalid.into());
        }
        let minimum = c.input.checked_add(c.output).ok_or(invalid)?;
        // All current transport parsers accept a reported total above input +
        // output. Legacy records without provenance can also validly exceed it.
        // Only a known derived total is necessarily the exact sum.
        if c.total < minimum
            || (c.total_source == TotalSource::Derived && c.total != minimum)
            || c.cached
                .is_some_and(|cached| cached < 0 || cached > c.input)
            || c.reasoning
                .is_some_and(|reasoning| reasoning < 0 || reasoning > c.output)
            || self.cache_creation.is_some_and(|creation| {
                // Cache reads and writes are disjoint parts of Anthropic input.
                // With no read subtotal, the full input remains the only known bound.
                creation < 0 || (self.provider == "anthropic" && creation > c.uncached())
            })
        {
            return Err(invalid.into());
        }
        // Missing telemetry remains unknown. No stored row is rewritten, and
        // unrecorded provenance is not inferred from an arithmetic coincidence.
        Ok(())
    }
}
// The stored date prefix must satisfy the same proleptic Gregorian calendar
// contract as TUI date bounds. Do not re-interpret or rewrite old timestamps.
fn report_day(timestamp: &str) -> Result<&str> {
    timestamp
        .get(..10)
        .filter(|date| valid_utc_date(date))
        .ok_or_else(|| "Invalid stored token usage date.".into())
}
fn valid_utc_date(date: &str) -> bool {
    let b = date.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b
            .iter()
            .enumerate()
            .all(|(i, ch)| i == 4 || i == 7 || ch.is_ascii_digit())
    {
        return false;
    }
    let digit = |i: usize| u32::from(b[i] - b'0');
    let year = digit(0) * 1000 + digit(1) * 100 + digit(2) * 10 + digit(3);
    let month = digit(5) * 10 + digit(6);
    let day = digit(8) * 10 + digit(9);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=last).contains(&day)
}

fn filters_from(payload: &Value) -> Result<BTreeMap<String, String>> {
    let mut filters = BTreeMap::new();
    if payload["filters"].is_null() {
        return Ok(filters);
    }
    for (key, value) in payload["filters"]
        .as_object()
        .ok_or("Token filters must be an object.")?
    {
        if !FIELDS.contains(&key.as_str()) {
            return Err("Unknown token filter.".into());
        }
        let value = value
            .as_str()
            .ok_or("Token filters must contain text.")?
            .trim();
        if value.is_empty() {
            continue;
        }
        if value.len() > 640 {
            return Err("Token filter is too long.".into());
        }
        if matches!(key.as_str(), "start" | "end")
            && (value.len() != 10 || NaiveDate::parse_from_str(value, "%Y-%m-%d").is_err())
        {
            return Err("Dates must use YYYY-MM-DD (UTC).".into());
        }
        filters.insert(key.clone(), value.to_owned());
    }
    if filters
        .get("start")
        .zip(filters.get("end"))
        .is_some_and(|(start, end)| start > end)
    {
        return Err("Start date must precede end date.".into());
    }
    Ok(filters)
}

#[derive(Default)]
struct LedgerOptions {
    sessions: BTreeMap<String, String>,
    models: BTreeMap<(String, String), String>,
}

// The established external model key is intentionally not changed.
fn statistics_model_key(provider: &str, model: &str) -> String {
    format!("{provider}::{model}")
}

impl LedgerOptions {
    fn ambiguous_model_keys(&self) -> std::collections::BTreeSet<String> {
        let mut seen = std::collections::BTreeSet::new();
        let mut ambiguous = std::collections::BTreeSet::new();
        for (provider, model) in self.models.keys() {
            let key = statistics_model_key(provider, model);
            if !seen.insert(key.clone()) {
                ambiguous.insert(key);
            }
        }
        ambiguous
    }

    fn model_options(&self, ambiguous: &std::collections::BTreeSet<String>) -> Vec<Value> {
        self.models
            .iter()
            .filter_map(|((provider, id), display)| {
                let key = statistics_model_key(provider, id);
                (!ambiguous.contains(&key)).then(|| {
                    json!({
                        "id":key,"name":statistics_model_name(id, display),"provider":provider
                    })
                })
            })
            .collect()
    }
}

fn ensure_model_key_unambiguous(
    ambiguous: &std::collections::BTreeSet<String>,
    key: Option<&str>,
) -> Result<()> {
    if key.is_some_and(|key| ambiguous.contains(key)) {
        return Err("Stored model identities share the selected token statistics key; the report cannot be confirmed.".into());
    }
    Ok(())
}

fn model_identity_warning(ambiguous: &std::collections::BTreeSet<String>) -> Option<&'static str> {
    (!ambiguous.is_empty()).then_some("Some stored model identities share a legacy statistics key and cannot be selected separately. They are omitted from model options; requests for ambiguous usage are rejected.")
}

fn visit_filtered_ledger(
    base: &Path,
    scope: Value,
    filters: &BTreeMap<String, String>,
    export: bool,
    mut visit: impl FnMut(Row, usize) -> Result<()>,
) -> Result<LedgerOptions> {
    let mut ledger = LedgerOptions::default();
    let project_id = scope["workspace_id"].as_str().unwrap_or("aio").to_owned();
    let Some(store) = SessionStore::open_read_only_scope(base, scope)? else {
        return Ok(ledger);
    };
    // Keep the option lists, ownership checks and result window on one
    // snapshot. Filtering must not hide a conflicting run or expose its name.
    let tx = store.db.unchecked_transaction()?;
    let (exists, details, transports, sampling, provenance): (bool, bool, bool, bool, bool) = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='native_chat_usage'),
                EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='native_chat_reasoning'),
                EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='native_chat_transport'),
                EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='native_mcp_sampling_usage'),
                EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='native_chat_total_source')",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    if !exists {
        return Ok(ledger);
    }
    let (join, provider, creation) = if transports {
        (
            "LEFT JOIN native_chat_transport t ON t.run_id=u.run_id AND t.iteration=u.iteration",
            "COALESCE(t.provider,'openai-chat')",
            "t.cache_creation",
        )
    } else {
        ("", "'openai-chat'", "NULL")
    };
    let limit = MAX_ROWS as i64 + 1;
    {
        let mut owners = tx.prepare(
            "SELECT DISTINCT u.session_id, r.session_id, c.name, c.metadata
             FROM native_chat_usage u JOIN conversations c ON c.id=u.session_id
             LEFT JOIN task_runs r ON r.id=u.run_id
             WHERE c.deleted=0 LIMIT ?",
        )?;
        let mut cursor = owners.query([limit])?;
        while let Some(r) = cursor.next()? {
            let session: String = r.get(0)?;
            if r.get::<_, Option<String>>(1)?.as_deref() != Some(session.as_str()) {
                return Err("Token usage does not match its original run.".into());
            }
            if ledger.sessions.len() == MAX_ROWS {
                return Err("Too many sessions for token statistics.".into());
            }
            store.require_transcript_owner(&serde_json::from_str(&r.get::<_, String>(3)?)?)?;
            ledger.sessions.insert(session, r.get(2)?);
        }
    }
    {
        let mut models = tx.prepare(&format!(
            "SELECT u.model, u.model_name, {provider}, MIN(u.occurred_at)
             FROM native_chat_usage u JOIN conversations c ON c.id=u.session_id {join}
             WHERE c.deleted=0 GROUP BY {provider},u.model LIMIT ?"
        ))?;
        let mut cursor = models.query([limit])?;
        while let Some(r) = cursor.next()? {
            if ledger.models.len() == MAX_ROWS {
                return Err("Too many models for token statistics.".into());
            }
            ledger.models.insert((r.get(2)?, r.get(0)?), r.get(1)?);
        }
    }
    if filters.get("project").is_some_and(|id| id != &project_id) {
        return Ok(ledger);
    }
    // The existing catalog already distinguishes provider/model tuples. Do not
    // let a flattened legacy key select two identities or attach the wrong price.
    // An unrelated model/date/session filter still retains its ordinary scope.
    let ambiguous = ledger.ambiguous_model_keys();
    ensure_model_key_unambiguous(&ambiguous, filters.get("model").map(String::as_str))?;
    // Only static SQL varies with schema. All user filters are parameters.
    let reasoning = if details {
        "(SELECT d.reasoning_tokens FROM native_chat_reasoning d
          WHERE d.run_id=u.run_id AND d.iteration=u.iteration)"
    } else {
        "NULL"
    };
    let is_sampling = if sampling {
        "EXISTS(SELECT 1 FROM native_mcp_sampling_usage s
          WHERE s.run_id=u.run_id AND s.iteration=u.iteration)"
    } else {
        "0"
    };
    let total_source = if provenance {
        "(SELECT p.source FROM native_chat_total_source p
          WHERE p.run_id=u.run_id AND p.iteration=u.iteration)"
    } else {
        "NULL"
    };
    let mut statement = tx.prepare(&format!(
        "SELECT u.occurred_at,u.session_id,c.name,u.model,u.model_name,
                u.input_tokens,u.cached_tokens,u.output_tokens,u.total_tokens,{reasoning},{provider},{creation},{is_sampling},{total_source}
         FROM native_chat_usage u JOIN conversations c ON c.id=u.session_id {join}
         WHERE c.deleted=0
           AND (?1 IS NULL OR u.session_id=?1 OR (?2 || '::' || u.session_id)=?1)
           AND (?3 IS NULL OR ({provider} || '::' || u.model)=?3)
           AND (?4 IS NULL OR u.occurred_at>=?4)
           AND (?5 IS NULL OR substr(u.occurred_at,1,10)<=?5)
         ORDER BY u.occurred_at,u.run_id,u.iteration LIMIT ?6"
    ))?;
    let mut cursor = statement.query(params![
        filters.get("session"),
        project_id,
        filters.get("model"),
        filters.get("start"),
        filters.get("end"),
        if export { limit } else { -1 },
    ])?;
    // Report callers fold one row at a time under the same read transaction.
    // Only an export materializes each event. Read one extra to reject truncation.
    let mut row_number = 0;
    while let Some(r) = cursor.next()? {
        row_number += 1;
        if export && row_number > MAX_ROWS {
            return Err(
                "More than 20,000 usage entries match. Narrow the date, session or model filter."
                    .into(),
            );
        }
        let row = Row {
            timestamp: r.get(0)?,
            session: r.get(1)?,
            session_name: r.get(2)?,
            model: r.get(3)?,
            display: r.get(4)?,
            provider: r.get(10)?,
            cache_creation: r.get(11)?,
            mcp_sampling: r.get(12)?,
            counters: Counters {
                input: r.get(5)?,
                cached: r.get(6)?,
                output: r.get(7)?,
                total: r.get(8)?,
                reasoning: r.get(9)?,
                total_source: TotalSource::stored(r.get_ref(13)?.as_str_or_null()?)?,
            },
        };
        if !ambiguous.is_empty() {
            ensure_model_key_unambiguous(
                &ambiguous,
                Some(&statistics_model_key(&row.provider, &row.model)),
            )?;
        }
        visit(row, row_number)?;
    }
    Ok(ledger)
}

const CSV_HEADER: &str = "occurred_at,project_name,project_id,session_name,session_id,provider,model,model_display_name,calls,input_tokens,uncached_input_tokens,cached_input_tokens,output_tokens,reasoning_tokens,cache_creation_tokens,total_tokens,usage_source,input_source,output_source,total_source,currency,estimated_cost\r\n";

fn csv_string(text: &str) -> String {
    let neutralized = if text.trim_start().starts_with(['=', '+', '-', '@']) {
        format!("'{text}")
    } else {
        text.to_owned()
    };
    format!("\"{}\"", neutralized.replace('"', "\"\""))
}

fn csv_group(cells: &[String]) -> String {
    format!("{}\r\n", cells.join(","))
}

fn csv_row(row: &Row, project_name: &str, project_id: &str, cost: Option<(&str, f64)>) -> String {
    let c = &row.counters;
    let fields = [
        csv_string(&row.timestamp),
        csv_string(project_name),
        csv_string(project_id),
        csv_string(&row.session_name),
        csv_string(&row.session),
        // Keep the four established transport cells byte-compatible. Older or
        // future labels read from the ledger still need normal CSV text encoding.
        match row.provider.as_str() {
            "openai-chat" | "openai-responses" | "anthropic" | "gemini" => row.provider.clone(),
            _ => csv_string(&row.provider),
        },
        csv_string(&row.model),
        csv_string(&row.display),
        "1".into(),
        c.input.to_string(),
        c.uncached().to_string(),
        c.cached.map(|n| n.to_string()).unwrap_or_default(),
        c.output.to_string(),
        c.reasoning.map(|n| n.to_string()).unwrap_or_default(),
        row.cache_creation
            .map(|n| n.to_string())
            .unwrap_or_default(),
        c.total.to_string(),
        "api".into(),
        "api".into(),
        "api".into(),
        c.total_source.label().into(),
        cost.map(|(currency, _)| currency.to_owned())
            .unwrap_or_default(),
        cost.map(|(_, amount)| amount.to_string())
            .unwrap_or_default(),
    ];
    csv_group(&fields)
}

fn statistics_model_name<'a>(model: &'a str, stored_name: &'a str) -> &'a str {
    if stored_name.is_empty() {
        model
    } else {
        stored_name
    }
}

impl Kernel {
    pub(super) fn handle_token_usage(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        if action == "setTokenPrice" {
            return prices::save(&self.app_root, payload);
        }
        let assistant = payload["assistantId"] == "aio";
        if !assistant && !payload["assistantId"].is_null() {
            return Err("Unknown assistant scope.".into());
        }
        let root = match payload.get("projectRoot") {
            None | Some(Value::Null) => config::canonical_project(&self.project_root)?,
            Some(Value::String(root)) if !root.is_empty() => {
                config::canonical_project(Path::new(root))?
            }
            _ => return Err("Invalid token statistics project root.".into()),
        };
        let filters = filters_from(payload)?;
        // Never infer a ledger's owner from an active assistant or a case-folded ID.
        let scope = if assistant {
            json!({"assistant_id":"aio"})
        } else {
            config::workspace_metadata(&root)
        };
        let project = scope["workspace_id"].as_str().unwrap_or("aio").to_owned();
        let base = if assistant {
            Some(crate::modes::aio::read_only_data_directory(&self.app_root)?)
        } else {
            crate::project_storage::find_existing_exact(
                &self.app_root.join(".reverie/projects"),
                &root,
            )?
        };
        let name = if assistant {
            "AiO".to_owned()
        } else {
            config::project_name(&root)
        };
        let root = if assistant { None } else { Some(root) };
        let prices = prices::read(&self.app_root)?;
        let mut totals = Totals::default();
        let (mut models, mut daily) = (BTreeMap::new(), BTreeMap::new());
        let mut csv = CSV_HEADER.to_owned();
        let mut sampling_rows = Vec::new();
        let export = action == "exportTokenStatistics";
        let visit = |row: Row, row_number: usize| -> Result<()> {
            // Validate the common row before either price calculation or CSV serialization.
            row.validate_report_counters()?;
            let model_key = statistics_model_key(&row.provider, &row.model);
            let day = report_day(&row.timestamp)?;
            let cost = prices
                .get(&model_key)
                .map(|price| (price.currency.as_str(), price.cost(&row.counters)));
            if cost.is_some_and(|(_, amount)| !amount.is_finite()) {
                return Err("Token price estimate exceeds numeric range.".into());
            }
            if !export {
                totals.record(&row, cost)?;
                let (model, _, _, _) = models.entry(model_key).or_insert_with(|| {
                    (
                        Totals::default(),
                        row.model.clone(),
                        row.display.clone(),
                        row.provider.clone(),
                    )
                });
                model.record(&row, cost)?;
                if daily.len() == MAX_ROWS && !daily.contains_key(day) {
                    return Err("Too many days for token statistics.".into());
                }
                daily
                    .entry(day.to_owned())
                    .or_insert_with(Totals::default)
                    .record(&row, cost)?;
            } else {
                // The 22 CSV columns describe API provenance, not the caller.
                // Optional SDK metadata uses one-based data rows (no header).
                if row.mcp_sampling {
                    sampling_rows.push(row_number);
                }
                csv.push_str(&csv_row(&row, &name, &project, cost));
            }
            Ok(())
        };
        let ledger = if let Some(base) = base {
            visit_filtered_ledger(&base, scope, &filters, export, visit)?
        } else {
            LedgerOptions::default()
        };
        if export {
            let mut export = json!({"filename":"Reverie-Tokens.csv","content":csv});
            if !sampling_rows.is_empty() {
                export["mcp_sampling_rows"] = json!(sampling_rows);
            }
            return Ok(("token.csv", export));
        }
        let ambiguous = ledger.ambiguous_model_keys();
        let options = ledger.model_options(&ambiguous);
        let mut warnings = vec![
            "Only validated provider-reported chat usage in this scope is included. Legacy records, missing counters and child runs are excluded.",
        ];
        if let Some(warning) = model_identity_warning(&ambiguous) {
            warnings.push(warning);
        }
        let sessions = ledger
            .sessions
            .into_iter()
            .map(|(id, session_name)| {
                json!({
                    "id":format!("{project}::{id}"),"session_id":id,"name":session_name,
                    "project_id":project,"project_name":name
                })
            })
            .collect::<Vec<_>>();

        let mut model_totals = models
            .into_iter()
            .map(
                |(key, (totals, model, display, provider))| -> Result<Value> {
                    let name = statistics_model_name(&model, &display);
                    let mut totals = serde_json::to_value(totals)?;
                    totals
                        .as_object_mut()
                        .ok_or("Invalid token totals.")?
                        .extend(Map::from_iter([
                            ("model_key".into(), json!(key)),
                            ("model".into(), json!(model)),
                            ("name".into(), json!(name)),
                            ("provider".into(), json!(provider)),
                            ("price".into(), json!(prices.get(&key))),
                        ]));
                    Ok(totals)
                },
            )
            .collect::<Result<Vec<_>>>()?;
        model_totals.sort_by(|a, b| {
            b["total_tokens"]
                .as_i64()
                .cmp(&a["total_tokens"].as_i64())
                .then_with(|| a["model_key"].as_str().cmp(&b["model_key"].as_str()))
        });
        let daily_totals = daily
            .into_iter()
            .map(|(date, totals)| -> Result<Value> {
                let mut totals = serde_json::to_value(totals)?;
                totals["date"] = json!(date);
                Ok(totals)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((
            "token.statistics",
            json!({"statistics":{
                "filters":filters,"totals":totals,"models":model_totals,"daily":daily_totals,"prices":prices,
                "options":{"projects":[{"id":project,"name":name,"path":root}],"sessions":sessions,"models":options},
                "excluded_historical_calls":0,"timezone":"UTC",
                "warnings":warnings
            }}),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(base: &Path, project: &Path) -> Result<Vec<Row>> {
        let mut rows = Vec::new();
        visit_filtered_ledger(
            base,
            config::workspace_metadata(project),
            &BTreeMap::new(),
            false,
            |row, _| {
                rows.push(row);
                Ok(())
            },
        )?;
        Ok(rows)
    }

    #[test]
    fn statistic_labels_fall_back_only_for_empty_legacy_names() {
        let id = "internal/Model::Beta";
        assert_eq!(statistics_model_name(id, ""), id);
        assert_eq!(
            statistics_model_name(id, "Historical, \"model\""),
            "Historical, \"model\""
        );
        assert_eq!(statistics_model_name(id, " "), " ");
    }

    #[test]
    fn only_explicit_valid_provider_usage_is_counted() {
        assert_eq!(
            chat_counters(
                &json!({"prompt_tokens":8,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":3}})
            ),
            Some(Counters {
                input: 8,
                cached: Some(3),
                reasoning: None,
                output: 2,
                total: 10,
                total_source: TotalSource::Derived,
            })
        );
        assert_eq!(chat_counters(&json!({"prompt_tokens":8,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":9}})).unwrap().cached,None);
        assert!(
            chat_counters(&json!({"prompt_tokens":8,"completion_tokens":2,"total_tokens":1}))
                .is_none()
        );
        assert!(chat_counters(&json!({"prompt_tokens":-1,"completion_tokens":2})).is_none());
        assert!(chat_counters(&json!({"prompt_tokens":8})).is_none());
    }
    #[test]
    fn explicit_zero_and_a_sum_remain_distinguishable() {
        let derived = chat_counters(&json!({"prompt_tokens":0,"completion_tokens":0})).unwrap();
        let reported =
            chat_counters(&json!({"prompt_tokens":0,"completion_tokens":0,"total_tokens":0}))
                .unwrap();
        assert_eq!(
            (derived.total, derived.total_source),
            (0, TotalSource::Derived)
        );
        assert_eq!(
            (reported.total, reported.total_source),
            (0, TotalSource::Reported)
        );
        assert_eq!(TotalSource::stored(None).unwrap(), TotalSource::Unrecorded);
    }

    #[test]
    fn reasoning_is_an_optional_subset_not_additional_usage() {
        for (raw, expected) in [
            (json!(0), Some(0)),
            (json!(2), Some(2)),
            (json!(3), None),
            (json!(-1), None),
            (json!("2"), None),
            (Value::Null, None),
        ] {
            let counters = chat_counters(&json!({
                "prompt_tokens": 8, "completion_tokens": 2,
                "completion_tokens_details": {"reasoning_tokens":raw}
            }))
            .unwrap();
            assert_eq!(counters.reasoning, expected);
            assert_eq!((counters.output, counters.total), (2, 10));
        }
    }

    #[test]
    fn sampling_is_billed_once_per_bound_request_without_consuming_parent_iterations() -> Result<()>
    {
        let root = tempfile::tempdir()?;
        let data = root.path().join("sampling-store");
        let project = config::canonical_project(root.path())?;
        let mut store = SessionStore::open(&data, &project)?;
        let owner = store.create(Some("Owner"), Map::new())?;
        let other = store.create(Some("Other"), Map::new())?;
        let run = "sampling-run";
        store.begin_run(
            &owner.id,
            run,
            &json!({}),
            owner.revision,
            &json!({}),
            &json!({"role":"user","content":"fixture"}),
        )?;
        let mut binding = crate::mcp::client_requests::ClientRequestBinding {
            project: project.clone(),
            session_id: owner.id.clone(),
            run_id: run.to_owned(),
            call_id: "local-tool".into(),
            server_id: "local-server".into(),
            generation: "fixture-gen".into(),
            protocol_version: "fixture".into(),
            parent_request_id: json!("parent"),
            server_request_id: json!(11),
        };
        let model = json!({"model":"bounded-mock","provider":"openai-chat"});
        let parent = json!({"prompt_tokens":7,"completion_tokens":3});
        let sampled = json!({"prompt_tokens":11,"completion_tokens":2,
            "completion_tokens_details":{"reasoning_tokens":1}});
        store.record_chat_usage(&owner.id, run, 0, &model, &parent)?;
        store.record_mcp_sampling_usage(&binding, &model, &Value::Null)?;
        store.record_mcp_sampling_usage(&binding, &model, &sampled)?;
        // Replay with different usage must not overwrite the original.
        store.record_mcp_sampling_usage(&binding, &model, &parent)?;
        binding.server_request_id = json!("11");
        store.record_mcp_sampling_usage(&binding, &model, &sampled)?;
        binding.parent_request_id = json!("other-parent");
        store.record_mcp_sampling_usage(&binding, &model, &sampled)?;
        store.record_chat_usage(&owner.id, run, 1, &model, &parent)?;
        binding.server_request_id = json!(12);
        binding.session_id.clone_from(&other.id);
        store.record_mcp_sampling_usage(&binding, &model, &sampled)?;
        binding.session_id.clone_from(&owner.id);
        store.finish_run(&owner.id, run, "completed", &json!({}))?;
        store.record_mcp_sampling_usage(&binding, &model, &sampled)?;
        drop(store);
        let rows = load(&data, &project)?;
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|row| row.session == owner.id));
        let mut totals = Totals::default();
        for row in &rows {
            assert_eq!(row.counters.reasoning, row.mcp_sampling.then_some(1));
            totals.record(row, None)?;
        }
        assert_eq!(totals.mcp_sampling_calls, Some(3));
        assert_eq!(totals.calls, 5);
        assert_eq!(totals.total_tokens, 59);
        Ok(())
    }

    #[test]
    fn ledger_ignores_duplicated_iterations_and_foreign_or_finished_runs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let data = root.path().join("test-store");
        let project = config::canonical_project(root.path())?;
        let mut store = SessionStore::open(&data, &project)?;
        let owner = store.create(Some("Owner"), Map::new())?;
        let other = store.create(Some("Other"), Map::new())?;
        let run = "usage-run";
        store.begin_run(
            &owner.id,
            run,
            &json!({}),
            owner.revision,
            &json!({}),
            &json!({"role":"user","content":"fixture"}),
        )?;
        let model = json!({"model":"bounded-mock","provider":"openai-chat"});
        let first = json!({"prompt_tokens":7,"completion_tokens":3,"total_tokens":10});
        let second = json!({"prompt_tokens":5,"completion_tokens":5,"total_tokens":10,
            "prompt_tokens_details":{"cached_tokens":2},"completion_tokens_details":{"reasoning_tokens":0}});
        store.record_chat_usage(&owner.id, run, 0, &model, &first)?;
        // A development ledger with no details table is still readable.
        assert_eq!(load(&data, &project)?[0].counters.reasoning, None);
        // A retry cannot add detail to the first record after the fact.
        store.record_chat_usage(&owner.id, run, 0, &model, &second)?;
        store.record_chat_usage(&other.id, run, 1, &model, &second)?;
        store.record_chat_usage(&owner.id, run, 1, &model, &second)?;
        store.finish_run(&owner.id, run, "completed", &json!({}))?;
        store.record_chat_usage(&owner.id, run, 2, &model, &first)?;
        drop(store);
        let rows = load(&data, &project)?;
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.session == owner.id));
        assert_eq!(rows[0].counters.reasoning, None);
        assert_eq!(rows[1].counters.reasoning, Some(0));
        let mut totals = Totals::default();
        for row in &rows {
            totals.record(row, None)?;
        }
        assert_eq!(totals.calls, 2);
        assert_eq!(totals.total_tokens, 20);
        assert_eq!(totals.cached_input_tokens, 2);
        assert_eq!(totals.uncached_input_tokens, 10);
        assert_eq!(totals.unknown_cache_calls, 1);
        Ok(())
    }

    #[test]
    fn usage_rejects_reassigned_conversations_and_mismatched_run_owners() -> Result<()> {
        let root = tempfile::tempdir()?;
        let project = config::canonical_project(root.path())?;
        let data = project.join("test-store");
        let mut store = SessionStore::open(&data, &project)?;
        let owner = store.create(Some("Owner"), Map::new())?;
        let other = store.create(Some("Other"), Map::new())?;
        let run = "owner-test";
        store.begin_run(
            &owner.id,
            run,
            &json!({}),
            owner.revision,
            &json!({}),
            &json!({"role":"user","content":"fixture"}),
        )?;
        let model = json!({"model":"fixture","provider":"openai-chat"});
        let usage = json!({"prompt_tokens":7,"completion_tokens":3});
        store.record_chat_usage(&owner.id, run, 0, &model, &usage)?;
        store.db.execute(
            "UPDATE conversations SET metadata=? WHERE id=?",
            params![json!({"assistant_id":"aio"}).to_string(), owner.id],
        )?;
        assert!(
            store
                .record_chat_usage(&owner.id, run, 1, &model, &usage)
                .is_err()
        );
        assert!(load(&data, &project).is_err());
        store.db.execute(
            "UPDATE conversations SET metadata='{}' WHERE id=?",
            [&owner.id],
        )?;
        assert_eq!(load(&data, &project)?.len(), 1);
        store.db.execute(
            "UPDATE native_chat_usage SET session_id=? WHERE run_id=?",
            params![other.id, run],
        )?;
        assert!(load(&data, &project).is_err());
        Ok(())
    }

    #[test]
    fn aggregate_overflow_cannot_wrap_tokens_or_serialize_null_costs() -> Result<()> {
        let row = Row {
            timestamp: "2026-01-01T00:00:00.000Z".into(),
            session: "s".into(),
            session_name: "fixture".into(),
            model: "m".into(),
            display: "m".into(),
            provider: "openai-chat".into(),
            cache_creation: None,
            mcp_sampling: false,
            counters: chat_counters(&json!({"prompt_tokens":1,"completion_tokens":1})).unwrap(),
        };
        let mut counts = Totals {
            total_tokens: i64::MAX - 1,
            ..Totals::default()
        };
        assert!(counts.record(&row, None).is_err());
        let mut costs = Totals::default();
        costs.record(&row, Some(("USD", f64::MAX)))?;
        assert!(costs.record(&row, Some(("USD", f64::MAX))).is_err());
        Ok(())
    }

    #[test]
    fn csv_escapes_formula_and_quoted_newline_without_touching_regular_names() {
        assert_eq!(csv_string("=A"), "\"'=A\"");
        assert_eq!(csv_string(" \t@A"), "\"' \t@A\"");
        assert_eq!(csv_string("A\"B\r\nC"), "\"A\"\"B\r\nC\"");
    }

    fn synthetic_csv_row(provider: &str, cached: Option<i64>, source: TotalSource) -> Row {
        Row {
            timestamp: "2026-12-21T00:00:00Z".into(),
            session: "synthetic-session".into(),
            session_name: "Ordinary title".into(),
            model: "synthetic-model".into(),
            display: "Synthetic model".into(),
            provider: provider.into(),
            cache_creation: None,
            mcp_sampling: false,
            counters: Counters {
                input: 12,
                cached,
                reasoning: None,
                output: 3,
                total: 15,
                total_source: source,
            },
        }
    }

    #[test]
    fn csv_row_keeps_the_twenty_two_column_contract_and_known_provider_bytes() {
        let headers: Vec<_> = CSV_HEADER.trim_end().split(',').collect();
        assert_eq!(headers.len(), 22);
        assert_eq!(
            (headers[5], headers[19], headers[20], headers[21]),
            ("provider", "total_source", "currency", "estimated_cost")
        );
        for provider in ["openai-chat", "openai-responses", "anthropic", "gemini"] {
            let row = synthetic_csv_row(provider, Some(0), TotalSource::Reported);
            let encoded = csv_row(
                &row,
                "Synthetic project",
                "synthetic-id",
                Some(("USD", 0.0)),
            );
            let expected = format!(
                "\"2026-12-21T00:00:00Z\",\"Synthetic project\",\"synthetic-id\",\"Ordinary title\",\"synthetic-session\",{provider},\"synthetic-model\",\"Synthetic model\",1,12,12,0,3,,,15,api,api,api,api,USD,0\r\n"
            );
            assert_eq!(encoded, expected);
            assert_eq!(encoded.trim_end().split(',').count(), 22);
        }
    }

    #[test]
    fn csv_row_preserves_unknown_cache_price_and_old_total_provenance() {
        let row = synthetic_csv_row("openai-chat", None, TotalSource::Unrecorded);
        let text = csv_row(&row, "Synthetic project", "synthetic-id", None);
        let cells: Vec<_> = text.trim_end_matches("\r\n").split(',').collect();
        assert_eq!(cells.len(), 22);
        assert_eq!(
            (cells[10], cells[11], cells[13], cells[14]),
            ("12", "", "", "")
        );
        assert_eq!((cells[19], cells[20], cells[21]), ("unknown", "", ""));
        let priced = csv_row(
            &row,
            "Synthetic project",
            "synthetic-id",
            Some(("CNY", 0.000000000001)),
        );
        let cells: Vec<_> = priced.trim_end_matches("\r\n").split(',').collect();
        assert_eq!(cells[20], "CNY");
        assert_eq!(
            cells[21].parse::<f64>().unwrap().to_bits(),
            0.000000000001f64.to_bits()
        );
    }

    #[test]
    fn csv_row_encodes_ordinary_legacy_provider_label_punctuation_as_one_cell() {
        let row = synthetic_csv_row("Legacy, \"West\"", Some(4), TotalSource::Derived);
        let text = csv_row(
            &row,
            "Synthetic project",
            "synthetic-id",
            Some(("CNY", 0.25)),
        );
        let expected = "\"2026-12-21T00:00:00Z\",\"Synthetic project\",\"synthetic-id\",\"Ordinary title\",\"synthetic-session\",\"Legacy, \"\"West\"\"\",\"synthetic-model\",\"Synthetic model\",1,12,8,4,3,,,15,api,api,api,derived,CNY,0.25\r\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn aggregate_rejects_inconsistent_legacy_stored_counters_before_counting() {
        for (input, cached, output, total, reasoning, source, creation) in [
            (-1, None, 3, 3, None, TotalSource::Unrecorded, None),
            (12, Some(-1), 3, 15, None, TotalSource::Unrecorded, None),
            (12, Some(13), 3, 15, None, TotalSource::Unrecorded, None),
            (12, None, -1, 15, None, TotalSource::Unrecorded, None),
            (12, None, 3, -1, None, TotalSource::Unrecorded, None),
            (12, None, 3, 14, None, TotalSource::Unrecorded, None),
            (12, None, 3, 16, None, TotalSource::Derived, None),
            (12, None, 3, 15, Some(-1), TotalSource::Unrecorded, None),
            (12, None, 3, 15, Some(4), TotalSource::Reported, None),
            (12, None, 3, 15, None, TotalSource::Unrecorded, Some(-1)),
            (12, None, 3, 15, None, TotalSource::Unrecorded, Some(13)),
        ] {
            let mut row = synthetic_csv_row("anthropic", cached, source);
            row.counters.input = input;
            row.counters.output = output;
            row.counters.total = total;
            row.counters.reasoning = reasoning;
            row.cache_creation = creation;
            let mut totals = Totals::default();
            assert!(
                totals.record(&row, Some(("USD", 1.0))).is_err(),
                "{row_counter:?}",
                row_counter = row.counters
            );
            assert_eq!(
                (totals.calls, totals.input_tokens, totals.total_tokens),
                (0, 0, 0)
            );
            assert!(totals.costs.is_empty());
        }
    }

    #[test]
    fn anthropic_cached_reads_and_creation_share_one_input_budget() {
        for (input, read, creation, valid) in [
            (12, Some(8), Some(5), false),
            (12, Some(8), Some(4), true),
            (12, None, Some(12), true),
            (12, Some(12), None, true),
            (0, Some(0), Some(0), true),
            (i64::MAX, Some(i64::MAX), Some(1), false),
            (i64::MAX, Some(1), Some(i64::MAX - 1), true),
        ] {
            let mut row = synthetic_csv_row("anthropic", read, TotalSource::Unrecorded);
            row.counters.input = input;
            row.counters.output = 0;
            row.counters.total = input;
            row.cache_creation = creation;
            assert_eq!(
                row.validate_report_counters().is_ok(),
                valid,
                "input={input}, read={read:?}, creation={creation:?}"
            );
        }
        // Other transports do not promise the same meaning for extension fields.
        let mut extension = synthetic_csv_row("openai-responses", Some(8), TotalSource::Reported);
        extension.cache_creation = Some(100);
        assert!(extension.validate_report_counters().is_ok());
    }

    #[test]
    fn aggregate_rejects_overflowing_component_sum_without_mutating_totals() {
        let mut row = synthetic_csv_row("openai-chat", None, TotalSource::Unrecorded);
        row.counters.input = i64::MAX;
        row.counters.output = 1;
        row.counters.total = i64::MAX;
        let mut totals = Totals::default();
        assert!(totals.record(&row, None).is_err());
        assert_eq!(
            (totals.calls, totals.input_tokens, totals.total_tokens),
            (0, 0, 0)
        );
    }

    #[test]
    fn aggregate_retains_valid_legacy_missing_fields_zero_and_larger_reported_total() -> Result<()>
    {
        let mut legacy = synthetic_csv_row("openai-chat", None, TotalSource::Unrecorded);
        legacy.counters.total = 17;
        let mut totals = Totals::default();
        totals.record(&legacy, None)?;
        assert_eq!(
            (
                totals.calls,
                totals.input_tokens,
                totals.uncached_input_tokens,
                totals.cached_input_tokens,
                totals.unknown_cache_calls,
                totals.total_tokens,
                totals.unpriced_calls
            ),
            (1, 12, 12, 0, 1, 17, 1)
        );
        assert_eq!(totals.total_sources.get("unknown"), Some(&1));
        let mut zero = synthetic_csv_row("openai-chat", Some(0), TotalSource::Reported);
        zero.counters.input = 0;
        zero.counters.output = 0;
        zero.counters.total = 0;
        zero.counters.reasoning = Some(0);
        zero.cache_creation = Some(0);
        totals.record(&zero, Some(("USD", 0.0)))?;
        assert_eq!(totals.calls, 2);
        assert_eq!(totals.costs.get("USD"), Some(&0.0));
        let mut extra = synthetic_csv_row("openai-responses", Some(2), TotalSource::Reported);
        extra.counters.total = 22;
        extra.counters.reasoning = Some(3);
        totals.record(&extra, Some(("CNY", 0.25)))?;
        assert_eq!(
            (
                totals.calls,
                totals.input_tokens,
                totals.uncached_input_tokens,
                totals.cached_input_tokens,
                totals.total_tokens
            ),
            (3, 24, 22, 2, 39)
        );
        assert_eq!(totals.costs.get("CNY"), Some(&0.25));
        Ok(())
    }

    #[test]
    fn aggregate_validation_preserves_all_current_transport_counter_contracts() -> Result<()> {
        let fixtures = [
            (
                "openai-chat",
                json!({"prompt_tokens":12,"completion_tokens":3,"total_tokens":17,"completion_tokens_details":{"reasoning_tokens":2}}),
            ),
            (
                "openai-responses",
                json!({"input_tokens":12,"output_tokens":3,"total_tokens":17,"input_tokens_details":{"cached_tokens":0},"output_tokens_details":{"reasoning_tokens":3}}),
            ),
            (
                "anthropic",
                json!({"input_tokens":4,"cache_creation_input_tokens":5,"cache_read_input_tokens":3,"output_tokens":3}),
            ),
            (
                "anthropic",
                json!({"input_tokens":MAX_FIELD,"cache_creation_input_tokens":MAX_FIELD,"cache_read_input_tokens":MAX_FIELD,"output_tokens":MAX_FIELD}),
            ),
            (
                "gemini",
                json!({"promptTokenCount":10,"toolUsePromptTokenCount":2,"candidatesTokenCount":1,"thoughtsTokenCount":2,"totalTokenCount":17}),
            ),
            (
                "openai-responses",
                json!({"input_tokens":12,"output_tokens":3,"total_tokens":17,"cache_creation_input_tokens":100}),
            ),
        ];
        for (provider, usage) in fixtures {
            let counters =
                provider_counters(provider, &usage).expect("current parser must accept fixture");
            let mut row = synthetic_csv_row(provider, counters.cached, counters.total_source);
            row.counters = counters;
            row.cache_creation = if provider != "openai-chat" {
                number(&usage["cache_creation_input_tokens"])
            } else {
                None
            };
            let mut totals = Totals::default();
            totals.record(&row, None)?;
            assert_eq!(totals.calls, 1);
            assert_eq!(totals.total_tokens, row.counters.total);
            assert_eq!(totals.cached_input_tokens, row.counters.cached.unwrap_or(0));
            assert_eq!(
                totals.unknown_cache_calls,
                i64::from(row.counters.cached.is_none())
            );
        }
        Ok(())
    }

    fn synthetic_model_catalog() -> LedgerOptions {
        let mut ledger = LedgerOptions::default();
        for (provider, model, name) in [
            ("openai-chat", "group::model", "Chat model"),
            ("openai-responses", "group::model", "Responses model"),
            ("anthropic", "group::model", "Anthropic model"),
            ("gemini", "group::model", "Gemini model"),
            ("Legacy::West", "model", "Legacy West"),
            ("Legacy", "West::model", "Legacy other"),
            ("Legacy::East", "single", "Legacy East"),
        ] {
            ledger
                .models
                .insert((provider.to_owned(), model.to_owned()), name.to_owned());
        }
        ledger
    }

    #[test]
    fn legacy_model_projection_exhibits_real_tuple_collision() {
        let ledger = synthetic_model_catalog();
        let mut projected = BTreeMap::new();
        for ((provider, model), name) in &ledger.models {
            projected.insert(statistics_model_key(provider, model), name);
        }
        assert_eq!(ledger.models.len(), 7);
        assert_eq!(projected.len(), 6);
        assert_eq!(
            statistics_model_key("Legacy::West", "model"),
            statistics_model_key("Legacy", "West::model")
        );
        assert_eq!(
            ledger
                .ambiguous_model_keys()
                .into_iter()
                .collect::<Vec<_>>(),
            vec!["Legacy::West::model"]
        );
    }

    #[test]
    fn unique_model_keys_preserve_standard_transports_and_opaque_model_ids() {
        let mut ledger = synthetic_model_catalog();
        ledger
            .models
            .remove(&("Legacy::West".into(), "model".into()));
        assert!(ledger.ambiguous_model_keys().is_empty());
        for provider in ["openai-chat", "openai-responses", "anthropic", "gemini"] {
            assert_eq!(
                statistics_model_key(provider, "group::model"),
                format!("{provider}::group::model")
            );
        }
        assert_eq!(
            statistics_model_key("Legacy::East", "single"),
            "Legacy::East::single"
        );
        assert_eq!(
            statistics_model_key("Legacy", "West::model"),
            "Legacy::West::model"
        );
        let old_options = ledger.models.iter().map(|((provider, id), display)| {
            json!({"id":format!("{provider}::{id}"),"name":statistics_model_name(id, display),"provider":provider})
        }).collect::<Vec<_>>();
        assert_eq!(
            ledger.model_options(&ledger.ambiguous_model_keys()),
            old_options
        );
    }

    #[test]
    fn ambiguous_model_key_rejects_only_relevant_model_selection_or_usage() {
        let ledger = synthetic_model_catalog();
        let ambiguous = ledger.ambiguous_model_keys();
        assert!(ensure_model_key_unambiguous(&ambiguous, None).is_ok());
        for (provider, model) in [
            ("openai-chat", "group::model"),
            ("Legacy::East", "single"),
            ("Legacy", "untracked"),
        ] {
            assert!(
                ensure_model_key_unambiguous(
                    &ambiguous,
                    Some(&statistics_model_key(provider, model))
                )
                .is_ok()
            );
        }
        for (provider, model) in [("Legacy::West", "model"), ("Legacy", "West::model")] {
            assert!(
                ensure_model_key_unambiguous(
                    &ambiguous,
                    Some(&statistics_model_key(provider, model))
                )
                .is_err()
            );
        }
    }

    #[test]
    fn ambiguous_options_are_omitted_without_remapping_other_keys_or_prices() {
        let mut ledger = synthetic_model_catalog();
        ledger
            .models
            .insert(("gemini".into(), "no-label".into()), String::new());
        let ambiguous = ledger.ambiguous_model_keys();
        let options = ledger.model_options(&ambiguous);
        assert_eq!(options.len(), 6);
        assert!(
            options
                .iter()
                .all(|value| value["id"] != "Legacy::West::model")
        );
        assert!(options.iter().any(|value| *value == json!({"provider":"Legacy::East","id":"Legacy::East::single","name":"Legacy East"})));
        assert!(options.iter().any(|value| *value
            == json!({"provider":"gemini","id":"gemini::no-label","name":"no-label"})));
        assert!(
            model_identity_warning(&ambiguous)
                .unwrap()
                .contains("omitted from model options")
        );
        let distinct: std::collections::BTreeSet<_> = options
            .iter()
            .map(|option| option["id"].as_str().unwrap())
            .collect();
        assert_eq!(distinct.len(), options.len());
        assert_eq!(ledger.models.len(), 8); // Original catalog never rewritten.
        ledger
            .models
            .remove(&("Legacy::West".into(), "model".into()));
        let ambiguous = ledger.ambiguous_model_keys();
        assert!(ambiguous.is_empty());
        assert!(model_identity_warning(&ambiguous).is_none());
        assert_eq!(ledger.model_options(&ambiguous).len(), 7);
        assert!(
            ledger
                .model_options(&ambiguous)
                .iter()
                .any(|value| value["id"] == "Legacy::West::model")
        );
    }

    #[test]
    fn reasoning_aggregate_distinguishes_unreported_and_reported_zero() -> Result<()> {
        let unreported = synthetic_csv_row("openai-chat", None, TotalSource::Unrecorded);
        let mut empty = Totals::default();
        assert_eq!(
            (empty.reasoning_tokens, empty.unknown_reasoning_calls),
            (None, 0)
        );
        empty.record(&unreported, None)?;
        assert_eq!(
            (empty.reasoning_tokens, empty.unknown_reasoning_calls),
            (None, 1)
        );
        assert_eq!(
            (empty.calls, empty.output_tokens, empty.total_tokens),
            (1, 3, 15)
        );
        let mut zero = synthetic_csv_row("openai-chat", Some(0), TotalSource::Reported);
        zero.counters.reasoning = Some(0);
        let mut measured = Totals::default();
        measured.record(&zero, Some(("USD", 0.0)))?;
        assert_eq!(
            (measured.reasoning_tokens, measured.unknown_reasoning_calls),
            (Some(0), 0)
        );
        assert_eq!(
            (
                measured.calls,
                measured.output_tokens,
                measured.total_tokens
            ),
            (1, 3, 15)
        );
        assert_eq!(measured.costs.get("USD"), Some(&0.0));
        measured.record(&unreported, None)?;
        assert_eq!(
            (measured.reasoning_tokens, measured.unknown_reasoning_calls),
            (Some(0), 1)
        );
        Ok(())
    }

    #[test]
    fn reasoning_aggregate_mixed_rows_keeps_scope_model_day_and_pricing_totals_independent()
    -> Result<()> {
        let records = [
            (
                "openai-chat",
                "model-a",
                "2026-12-01",
                "session-a",
                Some(2),
                Some(("USD", 0.25)),
            ),
            (
                "openai-chat",
                "model-a",
                "2026-12-02",
                "session-a",
                None,
                None,
            ),
            (
                "openai-responses",
                "model-b",
                "2026-12-02",
                "session-b",
                Some(0),
                Some(("CNY", 0.0)),
            ),
            (
                "openai-responses",
                "model-b",
                "2026-12-03",
                "session-a",
                Some(3),
                Some(("CNY", 0.5)),
            ),
        ];
        let mut project = Totals::default();
        let mut active = Totals::default();
        let mut models: BTreeMap<String, Totals> = BTreeMap::new();
        let mut days: BTreeMap<&str, Totals> = BTreeMap::new();
        for (provider, model, day, session, reasoning, cost) in records {
            let mut row = synthetic_csv_row(provider, Some(4), TotalSource::Reported);
            row.model = model.into();
            row.counters.reasoning = reasoning;
            row.session = session.into();
            project.record(&row, cost)?;
            if session == "session-a" {
                active.record(&row, cost)?;
            }
            models
                .entry(statistics_model_key(provider, model))
                .or_default()
                .record(&row, cost)?;
            days.entry(day).or_default().record(&row, cost)?;
        }
        assert_eq!(
            (
                project.calls,
                project.input_tokens,
                project.cached_input_tokens,
                project.uncached_input_tokens,
                project.output_tokens,
                project.total_tokens,
                project.api_calls,
                project.unknown_cache_calls,
                project.unpriced_calls
            ),
            (4, 48, 16, 32, 12, 60, 4, 0, 1)
        );
        assert_eq!(
            (project.reasoning_tokens, project.unknown_reasoning_calls),
            (Some(5), 1)
        );
        assert_eq!(project.costs.get("USD"), Some(&0.25));
        assert_eq!(project.costs.get("CNY"), Some(&0.5));
        assert_eq!(project.total_sources.get("api"), Some(&4));
        assert_eq!(
            (
                active.calls,
                active.reasoning_tokens,
                active.unknown_reasoning_calls
            ),
            (3, Some(5), 1)
        );
        let a = &models["openai-chat::model-a"];
        let b = &models["openai-responses::model-b"];
        assert_eq!(
            (a.calls, a.reasoning_tokens, a.unknown_reasoning_calls),
            (2, Some(2), 1)
        );
        assert_eq!(
            (b.calls, b.reasoning_tokens, b.unknown_reasoning_calls),
            (2, Some(3), 0)
        );
        assert_eq!(
            (
                days["2026-12-01"].reasoning_tokens,
                days["2026-12-01"].unknown_reasoning_calls
            ),
            (Some(2), 0)
        );
        assert_eq!(
            (
                days["2026-12-02"].reasoning_tokens,
                days["2026-12-02"].unknown_reasoning_calls
            ),
            (Some(0), 1)
        );
        assert_eq!(
            (
                days["2026-12-03"].reasoning_tokens,
                days["2026-12-03"].unknown_reasoning_calls
            ),
            (Some(3), 0)
        );
        Ok(())
    }

    #[test]
    fn reasoning_aggregate_checked_limits_do_not_wrap_or_change_other_counts() -> Result<()> {
        let mut row = synthetic_csv_row("openai-chat", Some(0), TotalSource::Unrecorded);
        row.counters.input = 0;
        row.counters.output = i64::MAX;
        row.counters.total = i64::MAX;
        row.counters.reasoning = Some(i64::MAX);
        let mut full = Totals::default();
        full.record(&row, None)?;
        assert_eq!(
            (
                full.calls,
                full.output_tokens,
                full.total_tokens,
                full.reasoning_tokens,
                full.unknown_reasoning_calls
            ),
            (1, i64::MAX, i64::MAX, Some(i64::MAX), 0)
        );
        row.counters.output = 1;
        row.counters.total = 1;
        row.counters.reasoning = Some(1);
        assert!(full.record(&row, None).is_err());
        assert_eq!(
            (
                full.calls,
                full.output_tokens,
                full.total_tokens,
                full.reasoning_tokens,
                full.unknown_reasoning_calls
            ),
            (1, i64::MAX, i64::MAX, Some(i64::MAX), 0)
        );
        let mut coverage = Totals {
            calls: i64::MAX,
            api_calls: i64::MAX,
            unknown_reasoning_calls: i64::MAX,
            ..Totals::default()
        };
        row.counters.output = 0;
        row.counters.total = 0;
        row.counters.reasoning = None;
        assert!(coverage.record(&row, None).is_err());
        assert_eq!(
            (
                coverage.calls,
                coverage.api_calls,
                coverage.unknown_reasoning_calls
            ),
            (i64::MAX, i64::MAX, i64::MAX)
        );
        assert_eq!(coverage.reasoning_tokens, None);
        Ok(())
    }
    #[test]
    fn anthropic_cache_creation_distinguishes_absence_zero_and_other_protocols() -> Result<()> {
        let mut a = synthetic_csv_row("anthropic", Some(4), TotalSource::Reported);
        let mut extension = synthetic_csv_row("openai-responses", Some(4), TotalSource::Reported);
        extension.cache_creation = Some(100);
        let mut report = Totals::default();
        report.record(&extension, None)?;
        assert_eq!(
            (
                report.anthropic_calls,
                report.anthropic_cache_creation_tokens,
                report.unknown_anthropic_cache_creation_calls
            ),
            (0, None, 0)
        );
        report.record(&a, None)?;
        assert_eq!(
            (
                report.anthropic_calls,
                report.anthropic_cache_creation_tokens,
                report.unknown_anthropic_cache_creation_calls
            ),
            (1, None, 1)
        );
        a.cache_creation = Some(0);
        report.record(&a, Some(("USD", 0.0)))?;
        assert_eq!(
            (
                report.anthropic_calls,
                report.anthropic_cache_creation_tokens,
                report.unknown_anthropic_cache_creation_calls
            ),
            (2, Some(0), 1)
        );
        assert_eq!(
            (
                report.calls,
                report.input_tokens,
                report.cached_input_tokens,
                report.uncached_input_tokens,
                report.output_tokens,
                report.total_tokens
            ),
            (3, 36, 12, 24, 9, 45)
        );
        assert_eq!(report.costs.get("USD"), Some(&0.0));
        assert_eq!(report.unpriced_calls, 2);
        Ok(())
    }

    #[test]
    fn anthropic_cache_creation_counts_known_rows_in_existing_model_day_and_session_groups()
    -> Result<()> {
        let records = [
            ("anthropic", "a", "2026-12-01", "s1", Some(5)),
            ("anthropic", "a", "2026-12-02", "s1", None),
            ("openai-responses", "b", "2026-12-01", "s1", Some(100)),
            ("anthropic", "c", "2026-12-02", "s2", Some(3)),
            ("gemini", "d", "2026-12-02", "s2", None),
        ];
        let mut all = Totals::default();
        let mut session = Totals::default();
        let mut models: BTreeMap<String, Totals> = BTreeMap::new();
        let mut days: BTreeMap<&str, Totals> = BTreeMap::new();
        for (provider, model, day, session_id, creation) in records {
            let mut row = synthetic_csv_row(provider, Some(4), TotalSource::Reported);
            row.cache_creation = creation;
            all.record(&row, Some(("USD", 0.25)))?;
            if session_id == "s1" {
                session.record(&row, Some(("USD", 0.25)))?;
            }
            models
                .entry(statistics_model_key(provider, model))
                .or_default()
                .record(&row, None)?;
            days.entry(day).or_default().record(&row, None)?;
        }
        let detail = |t: &Totals| {
            (
                t.anthropic_calls,
                t.anthropic_cache_creation_tokens,
                t.unknown_anthropic_cache_creation_calls,
            )
        };
        assert_eq!(detail(&all), (3, Some(8), 1));
        assert_eq!(detail(&session), (2, Some(5), 1));
        assert_eq!(detail(&models["anthropic::a"]), (2, Some(5), 1));
        assert_eq!(detail(&models["anthropic::c"]), (1, Some(3), 0));
        assert_eq!(detail(&models["openai-responses::b"]), (0, None, 0));
        assert_eq!(detail(&days["2026-12-01"]), (1, Some(5), 0));
        assert_eq!(detail(&days["2026-12-02"]), (2, Some(3), 1));
        assert_eq!(
            (
                all.calls,
                all.input_tokens,
                all.cached_input_tokens,
                all.uncached_input_tokens,
                all.output_tokens,
                all.total_tokens
            ),
            (5, 60, 20, 40, 15, 75)
        );
        assert_eq!(all.costs.get("USD"), Some(&1.25));
        Ok(())
    }

    #[test]
    fn anthropic_cache_creation_overflow_is_rejected_before_other_totals_are_changed() -> Result<()>
    {
        let mut row = synthetic_csv_row("anthropic", Some(4), TotalSource::Reported);
        row.cache_creation = Some(1);
        let mut count = Totals {
            anthropic_cache_creation_tokens: Some(i64::MAX),
            ..Totals::default()
        };
        assert!(count.record(&row, Some(("USD", 1.0))).is_err());
        assert_eq!(
            (count.calls, count.input_tokens, count.anthropic_calls),
            (0, 0, 0)
        );
        assert!(count.costs.is_empty());
        assert_eq!(count.anthropic_cache_creation_tokens, Some(i64::MAX));
        let mut coverage = Totals {
            anthropic_calls: i64::MAX,
            unknown_anthropic_cache_creation_calls: i64::MAX,
            ..Totals::default()
        };
        row.cache_creation = None;
        assert!(coverage.record(&row, None).is_err());
        assert_eq!((coverage.calls, coverage.unpriced_calls), (0, 0));
        assert_eq!(coverage.unknown_anthropic_cache_creation_calls, i64::MAX);
        Ok(())
    }
    #[test]
    fn selected_usage_requires_a_real_canonical_report_day_before_statistics_or_csv() {
        for timestamp in [
            "2026-02-30T12:00:00.000Z",
            "2026-13-01T12:00:00Z",
            "2026-00-10T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2026-01-00T00:00:00Z",
            "2026-1-01T00:00:00Z",
            "2026/12/01T00:00:00Z",
            "not-a-dateT00:00:00Z",
            "2026-06-0十T00:00:00Z",
            "short",
        ] {
            assert!(
                report_day(timestamp).is_err(),
                "invalid date accepted: {timestamp}"
            );
        }
    }

    #[test]
    fn report_day_preserves_real_proleptic_gregorian_dates_and_existing_timestamp_shapes()
    -> Result<()> {
        for (timestamp, expected) in [
            ("2026-12-01T00:00:00.000Z", "2026-12-01"),
            ("2026-12-01T23:59:59.999Z", "2026-12-01"),
            ("2026-12-01T00:00:00Z", "2026-12-01"),
            ("2026-12-01T00:00:00+00:00", "2026-12-01"),
            ("2024-02-29T00:00:00Z", "2024-02-29"),
            ("2000-02-29T00:00:00Z", "2000-02-29"),
            ("0000-02-29T00:00:00Z", "0000-02-29"),
            ("9999-12-31T23:59:59Z", "9999-12-31"),
            ("2026-12-01", "2026-12-01"),
        ] {
            assert_eq!(report_day(timestamp)?, expected);
        }
        Ok(())
    }
}
