use std::collections::HashMap;

use rusqlite::types::Value;

use super::{text, Catalog};

const HOME_TABLES: [(&str, &str); 7] = [
    ("albums", "key"),
    ("album_kinds", "album"),
    ("album_chapters", "album"),
    ("chapter_times", "chapter"),
    ("album_at_home", "album"),
    ("album_texts", "album"),
    ("album_days", "album"),
];

const LIBRARY_TABLES: [(&str, &str); 4] =
    [("album_photos", "album"), ("album_placed", "album"), ("album_order", "album"), ("chapter_photos", "chapter")];

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KeptRows {
    pub library: Option<i64>,
    pub table: String,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AlbumKept {
    pub album: String,
    pub name: String,
    pub tables: Vec<KeptRows>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct AlbumLosses {
    pub photos: usize,
    pub chapters: usize,

    pub words: bool,

    pub at_home: bool,
}

impl AlbumLosses {

    pub fn asks_word(&self) -> bool {
        self.photos > 0 || self.chapters > 0 || self.words
    }
}

pub const DELETE_WORD: &str = "delete";

pub fn says_delete(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case(DELETE_WORD)
}

fn cell(value: Value) -> Cell {
    match value {
        Value::Null => Cell::Null,
        Value::Integer(n) => Cell::Integer(n),
        Value::Real(x) => Cell::Real(x),
        Value::Text(s) => Cell::Text(s),
        Value::Blob(b) => Cell::Blob(b),
    }
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Null => Value::Null,
        Cell::Integer(n) => Value::Integer(*n),
        Cell::Real(x) => Value::Real(*x),
        Cell::Text(s) => Value::Text(s.clone()),
        Cell::Blob(b) => Value::Blob(b.clone()),
    }
}

fn read_rows(
    conn: &rusqlite::Connection,
    table: &str,
    column: &str,
    keys: &[String],
) -> Result<Vec<Vec<Cell>>, String> {
    let mut rows = Vec::new();
    let mut statement = conn.prepare(&format!("SELECT * FROM {table} WHERE {column} = ?1")).map_err(text)?;
    let width = statement.column_count();
    for key in keys {
        let found = statement
            .query_map([key], |row| {
                (0..width).map(|at| row.get::<_, Value>(at).map(cell)).collect::<Result<Vec<_>, _>>()
            })
            .map_err(text)?;
        for row in found {
            rows.push(row.map_err(text)?);
        }
    }
    Ok(rows)
}

fn write_rows(conn: &rusqlite::Connection, table: &str, rows: &[Vec<Cell>]) -> Result<(), String> {
    for row in rows {
        let marks = vec!["?"; row.len()].join(", ");
        let values: Vec<Value> = row.iter().map(value).collect();
        conn.execute(&format!("INSERT OR REPLACE INTO {table} VALUES ({marks})"), rusqlite::params_from_iter(values))
            .map_err(text)?;
    }
    Ok(())
}

impl Catalog {

    pub fn album_losses(&self, album: &str) -> Result<AlbumLosses, String> {
        let (photos, chapters) = self.album_sizes()?.get(album).copied().unwrap_or_default();
        let chapter_words = self.chapters(album)?.iter().any(|chapter| !chapter.words.trim().is_empty());
        let day_words = self.album_days(album)?.iter().any(|day| !day.text.trim().is_empty());
        let words = chapter_words || day_words || !self.album_text(album)?.trim().is_empty();
        let at_home = self.albums_at_home()?.iter().any(|(key, ..)| key == album);
        Ok(AlbumLosses { photos: photos as usize, chapters: chapters as usize, words, at_home })
    }

    pub fn keep_album(&self, album: &str) -> Result<AlbumKept, String> {
        let name = self
            .albums()?
            .into_iter()
            .find(|(key, _)| key == album)
            .map(|(_, name)| name)
            .ok_or("There is no such album.")?;
        let (albums, chapters) = (vec![album.to_string()], self.keys_of(album)?);
        let keys = |column: &str| if column == "chapter" { &chapters } else { &albums };
        let mut tables = Vec::new();
        for (table, column) in HOME_TABLES {
            tables.push(KeptRows {
                library: None,
                table: table.to_string(),
                rows: read_rows(&self.home, table, column, keys(column))?,
            });
        }
        for library in self.libraries()? {

            let Ok(open) = self.library(library.id) else { continue };
            for (table, column) in LIBRARY_TABLES {
                tables.push(KeptRows {
                    library: Some(library.id),
                    table: table.to_string(),
                    rows: read_rows(&open.conn, table, column, keys(column))?,
                });
            }
        }
        tables.retain(|kept| !kept.rows.is_empty());
        Ok(AlbumKept { album: album.to_string(), name, tables })
    }

    pub fn delete_album_kept(&self, album: &str) -> Result<AlbumKept, String> {
        let kept = self.keep_album(album)?;
        self.delete_album(album)?;
        Ok(kept)
    }

    pub fn restore_album(&self, kept: &AlbumKept) -> Result<(), String> {
        if self
            .albums()?
            .iter()
            .any(|(key, name)| *key == kept.album || name.to_lowercase() == kept.name.to_lowercase())
        {
            return Err(format!("An album named {} is there already.", kept.name));
        }
        let known = |table: &str, library: bool| match library {
            false => HOME_TABLES.iter().any(|(have, _)| *have == table),
            true => LIBRARY_TABLES.iter().any(|(have, _)| *have == table),
        };
        for rows in &kept.tables {
            if !known(&rows.table, rows.library.is_some()) {
                return Err("That is not an album that was kept.".into());
            }
            match rows.library {
                None => write_rows(&self.home, &rows.table, &rows.rows)?,
                Some(library) => match self.library(library) {
                    Ok(open) => write_rows(&open.conn, &rows.table, &rows.rows)?,

                    Err(_) => continue,
                },
            }
        }
        Ok(())
    }

    pub fn move_to_chapter(
        &self,
        album: &str,
        chapter: Option<&str>,
        ids: &[i64],
    ) -> Result<Vec<(i64, Option<String>)>, String> {
        let before = self.chapter_of(album)?;
        let was: Vec<(i64, Option<String>)> = ids.iter().map(|id| (*id, before.get(id).cloned())).collect();
        self.put_in_chapter(album, chapter, ids)?;
        Ok(was)
    }

    pub fn put_back_chapters(&self, album: &str, was: &[(i64, Option<String>)]) -> Result<(), String> {
        let mut by_chapter: HashMap<Option<&str>, Vec<i64>> = HashMap::new();
        for (id, chapter) in was {
            by_chapter.entry(chapter.as_deref()).or_default().push(*id);
        }
        by_chapter.into_iter().try_for_each(|(chapter, ids)| self.put_in_chapter(album, chapter, &ids))
    }
}

#[cfg(test)]
mod word_tests {
    use super::*;

    #[test]
    fn an_album_with_anything_made_in_it_asks_for_the_word() {
        assert!(!AlbumLosses::default().asks_word());
        assert!(AlbumLosses { photos: 1, ..Default::default() }.asks_word());
        assert!(AlbumLosses { chapters: 1, ..Default::default() }.asks_word());
        assert!(AlbumLosses { words: true, ..Default::default() }.asks_word());
        assert!(says_delete(" Delete ") && !says_delete("delet") && !says_delete(""));
    }
}
