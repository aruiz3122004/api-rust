use crate::compression::{
    compress_body, decompress_body, CompressionError, DEFAULT_MAX_HISTORY_BODY_BYTES,
};
use crate::models::{
    AuthConfig, Collection, Environment, HistoryEntry, HistoryFilter, HistoryPage, KeyValue,
    NetworkTimings, Protocol, SavedRequest, UrlSuggestion,
};
use directories::ProjectDirs;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use thiserror::Error;
use tracing::debug;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("compression error: {0}")]
    Compression(#[from] CompressionError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not determine standard OS data directory")]
    NoDataDir,
    #[error("database lock poisoned")]
    LockPoisoned,
}

/// Thread-safe handle to the embedded SQLite database (`data.db`).
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    max_history_body_bytes: usize,
}

impl Database {
    /// Open or create `data.db` in the standard OS application data directory.
    pub fn open_default() -> Result<Self, DbError> {
        let proj_dirs =
            ProjectDirs::from("com", "apirust", "ApiRustClient").ok_or(DbError::NoDataDir)?;
        let data_dir = proj_dirs.data_local_dir();
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("data.db");
        Self::open_path(&db_path)
    }

    /// Return the default `data.db` path without opening it.
    pub fn default_path() -> Result<PathBuf, DbError> {
        let proj_dirs =
            ProjectDirs::from("com", "apirust", "ApiRustClient").ok_or(DbError::NoDataDir)?;
        Ok(proj_dirs.data_local_dir().join("data.db"))
    }

    /// Open or create SQLite database at a specific file path.
    pub fn open_path(path: impl AsRef<Path>) -> Result<Self, DbError> {
        if let Some(parent) = path.as_ref().parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// Open an in-memory SQLite database (useful for tests).
    pub fn open_in_memory() -> Result<Self, DbError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    pub fn with_max_history_body_bytes(mut self, max_bytes: usize) -> Self {
        self.max_history_body_bytes = max_bytes;
        self
    }

    fn init(conn: Connection) -> Result<Self, DbError> {
        // Mandatory SQLite optimizations from Architecture.md
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -16000;
            ",
        )?;

        Self::run_migrations(&conn)?;
        debug!("SQLite database initialized with WAL mode and FTS5");

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            max_history_body_bytes: DEFAULT_MAX_HISTORY_BODY_BYTES,
        })
    }

    fn run_migrations(conn: &Connection) -> Result<(), DbError> {
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS collections (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS environments (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                variables_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS requests (
                id TEXT PRIMARY KEY,
                collection_id TEXT REFERENCES collections(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                protocol TEXT NOT NULL,
                method TEXT NOT NULL,
                url TEXT NOT NULL,
                headers_json TEXT,
                auth_config_json TEXT,
                body_blob BLOB,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS history (
                id TEXT PRIMARY KEY,
                protocol TEXT NOT NULL,
                method TEXT NOT NULL,
                url TEXT NOT NULL,
                status_code INTEGER,
                duration_ms INTEGER,
                timings_json TEXT,
                response_size_bytes INTEGER,
                response_headers_json TEXT,
                response_body_zstd BLOB,
                executed_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_history_executed_at ON history(executed_at DESC);
            CREATE INDEX IF NOT EXISTS idx_history_method ON history(method);
            CREATE INDEX IF NOT EXISTS idx_history_status ON history(status_code);
            CREATE INDEX IF NOT EXISTS idx_requests_collection ON requests(collection_id);

            CREATE VIRTUAL TABLE IF NOT EXISTS history_fts USING fts5(
                url, method, protocol, content='history', content_rowid='rowid'
            );

            CREATE TRIGGER IF NOT EXISTS history_ai AFTER INSERT ON history BEGIN
                INSERT INTO history_fts(rowid, url, method, protocol)
                VALUES (new.rowid, new.url, new.method, new.protocol);
            END;

            CREATE TRIGGER IF NOT EXISTS history_ad AFTER DELETE ON history BEGIN
                INSERT INTO history_fts(history_fts, rowid, url, method, protocol)
                VALUES ('delete', old.rowid, old.url, old.method, old.protocol);
            END;

            CREATE TRIGGER IF NOT EXISTS history_au AFTER UPDATE ON history BEGIN
                INSERT INTO history_fts(history_fts, rowid, url, method, protocol)
                VALUES ('delete', old.rowid, old.url, old.method, old.protocol);
                INSERT INTO history_fts(rowid, url, method, protocol)
                VALUES (new.rowid, new.url, new.method, new.protocol);
            END;
            ",
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Collections CRUD
    // -------------------------------------------------------------------------

    pub fn upsert_collection(&self, collection: &Collection) -> Result<(), DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO collections (id, name, created_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name",
            params![collection.id, collection.name, collection.created_at],
        )?;
        Ok(())
    }

    pub fn list_collections(&self) -> Result<Vec<Collection>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, name, created_at FROM collections ORDER BY created_at DESC, name ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Collection {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    created_at: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_collection(&self, id: &str) -> Result<bool, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let affected = conn.execute("DELETE FROM collections WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    // -------------------------------------------------------------------------
    // Environments CRUD
    // -------------------------------------------------------------------------

    pub fn upsert_environment(&self, env: &Environment) -> Result<(), DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let variables_json = serde_json::to_string(&env.variables)?;
        conn.execute(
            "INSERT INTO environments (id, name, variables_json)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, variables_json = excluded.variables_json",
            params![env.id, env.name, variables_json],
        )?;
        Ok(())
    }

    pub fn list_environments(&self) -> Result<Vec<Environment>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut stmt =
            conn.prepare("SELECT id, name, variables_json FROM environments ORDER BY name ASC")?;
        let mut envs = Vec::new();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let vars_raw: String = row.get(2)?;
            let variables: BTreeMap<String, String> =
                serde_json::from_str(&vars_raw).unwrap_or_default();
            envs.push(Environment {
                id: row.get(0)?,
                name: row.get(1)?,
                variables,
            });
        }
        Ok(envs)
    }

    pub fn delete_environment(&self, id: &str) -> Result<bool, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let affected = conn.execute("DELETE FROM environments WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    // -------------------------------------------------------------------------
    // Saved Requests CRUD
    // -------------------------------------------------------------------------

    pub fn upsert_request(&self, req: &SavedRequest) -> Result<(), DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let headers_json = serde_json::to_string(&req.headers)?;
        let auth_config_json = serde_json::to_string(&req.auth_config)?;
        conn.execute(
            "INSERT INTO requests
                (id, collection_id, name, protocol, method, url, headers_json, auth_config_json, body_blob, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                collection_id = excluded.collection_id,
                name = excluded.name,
                protocol = excluded.protocol,
                method = excluded.method,
                url = excluded.url,
                headers_json = excluded.headers_json,
                auth_config_json = excluded.auth_config_json,
                body_blob = excluded.body_blob,
                updated_at = excluded.updated_at",
            params![
                req.id,
                req.collection_id,
                req.name,
                req.protocol.as_str(),
                req.method,
                req.url,
                headers_json,
                auth_config_json,
                req.body.as_deref(),
                req.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_requests(
        &self,
        collection_id: Option<&str>,
    ) -> Result<Vec<SavedRequest>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut results = Vec::new();
        if let Some(cid) = collection_id {
            let mut stmt = conn.prepare(
                "SELECT id, collection_id, name, protocol, method, url, headers_json, auth_config_json, body_blob, updated_at
                 FROM requests WHERE collection_id = ?1 ORDER BY updated_at DESC",
            )?;
            let mut rows = stmt.query(params![cid])?;
            while let Some(row) = rows.next()? {
                results.push(Self::row_to_saved_request(row)?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, collection_id, name, protocol, method, url, headers_json, auth_config_json, body_blob, updated_at
                 FROM requests ORDER BY updated_at DESC",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                results.push(Self::row_to_saved_request(row)?);
            }
        }
        Ok(results)
    }

    pub fn get_request(&self, id: &str) -> Result<Option<SavedRequest>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, collection_id, name, protocol, method, url, headers_json, auth_config_json, body_blob, updated_at
             FROM requests WHERE id = ?1",
        )?;
        let row = stmt
            .query_row(params![id], |r| Ok(Self::row_to_saved_request(r)))
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn delete_request(&self, id: &str) -> Result<bool, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let affected = conn.execute("DELETE FROM requests WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    fn row_to_saved_request(row: &rusqlite::Row<'_>) -> Result<SavedRequest, DbError> {
        let protocol_str: String = row.get(3)?;
        let headers_raw: Option<String> = row.get(6)?;
        let auth_raw: Option<String> = row.get(7)?;
        let headers: Vec<KeyValue> = headers_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let auth_config: AuthConfig = auth_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();

        Ok(SavedRequest {
            id: row.get(0)?,
            collection_id: row.get(1)?,
            name: row.get(2)?,
            protocol: Protocol::from_str_lossy(&protocol_str),
            method: row.get(4)?,
            url: row.get(5)?,
            headers,
            auth_config,
            body: row.get(8)?,
            updated_at: row.get(9)?,
        })
    }

    // -------------------------------------------------------------------------
    // History CRUD, Pagination, Filters, FTS5 Autocomplete & Zstd
    // -------------------------------------------------------------------------

    pub fn insert_history(&self, entry: &HistoryEntry) -> Result<(), DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let timings_json = entry
            .timings
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let response_headers_json = serde_json::to_string(&entry.response_headers)?;
        let compressed_body = entry
            .response_body
            .as_deref()
            .map(|b| compress_body(b, self.max_history_body_bytes))
            .transpose()?;

        conn.execute(
            "INSERT OR REPLACE INTO history
                (id, protocol, method, url, status_code, duration_ms, timings_json, response_size_bytes, response_headers_json, response_body_zstd, executed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                entry.id,
                entry.protocol.as_str(),
                entry.method,
                entry.url,
                entry.status_code,
                entry.duration_ms,
                timings_json,
                entry.response_size_bytes,
                response_headers_json,
                compressed_body.as_deref(),
                entry.executed_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_history_entry(&self, id: &str) -> Result<Option<HistoryEntry>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, protocol, method, url, status_code, duration_ms, timings_json,
                    response_size_bytes, response_headers_json, response_body_zstd, executed_at
             FROM history WHERE id = ?1",
        )?;
        let row = stmt
            .query_row(params![id], |r| Ok(Self::row_to_history_entry(r)))
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    /// Paginated, filterable history query (default 20 rows per page).
    pub fn query_history(&self, filter: &HistoryFilter) -> Result<HistoryPage, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let page_size = if filter.page_size == 0 {
            20
        } else {
            filter.page_size
        };
        let offset = filter.page.saturating_mul(page_size);

        let mut where_clauses: Vec<String> = Vec::new();
        let mut bind_values: Vec<rusqlite::types::Value> = Vec::new();

        if let Some(ref search) = filter.search {
            let trimmed = search.trim();
            if !trimmed.is_empty() {
                let fts_query = build_fts_query(trimmed);
                where_clauses.push(
                    "h.rowid IN (SELECT rowid FROM history_fts WHERE history_fts MATCH ?)"
                        .to_string(),
                );
                bind_values.push(rusqlite::types::Value::Text(fts_query));
            }
        }
        if let Some(ref method) = filter.method {
            if !method.trim().is_empty() {
                where_clauses.push("h.method = ?".to_string());
                bind_values.push(rusqlite::types::Value::Text(method.to_ascii_uppercase()));
            }
        }
        if let Some(protocol) = filter.protocol {
            where_clauses.push("h.protocol = ?".to_string());
            bind_values.push(rusqlite::types::Value::Text(protocol.as_str().to_string()));
        }
        if let Some(min_s) = filter.status_min {
            where_clauses.push("h.status_code >= ?".to_string());
            bind_values.push(rusqlite::types::Value::Integer(min_s as i64));
        }
        if let Some(max_s) = filter.status_max {
            where_clauses.push("h.status_code <= ?".to_string());
            bind_values.push(rusqlite::types::Value::Integer(max_s as i64));
        }
        if let Some(from_ts) = filter.from_ts {
            where_clauses.push("h.executed_at >= ?".to_string());
            bind_values.push(rusqlite::types::Value::Integer(from_ts));
        }
        if let Some(to_ts) = filter.to_ts {
            where_clauses.push("h.executed_at <= ?".to_string());
            bind_values.push(rusqlite::types::Value::Integer(to_ts));
        }

        let where_sql = if where_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_clauses.join(" AND "))
        };

        let count_sql = format!("SELECT COUNT(*) FROM history h {}", where_sql);
        let total_count: i64 = conn.query_row(
            &count_sql,
            rusqlite::params_from_iter(bind_values.iter()),
            |row| row.get(0),
        )?;

        let data_sql = format!(
            "SELECT h.id, h.protocol, h.method, h.url, h.status_code, h.duration_ms,
                    h.timings_json, h.response_size_bytes, h.response_headers_json,
                    h.response_body_zstd, h.executed_at
             FROM history h
             {}
             ORDER BY h.executed_at DESC
             LIMIT ? OFFSET ?",
            where_sql
        );

        let mut page_binds = bind_values;
        page_binds.push(rusqlite::types::Value::Integer(page_size as i64));
        page_binds.push(rusqlite::types::Value::Integer(offset as i64));

        let mut stmt = conn.prepare(&data_sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(page_binds.iter()))?;
        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            items.push(Self::row_to_history_entry(row)?);
        }

        Ok(HistoryPage {
            items,
            total_count: total_count.max(0) as usize,
            page: filter.page,
            page_size,
        })
    }

    /// Instant URL autocomplete backed by SQLite FTS5 (< 2 ms).
    pub fn autocomplete_urls(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<UrlSuggestion>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let limit = limit.clamp(1, 50) as i64;
        let trimmed = prefix.trim();

        let mut suggestions = Vec::new();
        if trimmed.is_empty() {
            let mut stmt = conn.prepare(
                "SELECT url, method, protocol, status_code
                 FROM history
                 GROUP BY url, method, protocol
                 ORDER BY MAX(executed_at) DESC
                 LIMIT ?1",
            )?;
            let mut rows = stmt.query(params![limit])?;
            while let Some(row) = rows.next()? {
                let proto: String = row.get(2)?;
                suggestions.push(UrlSuggestion {
                    url: row.get(0)?,
                    method: row.get(1)?,
                    protocol: Protocol::from_str_lossy(&proto),
                    last_status: row.get(3)?,
                });
            }
        } else {
            let fts_query = build_fts_query(trimmed);
            let mut stmt = conn.prepare(
                "SELECT h.url, h.method, h.protocol, h.status_code
                 FROM history h
                 JOIN history_fts f ON h.rowid = f.rowid
                 WHERE history_fts MATCH ?1
                 GROUP BY h.url, h.method, h.protocol
                 ORDER BY MAX(h.executed_at) DESC
                 LIMIT ?2",
            )?;
            let mut rows = stmt.query(params![fts_query, limit])?;
            while let Some(row) = rows.next()? {
                let proto: String = row.get(2)?;
                suggestions.push(UrlSuggestion {
                    url: row.get(0)?,
                    method: row.get(1)?,
                    protocol: Protocol::from_str_lossy(&proto),
                    last_status: row.get(3)?,
                });
            }
        }

        Ok(suggestions)
    }

    /// Delete one or more history entries, returning the deleted rows so the UI can support Undo.
    pub fn delete_history_entries(&self, ids: &[String]) -> Result<Vec<HistoryEntry>, DbError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut deleted = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(entry) = self.get_history_entry(id)? {
                deleted.push(entry);
            }
        }

        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare("DELETE FROM history WHERE id = ?1")?;
            for id in ids {
                stmt.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Return every history entry ID across all pages (for global Select All).
    pub fn list_all_history_ids(&self) -> Result<Vec<String>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut stmt = conn.prepare("SELECT id FROM history ORDER BY executed_at DESC")?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Delete ALL history entries, returning them so the UI can support 10-second Undo.
    pub fn delete_all_history(&self) -> Result<Vec<HistoryEntry>, DbError> {
        let all_ids = self.list_all_history_ids()?;
        self.delete_history_entries(&all_ids)
    }

    fn row_to_history_entry(row: &rusqlite::Row<'_>) -> Result<HistoryEntry, DbError> {
        let protocol_str: String = row.get(1)?;
        let timings_raw: Option<String> = row.get(6)?;
        let headers_raw: Option<String> = row.get(8)?;
        let body_zstd: Option<Vec<u8>> = row.get(9)?;

        let timings: Option<NetworkTimings> = timings_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        let response_headers: Vec<KeyValue> = headers_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let response_body = body_zstd
            .as_deref()
            .map(decompress_body)
            .transpose()?;

        Ok(HistoryEntry {
            id: row.get(0)?,
            protocol: Protocol::from_str_lossy(&protocol_str),
            method: row.get(2)?,
            url: row.get(3)?,
            status_code: row.get(4)?,
            duration_ms: row.get(5)?,
            timings,
            response_size_bytes: row.get(7)?,
            response_headers,
            response_body,
            executed_at: row.get(10)?,
        })
    }
}

/// Sanitize arbitrary user input into a safe FTS5 prefix query.
fn build_fts_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"*", t.replace('"', "")))
        .collect();
    if tokens.is_empty() {
        "\"\"".to_string()
    } else {
        tokens.join(" AND ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ApiKeyLocation, AuthConfig};

    #[test]
    fn collections_requests_and_environments_crud() {
        let db = Database::open_in_memory().unwrap();

        let col = Collection {
            id: "col-1".into(),
            name: "Local API".into(),
            created_at: 1_700_000_000,
        };
        db.upsert_collection(&col).unwrap();
        assert_eq!(db.list_collections().unwrap().len(), 1);

        let req = SavedRequest {
            id: "req-1".into(),
            collection_id: Some("col-1".into()),
            name: "List Users".into(),
            protocol: Protocol::Http,
            method: "GET".into(),
            url: "http://localhost:8080/api/users".into(),
            headers: vec![KeyValue::new("Accept", "application/json")],
            auth_config: AuthConfig::ApiKey {
                header_or_query_name: "X-API-Key".into(),
                location: ApiKeyLocation::Header,
                secret_ref: "keyring_ref_local_api".into(),
            },
            body: None,
            updated_at: 1_700_000_100,
        };
        db.upsert_request(&req).unwrap();
        let loaded = db.get_request("req-1").unwrap().unwrap();
        assert_eq!(loaded.url, req.url);
        assert_eq!(loaded.auth_config, req.auth_config);

        let mut vars = BTreeMap::new();
        vars.insert("base_url".into(), "http://localhost:8080".into());
        let env = Environment {
            id: "env-dev".into(),
            name: "Development".into(),
            variables: vars,
        };
        db.upsert_environment(&env).unwrap();
        assert_eq!(db.list_environments().unwrap().len(), 1);

        // Cascade delete on collection removes its requests
        assert!(db.delete_collection("col-1").unwrap());
        assert!(db.get_request("req-1").unwrap().is_none());
    }

    #[test]
    fn history_fts5_pagination_zstd_and_undo() {
        let db = Database::open_in_memory().unwrap();

        for i in 0..35 {
            let entry = HistoryEntry {
                id: format!("hist-{}", i),
                protocol: Protocol::Http,
                method: if i % 2 == 0 { "GET" } else { "POST" }.into(),
                url: format!("http://localhost:3000/v1/orders/{}", i),
                status_code: Some(if i % 5 == 0 { 500 } else { 200 }),
                duration_ms: Some(42 + i as i64),
                timings: Some(NetworkTimings {
                    dns_ms: 1.0,
                    tcp_ms: 2.0,
                    tls_ms: 0.0,
                    ttfb_ms: 30.0,
                    download_ms: 9.0,
                    total_ms: 42.0,
                }),
                response_size_bytes: Some(128),
                response_headers: vec![KeyValue::new("content-type", "application/json")],
                response_body: Some(format!(r#"{{"order_id":{}}}"#, i).into_bytes()),
                executed_at: 1_700_000_000 + i as i64,
            };
            db.insert_history(&entry).unwrap();
        }

        // Page 0 (30 items) & Page 1 (5 items)
        let page0 = db
            .query_history(&HistoryFilter::with_default_pagination())
            .unwrap();
        assert_eq!(page0.total_count, 35);
        assert_eq!(page0.items.len(), 30);

        let mut filter1 = HistoryFilter::with_default_pagination();
        filter1.page = 1;
        let page1 = db.query_history(&filter1).unwrap();
        assert_eq!(page1.items.len(), 5);

        // Filter by method + status
        let mut err_filter = HistoryFilter::with_default_pagination();
        err_filter.status_min = Some(500);
        let errs = db.query_history(&err_filter).unwrap();
        assert_eq!(errs.total_count, 7);

        // FTS5 autocomplete
        let suggestions = db.autocomplete_urls("orders", 10).unwrap();
        assert_eq!(suggestions.len(), 10);

        // Bulk delete & undo restore
        let deleted = db
            .delete_history_entries(&["hist-0".into(), "hist-1".into()])
            .unwrap();
        assert_eq!(deleted.len(), 2);
        assert_eq!(
            db.query_history(&HistoryFilter::with_default_pagination())
                .unwrap()
                .total_count,
            33
        );
        for item in &deleted {
            db.insert_history(item).unwrap();
        }
        assert_eq!(
            db.query_history(&HistoryFilter::with_default_pagination())
                .unwrap()
                .total_count,
            35
        );
    }
}
