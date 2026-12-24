# Context Engine Project Memory

## Rust 3.0 migration and source boundaries

The Rust implementation uses the separate project-owned `memory/rust-3.0.sqlite3`. The Python layout described below is the preserved compatibility source, not the Rust write target. Rust ownership inspection is read-only; verified old data is imported only through an explicit digest-bound operation with a consistent backup. Unknown or conflicting ownership, an unsupported schema and corruption are reported rather than silently migrated or cleared. Ordinary memory reads never authorize importing a real user store.

A preserved Python project may legitimately contain both `memory.sqlite3` and `memory_items.json`: the Python importer did not remove the original JSON after migrating it. Current Rust inspection reports that coexistence as ambiguous and blocks import; the explicit source-selection contract is not implemented. Keep both originals intact. The Desktop reports an explicitly detected pair of legacy sources without implying that their rows or counts have been compared or merged. A failed or contradictory native inventory is not evidence that the native store is absent. Unknown lifecycle states and invalid version numbers are displayed as unknown; the raw snapshot is retained for diagnosis. A confirmed native revision describes the native read transaction, not the independent legacy-source probe. The stored-form provenance flags indicate whether records were returned without model projection; persisted redactions are not reversed. The UI marks incomplete or contradictory provenance unconfirmed. The identifiable native rows already returned by the snapshot are displayed in pages of 50; paging does not query the backend, change the complete raw snapshot, or remove the global ID ambiguity check. A new read starts at the first page. The Desktop read-only management snapshot is separate from ranked agent recall, which may update access statistics.

In a native row's details, **Recorded accesses** (`access_count`) and **Last recorded access** (`last_accessed_at`) are stored observations, not counts of panel reads, total searches or proof that a model actually read the record. Opening or paging the management view does not increment either field. Ranked recall/answer results and records included in a prompt package may have an access recorded if the record is still active at the same version in the native store; duplicate IDs are counted once per update. These updates change neither `updated_at` nor the effective-memory revision, so two explicit reads at the same revision can legitimately show different access observations. Zero with an empty last-access field means no access time was recorded; the UI marks missing, malformed or contradictory observations unconfirmed.

Ordinary project MemoryOS, session history and AiO application memory have separate identities and scopes. `indexWorkspace` still rebuilds `indexes/rust-history-3.0.sqlite3` only when the request explicitly supplies `rebuildHistory:true`. Automatic indexing and watching do not request this rebuild. Original conversations, archives and existing indexes remain preserved.

The experimental automatic fallback from `codebase-retrieval(query_type="memory")` to archived conversation excerpts is temporarily unavailable. An empty lookup still returns `backend: "memory_os"`, `memories: []`, and `memory.status: "empty"`; `memory.fallback: "unavailable"` explains the missing fallback. The Rust `MemoryOs::query_session_history` entry point likewise reports `status: "unavailable"` with empty fragments and does not read the transcript or index. This does not disable direct MemoryOS recall, explicit administrative index rebuilds, ordinary conversation history or Git `include_history`. Before re-enabling the fallback, Reverie needs to verify original record lineage, the current authorized transcript revision and legacy source integrity at delivery.

The former v12 manual `scripts/verification/rust-history-index-smoke.mjs` checks for historical fallback delivery. It is retained as an archival test and is not an acceptance test while that path is suspended.

A trusted Host can supply a process-local `EventProjector` after verifying original source identity and audience. Derived model memory is reconstructed from this current view, while original events and memory records remain unchanged. Identifiers containing words such as `must` do not by themselves become project preferences. Current MemoryOS continues to apply its existing correction, invalidation and deletion rules.

These are implementation contracts. The current receipts and remaining integrated, quality, performance and platform gates are tracked in [the Context continuation](../tasks/rust-3.0/context-continuation-20261205.md) and [MemoryOS acceptance matrix](../tasks/rust-3.0/memoryos-completion-20261205.md). Focused module tests do not establish whole-product acceptance.

## Rust 3.0: recall hints versus answer evidence

Use `memory_retrieval(action="recall", query="…")` for broad working context. A durable preference, instruction or decision can be useful here even without a literal query match. Automatic prompt assembly also retains that behavior.

Use `action="answer"` for a source-backed **extract**, not for a general reminder. After checking scope, session, validity, confidence and model visibility, Rust looks for a match in the visible record text, tags or topic:

- If the query names underscore identifiers, a record must match at least one complete identifier, case-insensitively. `notebook_marker` is not evidence for `orchard_marker` just because both end in `marker`.
- Otherwise, a matching lexical term or Chinese bigram is enough. Common question words are filtered. When there is no usable term, the fallback checks the literal query against the original visible fields, not the expanded full-text index.
- This check happens **before** result limiting, diversity selection and access counting. Rejected defaults do not consume the last result slot or gain an access from this answer lookup. They may still appear separately in ordinary prompt context.

**When large records fill the shortlist:** prompt assembly first tries the usual ten ranked records. If none fits and the query is nonempty, it checks at most ten remaining candidates in stable score order from the same snapshot. It admits only the first query-supported record that fits with all of its evidence, metadata and header. A nonempty primary package is never changed by this fallback. The token ceiling, scope filters, ordinary recall and stored records are not enlarged or truncated; only included records receive an access update.

For example, after correcting `orchard_marker` from orange to plum, a current answer cites the plum version and its evidence event IDs. With an explicit RFC 3339 `as_of`, the earlier version is eligible from its start up to, but not including, the correction instant. The correction instant belongs to the new version. This selects eligible records; it does not replay a complete historical database or reconstruct historical ranking statistics. Deleting the current record does not reinstate the previous version in a current answer.

**Reconfirming an unchanged fact:** when `memory_manager(action="remember")` receives the same explicit statement again (same source, scope, text, type, confidence, tags and topic), an open-ended native record keeps its ID, original start, version and access history. Each confirmation adds a dated evidence link. An `as_of` answer, recall or list before a later confirmation excludes its link and event ID. A matching fact from another source or private session is separate; an immediate confirmation cannot reopen an expired interval or change a future start.

Use `action="correct"` with the original ID to replace a fact, not repeated `remember` calls with changed content. The confirmation rule applies to new links, not retroactive reconstruction of old overwritten dates, inferred memories, or changes to a fact’s metadata. The append-only source events remain intact.

An unsupported query returns `grounded: false` and `sources: []`. A positive result means lexical support, not independent verification of truth, entailment or agreement between sources. Use broad recall to explore possible misspellings or paraphrases, then check the returned source and version.

[Hindsight](https://github.com/hindsightai/hindsight) and its [explanation of evidence and time](https://hindsight.ai/oss/blog/2026/07/13/inside-retain-agent-memory) are design references. The Rust implementation uses the existing local store and does not call Hindsight or introduce a graph service, embedding dependency or model request for this check.

To reproduce with isolated synthetic data, run the [native evidence tests](../ReverieCli-rs/crates/core/tests/memoryos_evidence.rs) and the [SDK loopback check](../scripts/verification/rust-memoryos-evidence-smoke.mjs) from the repository root:

```text
cargo test --manifest-path ReverieCli-rs/Cargo.toml --locked -p reverie-core --test memoryos_evidence
node scripts/verification/rust-memoryos-evidence-smoke.mjs <path-to-reverie-executable> <new-output-directory>
```

## Audit explicit Rust corrections without changing records

Run from the repository root:

```sh
cargo test --manifest-path ReverieCli-rs/Cargo.toml --locked -p reverie-core --test memoryos_correction_audit -- --test-threads=1
```

The test creates disposable synthetic projects. It checks ordinary answers and independently reconciles explicit correction versions against the read-only SQLite version and event records after restart. Eventless corrections do not gain fabricated evidence. After a hard delete, the deleted item is absent from the current, version and text-search tables; the existing tombstone prevents retrieval. Hard deletion here does not establish secure erasure of all independently retained events. This audit adds no stored metadata, public API, prompt content, or history replay, and requires no model or network call.

## Preserved Python 2.5.5 behavior

Reverie gives every project an isolated persistent memory database under the app data root:

```text
.reverie/projects/<portable-project-id>/memory/
├── events.jsonl
└── memory.sqlite3
```

The event log is append-only evidence. `memory.sqlite3` is the searchable structured layer. It uses SQLite WAL transactions and FTS5, so a committed memory is searchable immediately without a background embedding or extraction job. Existing `memory_items.json` records are imported automatically the first time the database opens.

## Memory model

The system supports the Memanto-style categories `instruction`, `fact`, `decision`, `goal`, `commitment`, `preference`, `relationship`, `context`, `event`, `learning`, `observation`, `artifact`, and `error`, plus Reverie's established workflow-specific categories.

Every record carries confidence, provenance, source, evidence event ids, version, validity interval, access history, tags, and optional topic metadata. Corrections create a new version. Explicit `supersedes` links close the previous record's validity interval. Likely contradictions are reported as conflicts and are never silently overwritten.

Common credentials and user-home identifiers are redacted before structured-memory persistence.

## Retrieval

Recall fuses these signals in one local query:

- SQLite FTS5/BM25 rank;
- identifier and CJK bigram token overlap;
- character n-gram similarity for spelling variation;
- exact phrase, type, scope, confidence, recency, decay, and access signals;
- MMR-style result diversification;
- optional type, scope, confidence, `as_of`, and `changed_since` filters.

Reverie injects a bounded retrieved memory package into each model request. The primary `codebase-retrieval` Context Engine tool also includes project memory for task and memory queries.

## Agent tools

- `memory_manager(action="remember", ...)` stores a durable typed record.
- `memory_retrieval(action="recall", query="...")` returns ranked evidence.
- `memory_retrieval(action="answer", query="...")` returns an extractive answer with source records.
- `memory_manager(action="conflicts")` lists unresolved contradictions.
- `memory_manager(action="correct", ...)` creates a corrected version.
- `memory_manager(action="status")` reports database, FTS5, isolation, and record state.

The system prompt directs the agent to recall proactively for continuation, previous decisions, preferences, and failed workflows, and to remember explicit durable information and verified reusable learnings. Current repository evidence always outranks stored memory.

## Design reference

This design was informed by [moorcheh-ai/memanto](https://github.com/moorcheh-ai/memanto), including its remember/recall/answer primitives, typed memory, provenance, temporal retrieval, conflict handling, and immediate-search principles. Memanto is MIT licensed. Reverie uses its own project-local implementation and does not require the Moorcheh service, Docker, a vector database, or an API key.

## View the last verified correction in the desktop app

After explicitly reading project memory, select **View last correction** on an active project memory. This uses the authorized snapshot already on screen. It shows at most one immediate predecessor, the stored before/after text and versions, and the verified effective time and correction-event time. Opening the view sends no new request and does not write to MemoryOS. Refreshing or switching projects clears the comparison.

“No recorded correction” and “The last correction couldn't be verified” are distinct. Unverified or excluded records and evidence are not shown in this view. This is not an arbitrary time comparison, historical transcript retrieval or a re-enabling of the experimental fallback.
