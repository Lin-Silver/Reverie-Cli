//! Formatting for explicit current-project and active-conversation TUI statistics.
use serde_json::Value;
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum StatisticsScope {
    Project,
    Conversation(String),
}

impl StatisticsScope {
    pub(super) fn filters(&self) -> Value {
        match self {
            Self::Project => serde_json::json!({}),
            Self::Conversation(session) => serde_json::json!({"session": session}),
        }
    }
}

pub(super) fn command_scope(
    args: &[String],
    active_session: &str,
) -> Result<StatisticsScope, &'static str> {
    match args {
        [] => Ok(StatisticsScope::Project),
        [argument] if argument == "session" => {
            // Never accept an arbitrary ID or a compound filter from arguments.
            // The native filter trims values and accepts compound IDs, so fail
            // rather than changing the identity of an unusual active session.
            if active_session.is_empty()
                || active_session.trim() != active_session
                || active_session.len() > 640
                || active_session.contains("::")
                || active_session.chars().any(char::is_control)
            {
                return Err(
                    "Select a conversation with a valid active ID before /statistics session.",
                );
            }
            Ok(StatisticsScope::Conversation(active_session.to_owned()))
        }
        _ => Err("Use /statistics or /statistics session (current conversation only)."),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct DateRange {
    start: Option<String>,
    end: Option<String>,
}

impl DateRange {
    fn parse(args: &[String]) -> Result<Self, &'static str> {
        let date = |date: &String| {
            valid_utc_date(date)
                .then(|| date.clone())
                .ok_or("Dates must use a valid YYYY-MM-DD (UTC).")
        };
        let range = match args {
            [] => Self::default(),
            [from, start] if from == "from" => Self {
                start: Some(date(start)?),
                end: None,
            },
            [to, end] if to == "to" => Self {
                start: None,
                end: Some(date(end)?),
            },
            [from, start, to, end] if from == "from" && to == "to" => Self {
                start: Some(date(start)?),
                end: Some(date(end)?),
            },
            _ => return Err("Use optional date bounds: [from YYYY-MM-DD] [to YYYY-MM-DD]."),
        };
        // Canonical fixed-width dates compare lexically in chronological order.
        if range
            .start
            .as_ref()
            .zip(range.end.as_ref())
            .is_some_and(|(start, end)| start > end)
        {
            return Err("Start date must be on or before end date (UTC).");
        }
        Ok(range)
    }

    fn filters(&self, scope: &StatisticsScope) -> Value {
        let mut filters = scope.filters();
        if let Some(start) = &self.start {
            filters["start"] = serde_json::json!(start);
        }
        if let Some(end) = &self.end {
            filters["end"] = serde_json::json!(end);
        }
        filters
    }

    fn label(&self) -> String {
        match (&self.start, &self.end) {
            (None, None) => "all dates UTC".into(),
            (Some(start), None) => format!("UTC dates from {start}, inclusive"),
            (None, Some(end)) => format!("UTC dates through {end}, inclusive"),
            (Some(start), Some(end)) => format!("UTC dates {start} to {end}, inclusive"),
        }
    }
}

// Match the native Gregorian calendar contract for a canonical four-digit
// year/month/day without adding a CLI dependency or sending invalid dates.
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

const STATISTICS_PAGE_SIZE: usize = 20;
// The existing native statistics report admits at most 20,000 model rows and 20,000 distinct days.
const MAX_STATISTICS_PAGE: usize = 1_000;

#[derive(Debug, PartialEq, Eq)]
enum StatisticsView {
    Summary,
    Models(usize),
    Daily(usize),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct StatisticsCommand {
    scope: StatisticsScope,
    view: StatisticsView,
    dates: DateRange,
}

impl StatisticsCommand {
    pub(super) fn filters(&self) -> Value {
        self.dates.filters(&self.scope)
    }

    pub(super) fn format(&self, report: &Value, project: &Path) -> Result<String, &'static str> {
        match self.view {
            StatisticsView::Summary => {
                format_summary_for_scope(report, project, &self.scope, &self.dates)
            }
            StatisticsView::Models(page) => {
                format_model_breakdown(report, project, &self.scope, &self.dates, page)
            }
            StatisticsView::Daily(page) => {
                format_daily_breakdown(report, project, &self.scope, &self.dates, page)
            }
        }
    }
}

pub(super) fn parse_command(
    args: &[String],
    active_session: &str,
) -> Result<StatisticsCommand, &'static str> {
    let (scope, rest) = if args.first().is_some_and(|arg| arg == "session") {
        (command_scope(&args[..1], active_session)?, &args[1..])
    } else {
        (command_scope(&[], active_session)?, args)
    };
    let usage = "Use /statistics [session] [models|daily [page]] [from YYYY-MM-DD] [to YYYY-MM-DD]; session means the current conversation only.";
    let date_start = rest
        .iter()
        .position(|part| matches!(part.as_str(), "from" | "to"))
        .unwrap_or(rest.len());
    let (view_args, date_args) = rest.split_at(date_start);
    let dates = DateRange::parse(date_args)?;
    let view = match view_args {
        [] => StatisticsView::Summary,
        [models] if models == "models" => StatisticsView::Models(1),
        [daily] if daily == "daily" => StatisticsView::Daily(1),
        [view, page] if matches!(view.as_str(), "models" | "daily") => {
            let page = (!page.is_empty() && page.bytes().all(|c| c.is_ascii_digit()))
                .then(|| page.parse::<usize>().ok())
                .flatten()
                .filter(|page| (1..=MAX_STATISTICS_PAGE).contains(page))
                .ok_or(if view == "models" {
                    "Model page must be an integer from 1 to 1000."
                } else {
                    "Daily page must be an integer from 1 to 1000."
                })?;
            if view == "models" {
                StatisticsView::Models(page)
            } else {
                StatisticsView::Daily(page)
            }
        }
        _ => return Err(usage),
    };
    Ok(StatisticsCommand { scope, view, dates })
}

fn count_text(value: Option<u64>) -> String {
    value.map_or_else(|| "unknown".into(), |value| value.to_string())
}

fn request_subset(total: &Value, field: &str) -> Option<u64> {
    let calls = total["calls"].as_u64()?;
    total[field].as_u64().filter(|value| *value <= calls)
}

fn cached_input(total: &Value) -> String {
    if total["calls"].as_u64() == Some(0) {
        return "no requests".into();
    }
    let Some(cached) = total["cached_input_tokens"].as_u64() else {
        return "unknown".into();
    };
    if total["input_tokens"]
        .as_u64()
        .is_some_and(|input| cached > input)
    {
        return "unknown (inconsistent cache figures)".into();
    }
    match request_subset(total, "unknown_cache_calls") {
        Some(0) => cached.to_string(),
        Some(missing) if total["calls"].as_u64() == Some(missing) => {
            if cached == 0 {
                "unknown (no reported cache usage)".into()
            } else {
                "unknown (inconsistent cache figures)".into()
            }
        }
        Some(_) => format!("{cached} reported subtotal"),
        None if cached > 0 => format!("{cached} reported subtotal (coverage unknown)"),
        None => "unknown (coverage unknown)".into(),
    }
}

// The native report allocates all input with missing cache telemetry to ordinary
// input for its estimate, without claiming that those tokens were cache misses.
fn ordinary_input(total: &Value) -> String {
    let (Some(calls), Some(input), Some(cached), Some(ordinary)) = (
        total["calls"].as_u64(),
        total["input_tokens"].as_u64(),
        total["cached_input_tokens"].as_u64(),
        total["uncached_input_tokens"].as_u64(),
    ) else {
        return "unknown".into();
    };
    if cached.checked_add(ordinary) != Some(input) {
        return "unknown (inconsistent input figures)".into();
    }
    let missing = request_subset(total, "unknown_cache_calls");
    if calls == 0 {
        return if input == 0 && missing == Some(0) {
            "no requests".into()
        } else {
            "unknown (inconsistent or unconfirmed input coverage)".into()
        };
    }
    match missing {
        Some(0) => ordinary.to_string(),
        Some(missing) if missing == calls && cached != 0 => {
            "unknown (inconsistent cache figures)".into()
        }
        Some(_) => format!("{ordinary} (includes input with unreported cache usage)"),
        None => format!("{ordinary} (cache coverage unknown; may include unreported cache input)"),
    }
}
fn reasoning_display(total: &Value) -> (String, String) {
    let unavailable = || ("unknown".into(), "unknown".into());
    let (Some(calls), Some(output)) = (total["calls"].as_u64(), total["output_tokens"].as_u64())
    else {
        return unavailable();
    };
    let raw = &total["reasoning_tokens"];
    let amount = raw.as_u64().filter(|value| *value <= output);
    let missing = request_subset(total, "unknown_reasoning_calls");
    if calls == 0 {
        let has_metadata = total.get("reasoning_tokens").is_some()
            || total.get("unknown_reasoning_calls").is_some();
        return if output == 0
            && (raw.is_null() || amount == Some(0))
            && (!has_metadata || missing == Some(0))
        {
            ("no requests".into(), count_text(missing))
        } else {
            unavailable()
        };
    }
    if missing == Some(calls) {
        // Current native reports omit the known subtotal if no reasoning was reported.
        return if raw.is_null() {
            ("unknown".into(), calls.to_string())
        } else {
            unavailable()
        };
    }
    let Some(amount) = amount else {
        return unavailable();
    };
    let tokens = match missing {
        Some(0) => amount.to_string(),
        Some(_) => format!("{amount} (known subtotal)"),
        None => format!("{amount} (known subtotal; coverage unknown)"),
    };
    (tokens, count_text(missing))
}

fn append_reasoning_usage(lines: &mut Vec<String>, total: &Value, indent: &str) {
    let (tokens, missing) = reasoning_display(total);
    lines.push(format!(
        "{indent}Reasoning tokens (included in output): {tokens}"
    ));
    lines.push(format!(
        "{indent}Requests with unreported reasoning usage: {missing}"
    ));
}
fn anthropic_cache_creation_display(total: &Value) -> Option<(String, String)> {
    if total["provider"]
        .as_str()
        .is_some_and(|provider| provider != "anthropic")
        || ![
            "anthropic_calls",
            "anthropic_cache_creation_tokens",
            "unknown_anthropic_cache_creation_calls",
        ]
        .iter()
        .any(|key| total.get(*key).is_some())
    {
        return None;
    }
    let unavailable = || Some(("unknown".into(), "unknown".into()));
    let (Some(calls), Some(input)) = (
        request_subset(total, "anthropic_calls"),
        total["input_tokens"].as_u64(),
    ) else {
        return unavailable();
    };
    let raw = &total["anthropic_cache_creation_tokens"];
    let missing = total["unknown_anthropic_cache_creation_calls"]
        .as_u64()
        .filter(|missing| *missing <= calls);
    if calls == 0 {
        return if raw.is_null() && missing == Some(0) {
            None
        } else {
            unavailable()
        };
    }
    let Some(missing) = missing else {
        return unavailable();
    };
    let coverage = format!("{missing} / {calls}");
    if missing == calls {
        return if raw.is_null() {
            Some(("unknown".into(), coverage))
        } else {
            unavailable()
        };
    }
    let Some(amount) = raw.as_u64().filter(|amount| *amount <= input) else {
        return unavailable();
    };
    let tokens = if missing == 0 {
        amount.to_string()
    } else {
        format!("{amount} (known subtotal)")
    };
    Some((tokens, coverage))
}

fn append_anthropic_cache_creation(lines: &mut Vec<String>, total: &Value, indent: &str) {
    if let Some((tokens, coverage)) = anthropic_cache_creation_display(total) {
        lines.push(format!(
            "{indent}Anthropic cache creation tokens (included in input): {tokens}"
        ));
        lines.push(format!(
            "{indent}Unreported cache creation / Anthropic requests: {coverage}"
        ));
    }
}
fn cost_text(costs: &Value) -> String {
    let Some(entries) = costs.as_object() else {
        return "unknown".into();
    };
    let mut parts = Vec::new();
    for currency in ["USD", "CNY"] {
        if let Some(value) = entries.get(currency) {
            let amount = value
                .as_f64()
                .filter(|amount| amount.is_finite() && *amount >= 0.0)
                .map_or_else(
                    || "unknown".into(),
                    |amount| {
                        // Do not round a positive sub-unit estimate to a known zero.
                        if amount > 0.0 && !(0.000001..1.0e12).contains(&amount) {
                            format!("{amount:e}")
                        } else {
                            amount.to_string()
                        }
                    },
                );
            parts.push(format!("{currency}: {amount}"));
        }
    }
    if entries
        .keys()
        .any(|currency| !matches!(currency.as_str(), "USD" | "CNY"))
    {
        parts.push("other currency: unknown".into());
    }
    if parts.is_empty() {
        "no estimates recorded".into()
    } else {
        parts.join(" · ")
    }
}

fn total_sources(total: &Value) -> Option<[u64; 3]> {
    let calls = total["calls"].as_u64().filter(|calls| *calls > 0)?;
    let map = total["total_sources"].as_object()?;
    if map
        .keys()
        .any(|name| !matches!(name.as_str(), "api" | "derived" | "unknown"))
    {
        return None;
    }
    // The native source map is sparse: only a reconciled sum proves omitted buckets are zero.
    let source = |name: &str| map.get(name).map_or(Some(0), Value::as_u64);
    let api = source("api")?;
    let derived = source("derived")?;
    let unknown = source("unknown")?;
    (api.checked_add(derived)?.checked_add(unknown)? == calls).then_some([api, derived, unknown])
}

fn single_line(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                '�'
            } else {
                c
            }
        })
        .collect()
}

fn model_label(row: &Value) -> String {
    let model = row["model"]
        .as_str()
        .filter(|name| !name.is_empty())
        .map(single_line);
    let name = row["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .map(single_line);
    let provider = row["provider"]
        .as_str()
        .filter(|name| !name.is_empty())
        .map(single_line);
    match (name, model, provider) {
        (Some(name), Some(model), Some(provider)) if name != model => {
            format!("{name} ({provider} · {model})")
        }
        (name, model, Some(provider)) => format!(
            "{} ({provider})",
            model.or(name).unwrap_or_else(|| "unknown model".into())
        ),
        (name, model, None) => model.or(name).unwrap_or_else(|| "unknown model".into()),
    }
}

fn top_model_line<T>(
    models: &[T],
    report_calls: Option<u64>,
    report_tokens: Option<u64>,
    total_tokens: impl Fn(&T) -> Option<u64>,
    label_for: impl Fn(&T) -> String,
    calls: impl Fn(&T) -> Option<u64>,
) -> Option<String> {
    let mut leader: Option<(&T, u64, usize)> = None;
    let mut incomplete = false;
    let mut model_calls = Some(0u64);
    let mut model_tokens = Some(0u64);
    for row in models {
        model_calls = model_calls.and_then(|sum| sum.checked_add(calls(row).filter(|n| *n > 0)?));
        let Some(tokens) = total_tokens(row) else {
            incomplete = true;
            continue;
        };
        model_tokens = model_tokens.and_then(|sum| sum.checked_add(tokens));
        match &mut leader {
            Some((_, largest, ties)) if *largest == tokens => *ties += 1,
            Some((_, largest, _)) if *largest > tokens => {}
            _ => leader = Some((row, tokens, 1)),
        }
    }
    let Some((top, tokens, ties)) = leader else {
        return match (models.is_empty(), report_calls, report_tokens) {
            (true, Some(0), Some(0)) => None,
            (true, _, _) => Some("Top model: unknown (no model rows returned)".into()),
            (false, _, _) => Some("Top model: unknown".into()),
        };
    };
    // Every native usage record contributes once to both the report and a model.
    // A partial or inconsistent receipt supports comparison, not a scope-wide winner.
    let rows_reconciled = report_calls.is_some()
        && report_calls == model_calls
        && (incomplete || (report_tokens.is_some() && report_tokens == model_tokens));
    if ties > 1 {
        let label = if !rows_reconciled {
            "Highest reported total is tied (returned model rows only)"
        } else if incomplete {
            "Top model tie among reported totals"
        } else {
            "Top model tie"
        };
        return Some(format!("{label}: {ties} models · {tokens} tokens each"));
    }
    let label = if !rows_reconciled {
        "Highest reported total (returned model rows only)"
    } else if incomplete {
        "Top model among reported totals"
    } else {
        "Top model"
    };
    Some(format!(
        "{label}: {} · {tokens} tokens · {} requests",
        label_for(top),
        count_text(calls(top))
    ))
}

struct CheckedReport<'a> {
    heading: String,
    totals: &'a Value,
    models: &'a [Value],
    warnings: &'a [Value],
}

fn checked_report<'a>(
    report: &'a Value,
    project: &Path,
    scope: &StatisticsScope,
    dates: &DateRange,
) -> Result<CheckedReport<'a>, &'static str> {
    let projects = report["options"]["projects"]
        .as_array()
        .ok_or("Statistics response is missing the project scope.")?;
    let [owner] = projects.as_slice() else {
        return Err("Statistics response must contain only the current project.");
    };
    if owner["path"].as_str().map(Path::new) != Some(project) {
        return Err("Statistics response belongs to a different project.");
    }
    if report["timezone"].as_str() != Some("UTC") || report["filters"] != dates.filters(scope) {
        return Err("Statistics response has an unexpected date or filter scope.");
    }
    let totals = &report["totals"];
    if !totals.is_object() {
        return Err("Statistics response is missing totals.");
    }
    let models = report["models"]
        .as_array()
        .ok_or("Statistics response is missing model totals.")?;
    let warnings = report["warnings"]
        .as_array()
        .filter(|warnings| warnings.iter().all(Value::is_string))
        .ok_or("Statistics response is missing valid coverage warnings.")?;
    let project_name = owner["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .map(single_line)
        .unwrap_or_else(|| "current project".into());
    let date_label = dates.label();
    let scope_heading = match scope {
        StatisticsScope::Project => {
            format!("Token statistics — {project_name} (current project only; {date_label})")
        }
        StatisticsScope::Conversation(session) => {
            // The native options list can legitimately omit a conversation
            // with no ledger entries. The echoed exact filter is authoritative;
            // only use a display name when the row matches both identities.
            let project_id = owner["id"].as_str();
            let name = report["options"]["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| {
                    project_id.is_some()
                        && row["project_id"].as_str() == project_id
                        && row["session_id"].as_str() == Some(session.as_str())
                })
                .and_then(|row| row["name"].as_str())
                .filter(|name| !name.is_empty())
                .map(single_line);
            let id = single_line(session);
            let conversation = name
                .filter(|name| name != &id)
                .map_or_else(|| id.clone(), |name| format!("{name} ({id})"));
            format!(
                "Token statistics — {project_name} (current conversation only; {date_label})\nConversation: {conversation}"
            )
        }
    };
    Ok(CheckedReport {
        heading: scope_heading,
        totals,
        models,
        warnings,
    })
}

#[cfg(test)]
fn format_statistics_for_scope(
    report: &Value,
    project: &Path,
    scope: &StatisticsScope,
) -> Result<String, &'static str> {
    format_summary_for_scope(report, project, scope, &DateRange::default())
}

fn format_summary_for_scope(
    report: &Value,
    project: &Path,
    scope: &StatisticsScope,
    dates: &DateRange,
) -> Result<String, &'static str> {
    let CheckedReport {
        heading,
        totals,
        models,
        warnings,
    } = checked_report(report, project, scope, dates)?;
    let mut lines = vec![
        heading,
        "Recorded provider usage only; estimated costs exclude unpriced requests.".into(),
        format!("Requests: {}", count_text(totals["calls"].as_u64())),
        format!(
            "Input tokens: {}",
            count_text(totals["input_tokens"].as_u64())
        ),
        format!(
            "Output tokens: {}",
            count_text(totals["output_tokens"].as_u64())
        ),
        format!(
            "Total tokens: {}",
            count_text(totals["total_tokens"].as_u64())
        ),
        format!("Cached input tokens: {}", cached_input(totals)),
        format!(
            "Ordinary input tokens (pricing basis): {}",
            ordinary_input(totals)
        ),
        format!(
            "Requests with unreported cache usage: {}",
            count_text(request_subset(totals, "unknown_cache_calls"))
        ),
        format!(
            "Unpriced requests: {}",
            count_text(request_subset(totals, "unpriced_calls"))
        ),
        format!("Estimated cost: {}", cost_text(&totals["costs"])),
        format!(
            "API-reported requests: {}",
            count_text(request_subset(totals, "api_calls"))
        ),
        format!(
            "Mixed/local/historical requests: {} / {} / {}",
            count_text(request_subset(totals, "mixed_calls")),
            count_text(request_subset(totals, "local_calls")),
            count_text(request_subset(totals, "historical_calls"))
        ),
    ];
    append_reasoning_usage(&mut lines, totals, "");
    append_anthropic_cache_creation(&mut lines, totals, "");
    if totals.get("mcp_sampling_calls").is_some() {
        let sampling = request_subset(totals, "mcp_sampling_calls").filter(|sampling| {
            request_subset(totals, "api_calls").is_some_and(|api| *sampling <= api)
        });
        lines.push(format!(
            "MCP sampling (included in API-reported requests): {}",
            count_text(sampling)
        ));
    }
    if totals.get("total_sources").is_some() {
        let sources = total_sources(totals).map_or_else(
            || "unknown".into(),
            |[api, derived, unknown]| {
                format!("{api} API / {derived} derived / {unknown} unrecorded")
            },
        );
        lines.push(format!("Total-token source (requests): {sources}"));
    }
    if let Some(top) = top_model_line(
        models,
        totals["calls"].as_u64(),
        totals["total_tokens"].as_u64(),
        |row| row["total_tokens"].as_u64(),
        model_label,
        |row| row["calls"].as_u64(),
    ) {
        lines.push(top);
    }
    for warning in warnings.iter().filter_map(Value::as_str) {
        lines.push(format!("Note: {}", single_line(warning)));
    }
    Ok(lines.join("\n"))
}

fn append_usage_row(lines: &mut Vec<String>, row: &Value) {
    lines.push(format!(
        "  Requests: {} · Input tokens: {} · Output tokens: {} · Total tokens: {}",
        count_text(row["calls"].as_u64()),
        count_text(row["input_tokens"].as_u64()),
        count_text(row["output_tokens"].as_u64()),
        count_text(row["total_tokens"].as_u64())
    ));
    lines.push(format!(
        "  Cached input tokens: {} · Requests with unreported cache: {} · Unpriced requests: {}",
        cached_input(row),
        count_text(request_subset(row, "unknown_cache_calls")),
        count_text(request_subset(row, "unpriced_calls"))
    ));
    lines.push(format!(
        "  Ordinary input tokens (pricing basis): {}",
        ordinary_input(row)
    ));
    lines.push(format!("  Estimated cost: {}", cost_text(&row["costs"])));
    if row.get("reasoning_tokens").is_some() || row.get("unknown_reasoning_calls").is_some() {
        append_reasoning_usage(lines, row, "  ");
    }
    append_anthropic_cache_creation(lines, row, "  ");
    lines.push(format!(
        "  API/mixed/local/historical requests: {} / {} / {} / {}",
        count_text(request_subset(row, "api_calls")),
        count_text(request_subset(row, "mixed_calls")),
        count_text(request_subset(row, "local_calls")),
        count_text(request_subset(row, "historical_calls"))
    ));
    if row.get("mcp_sampling_calls").is_some() {
        let sampling = request_subset(row, "mcp_sampling_calls").filter(|sampling| {
            request_subset(row, "api_calls").is_some_and(|api| *sampling <= api)
        });
        lines.push(format!(
            "  MCP sampling (included in API-reported requests): {}",
            count_text(sampling)
        ));
    }
    if row.get("total_sources").is_some() {
        let sources = total_sources(row).map_or_else(
            || "unknown".into(),
            |[api, derived, unknown]| {
                format!("{api} API / {derived} derived / {unknown} unrecorded")
            },
        );
        lines.push(format!("  Total-token source (requests): {sources}"));
    }
}

fn format_model_breakdown(
    report: &Value,
    project: &Path,
    scope: &StatisticsScope,
    dates: &DateRange,
    page: usize,
) -> Result<String, &'static str> {
    let CheckedReport {
        heading,
        models,
        warnings,
        ..
    } = checked_report(report, project, scope, dates)?;
    if models.len() > STATISTICS_PAGE_SIZE * MAX_STATISTICS_PAGE {
        return Err("Statistics response exceeds the native model row limit.");
    }
    let pages = models.len().div_ceil(STATISTICS_PAGE_SIZE).max(1);
    if page == 0 || page > pages || page > MAX_STATISTICS_PAGE {
        return Err(
            "Requested model page is outside this report. Use /statistics [session] models to see the first page.",
        );
    }
    let start = (page - 1) * STATISTICS_PAGE_SIZE;
    let end = (start + STATISTICS_PAGE_SIZE).min(models.len());
    let mut lines = vec![
        heading,
        "Model usage: recorded provider usage only; estimated costs exclude unpriced requests."
            .into(),
    ];
    if models.is_empty() {
        lines.push("No model usage rows returned for this scope.".into());
    } else {
        // Keep the native report order. Page selection changes presentation only,
        // not the filter or model identity, and never triggers another request.
        lines.push(format!(
            "Models {}–{} of {} (page {page}/{pages})",
            start + 1,
            end,
            models.len()
        ));
        lines.push("Each page reflects the current report; new usage between commands may change the order.".into());
        for (index, row) in models[start..end].iter().enumerate() {
            lines.push(format!("{}. {}", start + index + 1, model_label(row)));
            append_usage_row(&mut lines, row);
        }
    }
    for warning in warnings.iter().filter_map(Value::as_str) {
        lines.push(format!("Note: {}", single_line(warning)));
    }
    Ok(lines.join("\n"))
}

fn format_daily_breakdown(
    report: &Value,
    project: &Path,
    scope: &StatisticsScope,
    dates: &DateRange,
    page: usize,
) -> Result<String, &'static str> {
    let CheckedReport {
        heading,
        totals,
        warnings,
        ..
    } = checked_report(report, project, scope, dates)?;
    let daily = report["daily"]
        .as_array()
        .ok_or("Statistics response is missing daily usage rows.")?;
    if daily.len() > STATISTICS_PAGE_SIZE * MAX_STATISTICS_PAGE {
        return Err("Statistics response exceeds the native daily row limit.");
    }
    // Native returns a BTreeMap in chronological order; reject malformed, duplicate,
    // out-of-range or unordered dates anywhere, including rows off the chosen page.
    let mut previous = None;
    let mut daily_calls = Some(0u64);
    for row in daily {
        let date = row["date"]
            .as_str()
            .filter(|date| valid_utc_date(date))
            .ok_or("Statistics response contains an invalid UTC daily date.")?;
        if previous.is_some_and(|prior| prior >= date)
            || dates.start.as_deref().is_some_and(|start| date < start)
            || dates.end.as_deref().is_some_and(|end| date > end)
        {
            return Err("Statistics response contains out-of-order or out-of-range daily dates.");
        }
        previous = Some(date);
        daily_calls = daily_calls
            .zip(row["calls"].as_u64().filter(|calls| *calls > 0))
            .and_then(|(sum, calls)| sum.checked_add(calls));
    }
    let pages = daily.len().div_ceil(STATISTICS_PAGE_SIZE).max(1);
    if page == 0 || page > pages || page > MAX_STATISTICS_PAGE {
        return Err(
            "Requested daily page is outside this report. Use /statistics [session] daily 1 with the same date bounds.",
        );
    }
    let start = (page - 1) * STATISTICS_PAGE_SIZE;
    let end = (start + STATISTICS_PAGE_SIZE).min(daily.len());
    let mut lines = vec![heading,
        "Daily usage (UTC): recorded provider usage only; estimated costs exclude unpriced requests.".into(),
        "Only returned days are shown; omitted dates are not reported as zero.".into(),
    ];
    if daily.is_empty() {
        if ["calls", "input_tokens", "output_tokens", "total_tokens"]
            .into_iter()
            .all(|field| totals[field].as_u64() == Some(0))
        {
            lines.push("No recorded usage days for this scope.".into());
        } else {
            lines.push(
                "No daily usage rows returned; request coverage is incomplete or unknown.".into(),
            );
        }
    } else {
        match (daily_calls, totals["calls"].as_u64()) {
            (Some(daily), Some(total)) if daily == total => {}
            (Some(_), Some(_)) => lines.push(
                "Daily request coverage: incomplete or inconsistent with the report total.".into(),
            ),
            _ => lines.push("Daily request coverage: incomplete or unknown.".into()),
        }
        lines.push(format!(
            "Days {}–{} of {} (page {page}/{pages})",
            start + 1,
            end,
            daily.len()
        ));
        lines.push(
            "Each page reflects the current report; newly recorded days may change later results."
                .into(),
        );
        for (index, row) in daily[start..end].iter().enumerate() {
            // Already validated above. Never manufacture a row for an omitted date.
            lines.push(format!(
                "{}. {} UTC",
                start + index + 1,
                row["date"]
                    .as_str()
                    .ok_or("Statistics response contains an invalid UTC daily date.")?
            ));
            append_usage_row(&mut lines, row);
        }
    }
    for warning in warnings.iter().filter_map(Value::as_str) {
        lines.push(format!("Note: {}", single_line(warning)));
    }
    Ok(lines.join("\n"))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn project() -> &'static Path {
        Path::new("C:/fixture/project")
    }

    fn format_statistics(report: &Value, project: &Path) -> Result<String, &'static str> {
        super::format_statistics_for_scope(report, project, &StatisticsScope::Project)
    }

    fn report() -> Value {
        json!({
            "timezone":"UTC","filters":{},
            "options":{"projects":[{"id":"fixture","name":"Project fixture","path":"C:/fixture/project"}]},
            "totals":{"calls":4,"input_tokens":120,"output_tokens":30,"total_tokens":155,
                "cached_input_tokens":20,"unknown_cache_calls":1,"unpriced_calls":2,
                "api_calls":3,"mixed_calls":1,"local_calls":0,"historical_calls":0,
                "costs":{"USD":0.00000001,"CNY":0}},
            "models":[
                {"model":"input-heavy","provider":"fixture","name":"Input-heavy","calls":1,"total_tokens":50,"input_tokens":150},
                {"model":"total-heavy","provider":"fixture","name":"Total-heavy","calls":3,"total_tokens":105,"input_tokens":20}
            ],
            "warnings":["Synthetic coverage warning."]
        })
    }

    #[test]
    fn accepts_only_explicit_project_or_active_session_commands() {
        assert_eq!(command_scope(&[], "").unwrap(), StatisticsScope::Project);
        let args = vec!["session".into()];
        let scope = command_scope(&args, "current-123").unwrap();
        assert_eq!(scope, StatisticsScope::Conversation("current-123".into()));
        assert_eq!(scope.filters(), json!({"session":"current-123"}));
        assert_eq!(StatisticsScope::Project.filters(), json!({}));
        for args in [
            vec!["all".into()],
            vec!["--project".into(), "other".into()],
            vec!["session".into(), "arbitrary".into()],
            vec!["other-session".into()],
        ] {
            assert!(command_scope(&args, "current-123").is_err());
        }
        for invalid_id in [
            "",
            " current-123",
            "current-123 ",
            "project::other",
            "line\nbreak",
        ] {
            assert!(command_scope(&args, invalid_id).is_err());
        }
        assert!(command_scope(&args, &"a".repeat(641)).is_err());
    }

    fn conversation_report() -> Value {
        let mut data = report();
        data["filters"] = json!({"session":"current-123"});
        data["options"]["sessions"] = json!([
            {"id":"fixture::other","session_id":"other","project_id":"fixture","name":"Other conversation"},
            {"id":"fixture::current-123","session_id":"current-123","project_id":"fixture","name":"Active conversation"}
        ]);
        data
    }

    fn conversation_scope() -> StatisticsScope {
        command_scope(&["session".into()], "current-123").unwrap()
    }

    #[test]
    fn conversation_scope_uses_only_the_matched_active_identity() {
        let output = super::format_statistics_for_scope(
            &conversation_report(),
            project(),
            &conversation_scope(),
        )
        .unwrap();
        assert!(output.contains("current conversation only; all dates UTC"));
        assert!(output.contains("Conversation: Active conversation (current-123)"));
        assert!(output.contains("Total tokens: 155"));
        assert!(!output.contains("Other conversation"));
        assert!(!output.contains("current project only; all dates UTC"));
    }

    #[test]
    fn no_usage_does_not_require_session_catalog_presence() {
        let mut data = conversation_report();
        data["options"]["sessions"] = json!([]);
        data["totals"] = json!({"calls":0,"total_tokens":0,"input_tokens":0,"output_tokens":0,
            "cached_input_tokens":0,"unknown_cache_calls":0,"unpriced_calls":0,
            "api_calls":0,"mixed_calls":0,"local_calls":0,"historical_calls":0,"costs":{}});
        data["models"] = json!([]);
        let output =
            super::format_statistics_for_scope(&data, project(), &conversation_scope()).unwrap();
        assert!(output.contains("Conversation: current-123"));
        assert!(output.contains("Requests: 0"));
        assert!(output.contains("Total tokens: 0"));
        assert!(!output.contains("Active conversation"));
    }

    #[test]
    fn rejects_wrong_or_missing_session_echo_and_wrong_project() {
        let scope = conversation_scope();
        let data = conversation_report();
        assert!(
            super::format_statistics_for_scope(&data, Path::new("C:/fixture/other"), &scope)
                .is_err()
        );
        assert!(format_statistics(&data, project()).is_err());
        for filters in [
            json!({}),
            json!({"session":"other"}),
            json!({"session":"fixture::current-123"}),
            json!({"session":"current-123","start":"2026-01-01"}),
            Value::Null,
        ] {
            let mut changed = data.clone();
            changed["filters"] = filters;
            assert!(super::format_statistics_for_scope(&changed, project(), &scope).is_err());
        }
    }

    #[test]
    fn does_not_borrow_the_name_of_another_project_or_session() {
        let mut data = conversation_report();
        data["options"]["sessions"][1]["project_id"] = json!("foreign");
        let output =
            super::format_statistics_for_scope(&data, project(), &conversation_scope()).unwrap();
        assert!(output.contains("Conversation: current-123"));
        assert!(!output.contains("Active conversation"));
        assert!(!output.contains("Other conversation"));
    }

    #[test]
    fn uses_the_authoritative_total_and_exact_integer_format() {
        let mut data = report();
        data["totals"]["total_tokens"] = json!(9_007_199_254_740_993u64);
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("current project only; all dates UTC"));
        assert!(output.contains("Total tokens: 9007199254740993"));
        assert!(output.contains("Input tokens: 120"));
        assert!(output.contains("Output tokens: 30"));
        assert!(output.contains("Requests: 4"));
        assert!(output.contains("Note: Synthetic coverage warning."));
    }

    #[test]
    fn partial_cache_and_price_coverage_are_disclosed() {
        let output = format_statistics(&report(), project()).unwrap();
        assert!(output.contains("Cached input tokens: 20 reported subtotal"));
        assert!(output.contains("Requests with unreported cache usage: 1"));
        assert!(output.contains("Unpriced requests: 2"));
        assert!(output.contains("Estimated cost: USD: 1e-8 · CNY: 0"));
    }

    #[test]
    fn missing_counts_never_become_zero() {
        let mut data = report();
        data["totals"]["calls"] = Value::Null;
        data["totals"]["total_tokens"] = json!(-1);
        data["totals"]["input_tokens"] = json!(1.5);
        data["totals"]["cached_input_tokens"] = json!(0);
        data["totals"]["costs"] = Value::Null;
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("Requests: unknown"));
        assert!(output.contains("Input tokens: unknown"));
        assert!(output.contains("Total tokens: unknown"));
        assert!(output.contains("Cached input tokens: unknown"));
        assert!(output.contains("Estimated cost: unknown"));
    }

    #[test]
    fn measured_zero_and_empty_pricing_are_distinct() {
        let mut data = report();
        data["totals"]["calls"] = json!(0);
        data["totals"]["total_tokens"] = json!(0);
        data["totals"]["costs"] = json!({});
        data["models"] = json!([]);
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("Requests: 0"));
        assert!(output.contains("Total tokens: 0"));
        assert!(output.contains("Estimated cost: no estimates recorded"));
        data["totals"]["costs"] = json!({"USD":0});
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Estimated cost: USD: 0")
        );
    }

    #[test]
    fn cache_with_unreported_or_inconsistent_coverage_is_not_a_measured_zero() {
        let mut data = report();
        data["totals"]["unknown_cache_calls"] = json!(4);
        data["totals"]["cached_input_tokens"] = json!(0);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Cached input tokens: unknown (no reported cache usage)")
        );
        data["totals"]["unknown_cache_calls"] = json!(5);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Cached input tokens: unknown (coverage unknown)")
        );
        data["totals"]["unknown_cache_calls"] = json!(0);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Cached input tokens: 0")
        );
        data["totals"]["cached_input_tokens"] = json!(121);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Cached input tokens: unknown (inconsistent cache figures)")
        );
    }

    #[test]
    fn currencies_and_malformed_cost_values_remain_independent() {
        let mut data = report();
        data["totals"]["costs"] = json!({"USD":null,"CNY":0.125,"unsupported":123});
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("USD: unknown · CNY: 0.125 · other currency: unknown")
        );
    }

    #[test]
    fn sampling_is_subset_of_api_requests_without_recounting() {
        let mut data = report();
        assert!(
            !format_statistics(&data, project())
                .unwrap()
                .contains("MCP sampling")
        );
        data["totals"]["mcp_sampling_calls"] = json!(2);
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("Requests: 4"));
        assert!(output.contains("API-reported requests: 3"));
        assert!(output.contains("MCP sampling (included in API-reported requests): 2"));
        data["totals"]["mcp_sampling_calls"] = json!(4);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("MCP sampling (included in API-reported requests): unknown")
        );
    }

    #[test]
    fn sparse_total_sources_require_a_reconciled_usage_count() {
        let mut data = report();
        assert!(
            !format_statistics(&data, project())
                .unwrap()
                .contains("Total-token source (requests)")
        );
        data["totals"]["total_sources"] = json!({"api":3,"derived":1});
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("3 API / 1 derived / 0 unrecorded")
        );
        data["totals"]["total_sources"] = json!({"api":3});
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Total-token source (requests): unknown")
        );
        data["totals"]["total_sources"] = json!({"api":4,"other":0});
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Total-token source (requests): unknown")
        );
    }

    #[test]
    fn top_model_uses_total_not_input_and_retains_provider_id() {
        let output = format_statistics(&report(), project()).unwrap();
        assert!(
            output.contains(
                "Top model: Total-heavy (fixture · total-heavy) · 105 tokens · 3 requests"
            )
        );
        assert!(!output.contains("Input-heavy"));
    }

    #[test]
    fn top_model_shows_a_tie_instead_of_selecting_from_native_order() {
        let mut data = report();
        data["models"][0]["total_tokens"] = json!(105);
        data["totals"]["total_tokens"] = json!(210); // Two tied rows of 105.
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("Top model tie: 2 models · 105 tokens each"));
        assert!(!output.contains("Top model: "));
    }

    #[test]
    fn missing_model_totals_do_not_claim_unqualified_top() {
        let mut data = report();
        data["models"][0]["total_tokens"] = Value::Null;
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Top model among reported totals:")
        );
        data["models"][1]["total_tokens"] = Value::Null;
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Top model: unknown")
        );
    }

    #[test]
    fn unknown_or_foreign_project_and_nonempty_filters_fail_closed() {
        let data = report();
        assert!(format_statistics(&data, Path::new("C:/fixture/other")).is_err());
        let mut multiple = data.clone();
        multiple["options"]["projects"]
            .as_array_mut()
            .unwrap()
            .push(json!({"path":"C:/fixture/other"}));
        assert!(format_statistics(&multiple, project()).is_err());
        let mut filtered = data.clone();
        filtered["filters"] = json!({"session":"fixture::s"});
        assert!(format_statistics(&filtered, project()).is_err());
        let mut local_time = data.clone();
        local_time["timezone"] = json!("local");
        assert!(format_statistics(&local_time, project()).is_err());
        assert!(format_statistics(&json!({}), project()).is_err());
    }

    #[test]
    fn labels_and_warnings_remain_single_line_text() {
        let mut data = report();
        data["models"][1]["name"] = json!("Top\nmodel");
        data["warnings"] = json!(["first\nsecond"]);
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("Top�model"));
        assert!(output.contains("Note: first�second"));
        assert!(!output.contains("Top\nmodel"));
    }

    #[test]
    fn model_command_accepts_only_bounded_page_and_existing_scopes() {
        let command = |args: &[&str]| {
            parse_command(
                &args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
                "current-123",
            )
        };
        assert_eq!(command(&[]).unwrap().view, StatisticsView::Summary);
        assert_eq!(
            command(&["session"]).unwrap().filters(),
            json!({"session":"current-123"})
        );
        let first = command(&["models"]).unwrap();
        assert_eq!(first.view, StatisticsView::Models(1));
        assert_eq!(first.filters(), json!({}));
        let last = command(&["session", "models", "1000"]).unwrap();
        assert_eq!(last.view, StatisticsView::Models(1000));
        assert_eq!(last.filters(), json!({"session":"current-123"}));
        for invalid in [
            vec!["models", "0"],
            vec!["models", "1001"],
            vec!["models", "-1"],
            vec!["models", "1.5"],
            vec!["models", "+2"],
            vec!["models", ""],
            vec!["models", "99999999999999999999999999999"],
            vec!["models", "2", "other"],
            vec!["session", "some-other-id"],
            vec!["models", "--project"],
            vec!["session", "models", "other-session"],
        ] {
            assert!(command(&invalid).is_err());
        }
        assert!(parse_command(&["session".into(), "models".into()], "").is_err());
    }

    #[test]
    fn model_breakdown_preserves_provider_identity_exact_counts_and_price_evidence() {
        let mut data = report();
        data["models"] = json!([
            {"model_key":"one::same","model":"same","name":"Same display","provider":"one",
                "calls":3,"input_tokens":9007199254740993u64,"output_tokens":2,"total_tokens":9007199254740995u64,
                "cached_input_tokens":0,"unknown_cache_calls":1,"unpriced_calls":1,
                "api_calls":3,"mixed_calls":0,"local_calls":0,"historical_calls":0,
                "mcp_sampling_calls":1,"total_sources":{"api":2,"derived":1},"costs":{"USD":0.00000001,"CNY":0}},
            {"model_key":"two::same","model":"same","name":"Same display","provider":"two",
                "calls":1,"input_tokens":12,"output_tokens":2,"total_tokens":14,
                "cached_input_tokens":0,"unknown_cache_calls":0,"unpriced_calls":1,
                "api_calls":1,"mixed_calls":0,"local_calls":0,"historical_calls":0,"costs":{}}
        ]);
        let command = parse_command(&["models".into()], "").unwrap();
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains("Same display (one · same)"));
        assert!(output.contains("Same display (two · same)"));
        assert!(output.contains("Input tokens: 9007199254740993"));
        assert!(output.contains("Total tokens: 9007199254740995"));
        assert!(output.contains("Cached input tokens: 0 reported subtotal"));
        assert!(output.contains("Cached input tokens: 0 · Requests with unreported cache: 0"));
        assert!(output.contains("Estimated cost: USD: 1e-8 · CNY: 0"));
        assert!(output.contains("Estimated cost: no estimates recorded"));
        assert!(output.contains("API/mixed/local/historical requests: 3 / 0 / 0 / 0"));
        assert!(output.contains("MCP sampling (included in API-reported requests): 1"));
        assert!(output.contains("Total-token source (requests): 2 API / 1 derived / 0 unrecorded"));
        assert!(!output.contains("Top model:"));
    }

    #[test]
    fn model_rows_are_paged_in_native_order_without_skipping_or_widening_scope() {
        let mut data = report();
        data["models"] = json!((1..=23).map(|index| json!({
            "model":format!("model-{index:02}"),"name":format!("Name-{index:02}"),"provider":"fixture",
            "calls":1,"total_tokens":100-index
        })).collect::<Vec<_>>());
        let first = parse_command(&["models".into()], "").unwrap();
        let next = parse_command(&["models".into(), "2".into()], "").unwrap();
        let end = parse_command(&["models".into(), "3".into()], "").unwrap();
        assert_eq!(first.filters(), next.filters());
        let first_page = first.format(&data, project()).unwrap();
        let second_page = next.format(&data, project()).unwrap();
        assert!(first_page.contains("Models 1–20 of 23 (page 1/2)"));
        assert!(second_page.contains("Models 21–23 of 23 (page 2/2)"));
        for index in 1..=23 {
            let identity = format!("Name-{index:02} (fixture · model-{index:02})");
            assert_eq!(first_page.contains(&identity), index <= 20);
            assert_eq!(second_page.contains(&identity), index > 20);
        }
        assert!(end.format(&data, project()).is_err());
        assert!(first_page.contains("Each page reflects the current report"));
        data["models"] = Value::Array(vec![
            Value::Null;
            STATISTICS_PAGE_SIZE * MAX_STATISTICS_PAGE + 1
        ]);
        assert!(first.format(&data, project()).is_err());
    }

    #[test]
    fn session_model_view_reuses_exact_current_project_and_session_echo() {
        let data = conversation_report();
        let command = parse_command(&["session".into(), "models".into()], "current-123").unwrap();
        assert_eq!(command.filters(), json!({"session":"current-123"}));
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains("current conversation only; all dates UTC"));
        assert!(output.contains("Conversation: Active conversation (current-123)"));
        assert!(!output.contains("Other conversation"));
        assert!(
            command
                .format(&data, Path::new("C:/fixture/other"))
                .is_err()
        );
        assert!(command.format(&report(), project()).is_err());
        let mut wrong = data;
        wrong["filters"] = json!({"session":"other"});
        assert!(command.format(&wrong, project()).is_err());
    }

    #[test]
    fn unavailable_model_values_never_become_zero_and_empty_pages_are_explicit() {
        let mut data = report();
        data["models"] = json!([{"model":"fixture","provider":"fixture","name":"",
            "calls":null,"input_tokens":-1,"total_tokens":0,"cached_input_tokens":0,
            "unknown_cache_calls":1,"unpriced_calls":1,"costs":null}]);
        let command = parse_command(&["models".into()], "").unwrap();
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains(
            "Requests: unknown · Input tokens: unknown · Output tokens: unknown · Total tokens: 0"
        ));
        assert!(output.contains("Cached input tokens: unknown (coverage unknown)"));
        assert!(output.contains("Unpriced requests: unknown"));
        assert!(output.contains("Estimated cost: unknown"));
        data["models"] = json!([]);
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains("No model usage rows returned for this scope."));
        let next = parse_command(&["models".into(), "2".into()], "").unwrap();
        assert!(next.format(&data, project()).is_err());
    }

    fn dated_command(args: &[&str]) -> Result<StatisticsCommand, &'static str> {
        parse_command(
            &args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
            "current-123",
        )
    }

    #[test]
    fn optional_dates_are_canonical_and_do_not_change_existing_scopes() {
        assert_eq!(dated_command(&[]).unwrap().filters(), json!({}));
        assert_eq!(
            dated_command(&["session"]).unwrap().filters(),
            json!({"session":"current-123"})
        );
        assert_eq!(
            dated_command(&["from", "2024-02-29"]).unwrap().filters(),
            json!({"start":"2024-02-29"})
        );
        assert_eq!(
            dated_command(&["to", "9999-12-31"]).unwrap().filters(),
            json!({"end":"9999-12-31"})
        );
        assert_eq!(
            dated_command(&["from", "2000-02-29", "to", "2000-02-29"])
                .unwrap()
                .filters(),
            json!({"start":"2000-02-29","end":"2000-02-29"})
        );
        // The native calendar is proleptic Gregorian, including leap year zero.
        assert_eq!(
            dated_command(&["from", "0000-02-29"]).unwrap().filters(),
            json!({"start":"0000-02-29"})
        );
    }

    #[test]
    fn malformed_and_impossible_dates_are_rejected_before_dispatch() {
        for invalid in [
            "2026-02-29",
            "1900-02-29",
            "2100-02-29",
            "2024-02-30",
            "2026-04-31",
            "2026-13-01",
            "2026-00-01",
            "2026-01-00",
            "2026-01-32",
            "2026-1-01",
            "2026-01-1",
            "26-01-01",
            "2026/01/01",
            "2026-01-01T00:00Z",
            "2026-01-01 ",
            " 2026-01-01",
            "２０２６-01-01",
            "not-a-date",
            "",
        ] {
            assert!(dated_command(&["from", invalid]).is_err(), "{invalid:?}");
            assert!(dated_command(&["to", invalid]).is_err(), "{invalid:?}");
        }
        for invalid in [
            vec!["from"],
            vec!["to"],
            vec!["from", "2026-01-01", "to"],
            vec!["from", "2026-01-02", "to", "2026-01-01"],
            vec!["from", "2026-01-01", "from", "2026-01-02"],
            vec!["to", "2026-01-02", "to", "2026-01-03"],
            vec!["to", "2026-01-02", "from", "2026-01-01"],
            vec!["from", "2026-01-01", "models"],
            vec!["session", "from", "2026-01-01", "other-session"],
            vec!["models", "0", "from", "2026-01-01"],
        ] {
            assert!(dated_command(&invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn date_bounds_compose_with_current_session_and_model_page_without_page_in_filters() {
        let command = dated_command(&[
            "session",
            "models",
            "2",
            "from",
            "2026-12-01",
            "to",
            "2026-12-21",
        ])
        .unwrap();
        assert_eq!(command.view, StatisticsView::Models(2));
        assert_eq!(
            command.filters(),
            json!({"session":"current-123","start":"2026-12-01","end":"2026-12-21"})
        );
        let first = dated_command(&["models", "from", "2026-12-01"]).unwrap();
        assert_eq!(first.view, StatisticsView::Models(1));
        assert_eq!(first.filters(), json!({"start":"2026-12-01"}));
    }

    #[test]
    fn dated_summary_labels_both_inclusive_endpoints_and_rejects_wrong_echo() {
        let command = dated_command(&["from", "2026-12-01", "to", "2026-12-01"]).unwrap();
        let mut data = report();
        data["filters"] = command.filters();
        let output = command.format(&data, project()).unwrap();
        assert!(
            output.contains("current project only; UTC dates 2026-12-01 to 2026-12-01, inclusive")
        );
        assert!(!output.contains("all dates UTC"));
        assert!(output.contains("Total tokens: 155"));
        for wrong in [
            json!({}),
            json!({"start":"2026-12-01"}),
            json!({"start":"2026-12-02","end":"2026-12-01"}),
            json!({"start":"2026-12-01","end":"2026-12-01","session":"unexpected"}),
        ] {
            data["filters"] = wrong;
            assert!(command.format(&data, project()).is_err());
        }
    }

    #[test]
    fn model_and_session_reports_display_only_the_requested_open_ended_utc_interval() {
        let start = dated_command(&["models", "from", "2026-12-01"]).unwrap();
        let mut data = report();
        data["filters"] = start.filters();
        let output = start.format(&data, project()).unwrap();
        assert!(output.contains("UTC dates from 2026-12-01, inclusive"));
        assert!(output.contains("Models 1–2 of 2 (page 1/1)"));
        let end = dated_command(&["session", "models", "to", "2026-12-21"]).unwrap();
        let mut data = conversation_report();
        data["filters"] = end.filters();
        let output = end.format(&data, project()).unwrap();
        assert!(
            output.contains("current conversation only; UTC dates through 2026-12-21, inclusive")
        );
        assert!(output.contains("Conversation: Active conversation (current-123)"));
        assert!(output.contains("Models 1–2 of 2 (page 1/1)"));
        assert!(!output.contains("Other conversation"));
        assert!(end.format(&data, Path::new("C:/fixture/other")).is_err());
        data["filters"] = json!({"session":"other","end":"2026-12-21"});
        assert!(end.format(&data, project()).is_err());
        data["filters"] = end.filters();
        data["timezone"] = json!("local");
        assert!(end.format(&data, project()).is_err());
    }

    #[test]
    fn ordinary_input_discloses_legacy_pricing_allocation_and_exact_counts() {
        let mut data = report();
        data["totals"]["uncached_input_tokens"] = json!(100);
        let rendered = format_statistics(&data, project()).unwrap();
        assert!(rendered.contains("Ordinary input tokens (pricing basis): 100 (includes input with unreported cache usage)"));
        data["totals"]["unknown_cache_calls"] = json!(0);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Ordinary input tokens (pricing basis): 100\n")
        );
        data["totals"]["input_tokens"] = json!(9007199254740993u64);
        data["totals"]["cached_input_tokens"] = json!(2);
        data["totals"]["uncached_input_tokens"] = json!(9007199254740991u64);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Ordinary input tokens (pricing basis): 9007199254740991\n")
        );
    }

    #[test]
    fn ordinary_input_uses_unknown_for_missing_inconsistent_or_overflowing_values() {
        let mut data = report();
        let command = parse_command(&[], "").unwrap();
        for malformed in [
            json!(null),
            json!(-1),
            json!(0.5),
            json!(99),
            json!(u64::MAX),
        ] {
            data["totals"]["uncached_input_tokens"] = malformed;
            assert!(
                command
                    .format(&data, project())
                    .unwrap()
                    .contains("Ordinary input tokens (pricing basis): unknown")
            );
        }
        data["totals"]["uncached_input_tokens"] = json!(100);
        data["totals"]["unknown_cache_calls"] = json!(4);
        assert!(
            command
                .format(&data, project())
                .unwrap()
                .contains("Ordinary input tokens (pricing basis): unknown")
        );
        data["totals"]["unknown_cache_calls"] = Value::Null;
        assert!(command.format(&data, project()).unwrap().contains("Ordinary input tokens (pricing basis): 100 (cache coverage unknown; may include unreported cache input)"));
    }

    #[test]
    fn ordinary_input_preserves_measured_zero_and_labels_empty_scope() {
        let mut data = report();
        data["totals"]["uncached_input_tokens"] = json!(0);
        data["totals"]["cached_input_tokens"] = json!(120);
        data["totals"]["unknown_cache_calls"] = json!(0);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Ordinary input tokens (pricing basis): 0\n")
        );
        data["totals"]["calls"] = json!(0);
        data["totals"]["input_tokens"] = json!(0);
        data["totals"]["cached_input_tokens"] = json!(0);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Ordinary input tokens (pricing basis): no requests")
        );
        data["totals"]["cached_input_tokens"] = json!(1);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Ordinary input tokens (pricing basis): unknown")
        );
    }

    #[test]
    fn ordinary_input_model_rows_match_summary_and_do_not_widen_scope() {
        let command = dated_command(&["session", "models", "from", "2026-12-01"]).unwrap();
        let mut data = conversation_report();
        data["filters"] = command.filters();
        data["models"] = json!([
            {"model":"same","provider":"A","calls":1,"input_tokens":12,"cached_input_tokens":0,"uncached_input_tokens":12,"unknown_cache_calls":1},
            {"model":"same","provider":"B","calls":1,"input_tokens":12,"cached_input_tokens":12,"uncached_input_tokens":0,"unknown_cache_calls":0}
        ]);
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains(
            "Ordinary input tokens (pricing basis): 12 (includes input with unreported cache usage)"
        ));
        assert!(output.contains("Ordinary input tokens (pricing basis): 0\n"));
        assert_eq!(
            command.filters(),
            json!({"session":"current-123","start":"2026-12-01"})
        );
        assert!(
            command
                .format(&data, Path::new("C:/fixture/other"))
                .is_err()
        );
    }

    #[test]
    fn daily_command_composes_only_with_existing_scope_dates_and_bounded_pages() {
        let daily = dated_command(&["daily"]).unwrap();
        assert_eq!(daily.filters(), json!({}));
        let daily = dated_command(&[
            "session",
            "daily",
            "1000",
            "from",
            "2026-12-01",
            "to",
            "2026-12-31",
        ])
        .unwrap();
        assert_eq!(
            daily.filters(),
            json!({"session":"current-123","start":"2026-12-01","end":"2026-12-31"})
        );
        for invalid in [
            vec!["daily", "0"],
            vec!["daily", "1001"],
            vec!["daily", "-1"],
            vec!["daily", "1.5"],
            vec!["daily", "models"],
            vec!["models", "daily"],
            vec!["daily", "1", "2"],
            vec!["daily", "from", "2026-02-29"],
            vec!["daily", "from", "2026-12-31", "to", "2026-12-01"],
        ] {
            assert!(dated_command(&invalid).is_err());
        }
        assert!(parse_command(&["session".into(), "daily".into()], "").is_err());
    }

    fn daily_report() -> Value {
        let mut data = report();
        data["totals"]["calls"] = json!(23);
        data["daily"] = json!((1..=23).map(|day| json!({"date":format!("2026-12-{day:02}"),"calls":1,"input_tokens":12,"cached_input_tokens":0,"uncached_input_tokens":12,"unknown_cache_calls":0,"output_tokens":2,"total_tokens":14,"unpriced_calls":1,"costs":{}})).collect::<Vec<_>>());
        data
    }

    #[test]
    fn daily_pages_follow_native_utc_order_and_have_no_synthetic_missing_days() {
        let data = daily_report();
        let first = dated_command(&["daily"]).unwrap();
        let second = dated_command(&["daily", "2"]).unwrap();
        assert_eq!(first.filters(), second.filters());
        let output = first.format(&data, project()).unwrap();
        assert!(output.contains("Days 1–20 of 23 (page 1/2)"));
        assert!(output.contains("2026-12-01 UTC"));
        assert!(output.contains("2026-12-20 UTC"));
        assert!(!output.contains("2026-12-21 UTC"));
        let output = second.format(&data, project()).unwrap();
        assert!(output.contains("Days 21–23 of 23 (page 2/2)"));
        assert!(output.contains("2026-12-21 UTC"));
        assert!(output.contains("2026-12-23 UTC"));
        assert!(!output.contains("2026-12-20 UTC"));
        assert!(
            dated_command(&["daily", "3"])
                .unwrap()
                .format(&data, project())
                .is_err()
        );
        let mut sparse = data.clone();
        sparse["daily"] = json!([data["daily"][0].clone(), data["daily"][22].clone()]);
        sparse["totals"]["calls"] = json!(2);
        let output = first.format(&sparse, project()).unwrap();
        assert!(output.contains("Days 1–2 of 2"));
        assert!(!output.contains("2026-12-02 UTC"));
        assert!(
            output
                .contains("Only returned days are shown; omitted dates are not reported as zero.")
        );
    }

    #[test]
    fn daily_validates_every_date_and_entire_scope_before_paging() {
        let command =
            dated_command(&["session", "daily", "from", "2026-12-01", "to", "2026-12-23"]).unwrap();
        let mut data = daily_report();
        data["filters"] = command.filters();
        let output = command.format(&data, project()).unwrap();
        assert!(
            output.contains(
                "current conversation only; UTC dates 2026-12-01 to 2026-12-23, inclusive"
            )
        );
        assert!(
            command
                .format(&data, Path::new("C:/fixture/foreign"))
                .is_err()
        );
        for bad in [
            json!(null),
            json!("2026-12-00"),
            json!("2026-12-32"),
            json!("2026-12-24"),
            json!("2026-11-30"),
            json!("2026-12-22"),
            json!("2026-12-21"),
            json!("2026-12-23\nline"),
        ] {
            let mut bad_data = data.clone();
            bad_data["daily"][22]["date"] = bad;
            assert!(command.format(&bad_data, project()).is_err());
        }
        let mut bad = data.clone();
        bad["filters"] = json!({"session":"other","start":"2026-12-01","end":"2026-12-23"});
        assert!(command.format(&bad, project()).is_err());
        bad = data.clone();
        bad["timezone"] = json!("local");
        assert!(command.format(&bad, project()).is_err());
        bad = data.clone();
        bad["daily"] = json!(vec![json!({"date":"2026-12-01"}); 20_001]);
        assert!(command.format(&bad, project()).is_err());
    }

    #[test]
    fn daily_empty_missing_and_partial_request_coverage_are_distinct() {
        let command = dated_command(&["daily"]).unwrap();
        let mut data = report();
        assert!(command.format(&data, project()).is_err());
        data["daily"] = json!({});
        assert!(command.format(&data, project()).is_err());
        data["daily"] = json!([]);
        let output = command.format(&data, project()).unwrap();
        assert!(
            output.contains(
                "No daily usage rows returned; request coverage is incomplete or unknown."
            )
        );
        data["totals"]["calls"] = json!(0);
        let output = command.format(&data, project()).unwrap();
        assert!(
            output.contains(
                "No daily usage rows returned; request coverage is incomplete or unknown."
            )
        );
        for field in ["input_tokens", "output_tokens", "total_tokens"] {
            data["totals"][field] = json!(0);
        }
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains("No recorded usage days for this scope."));
        assert!(!output.contains("incomplete or unknown"));
        let mut data = daily_report();
        data["daily"][0]["calls"] = Value::Null;
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains("Daily request coverage: incomplete or unknown"));
        assert!(output.contains("Requests: unknown"));
        data["daily"][0]["calls"] = json!(2);
        assert!(
            command
                .format(&data, project())
                .unwrap()
                .contains("Daily request coverage: incomplete or inconsistent")
        );
        data["daily"][0]["calls"] = json!(u64::MAX);
        assert!(
            command
                .format(&data, project())
                .unwrap()
                .contains("Daily request coverage: incomplete or unknown")
        );
    }

    #[test]
    fn daily_reuses_exact_usage_and_per_currency_pricing_labels() {
        let command = dated_command(&["daily"]).unwrap();
        let mut data = daily_report();
        data["daily"][0] = json!({"date":"2026-12-01","calls":2,"input_tokens":9007199254740993u64,"output_tokens":2,"total_tokens":9007199254740995u64,"cached_input_tokens":0,"uncached_input_tokens":9007199254740993u64,"unknown_cache_calls":1,"unpriced_calls":1,"costs":{"USD":0.00000001,"CNY":0},"api_calls":2,"mcp_sampling_calls":1,"total_sources":{"api":1,"derived":1}});
        data["totals"]["calls"] = json!(24);
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains("Total tokens: 9007199254740995"));
        assert!(output.contains("Cached input tokens: 0 reported subtotal"));
        assert!(output.contains("Ordinary input tokens (pricing basis): 9007199254740993 (includes input with unreported cache usage)"));
        assert!(output.contains("Unpriced requests: 1"));
        assert!(output.contains("Estimated cost: USD: 1e-8 · CNY: 0"));
        assert!(output.contains("Estimated cost: no estimates recorded"));
        assert!(output.contains("MCP sampling (included in API-reported requests): 1"));
        assert!(output.contains("Total-token source (requests): 1 API / 1 derived / 0 unrecorded"));
        assert!(output.contains("Note: Synthetic coverage warning."));
    }

    #[test]
    fn reasoning_summary_shows_exact_known_subtotal_coverage_and_zero_without_recounting() {
        let mut data = report();
        data["totals"]["reasoning_tokens"] = json!(5);
        data["totals"]["unknown_reasoning_calls"] = json!(1);
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("Reasoning tokens (included in output): 5 (known subtotal)"));
        assert!(output.contains("Requests with unreported reasoning usage: 1"));
        assert!(output.contains("Total tokens: 155"));
        data["totals"]["reasoning_tokens"] = json!(0);
        data["totals"]["unknown_reasoning_calls"] = json!(0);
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("Reasoning tokens (included in output): 0\n"));
        assert!(output.contains("Requests with unreported reasoning usage: 0"));
        data["totals"]["reasoning_tokens"] = json!(9007199254740993u64);
        data["totals"]["output_tokens"] = json!(9007199254740993u64);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Reasoning tokens (included in output): 9007199254740993\n")
        );
    }

    #[test]
    fn reasoning_summary_preserves_unreported_empty_and_malformed_receipts() {
        let mut data = report();
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Reasoning tokens (included in output): unknown")
        );
        data["totals"]["unknown_reasoning_calls"] = json!(4);
        let output = format_statistics(&data, project()).unwrap();
        assert!(output.contains("Reasoning tokens (included in output): unknown"));
        assert!(output.contains("Requests with unreported reasoning usage: 4"));
        for (reasoning, missing) in [
            (json!(0), json!(4)),
            (json!(31), json!(0)),
            (json!(null), json!(0)),
        ] {
            data["totals"]["reasoning_tokens"] = reasoning;
            data["totals"]["unknown_reasoning_calls"] = missing;
            assert!(
                format_statistics(&data, project())
                    .unwrap()
                    .contains("Reasoning tokens (included in output): unknown")
            );
            assert!(
                format_statistics(&data, project())
                    .unwrap()
                    .contains("Requests with unreported reasoning usage: unknown")
            );
        }
        data["totals"]["reasoning_tokens"] = json!(2);
        data["totals"]["unknown_reasoning_calls"] = json!(5);
        assert!(format_statistics(&data, project()).unwrap().contains(
            "Reasoning tokens (included in output): 2 (known subtotal; coverage unknown)"
        ));
        data["totals"]["calls"] = json!(0);
        data["totals"]["output_tokens"] = json!(0);
        data["totals"]["reasoning_tokens"] = Value::Null;
        data["totals"]["unknown_reasoning_calls"] = json!(0);
        assert!(
            format_statistics(&data, project())
                .unwrap()
                .contains("Reasoning tokens (included in output): no requests")
        );
    }

    #[test]
    fn reasoning_model_and_daily_details_share_the_same_subset_contract_without_changing_filters() {
        let command = dated_command(&["models", "from", "2026-12-01"]).unwrap();
        let mut data = report();
        data["filters"] = command.filters();
        data["models"] = json!([
            {"provider":"A","model":"one","calls":2,"output_tokens":6,"total_tokens":30,"reasoning_tokens":2,"unknown_reasoning_calls":1,"costs":{"USD":0.25}},
            {"provider":"B","model":"two","calls":1,"output_tokens":3,"total_tokens":15}
        ]);
        let output = command.format(&data, project()).unwrap();
        assert!(output.contains("Reasoning tokens (included in output): 2 (known subtotal)"));
        assert!(output.contains("Requests with unreported reasoning usage: 1"));
        assert_eq!(
            output
                .matches("Reasoning tokens (included in output):")
                .count(),
            1
        );
        assert!(output.contains("Estimated cost: USD: 0.25"));
        let daily = dated_command(&["daily", "from", "2026-12-01"]).unwrap();
        data["daily"] = json!([{"date":"2026-12-01","calls":1,"output_tokens":3,"total_tokens":15,"reasoning_tokens":0,"unknown_reasoning_calls":0}]);
        let output = daily.format(&data, project()).unwrap();
        assert!(output.contains("Reasoning tokens (included in output): 0\n"));
        assert!(output.contains("Requests with unreported reasoning usage: 0"));
        assert_eq!(daily.filters(), command.filters());
        assert!(
            daily
                .format(&data, Path::new("C:/fixture/foreign"))
                .is_err()
        );
    }
    #[test]
    fn anthropic_cache_summary_is_scoped_and_keeps_known_zero_and_unknown_distinct() {
        let mut data = report();
        data["totals"]["anthropic_calls"] = json!(3);
        data["totals"]["anthropic_cache_creation_tokens"] = json!(0);
        data["totals"]["unknown_anthropic_cache_creation_calls"] = json!(1);
        let output = format_statistics(&data, project()).unwrap();
        assert!(
            output.contains(
                "Anthropic cache creation tokens (included in input): 0 (known subtotal)"
            )
        );
        assert!(output.contains("Unreported cache creation / Anthropic requests: 1 / 3"));
        data["totals"]["anthropic_cache_creation_tokens"] = Value::Null;
        data["totals"]["unknown_anthropic_cache_creation_calls"] = json!(3);
        let unknown = format_statistics(&data, project()).unwrap();
        assert!(unknown.contains("Anthropic cache creation tokens (included in input): unknown"));
        assert!(unknown.contains("Unreported cache creation / Anthropic requests: 3 / 3"));
        data["totals"]["anthropic_calls"] = json!(0);
        data["totals"]["unknown_anthropic_cache_creation_calls"] = json!(0);
        assert!(
            !format_statistics(&data, project())
                .unwrap()
                .contains("Anthropic cache creation tokens")
        );
    }

    #[test]
    fn anthropic_cache_model_and_daily_rows_preserve_scope_and_exclude_other_protocols() {
        let mut data = report();
        data["models"] = json!([
            {"provider":"anthropic","model":"a","calls":2,"input_tokens":24,"total_tokens":30,"anthropic_calls":2,"anthropic_cache_creation_tokens":5,"unknown_anthropic_cache_creation_calls":0},
            {"provider":"openai-responses","model":"b","calls":1,"input_tokens":12,"total_tokens":15,"anthropic_calls":0,"unknown_anthropic_cache_creation_calls":0}
        ]);
        let cmd = dated_command(&["models"]).unwrap();
        let output = cmd.format(&data, project()).unwrap();
        assert_eq!(
            output
                .matches("Anthropic cache creation tokens (included in input):")
                .count(),
            1
        );
        assert!(output.contains("Anthropic cache creation tokens (included in input): 5"));
        assert!(output.contains("Unreported cache creation / Anthropic requests: 0 / 2"));
        data["daily"] = json!([{"date":"2026-12-01","calls":1,"input_tokens":12,"total_tokens":15,"anthropic_calls":1,"anthropic_cache_creation_tokens":0,"unknown_anthropic_cache_creation_calls":0}]);
        let daily = dated_command(&["daily"]).unwrap();
        let output = daily.format(&data, project()).unwrap();
        assert!(output.contains("Anthropic cache creation tokens (included in input): 0"));
        assert!(output.contains("Unreported cache creation / Anthropic requests: 0 / 1"));
        assert_eq!(daily.filters(), cmd.filters());
    }
}

#[cfg(test)]
mod top_model_line_tests {
    use super::top_model_line;

    type Model<'a> = (&'a str, Option<u64>, Option<u64>);
    fn line(rows: &[Model<'_>]) -> Option<String> {
        let calls = rows
            .iter()
            .try_fold(0u64, |sum, row| sum.checked_add(row.2?));
        let tokens = rows
            .iter()
            .try_fold(0u64, |sum, row| sum.checked_add(row.1?));
        top_model_line(
            rows,
            calls,
            tokens,
            |row| row.1,
            |row| row.0.into(),
            |row| row.2,
        )
    }

    #[test]
    fn equal_valid_token_totals_report_a_tie_in_either_order() {
        let a = ("Alpha", Some(105), Some(1));
        let b = ("Beta", Some(105), Some(3));
        let below = ("Lower", Some(10), Some(99));
        let expected = Some("Top model tie: 2 models · 105 tokens each");
        assert_eq!(line(&[a, below, b]).as_deref(), expected);
        assert_eq!(line(&[below, b, a]).as_deref(), expected);
    }

    #[test]
    fn a_tie_among_reported_zero_totals_does_not_include_unknowns() {
        let a = ("Alpha", Some(0), Some(1));
        let b = ("Beta", Some(0), Some(2));
        let unknown = ("Missing", None, Some(5));
        assert_eq!(
            line(&[a, b, unknown]).as_deref(),
            Some("Top model tie among reported totals: 2 models · 0 tokens each")
        );
        assert_eq!(
            line(&[a, b]).as_deref(),
            Some("Top model tie: 2 models · 0 tokens each")
        );
        assert_eq!(
            line(&[unknown, a]).as_deref(),
            Some("Top model among reported totals: Alpha · 0 tokens · 1 requests")
        );
    }

    #[test]
    fn the_unique_leader_from_the_existing_fixture_keeps_its_exact_text() {
        let rows = [
            ("Input-heavy (fixture · input-heavy)", Some(50), Some(1)),
            ("Total-heavy (fixture · total-heavy)", Some(105), Some(3)),
        ];
        assert_eq!(
            line(&rows).as_deref(),
            Some("Top model: Total-heavy (fixture · total-heavy) · 105 tokens · 3 requests")
        );
    }

    #[test]
    fn truncated_or_contradictory_model_rows_do_not_claim_a_global_winner() {
        let rows = [("Alpha", Some(8), Some(1)), ("Beta", Some(9), Some(2))];
        for (calls, tokens) in [
            (Some(4), Some(17)),
            (Some(2), Some(17)),
            (Some(3), Some(99)),
            (None, Some(17)),
            (Some(3), None),
        ] {
            let result = top_model_line(
                &rows,
                calls,
                tokens,
                |row| row.1,
                |row| row.0.into(),
                |row| row.2,
            );
            assert_eq!(
                result.as_deref(),
                Some(
                    "Highest reported total (returned model rows only): Beta · 9 tokens · 2 requests"
                )
            );
        }
    }

    #[test]
    fn an_incomplete_tie_is_local_to_the_returned_rows_in_either_order() {
        let a = ("Alpha", Some(9), Some(1));
        let b = ("Beta", Some(9), Some(2));
        for rows in [[a, b], [b, a]] {
            let result = top_model_line(
                &rows,
                Some(4),
                Some(21),
                |row| row.1,
                |row| row.0.into(),
                |row| row.2,
            );
            assert_eq!(
                result.as_deref(),
                Some(
                    "Highest reported total is tied (returned model rows only): 2 models · 9 tokens each"
                )
            );
        }
    }

    #[test]
    fn absent_rows_are_silent_only_for_a_confirmed_empty_report() {
        let rows: [Model<'_>; 0] = [];
        for (calls, tokens) in [(Some(1), Some(0)), (Some(0), Some(3)), (None, None)] {
            let result = top_model_line(
                &rows,
                calls,
                tokens,
                |row| row.1,
                |row| row.0.into(),
                |row| row.2,
            );
            assert_eq!(
                result.as_deref(),
                Some("Top model: unknown (no model rows returned)")
            );
        }
        assert_eq!(line(&rows), None);
    }

    #[test]
    fn absent_totals_are_not_treated_as_zero_or_as_a_winner() {
        assert_eq!(line(&[]), None);
        assert_eq!(
            line(&[("Missing", None, None)]).as_deref(),
            Some("Top model: unknown")
        );
    }
}
