use super::*;

impl Catalog {

    pub fn take_place(&self, jpeg_id: i64, raw_id: i64, edit: Option<&Document>) -> Result<(), String> {
        let (from, jpeg) = self.photo(jpeg_id)?;
        let (to, raw) = self.photo(raw_id)?;
        from.connected()?;
        to.connected()?;
        let (rating, flag): (i64, i64) = from
            .conn
            .query_row("SELECT rating, flag FROM photos WHERE id = ?1", [jpeg], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(text)?;
        let albums: Vec<String> = from
            .conn
            .prepare("SELECT album FROM album_photos WHERE photo_id = ?1")
            .and_then(|mut statement| statement.query_map([jpeg], |row| row.get(0))?.collect())
            .map_err(text)?;

        let album_of = |key: &String| self.chapter(key).ok().flatten().map(|chapter| chapter.album);
        let raws: Vec<String> = super::chapters::rows_of(&to.conn, raw)?.iter().filter_map(album_of).collect();
        let chapters: Vec<String> = super::chapters::rows_of(&from.conn, jpeg)?
            .into_iter()
            .filter(|key| album_of(key).is_some_and(|album| !raws.contains(&album)))
            .collect();
        let names: Vec<(String, Vec<u8>, String)> = from
            .conn
            .prepare("SELECT p.name, n.embedding, n.model FROM named_faces n JOIN people p ON p.id = n.person_id WHERE n.photo_id = ?1")
            .and_then(|mut statement| statement.query_map([jpeg], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect())
            .map_err(text)?;
        let position: Option<(f64, f64)> = from
            .conn
            .query_row("SELECT latitude, longitude FROM positions WHERE photo_id = ?1", [jpeg], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()
            .map_err(text)?;
        let caption: Option<(String, i64)> = from
            .conn
            .query_row("SELECT text, changed FROM captions WHERE photo_id = ?1", [jpeg], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()
            .map_err(text)?;

        let label: Option<i64> = from
            .conn
            .query_row("SELECT label FROM labels WHERE photo_id = ?1", [jpeg], |row| row.get(0))
            .optional()
            .map_err(text)?;
        let info: Option<(String, String, String, String, i64)> = from
            .conn
            .query_row(
                "SELECT title, copyright, location, keywords, changed FROM photo_info WHERE photo_id = ?1",
                [jpeg],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .optional()
            .map_err(text)?;

        let tx = to.conn.unchecked_transaction().map_err(text)?;
        tx.execute("UPDATE photos SET rating = ?1 WHERE id = ?2 AND rating = 0", params![rating, raw]).map_err(text)?;
        tx.execute("UPDATE photos SET flag = ?1 WHERE id = ?2 AND flag = 0", params![flag, raw]).map_err(text)?;
        if let Some(edit) = edit.filter(|edit| !edit.is_untouched()) {
            let json = serde_json::to_string(edit).map_err(text)?;
            tx.execute("UPDATE photos SET edits = ?1 WHERE id = ?2 AND edits IS NULL", params![json, raw])
                .map_err(text)?;
        }
        for album in &albums {
            tx.execute("INSERT OR IGNORE INTO album_photos (album, photo_id) VALUES (?1, ?2)", params![album, raw])
                .map_err(text)?;
        }
        super::chapters::give_rows(&tx, &chapters, raw)?;
        for (name, embedding, model) in &names {
            tx.execute("INSERT OR IGNORE INTO people (name) VALUES (?1)", params![name]).map_err(text)?;
            let person: i64 =
                tx.query_row("SELECT id FROM people WHERE name = ?1", params![name], |row| row.get(0)).map_err(text)?;
            tx.execute(
                "INSERT INTO named_faces (photo_id, person_id, embedding, model) VALUES (?1, ?2, ?3, ?4)",
                params![raw, person, embedding, model],
            )
            .map_err(text)?;
        }
        if let Some((latitude, longitude)) = position {
            tx.execute("INSERT OR IGNORE INTO positions VALUES (?1, ?2, ?3)", params![raw, latitude, longitude])
                .map_err(text)?;
        }

        let moved = match &caption {
            Some((caption, changed)) => {
                tx.execute("INSERT OR IGNORE INTO captions VALUES (?1, ?2, ?3)", params![raw, caption, changed])
                    .map_err(text)?
                    > 0
            }
            None => false,
        };
        let labelled = match label {
            Some(label) => {
                tx.execute("INSERT OR IGNORE INTO labels (photo_id, label) VALUES (?1, ?2)", params![raw, label])
                    .map_err(text)?
                    > 0
            }
            None => false,
        };
        let filed = match &info {
            Some((title, copyright, location, keywords, changed)) => {
                let sql = "INSERT OR IGNORE INTO photo_info (photo_id, title, copyright, location, keywords, changed) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
                tx.execute(sql, params![raw, title, copyright, location, keywords, changed]).map_err(text)? > 0
            }
            None => false,
        };
        tx.commit().map_err(text)?;

        let tx = from.conn.unchecked_transaction().map_err(text)?;
        tx.execute("UPDATE photos SET rating = 0, flag = 0 WHERE id = ?1", [jpeg]).map_err(text)?;
        tx.execute("DELETE FROM album_photos WHERE photo_id = ?1", [jpeg]).map_err(text)?;
        tx.execute("DELETE FROM chapter_photos WHERE photo_id = ?1", [jpeg]).map_err(text)?;
        if moved {
            tx.execute("DELETE FROM captions WHERE photo_id = ?1", [jpeg]).map_err(text)?;
        }
        if labelled {
            tx.execute("DELETE FROM labels WHERE photo_id = ?1", [jpeg]).map_err(text)?;
        }
        if filed {
            tx.execute("DELETE FROM photo_info WHERE photo_id = ?1", [jpeg]).map_err(text)?;
        }
        tx.commit().map_err(text)
    }

    pub fn positions(&self, photo_ids: &[i64]) -> Result<HashMap<i64, (f64, f64)>, String> {
        let mut found = HashMap::new();
        for &id in photo_ids {
            let (open, local) = self.photo(id)?;
            let position = open
                .conn
                .prepare_cached("SELECT latitude, longitude FROM positions WHERE photo_id = ?1")
                .and_then(|mut statement| statement.query_row([local], |row| Ok((row.get(0)?, row.get(1)?))).optional())
                .map_err(text)?;
            if let Some(position) = position {
                found.insert(id, position);
            }
        }
        Ok(found)
    }

    pub fn set_positions(&self, placed: &[(i64, f64, f64)]) -> Result<(), String> {
        let rows: Vec<(i64, (f64, f64))> =
            placed.iter().map(|&(id, latitude, longitude)| (id, (latitude, longitude))).collect();
        self.each_library(&rows, |tx, local, (latitude, longitude)| {
            tx.execute("INSERT OR REPLACE INTO positions VALUES (?1, ?2, ?3)", params![local, latitude, longitude])
                .map(|_| ())
        })
    }

    pub fn clear_positions(&self, photo_ids: &[i64]) -> Result<(), String> {
        let rows: Vec<(i64, ())> = photo_ids.iter().map(|&id| (id, ())).collect();
        self.each_library(&rows, |tx, local, ()| {
            tx.execute("DELETE FROM positions WHERE photo_id = ?1", [local]).map(|_| ())
        })
    }

    pub fn where_taken(&self, photos: &[Photo]) -> Result<(HashMap<i64, (f64, f64)>, Vec<Photo>), String> {
        type Row = (Option<f64>, Option<f64>, Option<i64>, Option<f64>, Option<f64>);
        let (mut found, mut unread) = (HashMap::new(), Vec::new());
        for photo in photos {
            let Ok((open, local)) = self.photo(photo.id) else { continue };
            if open.offline {
                continue;
            }
            let row: Option<Row> = open
                .conn
                .prepare_cached(
                    "SELECT g.latitude, g.longitude, f.mtime, f.latitude, f.longitude FROM photos p \
                     LEFT JOIN positions g ON g.photo_id = p.id LEFT JOIN file_positions f ON f.photo_id = p.id WHERE p.id = ?1",
                )
                .and_then(|mut statement| statement.query_row([local], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))).optional())
                .map_err(text)?;
            match row {
                None => {}
                Some((Some(latitude), Some(longitude), ..)) => drop(found.insert(photo.id, (latitude, longitude))),
                Some((_, _, Some(mtime), latitude, longitude)) if mtime == photo.mtime => {
                    if let (Some(latitude), Some(longitude)) = (latitude, longitude) {
                        found.insert(photo.id, (latitude, longitude));
                    }
                }
                Some(_) => unread.push(photo.clone()),
            }
        }
        Ok((found, unread))
    }

    pub fn keep_where(&self, read: &[(i64, i64, Option<(f64, f64)>)]) -> Result<(), String> {
        let rows: Vec<(i64, (i64, Option<(f64, f64)>))> =
            read.iter().map(|&(id, mtime, at)| (id, (mtime, at))).collect();
        self.each_library(&rows, |tx, local, (mtime, at)| {

            tx.prepare_cached("INSERT OR REPLACE INTO file_positions SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM photos WHERE id = ?1)")?
                .execute(params![local, mtime, at.map(|at| at.0), at.map(|at| at.1)])
                .map(|_| ())
        })
    }

    fn each_library<T: Copy>(
        &self,
        rows: &[(i64, T)],
        write: impl Fn(&rusqlite::Transaction, i64, T) -> rusqlite::Result<()>,
    ) -> Result<(), String> {
        let mut by_library: HashMap<i64, Vec<(i64, T)>> = HashMap::new();
        for &(id, value) in rows {
            let (library, local) = split_id(id);
            by_library.entry(library).or_default().push((local, value));
        }
        for (library, rows) in by_library {
            let open = self.library(library)?;
            open.connected()?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for (local, value) in rows {
                write(&tx, local, value).map_err(text)?;
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }
}

const GPS_READ: &str = "2";

pub(super) fn read_gps_again(conn: &rusqlite::Connection) {
    let done =
        conn.query_row("SELECT value FROM settings WHERE key = 'gps-read'", [], |row| row.get::<_, String>(0)).ok();
    if done.as_deref() == Some(GPS_READ) {
        return;
    }
    let again = conn.execute_batch(&format!(
        "BEGIN; DELETE FROM file_positions WHERE latitude IS NULL; \
         INSERT INTO settings (key, value) VALUES ('gps-read', '{GPS_READ}') ON CONFLICT(key) DO UPDATE SET value = excluded.value; COMMIT;"
    ));
    if let Err(err) = again {
        let _ = conn.execute_batch("ROLLBACK");
        log::warn!("places: {err}");
    }
}

pub fn read_where(photos: &[Photo]) -> Vec<(i64, i64, Option<(f64, f64)>)> {
    photos.iter().map(|photo| (photo.id, photo.mtime, crate::exif::position(&photo.path))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog_with(names: &[&str]) -> (Catalog, Library, PathBuf) {
        let dir = std::env::temp_dir().join(format!("numa-after-camera-{}-{}", std::process::id(), names.len()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        for name in names {
            std::fs::write(dir.join("lib").join(name), b"not really a photograph").unwrap();
        }
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let library = catalog.add_library(&dir.join("lib")).unwrap();
        catalog.sync_library(&library).unwrap();
        (catalog, library, dir)
    }

    #[test]
    fn files_read_as_having_no_gps_are_read_again_once_by_a_better_reading() {
        let (catalog, library, dir) = catalog_with(&[
            "P0000001.ORF",
            "P0000002.ORF",
            "P0000003.ORF",
            "P0000004.ORF",
            "P0000005.ORF",
            "P0000006.ORF",
            "P0000007.ORF",
        ]);
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let read: Vec<(i64, i64, Option<(f64, f64)>)> = photos
            .iter()
            .enumerate()
            .map(|(n, photo)| (photo.id, photo.mtime, (n == 0).then_some((41.15, -8.61))))
            .collect();
        catalog.keep_where(&read).unwrap();
        assert!(catalog.where_taken(&photos).unwrap().1.is_empty(), "all read");

        catalog.set_library_setting(library.id, "gps-read", None).unwrap();
        drop(catalog);
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let (known, unread) = catalog.where_taken(&photos).unwrap();
        assert_eq!(known.len(), 1, "the place found is kept");
        assert_eq!(unread.len(), 6, "those read as having no GPS are read again");
        catalog.keep_where(&catalog_read(&unread)).unwrap();
        drop(catalog);
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        assert!(catalog.where_taken(&photos).unwrap().1.is_empty(), "and only once");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn catalog_read(photos: &[Photo]) -> Vec<(i64, i64, Option<(f64, f64)>)> {
        photos.iter().map(|photo| (photo.id, photo.mtime, None)).collect()
    }

    fn id_of(catalog: &Catalog, library: &Library, name: &str) -> i64 {
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        photos.iter().find(|photo| photo.path.ends_with(name)).map(|photo| photo.id).expect(name)
    }

    #[test]
    fn a_raw_takes_the_place_of_its_jpeg() {
        let (catalog, library, dir) = catalog_with(&["DSCF0001.JPG", "DSCF0001.RAF"]);
        let (jpeg, raw) = (id_of(&catalog, &library, "DSCF0001.JPG"), id_of(&catalog, &library, "DSCF0001.RAF"));
        catalog.set_rating(jpeg, 4).unwrap();
        catalog.set_flag(jpeg, Flag::Picked).unwrap();
        let album = catalog.create_album("Tonight").unwrap();
        catalog.set_in_album(&album, &[jpeg], true).unwrap();
        catalog.set_positions(&[(jpeg, 35.0, 135.0)]).unwrap();
        catalog.set_caption(jpeg, "Written on the train.").unwrap();
        catalog.set_label(jpeg, crate::catalog::Label::Green).unwrap();
        catalog
            .set_info(jpeg, &crate::catalog::Info { keywords: vec!["Trains".into()], ..Default::default() })
            .unwrap();
        let chapter = catalog.add_chapter(&album, "Evening", None, None).unwrap();
        catalog.put_in_chapter(&album, Some(&chapter.key), &[jpeg]).unwrap();
        let mut tone = Document::new("DSCF0001.JPG".into());
        tone.set_crop([0.1, 0.1, 0.5, 0.5], 0.0);
        catalog.save_edits(jpeg, &tone).unwrap();
        let mut edit = Document::new("DSCF0001.RAF".into());
        edit.set_crop([0.1, 0.1, 0.5, 0.5], 0.0);

        catalog.take_place(jpeg, raw, Some(&edit)).unwrap();

        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(photos.len(), 2, "the JPEG stays in view");
        let of = |name: &str| photos.iter().find(|photo| photo.path.ends_with(name)).unwrap();
        assert_eq!(
            (of("DSCF0001.RAF").rating, of("DSCF0001.RAF").flag, of("DSCF0001.RAF").edited),
            (4, Flag::Picked, true)
        );
        assert_eq!(
            (of("DSCF0001.JPG").rating, of("DSCF0001.JPG").flag, of("DSCF0001.JPG").edited),
            (0, Flag::None, true)
        );
        assert_eq!(catalog.load_edits(raw).unwrap().and_then(|edit| edit.crop()), edit.crop());
        assert_eq!(catalog.positions(&[raw, jpeg]).unwrap().len(), 2);
        assert_eq!(
            catalog.captions_of(&[raw, jpeg]).unwrap(),
            HashMap::from([(raw, "Written on the train.".to_string())]),
            "the caption is the raw's now"
        );
        assert_eq!(
            catalog.labels_of(&[raw, jpeg]).unwrap(),
            HashMap::from([(raw, crate::catalog::Label::Green)]),
            "LIB-066: and the label"
        );
        assert_eq!(catalog.info(raw).unwrap().keywords, ["Trains"], "LIB-067: and the keywords");
        assert!(catalog.info(jpeg).unwrap().is_empty());
        assert_eq!(
            catalog.chapter_of(&album).unwrap(),
            HashMap::from([(raw, chapter.key.clone())]),
            "LIB-064: the chapter is the raw's now"
        );
        assert!(catalog.chapters_of(jpeg).unwrap().is_empty());
        let in_album = catalog.photos(library.id, &Filter { album: Some(album), ..Filter::default() }).unwrap();
        assert_eq!(in_album.iter().map(|photo| photo.id).collect::<Vec<_>>(), vec![raw]);
        let raws = catalog.photos(library.id, &Filter { file_type: FileType::Raw, ..Filter::default() }).unwrap();
        assert_eq!(raws.len(), 1, "RAW Only shows the pair as one");
        catalog.sync_library(&library).unwrap();
        assert_eq!(catalog.photos(library.id, &Filter::default()).unwrap().len(), 2);

        catalog.clear_positions(&[raw]).unwrap();
        assert!(!catalog.positions(&[raw]).unwrap().contains_key(&raw));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn where_it_was_taken_is_kept() {
        let (catalog, library, dir) = catalog_with(&["A.JPG", "B.JPG", "C.JPG", "D.JPG"]);
        let (a, b) = (id_of(&catalog, &library, "A.JPG"), id_of(&catalog, &library, "B.JPG"));
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let (found, unread) = catalog.where_taken(&photos).unwrap();
        assert_eq!((found.len(), unread.len()), (0, 4), "nothing read yet");

        let mut read = read_where(&unread);
        read.iter_mut().filter(|(id, ..)| *id == a).for_each(|(_, _, at)| *at = Some((35.0, 135.0)));
        catalog.keep_where(&read).unwrap();

        drop(catalog);
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let (found, unread) = catalog.where_taken(&photos).unwrap();
        assert_eq!((found, unread.len()), (HashMap::from([(a, (35.0, 135.0))]), 0), "kept, GPS and none alike");

        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(dir.join("lib/B.JPG")).unwrap().set_modified(later).unwrap();
        catalog.sync_library(&library).unwrap();
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        let (_, unread) = catalog.where_taken(&photos).unwrap();
        assert_eq!(unread.iter().map(|photo| photo.id).collect::<Vec<_>>(), [b], "a changed file is read again");

        catalog.set_positions(&[(a, 50.85, 5.69)]).unwrap();
        assert_eq!(catalog.where_taken(&photos).unwrap().0[&a], (50.85, 5.69), "a place given wins");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_raws_own_marks_win() {
        let (catalog, library, dir) = catalog_with(&["A.JPG", "A.RAF", "B.TXT"]);
        let (jpeg, raw) = (id_of(&catalog, &library, "A.JPG"), id_of(&catalog, &library, "A.RAF"));
        catalog.set_rating(jpeg, 2).unwrap();
        catalog.set_rating(raw, 5).unwrap();
        catalog.set_caption(jpeg, "The phone's words.").unwrap();
        catalog.set_caption(raw, "The card's words.").unwrap();
        catalog.take_place(jpeg, raw, None).unwrap();
        assert_eq!(catalog.captions_of(&[raw, jpeg]).unwrap().len(), 2, "each keeps its own words");
        assert_eq!(catalog.caption(raw).unwrap().as_deref(), Some("The card's words."));
        let photos = catalog.photos(library.id, &Filter { file_type: FileType::Raw, ..Filter::default() }).unwrap();
        assert_eq!((photos.len(), photos[0].rating, photos[0].edited), (1, 5, false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
