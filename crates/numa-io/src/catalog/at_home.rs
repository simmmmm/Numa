use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::params;

use super::{clocks, global_id, split_id, text, Catalog, Flag, OpenLibrary, LIBRARY_DIR};

#[derive(Clone, Debug, PartialEq)]
pub struct AtHome {

    pub path: String,

    pub id: String,

    pub size: u64,
    pub mtime: i64,
    pub taken: Option<i64>,
    pub rating: u8,
    pub flag: Flag,

    pub caption: String,

    pub label: super::Label,
    pub info: super::Info,

    pub time: Option<super::SetTime>,
}

pub(super) fn migrate(conn: &rusqlite::Connection) -> Result<(), String> {
    let has_changed = conn
        .prepare("SELECT * FROM photos LIMIT 0")
        .map(|statement| statement.column_names().any(|name| name == "changed"))
        .unwrap_or(true);
    if !has_changed {
        conn.execute("ALTER TABLE photos ADD COLUMN changed INTEGER", []).map_err(text)?;
    }
    conn.execute_batch(
        "CREATE TRIGGER IF NOT EXISTS photos_changed AFTER UPDATE OF edits, rating, flag ON photos \
         WHEN OLD.edits IS NOT NEW.edits OR OLD.rating IS NOT NEW.rating OR OLD.flag IS NOT NEW.flag \
         BEGIN UPDATE photos SET changed = CAST(strftime('%s', 'now') AS INTEGER) WHERE id = NEW.id; END;",
    )
    .map_err(text)
}

pub fn home_thumb(root: &Path, id: &str) -> PathBuf {
    root.join(LIBRARY_DIR).join("home").join(format!("{id}.jpg"))
}

pub fn home_preview(root: &Path, id: &str) -> PathBuf {
    let text = format!("{}\0{id}", root.display());
    let hash =
        text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3));
    crate::thumbs::cache_dir().join(format!("home-{hash:016x}.jpg"))
}

pub(super) fn stand_in_all(open: &OpenLibrary) {
    let Ok(mut stmt) = open.conn.prepare("SELECT p.path, h.id FROM at_home h JOIN photos p ON p.id = h.photo_id")
    else {
        return;
    };
    let Ok(rows) = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))) else { return };
    for (path, id) in rows.flatten() {
        crate::thumbs::stand_in(open.absolute(&path), home_thumb(&open.root, &id));
    }
}

pub(super) fn found_here(
    open: &OpenLibrary,
    tx: &rusqlite::Transaction,
    paths: &std::collections::HashSet<String>,
) -> Result<(), String> {
    type Home = (i64, String, String, i64, Option<String>);
    let homes: Vec<Home> = {
        let sql = "SELECT h.photo_id, p.path, h.id, p.mtime, p.edits FROM at_home h JOIN photos p ON p.id = h.photo_id";
        let mut stmt = tx.prepare(sql).map_err(text)?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))
            .map_err(text)?;
        rows.flatten().filter(|(_, path, ..)| paths.contains(path)).collect()
    };
    for (local, path, id, mtime, edits) in homes {
        tx.execute("DELETE FROM at_home WHERE photo_id = ?1", params![local]).map_err(text)?;
        let file = open.absolute(&path);
        crate::thumbs::forget_stand_in(&file);
        let edge = crate::thumbs::LIBRARY_EDGE;
        if let Ok(thumb) = image::open(home_thumb(&open.root, &id)) {
            crate::thumbs::store(&file, mtime, edge, edits.as_deref(), &crate::thumbs::shrunk(thumb, edge).into_rgb8());
        }
        let _ = std::fs::remove_file(home_thumb(&open.root, &id));
        let _ = std::fs::remove_file(home_preview(&open.root, &id));
    }
    Ok(())
}

impl Catalog {

    pub fn changed_times(&self, library_id: i64) -> Result<HashMap<i64, i64>, String> {
        let open = self.library(library_id)?;
        let mut stmt = open.conn.prepare("SELECT id, changed FROM photos WHERE changed IS NOT NULL").map_err(text)?;
        let rows =
            stmt.query_map([], |row| Ok((global_id(library_id, row.get(0)?), row.get::<_, i64>(1)?))).map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn back_home(&self, photo_id: i64, id: &str, size: u64) -> Result<(), String> {
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        let path: String = open
            .conn
            .query_row("SELECT path FROM photos WHERE id = ?1", params![local], |row| row.get(0))
            .map_err(text)?;
        open.conn
            .execute(
                "INSERT OR REPLACE INTO at_home (photo_id, id, size) VALUES (?1, ?2, ?3)",
                params![local, id, size as i64],
            )
            .map_err(text)?;
        crate::thumbs::stand_in(open.absolute(&path), home_thumb(&open.root, id));
        Ok(())
    }

    pub fn keep_aside(
        &self,
        photo_id: i64,
        name: &str,
        other: &numa_core::document::Document,
    ) -> Result<String, String> {
        let names: std::collections::HashSet<String> =
            self.snapshots(photo_id)?.into_iter().map(|(name, _)| name).collect();
        let name = std::iter::once(name.to_string())
            .chain((2..).map(|n| format!("{name} {n}")))
            .find(|name| !names.contains(name))
            .expect("a free name");
        self.save_snapshot(photo_id, &name, other)?;
        let now =
            self.own_edits(photo_id)?.unwrap_or_else(|| numa_core::document::Document::new(other.source.path.clone()));
        let mut states = self.load_history(photo_id)?.map_or_else(Vec::new, |(states, _)| states);
        states.extend([other.clone(), now]);
        let keep = states.len().saturating_sub(crate::history::HISTORY_KEPT);
        states.drain(..keep);
        self.save_history(photo_id, &states, states.len() - 1)?;
        Ok(name)
    }

    pub fn add_at_home(&self, library_id: i64, photos: &[AtHome]) -> Result<usize, String> {
        let open = self.library(library_id)?;
        open.connected()?;
        let tx = open.conn.unchecked_transaction().map_err(text)?;
        let mut added = 0;
        for photo in photos {
            let inserted = tx
                .execute(
                    "INSERT OR IGNORE INTO photos (path, mtime, taken, rating, flag) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![photo.path, photo.mtime, photo.taken, photo.rating.min(5), photo.flag.to_i64()],
                )
                .map_err(text)?;
            if inserted == 0 {
                continue;
            }
            let local = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO at_home (photo_id, id, size) VALUES (?1, ?2, ?3)",
                params![local, photo.id, photo.size as i64],
            )
            .map_err(text)?;
            let caption = super::tidy_caption(&photo.caption);
            if !caption.is_empty() {
                tx.execute("INSERT INTO captions (photo_id, text, changed) VALUES (?1, ?2, CAST(strftime('%s', 'now') AS INTEGER))", params![local, caption])
                    .map_err(text)?;
            }
            if photo.label != super::Label::None {
                tx.execute(
                    "INSERT INTO labels (photo_id, label) VALUES (?1, ?2)",
                    params![local, photo.label.to_i64()],
                )
                .map_err(text)?;

                tx.execute("UPDATE photos SET changed = NULL WHERE id = ?1", params![local]).map_err(text)?;
            }
            if let Some(time) = &photo.time {
                tx.execute(
                    "INSERT INTO times (photo_id, seconds, zone) VALUES (?1, ?2, ?3)",
                    params![local, time.seconds, time.zone],
                )
                .map_err(text)?;

                tx.execute("UPDATE photos SET changed = NULL WHERE id = ?1", params![local]).map_err(text)?;
            }
            let info = photo.info.tidy();
            if !info.is_empty() && info.refused().is_none() {
                tx.execute(
                    "INSERT INTO photo_info (photo_id, title, copyright, location, keywords, changed) VALUES (?1, ?2, ?3, ?4, ?5, CAST(strftime('%s', 'now') AS INTEGER))",
                    params![local, info.title, info.copyright, info.location, info.keywords.join("\n")],
                )
                .map_err(text)?;
            }
            crate::thumbs::stand_in(open.absolute(&photo.path), home_thumb(&open.root, &photo.id));
            added += 1;
        }
        tx.commit().map_err(text)?;
        Ok(added)
    }

    pub fn at_home(&self, library_id: i64) -> Result<HashMap<i64, (String, u64)>, String> {
        let open = self.library(library_id)?;
        let mut stmt = open.conn.prepare("SELECT photo_id, id, size FROM at_home").map_err(text)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    global_id(library_id, row.get(0)?),
                    (row.get::<_, String>(1)?, row.get::<_, i64>(2)?.max(0) as u64),
                ))
            })
            .map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn arrived(&self, photo_id: i64, mtime: i64, stamp: &crate::exif::Stamp) -> Result<(), String> {
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        let path = open
            .conn
            .query_row("SELECT path FROM photos WHERE id = ?1", params![local], |row| row.get::<_, String>(0))
            .map_err(text)?;
        let tx = open.conn.unchecked_transaction().map_err(text)?;
        tx.execute(
            &format!("UPDATE photos SET mtime = ?1, camera_time = ?2, camera = ?4, taken = COALESCE({}, ?2 + {}) WHERE id = ?3", clocks::SET, clocks::OFFSET),
            params![mtime, stamp.taken, local, stamp.camera],
        )
        .map_err(text)?;
        found_here(&open, &tx, &[path].into_iter().collect())?;
        tx.commit().map_err(text)
    }
}

impl Catalog {

    pub fn stand_in_replaced(&self, stand_in: i64, original: i64) -> Result<PathBuf, String> {
        let ((library, keep), (other, from)) = (split_id(stand_in), split_id(original));
        if library != other || keep == from {
            return Err("A stand-in and its original are in one library.".into());
        }
        let open = self.library(library)?;
        open.connected()?;
        let tx = open.conn.unchecked_transaction().map_err(text)?;
        let old: String =
            tx.query_row("SELECT path FROM photos WHERE id = ?1", params![keep], |row| row.get(0)).map_err(text)?;
        let moved: (String, i64, Option<i64>, Option<f64>, Option<String>, Option<i64>) = tx
            .query_row(
                "SELECT path, mtime, taken, aspect, camera, camera_time FROM photos WHERE id = ?1",
                params![from],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
            )
            .map_err(text)?;
        tx.execute("DELETE FROM photos WHERE id = ?1", params![from]).map_err(text)?;
        tx.execute(
            "UPDATE photos SET path = ?1, mtime = ?2, taken = ?3, aspect = ?4, camera = ?5, camera_time = ?6 WHERE id = ?7",
            params![moved.0, moved.1, moved.2, moved.3, moved.4, moved.5, keep],
        )
        .map_err(text)?;
        tx.commit().map_err(text)?;
        let root = self.libraries()?.into_iter().find(|have| have.id == library).map(|have| have.path);
        Ok(match root {
            Some(root) if Path::new(&old).is_relative() => root.join(old),
            _ => PathBuf::from(old),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Filter;

    fn at_home(path: &str, id: &str) -> AtHome {
        AtHome {
            path: path.into(),
            id: id.into(),
            size: 3,
            mtime: 1_700_000_000,
            taken: Some(1_600_000_000),
            rating: 4,
            flag: Flag::Picked,
            caption: " From the ferry. ".into(),
            label: crate::catalog::Label::Blue,
            info: crate::catalog::Info { keywords: vec!["Boats".into()], ..crate::catalog::Info::default() },
            time: None,
        }
    }

    #[test]
    fn a_photograph_at_home_is_a_row_the_scan_keeps_until_its_file_is_here() {
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let root = std::env::temp_dir().join(format!("numa-test-at-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("here.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();

        assert_eq!(
            catalog.add_at_home(library.id, &[at_home("2026/away.RAF", "7"), at_home("here.RAF", "8")]).unwrap(),
            1,
            "a row already here stays"
        );
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(photos.len(), 2);
        let away = photos.iter().find(|photo| photo.path.ends_with("away.RAF")).unwrap().clone();
        assert_eq!((away.rating, away.flag, away.taken), (4, Flag::Picked, Some(1_600_000_000)));
        assert_eq!(
            catalog.caption(away.id).unwrap().as_deref(),
            Some("From the ferry."),
            "its caption comes with its row"
        );
        assert_eq!(catalog.label(away.id).unwrap(), crate::catalog::Label::Blue, "and its label and keywords");
        assert_eq!(catalog.info(away.id).unwrap().keywords, ["Boats"]);
        assert!(
            !catalog.changed_times(library.id).unwrap().contains_key(&away.id),
            "as Home has them, not changed here"
        );
        assert_eq!(catalog.at_home(library.id).unwrap(), HashMap::from([(away.id, ("7".to_string(), 3))]));
        catalog.set_rating(away.id, 2).unwrap();

        let thumb = home_thumb(&root, "7");
        std::fs::create_dir_all(thumb.parent().unwrap()).unwrap();
        image::RgbImage::new(4, 3).save_with_format(&thumb, image::ImageFormat::Jpeg).unwrap();
        assert_eq!(crate::thumbs::cached(&away.path, away.mtime, 640, None), Some(thumb.clone()));

        assert_eq!(catalog.sync_library(&library).unwrap(), 0);
        assert!(!catalog.known_files(&library).unwrap().contains_key(&away.path));
        assert_eq!(catalog.photos(library.id, &Filter::default()).unwrap().len(), 2);

        std::fs::create_dir_all(away.path.parent().unwrap()).unwrap();
        std::fs::write(&away.path, b"raw").unwrap();
        catalog.sync_library(&library).unwrap();
        assert!(catalog.at_home(library.id).unwrap().is_empty());
        assert!(!thumb.exists(), "Home's thumbnail is let go");
        assert_eq!(crate::thumbs::cached(&away.path, away.mtime, 640, None), None);
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(photos.iter().find(|photo| photo.id == away.id).map(|photo| photo.rating), Some(2));
        assert_eq!(catalog.caption(away.id).unwrap().as_deref(), Some("From the ferry."), "and its caption");

        catalog.add_at_home(library.id, &[at_home("b.RAF", "9")]).unwrap();
        image::RgbImage::new(640, 480).save_with_format(home_thumb(&root, "9"), image::ImageFormat::Jpeg).unwrap();
        let b = catalog
            .photos(library.id, &Filter::default())
            .unwrap()
            .into_iter()
            .find(|photo| photo.path.ends_with("b.RAF"))
            .unwrap();
        std::fs::write(&b.path, b"raw").unwrap();
        let mtime = std::fs::metadata(&b.path)
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        catalog.arrived(b.id, mtime, &crate::exif::stamp(&b.path)).unwrap();
        assert!(catalog.at_home(library.id).unwrap().is_empty());

        let kept =
            crate::thumbs::cached(&b.path, mtime, crate::thumbs::LIBRARY_EDGE, None).expect("Home's thumbnail kept");
        assert_eq!(image::image_dimensions(kept).unwrap(), (320, 240));
        let known = catalog.known_files(&library).unwrap();
        assert!(crate::catalog::scan(&root, &known).unchanged);
        drop(catalog);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_change_is_dated_and_the_other_edit_is_kept_aside() {
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let root = std::env::temp_dir().join(format!("numa-test-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let photo = catalog.photos(library.id, &Filter::default()).unwrap()[0].clone();
        assert!(catalog.changed_times(library.id).unwrap().is_empty(), "never changed");
        catalog.set_rating(photo.id, 3).unwrap();
        let at = catalog.changed_times(library.id).unwrap()[&photo.id];
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        assert!((now - at).abs() < 5, "{at} is now");

        let mut theirs = numa_core::document::Document::new(photo.path.to_string_lossy().into_owned());
        let mut basic = theirs.basic();
        basic.tone.exposure = 1.5;
        theirs.set_basic(basic);
        let mut ours = theirs.clone();
        let mut basic = ours.basic();
        basic.tone.exposure = -0.5;
        ours.set_basic(basic);
        catalog.save_own_edits(photo.id, &ours).unwrap();
        assert_eq!(
            catalog.keep_aside(photo.id, "From Numa Home, 24 Oct 10:12", &theirs).unwrap(),
            "From Numa Home, 24 Oct 10:12"
        );
        assert_eq!(
            catalog.keep_aside(photo.id, "From Numa Home, 24 Oct 10:12", &theirs).unwrap(),
            "From Numa Home, 24 Oct 10:12 2"
        );
        let json = |document: &numa_core::document::Document| serde_json::to_string(document).unwrap();
        assert_eq!(json(&catalog.load_snapshot(photo.id, "From Numa Home, 24 Oct 10:12").unwrap()), json(&theirs));
        let (states, position) = catalog.load_history(photo.id).unwrap().unwrap();
        assert_eq!((states[position - 1].basic().tone.exposure, states[position].basic().tone.exposure), (1.5, -0.5));
        assert_eq!(catalog.own_edits(photo.id).unwrap().as_ref().map(json), Some(json(&ours)), "the edit it has stays");

        catalog.back_home(photo.id, "77", 1).unwrap();
        assert_eq!(catalog.at_home(library.id).unwrap(), HashMap::from([(photo.id, ("77".to_string(), 1))]));
        assert_eq!(catalog.photos(library.id, &Filter::default()).unwrap()[0].rating, 3);
        drop(catalog);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
