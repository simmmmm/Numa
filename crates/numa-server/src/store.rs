use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

use crate::grants::{Grants, Level};

pub struct Store(pub(crate) Mutex<Connection>);

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Account {
    pub name: String,
    pub admin: bool,

    pub manage: bool,

    pub must_change: bool,

    #[serde(skip)]
    pub sight: std::sync::Arc<crate::grants::Sight>,
}

pub const IDLE: i64 = 90 * 86_400;

const SEEN_EVERY: i64 = 60;

pub fn idle(seen: i64, now: i64) -> bool {
    now - seen > IDLE
}

pub struct Session {
    pub id: i64,
    pub digest: String,
    pub account: String,
    pub device: String,
    pub made: i64,
    pub seen: i64,
    pub sent: Option<i64>,
    pub address: Option<String>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|err| err.to_string())?;

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS accounts (
                 name TEXT PRIMARY KEY COLLATE NOCASE, hash TEXT NOT NULL, admin INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS sessions (
                 token TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE, device TEXT, made INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS sent (
                 name TEXT NOT NULL COLLATE NOCASE, sha256 TEXT NOT NULL, library INTEGER NOT NULL, path TEXT NOT NULL,
                 PRIMARY KEY (name, sha256, library));
             CREATE TABLE IF NOT EXISTS stand_ins (hash TEXT PRIMARY KEY, photo INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS updated (photo INTEGER PRIMARY KEY, at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS edited (photo INTEGER PRIMARY KEY, at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS edit_versions (photo INTEGER NOT NULL, at INTEGER NOT NULL, edits TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS cameras (camera TEXT PRIMARY KEY, account TEXT NOT NULL COLLATE NOCASE);
             CREATE TABLE IF NOT EXISTS removed (library INTEGER NOT NULL, path TEXT NOT NULL, PRIMARY KEY (library, path));
             CREATE TABLE IF NOT EXISTS trash (
                 id INTEGER PRIMARY KEY, library INTEGER NOT NULL, path TEXT NOT NULL, kept TEXT NOT NULL, at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS authors (
                 library INTEGER NOT NULL, path TEXT NOT NULL, account TEXT NOT NULL COLLATE NOCASE, PRIMARY KEY (library, path));
             CREATE TABLE IF NOT EXISTS settled (key TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS hashes (path TEXT PRIMARY KEY, mtime INTEGER NOT NULL, size INTEGER NOT NULL, hash TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS left_out (folder TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS dropped (id INTEGER PRIMARY KEY, folder TEXT NOT NULL, at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS arrived (photo INTEGER PRIMARY KEY, at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS sign_ins (
                 id INTEGER PRIMARY KEY, at INTEGER NOT NULL, name TEXT NOT NULL, address TEXT NOT NULL, outside INTEGER NOT NULL, result TEXT NOT NULL);",
        )
        .map_err(|err| err.to_string())?;

        let _ = conn.execute("ALTER TABLE accounts ADD COLUMN manage INTEGER NOT NULL DEFAULT 0", []);

        let _ = conn.execute("ALTER TABLE sessions ADD COLUMN sent INTEGER", []);

        if conn.execute("ALTER TABLE sessions ADD COLUMN seen INTEGER", []).is_ok() {
            conn.execute("UPDATE sessions SET seen = ?1", [now()]).map_err(|err| err.to_string())?;
        }
        let _ = conn.execute("ALTER TABLE sessions ADD COLUMN address TEXT", []);
        let _ = conn.execute("ALTER TABLE accounts ADD COLUMN must_change INTEGER NOT NULL DEFAULT 0", []);

        let _ = conn.execute("ALTER TABLE accounts ADD COLUMN access INTEGER NOT NULL DEFAULT 2", []);
        conn.execute(
            "CREATE TABLE IF NOT EXISTS grants (
                 account TEXT NOT NULL COLLATE NOCASE, kind TEXT NOT NULL, target TEXT NOT NULL, level INTEGER NOT NULL,
                 PRIMARY KEY (account, kind, target))",
            [],
        )
        .map_err(|err| err.to_string())?;
        Ok(Self(Mutex::new(conn)))
    }

    pub(crate) fn with<R>(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<R>) -> Result<R, String> {
        let conn = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        work(&conn).map_err(|err| err.to_string())
    }

    pub fn changes(&self) -> u64 {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).total_changes()
    }

    pub fn set_manage(&self, name: &str, manage: bool) -> Result<bool, String> {
        self.with(|conn| conn.execute("UPDATE accounts SET manage = ?2 WHERE name = ?1", params![name, manage]))
            .map(|changed| changed == 1)
    }

    pub fn has_accounts(&self) -> bool {
        self.with(|conn| conn.query_row("SELECT EXISTS (SELECT 1 FROM accounts)", [], |row| row.get(0))).unwrap_or(true)
    }

    pub fn accounts(&self) -> Result<Vec<Account>, String> {
        self.with(|conn| {
            let mut statement =
                conn.prepare("SELECT name, admin, manage, must_change FROM accounts ORDER BY name COLLATE NOCASE")?;
            let rows = statement.query_map([], |row| {
                Ok(Account {
                    name: row.get(0)?,
                    admin: row.get(1)?,
                    manage: row.get(2)?,
                    must_change: row.get(3)?,
                    ..Account::default()
                })
            })?;
            rows.collect()
        })
    }

    pub fn add_account(&self, name: &str, hash: &str, admin: bool, only_if_first: bool) -> Result<bool, String> {
        let sql = match only_if_first {
            true => "INSERT INTO accounts (name, hash, admin, access) SELECT ?1, ?2, ?3, ?4 WHERE NOT EXISTS (SELECT 1 FROM accounts)",
            false => "INSERT OR IGNORE INTO accounts (name, hash, admin, access) VALUES (?1, ?2, ?3, ?4)",
        };
        let access = if admin { Level::Edit } else { Level::None };
        self.with(|conn| conn.execute(sql, params![name, hash, admin, access.number()])).map(|changed| changed == 1)
    }

    pub fn grants(&self, name: &str) -> Result<Grants, String> {
        self.with(|conn| {
            let access: Option<i64> =
                conn.query_row("SELECT access FROM accounts WHERE name = ?1", [name], |row| row.get(0)).optional()?;
            let mut grants = Grants { access: Level::from_number(access.unwrap_or(0)), ..Grants::default() };
            let mut statement = conn.prepare("SELECT kind, target, level FROM grants WHERE account = ?1")?;
            let rows = statement.query_map([name], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?))
            })?;
            for row in rows {
                let (kind, target, level) = row?;
                match (kind.as_str(), target.parse::<i64>()) {
                    ("library", Ok(id)) => drop(grants.libraries.insert(id, Level::from_number(level))),
                    ("album", _) => drop(grants.albums.insert(target, Level::from_number(level))),
                    _ => {}
                }
            }
            Ok(grants)
        })
    }

    pub fn set_grants(&self, name: &str, grants: &Grants) -> Result<bool, String> {
        let mut conn = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let work = conn.transaction().and_then(|tx| {
            if tx.execute("UPDATE accounts SET access = ?2 WHERE name = ?1", params![name, grants.access.number()])?
                == 0
            {
                return Ok(false);
            }
            tx.execute("DELETE FROM grants WHERE account = ?1", [name])?;
            let libraries = grants.libraries.iter().map(|(id, level)| ("library", id.to_string(), level));
            for (kind, target, level) in
                libraries.chain(grants.albums.iter().map(|(key, level)| ("album", key.clone(), level)))
            {
                tx.execute(
                    "INSERT INTO grants (account, kind, target, level) VALUES (?1, ?2, ?3, ?4)",
                    params![name, kind, target, level.number()],
                )?;
            }
            tx.commit().map(|()| true)
        });
        work.map_err(|err| err.to_string())
    }

    pub fn account(&self, name: &str) -> Option<(String, String, bool)> {
        self.with(|conn| {
            conn.query_row("SELECT name, hash, admin FROM accounts WHERE name = ?1", [name], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()
        })
        .ok()
        .flatten()
    }

    pub fn add_session(&self, digest: &str, name: &str, device: Option<&str>, address: &str) -> Result<(), String> {
        let now = now();
        self.with(|conn| {
            conn.execute("DELETE FROM sessions WHERE COALESCE(seen, made) < ?1", [now - IDLE])?;
            conn.execute(
                "INSERT INTO sessions (token, name, device, made, seen, address) VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
                params![digest, name, device, now, address],
            )
        })
        .map(drop)
    }

    pub fn session(&self, digest: &str) -> Option<Account> {
        let now = now();
        self.with(|conn| {
            let sql = "SELECT a.name, a.admin, a.manage, a.must_change, COALESCE(s.seen, s.made) FROM sessions s JOIN accounts a ON a.name = s.name WHERE s.token = ?1";
            let found = conn
                .query_row(sql, [digest], |row| {
                    Ok((Account { name: row.get(0)?, admin: row.get(1)?, manage: row.get(2)?, must_change: row.get(3)?, ..Account::default() }, row.get::<_, i64>(4)?))
                })
                .optional()?;
            let Some((account, seen)) = found else { return Ok(None) };
            if idle(seen, now) {
                conn.execute("DELETE FROM sessions WHERE token = ?1", [digest])?;
                return Ok(None);
            }
            if now - seen >= SEEN_EVERY {
                conn.execute("UPDATE sessions SET seen = ?2 WHERE token = ?1", params![digest, now])?;
            }
            Ok(Some(account))
        })
        .ok()
        .flatten()
    }

    pub fn sessions(&self, account: Option<&str>) -> Vec<Session> {
        self.with(|conn| {
            let sql = "SELECT rowid, token, name, COALESCE(device, ''), made, COALESCE(seen, made), sent, address FROM sessions
                       WHERE ?1 IS NULL OR name = ?1 ORDER BY 6 DESC";
            let mut statement = conn.prepare(sql)?;
            let rows = statement.query_map([account], |row| {
                Ok(Session {
                    id: row.get(0)?,
                    digest: row.get(1)?,
                    account: row.get(2)?,
                    device: row.get(3)?,
                    made: row.get(4)?,
                    seen: row.get(5)?,
                    sent: row.get(6)?,
                    address: row.get(7)?,
                })
            })?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn end_session_id(&self, id: i64, account: Option<&str>) -> bool {
        self.with(|conn| {
            conn.execute("DELETE FROM sessions WHERE rowid = ?1 AND (?2 IS NULL OR name = ?2)", params![id, account])
        })
        .is_ok_and(|ended| ended == 1)
    }

    pub fn end_sessions(&self, account: &str, keep: Option<&str>) -> usize {
        self.with(|conn| {
            conn.execute("DELETE FROM sessions WHERE name = ?1 AND token IS NOT ?2", params![account, keep])
        })
        .unwrap_or(0)
    }

    pub fn set_password(&self, name: &str, hash: &str, must_change: bool) -> Result<bool, String> {
        self.with(|conn| {
            conn.execute(
                "UPDATE accounts SET hash = ?2, must_change = ?3 WHERE name = ?1",
                params![name, hash, must_change],
            )
        })
        .map(|changed| changed == 1)
    }

    pub fn note_arrival(&self, digest: &str) {
        let _ =
            self.with(|conn| conn.execute("UPDATE sessions SET sent = ?2 WHERE token = ?1", params![digest, now()]));
    }

    pub fn has_session(&self, digest: &str) -> bool {
        self.with(|conn| conn.query_row("SELECT 1 FROM sessions WHERE token = ?1", [digest], |_| Ok(())).optional())
            .ok()
            .flatten()
            .is_some()
    }

    pub fn session_device(&self, digest: &str) -> Option<String> {
        self.with(|conn| {
            conn.query_row("SELECT COALESCE(device, '') FROM sessions WHERE token = ?1", [digest], |row| row.get(0))
                .optional()
        })
        .ok()
        .flatten()
    }

    pub fn devices(&self) -> Vec<(String, String, i64)> {
        self.with(|conn| {
            let sql = "SELECT name, COALESCE(device, ''), MAX(sent) FROM sessions WHERE sent IS NOT NULL GROUP BY name COLLATE NOCASE, device ORDER BY 3 DESC";
            let mut statement = conn.prepare(sql)?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn end_session(&self, digest: &str) {
        let _ = self.with(|conn| conn.execute("DELETE FROM sessions WHERE token = ?1", [digest]));
    }

    pub fn sent(&self, name: &str, sha256: &str, library: i64) -> Option<String> {
        let sql = "SELECT path FROM sent WHERE name = ?1 AND sha256 = ?2 AND library = ?3";
        self.with(|conn| conn.query_row(sql, params![name, sha256, library], |row| row.get(0)).optional())
            .ok()
            .flatten()
    }

    pub fn stand_in(&self, hash: &str) -> Option<i64> {
        let sql = "SELECT photo FROM stand_ins WHERE hash = ?1";
        self.with(|conn| conn.query_row(sql, params![hash], |row| row.get(0)).optional()).ok().flatten()
    }

    pub fn note_stand_in(&self, hash: &str, photo: Option<i64>) -> Result<(), String> {
        match photo {
            Some(photo) => self.with(|conn| {
                conn.execute("INSERT OR REPLACE INTO stand_ins (hash, photo) VALUES (?1, ?2)", params![hash, photo])
            }),
            None => self.with(|conn| conn.execute("DELETE FROM stand_ins WHERE hash = ?1", params![hash])),
        }
        .map(drop)
    }

    pub fn note_sent(&self, name: &str, sha256: &str, library: i64, path: &str) -> Result<(), String> {
        let sql = "INSERT OR REPLACE INTO sent (name, sha256, library, path) VALUES (?1, ?2, ?3, ?4)";
        self.with(|conn| conn.execute(sql, params![name, sha256, library, path])).map(drop)
    }

    pub fn seen(&self, ids: &[i64]) {
        let now = now();
        let _ = self.with(|conn| {
            let tx = conn.unchecked_transaction()?;
            {
                let mut insert = tx.prepare_cached("INSERT OR IGNORE INTO updated (photo, at) VALUES (?1, ?2)")?;
                let mut arrived = tx.prepare_cached("INSERT OR REPLACE INTO arrived (photo, at) VALUES (?1, ?2)")?;
                for id in ids {
                    if insert.execute(params![id, now])? == 1 {
                        arrived.execute(params![id, now])?;
                    }
                }
            }
            tx.execute("DELETE FROM arrived WHERE at < ?1", [now - crate::today::NEWS])?;
            tx.commit()
        });
    }

    pub fn arrived(&self, since: i64) -> HashMap<i64, i64> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT photo, at FROM arrived WHERE at >= ?1")?;
            let rows = statement.query_map([since], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn touch(&self, id: i64) -> i64 {
        let now = now();
        let _ = self
            .with(|conn| conn.execute("INSERT OR REPLACE INTO updated (photo, at) VALUES (?1, ?2)", params![id, now]));
        now
    }

    pub fn put_edits(&self, photo: i64, base: Option<i64>, kept: Option<&str>, incoming: &str) -> bool {
        let stale = base.is_some_and(|base| {
            self.with(|c| c.query_row("SELECT at FROM edited WHERE photo = ?1", [photo], |r| r.get::<_, i64>(0)))
                .unwrap_or(0)
                > base
        });
        let stale = stale && kept.is_some_and(|kept| !kept.is_empty() && kept != incoming);
        let at = now();
        if let (true, Some(kept)) = (stale, kept) {
            let _ = self.with(|c| {
                c.execute("INSERT INTO edit_versions (photo, at, edits) VALUES (?1, ?2, ?3)", params![photo, at, kept])
            });
        }
        let _ =
            self.with(|c| c.execute("INSERT OR REPLACE INTO edited (photo, at) VALUES (?1, ?2)", params![photo, at]));
        stale
    }

    pub fn updated(&self) -> std::collections::HashMap<i64, i64> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT photo, at FROM updated")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn updated_at(&self, photo: i64) -> Option<i64> {
        self.with(|conn| conn.query_row("SELECT at FROM updated WHERE photo = ?1", [photo], |row| row.get(0))).ok()
    }
}

impl Store {
    const SYNCED: &'static str = "CREATE TABLE IF NOT EXISTS synced (
        library INTEGER NOT NULL, account TEXT NOT NULL COLLATE NOCASE, device TEXT NOT NULL, at INTEGER NOT NULL,
        PRIMARY KEY (library, account, device))";

    pub fn note_synced(&self, library: i64, account: &str, device: &str) {
        let sql = "INSERT INTO synced (library, account, device, at) VALUES (?1, ?2, ?3, ?4)
                   ON CONFLICT (library, account, device) DO UPDATE SET at = excluded.at";
        let _ = self.with(|conn| {
            conn.execute(Self::SYNCED, []).and_then(|_| conn.execute(sql, params![library, account, device, now()]))
        });
    }

    pub fn unsynced(&self, library: i64, account: &str, device: &str) {
        let sql = "DELETE FROM synced WHERE library = ?1 AND account = ?2 AND device = ?3";
        let _ = self.with(|conn| {
            conn.execute(Self::SYNCED, []).and_then(|_| conn.execute(sql, params![library, account, device]))
        });
    }

    pub fn synced(&self, after: i64) -> Vec<(i64, String, String)> {
        self.with(|conn| {
            conn.execute(Self::SYNCED, [])?;
            let mut statement = conn.prepare("SELECT library, account, device FROM synced WHERE at > ?1")?;
            let rows = statement.query_map([after], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }
}

impl Store {

    pub fn setting(&self, key: &str) -> Option<String> {
        self.with(|conn| {
            conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| row.get(0)).optional()
        })
        .ok()
        .flatten()
    }

    pub fn cameras(&self) -> HashMap<String, String> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT camera, account FROM cameras")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn link_camera(&self, camera: &str, account: Option<&str>) -> Result<(), String> {
        self.with(|conn| match account {
            Some(account) => conn
                .execute("INSERT OR REPLACE INTO cameras (camera, account) VALUES (?1, ?2)", params![camera, account]),
            None => conn.execute("DELETE FROM cameras WHERE camera = ?1", [camera]),
        })
        .map(drop)
    }

    pub fn sendings(&self) -> Vec<(String, i64, String)> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT name, library, path FROM sent")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn settings_under(&self, prefix: &str) -> Vec<(String, String)> {
        self.with(|conn| {
            let mut statement = conn.prepare(
                "SELECT substr(key, length(?1) + 1), value FROM settings WHERE substr(key, 1, length(?1)) = ?1",
            )?;
            let rows = statement.query_map([prefix], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn log_sign_in(&self, name: &str, address: &str, outside: bool, result: &str) {
        let name: String = name.trim().chars().take(40).collect();
        let _ = self.with(|conn| {
            conn.execute(
                "INSERT INTO sign_ins (at, name, address, outside, result) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![now(), name, address, outside, result],
            )?;
            conn.execute("DELETE FROM sign_ins WHERE id <= (SELECT MAX(id) FROM sign_ins) - 500", [])
        });
    }

    pub fn sign_ins(&self, most: i64) -> Vec<(i64, String, String, bool, String)> {
        self.with(|conn| {
            let mut statement =
                conn.prepare("SELECT at, name, address, outside, result FROM sign_ins ORDER BY id DESC LIMIT ?1")?;
            let rows = statement
                .query_map([most], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        self.with(|conn| {
            conn.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", params![key, value])
        })
        .map(drop)
    }
}

pub struct Trashed {
    pub id: i64,
    pub library: i64,
    pub path: String,
    pub kept: String,
    pub at: i64,
}

impl Store {
    pub fn removed(&self, library: i64) -> std::collections::HashSet<String> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT path FROM removed WHERE library = ?1")?;
            let rows = statement.query_map([library], |row| row.get(0))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn remove(&self, library: i64, path: &str) -> Result<(), String> {
        self.with(|conn| {
            conn.execute("INSERT OR IGNORE INTO removed (library, path) VALUES (?1, ?2)", params![library, path])
        })
        .map(drop)
    }

    pub fn trash(&self, library: i64, path: &str, kept: &str) -> Result<i64, String> {
        let now = now();
        self.with(|conn| {
            conn.execute(
                "INSERT INTO trash (library, path, kept, at) VALUES (?1, ?2, ?3, ?4)",
                params![library, path, kept, now],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    pub fn trashed(&self) -> Vec<Trashed> {
        self.with(|conn| {
            let mut statement =
                conn.prepare("SELECT id, library, path, kept, at FROM trash ORDER BY at DESC, id DESC")?;
            let rows = statement.query_map([], |row| {
                Ok(Trashed {
                    id: row.get(0)?,
                    library: row.get(1)?,
                    path: row.get(2)?,
                    kept: row.get(3)?,
                    at: row.get(4)?,
                })
            })?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn untrash(&self, id: i64) {
        let _ = self.with(|conn| conn.execute("DELETE FROM trash WHERE id = ?1", [id]));
    }

    pub fn left_out(&self) -> std::collections::HashSet<String> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT folder FROM left_out")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn leave_out(&self, folder: &str, out: bool) -> Result<(), String> {
        let sql = if out {
            "INSERT OR IGNORE INTO left_out (folder) VALUES (?1)"
        } else {
            "DELETE FROM left_out WHERE folder = ?1"
        };
        self.with(|conn| conn.execute(sql, [folder])).map(drop)
    }

    pub fn drop_library(&self, folder: &str) -> Result<i64, String> {
        let now = now();
        self.with(|conn| {
            conn.execute("INSERT INTO dropped (folder, at) VALUES (?1, ?2)", params![folder, now])?;
            Ok(conn.last_insert_rowid())
        })
    }

    pub fn dropped(&self) -> Vec<(i64, String, i64)> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT id, folder, at FROM dropped ORDER BY at DESC, id DESC")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn undrop(&self, id: i64) {
        let _ = self.with(|conn| conn.execute("DELETE FROM dropped WHERE id = ?1", [id]));
    }

    pub fn authors(&self) -> HashMap<(i64, String), String> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT library, path, account FROM authors")?;
            let rows = statement.query_map([], |row| Ok(((row.get(0)?, row.get(1)?), row.get(2)?)))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    pub fn author(&self, library: i64, path: &str) -> Option<String> {
        self.with(|conn| {
            conn.query_row(
                "SELECT account FROM authors WHERE library = ?1 AND path = ?2",
                params![library, path],
                |row| row.get(0),
            )
        })
        .ok()
    }

    pub fn set_author(&self, library: i64, path: &str, account: Option<&str>) -> Result<(), String> {
        self.with(|conn| match account {
            Some(account) => conn.execute(
                "INSERT OR REPLACE INTO authors (library, path, account) VALUES (?1, ?2, ?3)",
                params![library, path, account],
            ),
            None => conn.execute("DELETE FROM authors WHERE library = ?1 AND path = ?2", params![library, path]),
        })
        .map(drop)
    }
}

impl numa_io::tidy::Ledger for Store {
    fn settled(&self) -> std::collections::HashSet<String> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT key FROM settled")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    fn settle(&self, keys: &[String]) {
        let _ = self.with(|conn| {
            let tx = conn.unchecked_transaction()?;
            for key in keys {
                tx.execute("INSERT OR IGNORE INTO settled (key) VALUES (?1)", [key])?;
            }
            tx.commit()
        });
    }

    fn hashes(&self) -> HashMap<String, (i64, u64, String)> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT path, mtime, size, hash FROM hashes")?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get::<_, i64>(2)? as u64, row.get(3)?))))?;
            rows.collect()
        })
        .unwrap_or_default()
    }

    fn note_hash(&self, path: &str, mtime: i64, size: u64, hash: &str) {
        let sql = "INSERT OR REPLACE INTO hashes (path, mtime, size, hash) VALUES (?1, ?2, ?3, ?4)";
        let _ = self.with(|conn| conn.execute(sql, params![path, mtime, size as i64, hash]));
    }
}

impl Store {

    pub fn back_up(&self, to: &Path) -> Result<(), String> {
        self.with(|conn| crate::copy::sqlite(conn, to))
    }

    pub fn vacuum(&self) -> Result<(), String> {
        self.with(|conn| conn.execute_batch("VACUUM"))
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_edit_keeps_the_older_one() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        assert!(!store.put_edits(1, None, None, "a"));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert!(!store.put_edits(1, Some(now()), Some("a"), "b"), "based on the latest: not stale");
        assert!(store.put_edits(1, Some(0), Some("b"), "c"), "based on an older state: stale");
        let kept: String =
            store.with(|c| c.query_row("SELECT edits FROM edit_versions WHERE photo = 1", [], |r| r.get(0))).unwrap();
        assert_eq!(kept, "b", "the older edit is kept, not overwritten");
    }

    #[test]
    fn one_photograph_is_read_by_key() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        assert_eq!(store.updated_at(7), None);
        let at = store.touch(7);
        assert_eq!(store.updated_at(7), Some(at));
        assert_eq!(store.updated().get(&7).copied(), Some(at));
        assert_eq!(store.author(1, "a.RAF"), None);
        store.set_author(1, "a.RAF", Some("Anna")).unwrap();
        assert_eq!(store.author(1, "a.RAF").as_deref(), Some("Anna"));
        assert_eq!(store.author(2, "a.RAF"), None, "another library's is not this one");
    }

    #[test]
    fn grants_are_kept() {
        let file = std::env::temp_dir().join(format!("numa-home-grants-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let old = Connection::open(&file).unwrap();
        old.execute_batch(
            "CREATE TABLE accounts (name TEXT PRIMARY KEY COLLATE NOCASE, hash TEXT NOT NULL, admin INTEGER NOT NULL);
                           INSERT INTO accounts VALUES ('Sam', 'hash', 0);",
        )
        .unwrap();
        drop(old);
        let store = Store::open(&file).unwrap();
        assert_eq!(store.grants("sam").unwrap().access, Level::Edit, "nothing changes for a household");
        assert!(store.add_account("Alex", "hash", false, false).unwrap());
        assert_eq!(store.grants("Alex").unwrap(), Grants::default(), "a new account starts with none");
        let given = Grants {
            access: Level::None,
            libraries: HashMap::from([(3, Level::View)]),
            albums: HashMap::from([("1a".into(), Level::Edit)]),
        };
        assert!(store.set_grants("alex", &given).unwrap());
        assert_eq!(store.grants("Alex").unwrap(), given);
        assert!(!store.set_grants("Nobody", &given).unwrap());
        drop(store);
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", file.display()));
        }
    }

    #[test]
    fn sessions_end_when_idle() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        assert!(store.add_account("Anna", "hash", true, true).unwrap());
        for digest in ["laptop", "phone", "old"] {
            store.add_session(digest, "Anna", Some(digest), "192.168.1.20").unwrap();
        }
        let set_seen = |digest: &str, seen: i64| {
            store
                .with(|conn| conn.execute("UPDATE sessions SET seen = ?2 WHERE token = ?1", params![digest, seen]))
                .unwrap()
        };
        let seen = |digest: &str| {
            store
                .with(|conn| {
                    conn.query_row("SELECT seen FROM sessions WHERE token = ?1", [digest], |row| row.get::<_, i64>(0))
                })
                .unwrap()
        };

        set_seen("old", now() - IDLE - 10);
        assert!(store.session("old").is_none(), "90 days unseen is signed out");
        assert_eq!(store.sessions(None).len(), 2, "and its row is gone");

        set_seen("phone", now() - 30);
        assert_eq!(store.session("phone").unwrap().name, "Anna");
        assert_eq!(seen("phone"), now() - 30, "seen half a minute ago is not written again");
        set_seen("phone", now() - IDLE + 100);
        assert!(store.session("phone").is_some(), "89 days and a bit is still signed in");
        assert!(now() - seen("phone") < 5, "and is seen now");

        assert_eq!(store.end_sessions("Anna", Some("laptop")), 1);
        assert!(store.session("laptop").is_some() && store.session("phone").is_none());
        let laptop = store.sessions(Some("anna")).pop().unwrap();
        assert!(!store.end_session_id(laptop.id, Some("Tom")), "only the account's own, or an admin's");
        assert!(store.end_session_id(laptop.id, None));
        assert!(store.sessions(None).is_empty());

        assert!(idle(0, IDLE + 1) && !idle(0, IDLE));
        assert!(store.set_password("anna", "new", true).unwrap());
        assert!(store.accounts().unwrap()[0].must_change);
    }
}
