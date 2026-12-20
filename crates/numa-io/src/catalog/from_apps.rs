use std::collections::HashMap;
use std::path::PathBuf;

use rusqlite::params;

use super::{global_id, sidecars::Report, split_id, text, Catalog, Flag, Info};
use crate::catalogues::Read;
use crate::sidecar::Sidecar;

#[derive(Debug, Default)]
pub struct Took {

    pub marks: Report,

    pub flags: usize,

    pub albums: usize,
}

impl Catalog {

    pub fn take_catalogue(&self, libraries: &[i64], read: &Read) -> Result<Took, String> {
        let mut ids: HashMap<PathBuf, i64> = HashMap::new();
        for &library in libraries {
            let open = self.library(library)?;
            let mut statement = open.conn.prepare("SELECT id, path FROM photos").map_err(text)?;
            for row in
                statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))).map_err(text)?
            {
                let (local, path) = row.map_err(text)?;
                ids.insert(open.absolute(&path), global_id(library, local));
            }
        }
        let mut took = Took::default();
        let mut marks = Vec::new();
        let mut flags: HashMap<i64, Vec<(i64, Flag)>> = HashMap::new();
        for photo in &read.photos {
            let Some(&id) = ids.get(&photo.path) else { continue };
            if photo.flag != Flag::None {
                flags.entry(super::library_of(id)).or_default().push((split_id(id).1, photo.flag));
            }
            let sidecar = Sidecar {
                rating: photo.rating,
                label: photo.label,
                info: Info { keywords: photo.keywords.clone(), ..Info::default() },
                ..Sidecar::default()
            };
            if !sidecar.is_empty() {
                marks.push((id, photo.path.clone(), sidecar));
            }
        }
        for (library, rows) in flags {
            let open = self.library(library)?;
            open.connected()?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for (local, flag) in rows {
                took.flags += tx
                    .execute("UPDATE photos SET flag = ?1 WHERE id = ?2 AND flag = 0", params![flag.to_i64(), local])
                    .map_err(text)?;
            }
            tx.commit().map_err(text)?;
        }
        took.marks = self.take_sidecars(&marks)?;
        let albums = self.albums()?;
        for (name, paths) in &read.albums {
            let photos: Vec<i64> = paths.iter().filter_map(|path| ids.get(path).copied()).collect();
            if photos.is_empty() {
                continue;
            }

            let key = match albums.iter().find(|(_, had)| had == name) {
                Some((key, _)) => key.clone(),
                None => self.create_album(name).map_err(text)?,
            };
            self.set_in_album(&key, &photos, true)?;
            took.albums += 1;
        }
        Ok(took)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Label;
    use crate::catalogues::{Kind, Marked};

    #[test]
    fn a_catalogue_marks_the_photographs_and_never_over_numa() {
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let dir = std::env::temp_dir().join(format!("numa-from-apps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("Japan");
        std::fs::create_dir_all(&root).unwrap();
        for raw in ["A.RAF", "B.RAF", "C.RAF"] {
            std::fs::write(root.join(raw), b"").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        let known = catalog.known_files(&library).unwrap();
        catalog.apply_scan(&library, &crate::catalog::scan(&root, &known)).unwrap();
        let photos = catalog.photos(library.id, &crate::catalog::Filter::default()).unwrap();
        let id = |name: &str| photos.iter().find(|photo| photo.path.ends_with(name)).unwrap().id;

        catalog.set_rating(id("B.RAF"), 2).unwrap();
        catalog.set_flag(id("B.RAF"), Flag::Picked).unwrap();

        let marked = |name: &str, rating, flag, label, keywords: &[&str]| Marked {
            path: root.join(name),
            rating,
            flag,
            label,
            keywords: keywords.iter().map(|keyword| keyword.to_string()).collect(),
        };
        let read = Read {
            kind: Kind::Lightroom,
            roots: vec![root.clone()],
            folders: vec![(root.clone(), 3)],
            photos: vec![
                marked("A.RAF", Some(5), Flag::Picked, Label::Red, &["Places|Japan"]),
                marked("B.RAF", Some(4), Flag::Rejected, Label::None, &[]),
                marked("Elsewhere.RAF", Some(1), Flag::None, Label::None, &[]),
            ],
            albums: vec![("Best".into(), vec![root.join("A.RAF"), root.join("C.RAF")])],
        };
        let took = catalog.take_catalogue(&[library.id], &read).unwrap();
        assert_eq!((took.marks.stars, took.flags, took.marks.labels, took.marks.info, took.albums), (1, 1, 1, 1, 1));
        let photos = catalog.photos(library.id, &crate::catalog::Filter::default()).unwrap();
        let get = |name: &str| photos.iter().find(|photo| photo.path.ends_with(name)).unwrap();
        assert_eq!((get("A.RAF").rating, get("A.RAF").flag), (5, Flag::Picked));
        assert_eq!((get("B.RAF").rating, get("B.RAF").flag), (2, Flag::Picked), "Numa's own marks stay");
        let albums = catalog.albums().unwrap();
        assert_eq!(albums.iter().filter(|(_, name)| name == "Best").count(), 1);

        let again = catalog.take_catalogue(&[library.id], &read).unwrap();
        assert_eq!((again.marks.photos, again.flags), (0, 0), "twice changes nothing");
        assert_eq!(
            catalog.albums().unwrap().iter().filter(|(_, name)| name == "Best").count(),
            1,
            "one album, not two"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
