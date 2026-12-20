use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};

use super::{global_id, text, Catalog};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Label {
    #[default]
    None,
    Red,
    Yellow,
    Green,
    Blue,
}

impl Label {

    pub const ALL: [Label; 4] = [Label::Red, Label::Yellow, Label::Green, Label::Blue];

    pub fn from_key(digit: u8) -> Option<Label> {
        Label::ALL.get(usize::from(digit.checked_sub(6)?)).copied()
    }

    pub fn key(self) -> Option<u8> {
        Label::ALL.iter().position(|label| *label == self).map(|at| at as u8 + 6)
    }

    pub fn toggled(self, pressed: Label) -> Label {
        if self == pressed {
            Label::None
        } else {
            pressed
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Label::None => "none",
            Label::Red => "red",
            Label::Yellow => "yellow",
            Label::Green => "green",
            Label::Blue => "blue",
        }
    }

    pub fn from_name(name: &str) -> Label {
        let name = name.trim();
        Label::ALL.into_iter().find(|label| label.name().eq_ignore_ascii_case(name)).unwrap_or(Label::None)
    }

    pub fn word(self) -> &'static str {
        match self {
            Label::None => "No Label",
            Label::Red => "Red",
            Label::Yellow => "Yellow",
            Label::Green => "Green",
            Label::Blue => "Blue",
        }
    }

    pub(super) fn to_i64(self) -> i64 {
        Label::ALL.iter().position(|label| *label == self).map_or(0, |at| at as i64 + 1)
    }

    pub(super) fn from_i64(value: i64) -> Label {
        usize::try_from(value - 1).ok().and_then(|at| Label::ALL.get(at)).copied().unwrap_or(Label::None)
    }
}

impl Catalog {

    pub fn label(&self, photo_id: i64) -> Result<Label, String> {
        let (open, local) = self.photo(photo_id)?;
        let value: Option<i64> = open
            .conn
            .query_row("SELECT label FROM labels WHERE photo_id = ?1", [local], |row| row.get(0))
            .optional()
            .map_err(text)?;
        Ok(value.map_or(Label::None, Label::from_i64))
    }

    pub fn set_label(&self, photo_id: i64, label: Label) -> Result<(), String> {
        self.set_labels(&[photo_id], label)
    }

    pub fn set_labels(&self, photo_ids: &[i64], label: Label) -> Result<(), String> {
        for &id in photo_ids {
            let (open, local) = self.photo(id)?;
            open.connected()?;
            match label {
                Label::None => open.conn.execute("DELETE FROM labels WHERE photo_id = ?1", [local]),

                _ => open.conn.execute(
                    "INSERT INTO labels (photo_id, label) SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM photos WHERE id = ?1) \
                     ON CONFLICT(photo_id) DO UPDATE SET label = excluded.label WHERE label IS NOT excluded.label",
                    params![local, label.to_i64()],
                ),
            }
            .map_err(text)?;
        }
        Ok(())
    }

    pub fn labels(&self, library_id: i64) -> Result<HashMap<i64, Label>, String> {
        let open = self.library(library_id)?;
        let mut statement = open.conn.prepare("SELECT photo_id, label FROM labels").map_err(text)?;
        let rows = statement
            .query_map([], |row| Ok((global_id(library_id, row.get(0)?), Label::from_i64(row.get(1)?))))
            .map_err(text)?;
        rows.collect::<Result<_, _>>().map_err(text)
    }

    pub fn labels_of(&self, photo_ids: &[i64]) -> Result<HashMap<i64, Label>, String> {
        let mut found = HashMap::new();
        for &id in photo_ids {
            let label = self.label(id)?;
            if label != Label::None {
                found.insert(id, label);
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Filter, Library, Sort};
    use super::*;
    use std::path::PathBuf;

    fn catalog_with(tag: &str, names: &[&str]) -> (Catalog, Library, PathBuf) {
        let dir = std::env::temp_dir().join(format!("numa-label-{}-{tag}", std::process::id()));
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
    fn the_keys_and_the_words() {
        assert_eq!(Label::from_key(6), Some(Label::Red));
        assert_eq!(Label::from_key(9), Some(Label::Blue));
        assert_eq!(Label::from_key(5), None);
        assert_eq!(Label::from_key(10), None);
        assert_eq!(Label::Green.key(), Some(8));
        assert_eq!(Label::Red.toggled(Label::Red), Label::None);
        assert_eq!(Label::Red.toggled(Label::Blue), Label::Blue);
        assert_eq!(Label::from_name(" Yellow "), Label::Yellow);
        assert_eq!(Label::from_name("Purple"), Label::None);
        for label in Label::ALL {
            assert_eq!(Label::from_i64(label.to_i64()), label);
            assert_eq!(Label::from_name(label.name()), label);
        }
        assert_eq!(Label::from_i64(0), Label::None);
        assert_eq!(Label::from_i64(9), Label::None);
    }

    #[test]
    fn a_label_is_kept_filtered_and_sorted() {
        let (catalog, library, dir) = catalog_with("kept", &["A.JPG", "B.JPG", "C.JPG"]);
        let (a, b, c) = (
            id_of(&catalog, &library, "A.JPG"),
            id_of(&catalog, &library, "B.JPG"),
            id_of(&catalog, &library, "C.JPG"),
        );
        catalog.set_label(b, Label::Blue).unwrap();
        catalog.set_labels(&[a, c], Label::Red).unwrap();
        catalog.set_label(c, Label::None).unwrap();
        assert!(catalog.changed_times(library.id).unwrap().contains_key(&b), "a label dates the photograph's marks");

        drop(catalog);
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        assert_eq!(catalog.labels(library.id).unwrap(), HashMap::from([(a, Label::Red), (b, Label::Blue)]));
        let photos = catalog.photos(library.id, &Filter::default()).unwrap();
        assert_eq!(photos.iter().find(|photo| photo.id == a).unwrap().label, Label::Red);

        let blue = catalog.photos(library.id, &Filter { label: Some(Label::Blue), ..Filter::default() }).unwrap();
        assert_eq!(blue.iter().map(|photo| photo.id).collect::<Vec<_>>(), [b]);
        let sorted = catalog.photos(library.id, &Filter { sort: Sort::Label, ..Filter::default() }).unwrap();
        assert_eq!(sorted.iter().map(|photo| photo.id).collect::<Vec<_>>(), [a, b, c], "red, then blue, then none");
        let mut again = sorted.clone();
        again.sort_by(|x, y| Sort::Label.compare(false, x, y));
        assert_eq!(
            again.iter().map(|photo| photo.id).collect::<Vec<_>>(),
            [a, b, c],
            "the same order across libraries"
        );
        let backwards =
            catalog.photos(library.id, &Filter { sort: Sort::Label, reversed: true, ..Filter::default() }).unwrap();
        assert_eq!(backwards.first().map(|photo| photo.id), Some(c));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
