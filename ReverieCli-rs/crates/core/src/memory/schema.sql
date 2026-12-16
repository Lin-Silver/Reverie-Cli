CREATE TABLE memory_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE memories (
    id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, scope TEXT NOT NULL,
    memory_type TEXT NOT NULL, status TEXT NOT NULL, content TEXT NOT NULL,
    tags TEXT NOT NULL, confidence REAL NOT NULL, updated_at TEXT NOT NULL,
    payload TEXT NOT NULL
);
CREATE INDEX idx_memories_status_updated ON memories(status, updated_at DESC);
CREATE INDEX idx_memories_fingerprint ON memories(fingerprint);
CREATE VIRTUAL TABLE memory_fts USING fts5(id UNINDEXED, search_text, tokenize='unicode61');
CREATE TABLE memory_history (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    revision INTEGER NOT NULL, id TEXT NOT NULL, operation TEXT NOT NULL, payload TEXT NOT NULL
);
CREATE TABLE memory_tombstones (id TEXT PRIMARY KEY, deleted_at TEXT NOT NULL);
