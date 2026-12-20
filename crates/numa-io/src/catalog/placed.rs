use std::collections::HashMap;

use rusqlite::params;

use super::chapters::by_library;
use super::{global_id, text, Catalog};
use crate::album_page::Times;

impl Catalog {

    fn per_photo(&self, table: &str, album: &str) -> Result<HashMap<i64, i64>, String> {
        let column = column_of(table);
        let mut found = HashMap::new();
        for library in self.libraries()? {
            let Ok(open) = self.library(library.id) else { continue };
            if open.offline {
                continue;
            }
            let mut statement = open
                .conn
                .prepare_cached(&format!("SELECT photo_id, {column} FROM {table} WHERE album = ?1"))
                .map_err(text)?;
            let rows =
                statement.query_map([album], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))).map_err(text)?;
            for row in rows {
                let (local, value) = row.map_err(text)?;
                found.insert(global_id(library.id, local), value);
            }
        }
        Ok(found)
    }

    fn set_per_photo(&self, table: &str, album: &str, rows: &[(i64, Option<i64>)]) -> Result<(), String> {
        let column = column_of(table);
        let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
        for (library, _) in by_library(&ids) {
            self.library(library)?.connected()?;
        }
        let value_of: HashMap<i64, Option<i64>> = rows.iter().copied().collect();
        for (library, locals) in by_library(&ids) {
            let open = self.library(library)?;
            let tx = open.conn.unchecked_transaction().map_err(text)?;
            for local in locals {
                match value_of[&global_id(library, local)] {
                    Some(value) => tx.execute(
                        &format!("INSERT OR REPLACE INTO {table} (album, photo_id, {column}) VALUES (?1, ?2, ?3)"),
                        params![album, local, value],
                    ),
                    None => tx.execute(
                        &format!("DELETE FROM {table} WHERE album = ?1 AND photo_id = ?2"),
                        params![album, local],
                    ),
                }
                .map_err(text)?;
            }
            tx.commit().map_err(text)?;
        }
        Ok(())
    }

    pub fn placed_of(&self, album: &str) -> Result<HashMap<i64, i64>, String> {
        self.per_photo("album_placed", album)
    }

    pub fn place_on_day(
        &self,
        album: &str,
        photo_ids: &[i64],
        day: Option<i64>,
    ) -> Result<Vec<(i64, Option<i64>)>, String> {
        let before = self.placed_of(album)?;
        let was = photo_ids.iter().map(|id| (*id, before.get(id).copied())).collect();
        self.set_per_photo("album_placed", album, &photo_ids.iter().map(|id| (*id, day)).collect::<Vec<_>>())?;
        Ok(was)
    }

    pub fn put_back_placed(&self, album: &str, was: &[(i64, Option<i64>)]) -> Result<(), String> {
        self.set_per_photo("album_placed", album, was)
    }

    pub fn order_of(&self, album: &str) -> Result<HashMap<i64, i64>, String> {
        self.per_photo("album_order", album)
    }

    pub fn set_day_order(&self, album: &str, photo_ids: &[i64]) -> Result<Vec<(i64, Option<i64>)>, String> {
        let before = self.order_of(album)?;
        let was = photo_ids.iter().map(|id| (*id, before.get(id).copied())).collect();
        let rows: Vec<(i64, Option<i64>)> =
            photo_ids.iter().enumerate().map(|(at, id)| (*id, Some(at as i64))).collect();
        self.set_per_photo("album_order", album, &rows)?;
        Ok(was)
    }

    pub fn reset_day_order(&self, album: &str, photo_ids: &[i64]) -> Result<Vec<(i64, Option<i64>)>, String> {
        let before = self.order_of(album)?;
        let was: Vec<(i64, Option<i64>)> = photo_ids.iter().map(|id| (*id, before.get(id).copied())).collect();
        self.set_per_photo("album_order", album, &photo_ids.iter().map(|id| (*id, None)).collect::<Vec<_>>())?;
        Ok(was)
    }

    pub fn put_back_order(&self, album: &str, was: &[(i64, Option<i64>)]) -> Result<(), String> {
        self.set_per_photo("album_order", album, was)
    }

    pub fn album_cameras(&self, album: &str) -> Result<HashMap<i64, String>, String> {
        let mut found = HashMap::new();
        for library in self.libraries()? {
            let Ok(open) = self.library(library.id) else { continue };
            if open.offline {
                continue;
            }
            let mut statement = open
                .conn
                .prepare_cached(
                    "SELECT a.photo_id, COALESCE(p.camera, '') FROM album_photos a \
                     JOIN photos p ON p.id = a.photo_id WHERE a.album = ?1",
                )
                .map_err(text)?;
            let rows = statement
                .query_map([album], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
                .map_err(text)?;
            for row in rows {
                let (local, camera) = row.map_err(text)?;
                found.insert(global_id(library.id, local), camera);
            }
        }
        Ok(found)
    }

    pub fn album_times(&self, album: &str) -> Result<Times, String> {
        Ok(Times::placed(self.placed_of(album)?))
    }

    pub(super) fn leave_placed(&self, album: &str, photo_ids: &[i64]) -> Result<(), String> {
        let none: Vec<(i64, Option<i64>)> = photo_ids.iter().map(|id| (*id, None)).collect();
        self.set_per_photo("album_placed", album, &none)?;
        self.set_per_photo("album_order", album, &none)
    }
}

fn column_of(table: &str) -> &'static str {
    match table {
        "album_placed" => "day",
        _ => "position",
    }
}

impl Catalog {

    pub fn shift_offer(
        &self,
        album: &str,
        day: &[i64],
        moved: i64,
        to: usize,
    ) -> Result<Option<(String, i64)>, String> {
        if self.clock_of(moved).is_some_and(|clock| clock.adjusted) {
            return Ok(None);
        }
        let (cameras, times) = (self.album_cameras(album)?, self.album_times(album)?);
        let photos = self.photos_with_ids(day)?;
        let shots: Vec<crate::album_page::DayShot> = day
            .iter()
            .filter_map(|id| {
                let photo = photos.iter().find(|photo| photo.id == *id)?;
                Some(crate::album_page::DayShot {
                    id: *id,
                    taken: times.at(*id, photo.taken.unwrap_or(photo.mtime)),
                    camera: cameras.get(id).cloned().unwrap_or_default(),
                })
            })
            .collect();
        Ok(crate::album_page::shift_offer(&shots, moved, to)
            .map(|seconds| (cameras.get(&moved).cloned().unwrap_or_default(), seconds)))
    }
}
