CREATE TABLE IF NOT EXISTS history_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS history_sources(id TEXT PRIMARY KEY, revision TEXT NOT NULL, digest TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS history_fragments(id TEXT PRIMARY KEY, session_id TEXT NOT NULL, payload TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS history_by_session ON history_fragments(session_id);
CREATE VIRTUAL TABLE IF NOT EXISTS history_fts USING fts5(id UNINDEXED, search_text, tokenize='unicode61');
