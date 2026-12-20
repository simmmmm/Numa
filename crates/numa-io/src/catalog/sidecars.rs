use std::collections::HashMap;
use std::path::PathBuf;

use rusqlite::{params, OptionalExtension, Transaction};

use super::{text, Catalog, OpenLibrary};
use crate::sidecar::{self, Sidecar};

pub const SNAPSHOT: &str = "From Lightroom";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {

    pub edits: usize,

    pub aside: usize,

    pub stars: usize,

    pub labels: usize,

    pub info: usize,

    pub ignored: Vec<(&'static str, usize)>,

    pub photos: usize,
}

impl Report {
    pub fn any(&self) -> bool {
        self.edits + self.aside + self.stars + self.labels + self.info > 0
    }

    pub fn add(&mut self, other: Report) {
        self.edits += other.edits;
        self.aside += other.aside;
        self.stars += other.stars;
        self.labels += other.labels;
        self.info += other.info;
        self.photos += other.photos;
        for (what, n) in other.ignored {
            self.count(what, n);
        }
    }

    fn note(&mut self, sidecar: &Sidecar) {
        for what in &sidecar.ignored {
            self.count(what, 1);
        }
    }

    fn count(&mut self, what: &'static str, n: usize) {
        match self.ignored.iter_mut().find(|(have, _)| *have == what) {
            Some((_, had)) => *had += n,
            None => self.ignored.push((what, n)),
        }
        self.ignored.sort_by_key(|item| std::cmp::Reverse(item.1));
    }
}

pub(super) fn read_new(files: &[(PathBuf, i64, crate::exif::Stamp)], known: &super::Known) -> Vec<(PathBuf, Sidecar)> {
    files
        .iter()
        .filter(|(path, _, _)| !known.contains_key(path))
        .filter_map(|(path, _, _)| Some((path.clone(), sidecar::read(path)?)))
        .collect()
}

fn stored(sidecar: &Sidecar, path: &std::path::Path) -> Option<String> {
    let mut edit = sidecar.edit.clone()?;
    edit.source.path = path.to_string_lossy().into_owned();
    serde_json::to_string(&edit).ok()
}

pub(super) fn apply_new(
    tx: &Transaction,
    open: &OpenLibrary,
    added: &[(i64, String, i64)],
    sidecars: &[(PathBuf, Sidecar)],
) -> Result<Report, String> {
    let mut report = Report::default();
    if sidecars.is_empty() {
        return Ok(report);
    }
    let by_path: HashMap<String, (&PathBuf, &Sidecar)> =
        sidecars.iter().map(|(path, sidecar)| (open.relative(path), (path, sidecar))).collect();
    for (id, relative, _) in added {
        let Some((path, sidecar)) = by_path.get(relative) else { continue };
        let mut took = false;
        if let Some(json) = stored(sidecar, path) {
            let n = tx
                .execute("UPDATE photos SET edits = ?1 WHERE id = ?2 AND edits IS NULL", params![json, id])
                .map_err(text)?;
            report.edits += n;
            took |= n > 0;
        }
        if let Some(stars) = sidecar.rating {
            let n = tx
                .execute("UPDATE photos SET rating = ?1 WHERE id = ?2 AND rating = 0", params![stars, id])
                .map_err(text)?;
            report.stars += n;
            took |= n > 0;
        }
        if took {
            report.note(sidecar);
        }
        if take_marks(tx, *id, sidecar, &mut report)? || took {
            report.photos += 1;
        }
    }
    Ok(report)
}

fn take_marks(tx: &Transaction, local: i64, sidecar: &Sidecar, report: &mut Report) -> Result<bool, String> {
    let before = (report.labels, report.info);
    took_marks(tx, local, sidecar, report)?;
    Ok((report.labels, report.info) != before)
}

fn took_marks(tx: &Transaction, local: i64, sidecar: &Sidecar, report: &mut Report) -> Result<(), String> {
    if sidecar.label != super::Label::None {
        report.labels += tx
            .execute(
                "INSERT OR IGNORE INTO labels (photo_id, label) SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM photos WHERE id = ?1)",
                params![local, sidecar.label.to_i64()],
            )
            .map_err(text)?;
    }
    if sidecar.info.is_empty() {
        return Ok(());
    }
    let had = tx
        .query_row(
            "SELECT title, copyright, location, keywords FROM photo_info WHERE photo_id = ?1",
            [local],
            super::info::read,
        )
        .optional()
        .map_err(text)?
        .unwrap_or_default();
    let info = had.filled_from(&sidecar.info);
    if info == had.tidy() {
        return Ok(());
    }
    if let Some(refused) = info.refused() {
        log::warn!("a sidecar's info for photo {local}: {refused}");
        return Ok(());
    }
    let changed = super::now();
    report.info += tx
        .execute(
            "INSERT OR REPLACE INTO photo_info (photo_id, title, copyright, location, keywords, changed) \
             SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE EXISTS (SELECT 1 FROM photos WHERE id = ?1)",
            params![local, info.title, info.copyright, info.location, info.keywords.join("\n"), changed],
        )
        .map_err(text)?;
    Ok(())
}

impl Catalog {

    pub fn raw_paths(&self, photo_ids: &[i64]) -> Vec<(i64, PathBuf)> {
        photo_ids
            .iter()
            .filter_map(|&id| {
                let (open, local) = self.photo(id).ok()?;
                open.connected().ok()?;
                let path: String = open
                    .conn
                    .query_row("SELECT path FROM photos WHERE id = ?1", params![local], |row| row.get(0))
                    .ok()?;
                Some((id, open.absolute(&path)))
            })
            .collect()
    }

    pub fn take_sidecars(&self, read: &[(i64, PathBuf, Sidecar)]) -> Result<Report, String> {
        self.take(read, true)
    }

    pub fn sidecars_waiting(&self, read: &[(i64, PathBuf, Sidecar)]) -> Result<usize, String> {
        Ok(self.take(read, false)?.photos)
    }

    fn take(&self, read: &[(i64, PathBuf, Sidecar)], keep: bool) -> Result<Report, String> {
        let mut report = Report::default();
        let created = super::now();
        let mut libraries: Vec<i64> = read.iter().map(|(id, _, _)| super::library_of(*id)).collect();
        libraries.sort_unstable();
        libraries.dedup();
        for library in libraries {
            let open = self.library(library)?;
            open.connected()?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for (id, path, sidecar) in read.iter().filter(|(id, _, _)| super::library_of(*id) == library) {
                let local = super::split_id(*id).1;
                let Some((own, rating)) = tx
                    .query_row("SELECT edits, rating FROM photos WHERE id = ?1", params![local], |row| {
                        Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?))
                    })
                    .ok()
                else {
                    continue;
                };
                let mut took = false;
                if let Some(json) = stored(sidecar, path) {
                    match own {
                        None => {
                            tx.execute("UPDATE photos SET edits = ?1 WHERE id = ?2", params![json, local])
                                .map_err(text)?;
                            report.edits += 1;
                            took = true;
                        }
                        Some(own) if own == json => {}

                        Some(_) => {
                            let n = tx
                                .execute("INSERT OR IGNORE INTO snapshots (photo_id, name, created, edits) VALUES (?1, ?2, ?3, ?4)", params![local, SNAPSHOT, created, json])
                                .map_err(text)?;
                            report.aside += n;
                            took |= n > 0;
                        }
                    }
                }
                if let Some(stars) = sidecar.rating.filter(|_| rating == 0) {
                    tx.execute("UPDATE photos SET rating = ?1 WHERE id = ?2", params![stars, local]).map_err(text)?;
                    report.stars += 1;
                    took = true;
                }
                if took {
                    report.note(sidecar);
                }
                if take_marks(&tx, local, sidecar, &mut report)? || took {
                    report.photos += 1;
                }
            }

            if keep {
                tx.commit().map_err(text)?;
            }
        }
        Ok(report)
    }

    pub fn read_sidecars(&self, photo_ids: &[i64]) -> Result<Report, String> {
        let read: Vec<(i64, PathBuf, Sidecar)> = self
            .raw_paths(photo_ids)
            .into_iter()
            .filter_map(|(id, path)| Some((id, path.clone(), sidecar::read(&path)?)))
            .collect();
        self.take_sidecars(&read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use numa_core::document::{Basic, Document};

    const EDITED: &str = include_str!("../../tests/sidecars/edited.xmp");
    const UNTOUCHED: &str = include_str!("../../tests/sidecars/untouched.xmp");
    const MARKED: &str = include_str!("../../tests/sidecars/marked.xmp");

    #[test]
    fn a_sidecar_comes_in_with_its_raw_and_never_over_a_numa_edit() {
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let dir = std::env::temp_dir().join(format!("numa-sidecars-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("Holiday");
        std::fs::create_dir_all(&root).unwrap();
        for (raw, sidecar) in [("A.RAF", EDITED), ("B.RAF", UNTOUCHED)] {
            std::fs::write(root.join(raw), b"").unwrap();
            std::fs::write(root.join(raw).with_extension("xmp"), sidecar).unwrap();
        }
        std::fs::write(root.join("C.RAF"), b"").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let known = catalog.known_files(&library).unwrap();
        let changes = catalog.apply_scan(&library, &crate::catalog::scan(&root, &known)).unwrap();
        assert_eq!((changes.added, changes.sidecars.edits, changes.sidecars.stars), (3, 1, 2));
        assert_eq!((changes.sidecars.labels, changes.sidecars.info), (1, 1), "the label and keywords of A");
        assert!(
            changes.sidecars.ignored.iter().any(|(what, n)| *what == "masks" && *n == 1),
            "{:?}",
            changes.sidecars.ignored
        );

        let photos = catalog.photos(library.id, &crate::catalog::Filter::default()).unwrap();
        let id = |name: &str| photos.iter().find(|photo| photo.path.ends_with(name)).unwrap().id;
        let a = catalog.own_edits(id("A.RAF")).unwrap().expect("the sidecar's edit");
        assert_eq!(a.basic().tone.exposure, 0.65);
        assert!(catalog.own_edits(id("B.RAF")).unwrap().is_none(), "an untouched sidecar is no edit");
        assert_eq!(photos.iter().map(|photo| photo.rating).sum::<u8>(), 7);

        let all: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
        let read = |ids: &[i64]| {
            catalog
                .raw_paths(ids)
                .into_iter()
                .filter_map(|(id, path)| Some((id, path.clone(), sidecar::read(&path)?)))
                .collect::<Vec<_>>()
        };
        assert_eq!(catalog.sidecars_waiting(&read(&all)).unwrap(), 0, "all read on import");
        assert!(!catalog.read_sidecars(&all).unwrap().any(), "nothing new the second time");
        let mut mine = Document::new(String::new());
        mine.set_basic(Basic::with(|b| b.tone.exposure = -1.0));
        catalog.save_own_edits(id("A.RAF"), &mine).unwrap();
        assert_eq!(catalog.sidecars_waiting(&read(&all)).unwrap(), 1, "the counting changes nothing");
        assert_eq!(catalog.sidecars_waiting(&read(&all)).unwrap(), 1);
        let report = catalog.read_sidecars(&all).unwrap();
        assert_eq!(report.photos, 1);
        assert_eq!((report.edits, report.aside, report.stars), (0, 1, 0));
        assert_eq!(catalog.own_edits(id("A.RAF")).unwrap().unwrap().basic().tone.exposure, -1.0);
        assert_eq!(catalog.load_snapshot(id("A.RAF"), SNAPSHOT).unwrap().basic().tone.exposure, 0.65);
        assert!(!catalog.read_sidecars(&all).unwrap().any(), "and nothing the third");
        assert_eq!(std::fs::read_to_string(root.join("A.xmp")).unwrap(), EDITED, "the sidecar is only read");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_first_walk_leaves_the_sidecars_to_the_offer() {
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let dir = std::env::temp_dir().join(format!("numa-sidecar-offer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("Summer");
        std::fs::create_dir_all(&root).unwrap();
        for raw in ["F.RAF", "G.RAF"] {
            std::fs::write(root.join(raw), b"").unwrap();
        }
        std::fs::write(root.join("F.xmp"), EDITED).unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let known = catalog.known_files(&library).unwrap();
        let mut found = crate::catalog::scan(&root, &known);
        found.offer_sidecars_on_first_walk(&known);
        let changes = catalog.apply_scan(&library, &found).unwrap();
        assert_eq!((changes.added, changes.sidecars.any()), (2, false), "nothing read at the first walk");

        let photos = catalog.photos(library.id, &crate::catalog::Filter::default()).unwrap();
        let all: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
        let read = |ids: &[i64]| {
            catalog
                .raw_paths(ids)
                .into_iter()
                .filter_map(|(id, path)| Some((id, path.clone(), sidecar::read(&path)?)))
                .collect::<Vec<_>>()
        };
        assert_eq!(catalog.sidecars_waiting(&read(&all)).unwrap(), 1);
        assert_eq!(catalog.take_sidecars(&read(&all)).unwrap().photos, 1, "Read Them takes what was counted");
        assert_eq!(catalog.sidecars_waiting(&read(&all)).unwrap(), 0);

        std::fs::write(root.join("H.RAF"), b"").unwrap();
        std::fs::write(root.join("H.xmp"), MARKED).unwrap();
        let known = catalog.known_files(&library).unwrap();
        let mut found = crate::catalog::scan(&root, &known);
        found.offer_sidecars_on_first_walk(&known);
        assert_eq!(catalog.apply_scan(&library, &found).unwrap().sidecars.photos, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_marks_come_in_once_and_never_over_numa_s() {
        use crate::catalog::{Info, Label};
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let dir = std::env::temp_dir().join(format!("numa-sidecar-marks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("Harbour");
        std::fs::create_dir_all(&root).unwrap();
        for raw in ["D.RAF", "E.RAF"] {
            std::fs::write(root.join(raw), b"").unwrap();
        }
        std::fs::write(root.join("D.xmp"), MARKED).unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let known = catalog.known_files(&library).unwrap();
        let changes = catalog.apply_scan(&library, &crate::catalog::scan(&root, &known)).unwrap();
        assert_eq!(
            (changes.sidecars.edits, changes.sidecars.stars, changes.sidecars.labels, changes.sidecars.info),
            (0, 0, 1, 1)
        );
        let photos = catalog.photos(library.id, &crate::catalog::Filter::default()).unwrap();
        let id = |name: &str| photos.iter().find(|photo| photo.path.ends_with(name)).unwrap().id;
        let (d, e) = (id("D.RAF"), id("E.RAF"));
        assert_eq!(catalog.label(d).unwrap(), Label::Yellow);
        let read = catalog.info(d).unwrap();
        assert_eq!(read.keywords, ["Places|Coast|Harbour", "Boats|Ferry", "evening"]);
        assert_eq!(
            (read.title.as_str(), read.location.as_str()),
            ("Low tide & the ferry", "Old Harbour, Port Town, Coast Region, Exampleland")
        );

        catalog.set_label(d, Label::Blue).unwrap();
        catalog.set_info(d, &Info { title: "Mine".into(), ..read.with_keywords(&["Mine too".into()]) }).unwrap();
        let all = [d, e];
        assert!(!catalog.read_sidecars(&all).unwrap().any());
        assert_eq!(catalog.label(d).unwrap(), Label::Blue);
        let kept = catalog.info(d).unwrap();
        assert_eq!(kept.title, "Mine");
        assert_eq!(kept.keywords.last().map(String::as_str), Some("Mine too"));

        catalog.set_label(e, Label::Green).unwrap();
        catalog
            .set_info(e, &Info { copyright: "Mine".into(), keywords: vec!["Boats".into()], ..Info::default() })
            .unwrap();
        std::fs::write(root.join("E.xmp"), MARKED.replace("xmp:Label=\"Yellow\"", "xmp:Label=\"Purple\"")).unwrap();
        let report = catalog.read_sidecars(&all).unwrap();
        assert_eq!((report.labels, report.info), (0, 1));
        assert_eq!(catalog.label(e).unwrap(), Label::Green);
        let filled = catalog.info(e).unwrap();
        assert_eq!((filled.title.as_str(), filled.copyright.as_str()), ("Low tide & the ferry", "Mine"));
        assert_eq!(filled.keywords, ["Boats", "Places|Coast|Harbour", "Boats|Ferry", "evening"]);
        assert!(!catalog.read_sidecars(&all).unwrap().any(), "and nothing the second time");

        catalog.set_label(e, Label::None).unwrap();
        assert_eq!(catalog.read_sidecars(&[e]).unwrap().labels, 0);
        assert_eq!(catalog.label(e).unwrap(), Label::None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
