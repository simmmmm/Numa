use std::collections::HashMap;

use rusqlite::params;

use super::{text, Catalog};

impl Catalog {

    pub fn day_covers(&self, album: &str) -> Result<HashMap<i64, i64>, String> {
        let mut statement =
            self.home.prepare_cached("SELECT day, photo FROM album_covers WHERE album = ?1").map_err(text)?;
        let rows = statement.query_map([album], |row| Ok((row.get(0)?, row.get(1)?))).map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn set_day_cover(&self, album: &str, day: i64, photo: Option<i64>) -> Result<Option<i64>, String> {
        let was = self.day_covers(album)?.get(&day).copied();
        match photo {
            Some(photo) => self.home.execute(
                "INSERT OR REPLACE INTO album_covers (album, day, photo) VALUES (?1, ?2, ?3)",
                params![album, day, photo],
            ),
            None => self.home.execute("DELETE FROM album_covers WHERE album = ?1 AND day = ?2", params![album, day]),
        }
        .map_err(text)?;
        Ok(was)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_is_kept_undone_and_goes_with_its_album() {
        let dir = std::env::temp_dir().join(format!("numa-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let album = catalog.create_album("Baltic Trip").unwrap();
        assert_eq!(catalog.set_day_cover(&album, 20_548, Some(5)).unwrap(), None);
        assert_eq!(catalog.set_day_cover(&album, 20_548, Some(6)).unwrap(), Some(5), "what it was, for Undo");
        assert_eq!(catalog.day_covers(&album).unwrap(), HashMap::from([(20_548, 6)]));
        catalog.set_day_cover(&album, 20_548, None).unwrap();
        assert!(catalog.day_covers(&album).unwrap().is_empty(), "the day's first again");
        catalog.set_day_cover(&album, 20_549, Some(7)).unwrap();
        catalog.delete_album(&album).unwrap();
        assert!(catalog.day_covers(&album).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
