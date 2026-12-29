//! SQLite + FTS5-backed browsing history store for macOS using the system `libsqlite3`.
//! Removes the legacy 5,000-entry JSON cap, eliminates full-file rewrites on every flush,
//! and provides instant FTS5 prefix search with a `LIKE` fallback for punctuation/URLs.

#[cfg(target_os = "macos")]
mod imp {
    use crate::storage::{normalize_bookmark_url, HistoryEntry};
    use std::collections::HashMap;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::Instant;
    use url::Url;

    #[repr(C)]
    struct Sqlite3 {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct Sqlite3Stmt {
        _private: [u8; 0],
    }

    const SQLITE_OK: c_int = 0;
    const SQLITE_ROW: c_int = 100;
    const SQLITE_DONE: c_int = 101;
    const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;
    const SQLITE_OPEN_CREATE: c_int = 0x0000_0004;
    const SQLITE_OPEN_FULLMUTEX: c_int = 0x0001_0000;
    // SQLITE_TRANSIENT == ((sqlite3_destructor_type)-1)
    fn sqlite_transient() -> Option<extern "C" fn(*mut c_void)> {
        unsafe { std::mem::transmute::<isize, Option<extern "C" fn(*mut c_void)>>(-1isize) }
    }

    #[link(name = "sqlite3")]
    extern "C" {
        fn sqlite3_open_v2(
            filename: *const c_char,
            pp_db: *mut *mut Sqlite3,
            flags: c_int,
            z_vfs: *const c_char,
        ) -> c_int;
        fn sqlite3_close(db: *mut Sqlite3) -> c_int;
        fn sqlite3_exec(
            db: *mut Sqlite3,
            sql: *const c_char,
            callback: Option<extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int>,
            arg: *mut c_void,
            errmsg: *mut *mut c_char,
        ) -> c_int;
        fn sqlite3_free(ptr: *mut c_void);
        fn sqlite3_prepare_v2(
            db: *mut Sqlite3,
            z_sql: *const c_char,
            n_byte: c_int,
            pp_stmt: *mut *mut Sqlite3Stmt,
            pz_tail: *mut *const c_char,
        ) -> c_int;
        fn sqlite3_bind_text(
            stmt: *mut Sqlite3Stmt,
            idx: c_int,
            val: *const c_char,
            n: c_int,
            destructor: Option<extern "C" fn(*mut c_void)>,
        ) -> c_int;
        fn sqlite3_bind_null(stmt: *mut Sqlite3Stmt, idx: c_int) -> c_int;
        fn sqlite3_bind_int64(stmt: *mut Sqlite3Stmt, idx: c_int, val: i64) -> c_int;
        fn sqlite3_step(stmt: *mut Sqlite3Stmt) -> c_int;
        fn sqlite3_reset(stmt: *mut Sqlite3Stmt) -> c_int;
        fn sqlite3_clear_bindings(stmt: *mut Sqlite3Stmt) -> c_int;
        fn sqlite3_column_text(stmt: *mut Sqlite3Stmt, col: c_int) -> *const u8;
        fn sqlite3_column_bytes(stmt: *mut Sqlite3Stmt, col: c_int) -> c_int;
        fn sqlite3_column_int64(stmt: *mut Sqlite3Stmt, col: c_int) -> i64;
        fn sqlite3_column_type(stmt: *mut Sqlite3Stmt, col: c_int) -> c_int;
        fn sqlite3_changes(db: *mut Sqlite3) -> c_int;
        fn sqlite3_finalize(stmt: *mut Sqlite3Stmt) -> c_int;
        fn sqlite3_errmsg(db: *mut Sqlite3) -> *const c_char;
        fn sqlite3_busy_timeout(db: *mut Sqlite3, ms: c_int) -> c_int;
    }

    const SQLITE_NULL: c_int = 5;
    const ALL_ENTRIES_DEFAULT_CAP: usize = 20_000;

    struct SqliteConn(*mut Sqlite3);

    unsafe impl Send for SqliteConn {}

    impl Drop for SqliteConn {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    sqlite3_close(self.0);
                }
            }
        }
    }

    struct Stmt(*mut Sqlite3Stmt);

    impl Drop for Stmt {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    sqlite3_finalize(self.0);
                }
            }
        }
    }

    impl SqliteConn {
        fn open(path: &Path) -> Result<Self, String> {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let c_path = CString::new(path.to_string_lossy().as_bytes())
                .map_err(|_| "Invalid SQLite path.".to_string())?;
            let mut db: *mut Sqlite3 = std::ptr::null_mut();
            let rc = unsafe {
                sqlite3_open_v2(
                    c_path.as_ptr(),
                    &mut db,
                    SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_FULLMUTEX,
                    std::ptr::null(),
                )
            };
            if rc != SQLITE_OK || db.is_null() {
                let msg = if !db.is_null() {
                    let s = unsafe { CStr::from_ptr(sqlite3_errmsg(db)) }
                        .to_string_lossy()
                        .to_string();
                    unsafe { sqlite3_close(db) };
                    s
                } else {
                    format!("sqlite3_open_v2 failed ({rc})")
                };
                return Err(msg);
            }
            unsafe {
                sqlite3_busy_timeout(db, 5000);
            }
            Ok(Self(db))
        }

        fn errmsg(&self) -> String {
            unsafe { CStr::from_ptr(sqlite3_errmsg(self.0)) }
                .to_string_lossy()
                .to_string()
        }

        fn exec(&self, sql: &str) -> Result<(), String> {
            let c_sql = CString::new(sql).map_err(|_| "Invalid SQL string.".to_string())?;
            let mut err_ptr: *mut c_char = std::ptr::null_mut();
            let rc = unsafe {
                sqlite3_exec(self.0, c_sql.as_ptr(), None, std::ptr::null_mut(), &mut err_ptr)
            };
            if rc != SQLITE_OK {
                let msg = if !err_ptr.is_null() {
                    let s = unsafe { CStr::from_ptr(err_ptr) }
                        .to_string_lossy()
                        .to_string();
                    unsafe { sqlite3_free(err_ptr as *mut c_void) };
                    s
                } else {
                    self.errmsg()
                };
                return Err(msg);
            }
            Ok(())
        }

        fn prepare(&self, sql: &str) -> Result<Stmt, String> {
            let c_sql = CString::new(sql).map_err(|_| "Invalid SQL statement.".to_string())?;
            let mut stmt: *mut Sqlite3Stmt = std::ptr::null_mut();
            let rc = unsafe {
                sqlite3_prepare_v2(
                    self.0,
                    c_sql.as_ptr(),
                    c_sql.as_bytes().len() as c_int,
                    &mut stmt,
                    std::ptr::null_mut(),
                )
            };
            if rc != SQLITE_OK || stmt.is_null() {
                return Err(self.errmsg());
            }
            Ok(Stmt(stmt))
        }

        fn changes(&self) -> usize {
            unsafe { sqlite3_changes(self.0).max(0) as usize }
        }
    }

    fn bind_text(stmt: &Stmt, idx: c_int, s: &str) {
        unsafe {
            sqlite3_bind_text(
                stmt.0,
                idx,
                s.as_ptr() as *const c_char,
                s.len() as c_int,
                sqlite_transient(),
            );
        }
    }

    fn bind_opt_text(stmt: &Stmt, idx: c_int, s: Option<&str>) {
        match s {
            Some(val) => bind_text(stmt, idx, val),
            None => unsafe {
                sqlite3_bind_null(stmt.0, idx);
            },
        }
    }

    fn col_string(stmt: &Stmt, col: c_int) -> String {
        unsafe {
            if sqlite3_column_type(stmt.0, col) == SQLITE_NULL {
                return String::new();
            }
            let ptr = sqlite3_column_text(stmt.0, col);
            let len = sqlite3_column_bytes(stmt.0, col).max(0) as usize;
            if ptr.is_null() || len == 0 {
                return String::new();
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            String::from_utf8_lossy(slice).to_string()
        }
    }

    fn col_opt_string(stmt: &Stmt, col: c_int) -> Option<String> {
        unsafe {
            if sqlite3_column_type(stmt.0, col) == SQLITE_NULL {
                return None;
            }
            let s = col_string(stmt, col);
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        }
    }

    fn row_to_entry(stmt: &Stmt) -> HistoryEntry {
        HistoryEntry {
            id: col_string(stmt, 0),
            url: col_string(stmt, 1),
            title: col_string(stmt, 2),
            favicon: col_opt_string(stmt, 3),
            visited_at: col_string(stmt, 4),
            visit_count: unsafe { sqlite3_column_int64(stmt.0, 5).max(1) as u32 },
        }
    }

    fn extract_host(raw_url: &str) -> String {
        Url::parse(raw_url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
            .unwrap_or_default()
    }

    fn build_fts_query(raw: &str) -> Option<String> {
        let mut tokens = Vec::new();
        for part in raw.split(|c: char| !c.is_alphanumeric()) {
            let clean = part.trim();
            if clean.is_empty() {
                continue;
            }
            tokens.push(format!("\"{clean}\"*"));
            if tokens.len() >= 8 {
                break;
            }
        }
        if tokens.is_empty() {
            None
        } else {
            Some(tokens.join(" AND "))
        }
    }

    const SCHEMA_SQL: &str = r#"
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA temp_store = MEMORY;
        PRAGMA foreign_keys = OFF;

        CREATE TABLE IF NOT EXISTS history_entries (
            id TEXT PRIMARY KEY,
            url TEXT NOT NULL,
            title TEXT NOT NULL,
            favicon TEXT,
            visited_at TEXT NOT NULL,
            visit_count INTEGER NOT NULL DEFAULT 1,
            host TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_history_visited_at ON history_entries(visited_at DESC);
        CREATE INDEX IF NOT EXISTS idx_history_url ON history_entries(url);
        CREATE INDEX IF NOT EXISTS idx_history_host ON history_entries(host);

        CREATE VIRTUAL TABLE IF NOT EXISTS history_fts USING fts5(
            title,
            url,
            content='history_entries',
            content_rowid='rowid',
            tokenize='unicode61'
        );

        CREATE TRIGGER IF NOT EXISTS history_ai AFTER INSERT ON history_entries BEGIN
            INSERT INTO history_fts(rowid, title, url) VALUES (new.rowid, new.title, new.url);
        END;
        CREATE TRIGGER IF NOT EXISTS history_ad AFTER DELETE ON history_entries BEGIN
            INSERT INTO history_fts(history_fts, rowid, title, url) VALUES('delete', old.rowid, old.title, old.url);
        END;
        CREATE TRIGGER IF NOT EXISTS history_au AFTER UPDATE ON history_entries BEGIN
            INSERT INTO history_fts(history_fts, rowid, title, url) VALUES('delete', old.rowid, old.title, old.url);
            INSERT INTO history_fts(rowid, title, url) VALUES (new.rowid, new.title, new.url);
        END;

        PRAGMA user_version = 1;
    "#;

    #[derive(Clone)]
    struct TabLastVisit {
        entry_id: String,
        url: String,
        title_was_fallback: bool,
        recorded_at: Instant,
    }

    fn is_fallback_title(raw_title: &str, parsed: &Url) -> bool {
        let t = raw_title.trim();
        if t.is_empty() {
            return true;
        }
        let host = parsed
            .host_str()
            .map(|h| h.strip_prefix("www.").unwrap_or(h))
            .unwrap_or("");
        t.eq_ignore_ascii_case(host)
            || t.eq_ignore_ascii_case(parsed.host_str().unwrap_or(""))
            || t.eq_ignore_ascii_case(parsed.as_str())
    }

    fn strip_fragment(raw: &str) -> &str {
        raw.split('#').next().unwrap_or(raw)
    }

    pub struct SqliteHistoryStore {
        conn: Mutex<SqliteConn>,
        tab_last_visit: Mutex<HashMap<String, TabLastVisit>>,
    }

    impl SqliteHistoryStore {
        pub fn new(data_dir: &Path) -> Self {
            let db_path = data_dir.join("history.db");
            let conn = SqliteConn::open(&db_path).expect("failed to open history.db");
            conn.exec(SCHEMA_SQL).expect("failed to initialize history.db schema");

            let legacy_json = data_dir.join("history.json");
            if legacy_json.is_file() && Self::count_rows(&conn) == 0 {
                if Self::migrate_from_json(&conn, &legacy_json).is_ok() {
                    let backup = data_dir.join("history.json.migrated.bak");
                    let _ = std::fs::rename(&legacy_json, &backup);
                }
            }

            Self {
                conn: Mutex::new(conn),
                tab_last_visit: Mutex::new(HashMap::new()),
            }
        }

        fn count_rows(conn: &SqliteConn) -> i64 {
            let Ok(stmt) = conn.prepare("SELECT COUNT(*) FROM history_entries;") else {
                return 0;
            };
            if unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                unsafe { sqlite3_column_int64(stmt.0, 0) }
            } else {
                0
            }
        }

        fn migrate_from_json(conn: &SqliteConn, json_path: &Path) -> Result<usize, String> {
            let raw = std::fs::read_to_string(json_path).map_err(|e| e.to_string())?;
            let entries: Vec<HistoryEntry> =
                serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            if entries.is_empty() {
                return Ok(0);
            }
            conn.exec("BEGIN IMMEDIATE;")?;
            let res = (|| -> Result<usize, String> {
                let stmt = conn.prepare(
                    "INSERT OR IGNORE INTO history_entries (id, url, title, favicon, visited_at, visit_count, host) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7);",
                )?;
                let mut inserted = 0usize;
                for e in &entries {
                    unsafe {
                        sqlite3_reset(stmt.0);
                        sqlite3_clear_bindings(stmt.0);
                    }
                    let host = extract_host(&e.url);
                    bind_text(&stmt, 1, &e.id);
                    bind_text(&stmt, 2, &e.url);
                    bind_text(&stmt, 3, &e.title);
                    bind_opt_text(&stmt, 4, e.favicon.as_deref());
                    bind_text(&stmt, 5, &e.visited_at);
                    unsafe { sqlite3_bind_int64(stmt.0, 6, i64::from(e.visit_count.max(1))) };
                    bind_text(&stmt, 7, &host);
                    if unsafe { sqlite3_step(stmt.0) } == SQLITE_DONE {
                        inserted += conn.changes();
                    }
                }
                Ok(inserted)
            })();
            match res {
                Ok(n) => {
                    conn.exec("COMMIT;")?;
                    Ok(n)
                }
                Err(e) => {
                    let _ = conn.exec("ROLLBACK;");
                    Err(e)
                }
            }
        }

        pub fn flush_now(&self) {
            // SQLite WAL commits synchronously on every write.
        }

        pub fn record_visit(
            &self,
            raw_url: &str,
            raw_title: &str,
            favicon: Option<String>,
        ) -> bool {
            self.record_visit_for_tab(None, raw_url, raw_title, favicon)
        }

        pub fn record_visit_for_tab(
            &self,
            tab_id: Option<&str>,
            raw_url: &str,
            raw_title: &str,
            favicon: Option<String>,
        ) -> bool {
            let Ok(parsed) = Url::parse(raw_url.trim()) else {
                return false;
            };
            if !matches!(parsed.scheme(), "http" | "https") {
                return false;
            }
            let clean_url = parsed.to_string();
            let host = parsed
                .host_str()
                .map(|h| h.to_ascii_lowercase())
                .unwrap_or_default();
            let fallback_title = is_fallback_title(raw_title, &parsed);
            let clean_title: String = {
                let t = raw_title.trim();
                if t.is_empty() {
                    parsed
                        .host_str()
                        .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                        .unwrap_or_else(|| clean_url.clone())
                } else {
                    t.chars().take(240).collect()
                }
            };
            let now = chrono::Utc::now();
            let now_rfc = now.to_rfc3339();
            let now_inst = Instant::now();

            let prev_tab = tab_id.and_then(|tid| {
                let mut map = self.tab_last_visit.lock().unwrap();
                map.retain(|_, v| v.recorded_at.elapsed().as_secs() < 600);
                map.get(tid).cloned()
            });

            let conn = self.conn.lock().unwrap();

            // 1. Redirect-chain collapse: replace intermediate hop on the same tab
            //    when it redirects within 4s (or 8s if the prior hop only had a fallback title).
            if let (Some(tid), Some(prev)) = (tab_id, prev_tab.as_ref()) {
                let elapsed_ms = now_inst.duration_since(prev.recorded_at).as_millis();
                let is_redirect_hop = prev.url != clean_url
                    && (elapsed_ms < 4_000 || (prev.title_was_fallback && elapsed_ms < 8_000));
                if is_redirect_hop {
                    if let Ok(stmt) = conn.prepare(
                        "UPDATE history_entries SET url = ?1, title = ?2, favicon = ?3, visited_at = ?4, host = ?5 WHERE id = ?6;",
                    ) {
                        bind_text(&stmt, 1, &clean_url);
                        bind_text(&stmt, 2, &clean_title);
                        bind_opt_text(&stmt, 3, favicon.as_deref());
                        bind_text(&stmt, 4, &now_rfc);
                        bind_text(&stmt, 5, &host);
                        bind_text(&stmt, 6, &prev.entry_id);
                        if unsafe { sqlite3_step(stmt.0) } == SQLITE_DONE && conn.changes() > 0 {
                            self.tab_last_visit.lock().unwrap().insert(
                                tid.to_string(),
                                TabLastVisit {
                                    entry_id: prev.entry_id.clone(),
                                    url: clean_url,
                                    title_was_fallback: fallback_title,
                                    recorded_at: now_inst,
                                },
                            );
                            return true;
                        }
                    }
                }
            }

            // 2. Rapid repeat / reload merging (same URL or same URL ignoring fragment within 180s),
            //    even if another tab recorded a visit in between.
            let base_no_frag = strip_fragment(&clean_url);
            let recent_same = conn
                .prepare(
                    "SELECT id, url, title, favicon, visited_at, visit_count \
                     FROM history_entries \
                     WHERE url = ?1 OR url LIKE ?2 \
                     ORDER BY visited_at DESC LIMIT 1;",
                )
                .ok()
                .and_then(|stmt| {
                    let frag_pat = format!("{base_no_frag}#%");
                    bind_text(&stmt, 1, &clean_url);
                    bind_text(&stmt, 2, &frag_pat);
                    if unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                        Some(row_to_entry(&stmt))
                    } else {
                        None
                    }
                });

            if let Some(existing) = recent_same {
                let is_exact_or_frag =
                    existing.url == clean_url || strip_fragment(&existing.url) == base_no_frag;
                let within_window = chrono::DateTime::parse_from_rfc3339(&existing.visited_at)
                    .map(|dt| (now - dt.with_timezone(&chrono::Utc)).num_seconds().abs() < 180)
                    .unwrap_or(false);
                if is_exact_or_frag && within_window {
                    let existing_fallback = Url::parse(&existing.url)
                        .map(|u| is_fallback_title(&existing.title, &u))
                        .unwrap_or(false);
                    let next_title = if !clean_title.is_empty()
                        && (!fallback_title || existing_fallback)
                    {
                        clean_title.clone()
                    } else {
                        existing.title.clone()
                    };
                    let next_fav = if favicon.is_some() && existing.favicon != favicon {
                        favicon.clone()
                    } else {
                        existing.favicon.clone()
                    };
                    if let Some(tid) = tab_id {
                        self.tab_last_visit.lock().unwrap().insert(
                            tid.to_string(),
                            TabLastVisit {
                                entry_id: existing.id.clone(),
                                url: clean_url.clone(),
                                title_was_fallback: fallback_title && existing_fallback,
                                recorded_at: now_inst,
                            },
                        );
                    }
                    if next_title == existing.title
                        && next_fav == existing.favicon
                        && existing.url == clean_url
                    {
                        return false;
                    }
                    if let Ok(stmt) = conn.prepare(
                        "UPDATE history_entries SET url = ?1, title = ?2, favicon = ?3, visited_at = ?4, host = ?5 WHERE id = ?6;",
                    ) {
                        bind_text(&stmt, 1, &clean_url);
                        bind_text(&stmt, 2, &next_title);
                        bind_opt_text(&stmt, 3, next_fav.as_deref());
                        bind_text(&stmt, 4, &now_rfc);
                        bind_text(&stmt, 5, &host);
                        bind_text(&stmt, 6, &existing.id);
                        let _ = unsafe { sqlite3_step(stmt.0) };
                        return true;
                    }
                    return false;
                }
            }

            let prev_count: i64 = conn
                .prepare("SELECT COALESCE(MAX(visit_count), 0) FROM history_entries WHERE url = ?1;")
                .ok()
                .map(|stmt| {
                    bind_text(&stmt, 1, &clean_url);
                    if unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                        unsafe { sqlite3_column_int64(stmt.0, 0) }
                    } else {
                        0
                    }
                })
                .unwrap_or(0);

            let id = uuid::Uuid::new_v4().to_string();
            let Ok(stmt) = conn.prepare(
                "INSERT INTO history_entries (id, url, title, favicon, visited_at, visit_count, host) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7);",
            ) else {
                return false;
            };
            bind_text(&stmt, 1, &id);
            bind_text(&stmt, 2, &clean_url);
            bind_text(&stmt, 3, &clean_title);
            bind_opt_text(&stmt, 4, favicon.as_deref());
            bind_text(&stmt, 5, &now_rfc);
            unsafe { sqlite3_bind_int64(stmt.0, 6, prev_count.saturating_add(1).max(1)) };
            bind_text(&stmt, 7, &host);
            let inserted = unsafe { sqlite3_step(stmt.0) == SQLITE_DONE };
            if inserted {
                if let Some(tid) = tab_id {
                    self.tab_last_visit.lock().unwrap().insert(
                        tid.to_string(),
                        TabLastVisit {
                            entry_id: id,
                            url: clean_url,
                            title_was_fallback: fallback_title,
                            recorded_at: now_inst,
                        },
                    );
                }
            }
            inserted
        }

        pub fn all_entries(&self) -> Vec<HistoryEntry> {
            self.query_page(None, None, 0, ALL_ENTRIES_DEFAULT_CAP).0
        }

        pub fn query(&self, search: Option<&str>, limit: usize) -> Vec<HistoryEntry> {
            self.query_page(search, None, 0, limit).0
        }

        pub fn export_entries(
            &self,
            search: Option<&str>,
            domain: Option<&str>,
        ) -> Vec<HistoryEntry> {
            self.query_page(search, domain, 0, 100_000).0
        }

        pub fn query_page(
            &self,
            search: Option<&str>,
            domain: Option<&str>,
            offset: usize,
            limit: usize,
        ) -> (Vec<HistoryEntry>, usize) {
            let cap = limit.clamp(1, 100_000) as i64;
            let off = offset as i64;
            let raw_q = search.unwrap_or("").trim();
            let raw_dom = domain
                .unwrap_or("")
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase();
            let has_dom = !raw_dom.is_empty();
            let sub_dom = format!("%.{raw_dom}");
            let conn = self.conn.lock().unwrap();

            if raw_q.is_empty() && !has_dom {
                let total: usize = conn
                    .prepare("SELECT COUNT(*) FROM history_entries;")
                    .ok()
                    .map(|stmt| {
                        if unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                            unsafe { sqlite3_column_int64(stmt.0, 0).max(0) as usize }
                        } else {
                            0
                        }
                    })
                    .unwrap_or(0);
                let mut out = Vec::new();
                if let Ok(stmt) = conn.prepare(
                    "SELECT id, url, title, favicon, visited_at, visit_count \
                     FROM history_entries ORDER BY visited_at DESC LIMIT ?1 OFFSET ?2;",
                ) {
                    unsafe {
                        sqlite3_bind_int64(stmt.0, 1, cap);
                        sqlite3_bind_int64(stmt.0, 2, off);
                    }
                    while unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                        out.push(row_to_entry(&stmt));
                    }
                }
                return (out, total);
            }

            if raw_q.is_empty() && has_dom {
                let total: usize = conn
                    .prepare(
                        "SELECT COUNT(*) FROM history_entries WHERE host = ?1 OR host LIKE ?2;",
                    )
                    .ok()
                    .map(|stmt| {
                        bind_text(&stmt, 1, &raw_dom);
                        bind_text(&stmt, 2, &sub_dom);
                        if unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                            unsafe { sqlite3_column_int64(stmt.0, 0).max(0) as usize }
                        } else {
                            0
                        }
                    })
                    .unwrap_or(0);
                let mut out = Vec::new();
                if let Ok(stmt) = conn.prepare(
                    "SELECT id, url, title, favicon, visited_at, visit_count \
                     FROM history_entries \
                     WHERE host = ?1 OR host LIKE ?2 \
                     ORDER BY visited_at DESC LIMIT ?3 OFFSET ?4;",
                ) {
                    bind_text(&stmt, 1, &raw_dom);
                    bind_text(&stmt, 2, &sub_dom);
                    unsafe {
                        sqlite3_bind_int64(stmt.0, 3, cap);
                        sqlite3_bind_int64(stmt.0, 4, off);
                    }
                    while unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                        out.push(row_to_entry(&stmt));
                    }
                }
                return (out, total);
            }

            // Use FTS5 prefix search when query is alphanumeric; fall back to LIKE for URLs/punctuation.
            let has_url_punct = raw_q.contains("://")
                || raw_q.contains('/')
                || raw_q.contains('.')
                || raw_q.contains('?')
                || raw_q.contains('&')
                || raw_q.contains('=');

            if !has_url_punct {
                if let Some(fts_q) = build_fts_query(raw_q) {
                    let count_sql = if has_dom {
                        "SELECT COUNT(*) FROM history_fts f \
                         JOIN history_entries h ON h.rowid = f.rowid \
                         WHERE history_fts MATCH ?1 AND (h.host = ?2 OR h.host LIKE ?3);"
                    } else {
                        "SELECT COUNT(*) FROM history_fts f \
                         JOIN history_entries h ON h.rowid = f.rowid \
                         WHERE history_fts MATCH ?1;"
                    };
                    let fts_total: usize = conn
                        .prepare(count_sql)
                        .ok()
                        .map(|stmt| {
                            bind_text(&stmt, 1, &fts_q);
                            if has_dom {
                                bind_text(&stmt, 2, &raw_dom);
                                bind_text(&stmt, 3, &sub_dom);
                            }
                            if unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                                unsafe { sqlite3_column_int64(stmt.0, 0).max(0) as usize }
                            } else {
                                0
                            }
                        })
                        .unwrap_or(0);
                    if fts_total > 0 {
                        let sel_sql = if has_dom {
                            "SELECT h.id, h.url, h.title, h.favicon, h.visited_at, h.visit_count \
                             FROM history_fts f \
                             JOIN history_entries h ON h.rowid = f.rowid \
                             WHERE history_fts MATCH ?1 AND (h.host = ?2 OR h.host LIKE ?3) \
                             ORDER BY h.visited_at DESC LIMIT ?4 OFFSET ?5;"
                        } else {
                            "SELECT h.id, h.url, h.title, h.favicon, h.visited_at, h.visit_count \
                             FROM history_fts f \
                             JOIN history_entries h ON h.rowid = f.rowid \
                             WHERE history_fts MATCH ?1 \
                             ORDER BY h.visited_at DESC LIMIT ?2 OFFSET ?3;"
                        };
                        let mut out = Vec::new();
                        if let Ok(stmt) = conn.prepare(sel_sql) {
                            bind_text(&stmt, 1, &fts_q);
                            if has_dom {
                                bind_text(&stmt, 2, &raw_dom);
                                bind_text(&stmt, 3, &sub_dom);
                                unsafe {
                                    sqlite3_bind_int64(stmt.0, 4, cap);
                                    sqlite3_bind_int64(stmt.0, 5, off);
                                }
                            } else {
                                unsafe {
                                    sqlite3_bind_int64(stmt.0, 2, cap);
                                    sqlite3_bind_int64(stmt.0, 3, off);
                                }
                            }
                            while unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                                out.push(row_to_entry(&stmt));
                            }
                        }
                        return (out, fts_total);
                    }
                }
            }

            let escaped = raw_q
                .to_ascii_lowercase()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pattern = format!("%{escaped}%");
            let count_sql = if has_dom {
                "SELECT COUNT(*) FROM history_entries \
                 WHERE (lower(title) LIKE ?1 ESCAPE '\\' OR lower(url) LIKE ?1 ESCAPE '\\') \
                 AND (host = ?2 OR host LIKE ?3);"
            } else {
                "SELECT COUNT(*) FROM history_entries \
                 WHERE lower(title) LIKE ?1 ESCAPE '\\' OR lower(url) LIKE ?1 ESCAPE '\\';"
            };
            let total: usize = conn
                .prepare(count_sql)
                .ok()
                .map(|stmt| {
                    bind_text(&stmt, 1, &pattern);
                    if has_dom {
                        bind_text(&stmt, 2, &raw_dom);
                        bind_text(&stmt, 3, &sub_dom);
                    }
                    if unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                        unsafe { sqlite3_column_int64(stmt.0, 0).max(0) as usize }
                    } else {
                        0
                    }
                })
                .unwrap_or(0);
            let sel_sql = if has_dom {
                "SELECT id, url, title, favicon, visited_at, visit_count \
                 FROM history_entries \
                 WHERE (lower(title) LIKE ?1 ESCAPE '\\' OR lower(url) LIKE ?1 ESCAPE '\\') \
                 AND (host = ?2 OR host LIKE ?3) \
                 ORDER BY visited_at DESC LIMIT ?4 OFFSET ?5;"
            } else {
                "SELECT id, url, title, favicon, visited_at, visit_count \
                 FROM history_entries \
                 WHERE lower(title) LIKE ?1 ESCAPE '\\' OR lower(url) LIKE ?1 ESCAPE '\\' \
                 ORDER BY visited_at DESC LIMIT ?2 OFFSET ?3;"
            };
            let mut out = Vec::new();
            if let Ok(stmt) = conn.prepare(sel_sql) {
                bind_text(&stmt, 1, &pattern);
                if has_dom {
                    bind_text(&stmt, 2, &raw_dom);
                    bind_text(&stmt, 3, &sub_dom);
                    unsafe {
                        sqlite3_bind_int64(stmt.0, 4, cap);
                        sqlite3_bind_int64(stmt.0, 5, off);
                    }
                } else {
                    unsafe {
                        sqlite3_bind_int64(stmt.0, 2, cap);
                        sqlite3_bind_int64(stmt.0, 3, off);
                    }
                }
                while unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                    out.push(row_to_entry(&stmt));
                }
            }
            (out, total)
        }

        pub fn delete(&self, id: &str) -> bool {
            !self.delete_many(&[id.to_string()]).is_empty()
        }

        pub fn delete_many(&self, ids: &[String]) -> Vec<HistoryEntry> {
            if ids.is_empty() {
                return Vec::new();
            }
            let conn = self.conn.lock().unwrap();
            let mut deleted = Vec::new();
            if conn.exec("BEGIN IMMEDIATE;").is_err() {
                return deleted;
            }
            if let (Ok(sel_stmt), Ok(del_stmt)) = (
                conn.prepare(
                    "SELECT id, url, title, favicon, visited_at, visit_count FROM history_entries WHERE id = ?1;",
                ),
                conn.prepare("DELETE FROM history_entries WHERE id = ?1;"),
            ) {
                for id in ids {
                    let clean = id.trim();
                    if clean.is_empty() {
                        continue;
                    }
                    unsafe {
                        sqlite3_reset(sel_stmt.0);
                        sqlite3_clear_bindings(sel_stmt.0);
                    }
                    bind_text(&sel_stmt, 1, clean);
                    if unsafe { sqlite3_step(sel_stmt.0) } == SQLITE_ROW {
                        deleted.push(row_to_entry(&sel_stmt));
                        unsafe {
                            sqlite3_reset(del_stmt.0);
                            sqlite3_clear_bindings(del_stmt.0);
                        }
                        bind_text(&del_stmt, 1, clean);
                        let _ = unsafe { sqlite3_step(del_stmt.0) };
                    }
                }
            }
            let _ = conn.exec("COMMIT;");
            deleted
        }

        pub fn delete_domain(&self, domain: &str) -> usize {
            self.delete_domain_returning(domain).len()
        }

        pub fn delete_domain_returning(&self, domain: &str) -> Vec<HistoryEntry> {
            let target = domain.trim().trim_start_matches('.').to_ascii_lowercase();
            if target.is_empty() {
                return Vec::new();
            }
            let sub_pattern = format!("%.{target}");
            let conn = self.conn.lock().unwrap();
            let mut deleted = Vec::new();
            if conn.exec("BEGIN IMMEDIATE;").is_err() {
                return deleted;
            }
            if let Ok(sel_stmt) = conn.prepare(
                "SELECT id, url, title, favicon, visited_at, visit_count \
                 FROM history_entries WHERE host = ?1 OR host LIKE ?2 ORDER BY visited_at DESC;",
            ) {
                bind_text(&sel_stmt, 1, &target);
                bind_text(&sel_stmt, 2, &sub_pattern);
                while unsafe { sqlite3_step(sel_stmt.0) } == SQLITE_ROW {
                    deleted.push(row_to_entry(&sel_stmt));
                }
            }
            if !deleted.is_empty() {
                if let Ok(del_stmt) = conn.prepare(
                    "DELETE FROM history_entries WHERE host = ?1 OR host LIKE ?2;",
                ) {
                    bind_text(&del_stmt, 1, &target);
                    bind_text(&del_stmt, 2, &sub_pattern);
                    let _ = unsafe { sqlite3_step(del_stmt.0) };
                }
            }
            let _ = conn.exec("COMMIT;");
            deleted
        }

        pub fn restore_entries(&self, entries: &[HistoryEntry]) -> usize {
            if entries.is_empty() {
                return 0;
            }
            let conn = self.conn.lock().unwrap();
            if conn.exec("BEGIN IMMEDIATE;").is_err() {
                return 0;
            }
            let mut restored = 0usize;
            if let Ok(stmt) = conn.prepare(
                "INSERT OR REPLACE INTO history_entries (id, url, title, favicon, visited_at, visit_count, host) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7);",
            ) {
                for e in entries {
                    if e.id.trim().is_empty() || e.url.trim().is_empty() {
                        continue;
                    }
                    let Ok(parsed) = Url::parse(e.url.trim()) else {
                        continue;
                    };
                    if !matches!(parsed.scheme(), "http" | "https") {
                        continue;
                    }
                    let host = parsed
                        .host_str()
                        .map(|h| h.to_ascii_lowercase())
                        .unwrap_or_default();
                    unsafe {
                        sqlite3_reset(stmt.0);
                        sqlite3_clear_bindings(stmt.0);
                    }
                    bind_text(&stmt, 1, e.id.trim());
                    bind_text(&stmt, 2, &parsed.to_string());
                    bind_text(&stmt, 3, &e.title);
                    bind_opt_text(&stmt, 4, e.favicon.as_deref());
                    bind_text(&stmt, 5, &e.visited_at);
                    unsafe { sqlite3_bind_int64(stmt.0, 6, i64::from(e.visit_count.max(1))) };
                    bind_text(&stmt, 7, &host);
                    if unsafe { sqlite3_step(stmt.0) } == SQLITE_DONE {
                        restored += 1;
                    }
                }
            }
            let _ = conn.exec("COMMIT;");
            restored
        }

        pub fn clear(&self, range: Option<&str>) {
            let cutoff = crate::storage::history_clear_cutoff_utc(range);
            let conn = self.conn.lock().unwrap();
            if let Some(since) = cutoff {
                let since_str = since.to_rfc3339();
                if let Ok(stmt) = conn.prepare("DELETE FROM history_entries WHERE visited_at >= ?1;") {
                    bind_text(&stmt, 1, &since_str);
                    let _ = unsafe { sqlite3_step(stmt.0) };
                }
            } else {
                let _ = conn.exec("DELETE FROM history_entries;");
            }
        }

        pub fn import_entries(&self, items: Vec<(String, String, u32, String)>) -> usize {
            if items.is_empty() {
                return 0;
            }
            let conn = self.conn.lock().unwrap();
            let mut existing = std::collections::HashSet::new();
            if let Ok(stmt) = conn.prepare("SELECT url FROM history_entries;") {
                while unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
                    existing.insert(normalize_bookmark_url(&col_string(&stmt, 0)));
                }
            }

            if conn.exec("BEGIN IMMEDIATE;").is_err() {
                return 0;
            }
            let mut added = 0usize;
            if let Ok(stmt) = conn.prepare(
                "INSERT INTO history_entries (id, url, title, favicon, visited_at, visit_count, host) \
                 VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6);",
            ) {
                for (raw_url, raw_title, visit_count, visited_at) in items {
                    let Ok(parsed) = Url::parse(raw_url.trim()) else {
                        continue;
                    };
                    if !matches!(parsed.scheme(), "http" | "https") {
                        continue;
                    }
                    let clean_url = parsed.to_string();
                    let norm = normalize_bookmark_url(&clean_url);
                    if !existing.insert(norm) {
                        continue;
                    }
                    let clean_title: String = {
                        let t = raw_title.trim();
                        if t.is_empty() {
                            parsed
                                .host_str()
                                .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                                .unwrap_or_else(|| clean_url.clone())
                        } else {
                            t.chars().take(240).collect()
                        }
                    };
                    let ts = if chrono::DateTime::parse_from_rfc3339(&visited_at).is_ok() {
                        visited_at
                    } else {
                        chrono::Utc::now().to_rfc3339()
                    };
                    let host = parsed
                        .host_str()
                        .map(|h| h.to_ascii_lowercase())
                        .unwrap_or_default();
                    let id = uuid::Uuid::new_v4().to_string();
                    unsafe {
                        sqlite3_reset(stmt.0);
                        sqlite3_clear_bindings(stmt.0);
                    }
                    bind_text(&stmt, 1, &id);
                    bind_text(&stmt, 2, &clean_url);
                    bind_text(&stmt, 3, &clean_title);
                    bind_text(&stmt, 4, &ts);
                    unsafe { sqlite3_bind_int64(stmt.0, 5, i64::from(visit_count.max(1))) };
                    bind_text(&stmt, 6, &host);
                    if unsafe { sqlite3_step(stmt.0) } == SQLITE_DONE {
                        added += 1;
                    }
                }
            }
            let _ = conn.exec("COMMIT;");
            added
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn temp_dir(label: &str) -> std::path::PathBuf {
            let dir = std::env::temp_dir().join(format!(
                "nav-hist-db-{label}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        #[test]
        fn migrates_legacy_history_json_and_backs_it_up() {
            let dir = temp_dir("migrate");
            let legacy = vec![HistoryEntry {
                id: "legacy-1".into(),
                url: "https://www.rust-lang.org/learn".into(),
                title: "Learn Rust".into(),
                favicon: Some("https://www.rust-lang.org/favicon.ico".into()),
                visited_at: "2026-12-01T10:00:00Z".into(),
                visit_count: 4,
            }];
            std::fs::write(
                dir.join("history.json"),
                serde_json::to_string(&legacy).unwrap(),
            )
            .unwrap();

            let store = SqliteHistoryStore::new(&dir);
            assert!(!dir.join("history.json").exists());
            assert!(dir.join("history.json.migrated.bak").exists());

            let all = store.all_entries();
            assert_eq!(all.len(), 1);
            assert_eq!(all[0].title, "Learn Rust");
            assert_eq!(all[0].visit_count, 4);

            // FTS5 prefix search works on migrated rows
            let hits = store.query(Some("lea"), 20);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id, "legacy-1");

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn fts_search_url_fallback_coalescing_delete_and_clear() {
            let dir = temp_dir("ops");
            let store = SqliteHistoryStore::new(&dir);

            assert!(store.record_visit("https://docs.rs/tokio", "docs.rs", None));
            // Same URL within 120s updates title in place (coalescing)
            assert!(store.record_visit("https://docs.rs/tokio", "Tokio Docs", None));
            assert!(!store.record_visit("https://docs.rs/tokio", "Tokio Docs", None));
            assert_eq!(store.all_entries().len(), 1);
            assert_eq!(store.all_entries()[0].title, "Tokio Docs");

            assert!(store.record_visit("https://sub.example.com/a/b?x=1", "Example Sub", None));
            assert!(store.record_visit("https://other.org/path", "Other Site", None));

            // FTS5 prefix query
            assert_eq!(store.query(Some("tok"), 10).len(), 1);
            // Punctuation URL fallback
            assert_eq!(store.query(Some("sub.example.com/a/b"), 10).len(), 1);

            // Domain delete catches subdomains
            assert_eq!(store.delete_domain("example.com"), 1);
            assert_eq!(store.all_entries().len(), 2);

            // Delete most recent entry (`other.org/path`), leaving `docs.rs/tokio`
            let first_id = store.all_entries()[0].id.clone();
            assert!(store.delete(&first_id));
            assert_eq!(store.all_entries().len(), 1);

            // Import deduplication (`docs.rs/tokio` already exists)
            let imported = store.import_entries(vec![
                (
                    "https://docs.rs/tokio".into(),
                    "Dup".into(),
                    5,
                    "2026-01-01T00:00:00Z".into(),
                ),
                (
                    "https://news.ycombinator.com/".into(),
                    "Hacker News".into(),
                    3,
                    "2020-01-01T00:00:00Z".into(),
                ),
            ]);
            assert_eq!(imported, 1);

            // Range clear removes only recent entries, keeps 2020 entry
            store.clear(Some("hour"));
            let left = store.all_entries();
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].title, "Hacker News");

            store.clear(Some("all"));
            assert!(store.all_entries().is_empty());

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn collapses_redirect_chain_merges_repeats_and_keeps_full_query() {
            let dir = temp_dir("dedup");
            let store = SqliteHistoryStore::new(&dir);

            // Redirect chain A -> B -> C on the same tab collapses into C
            assert!(store.record_visit_for_tab(
                Some("tab-1"),
                "https://open.spotify.com/",
                "open.spotify.com",
                None
            ));
            assert!(store.record_visit_for_tab(
                Some("tab-1"),
                "https://accounts.spotify.com/authorize?client_id=123",
                "accounts.spotify.com",
                None
            ));
            assert!(store.record_visit_for_tab(
                Some("tab-1"),
                "https://accounts.spotify.com/en/login?continue=abc",
                "Login - Spotify",
                None
            ));
            let after_chain = store.all_entries();
            assert_eq!(after_chain.len(), 1);
            assert_eq!(
                after_chain[0].url,
                "https://accounts.spotify.com/en/login?continue=abc"
            );
            assert_eq!(after_chain[0].title, "Login - Spotify");

            // Full YouTube watch URL with query string preserved verbatim on another tab
            assert!(store.record_visit_for_tab(
                Some("tab-2"),
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s",
                "YouTube Video",
                None
            ));
            assert_eq!(store.all_entries().len(), 2);

            // Interleaved repeat of Spotify login merges in place rather than duplicating
            assert!(!store.record_visit_for_tab(
                Some("tab-3"),
                "https://accounts.spotify.com/en/login?continue=abc",
                "accounts.spotify.com",
                None
            ));
            assert_eq!(store.all_entries().len(), 2);

            // Exact YouTube URL preserved
            assert!(store
                .all_entries()
                .iter()
                .any(|e| e.url == "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s"));

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn supports_pagination_domain_filter_undo_restore_and_clear_ranges() {
            let dir = temp_dir("page-undo");
            let store = SqliteHistoryStore::new(&dir);

            for i in 0..5 {
                let url = format!("https://docs.example.org/page/{i}");
                let title = format!("Doc Page {i}");
                assert!(store.record_visit_for_tab(Some(&format!("t{i}")), &url, &title, None));
            }
            assert!(store.record_visit_for_tab(
                Some("t-other"),
                "https://alpha.test/hello",
                "Alpha Hello",
                None
            ));

            let (p1, total) = store.query_page(None, None, 0, 2);
            assert_eq!(total, 6);
            assert_eq!(p1.len(), 2);
            let (p2, total2) = store.query_page(None, None, 2, 2);
            assert_eq!(total2, 6);
            assert_eq!(p2.len(), 2);
            assert_ne!(p1[0].id, p2[0].id);

            let (dom_rows, dom_total) = store.query_page(None, Some("example.org"), 0, 20);
            assert_eq!(dom_total, 5);
            assert_eq!(dom_rows.len(), 5);

            // Bulk delete + restore (undo) preserves exact entries
            let del_ids = vec![p1[0].id.clone(), p1[1].id.clone()];
            let removed = store.delete_many(&del_ids);
            assert_eq!(removed.len(), 2);
            assert_eq!(store.all_entries().len(), 4);
            assert_eq!(store.restore_entries(&removed), 2);
            assert_eq!(store.all_entries().len(), 6);

            // Domain delete returning + restore
            let dom_removed = store.delete_domain_returning("example.org");
            assert_eq!(dom_removed.len(), 5);
            assert_eq!(store.all_entries().len(), 1);
            assert_eq!(store.restore_entries(&dom_removed), 5);
            assert_eq!(store.all_entries().len(), 6);

            // Insert an old row (3 days ago) and verify "today_and_yesterday" preserves it
            let old = HistoryEntry {
                id: "old-row-1".into(),
                url: "https://ancient.example/page".into(),
                title: "Ancient".into(),
                favicon: None,
                visited_at: (chrono::Utc::now() - chrono::Duration::days(3)).to_rfc3339(),
                visit_count: 1,
            };
            assert_eq!(store.restore_entries(&[old]), 1);
            store.clear(Some("today_and_yesterday"));
            let left = store.all_entries();
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].id, "old-row-1");

            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[cfg(target_os = "macos")]
pub use imp::SqliteHistoryStore;
