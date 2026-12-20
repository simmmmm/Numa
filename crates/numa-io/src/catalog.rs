use crate::error::{Error, Named};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::UNIX_EPOCH;

use rusqlite::{params, Connection, OptionalExtension};

pub use crate::copy::{copy_into, Copied};
use crate::raw;
use numa_core::document::{schema_of, Document, SCHEMA};
use numa_cull::people;

mod after_camera;
pub use after_camera::read_where;
mod backup;
mod clocks;
mod schema;
pub use clocks::{Camera, Clock, PhotoClock};
mod times;
use backup::back_up_weekly;
pub use backup::finish_chores;

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

#[cfg(test)]
use backup::{civil_date, BACKUPS_KEPT};
pub use times::{tidy_zone, SetTime};

mod burst;
mod flow;
pub use burst::{burst_of, sharper_in_burst};

mod found;

mod at_home;

mod tidy;

mod walk;

pub mod rules;

mod cameras;
pub use cameras::{cameras_in, cameras_of, cameras_under, Cameras, CAMERA_SAMPLE};
pub use walk::{moved, photo_folders, scan, scan_counted, scan_with_videos, skipped, Changes, Known, Scan, Walk};

mod from_apps;
mod sidecars;
pub use from_apps::Took as CatalogueTook;
pub use sidecars::{Report as SidecarReport, SNAPSHOT as SIDECAR_SNAPSHOT};

mod albums;

mod album_merge;

mod caption;
pub use caption::{caption_says, tidy_caption, CAPTION_LIMIT};

mod label;
pub use label::Label;

mod info;
pub use info::{keywords_from, tidy_keyword, Info, INFO_LIMIT, KEYWORDS_LIMIT, KEYWORD_LIMIT, LEVEL};

mod chapters;
pub use chapters::{AlbumChapter, AlbumKind, ChapterPlace, CHAPTER_NAME_LIMIT, CHAPTER_WORDS_LIMIT, WEDDING};

mod album_text;
pub use album_text::{joined, kept_text, AlbumDay};

mod album_page;
pub use album_page::{AlbumPage, DaysChanged, PageAsked, RemovedDay, NO_CHAPTER};

mod album_kept;
pub use album_kept::{says_delete, AlbumKept, AlbumLosses, Cell, KeptRows, DELETE_WORD};
mod trips;
pub use trips::{Giving, Proposing};

mod placed;

mod covers;
pub use at_home::{home_preview, home_thumb, AtHome};

use schema::{
    migrate, upgrade, user_version, HOME_MIGRATIONS, HOME_SCHEMA, HOME_VERSION, LEGACY_SCHEMA, LIBRARY_MIGRATIONS,
    LIBRARY_SCHEMA, LIBRARY_VERSION,
};

pub type Measured = (i64, numa_cull::Frame, Option<u32>, Option<f32>, Vec<([f32; people::LENGTH], Option<Vec<u8>>)>);

#[derive(Debug, Clone)]
pub struct StoredFace {

    pub id: i64,
    pub photo_id: i64,
    pub embedding: [f32; people::LENGTH],

    pub portrait: Option<Vec<u8>>,
}

fn embedding_bytes(embedding: &[f32; people::LENGTH]) -> Vec<u8> {
    embedding.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn typed_names(conn: &Connection) -> Result<Vec<(i64, String)>, String> {
    conn.prepare_cached("SELECT n.photo_id, p.name FROM named_faces n JOIN people p ON p.id = n.person_id")
        .and_then(|mut statement| statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect())
        .map_err(text)
}

fn embedding_from(bytes: &[u8]) -> Option<[f32; people::LENGTH]> {
    if bytes.len() != people::LENGTH * 4 {
        return None;
    }
    let mut out = [0.0f32; people::LENGTH];
    let (chunks, _) = bytes.as_chunks::<4>();
    for (slot, chunk) in out.iter_mut().zip(chunks) {
        *slot = f32::from_le_bytes(*chunk);
    }
    Some(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Library {
    pub id: i64,
    pub path: PathBuf,

    pub name: Option<String>,
}

impl Library {

    pub fn label(&self) -> String {
        if let Some(name) = self.name.as_ref().filter(|name| !name.trim().is_empty()) {
            return name.clone();
        }
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| self.path.to_string_lossy().to_string())
    }

    pub fn export_dir(&self) -> PathBuf {
        self.path.join("edited")
    }
}

#[derive(Debug, Clone)]
pub struct Photo {
    pub id: i64,
    pub path: PathBuf,
    pub mtime: i64,

    pub taken: Option<i64>,
    pub rating: u8,
    pub flag: Flag,

    pub label: Label,

    pub sharpness: Option<f32>,
    pub blown: Option<f32>,
    pub best_of_burst: bool,

    pub burst: Option<i64>,

    pub echo: Option<i64>,

    pub exposure: Option<f32>,
    pub focal35: Option<f32>,

    pub raw_clipped: Option<f32>,
    pub raw_dark: Option<f32>,

    pub eyes_closed: Option<bool>,

    pub faces: Option<u32>,
    pub face_sharpness: Option<f32>,

    pub brightness: Option<f32>,
    pub contrast: Option<f32>,

    pub suggested: Option<f32>,

    pub edited: bool,

    pub aspect: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct Glance {
    pub photos: i64,

    pub first: Option<i64>,
    pub last: Option<i64>,

    pub covers: Vec<(PathBuf, i64, Option<String>)>,

    pub ids: Vec<i64>,
}

pub const COVERS: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Flag {
    Rejected,
    None,
    Picked,
}

impl Flag {
    fn to_i64(self) -> i64 {
        match self {
            Flag::Rejected => -1,
            Flag::None => 0,
            Flag::Picked => 1,
        }
    }

    fn from_i64(value: i64) -> Self {
        match value {
            i64::MIN..=-1 => Flag::Rejected,
            0 => Flag::None,
            _ => Flag::Picked,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Filter {
    pub min_rating: u8,
    pub flag: Option<Flag>,

    pub label: Option<Label>,
    pub sort: Sort,

    #[serde(default)]
    pub reversed: bool,

    pub best_of_burst: bool,

    pub only_questionable: bool,

    pub moments: bool,

    pub person: Option<String>,

    pub file_type: FileType,

    pub album: Option<String>,

    #[serde(skip)]
    pub chapter: Option<String>,

    pub all_libraries: bool,
}

impl Filter {

    pub fn spans_libraries(&self) -> bool {
        self.all_libraries || self.album.is_some() || self.person.is_some()
    }

    pub fn in_one_library(&mut self) {
        self.all_libraries = false;
        self.album = None;
        self.chapter = None;
        self.person = None;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FileType {
    #[default]
    Any,
    Raw,
    NotRaw,
}

impl FileType {
    pub fn admits(self, path: &Path) -> bool {
        match self {
            FileType::Any => true,
            FileType::Raw => crate::raw::is_raw(path),
            FileType::NotRaw => !crate::raw::is_raw(path),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Sort {
    #[default]
    Captured,
    Name,
    Rating,

    Sharpness,

    Suggested,

    Label,
}

impl Sort {
    fn order_by(self, reversed: bool) -> &'static str {
        match (self, reversed) {

            (Sort::Captured, false) => "COALESCE(taken, mtime) ASC, path ASC",
            (Sort::Captured, true) => "COALESCE(taken, mtime) DESC, path ASC",
            (Sort::Name, false) => "path ASC",
            (Sort::Name, true) => "path DESC",
            (Sort::Rating, false) => "rating DESC, COALESCE(taken, mtime) ASC",
            (Sort::Rating, true) => "rating ASC, COALESCE(taken, mtime) ASC",
            (Sort::Sharpness, false) => "sharpness DESC NULLS LAST, COALESCE(taken, mtime) ASC",
            (Sort::Sharpness, true) => "sharpness ASC NULLS LAST, COALESCE(taken, mtime) ASC",
            (Sort::Suggested, false) => "suggested DESC NULLS LAST, COALESCE(taken, mtime) ASC",
            (Sort::Suggested, true) => "suggested ASC NULLS LAST, COALESCE(taken, mtime) ASC",
            (Sort::Label, false) => "label = 0 ASC, label ASC, COALESCE(taken, mtime) ASC",
            (Sort::Label, true) => "label = 0 DESC, label DESC, COALESCE(taken, mtime) ASC",
        }
    }

    pub fn compare(self, reversed: bool, a: &Photo, b: &Photo) -> std::cmp::Ordering {

        let best = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => b.total_cmp(&a),
            (a, b) => b.is_some().cmp(&a.is_some()),
        };

        let when = |photo: &Photo| photo.taken.unwrap_or(photo.mtime);
        let (at_a, at_b) = (when(a), when(b));
        let captured = (at_a, &a.path).cmp(&(at_b, &b.path));
        let order = match self {
            Sort::Captured => captured,
            Sort::Name => a.path.cmp(&b.path),
            Sort::Rating => b.rating.cmp(&a.rating).then(at_a.cmp(&at_b)),
            Sort::Sharpness => best(a.sharpness, b.sharpness).then(at_a.cmp(&at_b)),
            Sort::Suggested => best(a.suggested, b.suggested).then(at_a.cmp(&at_b)),
            Sort::Label => {
                let key = |photo: &Photo| (photo.label == Label::None, photo.label);
                key(a).cmp(&key(b)).then(at_a.cmp(&at_b))
            }
        };
        match reversed {
            true => order.reverse(),
            false => order,
        }
    }
}

pub type NamedFace = (i64, String, [f32; people::LENGTH]);

pub const LIBRARY_DIR: &str = ".numa";

const LOCAL_BITS: u32 = 32;

fn global_id(library_id: i64, local: i64) -> i64 {
    (library_id << LOCAL_BITS) | local
}

fn split_id(id: i64) -> (i64, i64) {
    (id >> LOCAL_BITS, id & ((1 << LOCAL_BITS) - 1))
}

pub fn library_of(photo_id: i64) -> i64 {
    split_id(photo_id).0
}

fn text(err: impl std::fmt::Display) -> String {
    err.to_string()
}

pub struct Catalog {
    home: Connection,

    home_path: Option<PathBuf>,

    opened: RefCell<HashMap<i64, Rc<OpenLibrary>>>,

    came_back: RefCell<HashMap<i64, usize>>,
}

struct OpenLibrary {
    conn: Connection,
    root: PathBuf,

    offline: bool,
}

impl OpenLibrary {

    fn connected(&self) -> Result<(), Error> {
        match self.offline {
            true => Err(Error::NotConnected { root: self.root.clone() }),
            false => Ok(()),
        }
    }

    fn absolute(&self, stored: &str) -> PathBuf {
        self.root.join(stored)
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).unwrap_or(path).to_string_lossy().into_owned()
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        let online: Vec<i64> =
            self.opened.borrow().iter().filter(|(_, open)| !open.offline).map(|(id, _)| *id).collect();
        for library_id in online {
            self.keep_for_offline(library_id);
        }
    }
}

type OfflineRow = (i64, String, i64, Option<i64>, Option<String>);

fn write_offline_list(list: &Path, root: &Path, rows: Vec<OfflineRow>, read: u64) {
    static WRITTEN: std::sync::Mutex<std::collections::BTreeMap<PathBuf, u64>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    let mut written_at = WRITTEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if written_at.get(list).is_some_and(|&last| last > read) {
        return;
    }
    let partial = list.with_extension("db-new");
    let written = (|| -> rusqlite::Result<()> {
        let _ = std::fs::create_dir_all(list.parent().unwrap_or(Path::new(".")));
        let _ = std::fs::remove_file(&partial);
        let out = Connection::open(&partial)?;
        out.execute_batch(
            "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; \
             CREATE TABLE photos (id INTEGER PRIMARY KEY, path TEXT NOT NULL, mtime INTEGER NOT NULL, \
                                  taken INTEGER, thumb TEXT);",
        )?;
        let tx = out.unchecked_transaction()?;
        {
            let mut write = tx.prepare("INSERT INTO photos VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for (id, path, mtime, taken, edits) in rows {
                let thumb = crate::thumbs::largest_cached(&root.join(&path), mtime, edits.as_deref())
                    .and_then(|file| Some(file.file_name()?.to_string_lossy().into_owned()));
                write.execute(params![id, path, mtime, taken, thumb])?;
            }
        }
        tx.commit()?;
        drop(out);
        Ok(())
    })()
    .map_err(text)
    .and_then(|()| std::fs::File::open(&partial).and_then(|file| file.sync_all()).map_err(text))
    .and_then(|()| std::fs::rename(&partial, list).map_err(text));
    match written {
        Ok(()) => {
            written_at.insert(list.to_path_buf(), read);
        }
        Err(err) => {
            log::warn!("could not keep {} for when its drive is away: {err}", root.display());
            let _ = std::fs::remove_file(&partial);
        }
    }
}

fn offline_read() -> u64 {
    static READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub fn default_path() -> PathBuf {
    numa_core::paths::data_dir().join("catalog.db")
}

impl Catalog {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(text)?;
        }
        let home = Connection::open(path).map_err(text)?;
        Self::from_home(home, Some(path.to_path_buf()))
    }

    pub fn open_default() -> Result<Self, String> {
        Self::open(&default_path())
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self, String> {
        Self::from_home(Connection::open_in_memory().map_err(text)?, None)
    }

    fn from_home(home: Connection, home_path: Option<PathBuf>) -> Result<Self, String> {

        let legacy = table_exists(&home, "photos");
        if legacy {
            home.execute_batch(LEGACY_SCHEMA).map_err(text)?;
            migrate(&home)?;
        }
        home.execute_batch(HOME_SCHEMA).map_err(text)?;

        if user_version(&home) <= HOME_VERSION {
            upgrade(&home, HOME_MIGRATIONS, HOME_VERSION)?;
        }

        let catalog =
            Self { home, home_path, opened: RefCell::new(HashMap::new()), came_back: RefCell::new(HashMap::new()) };
        if legacy {
            catalog.split_legacy()?;
        }
        Ok(catalog)
    }

    fn library(&self, library_id: i64) -> Result<Rc<OpenLibrary>, String> {
        if let Some(open) = self.opened.borrow().get(&library_id) {
            return Ok(open.clone());
        }
        let root: String = self
            .home
            .query_row("SELECT path FROM libraries WHERE id = ?1", params![library_id], |row| row.get(0))
            .map_err(|_| format!("no folder {library_id}"))?;
        let root = PathBuf::from(root);
        if !root.is_dir() {
            let open = Rc::new(self.open_offline(library_id, root)?);
            self.opened.borrow_mut().insert(library_id, open.clone());
            return Ok(open);
        }

        let dir = root.join(LIBRARY_DIR);
        std::fs::create_dir_all(&dir).map_err(|err| format!("cannot keep a catalog in {}: {err}", dir.display()))?;
        let file = dir.join("catalog.db");
        let mut conn = Connection::open(&file).map_err(text)?;

        let newer = user_version(&conn) > LIBRARY_VERSION;
        if newer {
            log::warn!("{} is from a newer Numa (version {}): opened read-only", file.display(), user_version(&conn));
            conn = Connection::open_with_flags(&file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(text)?;
        }
        conn.execute_batch(LIBRARY_SCHEMA).map_err(text)?;
        let before_versions = user_version(&conn) == 0;
        if before_versions {
            schema::add_missing_columns(&conn)?;
            at_home::migrate(&conn)?;
            clocks::migrate(&conn)?;
        }
        if !newer {
            upgrade(&conn, LIBRARY_MIGRATIONS, LIBRARY_VERSION)?;
            after_camera::read_gps_again(&conn);
        }
        backup::back_up_weekly_later(file, dir);

        let open = Rc::new(OpenLibrary { conn, root, offline: false });
        at_home::stand_in_all(&open);
        self.opened.borrow_mut().insert(library_id, open.clone());
        if let Some(merged) = self.merge_offline_marks(library_id, &open.conn) {
            self.came_back.borrow_mut().insert(library_id, merged);
        }

        let stale = |list: &PathBuf| {
            std::fs::metadata(list)
                .and_then(|meta| meta.modified())
                .map_or(true, |at| at.elapsed().map_or(true, |age| age > std::time::Duration::from_secs(24 * 3600)))
        };

        if let Some(list) = self.offline_file(library_id, "db").filter(|list| stale(list)) {
            match self.offline_rows(library_id, &open) {
                Ok(rows) => {
                    let root = open.root.clone();
                    let read = offline_read();
                    backup::later(move || write_offline_list(&list, &root, rows, read));
                }
                Err(err) => log::warn!("could not keep {} for when its drive is away: {err}", open.root.display()),
            }
        }
        Ok(open)
    }

    fn offline_file(&self, library_id: i64, suffix: &str) -> Option<PathBuf> {
        let dir = self.home_path.as_ref()?.parent()?.join("offline");
        Some(dir.join(match suffix {
            "db" => format!("{library_id}.db"),
            other => format!("{library_id}-{other}.db"),
        }))
    }

    pub fn keep_for_offline(&self, library_id: i64) {
        let Some(list) = self.offline_file(library_id, "db") else { return };
        let Ok(open) = self.library(library_id) else { return };

        if open.offline || !open.root.is_dir() {
            return;
        }
        match self.offline_rows(library_id, &open) {
            Ok(rows) => write_offline_list(&list, &open.root, rows, offline_read()),
            Err(err) => log::warn!("could not keep {} for when its drive is away: {err}", open.root.display()),
        }
    }

    fn offline_rows(&self, library_id: i64, open: &OpenLibrary) -> rusqlite::Result<Vec<OfflineRow>> {
        let mut read = open.conn.prepare("SELECT id, path, mtime, taken, edits FROM photos")?;
        let rows = read
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
            .collect::<rusqlite::Result<Vec<OfflineRow>>>()?;

        Ok(rows
            .into_iter()
            .map(|(id, path, mtime, taken, edits)| {
                (id, path, mtime, taken, self.composed_json(global_id(library_id, id), edits))
            })
            .collect())
    }

    fn open_offline(&self, library_id: i64, root: PathBuf) -> Result<OpenLibrary, String> {
        let missing = || format!("{} is not there — is the drive connected?", root.display());
        let list = self.offline_file(library_id, "db").filter(|list| list.is_file()).ok_or_else(missing)?;
        let conn = Connection::open_in_memory().map_err(text)?;
        conn.execute_batch(LIBRARY_SCHEMA).map_err(text)?;

        upgrade(&conn, LIBRARY_MIGRATIONS, LIBRARY_VERSION)?;
        conn.execute("ATTACH ?1 AS list", params![list.to_string_lossy()]).map_err(text)?;
        conn.execute_batch(
            "INSERT INTO photos (id, path, mtime, taken) SELECT id, path, mtime, taken FROM list.photos;",
        )
        .map_err(text)?;
        {
            let cache = crate::thumbs::cache_dir();
            let mut stmt = conn.prepare("SELECT path, thumb FROM list.photos WHERE thumb IS NOT NULL").map_err(text)?;
            let rows =
                stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).map_err(text)?;
            for (path, thumb) in rows.flatten() {
                crate::thumbs::stand_in(root.join(path), cache.join(thumb));
            }
        }
        conn.execute_batch("DETACH list;").map_err(text)?;
        if let Some(marks) = self.offline_file(library_id, "marks").filter(|marks| marks.is_file()) {
            conn.execute("ATTACH ?1 AS marks", params![marks.to_string_lossy()]).map_err(text)?;
            conn.execute_batch(
                "UPDATE photos SET rating = (SELECT value FROM marks.marks m WHERE m.photo_id = photos.id AND kind = 'rating') \
                   WHERE id IN (SELECT photo_id FROM marks.marks WHERE kind = 'rating'); \
                 UPDATE photos SET flag = (SELECT value FROM marks.marks m WHERE m.photo_id = photos.id AND kind = 'flag') \
                   WHERE id IN (SELECT photo_id FROM marks.marks WHERE kind = 'flag'); \
                 DETACH marks;",
            )
            .map_err(text)?;
        }
        Ok(OpenLibrary { conn, root, offline: true })
    }

    fn merge_offline_marks(&self, library_id: i64, conn: &Connection) -> Option<usize> {
        let marks = self.offline_file(library_id, "marks").filter(|marks| marks.is_file())?;
        let merged = (|| -> rusqlite::Result<usize> {
            conn.execute("ATTACH ?1 AS marks", params![marks.to_string_lossy()])?;
            let tx = conn.unchecked_transaction()?;
            let merged = tx.execute(
                "UPDATE photos SET rating = (SELECT value FROM marks.marks m WHERE m.photo_id = photos.id AND kind = 'rating') \
                 WHERE id IN (SELECT m.photo_id FROM marks.marks m WHERE kind = 'rating' AND m.at >= \
                              COALESCE((SELECT MAX(d.at) FROM decisions d WHERE d.photo_id = m.photo_id), 0))",
                [],
            )? + tx.execute(
                "UPDATE photos SET flag = (SELECT value FROM marks.marks m WHERE m.photo_id = photos.id AND kind = 'flag') \
                 WHERE id IN (SELECT m.photo_id FROM marks.marks m WHERE kind = 'flag' AND m.at >= \
                              COALESCE((SELECT MAX(d.at) FROM decisions d WHERE d.photo_id = m.photo_id), 0))",
                [],
            )?;
            tx.commit()?;
            conn.execute_batch("DETACH marks;")?;
            Ok(merged)
        })();
        match merged {
            Ok(merged) => {
                let _ = std::fs::remove_file(&marks);
                Some(merged)
            }

            Err(err) => {
                log::warn!("could not bring in the marks from while {library_id} was away: {err}");
                let _ = conn.execute_batch("DETACH marks;");
                None
            }
        }
    }

    pub fn is_offline(&self, library_id: i64) -> bool {
        self.library(library_id).is_ok_and(|open| open.offline)
    }

    pub fn reconnect(&self, library_id: i64) -> Option<usize> {
        let cached = self.opened.borrow().get(&library_id).cloned();
        let mut was_offline = false;
        if let Some(open) = cached {
            match (open.offline, open.root.is_dir()) {
                (true, true) => {
                    was_offline = true;
                    crate::thumbs::forget_stand_ins(&open.root);
                    self.opened.borrow_mut().remove(&library_id);
                }
                (false, false) => {
                    self.opened.borrow_mut().remove(&library_id);
                }
                _ => {}
            }
        }
        let open = self.library(library_id).ok()?;
        if open.offline {
            return None;
        }
        let merged = self.came_back.borrow_mut().remove(&library_id);
        if was_offline || merged.is_some() {
            self.keep_for_offline(library_id);
        }
        merged.or(was_offline.then_some(0))
    }

    fn note_offline_marks(&self, library_id: i64, rows: &[i64], kind: &str, value: i64) -> Result<(), String> {
        let path = self.offline_file(library_id, "marks").ok_or("no place to keep marks")?;
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")));
        let now = now();
        let conn = Connection::open(&path).map_err(text)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS marks (photo_id INTEGER NOT NULL, kind TEXT NOT NULL, \
                                               value INTEGER NOT NULL, at INTEGER NOT NULL, \
                                               PRIMARY KEY (photo_id, kind));",
        )
        .map_err(text)?;
        let tx = conn.unchecked_transaction().map_err(text)?;
        for row in rows {
            tx.execute("INSERT OR REPLACE INTO marks VALUES (?1, ?2, ?3, ?4)", params![row, kind, value, now])
                .map_err(text)?;
        }
        tx.commit().map_err(text)
    }

    fn photo(&self, photo_id: i64) -> Result<(Rc<OpenLibrary>, i64), String> {
        let (library_id, local) = split_id(photo_id);
        Ok((self.library(library_id)?, local))
    }

    fn update_each(
        &self,
        photo_ids: &[i64],
        sql: &str,
        value: impl rusqlite::ToSql,
        mark: Option<(&str, i64)>,
    ) -> Result<(), String> {
        let mut by_library: Vec<(i64, Vec<i64>)> = Vec::new();
        for &id in photo_ids {
            let (library_id, local) = split_id(id);
            match by_library.iter_mut().find(|(library, _)| *library == library_id) {
                Some((_, rows)) => rows.push(local),
                None => by_library.push((library_id, vec![local])),
            }
        }
        for (library_id, rows) in by_library {
            let open = self.library(library_id)?;
            match mark {
                Some((kind, value)) if open.offline => self.note_offline_marks(library_id, &rows, kind, value)?,
                _ => open.connected()?,
            }
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            {
                let mut stmt = tx.prepare_cached(sql).map_err(text)?;
                for row in rows {
                    stmt.execute(params![value, row]).map_err(text)?;
                }
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }

    fn split_legacy(&self) -> Result<(), String> {
        if let Some(path) = &self.home_path {
            let copy = path.with_file_name("catalog-before-libraries.db");
            if !copy.exists() {
                self.home
                    .execute("VACUUM INTO ?1", params![copy.to_string_lossy()])
                    .map_err(|err| format!("could not copy the catalog before splitting it: {err}"))?;
            }
        }

        for library in self.libraries()? {

            let Some(open) = self.library(library.id).ok().filter(|open| !open.offline) else { continue };
            let already: i64 =
                open.conn.query_row("SELECT COUNT(*) FROM photos", [], |row| row.get(0)).map_err(text)?;
            if already > 0 {
                log::warn!(
                    "{} already has a catalog; the one from before is kept in catalog-before-libraries.db",
                    library.path.display()
                );
            } else {
                self.copy_legacy(library.id, &open)?;

                back_up_weekly(&open.conn, &library.path.join(LIBRARY_DIR));
            }
            self.home.execute("DELETE FROM photos WHERE library_id = ?1", params![library.id]).map_err(text)?;
        }

        let left: i64 = self.home.query_row("SELECT COUNT(*) FROM photos", [], |row| row.get(0)).map_err(text)?;
        if left == 0 {
            self.home
                .execute_batch(
                    "DROP TABLE IF EXISTS faces; DROP TABLE IF EXISTS named_faces; \
                     DROP TABLE IF EXISTS people; DROP TABLE IF EXISTS analysis; \
                     DROP TABLE IF EXISTS photos;",
                )
                .map_err(text)?;
        }
        Ok(())
    }

    fn copy_legacy(&self, library_id: i64, open: &OpenLibrary) -> Result<(), String> {
        let tx = open.conn.unchecked_transaction().map_err(text)?;
        let photos: Vec<(i64, String, i64, i64, i64, Option<String>)> = self
            .home
            .prepare("SELECT id, path, mtime, rating, flag, edits FROM photos WHERE library_id = ?1")
            .and_then(|mut statement| {
                statement
                    .query_map(params![library_id], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
                    })?
                    .collect()
            })
            .map_err(text)?;
        for (id, path, mtime, rating, flag, edits) in &photos {
            tx.execute(
                "INSERT INTO photos (id, path, mtime, rating, flag, edits) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, open.relative(Path::new(path)), mtime, rating, flag, edits],
            )
            .map_err(text)?;
        }

        let rows = |sql: &str| -> Result<Vec<Vec<rusqlite::types::Value>>, String> {
            let mut statement = self.home.prepare(sql).map_err(text)?;
            let width = statement.column_count();
            let rows = statement
                .query_map(params![library_id], |row| {
                    (0..width).map(|index| row.get::<_, rusqlite::types::Value>(index)).collect()
                })
                .map_err(text)?;
            rows.collect::<Result<_, _>>().map_err(text)
        };
        let copies = [
            (
                "SELECT a.photo_id, a.version, a.sharpness, a.blown, a.hash, a.burst, a.best, \
                        a.faces, a.face_sharpness, a.suggested \
                 FROM analysis a JOIN photos p ON p.id = a.photo_id WHERE p.library_id = ?1",
                "INSERT INTO analysis (photo_id, version, sharpness, blown, hash, burst, best, \
                                       faces, face_sharpness, suggested) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            ),
            (
                "SELECT DISTINCT pe.id, pe.name FROM people pe \
                 JOIN named_faces n ON n.person_id = pe.id \
                 JOIN photos p ON p.id = n.photo_id WHERE p.library_id = ?1",
                "INSERT INTO people (id, name) VALUES (?1, ?2)",
            ),
            (
                "SELECT n.id, n.photo_id, n.person_id, n.embedding FROM named_faces n \
                 JOIN photos p ON p.id = n.photo_id WHERE p.library_id = ?1",
                "INSERT INTO named_faces (id, photo_id, person_id, embedding) VALUES (?1, ?2, ?3, ?4)",
            ),
            (
                "SELECT f.photo_id, f.embedding FROM faces f \
                 JOIN photos p ON p.id = f.photo_id WHERE p.library_id = ?1",
                "INSERT INTO faces (photo_id, embedding) VALUES (?1, ?2)",
            ),
        ];
        for (read, write) in copies {

            let table = read.split("FROM ").nth(1).and_then(|rest| rest.split_whitespace().next());
            if table.is_some_and(|table| !table_exists(&self.home, table)) {
                continue;
            }
            for row in rows(read)? {
                tx.execute(write, rusqlite::params_from_iter(row)).map_err(text)?;
            }
        }
        tx.commit().map_err(text)
    }

    pub fn add_library(&self, path: &Path) -> Result<Library, String> {

        let dir = path.join(LIBRARY_DIR);
        std::fs::create_dir_all(&dir).map_err(|err| {
            format!(
                "Numa keeps ratings and edits in a hidden {LIBRARY_DIR} folder inside the folder it shows, \
                 and cannot create one in {}: {err}. Choose a folder you can write to, or copy the \
                 photographs into one.",
                path.display()
            )
        })?;
        let text_path = path.to_string_lossy();
        self.home.execute("INSERT OR IGNORE INTO libraries (path) VALUES (?1)", params![text_path]).map_err(text)?;

        let id = self
            .home
            .query_row("SELECT id FROM libraries WHERE path = ?1", params![text_path], |row| row.get(0))
            .map_err(text)?;

        Ok(self.with_clocks(Library { id, path: path.to_path_buf(), name: None }))
    }

    pub fn libraries(&self) -> Result<Vec<Library>, String> {
        let mut stmt = self.home.prepare("SELECT id, path, name FROM libraries ORDER BY path").map_err(text)?;

        let rows = stmt
            .query_map([], |row| {
                Ok(Library { id: row.get(0)?, path: PathBuf::from(row.get::<_, String>(1)?), name: row.get(2)? })
            })
            .map_err(text)?;

        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn unanalysed(&self, library_id: i64, version: i64) -> Result<Vec<Photo>, String> {
        let open = self.library(library_id)?;
        let unrecognised = cfg!(target_vendor = "apple") && people::is_installed();
        let mut stmt = open
            .conn
            .prepare(
                "SELECT p.id, p.path, p.mtime, p.rating, p.flag, p.taken \
                 FROM photos p LEFT JOIN analysis a ON a.photo_id = p.id \
                 WHERE (a.photo_id IS NULL OR a.version <> ?1 \
                        OR (?2 AND a.faces > 0 AND NOT EXISTS (SELECT 1 FROM faces f WHERE f.photo_id = p.id AND f.model = ?3))) \
                   AND p.id NOT IN (SELECT photo_id FROM at_home) \
                 ORDER BY COALESCE(p.taken, p.mtime) ASC, p.path ASC",
            )
            .map_err(text)?;

        let rows = stmt
            .query_map(params![version, unrecognised, people::MODEL], |row| {
                Ok(Photo {
                    id: global_id(library_id, row.get(0)?),
                    path: open.absolute(&row.get::<_, String>(1)?),
                    mtime: row.get(2)?,
                    taken: row.get(5)?,
                    rating: row.get::<_, i64>(3)?.clamp(0, 5) as u8,
                    flag: Flag::from_i64(row.get(4)?),
                    label: Label::None,
                    sharpness: None,
                    blown: None,
                    best_of_burst: false,
                    burst: None,
                    echo: None,
                    exposure: None,
                    focal35: None,
                    raw_clipped: None,
                    raw_dark: None,
                    eyes_closed: None,
                    faces: None,
                    face_sharpness: None,
                    brightness: None,
                    contrast: None,
                    suggested: None,
                    edited: false,
                    aspect: None,
                })
            })
            .map_err(text)?;

        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn save_analysis_batch(&self, version: i64, measured: &[Measured]) -> Result<(), String> {
        let mut by_library: HashMap<i64, Vec<&Measured>> = HashMap::new();
        for row in measured {
            by_library.entry(split_id(row.0).0).or_default().push(row);
        }
        for (library_id, rows) in by_library {
            let open = self.library(library_id)?;
            open.connected()?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for (photo_id, frame, faces, face_sharpness, embeddings) in rows {
                let local = split_id(*photo_id).1;
                write_analysis(&tx, local, version, frame, *faces, *face_sharpness)?;

                tx.execute("DELETE FROM faces WHERE photo_id = ?1 AND model = ?2", params![local, people::MODEL])
                    .map_err(text)?;
                for (embedding, portrait) in embeddings {
                    tx.execute(
                        "INSERT INTO faces (photo_id, embedding, portrait, model) VALUES (?1, ?2, ?3, ?4)",
                        params![local, embedding_bytes(embedding), portrait, people::MODEL],
                    )
                    .map_err(text)?;
                }
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }

    pub fn mine(&self, cameras: &[String], me: Option<&str>) -> crate::import::Mine {
        let mut bodies = HashMap::new();
        let mut with_me = Vec::new();
        for library in self.libraries().unwrap_or_default() {
            bodies.extend(self.bodies(library.id).unwrap_or_default());
            if let Some(name) = me {
                for (who, ids) in self.people(library.id).unwrap_or_default() {
                    if who.eq_ignore_ascii_case(name) {
                        with_me.extend(ids);
                    }
                }
            }
        }
        crate::import::Mine::new(cameras.iter().cloned(), bodies, with_me)
    }

    pub fn all_cameras(&self) -> Vec<(String, i64)> {
        let mut seen: HashMap<String, i64> = HashMap::new();
        for library in self.libraries().unwrap_or_default() {
            for camera in self.cameras(library.id).unwrap_or_default() {
                *seen.entry(camera.key).or_default() += camera.photos;
            }
        }
        let mut all: Vec<(String, i64)> = seen.into_iter().collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        all
    }

    pub fn people(&self, library_id: i64) -> Result<Vec<(String, Vec<i64>)>, String> {
        let named = self.named_faces()?;

        let known = if named.is_empty() { Vec::new() } else { self.known_from(&named)? };
        self.people_among(library_id, &named, &known)
    }

    pub fn people_among(
        &self,
        library_id: i64,
        named: &[NamedFace],
        known: &[(String, [f32; people::LENGTH])],
    ) -> Result<Vec<(String, Vec<i64>)>, String> {
        let open = self.library(library_id)?;

        let found: Vec<(i64, Vec<u8>)> = match named.is_empty() {
            true => Vec::new(),
            false => open
                .conn
                .prepare("SELECT photo_id, embedding FROM faces WHERE model = ?1")
                .and_then(|mut statement| {
                    statement.query_map([people::MODEL], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
                })
                .map_err(text)?,
        };

        let mut everyone: Vec<(String, Vec<i64>)> = Vec::new();

        let mut seen: Vec<std::collections::HashSet<i64>> = Vec::new();
        let mut add = |name: &str, photo: i64| {
            let index = match everyone.iter().position(|(have, _)| have.eq_ignore_ascii_case(name)) {
                Some(index) => index,
                None => {
                    everyone.push((name.to_string(), Vec::new()));
                    seen.push(Default::default());
                    everyone.len() - 1
                }
            };
            if seen[index].insert(photo) {
                everyone[index].1.push(photo);
            }
        };
        for (local, bytes) in &found {
            if let Some((name, _)) = embedding_from(bytes).and_then(|face| people::recognise(&face, known)) {
                if !name.is_empty() {
                    add(name, global_id(library_id, *local));
                }
            }
        }

        for (local, name) in typed_names(&open.conn)? {
            add(&name, global_id(library_id, local));
        }

        everyone.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
        Ok(everyone)
    }

    pub fn descriptions(&self, photo_ids: &[i64]) -> Result<HashMap<i64, crate::export::Description>, String> {
        let albums: HashMap<String, String> = self.albums()?.into_iter().collect();
        let mut everyone: HashMap<i64, Vec<(String, Vec<i64>)>> = HashMap::new();
        let mut found = HashMap::new();
        for &id in photo_ids {
            let (open, local) = self.photo(id)?;
            let rating: u8 = open
                .conn
                .query_row("SELECT rating FROM photos WHERE id = ?1", [local], |row| row.get(0))
                .optional()
                .map_err(text)?
                .unwrap_or(0);
            let in_albums: Vec<String> = open
                .conn
                .prepare_cached("SELECT album FROM album_photos WHERE photo_id = ?1")
                .and_then(|mut statement| statement.query_map([local], |row| row.get::<_, String>(0))?.collect())
                .map_err(text)?;
            let library = split_id(id).0;
            if let std::collections::hash_map::Entry::Vacant(e) = everyone.entry(library) {
                e.insert(self.people(library)?);
            }
            let people =
                everyone[&library].iter().filter(|(_, ids)| ids.contains(&id)).map(|(name, _)| name.clone()).collect();
            let mut albums: Vec<String> = in_albums.iter().filter_map(|key| albums.get(key).cloned()).collect();
            albums.sort_by_key(|name| name.to_lowercase());

            let position = open
                .conn
                .query_row("SELECT latitude, longitude FROM positions WHERE photo_id = ?1", [local], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .optional()
                .map_err(text)?;
            let caption = self.caption(id)?;
            let (label, info, time) = (self.label(id)?, self.info(id)?, self.time_of(id)?);
            found.insert(
                id,
                crate::export::Description { rating, people, albums, caption, position, label, info, time },
            );
        }
        Ok(found)
    }

    pub fn albums_of(&self, photo_ids: &[i64]) -> Result<HashMap<i64, Vec<String>>, String> {
        let names: HashMap<String, String> = self.albums()?.into_iter().collect();
        photo_ids
            .iter()
            .map(|&id| {
                let (open, local) = self.photo(id)?;
                let keys: Vec<String> = open
                    .conn
                    .prepare_cached("SELECT album FROM album_photos WHERE photo_id = ?1")
                    .and_then(|mut statement| statement.query_map([local], |row| row.get::<_, String>(0))?.collect())
                    .map_err(text)?;
                let mut albums: Vec<String> = keys.iter().filter_map(|key| names.get(key).cloned()).collect();
                albums.sort_by_key(|name| name.to_lowercase());
                Ok((id, albums))
            })
            .collect()
    }

    pub fn faces(&self, library_id: i64) -> Result<Vec<StoredFace>, String> {
        let open = self.library(library_id)?;
        let mut statement = open
            .conn
            .prepare("SELECT rowid, photo_id, embedding, portrait FROM faces WHERE model = ?1 ORDER BY photo_id, rowid")
            .map_err(text)?;
        let rows = statement
            .query_map([people::MODEL], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                    row.get::<_, Option<Vec<u8>>>(3)?,
                ))
            })
            .map_err(text)?;
        let mut faces = Vec::new();
        for row in rows {
            let (face, photo, bytes, portrait) = row.map_err(text)?;
            if let Some(embedding) = embedding_from(&bytes) {
                faces.push(StoredFace {
                    id: global_id(library_id, face),
                    photo_id: global_id(library_id, photo),
                    embedding,
                    portrait,
                });
            }
        }
        Ok(faces)
    }

    pub fn set_portrait(&self, face_id: i64, portrait: &[u8]) -> Result<(), String> {
        let (open, local) = self.photo(face_id)?;
        open.connected()?;
        open.conn.execute("UPDATE faces SET portrait = ?1 WHERE rowid = ?2", params![portrait, local]).map_err(text)?;
        Ok(())
    }

    pub fn rename_person(&self, from: &str, to: &str) -> Result<(), String> {
        let to = to.trim();
        for library in self.libraries()? {
            let Ok(open) = self.library(library.id) else { continue };
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            let Ok(old) =
                tx.query_row("SELECT id FROM people WHERE name = ?1", params![from], |row| row.get::<_, i64>(0))
            else {
                continue;
            };
            if to.is_empty() {
                tx.execute("DELETE FROM people WHERE id = ?1", params![old]).map_err(text)?;
            } else {
                match tx.query_row("SELECT id FROM people WHERE name = ?1 AND id <> ?2", params![to, old], |row| {
                    row.get::<_, i64>(0)
                }) {
                    Ok(existing) => {
                        tx.execute(
                            "UPDATE named_faces SET person_id = ?1 WHERE person_id = ?2",
                            params![existing, old],
                        )
                        .map_err(text)?;
                        tx.execute("DELETE FROM people WHERE id = ?1", params![old]).map_err(text)?;
                    }
                    Err(_) => {
                        tx.execute("UPDATE people SET name = ?1 WHERE id = ?2", params![to, old]).map_err(text)?;
                    }
                }
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }

    pub fn save_analysis(
        &self,
        photo_id: i64,
        version: i64,
        frame: &numa_cull::Frame,
        faces: Option<u32>,
        face_sharpness: Option<f32>,
    ) -> Result<(), String> {
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        write_analysis(&open.conn, local, version, frame, faces, face_sharpness)
    }

    #[allow(clippy::type_complexity)]

    pub fn scale(&self, library_id: i64) -> Result<numa_cull::Scale, String> {
        let open = self.library(library_id)?;
        let mut stmt = open
            .conn
            .prepare("SELECT COALESCE(face_sharpness, sharpness) FROM analysis WHERE sharpness IS NOT NULL")
            .map_err(text)?;
        let values = stmt
            .query_map([], |row| row.get::<_, f32>(0))
            .map_err(text)?
            .collect::<Result<Vec<f32>, _>>()
            .map_err(text)?;
        Ok(numa_cull::Scale::of(values))
    }

    pub fn analysed(&self, library_id: i64) -> Result<Vec<(i64, numa_cull::Frame, Option<f32>)>, String> {
        let open = self.library(library_id)?;
        let mut stmt = open
            .conn
            .prepare(
                "SELECT a.photo_id, a.sharpness, a.blown, a.hash, a.face_sharpness, \
                        a.brightness, a.contrast, a.colourfulness, a.shape, a.exposure, a.focal35, \
                        a.raw_clipped, a.raw_dark, a.eyes_closed \
                 FROM analysis a JOIN photos p ON p.id = a.photo_id \
                 ORDER BY COALESCE(p.taken, p.mtime) ASC, p.path ASC",
            )
            .map_err(text)?;

        let rows = stmt
            .query_map([], |row| {
                Ok((
                    global_id(library_id, row.get::<_, i64>(0)?),
                    numa_cull::Frame {
                        sharpness: row.get::<_, f64>(1)? as f32,
                        blown: row.get::<_, f64>(2)? as f32,
                        hash: row.get::<_, i64>(3)? as u64,
                        brightness: row.get::<_, Option<f64>>(5)?.unwrap_or_default() as f32,
                        contrast: row.get::<_, Option<f64>>(6)?.unwrap_or_default() as f32,
                        colourfulness: row.get::<_, Option<f64>>(7)?.unwrap_or_default() as f32,
                        shape: row.get::<_, Option<i64>>(8)?.unwrap_or_default() as u64,
                        exposure: row.get::<_, Option<f64>>(9)?.unwrap_or_default() as f32,
                        focal35: row.get::<_, Option<f64>>(10)?.unwrap_or_default() as f32,
                        raw_clipped: row.get::<_, Option<f64>>(11)?.map(|value| value as f32),
                        raw_dark: row.get::<_, Option<f64>>(12)?.map(|value| value as f32),
                        eyes_closed: row.get::<_, Option<i64>>(13)?.map(|closed| closed != 0),
                        ..Default::default()
                    },
                    row.get::<_, Option<f64>>(4)?.map(|value| value as f32),
                ))
            })
            .map_err(text)?;

        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn save_bursts(&self, groups: &[(i64, Option<usize>, bool, f32)]) -> Result<(), String> {
        let mut by_library: HashMap<i64, Vec<&(i64, Option<usize>, bool, f32)>> = HashMap::new();
        for row in groups {
            by_library.entry(split_id(row.0).0).or_default().push(row);
        }
        for (library_id, rows) in by_library {
            let open = self.library(library_id)?;
            open.connected()?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for (photo_id, burst, best, suggested) in rows {
                tx.execute(
                    "UPDATE analysis SET burst = ?1, best = ?2, suggested = ?3 WHERE photo_id = ?4",
                    params![burst.map(|burst| burst as i64), i64::from(*best), suggested, split_id(*photo_id).1],
                )
                .map_err(text)?;
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }

    pub fn save_echoes(&self, echoes: &[(i64, Option<i64>)]) -> Result<(), String> {
        let mut by_library: HashMap<i64, Vec<&(i64, Option<i64>)>> = HashMap::new();
        for row in echoes {
            by_library.entry(split_id(row.0).0).or_default().push(row);
        }
        for (library_id, rows) in by_library {
            let open = self.library(library_id)?;
            open.connected()?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for (photo_id, echo) in rows {
                tx.execute(
                    "UPDATE analysis SET echo = ?1 WHERE photo_id = ?2",
                    params![echo.map(|echo| split_id(echo).1), split_id(*photo_id).1],
                )
                .map_err(text)?;
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }

    pub fn remove_photo(&self, photo_id: i64) -> Result<(), String> {
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        open.conn.execute("DELETE FROM photos WHERE id = ?1", params![local]).map_err(text)?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.home.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |row| row.get(0)).ok()
    }

    pub fn remember<T: serde::Serialize>(&self, key: &str, value: &T) {
        let Ok(json) = serde_json::to_string(value) else { return };

        if self.setting(key).as_deref() == Some(json.as_str()) {
            return;
        }
        if let Err(err) = self.set_setting(key, &json) {
            log::warn!("could not remember {key}: {err}");
        }
    }

    pub fn recall<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        serde_json::from_str(&self.setting(key)?).ok()
    }

    pub fn named_faces(&self) -> Result<Vec<NamedFace>, String> {
        let mut named = Vec::new();
        for library in self.libraries()? {
            let Ok(open) = self.library(library.id) else { continue };
            let mut statement = open
                .conn
                .prepare(
                    "SELECT named_faces.photo_id, people.name, named_faces.embedding FROM named_faces \
                     JOIN people ON people.id = named_faces.person_id WHERE named_faces.model = ?1",
                )
                .map_err(text)?;
            let rows = statement
                .query_map([people::MODEL], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, Vec<u8>>(2)?))
                })
                .map_err(text)?;
            for row in rows {
                let (photo, name, bytes) = row.map_err(text)?;

                if let Some(embedding) = embedding_from(&bytes) {
                    named.push((global_id(library.id, photo), name, embedding));
                }
            }
        }
        Ok(named)
    }

    pub fn known_faces(&self) -> Result<Vec<(String, [f32; people::LENGTH])>, String> {
        self.known_from(&self.named_faces()?)
    }

    pub fn known_from(&self, named: &[NamedFace]) -> Result<Vec<(String, [f32; people::LENGTH])>, String> {
        let mut known: Vec<(String, [f32; people::LENGTH])> =
            named.iter().map(|(_, name, embedding)| (name.clone(), *embedding)).collect();
        for library in self.libraries()? {
            let Ok(open) = self.library(library.id) else { continue };
            let rows: Vec<Vec<u8>> = open
                .conn
                .prepare("SELECT embedding FROM ignored_faces WHERE model = ?1")
                .and_then(|mut statement| statement.query_map([people::MODEL], |row| row.get(0))?.collect())
                .map_err(text)?;
            known.extend(rows.iter().filter_map(|bytes| embedding_from(bytes)).map(|e| (String::new(), e)));
        }
        Ok(known)
    }

    pub fn ignore_faces(&self, faces: &[(i64, [f32; people::LENGTH])]) -> Result<(), String> {

        let mut libraries: Vec<i64> = faces.iter().map(|(photo_id, _)| split_id(*photo_id).0).collect();
        libraries.sort_unstable();
        libraries.dedup();
        for library_id in libraries {
            let open = self.library(library_id)?;
            open.connected()?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for (photo_id, embedding) in faces.iter().filter(|(photo_id, _)| split_id(*photo_id).0 == library_id) {
                tx.prepare_cached("INSERT INTO ignored_faces (photo_id, embedding, model) VALUES (?1, ?2, ?3)")
                    .and_then(|mut stmt| {
                        stmt.execute(params![split_id(*photo_id).1, embedding_bytes(embedding), people::MODEL])
                    })
                    .map_err(text)?;
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }

    pub fn ignored_count(&self, library_id: i64) -> Result<i64, String> {
        self.library(library_id)?
            .conn
            .query_row("SELECT COUNT(*) FROM ignored_faces", [], |row| row.get(0))
            .map_err(text)
    }

    pub fn unignore_all(&self, library_id: i64) -> Result<(), String> {
        self.library(library_id)?.conn.execute("DELETE FROM ignored_faces", []).map_err(text)?;
        Ok(())
    }

    pub fn name_face(&self, photo_id: i64, embedding: &[f32; people::LENGTH], name: &str) -> Result<(), String> {
        const SAME_FACE: f32 = 0.8;
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        let tx = open.conn.unchecked_transaction().map_err(text)?;

        let earlier: Vec<(i64, Vec<u8>)> = tx
            .prepare("SELECT id, embedding FROM named_faces WHERE photo_id = ?1 AND model = ?2")
            .and_then(|mut statement| {
                statement.query_map(params![local, people::MODEL], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
            })
            .map_err(text)?;
        for (id, bytes) in earlier {
            if embedding_from(&bytes).is_some_and(|other| people::likeness(&other, embedding) >= SAME_FACE) {
                tx.execute("DELETE FROM named_faces WHERE id = ?1", params![id]).map_err(text)?;
            }
        }

        let name = name.trim();
        if !name.is_empty() {
            tx.execute("INSERT OR IGNORE INTO people (name) VALUES (?1)", params![name]).map_err(text)?;
            let person: i64 =
                tx.query_row("SELECT id FROM people WHERE name = ?1", params![name], |row| row.get(0)).map_err(text)?;
            tx.execute(
                "INSERT INTO named_faces (photo_id, person_id, embedding, model) VALUES (?1, ?2, ?3, ?4)",
                params![local, person, embedding_bytes(embedding), people::MODEL],
            )
            .map_err(text)?;
        }

        tx.execute("DELETE FROM people WHERE id NOT IN (SELECT person_id FROM named_faces)", []).map_err(text)?;
        tx.commit().map_err(text)
    }

    pub fn forget(&self, key: &str) {
        if let Err(err) = self.home.execute("DELETE FROM settings WHERE key = ?1", params![key]) {
            log::warn!("could not forget {key}: {err}");
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        self.home
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(text)?;
        Ok(())
    }

    pub fn taken_of(&self, photo_id: i64) -> Option<i64> {
        let (open, local) = self.photo(photo_id).ok()?;
        open.conn
            .query_row("SELECT COALESCE(taken, mtime) FROM photos WHERE id = ?1", [local], |row| row.get(0))
            .optional()
            .ok()?
    }

    pub fn photo_count(&self, library_id: i64) -> Result<i64, String> {
        self.library(library_id)?.conn.query_row("SELECT COUNT(*) FROM photos", [], |row| row.get(0)).map_err(text)
    }

    pub fn paths(&self, library_id: i64) -> Result<Vec<PathBuf>, String> {
        let open = self.library(library_id)?;
        let mut statement = open.conn.prepare("SELECT path FROM photos").map_err(text)?;
        let paths = statement
            .query_map([], |row| Ok(open.absolute(&row.get::<_, String>(0)?)))
            .map_err(text)?
            .collect::<Result<_, _>>()
            .map_err(text)?;
        Ok(paths)
    }

    pub fn burst_sizes(&self, library_id: i64) -> Result<HashMap<i64, u32>, String> {
        let open = self.library(library_id)?;
        let mut statement = open
            .conn
            .prepare("SELECT burst, COUNT(*) FROM analysis WHERE burst IS NOT NULL GROUP BY burst")
            .map_err(text)?;
        let sizes = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(text)?
            .collect::<Result<_, _>>()
            .map_err(text)?;
        Ok(sizes)
    }

    pub fn glance(&self, library_id: i64, album: Option<&str>, only: Option<&[i64]>) -> Result<Glance, String> {
        let open = self.library(library_id)?;

        let mut narrow =
            String::from(" AND (?1 IS NULL OR id IN (SELECT photo_id FROM album_photos WHERE album = ?1))");
        if let Some(only) = only {

            let mine: Vec<String> =
                only.iter().filter(|id| split_id(**id).0 == library_id).map(|id| split_id(*id).1.to_string()).collect();

            match mine.is_empty() {
                true => narrow.push_str(" AND 0"),
                false => narrow.push_str(&format!(" AND id IN ({})", mine.join(","))),
            }
        }

        let when = "COALESCE(taken, mtime)";
        let (photos, first, last) = open
            .conn
            .query_row(
                &format!("SELECT COUNT(*), MIN({when}), MAX({when}) FROM photos WHERE 1{narrow}"),
                params![album],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(text)?;

        let mut statement = open
            .conn

            .prepare(&format!(
                "SELECT path, mtime, edits, id FROM ( \
                   SELECT photos.id, path, mtime, edits, rating, flag, suggested, taken, \
                          ROW_NUMBER() OVER (PARTITION BY COALESCE(burst, -photos.id) ORDER BY {best}) AS nth \
                   FROM photos LEFT JOIN analysis ON analysis.photo_id = photos.id \
                   WHERE 1{narrow} AND flag >= 0) \
                 WHERE nth = 1 ORDER BY {best} LIMIT {COVERS}",
                best = "rating DESC, flag DESC, edits IS NOT NULL DESC, suggested DESC NULLS LAST, COALESCE(taken, mtime) DESC",
            ))
            .map_err(text)?;
        let covers = statement
            .query_map(params![album], |row| {
                Ok((
                    open.absolute(&row.get::<_, String>(0)?),
                    row.get(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(text)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(text)?;
        let ids = covers.iter().map(|(.., local)| global_id(library_id, *local)).collect();
        let covers = covers
            .into_iter()

            .map(|(path, mtime, edits, local)| (path, mtime, self.composed_json(global_id(library_id, local), edits)))
            .collect();

        Ok(Glance { photos, first, last, covers, ids })
    }

    pub fn set_library_name(&self, id: i64, name: &str) -> Result<(), String> {
        let trimmed = name.trim();
        self.home
            .execute(
                "UPDATE libraries SET name = ?1 WHERE id = ?2",
                params![(!trimmed.is_empty()).then_some(trimmed), id],
            )
            .map_err(text)?;
        Ok(())
    }

    pub fn rename_library_folder(&self, id: i64, name: &str) -> Result<PathBuf, crate::error::Error> {
        let name = name.trim();
        if name.is_empty() || name == "." || name == ".." || name.contains(std::path::MAIN_SEPARATOR) {
            return Err(Error::NotAFolderName { name: name.to_string() });
        }
        let from: String = self
            .home
            .query_row("SELECT path FROM libraries WHERE id = ?1", params![id], |row| row.get(0))
            .map_err(|_| Error::NoSuchLibrary { id })?;
        let from = PathBuf::from(from);
        let to = from.with_file_name(name);
        if to == from {
            self.set_library_name(id, "")?;
            return Ok(to);
        }

        if to.exists() {
            return Err(Error::AlreadyExists { path: to });
        }
        std::fs::rename(&from, &to).map_err(|err| format!("could not rename {}: {err}", from.display()))?;

        self.opened.borrow_mut().remove(&id);
        let updated = self
            .home
            .execute("UPDATE libraries SET path = ?1, name = NULL WHERE id = ?2", params![to.to_string_lossy(), id]);
        if let Err(err) = updated {

            let _ = std::fs::rename(&to, &from);
            return Err(text(err).into());
        }
        Ok(to)
    }

    pub fn relocate_library(&self, id: i64, to: &Path) -> Result<(), crate::error::Error> {
        use crate::error::Error;
        if !to.is_dir() {
            return Err(Error::NotAFolder { path: to.to_path_buf() });
        }

        let taken: Option<i64> = self
            .home
            .query_row(
                "SELECT id FROM libraries WHERE path = ?1 AND id <> ?2",
                params![to.to_string_lossy(), id],
                |row| row.get(0),
            )
            .optional()
            .map_err(text)?;
        if taken.is_some() {
            return Err(Error::AlreadyInCatalog { path: to.to_path_buf() });
        }
        self.opened.borrow_mut().remove(&id);
        self.home
            .execute("UPDATE libraries SET path = ?1 WHERE id = ?2", params![to.to_string_lossy(), id])
            .map_err(text)?;
        Ok(())
    }

    pub fn remove_library(&self, id: i64) -> Result<(), String> {
        self.opened.borrow_mut().remove(&id);

        for suffix in ["db", "marks"] {
            if let Some(file) = self.offline_file(id, suffix) {
                let _ = std::fs::remove_file(file);
            }
        }
        self.home.execute("DELETE FROM libraries WHERE id = ?1", params![id]).map_err(text)?;
        Ok(())
    }

    pub fn sync_library(&self, library: &Library) -> Result<usize, String> {
        let known = self.known_files(library).unwrap_or_default();
        self.apply_scan(library, &scan(&library.path, &known)).map(|changes| changes.added)
    }

    pub fn known_files(&self, library: &Library) -> Result<Known, String> {
        let open = self.library(library.id)?;
        open.connected()?;

        let mut stmt = open
            .conn
            .prepare(
                "SELECT path, mtime, camera_time, camera FROM photos WHERE id NOT IN (SELECT photo_id FROM at_home)",
            )
            .map_err(text)?;
        let rows = stmt
            .query_map([], |row| {
                let stamp = row
                    .get::<_, Option<String>>(3)?
                    .map(|camera| crate::exif::Stamp { taken: row.get(2).ok().flatten(), camera });
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, stamp))
            })
            .map_err(text)?;
        Ok(rows.flatten().map(|(path, mtime, stamp)| (open.absolute(&path), (mtime, stamp))).collect())
    }

    pub fn apply_scan(&self, library: &Library, found: &Scan) -> Result<Changes, String> {
        let open = self.library(library.id)?;
        open.connected()?;
        if found.unchanged {
            return Ok(Changes::default());
        }

        let tx = open.conn.unchecked_transaction().map_err(text)?;
        let mut changes = Changes::default();
        let mut seen = std::collections::HashSet::new();
        let mut added: Vec<(i64, String, i64)> = Vec::new();
        let complete = found.complete;

        for (path, mtime, stamp) in &found.files {
            let (path, mtime, taken, camera) = (path, *mtime, stamp.taken, &stamp.camera);
            let relative = open.relative(path);

            let inserted = tx
                .prepare_cached(&format!(
                    "INSERT OR IGNORE INTO photos (path, mtime, camera_time, camera, taken) \
                     VALUES (?1, ?2, ?3, ?4, ?3 + {})",
                    clocks::OFFSET
                ))
                .and_then(|mut stmt| stmt.execute(params![relative, mtime, taken, camera]))
                .map_err(text)?;

            if inserted == 1 {
                changes.added += 1;
                added.push((tx.last_insert_rowid(), relative.clone(), mtime));
            } else {
                changes.updated += tx
                    .prepare_cached(&format!(
                        "UPDATE photos SET mtime = ?1, camera_time = ?3, camera = ?4, taken = COALESCE({}, ?3 + {}) \
                         WHERE path = ?2 AND (mtime <> ?1 OR camera_time IS NOT ?3 OR camera IS NOT ?4)",
                        clocks::SET,
                        clocks::OFFSET
                    ))
                    .and_then(|mut stmt| stmt.execute(params![mtime, relative, taken, camera]))
                    .map_err(text)?;
            }

            seen.insert(relative);
        }

        if complete && !seen.is_empty() {
            let stale: Vec<(i64, String, i64)> = {

                let mut stmt = tx
                    .prepare("SELECT id, path, mtime FROM photos WHERE id NOT IN (SELECT photo_id FROM at_home)")
                    .map_err(text)?;
                let rows = stmt
                    .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))
                    .map_err(text)?;
                rows.flatten()
                    .filter(|(_, path, _)| {
                        !seen.contains(path) && (found.videos || !crate::video::is_video(Path::new(path)))
                    })
                    .collect()
            };

            let key = |path: &str, mtime: i64| (Path::new(path).file_name().map(|n| n.to_owned()), mtime);
            let only = |rows: &[(i64, String, i64)], k: &(Option<std::ffi::OsString>, i64)| {
                let mut matching = rows.iter().filter(|(_, path, mtime)| key(path, *mtime) == *k);
                matching.next().filter(|_| matching.next().is_none()).cloned()
            };
            for (id, path, mtime) in &stale {
                let k = key(path, *mtime);
                match only(&added, &k).filter(|_| only(&stale, &k).is_some()) {
                    Some((new_id, new_path, _)) => {
                        tx.execute("DELETE FROM photos WHERE id = ?1", params![new_id]).map_err(text)?;
                        tx.execute("UPDATE photos SET path = ?1 WHERE id = ?2", params![new_path, id]).map_err(text)?;
                        changes.added -= 1;
                        changes.updated += 1;
                    }
                    None => {
                        changes.removed += tx.execute("DELETE FROM photos WHERE id = ?1", params![id]).map_err(text)?;
                    }
                }
            }
        }

        changes.sidecars = sidecars::apply_new(&tx, &open, &added, &found.sidecars)?;
        at_home::found_here(&open, &tx, &seen)?;
        tx.commit().map_err(text)?;
        if changes.any() {
            self.keep_for_offline(library.id);
        }
        Ok(changes)
    }

    pub fn photos_everywhere(&self, filter: &Filter) -> Result<Vec<Photo>, String> {
        let mut photos = Vec::new();
        for library in self.libraries()? {

            if filter.all_libraries && self.has_library_setting(library.id, crate::home::sync::LINK) {
                continue;
            }
            match self.photos(library.id, filter) {
                Ok(found) => photos.extend(found),

                Err(err) => log::warn!("left {} out: {err}", library.label()),
            }
        }
        photos.sort_by(|a, b| filter.sort.compare(filter.reversed, a, b));
        Ok(photos)
    }

    pub fn names(&self) -> Result<Vec<String>, String> {
        let mut names: Vec<String> = Vec::new();
        for library in self.libraries()? {
            let Ok(open) = self.library(library.id) else { continue };
            for (_, name) in typed_names(&open.conn)? {
                if !name.is_empty() && !names.iter().any(|have| have.eq_ignore_ascii_case(&name)) {
                    names.push(name);
                }
            }
        }
        names.sort_by_key(|name| name.to_lowercase());
        Ok(names)
    }

    pub fn photos(&self, library_id: i64, filter: &Filter) -> Result<Vec<Photo>, String> {
        let open = self.library(library_id)?;

        let best = "a.burst IS NOT NULL \
                    AND COUNT(*) OVER (PARTITION BY a.burst) > 1 \
                    AND COALESCE(a.face_sharpness, a.sharpness) \
                        = MAX(COALESCE(a.face_sharpness, a.sharpness)) OVER (PARTITION BY a.burst)";

        let mut sql = format!(
            "SELECT * FROM (\
               SELECT p.id, p.path, p.mtime, p.rating, p.flag, a.sharpness, a.blown, \
                      ({best}) AS best_of_burst, \
                      a.faces, a.face_sharpness, a.suggested, p.edits IS NOT NULL AS edited, \
                      p.taken, a.burst, a.brightness, a.contrast, a.echo, a.exposure, a.focal35, \
                      a.raw_clipped, a.raw_dark, a.eyes_closed, p.aspect, COALESCE(l.label, 0) AS label \
               FROM photos p LEFT JOIN analysis a ON a.photo_id = p.id LEFT JOIN labels l ON l.photo_id = p.id \
               WHERE p.rating >= ?1 \
                 AND (?2 IS NULL OR p.id IN (SELECT photo_id FROM album_photos WHERE album = ?2))"
        );
        if let Some(flag) = filter.flag {
            sql.push_str(&format!(" AND p.flag = {}", flag.to_i64()));
        }
        if let Some(label) = filter.label {
            sql.push_str(&format!(" AND COALESCE(l.label, 0) = {}", label.to_i64()));
        }
        if let (Some(album), Some(chapter)) = (&filter.album, &filter.chapter) {
            sql.push_str(&self.chapter_clause(album, chapter)?);
        }
        if filter.only_questionable {

            let soft = self.scale(library_id).map(|scale| scale.soft).unwrap_or(numa_cull::SOFT);

            sql.push_str(&format!(
                " AND (a.sharpness < {soft} OR COALESCE(a.raw_clipped, a.blown) > {} OR a.contrast < {})",
                numa_cull::BLOWN,
                numa_cull::BLANK
            ));
        }

        if let Some(person) = &filter.person {

            let ids = self
                .people(library_id)?
                .into_iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(person))
                .map(|(_, photos)| photos)
                .unwrap_or_default();
            let list = ids.iter().map(|id| split_id(*id).1.to_string()).collect::<Vec<_>>().join(",");
            sql.push_str(&format!(" AND p.id IN ({list})"));
        }

        sql.push(')');
        if filter.best_of_burst {
            sql.push_str(" WHERE best_of_burst");
        }
        sql.push_str(" ORDER BY ");
        sql.push_str(filter.sort.order_by(filter.reversed));

        let mut stmt = open.conn.prepare(&sql).map_err(text)?;
        let rows = stmt
            .query_map(params![filter.min_rating, filter.album], |row| {
                Ok(Photo {
                    id: global_id(library_id, row.get(0)?),
                    path: open.absolute(&row.get::<_, String>(1)?),
                    mtime: row.get(2)?,
                    rating: row.get::<_, i64>(3)?.clamp(0, 5) as u8,
                    flag: Flag::from_i64(row.get(4)?),
                    sharpness: row.get(5)?,
                    blown: row.get(6)?,
                    best_of_burst: row.get::<_, Option<i64>>(7)?.unwrap_or(0) == 1,
                    faces: row.get::<_, Option<i64>>(8)?.map(|count| count as u32),
                    face_sharpness: row.get(9)?,
                    suggested: row.get(10)?,
                    edited: row.get(11)?,
                    taken: row.get(12)?,
                    burst: row.get(13)?,
                    brightness: row.get(14)?,
                    contrast: row.get(15)?,
                    echo: row.get::<_, Option<i64>>(16)?.map(|local| global_id(library_id, local)),
                    exposure: row.get(17)?,
                    focal35: row.get(18)?,
                    raw_clipped: row.get(19)?,
                    raw_dark: row.get(20)?,
                    eyes_closed: row.get::<_, Option<i64>>(21)?.map(|closed| closed != 0),
                    aspect: row.get::<_, Option<f64>>(22)?.map(|aspect| aspect as f32),
                    label: Label::from_i64(row.get(23)?),
                })
            })
            .map_err(text)?;

        let photos: Vec<Photo> = rows
            .filter(|row| row.as_ref().map_or(true, |photo| filter.file_type.admits(&photo.path)))
            .collect::<Result<_, _>>()
            .map_err(text)?;
        Ok(if filter.moments { crate::moments::only_moments(photos) } else { photos })
    }

    pub fn set_aspects(&self, aspects: &[(i64, f32)]) -> Result<(), String> {
        let mut by_library: Vec<(i64, Vec<(i64, f64)>)> = Vec::new();
        for &(id, aspect) in aspects {
            let (library_id, local) = split_id(id);
            match by_library.iter_mut().find(|(library, _)| *library == library_id) {
                Some((_, rows)) => rows.push((local, aspect as f64)),
                None => by_library.push((library_id, vec![(local, aspect as f64)])),
            }
        }
        for (library_id, rows) in by_library {
            let open = self.library(library_id)?;
            if open.offline {
                continue;
            }
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            {
                let mut stmt = tx.prepare_cached("UPDATE photos SET aspect = ?1 WHERE id = ?2").map_err(text)?;
                for (row, aspect) in rows {
                    stmt.execute(params![aspect, row]).map_err(text)?;
                }
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }

    pub fn set_rating(&self, photo_id: i64, rating: u8) -> Result<(), String> {
        self.set_ratings(&[photo_id], rating)
    }

    pub fn log_decision(&self, photo_id: i64, action: &str, dwell_ms: Option<i64>) -> Result<(), String> {
        let (open, local) = self.photo(photo_id)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        open.conn
            .execute(
                "INSERT INTO decisions (photo_id, at, action, dwell_ms) VALUES (?1, ?2, ?3, ?4)",
                params![local, now, action, dwell_ms],
            )
            .map_err(text)?;
        Ok(())
    }

    pub fn log_decisions(&self, rows: &[(i64, i64, String, Option<i64>)]) -> Result<(), String> {
        let mut by_library: Vec<(i64, Vec<&(i64, i64, String, Option<i64>)>)> = Vec::new();
        for row in rows {
            let library_id = library_of(row.0);
            match by_library.iter_mut().find(|(library, _)| *library == library_id) {
                Some((_, rows)) => rows.push(row),
                None => by_library.push((library_id, vec![row])),
            }
        }
        for (library_id, rows) in by_library {
            let Ok(open) = self.library(library_id) else { continue };
            if open.offline {
                continue;
            }

            let written = (|| -> rusqlite::Result<()> {
                let tx = open.conn.unchecked_transaction()?;
                {
                    let mut stmt = tx.prepare_cached(
                        "INSERT INTO decisions (photo_id, at, action, dwell_ms) \
                         SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM photos WHERE id = ?1)",
                    )?;
                    for (photo_id, at, action, dwell_ms) in rows {
                        stmt.execute(params![split_id(*photo_id).1, at, action, dwell_ms])?;
                    }
                }
                tx.commit()
            })();
            if let Err(err) = written {
                log::warn!("decisions for library {library_id} not written: {err}");
            }
        }
        Ok(())
    }

    pub fn decisions(&self, photo_id: i64) -> Result<Vec<(String, Option<i64>)>, String> {
        let (open, local) = self.photo(photo_id)?;
        let mut stmt = open
            .conn
            .prepare("SELECT action, dwell_ms FROM decisions WHERE photo_id = ?1 ORDER BY rowid")
            .map_err(text)?;
        let rows = stmt.query_map(params![local], |row| Ok((row.get(0)?, row.get(1)?))).map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn picks(&self, library_id: i64) -> Result<i64, String> {
        let open = self.library(library_id)?;
        open.conn
            .query_row("SELECT COUNT(*) FROM photos WHERE flag = ?1", params![Flag::Picked.to_i64()], |row| row.get(0))
            .map_err(text)
    }

    pub fn cull_target(&self, library_id: i64) -> Option<u32> {
        let open = self.library(library_id).ok()?;
        open.conn
            .query_row("SELECT value FROM settings WHERE key = 'cull_target'", [], |row| row.get::<_, String>(0))
            .ok()?
            .parse()
            .ok()
    }

    pub fn set_cull_target(&self, library_id: i64, target: Option<u32>) -> Result<(), String> {
        let open = self.library(library_id)?;
        open.connected()?;
        match target {
            Some(target) => open.conn.execute(
                "INSERT INTO settings (key, value) VALUES ('cull_target', ?1) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![target.to_string()],
            ),
            None => open.conn.execute("DELETE FROM settings WHERE key = 'cull_target'", []),
        }
        .map_err(text)?;
        Ok(())
    }

    pub fn set_flag(&self, photo_id: i64, flag: Flag) -> Result<(), String> {
        self.set_flags(&[photo_id], flag)
    }

    pub fn set_ratings(&self, photo_ids: &[i64], rating: u8) -> Result<(), String> {
        self.update_each(
            photo_ids,
            "UPDATE photos SET rating = ?1 WHERE id = ?2",
            rating.min(5),
            Some(("rating", rating.min(5) as i64)),
        )
    }

    pub fn set_flags(&self, photo_ids: &[i64], flag: Flag) -> Result<(), String> {
        self.update_each(
            photo_ids,
            "UPDATE photos SET flag = ?1 WHERE id = ?2",
            flag.to_i64(),
            Some(("flag", flag.to_i64())),
        )
    }

    pub fn edits_json(&self, photo_id: i64) -> Result<Option<String>, String> {
        let (open, local) = self.photo(photo_id)?;
        let json: Option<String> = open
            .conn
            .query_row("SELECT edits FROM photos WHERE id = ?1", params![local], |row| row.get(0))
            .map_err(text)?;
        Ok(self.composed_json(photo_id, json))
    }

    pub fn load_edits(&self, photo_id: i64) -> Result<Option<Document>, String> {
        Ok(self.own_edits(photo_id)?.map(|own| self.composed(photo_id, own)))
    }

    pub fn own_edits(&self, photo_id: i64) -> Result<Option<Document>, String> {
        match self.own_edits_json(photo_id)? {
            Some(text) => serde_json::from_str(&text).map(Some).map_err(|err| err.to_string()),
            None => Ok(None),
        }
    }

    pub fn own_edits_json(&self, photo_id: i64) -> Result<Option<String>, String> {
        let (open, local) = self.photo(photo_id)?;
        open.conn.query_row("SELECT edits FROM photos WHERE id = ?1", params![local], |row| row.get(0)).map_err(text)
    }

    pub fn load_history(&self, photo_id: i64) -> Result<Option<(Vec<Document>, usize)>, String> {
        let (open, local) = self.photo(photo_id)?;
        let row: Option<(i64, String)> = open
            .conn
            .query_row("SELECT position, states FROM history WHERE photo_id = ?1", params![local], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()
            .map_err(text)?;
        Ok(row.and_then(|(position, states)| {
            let states: Vec<Document> = serde_json::from_str(&states).ok()?;
            let last = states.len().checked_sub(1)?;
            Some((states, (position.max(0) as usize).min(last)))
        }))
    }

    pub fn save_history(&self, photo_id: i64, states: &[Document], position: usize) -> Result<(), String> {
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        let json = serde_json::to_string(states).map_err(text)?;
        open.conn
            .execute(
                "INSERT INTO history (photo_id, position, states) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(photo_id) DO UPDATE SET position = excluded.position, states = excluded.states",
                params![local, position as i64, json],
            )
            .map_err(text)?;
        Ok(())
    }

    pub fn note_look(&self, photo_id: i64, digest: &str, look: &crate::made::AppliedLook) -> Result<(), String> {
        let json = serde_json::to_string(look).map_err(text)?;
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        open.conn
            .execute(
                "INSERT INTO made_looks (photo_id, digest, look) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(photo_id, digest) DO UPDATE SET look = excluded.look",
                params![local, digest, json],
            )
            .map_err(text)?;
        Ok(())
    }

    pub fn looks_applied(&self, photo_id: i64) -> std::collections::HashMap<String, crate::made::AppliedLook> {
        let Ok((open, local)) = self.photo(photo_id) else { return Default::default() };
        let Ok(mut query) = open.conn.prepare("SELECT digest, look FROM made_looks WHERE photo_id = ?1") else {
            return Default::default();
        };
        let rows = query.query_map(params![local], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)));
        rows.into_iter()
            .flatten()
            .flatten()
            .filter_map(|(digest, look)| Some((digest, serde_json::from_str(&look).ok()?)))
            .collect()
    }

    pub fn snapshots(&self, photo_id: i64) -> Result<Vec<(String, i64)>, String> {
        let (open, local) = self.photo(photo_id)?;
        let mut statement = open
            .conn
            .prepare("SELECT name, created FROM snapshots WHERE photo_id = ?1 ORDER BY created, rowid")
            .map_err(text)?;
        let rows = statement.query_map(params![local], |row| Ok((row.get(0)?, row.get(1)?))).map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn save_snapshot(&self, photo_id: i64, name: &str, document: &Document) -> Result<(), String> {
        let name = snapshot_name(name)?;
        let json = serde_json::to_string(document).map_err(text)?;
        let created = now();
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        open.conn
            .execute(
                "INSERT INTO snapshots (photo_id, name, created, edits) VALUES (?1, ?2, ?3, ?4)",
                params![local, name, created, json],
            )
            .map_err(|err| taken(err, name))?;
        Ok(())
    }

    pub fn load_snapshot(&self, photo_id: i64, name: &str) -> Result<Document, String> {
        let (open, local) = self.photo(photo_id)?;
        let json: String = open
            .conn
            .query_row("SELECT edits FROM snapshots WHERE photo_id = ?1 AND name = ?2", params![local, name], |row| {
                row.get(0)
            })
            .map_err(text)?;
        serde_json::from_str(&json).map_err(text)
    }

    pub fn rename_snapshot(&self, photo_id: i64, from: &str, to: &str) -> Result<(), String> {
        let to = snapshot_name(to)?;
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        open.conn
            .execute("UPDATE snapshots SET name = ?1 WHERE photo_id = ?2 AND name = ?3", params![to, local, from])
            .map_err(|err| taken(err, to))?;
        Ok(())
    }

    pub fn delete_snapshot(&self, photo_id: i64, name: &str) -> Result<(), String> {
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        open.conn
            .execute("DELETE FROM snapshots WHERE photo_id = ?1 AND name = ?2", params![local, name])
            .map_err(text)?;
        Ok(())
    }

    pub fn save_edits(&self, photo_id: i64, document: &Document) -> Result<(), Error> {
        match document.moment.and_then(|record| self.layers(library_of(photo_id), record)) {
            Some(layers) => {
                let stored = self.own_edits(photo_id).ok().flatten();
                self.save_own_edits(photo_id, &layers.decompose_onto(photo_id, document, stored.as_ref()))
            }
            None => self.save_own_edits(photo_id, document),
        }
    }

    pub fn save_own_edits(&self, photo_id: i64, document: &Document) -> Result<(), Error> {
        let json = match document.is_untouched() {
            true => None,
            false => Some(serde_json::to_string(document).map_err(text)?),
        };
        let stored = self.own_edits_json(photo_id)?;

        let unchanged = match stored.as_deref() {
            None => json.is_none(),
            Some(stored) => serde_json::from_str::<Document>(stored)
                .is_ok_and(|read| (!read.is_untouched()).then(|| serde_json::to_string(&read).ok()).flatten() == json),
        };
        if unchanged {
            return Ok(());
        }
        if document.schema > SCHEMA || stored.as_deref().is_some_and(|stored| schema_of(stored) > SCHEMA) {
            return Err(Error::EditedInNewerVersion);
        }
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        open.conn.execute("UPDATE photos SET edits = ?1 WHERE id = ?2", params![json, local]).map_err(text)?;
        Ok(())
    }
}

fn snapshot_name(name: &str) -> Result<&str, Error> {
    match name.trim() {
        "" => Err(Error::NeedsAName { of: Named::Snapshot }),
        name => Ok(name),
    }
}

fn taken(err: rusqlite::Error, name: &str) -> String {
    match err.sqlite_error_code() {
        Some(rusqlite::ErrorCode::ConstraintViolation) => format!("There is already a snapshot called “{name}”"),
        _ => err.to_string(),
    }
}

fn write_analysis(
    conn: &Connection,
    local: i64,
    version: i64,
    frame: &numa_cull::Frame,
    faces: Option<u32>,
    face_sharpness: Option<f32>,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO analysis \
           (photo_id, version, sharpness, blown, hash, faces, face_sharpness, \
            brightness, contrast, colourfulness, shape, exposure, focal35, raw_clipped, raw_dark, \
            eyes_closed) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
         ON CONFLICT(photo_id) DO UPDATE SET \
           version = ?2, sharpness = ?3, blown = ?4, hash = ?5, \
           faces = ?6, face_sharpness = ?7, burst = NULL, best = 0, suggested = NULL, \
           brightness = ?8, contrast = ?9, colourfulness = ?10, shape = ?11, echo = NULL, \
           exposure = ?12, focal35 = ?13, raw_clipped = ?14, raw_dark = ?15, eyes_closed = ?16",
        params![
            local,
            version,
            frame.sharpness,
            frame.blown,
            frame.hash as i64,
            faces.map(i64::from),
            face_sharpness,
            frame.brightness,
            frame.contrast,
            frame.colourfulness,
            frame.shape as i64,
            (frame.exposure > 0.0).then_some(frame.exposure),
            (frame.focal35 > 0.0).then_some(frame.focal35),
            frame.raw_clipped,
            frame.raw_dark,
            frame.eyes_closed.map(i64::from),
        ],
    )
    .map_err(text)?;

    match frame.clock {
        Some(shown) => {
            conn.execute("INSERT OR REPLACE INTO slates (photo_id, shown) VALUES (?1, ?2)", params![local, shown])
        }
        None => conn.execute("DELETE FROM slates WHERE photo_id = ?1", params![local]),
    }
    .map_err(text)?;
    Ok(())
}

fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", params![table], |_| Ok(())).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use numa_core::document::Basic;

    unsafe extern "C" {
        #[link_name = "geteuid"]
        fn libc_geteuid() -> u32;
    }

    #[test]
    fn a_scan_that_skips_videos_keeps_the_ones_the_catalog_holds() {
        let root = temp_dir("videos-kept");
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let files = |names: &[&str], videos: bool| Scan {
            files: names.iter().map(|name| (root.join(name), 1, crate::exif::Stamp::default())).collect(),
            complete: true,
            videos,
            ..Scan::default()
        };
        let names = |catalog: &Catalog| -> Vec<String> {
            let mut names: Vec<String> = catalog
                .photos(library.id, &Filter::default())
                .unwrap()
                .iter()
                .map(|photo| photo.path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        catalog.apply_scan(&library, &files(&["a.jpg", "b.mp4"], true)).unwrap();
        assert_eq!(names(&catalog), ["a.jpg", "b.mp4"]);
        catalog.apply_scan(&library, &files(&["a.jpg", "c.jpg"], false)).unwrap();
        assert_eq!(names(&catalog), ["a.jpg", "b.mp4", "c.jpg"]);
        catalog.apply_scan(&library, &files(&["a.jpg", "c.jpg"], true)).unwrap();
        assert_eq!(names(&catalog), ["a.jpg", "c.jpg"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_read_only_folder_is_refused_and_not_listed() {
        if unsafe { libc_geteuid() } == 0 {
            eprintln!("skipped: root writes anywhere");
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let root = temp_dir("read-only");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();

        let catalog = Catalog::in_memory().unwrap();
        let refused = catalog.add_library(&root);
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert!(refused.unwrap_err().contains("cannot create"));
        assert!(catalog.libraries().unwrap().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_library_away_is_shown_from_home_and_its_marks_follow_it_back() {
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let home = temp_dir("offline-home").join("catalog.db");
        let root = temp_dir("offline-library");
        let away = std::env::temp_dir().join(format!("numa-test-offline-library-away-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&away);
        for name in ["a.RAF", "b.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::open(&home).unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let id = |name: &str| photos.iter().find(|photo| photo.path.ends_with(name)).unwrap().id;
        let a = photos.iter().find(|photo| photo.path.ends_with("a.RAF")).unwrap().clone();
        catalog.set_rating(id("a.RAF"), 2).unwrap();
        crate::thumbs::store(&a.path, a.mtime, 1920, None, &image::RgbImage::new(4, 3));
        assert!(!catalog.is_offline(library.id));
        drop(catalog);

        std::fs::rename(&root, &away).unwrap();
        let catalog = Catalog::open(&home).unwrap();
        assert!(catalog.is_offline(library.id));
        let shown = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(shown.len(), 2, "the photographs are still there to look at");
        assert!(shown.iter().all(|photo| photo.rating == 0), "the catalog's marks stay on the drive");
        assert!(crate::thumbs::cached(&a.path, a.mtime, 640, None).is_some(), "the cached thumbnail stands in");

        catalog.set_rating(id("a.RAF"), 4).unwrap();
        catalog.set_flag(id("b.RAF"), Flag::Picked).unwrap();
        let mut edited = Document::new("a".into());
        edited.set_basic(Basic::with(|b| b.tone.exposure = 0.5));
        assert!(catalog.save_edits(id("a.RAF"), &edited).is_err(), "no edits without the file");
        assert!(catalog.apply_scan(&library, &Scan::default()).is_err(), "and no rescan");
        let marks = home.parent().unwrap().join("offline").join(format!("{}-marks.db", library.id));
        assert!(marks.exists(), "the marks are kept at home");
        drop(catalog);
        let catalog = Catalog::open(&home).unwrap();
        let shown = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(shown.iter().find(|photo| photo.id == id("a.RAF")).unwrap().rating, 4, "and outlive a restart");
        assert!(!root.exists(), "nothing is created where an unplugged drive would be");

        Connection::open(away.join(LIBRARY_DIR).join("catalog.db"))
            .unwrap()
            .execute(
                "INSERT INTO decisions (photo_id, at, action) VALUES (?1, 4102444800, 'reject')",
                params![split_id(id("b.RAF")).1],
            )
            .unwrap();
        std::fs::rename(&away, &root).unwrap();
        assert_eq!(catalog.reconnect(library.id), Some(1), "one mark in; the later decision stands");
        assert_eq!(catalog.reconnect(library.id), None, "said once");
        assert!(!catalog.is_offline(library.id));
        assert!(!marks.exists(), "the temporary marks are gone");
        let back = catalog.photos(library.id, &Filter::default()).unwrap();
        let of = |name: &str| back.iter().find(|photo| photo.path.ends_with(name)).unwrap().clone();
        assert_eq!(of("a.RAF").rating, 4);
        assert_eq!(of("b.RAF").flag, Flag::None);
        drop(catalog);
        for dir in [root, home.parent().unwrap().to_path_buf()] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("numa-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("edited")).unwrap();
        dir
    }

    #[test]
    fn a_librarys_covers_are_its_best_and_never_the_rejected() {
        let root = temp_dir("covers");
        for name in ["a.RAF", "b.RAF", "c.RAF", "d.RAF", "e.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let id = |name: &str| photos.iter().find(|photo| photo.path.ends_with(name)).unwrap().id;

        catalog.set_rating(id("c.RAF"), 3).unwrap();
        catalog.set_flag(id("e.RAF"), Flag::Picked).unwrap();
        let mut edited = Document::new(root.join("a.RAF").to_string_lossy().into_owned());
        edited.set_basic(Basic::with(|b| b.tone.exposure = 0.5));
        catalog.save_edits(id("a.RAF"), &edited).unwrap();
        catalog.set_rating(id("d.RAF"), 5).unwrap();
        catalog.set_flag(id("d.RAF"), Flag::Rejected).unwrap();

        let covers: Vec<String> = catalog
            .glance(library.id, None, None)
            .unwrap()
            .covers
            .iter()
            .map(|(path, _, _)| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(covers[..3], ["c.RAF", "e.RAF", "a.RAF"]);
        assert!(!covers.contains(&"d.RAF".to_string()), "a rejected photograph is nobody's cover");
        assert_eq!(covers.len(), 4);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_mask_survives_the_catalog_with_everything_on_it() {
        use numa_core::mask::{Mask, RegionPoint, Shape, Stroke};

        let root = temp_dir("edits");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);

        let mut mask = Mask::new(Shape::Segment { classes: vec![2, 4] });
        mask.basic = Basic::with(|b| b.tone.exposure = -1.5);
        mask.inverted = true;
        mask.points.push(RegionPoint { at: [0.25, 0.75], subtract: true, enabled: true });
        let mut stroke = Stroke::new(0.08, 0.5, false);
        stroke.points = vec![[0.1, 0.1], [0.2, 0.3]];
        mask.strokes.push(stroke);
        mask.strokes.push(Stroke::lasso(true));

        let mut document = Document::new(photo.path.to_string_lossy().to_string());
        document.set_masks(vec![mask.clone()]);
        catalog.save_edits(photo.id, &document).unwrap();

        let loaded = catalog.load_edits(photo.id).unwrap().expect("the mask was not stored");
        let back = loaded.masks();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].shape, mask.shape, "the classes it was made of");
        assert_eq!(back[0].points, mask.points, "the clicks");
        assert_eq!(back[0].strokes, mask.strokes, "the brush and the lasso");
        assert!(back[0].inverted);
        assert_eq!(back[0].basic.tone.exposure, -1.5);

        assert!(back[0].map.0.is_none());
        assert!(back[0].is_pending(), "and the mask knows it is waiting for them");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_newer_stack_is_kept_whole() {
        use numa_core::document::SCHEMA;

        let root = temp_dir("newer-stack");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        let store = |json: &str| {
            let (open, local) = catalog.photo(photo.id).unwrap();
            open.conn.execute("UPDATE photos SET edits = ?1 WHERE id = ?2", params![json, local]).unwrap();
        };
        let edited = |document: &mut Document| document.set_basic(Basic::with(|b| b.tone.exposure = 0.5));

        store(r#"{"source":{"path":"a.RAF"},"operations":[{"type":"Basic","exposure":1.0}],"future_field":1}"#);
        let opened = catalog.load_edits(photo.id).unwrap().unwrap();
        catalog.save_edits(photo.id, &opened).unwrap();
        assert!(catalog.own_edits_json(photo.id).unwrap().unwrap().contains("future_field"), "leaving it lost a field");

        let mut changed = opened.clone();
        edited(&mut changed);
        catalog.save_edits(photo.id, &changed).unwrap();
        assert!(!catalog.own_edits_json(photo.id).unwrap().unwrap().contains("future_field"));

        let newer = format!(
            r#"{{"source":{{"path":"a.RAF"}},"operations":[{{"type":"Basic","exposure":1.0}}],"future_field":1,"schema":{}}}"#,
            SCHEMA + 1
        );
        for stored in [newer.clone(), newer.replace(r#"{"type":"Basic","exposure":1.0}"#, r#"{"type":"FutureOp"}"#)] {
            store(&stored);
            if let Ok(Some(opened)) = catalog.load_edits(photo.id) {
                catalog.save_edits(photo.id, &opened).expect("leaving it unchanged is not an error");
            }
            let mut mine = Document::new("a.RAF".into());
            edited(&mut mine);
            assert!(catalog.save_edits(photo.id, &mine).is_err(), "an edit here wrote over a newer stack");
            assert!(catalog.save_edits(photo.id, &Document::new("a.RAF".into())).is_err(), "a reset here cleared it");
            assert_eq!(catalog.own_edits_json(photo.id).unwrap().as_deref(), Some(stored.as_str()));
        }

        store(r#"{"source":{"path":"a.RAF"},"operations":[{"type":"Basic","exposure":2.0}]}"#);
        let came: Document = serde_json::from_str(&newer).unwrap();
        assert!(catalog.save_own_edits(photo.id, &came).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_name_given_a_face_is_kept_corrected_and_taken_back() {
        let root = temp_dir("people");
        for name in ["a.RAF", "b.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();

        let face = |axis: usize, lean: f32| {
            let mut v = [0.0f32; people::LENGTH];
            v[axis] = 1.0;
            v[people::LENGTH - 1] = lean;
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.map(|x| x / norm)
        };

        catalog.name_face(photos[0].id, &face(0, 0.0), "Anna").unwrap();
        catalog.name_face(photos[0].id, &face(1, 0.0), "Bram").unwrap();
        catalog.name_face(photos[1].id, &face(0, 0.2), "anna").unwrap();
        let named = catalog.named_faces().unwrap();
        assert_eq!(named.len(), 3);
        assert!(
            named.iter().filter(|(_, name, _)| name == "Anna").count() == 2,
            "one person whatever the case it was typed in: {:?}",
            named.iter().map(|(_, n, _)| n).collect::<Vec<_>>()
        );

        catalog.name_face(photos[0].id, &face(1, 0.1), "Bas").unwrap();
        let named = catalog.named_faces().unwrap();
        assert_eq!(named.len(), 3);
        assert!(named.iter().any(|(_, name, _)| name == "Bas"));
        assert!(!named.iter().any(|(_, name, _)| name == "Bram"), "and nobody is left called Bram");

        catalog.name_face(photos[1].id, &face(0, 0.2), "  ").unwrap();
        assert_eq!(catalog.named_faces().unwrap().len(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_person_is_every_photograph_with_a_face_like_theirs() {
        let root = temp_dir("people-grid");
        for name in ["a.RAF", "b.RAF", "c.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let face = |axis: usize, lean: f32| {
            let mut v = [0.0f32; people::LENGTH];
            v[axis] = 1.0;
            v[people::LENGTH - 1] = lean;
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.map(|x| x / norm)
        };
        let frame = numa_cull::Frame { sharpness: 1.0, blown: 0.0, hash: 0, ..Default::default() };

        catalog
            .save_analysis_batch(
                numa_cull::VERSION,
                &[
                    (photos[0].id, frame, Some(1), None, vec![(face(0, 0.0), None)]),
                    (
                        photos[1].id,
                        frame,
                        Some(2),
                        None,
                        vec![(face(0, 0.4), None), (face(5, 0.0), Some(vec![1, 2, 3]))],
                    ),
                    (photos[2].id, frame, Some(1), None, vec![(face(5, 0.1), None)]),
                ],
            )
            .unwrap();
        assert!(catalog.people(library.id).unwrap().is_empty(), "nobody is named yet");

        catalog.name_face(photos[0].id, &face(0, 0.0), "Anna").unwrap();
        let everyone = catalog.people(library.id).unwrap();
        assert_eq!(everyone.len(), 1);
        let mut anna = everyone[0].1.clone();
        anna.sort();
        let mut expected = vec![photos[0].id, photos[1].id];
        expected.sort();
        assert_eq!(anna, expected);

        let faces = catalog.faces(library.id).unwrap();
        assert_eq!(faces.len(), 4);
        assert_eq!(faces.iter().filter(|face| face.portrait.is_some()).count(), 1);
        let bare = faces.iter().find(|face| face.portrait.is_none()).unwrap();
        catalog.set_portrait(bare.id, &[9]).unwrap();
        assert_eq!(catalog.faces(library.id).unwrap().iter().filter(|face| face.portrait.is_some()).count(), 2);

        catalog.rename_person("Anna", "Anne").unwrap();
        assert_eq!(catalog.people(library.id).unwrap()[0].0, "Anne");
        catalog.name_face(photos[2].id, &face(5, 0.1), "Bram").unwrap();
        catalog.rename_person("Bram", "anne").unwrap();
        let everyone = catalog.people(library.id).unwrap();
        assert_eq!(everyone.len(), 1, "one person now: {everyone:?}");
        catalog.rename_person("Anne", "").unwrap();
        assert!(catalog.people(library.id).unwrap().is_empty());

        catalog.ignore_faces(&[(photos[2].id, face(5, 0.1))]).unwrap();
        assert_eq!(catalog.ignored_count(library.id).unwrap(), 1);
        let known = catalog.known_faces().unwrap();
        assert_eq!(people::recognise(&face(5, 0.0), &known).map(|(n, _)| n), Some(""));
        catalog.unignore_all(library.id).unwrap();
        assert!(catalog.known_faces().unwrap().is_empty());
        catalog.name_face(photos[0].id, &face(0, 0.0), "Anna").unwrap();

        let filter = Filter { person: Some("anna".to_string()), ..Filter::default() };
        let shown: Vec<i64> = catalog.photos(library.id, &filter).unwrap().iter().map(|p| p.id).collect();
        assert_eq!(shown.len(), 2);
        assert!(!shown.contains(&photos[2].id));

        catalog.save_analysis_batch(numa_cull::VERSION, &[(photos[1].id, frame, Some(0), None, vec![])]).unwrap();
        assert_eq!(catalog.photos(library.id, &filter).unwrap().len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn analysis_filters_the_grid_without_touching_the_stars() {
        let root = temp_dir("cull");
        for name in ["a.RAF", "b.RAF", "c.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }

        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();

        let all = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(all.len(), 3);
        assert!(all.iter().all(|photo| photo.sharpness.is_none()), "nothing measured yet");

        assert_eq!(catalog.unanalysed(library.id, numa_cull::VERSION).unwrap().len(), 3);

        let frames = [
            numa_cull::Frame { sharpness: 0.9, blown: 0.0, hash: 0b0011, contrast: 0.2, ..Default::default() },
            numa_cull::Frame { sharpness: 0.1, blown: 0.0, hash: 0b0001, contrast: 0.2, ..Default::default() },
            numa_cull::Frame { sharpness: 0.7, blown: 0.5, hash: u64::MAX, contrast: 0.2, ..Default::default() },
        ];
        for (photo, frame) in all.iter().zip(frames.iter()) {
            catalog.set_rating(photo.id, 3).unwrap();
            catalog.save_analysis(photo.id, numa_cull::VERSION, frame, None, None).unwrap();
        }
        assert!(catalog.unanalysed(library.id, numa_cull::VERSION).unwrap().is_empty());

        let analysed = catalog.analysed(library.id).unwrap();
        assert_eq!(analysed.len(), 3);
        assert_eq!(analysed[0].1.hash, 0b0011, "hashes must survive the round trip");

        let hashes: Vec<u64> = analysed.iter().map(|(_, frame, _)| frame.hash).collect();

        let taken: Vec<i64> = (0..hashes.len() as i64).map(|index| index * 60).collect();
        let groups = numa_cull::bursts(&hashes, &taken, numa_cull::BURST_TOLERANCE);
        let best = numa_cull::best_of_each(&frames, &[], &groups);
        let rows: Vec<(i64, Option<usize>, bool, f32)> = analysed
            .iter()
            .enumerate()
            .map(|(index, (id, frame, face))| {
                let best = best.contains(&index);
                (*id, Some(groups[index]), best, numa_cull::Scale::default().suggestion(frame, *face, best))
            })
            .collect();
        catalog.save_bursts(&rows).unwrap();

        let kept = catalog.photos(library.id, &Filter { best_of_burst: true, ..Default::default() }).unwrap();
        assert_eq!(kept.len(), 1, "a lone frame is not the best of anything");
        assert!(kept[0].best_of_burst);
        assert!(kept[0].path.ends_with("a.RAF"), "the sharp one of the pair");

        let questionable =
            catalog.photos(library.id, &Filter { only_questionable: true, ..Default::default() }).unwrap();
        let names: Vec<String> =
            questionable.iter().map(|photo| photo.path.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names.len(), 2, "got {names:?}");
        assert!(names.contains(&"b.RAF".to_string()) && names.contains(&"c.RAF".to_string()));

        let sorted = catalog.photos(library.id, &Filter { sort: Sort::Sharpness, ..Default::default() }).unwrap();
        assert!(sorted[0].path.ends_with("a.RAF") && sorted[2].path.ends_with("b.RAF"));

        assert!(sorted.iter().all(|photo| photo.rating == 3), "a suggestion wrote a rating");

        assert_eq!(catalog.unanalysed(library.id, numa_cull::VERSION + 1).unwrap().len(), 3);
        assert_eq!(catalog.analysed(library.id).unwrap().len(), 3);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_unreadable_subfolder_does_not_count_as_an_empty_one() {
        use std::os::unix::fs::PermissionsExt;

        if unsafe { libc_geteuid() } == 0 {
            eprintln!("skipped: root reads unreadable directories");
            return;
        }

        let root = temp_dir("unreadable");
        let inner = root.join("shoot");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        std::fs::write(inner.join("b.RAF"), b"x").unwrap();

        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        assert_eq!(catalog.sync_library(&library).unwrap(), 2);

        let rated = catalog
            .photos(library.id, &Filter::default())
            .unwrap()
            .into_iter()
            .find(|photo| photo.path.ends_with("b.RAF"))
            .unwrap();
        catalog.set_rating(rated.id, 5).unwrap();

        std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o000)).unwrap();
        let rescan = catalog.sync_library(&library);
        std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o755)).unwrap();
        rescan.unwrap();

        let left = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(left.len(), 2, "an unreadable folder is not a deleted one");
        assert_eq!(
            left.iter().find(|photo| photo.path.ends_with("b.RAF")).unwrap().rating,
            5,
            "the rating survived a walk that could not see the file"
        );

        std::fs::remove_file(inner.join("b.RAF")).unwrap();
        catalog.sync_library(&library).unwrap();
        assert_eq!(catalog.photos(library.id, &Filter::default()).unwrap().len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_sharper_frame_of_a_burst_is_found_from_the_others() {
        let frame = |id: i64, taken: i64, burst: Option<i64>, best: bool| Photo {
            id,
            path: PathBuf::from(format!("{id}.RAF")),
            mtime: 0,
            taken: Some(taken),
            rating: 0,
            flag: Flag::None,
            label: Label::None,
            sharpness: None,
            blown: None,
            best_of_burst: best,
            burst,
            echo: None,
            exposure: None,
            focal35: None,
            raw_clipped: None,
            raw_dark: None,
            eyes_closed: None,
            faces: None,
            face_sharpness: None,
            brightness: None,
            contrast: None,
            suggested: None,
            edited: false,
            aspect: None,
        };
        let photos = [
            frame(1, 10, Some(7), false),
            frame(2, 11, Some(7), true),
            frame(3, 12, Some(7), false),
            frame(4, 13, None, false),
        ];
        let (best, at, of) = sharper_in_burst(&photos, 3).unwrap();
        assert_eq!((best.id, at, of), (2, 2, 3));
        assert!(sharper_in_burst(&photos, 2).is_none(), "it is the sharpest itself");
        assert!(sharper_in_burst(&photos, 4).is_none(), "in no burst");
    }

    #[test]
    fn best_of_burst_is_computed_and_cannot_go_stale() {
        let root = temp_dir("stale-burst");
        for name in ["a.RAF", "b.RAF", "c.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }

        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let all = catalog.photos(library.id, &Filter::default()).unwrap();

        let frames = [
            numa_cull::Frame { sharpness: 0.9, blown: 0.0, hash: 1, ..Default::default() },
            numa_cull::Frame { sharpness: 0.3, blown: 0.0, hash: 1, ..Default::default() },
            numa_cull::Frame { sharpness: 0.7, blown: 0.0, hash: 2, ..Default::default() },
        ];
        for (photo, frame) in all.iter().zip(frames.iter()) {
            catalog.save_analysis(photo.id, numa_cull::VERSION, frame, None, None).unwrap();
        }

        catalog
            .save_bursts(&[
                (all[0].id, Some(0), true, 3.0),
                (all[1].id, Some(0), false, 1.0),
                (all[2].id, Some(1), true, 2.0),
            ])
            .unwrap();

        let listed = catalog.photos(library.id, &Filter::default()).unwrap();
        let marked: Vec<&Photo> = listed.iter().filter(|photo| photo.best_of_burst).collect();
        assert_eq!(marked.len(), 1, "the stored flag leaked through");
        assert!(marked[0].path.ends_with("a.RAF"), "the sharper of the real pair");

        let filtered = catalog.photos(library.id, &Filter { best_of_burst: true, ..Default::default() }).unwrap();
        assert_eq!(filtered.len(), 1);
        assert!(filtered[0].path.ends_with("a.RAF"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn remembered_settings_come_back_and_rubbish_does_not() {
        let catalog = Catalog::in_memory().unwrap();

        let filter = Filter {
            min_rating: 3,
            flag: Some(Flag::Picked),
            label: Some(Label::Green),
            sort: Sort::Sharpness,
            reversed: false,
            best_of_burst: true,
            only_questionable: false,
            moments: true,
            person: None,
            file_type: FileType::Raw,
            album: Some("5f".to_string()),
            chapter: None,
            all_libraries: true,
        };
        catalog.remember("filter", &filter);
        let back: Filter = catalog.recall("filter").expect("it comes back");
        assert_eq!(back.min_rating, 3);
        assert_eq!(back.flag, Some(Flag::Picked));
        assert_eq!(back.sort, Sort::Sharpness);
        assert!(back.best_of_burst);
        assert_eq!(back.file_type, FileType::Raw);
        assert_eq!(back.album.as_deref(), Some("5f"));
        assert!(back.all_libraries);

        assert!(catalog.recall::<Filter>("never-written").is_none());

        catalog.set_setting("filter", "not json at all").unwrap();
        assert!(catalog.recall::<Filter>("filter").is_none());
    }

    #[test]
    fn settings_survive_and_missing_ones_are_not_an_error() {
        let catalog = Catalog::in_memory().unwrap();
        assert_eq!(catalog.setting("last-library"), None);

        catalog.set_setting("last-library", "7").unwrap();
        assert_eq!(catalog.setting("last-library").as_deref(), Some("7"));

        catalog.set_setting("last-library", "9").unwrap();
        assert_eq!(catalog.setting("last-library").as_deref(), Some("9"));
    }

    #[test]
    fn a_frame_reads_with_its_moments_layers_and_writes_back_its_own() {
        let root = temp_dir("numa-layers");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let a = catalog.photos(library.id, &Filter::default()).unwrap()[0].id;
        let untouched = catalog.edits_json(a).unwrap();

        let mut layers = crate::layers::Layers::default();
        layers.tone[0] = 0.5;
        catalog
            .set_library_setting(library.id, "moment-layers/9", Some(&serde_json::to_string(&layers).unwrap()))
            .unwrap();
        let mut own = Document::new("a.RAF".to_string());
        own.moment = Some(9);
        catalog.save_own_edits(a, &own).unwrap();
        assert_eq!(catalog.load_edits(a).unwrap().unwrap().basic().tone.exposure, 0.5, "the moment's exposure");
        assert!(catalog.edits_json(a).unwrap().unwrap().contains("0.5"), "and the thumbnail's key with it");

        let mut whole = catalog.load_edits(a).unwrap().unwrap();
        let mut basic = whole.basic();
        basic.tone.exposure = 0.7;
        whole.set_basic(basic);
        catalog.save_edits(a, &whole).unwrap();
        assert!((catalog.own_edits(a).unwrap().unwrap().basic().tone.exposure - 0.2).abs() < 1e-5);
        layers.tone[0] = 1.0;
        catalog
            .set_library_setting(library.id, "moment-layers/9", Some(&serde_json::to_string(&layers).unwrap()))
            .unwrap();
        assert!(
            (catalog.load_edits(a).unwrap().unwrap().basic().tone.exposure - 1.2).abs() < 1e-5,
            "the moment changed, the frame with it"
        );
        assert!(untouched.is_none(), "a frame on its own reads as it is stored");
    }

    #[test]
    fn a_cull_target_is_kept_with_its_library() {
        let root = temp_dir("target");
        for name in ["a.RAF", "b.RAF", "c.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();

        assert_eq!(catalog.cull_target(library.id), None, "no target until one is set");
        catalog.set_cull_target(library.id, Some(50)).unwrap();
        catalog.set_cull_target(library.id, Some(40)).unwrap();
        assert_eq!(catalog.cull_target(library.id), Some(40), "setting again replaces");

        let all = catalog.photos(library.id, &Filter::default()).unwrap();
        catalog.set_flag(all[0].id, Flag::Picked).unwrap();
        catalog.set_flag(all[1].id, Flag::Rejected).unwrap();
        assert_eq!(catalog.picks(library.id).unwrap(), 1);

        let again = Catalog::in_memory().unwrap();
        let reopened = again.add_library(&root).unwrap();
        assert_eq!(again.cull_target(reopened.id), Some(40));

        catalog.set_cull_target(library.id, None).unwrap();
        assert_eq!(catalog.cull_target(library.id), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn decisions_are_kept_in_order() {
        let root = temp_dir("decisions");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap()[0].id;

        catalog.log_decision(photo, "passed", Some(1200)).unwrap();
        catalog.log_decision(photo, "pick", None).unwrap();
        catalog.log_decision(photo, "undo", None).unwrap();
        assert_eq!(
            catalog.decisions(photo).unwrap(),
            vec![("passed".to_string(), Some(1200)), ("pick".to_string(), None), ("undo".to_string(), None)]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn decisions_held_back_are_written_together() {
        let root = temp_dir("decisions-held");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap()[0].id;
        let gone = photo + 1000;

        catalog
            .log_decisions(&[
                (photo, 100, "passed".to_string(), Some(800)),
                (gone, 101, "pick".to_string(), None),
                (photo, 102, "pick".to_string(), None),
            ])
            .unwrap();
        assert_eq!(
            catalog.decisions(photo).unwrap(),
            vec![("passed".to_string(), Some(800)), ("pick".to_string(), None)]
        );
        let (open, local) = catalog.photo(photo).unwrap();
        let at: i64 = open
            .conn
            .query_row("SELECT MAX(at) FROM decisions WHERE photo_id = ?1", params![local], |row| row.get(0))
            .unwrap();
        assert_eq!(at, 102, "the time it was made, not the time it was written");
        let all: i64 = open.conn.query_row("SELECT COUNT(*) FROM decisions", [], |row| row.get(0)).unwrap();
        assert_eq!(all, 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn libraries_can_be_named_counted_and_removed() {
        let root = temp_dir("manage");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        std::fs::write(root.join("b.RAF"), b"x").unwrap();

        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        assert_eq!(catalog.photo_count(library.id).unwrap(), 2);

        let stored = |catalog: &Catalog| catalog.libraries().unwrap().remove(0);
        let folder = root.file_name().unwrap().to_string_lossy();
        assert_eq!(stored(&catalog).label(), folder);

        catalog.set_library_name(library.id, "  Holiday 2026  ").unwrap();
        assert_eq!(stored(&catalog).label(), "Holiday 2026", "a name is trimmed");

        catalog.set_library_name(library.id, "   ").unwrap();
        assert_eq!(stored(&catalog).label(), folder);

        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        catalog.set_rating(photos[0].id, 5).unwrap();
        catalog.remove_library(library.id).unwrap();
        assert!(catalog.libraries().unwrap().is_empty());
        assert!(root.join(LIBRARY_DIR).join("catalog.db").exists(), "the folder keeps its catalog");
        let back = catalog.add_library(&root).unwrap();
        assert_eq!(catalog.photo_count(back.id).unwrap(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_original_catalog_upgrades_without_losing_anything() {
        const ORIGINAL: &str = r#"
CREATE TABLE libraries (
    id   INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE
);
CREATE TABLE photos (
    id         INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    path       TEXT NOT NULL UNIQUE,
    mtime      INTEGER NOT NULL,
    rating     INTEGER NOT NULL DEFAULT 0,
    flag       INTEGER NOT NULL DEFAULT 0,
    edits      TEXT
);
INSERT INTO libraries (id, path) VALUES (1, '/photos');
INSERT INTO photos (id, library_id, path, mtime, rating, flag, edits)
    VALUES (7, 1, '/photos/a.RAF', 99, 4, 1, '{"kept":true}');
"#;

        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(ORIGINAL).unwrap();
        conn.execute_batch(LEGACY_SCHEMA).unwrap();
        migrate(&conn).unwrap();

        let (rating, flag, edits): (i64, i64, String) = conn
            .query_row("SELECT rating, flag, edits FROM photos WHERE id = 7", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap();
        assert_eq!((rating, flag, edits.as_str()), (4, 1, r#"{"kept":true}"#), "the row came across whole");
        let name: Option<String> = conn.query_row("SELECT name FROM libraries", [], |row| row.get(0)).unwrap();
        assert_eq!(name, None, "an upgraded library has no name yet");

        conn.execute("INSERT INTO libraries (id, path) VALUES (2, '/photos/2026')", []).unwrap();
        conn.execute("INSERT INTO photos (library_id, path, mtime) VALUES (2, '/photos/a.RAF', 99)", [])
            .expect("the same path in a second library");

        migrate(&conn).unwrap();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |row| row.get(0)).unwrap();
        assert_eq!(count, 2);

        let analysis: String =
            conn.query_row("SELECT sql FROM sqlite_master WHERE name = 'analysis'", [], |row| row.get(0)).unwrap();
        assert!(!analysis.contains("photos_old"), "analysis still points at the old table: {analysis}");
        conn.execute("INSERT INTO analysis (photo_id, version, sharpness, blown, hash) VALUES (7, 1, 0.0, 0.0, 0)", [])
            .expect("an analysis row can be written after the migration");
    }

    #[test]
    fn a_single_catalog_is_split_into_the_libraries_folders() {
        let home = temp_dir("split-home");
        let here = temp_dir("split-here");
        std::fs::write(here.join("a.RAF"), b"x").unwrap();
        std::fs::create_dir_all(here.join("day2")).unwrap();
        std::fs::write(here.join("day2").join("b.RAF"), b"x").unwrap();
        let gone = std::env::temp_dir().join(format!("numa-test-split-unplugged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&gone);

        let path = home.join("catalog.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(LEGACY_SCHEMA).unwrap();
            conn.execute(
                "INSERT INTO libraries (id, path, name) VALUES (1, ?1, 'Holiday'), (2, ?2, NULL)",
                params![here.to_string_lossy(), gone.to_string_lossy()],
            )
            .unwrap();
            let edits = serde_json::to_string(&{
                let mut doc = Document::new("a".into());
                doc.set_basic(Basic::with(|b| b.tone.exposure = 0.7));
                doc
            })
            .unwrap();
            conn.execute(
                "INSERT INTO photos (id, library_id, path, mtime, rating, flag, edits) VALUES \
                 (11, 1, ?1, 5, 4, 1, ?2), (12, 1, ?3, 6, 2, 0, NULL), (13, 2, ?4, 7, 5, 0, NULL)",
                params![
                    here.join("a.RAF").to_string_lossy(),
                    edits,
                    here.join("day2").join("b.RAF").to_string_lossy(),
                    gone.join("c.RAF").to_string_lossy()
                ],
            )
            .unwrap();
            conn.execute_batch(
                "INSERT INTO analysis (photo_id, version, sharpness, blown, hash, faces) VALUES (11, 2, 0.5, 0.0, 9, 1); \
                 INSERT INTO people (id, name) VALUES (3, 'Anna'); \
                 INSERT INTO named_faces (photo_id, person_id, embedding) VALUES (11, 3, zeroblob(512)); \
                 INSERT INTO faces (photo_id, embedding) VALUES (11, zeroblob(512));",
            )
            .unwrap();
        }

        let catalog = Catalog::open(&path).unwrap();
        assert!(home.join("catalog-before-libraries.db").exists(), "the whole file is copied first");
        assert!(here.join(LIBRARY_DIR).join("catalog.db").exists(), "the library's own catalog is in its folder");
        let backups: Vec<_> = std::fs::read_dir(here.join(LIBRARY_DIR).join("backups")).unwrap().flatten().collect();
        assert_eq!(backups.len(), 1, "and a first copy of it, taken after the rows arrived");
        assert!(!gone.exists(), "nothing is created where an unplugged drive would be");

        let libraries = catalog.libraries().unwrap();
        assert_eq!(libraries[0].label(), "Holiday", "the list of libraries stays at home, names and all");
        let holiday = libraries.iter().find(|library| library.id == 1).unwrap();
        let photos = catalog.photos(holiday.id, &Filter::default()).unwrap();
        assert_eq!(photos.len(), 2);
        let a = photos.iter().find(|photo| photo.path.ends_with("a.RAF")).unwrap();
        assert_eq!(a.path, here.join("a.RAF"), "paths come back whole");
        assert_eq!((a.rating, a.flag, a.faces), (4, Flag::Picked, Some(1)));
        assert_eq!(catalog.load_edits(a.id).unwrap().unwrap().basic().tone.exposure, 0.7);
        assert!(photos.iter().any(|photo| photo.path == here.join("day2").join("b.RAF")));

        assert_eq!(catalog.names().unwrap().len(), 1, "the name came across");

        let stored: String = catalog
            .library(1)
            .unwrap()
            .conn
            .query_row("SELECT path FROM photos WHERE id = 12", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, "day2/b.RAF");

        let waiting: i64 =
            catalog.home.query_row("SELECT COUNT(*) FROM photos WHERE library_id = 2", [], |row| row.get(0)).unwrap();
        assert_eq!(waiting, 1);
        drop(catalog);

        std::fs::create_dir_all(&gone).unwrap();
        let catalog = Catalog::open(&path).unwrap();
        assert_eq!(catalog.photos(2, &Filter::default()).unwrap()[0].rating, 5);
        assert!(!table_exists(&catalog.home, "photos"), "nothing left to split");

        drop(catalog);
        let catalog = Catalog::open(&path).unwrap();
        assert_eq!(catalog.photos(1, &Filter::default()).unwrap().len(), 2);
        std::fs::remove_dir_all(&gone).unwrap();
        std::fs::remove_dir_all(&home).unwrap();
        std::fs::remove_dir_all(&here).unwrap();
    }

    #[test]
    fn a_catalog_from_before_the_clocks_and_the_places_opens() {
        let here = temp_dir("old-library");
        let home = temp_dir("old-library-home");
        std::fs::create_dir_all(here.join(LIBRARY_DIR)).unwrap();
        {
            let old = Connection::open(here.join(LIBRARY_DIR).join("catalog.db")).unwrap();
            old.execute_batch(
                "CREATE TABLE photos (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, mtime INTEGER NOT NULL, \
                    taken INTEGER, rating INTEGER NOT NULL DEFAULT 0, flag INTEGER NOT NULL DEFAULT 0, edits TEXT, aspect REAL); \
                 INSERT INTO photos (id, path, mtime, taken, rating, flag, aspect) VALUES \
                    (1, 'a.RAF', 5, 1668952800, 4, 1, 1.5), (2, 'b.RAF', 6, NULL, 0, 0, NULL);",
            )
            .unwrap();
        }
        std::fs::write(here.join("a.RAF"), b"x").unwrap();
        std::fs::write(here.join("b.RAF"), b"x").unwrap();
        let catalog = Catalog::open(&home.join("catalog.db")).unwrap();
        let library = catalog.add_library(&here).unwrap();

        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(photos.len(), 2, "every photograph is still there");
        let a = photos.iter().find(|photo| photo.path.ends_with("a.RAF")).unwrap();
        assert_eq!((a.rating, a.flag), (4, Flag::Picked));

        let open = catalog.library(library.id).unwrap();
        let (taken, camera_time): (Option<i64>, Option<i64>) = open
            .conn
            .query_row("SELECT taken, camera_time FROM photos WHERE id = 1", [], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        assert_eq!((taken, camera_time), (Some(1668952800), Some(1668952800)), "the date is the camera's own");
        for table in ["clocks", "slates", "positions", "auto_read"] {
            assert!(table_exists(&open.conn, table), "{table} is there");
        }
        assert!(catalog.cameras(library.id).unwrap().is_empty(), "no camera is known until a scan reads one");
        catalog.set_positions(&[(a.id, 35.0, 135.8)]).unwrap();
        assert_eq!(catalog.positions(&[a.id]).unwrap().len(), 1, "and a place can be written");

        catalog.set_library_setting(library.id, "moment-layers/1", Some("{}")).unwrap();
        assert_eq!(catalog.library_setting(library.id, "moment-layers/1").as_deref(), Some("{}"));
        assert!(catalog.has_library_setting(library.id, "moment-layers/1"), "a kept setting is there");
        assert!(!catalog.has_library_setting(library.id, "moment-layers/2"), "one never kept is not");
        let _ = std::fs::remove_dir_all(&here);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_library_folder_keeps_its_work_when_it_moves_or_is_removed() {
        let root = temp_dir("moving");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        catalog.set_rating(photo.id, 3).unwrap();

        catalog.remove_library(library.id).unwrap();
        let moved = std::env::temp_dir().join(format!("numa-test-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&moved);
        std::fs::rename(&root, &moved).unwrap();

        let again = catalog.add_library(&moved).unwrap();
        catalog.sync_library(&again).unwrap();
        let photos = catalog.photos(again.id, &Filter::default()).unwrap();
        assert_eq!(photos.len(), 1);
        assert_eq!(photos[0].rating, 3, "the rating travelled with the folder");
        assert_eq!(photos[0].path, moved.join("a.RAF"));
        std::fs::remove_dir_all(&moved).unwrap();
    }

    #[test]
    fn renaming_a_library_renames_its_folder() {
        let root = temp_dir("misnamed");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let name = |what: &str| format!("numa-test-{what}-{}", std::process::id());
        let taken = std::env::temp_dir().join(name("taken"));
        std::fs::create_dir_all(&taken).unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        catalog.set_library_name(library.id, "Stand-in").unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        catalog.set_rating(photo.id, 4).unwrap();

        assert!(catalog.rename_library_folder(library.id, "a/b").is_err(), "a name, not a move");
        assert!(catalog.rename_library_folder(library.id, &name("taken")).is_err(), "not over another folder");
        assert!(root.is_dir(), "a refused rename leaves the folder alone");

        let renamed = std::env::temp_dir().join(name("renamed"));
        let _ = std::fs::remove_dir_all(&renamed);
        assert_eq!(catalog.rename_library_folder(library.id, &format!(" {} ", name("renamed"))).unwrap(), renamed);
        assert!(!root.exists() && renamed.join(LIBRARY_DIR).join("catalog.db").exists());
        let library = catalog.libraries().unwrap().into_iter().find(|l| l.id == library.id).unwrap();
        assert_eq!((library.path.as_path(), library.name.as_deref()), (renamed.as_path(), None));
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!((photos[0].path.clone(), photos[0].rating), (renamed.join("a.RAF"), 4));

        std::fs::remove_dir_all(&renamed).unwrap();
        std::fs::remove_dir_all(&taken).unwrap();
    }

    #[test]
    fn dropped_photographs_are_copied_in_and_nothing_is_overwritten() {
        let library = temp_dir("drop-library");
        let outside = temp_dir("drop-outside");
        let old = UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        std::fs::write(outside.join("new.jpg"), b"new").unwrap();
        std::fs::File::options().write(true).open(outside.join("new.jpg")).unwrap().set_modified(old).unwrap();
        std::fs::write(outside.join("notes.txt"), b"x").unwrap();
        std::fs::write(outside.join("taken.jpg"), b"theirs").unwrap();
        std::fs::write(library.join("taken.jpg"), b"ours").unwrap();
        std::fs::create_dir_all(outside.join("shoot")).unwrap();
        std::fs::write(outside.join("shoot").join("a.RAF"), b"raw").unwrap();

        let dropped = ["new.jpg", "notes.txt", "taken.jpg", "shoot"].map(|name| outside.join(name));
        let mut copied = copy_into(&dropped, &library);
        copied.existing.sort();
        assert_eq!(copied, Copied { photos: 2, existing: vec!["taken.jpg".into()], failed: vec![] });

        assert_eq!(std::fs::read(library.join("taken.jpg")).unwrap(), b"ours", "never overwritten");
        assert_eq!(std::fs::read(library.join("shoot").join("a.RAF")).unwrap(), b"raw", "a folder comes as a folder");
        assert!(!library.join("notes.txt").exists(), "only photographs");
        assert_eq!(std::fs::metadata(library.join("new.jpg")).unwrap().modified().unwrap(), old, "its time kept");
        assert!(std::fs::read_dir(&library).unwrap().flatten().all(|e| !e.path().to_string_lossy().ends_with(".part")));

        let again = copy_into(&[library.join("new.jpg"), library.clone()], &library);
        assert_eq!(again, Copied::default());

        std::fs::remove_dir_all(&library).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn a_rescan_says_what_changed() {
        let root = temp_dir("rescan");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let known = Known::new();
        assert_eq!(
            catalog.apply_scan(&library, &scan(&root, &known)).unwrap(),
            Changes { added: 1, updated: 0, removed: 0, ..Changes::default() }
        );
        assert!(!catalog.apply_scan(&library, &scan(&root, &known)).unwrap().any(), "nothing new");

        std::fs::write(root.join("b.jpg"), b"x").unwrap();
        std::fs::remove_file(root.join("a.RAF")).unwrap();
        assert_eq!(
            catalog.apply_scan(&library, &scan(&root, &known)).unwrap(),
            Changes { added: 1, updated: 0, removed: 1, ..Changes::default() }
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_unchanged_folder_is_seen_to_be() {
        let root = temp_dir("unchanged");
        std::fs::create_dir(root.join("day")).unwrap();
        std::fs::write(root.join("day").join("a.jpg"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let first = scan(&root, &Known::new());
        assert!(!first.unchanged, "new to the catalog");
        catalog.apply_scan(&library, &first).unwrap();

        let again = scan(&root, &catalog.known_files(&library).unwrap());
        assert!(again.unchanged);
        assert_eq!(again.folders.len(), 2, "the library and its one folder");
        assert!(!moved(&again.folders));

        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(root.join("day").join("b.jpg"), b"x").unwrap();
        assert!(moved(&again.folders), "a file added moves its folder");
        assert!(!scan(&root, &catalog.known_files(&library).unwrap()).unchanged);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_selection_is_rated_at_once() {
        let (first, second) = (temp_dir("rate-first"), temp_dir("rate-second"));
        std::fs::write(first.join("a.RAF"), b"x").unwrap();
        std::fs::write(first.join("b.RAF"), b"x").unwrap();
        std::fs::write(second.join("c.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let libraries: Vec<Library> = [&first, &second].iter().map(|root| catalog.add_library(root).unwrap()).collect();
        let all = |catalog: &Catalog| -> Vec<Photo> {
            let mut photos: Vec<Photo> =
                libraries.iter().flat_map(|library| catalog.photos(library.id, &Filter::default()).unwrap()).collect();
            photos.sort_by_key(|photo| photo.id);
            photos
        };
        for library in &libraries {
            catalog.sync_library(library).unwrap();
        }
        let ids: Vec<i64> = all(&catalog).iter().map(|photo| photo.id).collect();
        assert_eq!(ids.len(), 3);

        catalog.set_ratings(&ids[1..], 4).unwrap();
        catalog.set_flags(&ids, Flag::Picked).unwrap();
        let photos = all(&catalog);
        assert_eq!(photos.iter().map(|photo| photo.rating).collect::<Vec<_>>(), [0, 4, 4]);
        assert!(photos.iter().all(|photo| photo.flag == Flag::Picked));
        std::fs::remove_dir_all(&first).unwrap();
        std::fs::remove_dir_all(&second).unwrap();
    }

    #[test]
    fn a_rescan_reads_only_what_changed() {
        let root = temp_dir("rescan-known");
        std::fs::write(root.join("a.jpg"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();

        let mut known = catalog.known_files(&library).unwrap();
        let (mtime, stamp) = known[&root.join("a.jpg")].clone();
        assert_eq!(stamp.map(|stamp| stamp.taken), Some(None), "a file with no EXIF has no date");
        let stamp = crate::exif::Stamp { taken: Some(42), camera: "A|B|".into() };
        known.insert(root.join("a.jpg"), (mtime, Some(stamp.clone())));
        let found = scan(&root, &known);
        assert_eq!(found.files, vec![(root.join("a.jpg"), mtime, stamp.clone())], "unchanged: not read again");
        assert!(found.unchanged);

        known.insert(root.join("a.jpg"), (mtime - 1, Some(stamp.clone())));
        let found = scan(&root, &known);
        assert_eq!(found.files[0].2, crate::exif::Stamp::default(), "changed: read again");

        known.insert(root.join("a.jpg"), (mtime, None));
        let found = scan(&root, &known);
        assert_eq!(found.files[0].2, crate::exif::Stamp::default());
        assert!(!found.unchanged, "so that the camera is written");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_history_survives_closing_the_photograph() {
        let root = temp_dir("history");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        assert!(catalog.load_history(photo.id).unwrap().is_none());

        let untouched = Document::new("a.RAF".into());
        let mut cropped = untouched.clone();
        cropped.set_crop([0.1, 0.1, 0.8, 0.8], 0.0);
        catalog.save_history(photo.id, &[untouched.clone(), cropped.clone()], 1).unwrap();
        catalog.save_history(photo.id, &[untouched, cropped], 0).unwrap();

        let (states, position) = catalog.load_history(photo.id).unwrap().unwrap();
        assert_eq!((states.len(), position), (2, 0));
        assert_eq!(states[1].crop().map(|(rect, _)| rect), Some([0.1, 0.1, 0.8, 0.8]));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_look_is_remembered_by_what_it_left() {
        use crate::made::{digest, AppliedLook};
        let root = temp_dir("made-looks");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        assert!(catalog.looks_applied(photo.id).is_empty());

        let key = digest(&crate::history::EditState::untouched());
        let mut look = AppliedLook { name: "Warm".into(), notes: crate::presets::Notes::default() };
        look.notes.by = Some("Numa".into());
        catalog.note_look(photo.id, &key, &look).unwrap();
        look.name = "Warmer".into();
        catalog.note_look(photo.id, &key, &look).unwrap();
        let back = catalog.looks_applied(photo.id);
        assert_eq!(back.len(), 1);
        assert_eq!(back[&key], look);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn found_chips_come_back_for_the_same_question_only() {
        let root = temp_dir("found");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        assert!(catalog.found(photo.id, "framed").is_none());

        let chips = crate::masks::Chips {
            groups: vec![("Sky".into(), vec![2], 0.4), ("Animal".into(), vec![126], 0.02)],
            animal: Some(("Bird".into(), 0.93)),
            grid: (3, 2, vec![2, 2, 2, 126, 0, 149]),
        };
        catalog.save_found(photo.id, "framed", &chips).unwrap();
        assert_eq!(catalog.found(photo.id, "framed"), Some(chips.clone()));
        assert_eq!(catalog.found(photo.id, "cropped"), None, "asked about another frame");
        assert_eq!(chips.coarse(&[2]), (3, 2, vec![1.0, 1.0, 1.0, 0.0, 0.0, 0.0]));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_scene_read_comes_back_for_the_same_question_only() {
        use numa_render::auto::evidence::{Evidence, Reading, Source};
        let root = temp_dir("scene");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        let scene = numa_render::auto::scene::Scene {
            asked: "as shot".into(),
            size: [6000, 4000],
            classes: (3, 2, vec![2, 2, 2, 26, 26, 12]),
            faces: vec![[0.1, 0.2, 0.05, 0.07]],
            objects: vec![(14, [0.3, 0.2, 0.1, 0.1])],
            camera: Default::default(),
            level: vec![Evidence { source: Source::Sea, reading: Reading::Line([0.0, 0.4, 1.0, 0.42]), sigma: 0.05 }],
            ..Default::default()
        };
        catalog.save_scene(photo.id, &scene).unwrap();
        let back = catalog.scene(photo.id, "as shot").unwrap();
        assert_eq!(
            (back.classes, back.level, back.faces, back.objects),
            (scene.classes.clone(), scene.level.clone(), scene.faces.clone(), scene.objects.clone())
        );
        assert!(catalog.scene(photo.id, "turned").is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn snapshots_are_kept_per_photograph() {
        let root = temp_dir("snapshots");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        assert!(catalog.snapshots(photo.id).unwrap().is_empty());

        let mut cropped = Document::new("a.RAF".into());
        cropped.set_crop([0.1, 0.1, 0.8, 0.8], 0.0);
        catalog.save_snapshot(photo.id, " Tight ", &cropped).unwrap();
        catalog.save_snapshot(photo.id, "Wide", &Document::new("a.RAF".into())).unwrap();
        assert!(catalog.save_snapshot(photo.id, "Tight", &cropped).unwrap_err().contains("already"));
        assert!(catalog.save_snapshot(photo.id, "  ", &cropped).is_err());
        let names = |c: &Catalog| c.snapshots(photo.id).unwrap().into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names(&catalog), ["Tight", "Wide"]);
        let loaded = catalog.load_snapshot(photo.id, "Tight").unwrap();
        assert_eq!(loaded.crop().map(|(rect, _)| rect), Some([0.1, 0.1, 0.8, 0.8]));

        assert!(catalog.rename_snapshot(photo.id, "Tight", "Wide").unwrap_err().contains("already"));
        catalog.rename_snapshot(photo.id, "Tight", "Crop").unwrap();
        catalog.delete_snapshot(photo.id, "Wide").unwrap();
        assert_eq!(names(&catalog), ["Crop"]);
        assert!(catalog.load_snapshot(photo.id, "Crop").is_ok());

        std::fs::write(root.join("b.RAF"), b"x").unwrap();
        std::fs::remove_file(root.join("a.RAF")).unwrap();
        catalog.apply_scan(&library, &scan(&root, &Known::new())).unwrap();
        let (open, _) = catalog.photo(photo.id).unwrap();
        let left: i64 = open.conn.query_row("SELECT COUNT(*) FROM snapshots", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_week_old_catalog_is_backed_up_and_four_are_kept() {
        let dir = temp_dir("backups");
        let conn = Connection::open(dir.join("catalog.db")).unwrap();
        conn.execute_batch(LIBRARY_SCHEMA).unwrap();

        back_up_weekly(&conn, &dir);
        assert!(
            std::fs::read_dir(dir.join("backups")).map_or(true, |mut entries| entries.next().is_none()),
            "an empty catalog is not worth a copy"
        );
        conn.execute("INSERT INTO photos (path, mtime) VALUES ('a.RAF', 1)", []).unwrap();
        back_up_weekly(&conn, &dir);
        let taken = || std::fs::read_dir(dir.join("backups")).unwrap().count();
        assert_eq!(taken(), 1, "the first opening takes one");
        back_up_weekly(&conn, &dir);
        assert_eq!(taken(), 1, "and the second, the same week, does not");

        for day in 1..=6 {
            let old = dir.join("backups").join(format!("catalog-2020-01-0{day}.db"));
            std::fs::write(&old, b"old").unwrap();
            let file = std::fs::File::options().write(true).open(&old).unwrap();
            file.set_modified(UNIX_EPOCH).unwrap();
        }
        std::fs::remove_file(
            std::fs::read_dir(dir.join("backups"))
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .find(|path| !path.to_string_lossy().contains("2020"))
                .unwrap(),
        )
        .unwrap();
        back_up_weekly(&conn, &dir);
        assert_eq!(taken(), BACKUPS_KEPT);
        assert!(
            std::fs::read_dir(dir.join("backups"))
                .unwrap()
                .flatten()
                .any(|entry| !entry.path().to_string_lossy().contains("2020")),
            "the newest is today's"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn days_since_1970_are_the_right_dates() {
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(19_782), (2024, 2, 29));
        assert_eq!(civil_date(20_712), (2026, 9, 16));
    }

    #[test]
    fn a_nested_library_records_its_own_photos() {
        let root = temp_dir("nested");
        let inner = root.join("2026");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("a.RAF"), b"x").unwrap();

        let catalog = Catalog::in_memory().unwrap();
        let outer = catalog.add_library(&root).unwrap();
        let nested = catalog.add_library(&inner).unwrap();

        assert_eq!(catalog.sync_library(&outer).unwrap(), 1);
        assert_eq!(catalog.sync_library(&nested).unwrap(), 1, "the same file in two libraries");

        assert_eq!(catalog.photos(outer.id, &Filter::default()).unwrap().len(), 1);
        assert_eq!(catalog.photos(nested.id, &Filter::default()).unwrap().len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_rescan_forgets_deleted_photos_but_not_a_missing_drive() {
        let root = temp_dir("prune");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        std::fs::write(root.join("b.RAF"), b"x").unwrap();

        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        assert_eq!(catalog.sync_library(&library).unwrap(), 2);

        std::fs::remove_file(root.join("b.RAF")).unwrap();
        catalog.sync_library(&library).unwrap();
        let left = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(left.len(), 1);
        assert!(left[0].path.ends_with("a.RAF"));

        std::fs::remove_file(root.join("a.RAF")).unwrap();
        catalog.sync_library(&library).unwrap();
        assert_eq!(
            catalog.photos(library.id, &Filter::default()).unwrap().len(),
            1,
            "an empty root must not empty the catalog"
        );

        std::fs::remove_dir_all(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        assert_eq!(
            catalog.photos(library.id, &Filter::default()).unwrap().len(),
            1,
            "an unreadable library must not empty the catalog"
        );
    }

    #[test]
    fn a_folder_moved_inside_a_library_keeps_its_work() {
        let root = temp_dir("moved-inside");
        std::fs::create_dir_all(root.join("day1")).unwrap();
        for name in ["a.RAF", "b.RAF"] {
            std::fs::write(root.join("day1").join(name), b"x").unwrap();
        }
        std::fs::write(root.join("c.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let a = photos.iter().find(|p| p.path.ends_with("day1/a.RAF")).unwrap().id;
        catalog.set_rating(a, 4).unwrap();
        let mut edited = Document::new(String::new());
        edited.set_basic(Basic::with(|b| b.tone.exposure = 0.5));
        catalog.save_edits(a, &edited).unwrap();
        let c = photos.iter().find(|p| p.path.ends_with("c.RAF")).unwrap().id;

        std::fs::rename(root.join("day1"), root.join("Day one")).unwrap();

        std::fs::remove_file(root.join("c.RAF")).unwrap();
        std::fs::create_dir_all(root.join("other")).unwrap();
        std::fs::write(root.join("other").join("c.RAF"), b"y").unwrap();
        let later = UNIX_EPOCH + std::time::Duration::from_secs(1_900_000_000);
        std::fs::File::options()
            .write(true)
            .open(root.join("other").join("c.RAF"))
            .unwrap()
            .set_modified(later)
            .unwrap();

        let changes = catalog.apply_scan(&library, &scan(&root, &Known::new())).unwrap();
        assert_eq!(changes, Changes { added: 1, updated: 2, removed: 1, ..Changes::default() });
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let moved = photos.iter().find(|p| p.id == a).expect("the same row, at its new path");
        assert!(moved.path.ends_with("Day one/a.RAF"));
        assert_eq!(moved.rating, 4);
        assert!(catalog.load_edits(a).unwrap().is_some(), "its edits came along");
        assert!(photos.iter().all(|p| p.id != c), "c.RAF went, and a different c.RAF is new");
        assert_eq!(photos.len(), 3);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rates_flags_and_filters() {
        let root = temp_dir("catalog");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        std::fs::write(root.join("b.jpg"), b"x").unwrap();
        std::fs::write(root.join("notes.txt"), b"x").unwrap();

        std::fs::write(root.join("._a.RAF"), b"x").unwrap();
        std::fs::write(root.join("edited").join("c.jpg"), b"x").unwrap();

        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        assert_eq!(catalog.add_library(&root).unwrap().id, library.id, "adding twice must not duplicate");

        assert_eq!(catalog.sync_library(&library).unwrap(), 2);
        assert_eq!(catalog.sync_library(&library).unwrap(), 0, "rescan must not re-add");

        let all = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(all.len(), 2);

        let raf = all.iter().find(|p| p.path.ends_with("a.RAF")).unwrap();
        catalog.set_rating(raf.id, 9).unwrap();
        catalog.set_flag(raf.id, Flag::Picked).unwrap();

        let starred = catalog.photos(library.id, &Filter { min_rating: 5, ..Default::default() }).unwrap();
        assert_eq!(starred.len(), 1, "rating 9 must clamp to 5 and still match");
        assert_eq!(starred[0].rating, 5);
        assert_eq!(starred[0].flag, Flag::Picked);

        let picked = catalog.photos(library.id, &Filter { flag: Some(Flag::Picked), ..Default::default() }).unwrap();
        assert_eq!(picked.len(), 1);

        let only = |file_type| catalog.photos(library.id, &Filter { file_type, ..Default::default() }).unwrap();
        assert!(matches!(only(FileType::Raw).as_slice(), [photo] if photo.path.ends_with("a.RAF")));
        assert!(matches!(only(FileType::NotRaw).as_slice(), [photo] if photo.path.ends_with("b.jpg")));

        let mut doc = Document::new(raf.path.to_string_lossy().to_string());
        assert!(catalog.load_edits(raf.id).unwrap().is_none());

        catalog.save_edits(raf.id, &doc).unwrap();
        assert!(catalog.load_edits(raf.id).unwrap().is_none(), "opening is not editing");
        let opened = catalog.photos(library.id, &Filter::default()).unwrap();
        assert!(opened.iter().all(|photo| !photo.edited));

        doc.set_basic(Basic::with(|b| b.tone.exposure = 0.7));
        catalog.save_edits(raf.id, &doc).unwrap();
        assert_eq!(catalog.load_edits(raf.id).unwrap().unwrap().basic().tone.exposure, 0.7);
        let marked = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(marked.iter().filter(|photo| photo.edited).count(), 1);

        catalog.save_edits(raf.id, &Document::new(raf.path.to_string_lossy().to_string())).unwrap();
        let cleared = catalog.photos(library.id, &Filter::default()).unwrap();
        assert!(cleared.iter().all(|photo| !photo.edited));

        assert_eq!(library.export_dir(), root.join("edited"));

        catalog.remove_library(library.id).unwrap();
        assert!(catalog.photos(library.id, &Filter::default()).is_err(), "a removed library is not shown");

        std::fs::remove_dir_all(&root).unwrap();
    }

    fn two_libraries(catalog: &Catalog, name: &str) -> (Library, Library) {
        let first = temp_dir(&format!("{name}-1"));
        let second = temp_dir(&format!("{name}-2"));
        for file in ["a.RAF", "b.RAF"] {
            std::fs::write(first.join(file), b"x").unwrap();
        }
        for file in ["c.RAF", "d.JPG"] {
            std::fs::write(second.join(file), b"x").unwrap();
        }
        let first = catalog.add_library(&first).unwrap();
        let second = catalog.add_library(&second).unwrap();
        catalog.sync_library(&first).unwrap();
        catalog.sync_library(&second).unwrap();
        (first, second)
    }

    fn names_of(photos: &[Photo]) -> Vec<String> {
        photos.iter().map(|photo| photo.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn two_albums_become_one_across_libraries_and_nothing_is_lost() {
        let catalog = Catalog::in_memory().unwrap();
        let (first, second) = two_libraries(&catalog, "album-merge");
        let a = catalog.photos(first.id, &Filter::default()).unwrap().remove(0);
        let c = catalog.photos(second.id, &Filter::default()).unwrap().remove(0);
        let keep = catalog.create_album("Holiday").unwrap();
        let other = catalog.create_album("Holiday at Home").unwrap();
        catalog.set_in_album(&keep, &[a.id], true).unwrap();

        catalog.set_in_album(&other, &[a.id, c.id], true).unwrap();

        catalog.merge_albums(&keep, &other).unwrap();

        let in_it = |key: &str, library: i64| {
            catalog.photos(library, &Filter { album: Some(key.to_string()), ..Filter::default() }).unwrap().len()
        };
        assert_eq!((in_it(&keep, first.id), in_it(&keep, second.id)), (1, 1));
        assert_eq!((in_it(&other, first.id), in_it(&other, second.id)), (0, 0));
        assert_eq!(catalog.albums().unwrap(), [(keep, "Holiday".to_string())]);
    }

    #[test]
    fn an_album_is_made_filled_emptied_renamed_and_deleted() {
        let catalog = Catalog::in_memory().unwrap();
        let (first, second) = two_libraries(&catalog, "album");
        let a = catalog.photos(first.id, &Filter::default()).unwrap().remove(0);
        let c = catalog.photos(second.id, &Filter::default()).unwrap().remove(0);

        let key = catalog.create_album(" Trip ").unwrap();
        assert!(
            catalog.create_album("trip").unwrap_err().to_string().contains("already"),
            "one name, whatever its case"
        );
        assert!(catalog.create_album("  ").is_err());
        assert_eq!(catalog.albums().unwrap(), [(key.clone(), "Trip".to_string())]);

        catalog.set_in_album(&key, &[a.id, c.id], true).unwrap();
        catalog.set_in_album(&key, &[a.id], true).unwrap();
        let album = Filter { album: Some(key.clone()), ..Filter::default() };
        assert_eq!(names_of(&catalog.photos_everywhere(&album).unwrap()), ["a.RAF", "c.RAF"]);
        assert_eq!(names_of(&catalog.photos(first.id, &album).unwrap()), ["a.RAF"]);

        catalog.set_rating(c.id, 4).unwrap();
        let rated = Filter { min_rating: 3, ..album.clone() };
        assert_eq!(names_of(&catalog.photos_everywhere(&rated).unwrap()), ["c.RAF"]);

        catalog.set_in_album(&key, &[a.id], false).unwrap();
        assert_eq!(names_of(&catalog.photos_everywhere(&album).unwrap()), ["c.RAF"]);

        let other = catalog.create_album("Other").unwrap();
        assert!(catalog.rename_album(&key, "other").is_err());
        catalog.rename_album(&key, "Summer").unwrap();
        assert_eq!(catalog.albums().unwrap()[1], (key.clone(), "Summer".to_string()));
        assert!(catalog.photos_everywhere(&Filter { album: Some(other), ..Filter::default() }).unwrap().is_empty());

        catalog.delete_album(&key).unwrap();
        assert_eq!(catalog.albums().unwrap().len(), 1);
        assert!(catalog.photos_everywhere(&album).unwrap().is_empty(), "and its rows went with it");
        assert_eq!(catalog.photos_everywhere(&Filter::default()).unwrap().len(), 4, "but not the photographs");
        std::fs::remove_dir_all(&first.path).unwrap();
        std::fs::remove_dir_all(&second.path).unwrap();
    }

    #[test]
    fn a_photograph_gone_from_disk_leaves_its_album() {
        let catalog = Catalog::in_memory().unwrap();
        let (first, second) = two_libraries(&catalog, "album-gone");
        let photos = catalog.photos(first.id, &Filter::default()).unwrap();
        let key = catalog.create_album("Gone").unwrap();
        catalog.set_in_album(&key, &[photos[0].id, photos[1].id], true).unwrap();

        std::fs::remove_file(&photos[0].path).unwrap();
        catalog.sync_library(&first).unwrap();
        let album = Filter { album: Some(key), ..Filter::default() };
        assert_eq!(names_of(&catalog.photos_everywhere(&album).unwrap()), ["b.RAF"]);
        std::fs::remove_dir_all(&first.path).unwrap();
        std::fs::remove_dir_all(&second.path).unwrap();
    }

    #[test]
    fn an_album_leaves_out_an_unplugged_library_and_follows_a_moved_one() {
        let home = temp_dir("album-home").join("catalog.db");
        let catalog = Catalog::open(&home).unwrap();
        let (first, second) = two_libraries(&catalog, "album-unplugged");
        let everything = catalog.photos_everywhere(&Filter::default()).unwrap();
        let key = catalog.create_album("Both").unwrap();
        catalog.set_in_album(&key, &everything.iter().map(|photo| photo.id).collect::<Vec<_>>(), true).unwrap();
        drop(catalog);

        let away = std::env::temp_dir().join(format!("numa-test-album-unplugged-away-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&away);
        std::fs::rename(&second.path, &away).unwrap();
        let catalog = Catalog::open(&home).unwrap();
        let album = Filter { album: Some(key.clone()), ..Filter::default() };
        assert_eq!(names_of(&catalog.photos_everywhere(&album).unwrap()), ["a.RAF", "b.RAF"]);

        catalog.remove_library(second.id).unwrap();
        let moved = catalog.add_library(&away).unwrap();
        catalog.sync_library(&moved).unwrap();
        assert_eq!(names_of(&catalog.photos_everywhere(&album).unwrap()), ["a.RAF", "b.RAF", "c.RAF", "d.JPG"]);

        drop(catalog);
        for dir in [first.path, away, home.parent().unwrap().to_path_buf()] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn every_library_is_one_filtered_grid() {
        let catalog = Catalog::in_memory().unwrap();
        let (first, second) = two_libraries(&catalog, "everywhere");
        let all = Filter { all_libraries: true, ..Filter::default() };
        assert!(all.spans_libraries());
        let photos = catalog.photos_everywhere(&all).unwrap();
        assert_eq!(photos.len(), 4);
        let libraries: std::collections::HashSet<i64> = photos.iter().map(|photo| split_id(photo.id).0).collect();
        assert_eq!(libraries, [first.id, second.id].into());

        let b = photos.iter().find(|photo| photo.path.ends_with("b.RAF")).unwrap();
        let d = photos.iter().find(|photo| photo.path.ends_with("d.JPG")).unwrap();
        catalog.set_rating(b.id, 5).unwrap();
        catalog.set_rating(d.id, 5).unwrap();
        catalog.set_flag(d.id, Flag::Picked).unwrap();

        let starred = Filter { min_rating: 5, sort: Sort::Name, ..all.clone() };
        assert_eq!(names_of(&catalog.photos_everywhere(&starred).unwrap()), ["b.RAF", "d.JPG"]);
        let raws = Filter { file_type: FileType::Raw, ..starred.clone() };
        assert_eq!(names_of(&catalog.photos_everywhere(&raws).unwrap()), ["b.RAF"]);
        let picked = Filter { flag: Some(Flag::Picked), ..starred };
        assert_eq!(names_of(&catalog.photos_everywhere(&picked).unwrap()), ["d.JPG"]);
        std::fs::remove_dir_all(&first.path).unwrap();
        std::fs::remove_dir_all(&second.path).unwrap();
    }

    #[test]
    fn a_photograph_says_which_library_it_came_from() {
        let (one, two) = (temp_dir("trip-one"), temp_dir("trip-two"));
        for root in [&one, &two] {
            std::fs::write(root.join("DSCF2310.RAF"), b"x").unwrap();
        }

        let catalog = Catalog::in_memory().unwrap();
        let holiday = catalog.add_library(&one).unwrap();
        let italy = catalog.add_library(&two).unwrap();
        for library in [&holiday, &italy] {
            catalog.sync_library(library).unwrap();
        }

        let from = |library: &Library| catalog.photos(library.id, &Filter::default()).unwrap().remove(0);
        let (a, b) = (from(&holiday), from(&italy));
        assert_eq!(a.path.file_name(), b.path.file_name(), "the same name in both, which is the point");
        assert_ne!(a.id, b.id, "two catalogs each counting from one must not hand out one id twice");

        assert_eq!(library_of(a.id), holiday.id);
        assert_eq!(library_of(b.id), italy.id);
        std::fs::remove_dir_all(&one).unwrap();
        std::fs::remove_dir_all(&two).unwrap();
    }

    #[test]
    fn the_label_and_the_pick_agree() {
        let root = temp_dir("label");
        for name in ["a.RAF", "b.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();

        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let frames = [
            numa_cull::Frame { sharpness: 1.1, blown: 0.0, hash: 0b01, ..Default::default() },
            numa_cull::Frame { sharpness: 0.4, blown: 0.0, hash: 0b01, ..Default::default() },
        ];
        let faces = [Some(0.2f32), Some(1.0f32)];
        for ((photo, frame), face) in photos.iter().zip(frames.iter()).zip(faces.iter()) {
            catalog.save_analysis(photo.id, numa_cull::VERSION, frame, Some(1), *face).unwrap();
        }

        let analysed = catalog.analysed(library.id).unwrap();
        let groups = vec![0usize; analysed.len()];
        let pick = numa_cull::best_of_each(&frames, &faces, &groups);
        let rows: Vec<(i64, Option<usize>, bool, f32)> =
            analysed.iter().enumerate().map(|(index, (id, _, _))| (*id, Some(0), pick.contains(&index), 0.0)).collect();
        catalog.save_bursts(&rows).unwrap();

        let labelled = catalog.photos(library.id, &Filter { best_of_burst: true, ..Default::default() }).unwrap();
        assert_eq!(labelled.len(), 1, "one of the two is the best of the run");
        assert!(
            labelled[0].path.ends_with("b.RAF"),
            "the card labelled the frame with the crisp background: {:?}",
            labelled[0].path
        );

        let by_pick = analysed[pick[0]].0;
        assert_eq!(labelled[0].id, by_pick, "the window function and best_of_each disagree");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_photographs_shape_is_kept() {
        let root = temp_dir("aspect");
        for name in ["a.RAF", "b.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }

        let dir = root.join(LIBRARY_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        Connection::open(dir.join("catalog.db"))
            .unwrap()
            .execute_batch(&LIBRARY_SCHEMA.replace("edits  TEXT,", "edits  TEXT").replace("aspect REAL\n", ""))
            .unwrap();

        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert!(photos.iter().all(|photo| photo.aspect.is_none()));

        catalog.set_aspects(&[(photos[0].id, 0.667)]).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(photos[0].aspect, Some(0.667));
        assert_eq!(photos[1].aspect, None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn faces_kept_before_are_sfaces() {
        let root = temp_dir("faces-model");
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let dir = root.join(LIBRARY_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open(dir.join("catalog.db")).unwrap();
        conn.execute_batch(LIBRARY_SCHEMA).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 1; \
             INSERT INTO photos (id, path, mtime) VALUES (1, 'a.RAF', 1); \
             INSERT INTO people (id, name) VALUES (1, 'Anna'); \
             INSERT INTO faces (photo_id, embedding) VALUES (1, zeroblob(512)); \
             INSERT INTO named_faces (photo_id, person_id, embedding) VALUES (1, 1, zeroblob(512)); \
             INSERT INTO ignored_faces (photo_id, embedding) VALUES (1, zeroblob(512));",
        )
        .unwrap();
        drop(conn);

        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let open = catalog.library(library.id).unwrap();
        assert_eq!(user_version(&open.conn), LIBRARY_VERSION);
        for table in ["faces", "named_faces", "ignored_faces"] {
            let model: String =
                open.conn.query_row(&format!("SELECT model FROM {table}"), [], |row| row.get(0)).unwrap();
            assert_eq!(model, "sface", "{table}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn faces_of_the_other_model_are_neither_grouped_nor_recognised() {
        let root = temp_dir("faces-other-model");
        for name in ["a.RAF", "b.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let (a, b) = (split_id(photos[0].id).1, split_id(photos[1].id).1);
        let mut anna = [0.0f32; people::LENGTH];
        anna[0] = 1.0;
        let frame = numa_cull::Frame { sharpness: 1.0, blown: 0.0, hash: 0, ..Default::default() };
        catalog
            .save_analysis_batch(numa_cull::VERSION, &[(photos[0].id, frame, Some(1), None, vec![(anna, None)])])
            .unwrap();

        let other = if people::MODEL == "sface" { "facenet" } else { "sface" };
        let bytes = embedding_bytes(&anna);
        let open = catalog.library(library.id).unwrap();
        open.conn.execute("INSERT INTO people (name) VALUES ('Ola')", []).unwrap();
        open.conn
            .execute(
                "INSERT INTO named_faces (photo_id, person_id, embedding, model) VALUES (?1, (SELECT id FROM people), ?2, ?3)",
                params![b, bytes, other],
            )
            .unwrap();
        open.conn
            .execute("INSERT INTO faces (photo_id, embedding, model) VALUES (?1, ?2, ?3)", params![b, bytes, other])
            .unwrap();
        open.conn
            .execute(
                "INSERT INTO ignored_faces (photo_id, embedding, model) VALUES (?1, ?2, ?3)",
                params![a, bytes, other],
            )
            .unwrap();

        assert_eq!(catalog.faces(library.id).unwrap().len(), 1, "only this model's face");
        assert!(catalog.named_faces().unwrap().is_empty(), "Ola's face is not one this model can compare");
        assert!(catalog.known_faces().unwrap().is_empty(), "nor is the face set aside");
        assert_eq!(catalog.names().unwrap(), vec!["Ola".to_string()], "but the name was typed");
        assert_eq!(
            catalog.people(library.id).unwrap(),
            vec![("Ola".to_string(), vec![photos[1].id])],
            "in b only: a is not recognised as her"
        );

        catalog
            .save_analysis_batch(numa_cull::VERSION, &[(photos[1].id, frame, Some(1), None, vec![(anna, None)])])
            .unwrap();
        let theirs: i64 =
            open.conn.query_row("SELECT COUNT(*) FROM faces WHERE model = ?1", [other], |row| row.get(0)).unwrap();
        assert_eq!(theirs, 1);
        assert_eq!(catalog.faces(library.id).unwrap().len(), 2);
        drop(open);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_catalog_has_a_version() {
        let version = |catalog: &Catalog, id: i64| user_version(&catalog.library(id).unwrap().conn);

        let old = temp_dir("version-old");
        std::fs::write(old.join("a.RAF"), b"x").unwrap();
        let dir = old.join(LIBRARY_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open(dir.join("catalog.db")).unwrap();
        conn.execute_batch(&LIBRARY_SCHEMA.replace("edits  TEXT,", "edits  TEXT").replace("aspect REAL\n", ""))
            .unwrap();
        conn.execute("INSERT INTO photos (path, mtime, rating) VALUES ('a.RAF', 1, 4)", []).unwrap();
        assert_eq!(user_version(&conn), 0);
        drop(conn);
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&old).unwrap();
        assert_eq!(version(&catalog, library.id), LIBRARY_VERSION);
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!((photos.len(), photos[0].rating), (1, 4), "the rows come across");

        let new = temp_dir("version-new");
        let made = catalog.add_library(&new).unwrap();
        assert_eq!(version(&catalog, made.id), LIBRARY_VERSION);

        let ahead = temp_dir("version-ahead");
        std::fs::write(ahead.join("a.RAF"), b"x").unwrap();
        let dir = ahead.join(LIBRARY_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open(dir.join("catalog.db")).unwrap();
        conn.execute_batch(LIBRARY_SCHEMA).unwrap();
        conn.execute("INSERT INTO photos (path, mtime) VALUES ('a.RAF', 1)", []).unwrap();
        conn.execute_batch("PRAGMA user_version = 99").unwrap();
        drop(conn);
        let other = catalog.add_library(&ahead).unwrap();
        assert_eq!(catalog.photos(other.id, &Filter::default()).unwrap().len(), 1, "it can be read");
        assert_eq!(version(&catalog, other.id), 99, "and is left as it was");
        assert!(
            catalog.library(other.id).unwrap().conn.execute("UPDATE photos SET rating = 1", []).is_err(),
            "but not written"
        );
        for dir in [old, new, ahead] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn migrations_run_in_order_and_stop_at_a_failure() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (id INTEGER); PRAGMA user_version = 1;").unwrap();
        let steps = [
            (2, "ALTER TABLE t ADD COLUMN a TEXT"),
            (3, "ALTER TABLE t ADD COLUMN a TEXT"),
            (4, "ALTER TABLE t ADD COLUMN b TEXT"),
        ];
        let err = upgrade(&conn, &steps, 4).unwrap_err();
        assert!(err.contains("version 3"), "{err}");
        assert_eq!(user_version(&conn), 2, "version 2 held");
        assert!(conn.prepare("SELECT a FROM t").is_ok() && conn.prepare("SELECT b FROM t").is_err());

        upgrade(&conn, &[(2, "ALTER TABLE t ADD COLUMN a TEXT"), (4, "ALTER TABLE t ADD COLUMN b TEXT")], 4).unwrap();
        assert_eq!(user_version(&conn), 4);
        assert!(conn.prepare("SELECT b FROM t").is_ok());
    }

    #[test]
    fn the_order_is_the_shutter_and_not_the_copy() {
        let root = temp_dir("captured");
        for name in ["a.RAF", "b.RAF", "c.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();

        let open = catalog.library(library.id).unwrap();
        for (name, mtime, taken) in [("a.RAF", 300, Some(10)), ("b.RAF", 200, Some(20)), ("c.RAF", 100, None)] {
            let touched = open
                .conn
                .execute("UPDATE photos SET mtime = ?1, taken = ?2 WHERE path = ?3", params![mtime, taken, name])
                .unwrap();
            assert_eq!(touched, 1, "no row for {name}: paths are stored relative to the library");
        }

        let order = |sort: Sort| {
            catalog
                .photos(library.id, &Filter { sort, ..Filter::default() })
                .unwrap()
                .iter()
                .map(|photo| photo.path.file_name().unwrap().to_string_lossy().to_string())
                .collect::<Vec<_>>()
        };

        assert_eq!(order(Sort::Captured), ["a.RAF", "b.RAF", "c.RAF"], "the copy's order won");

        assert_eq!(order(Sort::Rating), ["a.RAF", "b.RAF", "c.RAF"]);

        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let mut across = photos.clone();
        across.sort_by(|a, b| Sort::Captured.compare(false, a, b));
        assert_eq!(
            across.iter().map(|p| p.path.file_name().unwrap()).collect::<Vec<_>>(),
            photos.iter().map(|p| p.path.file_name().unwrap()).collect::<Vec<_>>(),
            "SQLite and Rust must agree, or one library sorts differently from two"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn photographs_from_several_libraries_sort_as_one_query_would() {
        let photo = |id: i64, mtime: i64, rating: u8, sharpness: Option<f32>| Photo {
            id,
            path: PathBuf::from(format!("/{id}.raf")),
            mtime,
            taken: None,
            rating,
            flag: Flag::None,
            label: Label::None,
            sharpness,
            blown: None,
            best_of_burst: false,
            burst: None,
            echo: None,
            exposure: None,
            focal35: None,
            raw_clipped: None,
            raw_dark: None,
            eyes_closed: None,
            faces: None,
            face_sharpness: None,
            brightness: None,
            contrast: None,
            suggested: None,
            edited: false,
            aspect: None,
        };
        let photos = [photo(1, 30, 2, None), photo(2, 10, 5, Some(0.2)), photo(3, 20, 5, Some(0.9))];
        let order = |sort: Sort| {
            let mut sorted = photos.to_vec();
            sorted.sort_by(|a, b| sort.compare(false, a, b));
            sorted.iter().map(|photo| photo.id).collect::<Vec<_>>()
        };
        assert_eq!(order(Sort::Captured), [2, 3, 1]);
        assert_eq!(order(Sort::Rating), [2, 3, 1]);

        assert_eq!(order(Sort::Sharpness), [3, 2, 1]);
    }
}
