use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{ErrorKind, Read},
    sync::OnceLock,
};

const READ_ONLY_SCHEMA: u32 = 7;
const SEARCH_MAX_CANDIDATES: usize = 50_000;
const SEARCH_MAX_BYTES: usize = 64 * 1024 * 1024;
const SEARCH_TOO_BROAD: &str = "Conversation search is too broad. Use a more specific phrase.";
const DOTTED_I_LOWER: &str = "i\u{307}";
const SEARCH_FTS_SQL: &str = "SELECT c.id,c.name,m.sequence,m.rowid,c.metadata FROM message_search f JOIN messages m ON m.rowid=f.rowid JOIN conversations c ON c.id=m.session_id WHERE c.deleted=0 AND message_search MATCH ? ORDER BY c.updated_at DESC,m.sequence DESC,c.id LIMIT ?2";
const SEARCH_VARIANTS_SQL: &str = "SELECT c.id,c.name,m.sequence,m.rowid,c.metadata FROM messages m JOIN conversations c ON c.id=m.session_id WHERE c.deleted=0 AND EXISTS (SELECT 1 FROM json_each(?1) p WHERE m.payload LIKE p.value ESCAPE '\\') ORDER BY c.updated_at DESC,m.sequence DESC,c.id LIMIT ?2";

fn like_literal(encoded: &str) -> String {
    format!(
        "%{}%",
        encoded
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

// SQLite trigram folding cannot represent Rust's one-to-two lowercase
// mapping for U+0130. A stable ASCII run is still a necessary substring
// of either spelling. Exclude i and k: they can come from non-ASCII
// characters under Rust lowercase (U+0130 and U+212A).
fn dotted_i_anchor(folded: &str) -> Option<&str> {
    folded
        .split(DOTTED_I_LOWER)
        .flat_map(|part| {
            part.split(|ch: char| {
                !(ch.is_ascii_lowercase() || ch.is_ascii_digit()) || matches!(ch, 'i' | 'k')
            })
        })
        .filter(|part| part.len() >= 3)
        .max_by_key(|part| part.len())
}

// SQLite LIKE folds ASCII only. For a one/two-character cased Unicode
// query, bind a bounded union of case spellings before the existing exact
// visible-text check. Reverse lowercase pairs also preserve titlecase.
fn short_unicode_patterns(query: &str) -> Result<Vec<String>> {
    static REVERSE: OnceLock<BTreeMap<char, Vec<char>>> = OnceLock::new();
    let pairs = REVERSE.get_or_init(|| {
        let mut pairs: BTreeMap<char, Vec<char>> = BTreeMap::new();
        for source in (0..=char::MAX as u32).filter_map(char::from_u32) {
            let mut folded = source.to_lowercase();
            if let (Some(letter), None) = (folded.next(), folded.next())
                && source != letter
            {
                pairs.entry(letter).or_default().push(source);
            }
        }
        pairs
    });
    let mut words = vec![String::new()];
    for source in query.chars() {
        let lower = source.to_lowercase().to_string();
        let mut options = BTreeSet::from([source.to_string(), lower.clone()]);
        let mut letters = lower.chars();
        if let (Some(letter), None) = (letters.next(), letters.next()) {
            if let Some(mapped) = pairs.get(&letter) {
                options.extend(mapped.iter().map(char::to_string));
            }
            // Greek capital sigma can lowercase to final sigma in context.
            if letter == 'ς' {
                options.insert("Σ".into());
            }
        }
        if words.len().saturating_mul(options.len()) > 64 {
            return Err(SEARCH_TOO_BROAD.into());
        }
        words = words
            .iter()
            .flat_map(|prefix| options.iter().map(move |word| format!("{prefix}{word}")))
            .collect();
    }
    words
        .into_iter()
        .map(|word| {
            let json = serde_json::to_string(&word)?;
            Ok(like_literal(&json[1..json.len() - 1]))
        })
        .collect()
}

fn matching_search_text<'a>(message: &'a Value, folded_query: &str) -> Option<&'a str> {
    let contains = |text: &str| text.to_lowercase().contains(folded_query);
    let content = message.get("content")?;
    if let Some(text) = content.as_str() {
        return contains(text).then_some(text);
    }
    content.as_array()?.iter().find_map(|part| {
        if !matches!(
            part["type"].as_str(),
            Some("text" | "input_text" | "output_text")
        ) {
            return None;
        }
        let text = part["text"].as_str()?;
        contains(text).then_some(text)
    })
}
const HISTORY_NEEDS_OPEN: &str =
    "Open this project's conversation history normally before querying an older database.";

impl SessionStore {
    /// A closed legacy export must fail before SQLite can create WAL sidecars.
    /// If a WAL exists, only SQLite can tell which schema the active snapshot uses.
    pub(crate) fn check_closed_export_schema(database: &Path) -> Result<()> {
        match fs::symlink_metadata(database) {
            Ok(metadata) if metadata.file_type().is_file() => {}
            Ok(_) => return Err("Export requires the original conversation database.".into()),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        }

        let mut wal = database.as_os_str().to_os_string();
        wal.push("-wal");
        let wal_present = || -> Result<bool> {
            match fs::symlink_metadata(&wal) {
                Ok(metadata) if metadata.file_type().is_file() => Ok(true),
                Ok(_) => Err("Export requires an original SQLite write-ahead log.".into()),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
                Err(error) => Err(error.into()),
            }
        };
        if wal_present()? {
            return Ok(());
        }

        let mut header = [0; 100];
        fs::File::open(database)?.read_exact(&mut header)?;
        if &header[..16] != b"SQLite format 3\0" {
            return Err("Export requires a valid SQLite conversation database header.".into());
        }
        let version = u32::from_be_bytes(header[60..64].try_into()?);
        if version != READ_ONLY_SCHEMA && !wal_present()? {
            return Err(HISTORY_NEEDS_OPEN.into());
        }
        Ok(())
    }

    pub(crate) fn open_read_only_scope(base: &Path, scope: Value) -> Result<Option<Self>> {
        let base = match base.canonicalize() {
            Ok(base) => base,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let database_path = base.join("conversations.sqlite3");
        match database_path.symlink_metadata() {
            Ok(info) if info.file_type().is_file() => {}
            Ok(_) => {
                return Err(
                    "A read-only session query requires the original conversation database.".into(),
                );
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let db = Connection::open_with_flags(&database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(3))?;
        let version: u32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version != READ_ONLY_SCHEMA {
            return Err(HISTORY_NEEDS_OPEN.into());
        }
        Ok(Some(Self {
            db,
            database_path,
            base,
            scope,
        }))
    }

    /// Inspect saved settings without loading transcript messages or migrating the database.
    pub(crate) fn scoped_runtime_snapshot(&self, id: &str) -> Result<Option<Value>> {
        validate_id(id)?;
        let metadata: String = self
            .db
            .query_row(
                "SELECT metadata FROM conversations WHERE id=? AND deleted=0",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or("Conversation not found in the requested scope.")?;
        let metadata: Value = serde_json::from_str(&metadata)?;
        self.require_transcript_owner(&metadata)?;
        Ok(metadata.get("runtime_config").cloned())
    }

    fn search_owner(&self, metadata: &Value) -> Option<&'static str> {
        self.owner_provenance(metadata, crate::support_actions::images::same_path)
    }

    // The store's already selected database is the owner boundary for old rows
    // without owner metadata. Explicit contradictory row owners never inherit it.
    pub(super) fn owner_provenance(
        &self,
        metadata: &Value,
        same_project: impl FnOnce(&Path, &Path) -> bool,
    ) -> Option<&'static str> {
        let metadata = metadata.as_object()?;
        let field = |key| match metadata.get(key) {
            None | Some(Value::Null) => Some(None),
            Some(Value::String(value)) => Some((!value.is_empty()).then_some(value.as_str())),
            _ => None,
        };
        let assistant = field("assistant_id")?;
        if self.scope["assistant_id"] == "aio" {
            return match assistant {
                Some("aio") => Some("metadata"),
                None => Some("database_scope"),
                _ => None,
            };
        }
        if assistant.is_some() {
            return None;
        }
        let identity = field("workspace_id")?;
        let path = field("workspace_path")?;
        if identity.is_some_and(|id| self.scope["workspace_id"] != id)
            || path.is_some_and(|path| {
                !same_project(
                    Path::new(path),
                    Path::new(self.scope["workspace_path"].as_str().unwrap_or_default()),
                )
            })
        {
            return None;
        }
        Some(if identity.is_some() || path.is_some() {
            "metadata"
        } else {
            "database_scope"
        })
    }

    pub(crate) fn search_sessions(
        &self,
        query: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Value>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        // The historical trigram index covers serialized JSON. Use an
        // escaped literal as a candidate filter, never as proof of a match.
        let json_query = serde_json::to_string(query)?;
        let encoded = &json_query[1..json_query.len() - 1];
        let folded = query.to_lowercase();
        let full_text = encoded.chars().count() >= 3;
        let (sql, pattern) = if folded.contains(DOTTED_I_LOWER) {
            if let Some(anchor) = dotted_i_anchor(&folded) {
                (SEARCH_FTS_SQL, format!("\"{anchor}\""))
            } else {
                // Both raw spellings contain a dotted-I marker. Reuse
                // the bounded LIKE path and verify the whole query below.
                (
                    SEARCH_VARIANTS_SQL,
                    serde_json::to_string(&[
                        like_literal("\u{130}"),
                        like_literal(DOTTED_I_LOWER),
                    ])?,
                )
            }
        } else if full_text {
            (
                SEARCH_FTS_SQL,
                format!("\"{}\"", encoded.replace('"', "\"\"")),
            )
        } else if !query.is_ascii()
            && query.chars().any(|c| {
                !c.is_ascii()
                    && (c.to_lowercase().next() != Some(c) || c.to_uppercase().next() != Some(c))
            })
        {
            (
                SEARCH_VARIANTS_SQL,
                serde_json::to_string(&short_unicode_patterns(query)?)?,
            )
        } else {
            (
                "SELECT c.id,c.name,m.sequence,m.rowid,c.metadata FROM messages m JOIN conversations c ON c.id=m.session_id WHERE c.deleted=0 AND m.payload LIKE ? ESCAPE '\\' ORDER BY c.updated_at DESC,m.sequence DESC,c.id LIMIT ?2",
                like_literal(encoded),
            )
        };
        let mut statement = self.db.prepare(sql)?;
        let candidate_limit = (SEARCH_MAX_CANDIDATES + 1) as i64;
        let mut rows = statement.query(params![pattern, candidate_limit])?;
        // Retrieve a single payload after confirming scope. Keeping payloads
        // out of the ordered candidate projection also keeps its sort small.
        let mut read = self
            .db
            .prepare("SELECT payload FROM messages WHERE rowid=?")?;
        let (mut candidates, mut remaining_bytes) = (0, SEARCH_MAX_BYTES);
        let mut skipped = 0;
        let mut results = Vec::new();
        while let Some(row) = rows.next()? {
            if candidates == SEARCH_MAX_CANDIDATES {
                return Err(SEARCH_TOO_BROAD.into());
            }
            candidates += 1;
            let record: &str = row.get_ref(4)?.as_str()?;
            remaining_bytes = remaining_bytes
                .checked_sub(record.len())
                .ok_or(SEARCH_TOO_BROAD)?;
            let metadata = serde_json::from_str(record)?;
            let Some(provenance) = self.search_owner(&metadata) else {
                continue;
            };
            // An old AiO row may inherit its database scope only if it has no
            // conflicting project owner. Filter before offset and preview.
            if self.scope["assistant_id"] == "aio"
                && provenance == "database_scope"
                && self.require_transcript_owner(&metadata).is_err()
            {
                continue;
            }
            let mut payload = read.query([row.get::<_, i64>(3)?])?;
            let stored = payload
                .next()?
                .ok_or("Conversation search row is missing.")?;
            let encoded = stored.get_ref(0)?.as_str()?;
            remaining_bytes = remaining_bytes
                .checked_sub(encoded.len())
                .ok_or(SEARCH_TOO_BROAD)?;
            let message: Value = serde_json::from_str(encoded)?;
            let Some(content) = matching_search_text(&message, &folded) else {
                continue;
            };
            if skipped < offset.max(0) {
                skipped += 1;
                continue;
            }
            let text: String = content.chars().take(300).collect();
            results.push(json!({
                "session_id":row.get::<_,String>(0)?,
                "session_name":row.get::<_,String>(1)?,
                "message_index":row.get::<_,i64>(2)?,
                "preview":text,"text":text,"owner_provenance":provenance,
            }));
            if results.len() >= limit.clamp(1, 200) as usize {
                break;
            }
        }
        Ok(results)
    }

    pub(crate) fn verify_computer_image_run(&self, receipt: &Value) -> Result<()> {
        let session = receipt["session_id"]
            .as_str()
            .ok_or("Image session is missing.")?;
        let run = receipt["run_id"].as_str().ok_or("Image run is missing.")?;
        validate_id(session)?;
        validate_id(run)?;
        let (metadata, execution_root, request, state): (String, String, String, String) = self.db.query_row(
            "SELECT c.metadata,t.execution_root,t.request,t.state FROM task_runs t JOIN conversations c ON c.id=t.session_id WHERE c.deleted=0 AND c.id=? AND t.id=?",
            params![session, run],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        ).optional()?.ok_or("Computer Use image has unverifiable session/run provenance.")?;
        if self
            .search_owner(&serde_json::from_str(&metadata)?)
            .is_none()
        {
            return Err("Computer Use image belongs to another conversation owner.".into());
        }
        let request: Value = serde_json::from_str(&request)?;
        let same = crate::support_actions::images::same_path;
        if state == "queued"
            || request["_native_started"] != true
            || !receipt["execution_root"]
                .as_str()
                .is_some_and(|root| same(Path::new(root), Path::new(&execution_root)))
            || request["executionRoot"]
                .as_str()
                .is_some_and(|root| !same(Path::new(root), Path::new(&execution_root)))
        {
            return Err("Computer Use image has unverifiable native execution provenance.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../support_actions/search_tests.rs"]
mod search_tests;

#[cfg(test)]
mod visible_search_tests {
    use super::*;

    #[test]
    fn dotted_i_anchor_keeps_only_unambiguous_ascii_runs() {
        assert_eq!(dotted_i_anchor("i\u{307}stanbul"), Some("stanbul"));
        assert_eq!(
            dotted_i_anchor("longest-fixed123456i\u{307}ab"),
            Some("xed123456")
        );
        assert_eq!(dotted_i_anchor("i\u{307}ik"), None);
        assert_eq!(dotted_i_anchor(&DOTTED_I_LOWER.repeat(70)), None);
        let outside_ascii: BTreeSet<_> = (128..=char::MAX as u32)
            .filter_map(char::from_u32)
            .flat_map(char::to_lowercase)
            .filter(char::is_ascii)
            .collect();
        assert_eq!(outside_ascii, BTreeSet::from(['i', 'k']));
    }

    #[test]
    fn short_unicode_patterns_preserve_mixed_case_titlecase_and_literal_wildcards() -> Result<()> {
        let um = short_unicode_patterns("äö")?;
        for expected in ["%äö%", "%Äö%", "%äÖ%", "%ÄÖ%"] {
            assert!(um.iter().any(|pattern| pattern == expected), "{expected}");
        }
        for (query, expected) in [
            ("ǆ", "%ǅ%"),
            ("ß", "%ẞ%"),
            ("_ä", r"%\_Ä%"),
            ("ä%", r"%Ä\%%"),
        ] {
            assert!(
                short_unicode_patterns(query)?
                    .iter()
                    .any(|pattern| pattern == expected),
                "{query}"
            );
        }
        Ok(())
    }

    #[test]
    fn matches_text_not_transport_fields_or_nontext_parts() {
        let message = json!({
            "role": "metadata-marker",
            "content": [
                {"type":"image_url","image_url":{"url":"opaque-marker"},"text":"not text"},
                {"type":"text","text":"Visible ÄΩ and \"a quote\"."},
                {"type":"output_text","text":"Visible output"},
            ]
        });
        assert_eq!(matching_search_text(&message, "metadata-marker"), None);
        assert_eq!(matching_search_text(&message, "opaque-marker"), None);
        assert_eq!(matching_search_text(&message, "not text"), None);
        assert_eq!(matching_search_text(&message, "text"), None);
        assert_eq!(
            matching_search_text(&message, "äω"),
            Some("Visible ÄΩ and \"a quote\".")
        );
        assert_eq!(
            matching_search_text(&message, "visible output"),
            Some("Visible output")
        );
    }
}
