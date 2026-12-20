use rusqlite::Connection;

pub(super) const LEGACY_SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;

CREATE TABLE IF NOT EXISTS libraries (
    id   INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    -- LIB-009: what to call it. Null means the folder's own name, which is
    -- right until two shoots are both called "100_FUJI".
    name TEXT
);

-- A path is unique within its library, not across all of them: two libraries
-- may legitimately overlap, and a global constraint made the nested one record
-- nothing at all and show itself as empty.
CREATE TABLE IF NOT EXISTS photos (
    id         INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    path       TEXT NOT NULL,
    mtime      INTEGER NOT NULL,
    rating     INTEGER NOT NULL DEFAULT 0,
    flag       INTEGER NOT NULL DEFAULT 0,
    edits      TEXT,
    UNIQUE(library_id, path)
);

CREATE INDEX IF NOT EXISTS photos_library ON photos(library_id);

-- Small things the application should remember between runs. A table rather
-- than a file beside one, so there is still exactly one thing to back up.
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- CULL: what a pass of the measures found. A separate table on purpose — these
-- are suggestions, and they are never going to sit in the same row as the
-- rating the photographer typed. Dropping the table forgets every suggestion
-- and loses no work.
CREATE TABLE IF NOT EXISTS analysis (
    photo_id  INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    version   INTEGER NOT NULL,
    sharpness REAL    NOT NULL,
    blown     REAL    NOT NULL,
    hash      INTEGER NOT NULL,
    burst     INTEGER,
    best      INTEGER NOT NULL DEFAULT 0,
    -- CULL-003: null means the detector never ran, zero means it ran and found
    -- nobody. Those are different answers and the grid shows them differently.
    faces     INTEGER,
    face_sharpness REAL,
    -- CULL-004: a suggested rating, 0..5.
    suggested REAL
);

-- LIB-014: the names the photographer gave faces. Only what they typed is
-- kept — a face nobody named is not a row — and each name travels to other
-- photographs by likeness rather than being written onto them, so a name given
-- later reaches every photograph already taken.
CREATE TABLE IF NOT EXISTS people (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE IF NOT EXISTS named_faces (
    id        INTEGER PRIMARY KEY,
    photo_id  INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    -- SFace's 128 numbers, little-endian f32.
    embedding BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS named_faces_photo ON named_faces(photo_id);
-- LIB-014: and every face the measure pass found, named or not — what "every
-- photograph Anna is in" is worked out from. Derived, like `analysis`: dropping
-- it costs a pass of Analyse and no work.
CREATE TABLE IF NOT EXISTS faces (
    photo_id  INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    embedding BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS faces_photo ON faces(photo_id);
"#;

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    let existing: String = conn
        .query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'photos'", [], |row| row.get(0))
        .map_err(|err| err.to_string())?;

    conn.execute(
        "UPDATE photos SET edits = NULL WHERE edits LIKE \
         '%\"white_balance\":null,\"film_simulation\":null,\"operations\":[]}'",
        [],
    )
    .map_err(|err| format!("could not tidy stored edits: {err}"))?;

    let analysis_columns: Vec<String> = conn
        .prepare("SELECT * FROM analysis LIMIT 0")
        .map(|stmt| stmt.column_names().map(|name| name.to_string()).collect())
        .unwrap_or_default();
    let expected = ["faces", "face_sharpness", "suggested"];

    let analysis_sql: String = conn
        .query_row("SELECT sql FROM sqlite_master WHERE name = 'analysis'", [], |row| row.get(0))
        .unwrap_or_default();
    if !analysis_columns.is_empty()
        && (!expected.iter().all(|want| analysis_columns.iter().any(|have| have == want))
            || analysis_sql.contains("photos_old"))
    {
        conn.execute_batch("DROP TABLE analysis;")
            .map_err(|err| format!("could not replace the analysis table: {err}"))?;
        conn.execute_batch(LEGACY_SCHEMA).map_err(|err| err.to_string())?;
    }

    let has_name: bool = conn
        .prepare("SELECT * FROM libraries LIMIT 0")
        .map(|stmt| stmt.column_names().any(|column| column == "name"))
        .unwrap_or(true);
    if !has_name {
        conn.execute("ALTER TABLE libraries ADD COLUMN name TEXT", [])
            .map_err(|err| format!("could not add the folder name column: {err}"))?;
    }

    if !existing.contains("path       TEXT NOT NULL UNIQUE") {
        return Ok(());
    }

    conn.execute_batch(
        r#"
PRAGMA foreign_keys = OFF;
-- Since 3.26 a rename also rewrites the foreign keys that point at the table,
-- which would leave `analysis` referencing `photos_old` once it is dropped.
PRAGMA legacy_alter_table = ON;
BEGIN;
ALTER TABLE photos RENAME TO photos_old;
CREATE TABLE photos (
    id         INTEGER PRIMARY KEY,
    library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    path       TEXT NOT NULL,
    mtime      INTEGER NOT NULL,
    rating     INTEGER NOT NULL DEFAULT 0,
    flag       INTEGER NOT NULL DEFAULT 0,
    edits      TEXT,
    UNIQUE(library_id, path)
);
INSERT INTO photos (id, library_id, path, mtime, rating, flag, edits)
    SELECT id, library_id, path, mtime, rating, flag, edits FROM photos_old;
DROP TABLE photos_old;
CREATE INDEX IF NOT EXISTS photos_library ON photos(library_id);
COMMIT;
PRAGMA legacy_alter_table = OFF;
PRAGMA foreign_keys = ON;
"#,
    )
    .map_err(|err| format!("could not migrate the catalog: {err}"))
}

pub(super) const HOME_SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;

CREATE TABLE IF NOT EXISTS libraries (
    id   INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    -- LIB-009: what to call it. Null means the folder's own name, which is
    -- right until two shoots are both called "100_FUJI".
    name TEXT
);

-- Small things the application should remember between runs.
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- LIB-008: albums, named here because an album may hold photographs from any
-- library and this is the one catalog that spans them. Which photographs are
-- in one is in each library's own catalog, under the album's key.
CREATE TABLE IF NOT EXISTS albums (
    key  TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);

-- HOME-019 in the apps: Tidy Up's sets settled, never asked again, and each
-- file's xxh3-128 where two files of one size had to be compared — what
-- Numa Home keeps in its server.db (`tidy::Ledger`). Tables an older Numa
-- does not read, so nothing of its own is changed for it.
CREATE TABLE IF NOT EXISTS tidy_settled (key TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS tidy_hashes (
    path  TEXT PRIMARY KEY,
    mtime INTEGER NOT NULL,
    size  INTEGER NOT NULL,
    hash  TEXT NOT NULL
);

-- LIB-064, TRIP-001: what an album was made, and its chapters. Tables of
-- their own, as an album's name is: the photographs in a chapter are in each
-- library's catalog (`chapter_photos`), these say which chapters there are
-- and in what order. No new catalog version: an older Numa does not know the
-- tables and leaves them alone. A plain album has no `album_kinds` row.
CREATE TABLE IF NOT EXISTS album_kinds (
    album TEXT PRIMARY KEY,
    kind  TEXT NOT NULL
);
-- `first_day` and `last_day` are day numbers (seconds / 86 400), both or
-- neither; `place` is a trip's chapter, with the town's own position.
CREATE TABLE IF NOT EXISTS album_chapters (
    key       TEXT PRIMARY KEY,
    album     TEXT NOT NULL,
    position  INTEGER NOT NULL,
    name      TEXT NOT NULL,
    words     TEXT NOT NULL DEFAULT '',
    place     TEXT,
    latitude  REAL,
    longitude REAL,
    first_day INTEGER,
    last_day  INTEGER
);
CREATE INDEX IF NOT EXISTS album_chapters_album ON album_chapters(album, position);
-- A chapter's clock times, a wedding's "Ceremony 11:00–14:00": the first and
-- last second it holds, on the clock of a photograph's `taken`. Its days
-- (`first_day`, `last_day`) are set with it, so a Numa from before still
-- reads the days. A table of its own and no new catalog version.
CREATE TABLE IF NOT EXISTS chapter_times (
    chapter TEXT PRIMARY KEY,
    starts  INTEGER NOT NULL,
    ends    INTEGER NOT NULL
);
-- HOME-058: an album here that Numa Home has too: Home's key for it, what
-- both last agreed of it (a document, `home::album_sync`), and Home's mark
-- of that state. A table of its own and no new catalog version.
CREATE TABLE IF NOT EXISTS album_at_home (
    album  TEXT PRIMARY KEY,
    id     TEXT NOT NULL UNIQUE,
    agreed TEXT,
    digest TEXT
);
-- LIB-063: the album's own text, and its days: a day's report, under the
-- chapter it sits in ('' for none, never null: a key with a null in it is
-- never the same twice), or a day added to write on without photographs.
-- A row is a day on the page. The texts are the one Markdown subset
-- (`crate::markdown`); `changed` is when the words last changed, the order
-- two sides' words are kept in (`home::album_sync`). Tables of their own
-- and no new catalog version: an older Numa leaves them as they are.
CREATE TABLE IF NOT EXISTS album_texts (
    album   TEXT PRIMARY KEY,
    text    TEXT NOT NULL,
    changed INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS album_days (
    album   TEXT NOT NULL,
    chapter TEXT NOT NULL DEFAULT '',
    day     INTEGER NOT NULL,
    text    TEXT NOT NULL DEFAULT '',
    changed INTEGER NOT NULL,
    PRIMARY KEY (album, chapter, day)
);
-- A day's cover, chosen with Use as Cover: the photograph by its id here.
-- Without a row, or once that photograph is off the day, its first stays the
-- cover. A table of its own and no new catalog version.
CREATE TABLE IF NOT EXISTS album_covers (
    album TEXT NOT NULL,
    day   INTEGER NOT NULL,
    photo INTEGER NOT NULL,
    PRIMARY KEY (album, day)
);
"#;

pub(super) const LIBRARY_SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = DELETE;

-- Paths are relative to the library's folder, so the folder can move — to
-- another drive, another mount point, another computer — and still be itself.
-- IO-005: `taken` is the EXIF DateTimeOriginal, and `mtime` the file's own
-- date. Both are kept because either can be the only one there is: a scan
-- always has the file's date, and a photograph without EXIF — a scan of a
-- negative, an export that dropped its tags — has no other.
CREATE TABLE IF NOT EXISTS photos (
    id     INTEGER PRIMARY KEY,
    path   TEXT NOT NULL UNIQUE,
    mtime  INTEGER NOT NULL,
    taken  INTEGER,
    rating INTEGER NOT NULL DEFAULT 0,
    flag   INTEGER NOT NULL DEFAULT 0,
    edits  TEXT,
    -- PERF-051: width over height, as the thumbnail has it; null until one
    -- has been seen. What the grid lays a photograph out by.
    aspect REAL,
    -- LIB-026: which body (`exif::camera_key`, empty when the file does not
    -- say; null until a scan has read it) and what its own clock said.
    -- `taken` is that plus the body's offset in `clocks`, so everything that
    -- orders or groups by `taken` is on the library's one timeline.
    camera TEXT,
    camera_time INTEGER
);

-- LIB-026: each body's clock, in seconds to add to what it wrote, and
-- whether that is applied. A row is kept switched off rather than deleted, so
-- the offset found is still there to switch back on.
CREATE TABLE IF NOT EXISTS clocks (
    camera  TEXT PRIMARY KEY,
    seconds INTEGER NOT NULL,
    applied INTEGER NOT NULL DEFAULT 1
);

-- LIB-027: frames of Numa's clock, and the moment the code in them showed —
-- a slate, which says what its body's clock was off by and is no photograph.
CREATE TABLE IF NOT EXISTS slates (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    shown    INTEGER NOT NULL
);

-- DOC-004: each photograph's history, so stepping back reaches past the moment
-- it was opened. The states as a JSON array of edit stacks, oldest first, and
-- which of them is on screen. A table of its own because the photographs'
-- rows are read for every grid, and this is read only when one is opened.
CREATE TABLE IF NOT EXISTS history (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    states   TEXT NOT NULL
);

-- DOC-005: named versions of one photograph's edit, each the same stack
-- `edits` holds. A name is taken once per photograph.
CREATE TABLE IF NOT EXISTS snapshots (
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    name     TEXT NOT NULL,
    created  INTEGER NOT NULL,
    edits    TEXT NOT NULL,
    PRIMARY KEY (photo_id, name)
);

-- DOC-008: which look a step of the history came with, by a fingerprint of the
-- edit it left (`made::digest`), with the look's name and notes as they were
-- then. Not by position: the history drops its oldest steps and the Apple
-- clients save it without knowing of this.
CREATE TABLE IF NOT EXISTS made_looks (
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    digest   TEXT NOT NULL,
    look     TEXT NOT NULL,
    PRIMARY KEY (photo_id, digest)
);

-- CULL: what a pass of the measures found. A separate table on purpose — these
-- are suggestions, and they are never going to sit in the same row as the
-- rating the photographer typed. Dropping the table forgets every suggestion
-- and loses no work.
CREATE TABLE IF NOT EXISTS analysis (
    photo_id  INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    version   INTEGER NOT NULL,
    sharpness REAL    NOT NULL,
    blown     REAL    NOT NULL,
    hash      INTEGER NOT NULL,
    burst     INTEGER,
    best      INTEGER NOT NULL DEFAULT 0,
    -- CULL-003: null means the detector never ran, zero means it ran and found
    -- nobody. Those are different answers and the grid shows them differently.
    faces     INTEGER,
    face_sharpness REAL,
    -- CULL-004: a suggested rating, 0..5.
    suggested REAL,
    -- CULL-005: the frame's tone, which a learned score reads alongside the rest.
    brightness REAL,
    contrast REAL,
    colourfulness REAL,
    -- FT-029 C8: the second hash, and the photograph of the same scene later
    -- or earlier that it found (this catalog's row), if there is one.
    shape INTEGER,
    echo INTEGER,
    -- FT-029 C6: the exposure time in seconds and the 35 mm focal length.
    exposure REAL,
    focal35 REAL,
    -- FT-029 C2: clipping and deep shadow on the raw's own values.
    raw_clipped REAL,
    raw_dark REAL,
    -- FT-029 C4: 1 when both eyes of the largest face read as closed, 0 open.
    eyes_closed INTEGER
);

-- LIB-014: the names the photographer gave faces. Only what they typed is
-- kept — a face nobody named is not a row — and each name travels to other
-- photographs by likeness rather than being written onto them. Per library,
-- and put together by name across every library that can be reached, so a
-- folder taken elsewhere still knows who is in it.
CREATE TABLE IF NOT EXISTS people (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE IF NOT EXISTS named_faces (
    id        INTEGER PRIMARY KEY,
    photo_id  INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    -- SFace's 128 numbers, little-endian f32.
    embedding BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS named_faces_photo ON named_faces(photo_id);
-- LIB-014: faces the photographer said are nobody to name — a stranger in the
-- background, a statue. Like a name, they travel by likeness: a face like one
-- of these is not asked about again.
CREATE TABLE IF NOT EXISTS ignored_faces (
    id        INTEGER PRIMARY KEY,
    photo_id  INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    embedding BLOB NOT NULL
);
-- Every photograph deleted looks here for its rows, for the cascade.
CREATE INDEX IF NOT EXISTS ignored_faces_photo ON ignored_faces(photo_id);
-- LIB-014: and every face the measure pass found, named or not. Derived, like
-- `analysis`: dropping it costs a pass of Analyse and no work.
CREATE TABLE IF NOT EXISTS faces (
    photo_id  INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    embedding BLOB NOT NULL,
    -- The face as a small JPEG, for the People view.
    portrait  BLOB
);
CREATE INDEX IF NOT EXISTS faces_photo ON faces(photo_id);

-- FT-029 C10: what the photographer did in the loupe, in order — every mark,
-- every mark taken back, and every frame looked at and passed without one, with
-- how long it was looked at. What a score learned from this photographer's own
-- taste needs and the stars alone do not say: "seen, and not this one".
CREATE TABLE IF NOT EXISTS decisions (
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    at       INTEGER NOT NULL,
    action   TEXT NOT NULL,
    dwell_ms INTEGER
);
CREATE INDEX IF NOT EXISTS decisions_photo ON decisions(photo_id);

-- FT-029 C9: what the photographer set for this shoot, which travels with it —
-- how many picks the cull is aiming for.
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- LIB-008: which photographs here are in which album. Here rather than beside
-- the album's name at home, because nothing home could point with survives:
-- a library gets a new id when its folder is added back or from another
-- drive, its path changes with the drive, and a photograph's row number is
-- handed out again after a rescan forgets it. This row moves with the folder,
-- and a photograph gone from disk leaves its albums by the cascade. The album
-- is its key rather than its name, so renaming one while a drive is unplugged
-- does not lose that drive's photographs.
CREATE TABLE IF NOT EXISTS album_photos (
    album    TEXT NOT NULL,
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    PRIMARY KEY (album, photo_id)
);
-- The key leads with the album, so asking by photograph — a photograph's
-- albums, the cascade when one is deleted — needs its own.
CREATE INDEX IF NOT EXISTS album_photos_photo ON album_photos(photo_id);

-- MASK-015: what the found-masks model named in a photograph (`masks::Chips`):
-- the chips as JSON and the model's grid of classes, deflated, one byte a
-- cell. `asked` is the framing and the model it was asked with; an answer
-- asked otherwise is not read back. Derived: dropping the table costs a model
-- run per photograph next time, and no work.
CREATE TABLE IF NOT EXISTS found (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    asked    TEXT NOT NULL,
    chips    TEXT NOT NULL,
    grid     BLOB NOT NULL
);

-- IO-033: where a photograph was taken, when the camera did not say and a
-- track did. The camera's own position stays in its file and is not copied
-- here; an export writes this one where the camera wrote none.
CREATE TABLE IF NOT EXISTS positions (
    photo_id  INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    latitude  REAL NOT NULL,
    longitude REAL NOT NULL
);

-- What each photograph's file said of where it was taken (`exif::position`)
-- when it had this `mtime`, so a file is read again only once it changes;
-- null for a file without GPS. A place above wins over it. Derived: dropping
-- the table costs a read of every file, and no work.
CREATE TABLE IF NOT EXISTS file_positions (
    photo_id  INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    mtime     INTEGER NOT NULL,
    latitude  REAL,
    longitude REAL
);

-- LIB-062: a caption with a photograph, what the photographer wrote of it.
-- A table of its own and no new version (`catalog/caption.rs` says why).
-- `changed` is when its words last changed here, set by whoever writes it:
-- the order two sides' words are kept in when both wrote (`sync::caption`).
-- A photograph without a caption has no row.
CREATE TABLE IF NOT EXISTS captions (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    text     TEXT NOT NULL,
    changed  INTEGER NOT NULL
);

-- LIB-066: a photograph's colour label, 1 red to 4 blue (`catalog::Label`);
-- one without a label has no row. A table of its own and no new version, as
-- `captions` is, so an older Numa still writes this catalog. The triggers
-- date a change in `photos.changed`, as a star's is, for Numa Home's rounds.
CREATE TABLE IF NOT EXISTS labels (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    label    INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS labels_added AFTER INSERT ON labels
BEGIN UPDATE photos SET changed = CAST(strftime('%s', 'now') AS INTEGER) WHERE id = NEW.photo_id; END;
CREATE TRIGGER IF NOT EXISTS labels_changed AFTER UPDATE ON labels WHEN OLD.label IS NOT NEW.label
BEGIN UPDATE photos SET changed = CAST(strftime('%s', 'now') AS INTEGER) WHERE id = NEW.photo_id; END;
CREATE TRIGGER IF NOT EXISTS labels_taken AFTER DELETE ON labels
BEGIN UPDATE photos SET changed = CAST(strftime('%s', 'now') AS INTEGER) WHERE id = OLD.photo_id; END;

-- LIB-075: a photograph's time set by hand (Adjust Date and Time…), in the
-- seconds `taken` has, and the zone it was in ("+09:00"); one the file's
-- time is right for has no row. `was` is `taken` before it was first set,
-- what a photograph with no camera time goes back to. A table of its own and
-- no new version, as `labels` is. The triggers write it into `taken`, put
-- the file's time with its camera's clock back when it goes, keep it there
-- whatever else writes `taken` (an older Numa's scan), and date the change
-- as a mark's.
CREATE TABLE IF NOT EXISTS times (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    seconds  INTEGER NOT NULL,
    zone     TEXT,
    was      INTEGER
);
CREATE TRIGGER IF NOT EXISTS times_added AFTER INSERT ON times
BEGIN UPDATE photos SET taken = NEW.seconds, changed = CAST(strftime('%s', 'now') AS INTEGER) WHERE id = NEW.photo_id; END;
CREATE TRIGGER IF NOT EXISTS times_changed AFTER UPDATE ON times WHEN OLD.seconds IS NOT NEW.seconds OR OLD.zone IS NOT NEW.zone
BEGIN UPDATE photos SET taken = NEW.seconds, changed = CAST(strftime('%s', 'now') AS INTEGER) WHERE id = NEW.photo_id; END;
CREATE TRIGGER IF NOT EXISTS times_taken AFTER DELETE ON times
BEGIN UPDATE photos SET changed = CAST(strftime('%s', 'now') AS INTEGER),
    taken = CASE WHEN camera_time IS NULL THEN OLD.was
        ELSE camera_time + IFNULL((SELECT seconds FROM clocks WHERE clocks.camera = photos.camera AND applied), 0) END
    WHERE id = OLD.photo_id; END;
CREATE TRIGGER IF NOT EXISTS times_kept AFTER UPDATE OF taken ON photos
WHEN (SELECT seconds FROM times WHERE photo_id = NEW.id) IS NOT NULL AND (SELECT seconds FROM times WHERE photo_id = NEW.id) IS NOT NEW.taken
BEGIN UPDATE photos SET taken = (SELECT seconds FROM times WHERE photo_id = NEW.id) WHERE id = NEW.id; END;

-- LIB-067: what a photograph is filed under and who owns it: a title, a
-- copyright, a place in words, and keywords one per line, each a path with
-- `|` between its levels ("Places|Japan|Kyoto"). Its caption is `captions`.
-- `changed` as `captions` has it. A table of its own and no new version.
CREATE TABLE IF NOT EXISTS photo_info (
    photo_id  INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    title     TEXT NOT NULL DEFAULT '',
    copyright TEXT NOT NULL DEFAULT '',
    location  TEXT NOT NULL DEFAULT '',
    keywords  TEXT NOT NULL DEFAULT '',
    changed   INTEGER NOT NULL
);

-- LIB-064: which chapter of an album a photograph is in, kept in its
-- library's catalog as `album_photos` is, so it goes where the folder goes.
-- The chapter's key is named in the home catalog (`album_chapters`). A
-- table of its own and no new version, as `captions` is.
CREATE TABLE IF NOT EXISTS chapter_photos (
    chapter  TEXT NOT NULL,
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    PRIMARY KEY (chapter, photo_id)
);
CREATE INDEX IF NOT EXISTS chapter_photos_photo ON chapter_photos(photo_id);

-- TRIP-011: a photograph of an album put on a day by hand stands on that day
-- (a day number, seconds / 86 400), whatever its capture date. A table of
-- its own and no new version, as `chapter_photos` is.
CREATE TABLE IF NOT EXISTS album_placed (
    album    TEXT NOT NULL,
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    day      INTEGER NOT NULL,
    PRIMARY KEY (album, photo_id)
);

-- TRIP-022: a day of an album put in its own order: each photograph's place
-- in its day, the lowest first. A day without rows is in time order. A table
-- of its own and no new version, as `album_placed` is.
CREATE TABLE IF NOT EXISTS album_order (
    album    TEXT NOT NULL,
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    PRIMARY KEY (album, photo_id)
);

-- HOME-051: photographs of a Numa Home library whose originals are not on
-- this computer: each one's id on the server and the original's size. The
-- row in `photos` is ordinary; this says its file is not meant to be there,
-- so a scan neither prunes it nor counts it, until the file is found.
CREATE TABLE IF NOT EXISTS at_home (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    id       TEXT NOT NULL,
    size     INTEGER NOT NULL DEFAULT 0
);

-- GEOM-005: Auto's read of a photograph (`auto::scene::Scene`), in the frame
-- as shot rather than the cropped one `found` is of, so the two are kept
-- apart: its readings as JSON and the segmentation's grid as `found` keeps
-- it. Derived: dropping it costs a read on the next press.
CREATE TABLE IF NOT EXISTS auto_read (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    asked    TEXT NOT NULL,
    scene    TEXT NOT NULL,
    grid     BLOB NOT NULL
);
"#;

pub(super) const LIBRARY_VERSION: u32 = 2;

pub(super) const LIBRARY_MIGRATIONS: &[(u32, &str)] = &[

    (
        2,
        "ALTER TABLE faces ADD COLUMN model TEXT NOT NULL DEFAULT 'sface'; \
         ALTER TABLE named_faces ADD COLUMN model TEXT NOT NULL DEFAULT 'sface'; \
         ALTER TABLE ignored_faces ADD COLUMN model TEXT NOT NULL DEFAULT 'sface'",
    ),
];

pub(super) const HOME_VERSION: u32 = 1;
pub(super) const HOME_MIGRATIONS: &[(u32, &str)] = &[];

pub(super) fn user_version(conn: &Connection) -> u32 {
    conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).map_or(0, |version| version.max(0) as u32)
}

pub(super) fn upgrade(conn: &Connection, migrations: &[(u32, &str)], current: u32) -> Result<(), String> {
    let have = user_version(conn).max(1);
    for (version, sql) in migrations.iter().filter(|(version, _)| *version > have) {
        conn.execute_batch(&format!("BEGIN; {sql}; PRAGMA user_version = {version}; COMMIT;")).map_err(|err| {
            let _ = conn.execute_batch("ROLLBACK");
            format!("could not bring the catalog to version {version}: {err}")
        })?;
    }
    if user_version(conn) != current {
        conn.execute_batch(&format!("PRAGMA user_version = {current}")).map_err(|err| err.to_string())?;
    }
    Ok(())
}

const BASELINE_COLUMNS: &[(&str, &str, &str)] = &[

    ("faces", "portrait", "ALTER TABLE faces ADD COLUMN portrait BLOB"),

    ("analysis", "colourfulness", "ALTER TABLE analysis ADD COLUMN brightness REAL; ALTER TABLE analysis ADD COLUMN contrast REAL; ALTER TABLE analysis ADD COLUMN colourfulness REAL"),

    ("analysis", "shape", "ALTER TABLE analysis ADD COLUMN shape INTEGER; ALTER TABLE analysis ADD COLUMN echo INTEGER"),

    ("analysis", "exposure", "ALTER TABLE analysis ADD COLUMN exposure REAL; ALTER TABLE analysis ADD COLUMN focal35 REAL"),

    ("analysis", "raw_clipped", "ALTER TABLE analysis ADD COLUMN raw_clipped REAL; ALTER TABLE analysis ADD COLUMN raw_dark REAL"),

    ("analysis", "eyes_closed", "ALTER TABLE analysis ADD COLUMN eyes_closed INTEGER"),

    ("photos", "taken", "ALTER TABLE photos ADD COLUMN taken INTEGER"),

    ("photos", "aspect", "ALTER TABLE photos ADD COLUMN aspect REAL"),
];

pub(super) fn add_missing_columns(conn: &Connection) -> Result<(), String> {
    for (table, probe, sql) in BASELINE_COLUMNS {
        let has = conn
            .prepare(&format!("SELECT * FROM {table} LIMIT 0"))
            .map(|statement| statement.column_names().any(|name| name == *probe))
            .unwrap_or(true);
        if !has {
            conn.execute_batch(sql).map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}
