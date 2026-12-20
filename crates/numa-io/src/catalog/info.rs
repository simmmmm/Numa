use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};

use super::{global_id, text, Catalog};

pub const INFO_LIMIT: usize = 500;

pub const KEYWORDS_LIMIT: usize = 200;
pub const KEYWORD_LIMIT: usize = 200;

pub const LEVEL: char = '|';

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Info {
    pub title: String,
    pub copyright: String,
    pub location: String,

    pub keywords: Vec<String>,
}

pub fn tidy_keyword(keyword: &str) -> String {
    keyword
        .split([LEVEL, '>'])
        .map(str::trim)
        .filter(|level| !level.is_empty())
        .collect::<Vec<_>>()
        .join(&LEVEL.to_string())
}

pub fn keywords_from(typed: &str) -> Vec<String> {
    typed.split([',', ';', '\n']).map(tidy_keyword).filter(|keyword| !keyword.is_empty()).collect()
}

impl Info {

    pub fn tidy(&self) -> Info {
        let mut seen = std::collections::HashSet::new();
        let keywords = self
            .keywords
            .iter()
            .map(|keyword| tidy_keyword(keyword))
            .filter(|keyword| !keyword.is_empty() && seen.insert(keyword.to_lowercase()))
            .collect();
        let line = |text: &str| text.replace(['\r', '\n'], " ").trim().to_string();
        Info { title: line(&self.title), copyright: line(&self.copyright), location: line(&self.location), keywords }
    }

    pub fn is_empty(&self) -> bool {
        self.title.is_empty() && self.copyright.is_empty() && self.location.is_empty() && self.keywords.is_empty()
    }

    pub fn refused(&self) -> Option<String> {
        let long = |text: &str| text.chars().count() > INFO_LIMIT;
        if long(&self.title) || long(&self.copyright) || long(&self.location) {
            return Some(format!("A title, copyright or location is at most {INFO_LIMIT} characters."));
        }
        if self.keywords.len() > KEYWORDS_LIMIT
            || self.keywords.iter().any(|keyword| keyword.chars().count() > KEYWORD_LIMIT)
        {
            return Some(format!(
                "A photo has at most {KEYWORDS_LIMIT} keywords, each at most {KEYWORD_LIMIT} characters."
            ));
        }
        None
    }

    pub fn every_level(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        self.keywords
            .iter()
            .flat_map(|keyword| keyword.split(LEVEL))
            .filter(|level| seen.insert(level.to_lowercase()))
            .map(str::to_string)
            .collect()
    }

    pub fn filled_from(&self, other: &Info) -> Info {
        let or = |mine: &str, theirs: &str| if mine.trim().is_empty() { theirs.to_string() } else { mine.to_string() };
        Info {
            title: or(&self.title, &other.title),
            copyright: or(&self.copyright, &other.copyright),
            location: or(&self.location, &other.location),
            ..self.clone()
        }
        .with_keywords(&other.keywords)
    }

    pub fn leaves(&self) -> Vec<&str> {
        self.keywords.iter().filter_map(|keyword| keyword.rsplit(LEVEL).next()).collect()
    }

    pub fn with_keywords(&self, more: &[String]) -> Info {
        Info { keywords: self.keywords.iter().chain(more).cloned().collect(), ..self.clone() }.tidy()
    }

    pub fn says(&self, words: &str) -> bool {
        let all = format!("{}\n{}\n{}\n{}", self.title, self.copyright, self.location, self.keywords.join("\n"))
            .to_lowercase();
        let mut words = words.split_whitespace().map(str::to_lowercase).peekable();
        words.peek().is_some() && words.all(|word| all.contains(&word))
    }

    pub fn filed_under(&self, keyword: &str) -> bool {
        let keyword = tidy_keyword(keyword).to_lowercase();
        let below = format!("{keyword}{LEVEL}");
        !keyword.is_empty()
            && self.keywords.iter().any(|kept| {
                let kept = kept.to_lowercase();
                kept == keyword || kept.starts_with(&below) || kept.split(LEVEL).any(|level| level == keyword)
            })
    }
}

pub(super) fn read(row: &rusqlite::Row) -> rusqlite::Result<Info> {
    let keywords: String = row.get(3)?;
    Ok(Info {
        title: row.get(0)?,
        copyright: row.get(1)?,
        location: row.get(2)?,
        keywords: keywords.lines().map(str::to_string).collect(),
    })
}

impl Catalog {

    pub fn info(&self, photo_id: i64) -> Result<Info, String> {
        let (open, local) = self.photo(photo_id)?;
        let info = open
            .conn
            .query_row("SELECT title, copyright, location, keywords FROM photo_info WHERE photo_id = ?1", [local], read)
            .optional()
            .map_err(text)?;
        Ok(info.unwrap_or_default())
    }

    pub fn set_info(&self, photo_id: i64, info: &Info) -> Result<(), String> {
        self.write_info(photo_id, info, super::now())
    }

    pub(super) fn write_info(&self, photo_id: i64, info: &Info, at: i64) -> Result<(), String> {
        let info = info.tidy();
        if let Some(refused) = info.refused() {
            return Err(refused);
        }
        let (open, local) = self.photo(photo_id)?;
        open.connected()?;
        if self.info(photo_id)? == info {
            return Ok(());
        }
        match info.is_empty() {
            true => open.conn.execute("DELETE FROM photo_info WHERE photo_id = ?1", [local]),
            false => open.conn.execute(
                "INSERT OR REPLACE INTO photo_info (photo_id, title, copyright, location, keywords, changed) \
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE EXISTS (SELECT 1 FROM photos WHERE id = ?1)",
                params![local, info.title, info.copyright, info.location, info.keywords.join("\n"), at],
            ),
        }
        .map(|_| ())
        .map_err(text)
    }

    pub fn add_keywords(&self, photo_ids: &[i64], keywords: &[String]) -> Result<(), String> {
        for &id in photo_ids {
            let info = self.info(id)?;
            self.set_info(id, &info.with_keywords(keywords))?;
        }
        Ok(())
    }

    pub fn infos(&self, library_id: i64) -> Result<HashMap<i64, (Info, i64)>, String> {
        let open = self.library(library_id)?;
        let mut statement = open
            .conn
            .prepare("SELECT title, copyright, location, keywords, changed, photo_id FROM photo_info")
            .map_err(text)?;
        let rows = statement
            .query_map([], |row| Ok((global_id(library_id, row.get(5)?), (read(row)?, row.get(4)?))))
            .map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn keyword_counts(&self, library_id: i64) -> Result<Vec<(String, usize)>, String> {
        let mut counts: HashMap<String, (String, usize)> = HashMap::new();
        for (info, _) in self.infos(library_id)?.into_values() {
            for keyword in info.keywords {
                counts.entry(keyword.to_lowercase()).or_insert((keyword, 0)).1 += 1;
            }
        }
        let mut counts: Vec<(String, usize)> = counts.into_values().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        Ok(counts)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Filter, Library};
    use super::*;
    use std::path::PathBuf;

    fn catalog_with(tag: &str, names: &[&str]) -> (Catalog, Library, PathBuf) {
        let dir = std::env::temp_dir().join(format!("numa-info-{}-{tag}", std::process::id()));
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

    fn id_of(catalog: &Catalog, library: &Library, name: &str) -> i64 {
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        photos.iter().find(|photo| photo.path.ends_with(name)).map(|photo| photo.id).expect(name)
    }

    #[test]
    fn keywords_are_tidied_and_read_by_level() {
        assert_eq!(tidy_keyword(" Places | Japan|Kyoto| "), "Places|Japan|Kyoto");
        assert_eq!(tidy_keyword("Places > Japan"), "Places|Japan");
        assert_eq!(keywords_from("beach, Places|Spain; \n sunset,,"), ["beach", "Places|Spain", "sunset"]);
        let info = Info {
            keywords: vec!["Places|Japan|Kyoto".into(), "places|japan|kyoto".into(), "Japan".into(), " ".into()],
            ..Info::default()
        }
        .tidy();
        assert_eq!(info.keywords, ["Places|Japan|Kyoto", "Japan"], "each once whatever its case");
        assert_eq!(info.every_level(), ["Places", "Japan", "Kyoto"]);
        assert_eq!(info.leaves(), ["Kyoto", "Japan"]);
        assert!(info.filed_under("places|japan"));
        assert!(info.filed_under("kyoto"));
        assert!(!info.filed_under("Spain"));
        assert!(info.says("KYOTO places"));
        assert!(!info.says("  "));
        assert_eq!(
            info.with_keywords(&["Temple".into(), "japan".into()]).keywords,
            ["Places|Japan|Kyoto", "Japan", "Temple"]
        );
    }

    #[test]
    fn info_is_kept_with_its_photograph() {
        let (catalog, library, dir) = catalog_with("kept", &["A.JPG", "B.JPG"]);
        let (a, b) = (id_of(&catalog, &library, "A.JPG"), id_of(&catalog, &library, "B.JPG"));
        assert!(catalog.info(a).unwrap().is_empty());
        let typed = Info {
            title: " The ferry\n".into(),
            copyright: "© Sam".into(),
            location: "Harbour".into(),
            keywords: vec!["Boats".into(), "Places | Coast".into()],
        };
        catalog.write_info(a, &typed, 100).unwrap();
        catalog.write_info(a, &typed, 200).unwrap();
        catalog.add_keywords(&[b], &["Boats".into()]).unwrap();

        drop(catalog);
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let kept = catalog.info(a).unwrap();
        assert_eq!(kept.title, "The ferry");
        assert_eq!(kept.keywords, ["Boats", "Places|Coast"]);
        assert_eq!(catalog.infos(library.id).unwrap()[&a].1, 100);
        assert_eq!(
            catalog.keyword_counts(library.id).unwrap(),
            [("Boats".to_string(), 2), ("Places|Coast".to_string(), 1)]
        );
        assert_eq!(catalog.descriptions(&[a]).unwrap()[&a].info, kept, "and it is what an export says");

        assert!(catalog.set_info(a, &Info { title: "x".repeat(INFO_LIMIT + 1), ..Info::default() }).is_err());
        catalog.set_info(a, &Info::default()).unwrap();
        assert!(!catalog.infos(library.id).unwrap().contains_key(&a));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
