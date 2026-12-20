use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::catalog::{tidy_keyword, Flag, Label, LEVEL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lightroom,
    Darktable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marked {
    pub path: PathBuf,

    pub rating: Option<u8>,
    pub flag: Flag,
    pub label: Label,

    pub keywords: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Read {
    pub kind: Kind,

    pub roots: Vec<PathBuf>,

    pub folders: Vec<(PathBuf, usize)>,
    pub photos: Vec<Marked>,

    pub albums: Vec<(String, Vec<PathBuf>)>,
}

impl Read {
    pub fn photo_count(&self) -> usize {
        self.photos.len()
    }

    pub fn on_this_computer(&self) -> Read {
        let roots: Vec<PathBuf> = self.roots.iter().filter(|root| root.is_dir()).cloned().collect();
        let here = |path: &Path| roots.iter().any(|root| path.starts_with(root));
        Read {
            kind: self.kind,
            folders: self.folders.iter().filter(|(folder, _)| here(folder)).cloned().collect(),
            photos: self.photos.iter().filter(|photo| here(&photo.path)).cloned().collect(),
            albums: self.albums.clone(),
            roots,
        }
    }

    pub fn moved(&self, from: &Path, to: &Path) -> Read {
        let path = |path: &Path| path.strip_prefix(from).map_or_else(|_| path.to_path_buf(), |inside| to.join(inside));
        Read {
            kind: self.kind,
            roots: self.roots.iter().map(|root| path(root)).collect(),
            folders: self.folders.iter().map(|(folder, count)| (path(folder), *count)).collect(),
            photos: self.photos.iter().map(|photo| Marked { path: path(&photo.path), ..photo.clone() }).collect(),
            albums: self
                .albums
                .iter()
                .map(|(name, paths)| (name.clone(), paths.iter().map(|inside| path(inside)).collect()))
                .collect(),
        }
    }
}

fn open(path: &Path) -> Result<Connection, String> {
    let uri = format!(
        "file:{}?mode=ro&immutable=1",
        path.to_string_lossy().replace('%', "%25").replace('?', "%3f").replace('#', "%23")
    );
    Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("{}: {error}", path.display()))
}

fn text(error: rusqlite::Error) -> String {
    error.to_string()
}

pub fn lightroom(path: &Path) -> Result<Read, String> {
    let db = open(path)?;
    let mut keyword_names: HashMap<i64, (Option<String>, Option<i64>)> = HashMap::new();
    let mut statement = db.prepare("SELECT id_local, name, parent FROM AgLibraryKeyword").map_err(text)?;
    for row in statement
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<i64>>(2)?))
        })
        .map_err(text)?
    {
        let (id, name, parent) = row.map_err(text)?;
        keyword_names.insert(id, (name, parent));
    }
    let keyword = |mut id: i64| {
        let mut levels = Vec::new();

        while let Some((Some(name), parent)) = keyword_names.get(&id).filter(|_| levels.len() < 32) {
            levels.push(name.clone());
            let Some(parent) = parent else { break };
            id = *parent;
        }
        levels.reverse();
        tidy_keyword(&levels.join(&LEVEL.to_string()))
    };
    let mut keywords: HashMap<i64, Vec<String>> = HashMap::new();
    let mut statement = db.prepare("SELECT image, tag FROM AgLibraryKeywordImage").map_err(text)?;
    for row in statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))).map_err(text)? {
        let (image, tag) = row.map_err(text)?;
        let name = keyword(tag);
        if !name.is_empty() {
            keywords.entry(image).or_default().push(name);
        }
    }

    let mut statement = db
        .prepare(
            "SELECT i.id_local, r.absolutePath, f.pathFromRoot, l.baseName, l.extension, i.rating, i.pick, i.colorLabels
             FROM Adobe_images i
             JOIN AgLibraryFile l ON l.id_local = i.rootFile
             JOIN AgLibraryFolder f ON f.id_local = l.folder
             JOIN AgLibraryRootFolder r ON r.id_local = f.rootFolder
             WHERE i.masterImage IS NULL",
        )
        .map_err(text)?;
    let mut ids: HashMap<i64, PathBuf> = HashMap::new();
    let mut photos = Vec::new();
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<f64>>(5)?,
                row.get::<_, Option<f64>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })
        .map_err(text)?;
    for row in rows {
        let (id, root, folder, base, extension, rating, pick, label) = row.map_err(text)?;
        let name = if extension.is_empty() { base } else { format!("{base}.{extension}") };
        let path = PathBuf::from(format!("{root}{folder}")).join(name);
        ids.insert(id, path.clone());
        photos.push(Marked {
            path,
            rating: stars(rating.unwrap_or(0.0) as i64),
            flag: match pick.unwrap_or(0.0) as i64 {
                n if n < 0 => Flag::Rejected,
                0 => Flag::None,
                _ => Flag::Picked,
            },
            label: lightroom_label(label.as_deref().unwrap_or("")),
            keywords: keywords.remove(&id).unwrap_or_default(),
        });
    }

    let mut albums: BTreeMap<i64, (String, Vec<PathBuf>)> = BTreeMap::new();
    let mut statement = db
        .prepare(
            "SELECT c.id_local, c.name, ci.image FROM AgLibraryCollection c
             JOIN AgLibraryCollectionImage ci ON ci.collection = c.id_local
             WHERE c.creationId = 'com.adobe.ag.library.collection' AND (c.systemOnly IS NULL OR c.systemOnly IN ('', 0, '0'))
             ORDER BY c.id_local, ci.positionInCollection",
        )
        .map_err(text)?;
    for row in statement
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))
        .map_err(text)?
    {
        let (collection, name, image) = row.map_err(text)?;
        if let Some(path) = ids.get(&image) {
            albums.entry(collection).or_insert_with(|| (name, Vec::new())).1.push(path.clone());
        }
    }

    let mut statement =
        db.prepare("SELECT absolutePath FROM AgLibraryRootFolder ORDER BY absolutePath").map_err(text)?;

    let roots: Vec<PathBuf> = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(text)?
        .filter_map(Result::ok)
        .map(|root| Path::new(&root).components().collect())
        .collect();
    let folders = folders_of(&photos);

    let roots =
        highest(roots).into_iter().filter(|root| folders.iter().any(|(folder, _)| folder.starts_with(root))).collect();
    Ok(Read { kind: Kind::Lightroom, folders, roots, photos, albums: albums.into_values().collect() })
}

fn lightroom_label(name: &str) -> Label {
    match name.trim().to_lowercase().as_str() {
        "red" | "rood" | "rot" => Label::Red,
        "yellow" | "geel" | "gelb" => Label::Yellow,
        "green" | "groen" | "grün" => Label::Green,
        "blue" | "blauw" | "blau" => Label::Blue,
        _ => Label::None,
    }
}

fn stars(n: i64) -> Option<u8> {
    (1..=5).contains(&n).then_some(n as u8)
}

pub fn darktable(library: &Path) -> Result<Read, String> {
    let db = open(library)?;
    let data = library.with_file_name("data.db");
    let mut tag_names: HashMap<i64, String> = HashMap::new();
    if let Ok(data) = open(&data) {
        let mut statement = data.prepare("SELECT id, name FROM tags").map_err(text)?;
        for row in statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))).map_err(text)? {
            let (id, name) = row.map_err(text)?;

            if !name.starts_with("darktable|") {
                tag_names.insert(id, name);
            }
        }
    }
    let mut tags: HashMap<i64, Vec<String>> = HashMap::new();
    let mut statement = db.prepare("SELECT imgid, tagid FROM tagged_images ORDER BY imgid, position").map_err(text)?;
    for row in statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))).map_err(text)? {
        let (image, tag) = row.map_err(text)?;
        if let Some(name) = tag_names.get(&tag) {
            tags.entry(image).or_default().push(tidy_keyword(name));
        }
    }
    let mut labels: HashMap<i64, Label> = HashMap::new();
    let mut statement = db.prepare("SELECT imgid, color FROM color_labels ORDER BY imgid, color").map_err(text)?;
    for row in statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))).map_err(text)? {
        let (image, color) = row.map_err(text)?;

        let label = match color {
            0 => Label::Red,
            1 => Label::Yellow,
            2 => Label::Green,
            3 => Label::Blue,
            _ => continue,
        };
        labels.entry(image).or_insert(label);
    }
    let mut statement = db
        .prepare("SELECT i.id, f.folder, i.filename, i.flags FROM images i JOIN film_rolls f ON f.id = i.film_id WHERE i.version = 0 OR i.version IS NULL")
        .map_err(text)?;
    let mut photos = Vec::new();
    for row in statement
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, i64>(3)?))
        })
        .map_err(text)?
    {
        let (id, folder, name, flags) = row.map_err(text)?;

        let rejected = flags & 8 != 0 || flags & 7 == 6;
        photos.push(Marked {
            path: Path::new(&folder).join(name),
            rating: if rejected { None } else { stars(flags & 7) },
            flag: if rejected { Flag::Rejected } else { Flag::None },
            label: labels.remove(&id).unwrap_or_default(),
            keywords: tags.remove(&id).unwrap_or_default(),
        });
    }
    let folders = folders_of(&photos);
    Ok(Read {
        kind: Kind::Darktable,
        roots: common_roots(folders.iter().map(|(folder, _)| folder.as_path())),
        folders,
        photos,
        albums: Vec::new(),
    })
}

fn folders_of(photos: &[Marked]) -> Vec<(PathBuf, usize)> {
    let mut folders: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for photo in photos {
        if let Some(parent) = photo.path.parent() {
            *folders.entry(parent.to_path_buf()).or_default() += 1;
        }
    }
    folders.into_iter().collect()
}

fn highest(mut roots: Vec<PathBuf>) -> Vec<PathBuf> {
    roots.sort();
    let mut kept: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !kept.iter().any(|higher| root.starts_with(higher)) {
            kept.push(root);
        }
    }
    kept
}

fn common_roots<'a>(folders: impl Iterator<Item = &'a Path>) -> Vec<PathBuf> {
    let mut disks: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    for folder in folders {
        let parts: Vec<_> = folder.components().collect();
        let names: Vec<String> = parts.iter().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
        let depth = match names.get(1).map(String::as_str) {
            Some("run") if names.get(2).is_some_and(|name| name == "media") => 5,
            Some("media" | "home" | "Users") => 4,
            Some("Volumes" | "mnt") => 3,
            _ => 2,
        }
        .min(parts.len());
        let disk: PathBuf = parts[..depth].iter().collect();
        let common = disks.entry(disk).or_insert_with(|| folder.to_path_buf());
        while !folder.starts_with(&*common) {
            if !common.pop() {
                break;
            }
        }
    }
    highest(disks.into_values().collect())
}

pub fn find(home: &Path, config: &Path) -> Vec<(Kind, PathBuf)> {
    let mut found = Vec::new();
    for library in [
        config.join("darktable/library.db"),
        home.join(".var/app/org.darktable.Darktable/config/darktable/library.db"),
        home.join("Library/Application Support/darktable/library.db"),
    ] {
        if library.is_file() && !found.iter().any(|(_, seen)| seen == &library) {
            found.push((Kind::Darktable, library));
        }
    }
    let mut catalogues = Vec::new();
    lrcats(&home.join("Pictures"), 3, &mut catalogues);
    catalogues.sort();
    found.extend(catalogues.into_iter().map(|path| (Kind::Lightroom, path)));
    found
}

fn lrcats(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if depth > 0
                && !name.starts_with('.')
                && name != "Backups"
                && !name.ends_with(".lrdata")
                && !name.ends_with(".lrcat-data")
            {
                lrcats(&path, depth - 1, found);
            }
        } else if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lrcat")) {
            found.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalogue_from_another_computer_reads_where_its_folder_is_now() {
        let read = Read {
            kind: Kind::Lightroom,
            roots: vec!["/Volumes/Disk/Trips".into(), "/Users/a/Card".into()],
            folders: vec![("/Volumes/Disk/Trips/Japan".into(), 1)],
            photos: vec![Marked {
                path: "/Volumes/Disk/Trips/Japan/A.RAF".into(),
                rating: Some(3),
                flag: Flag::None,
                label: Label::None,
                keywords: Vec::new(),
            }],
            albums: vec![("Best".into(), vec!["/Volumes/Disk/Trips/Japan/A.RAF".into()])],
        };
        let moved = read.moved(Path::new("/Volumes/Disk/Trips"), Path::new("/private/var/Trips"));
        assert_eq!(moved.roots, vec![PathBuf::from("/private/var/Trips"), PathBuf::from("/Users/a/Card")]);
        assert_eq!(moved.folders[0].0, PathBuf::from("/private/var/Trips/Japan"));
        assert_eq!(
            (moved.photos[0].path.as_path(), moved.photos[0].rating),
            (Path::new("/private/var/Trips/Japan/A.RAF"), Some(3))
        );
        assert_eq!(moved.albums[0].1, vec![PathBuf::from("/private/var/Trips/Japan/A.RAF")]);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("numa-catalogues-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn lightroom_fixture(path: &Path) {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE AgLibraryRootFolder (id_local INTEGER PRIMARY KEY, absolutePath, name);
             CREATE TABLE AgLibraryFolder (id_local INTEGER PRIMARY KEY, pathFromRoot, rootFolder);
             CREATE TABLE AgLibraryFile (id_local INTEGER PRIMARY KEY, baseName, extension, folder);
             CREATE TABLE Adobe_images (id_local INTEGER PRIMARY KEY, rootFile, rating, pick NOT NULL DEFAULT 0, colorLabels NOT NULL DEFAULT '', masterImage INTEGER);
             CREATE TABLE AgLibraryKeyword (id_local INTEGER PRIMARY KEY, name, parent INTEGER);
             CREATE TABLE AgLibraryKeywordImage (id_local INTEGER PRIMARY KEY, image, tag);
             CREATE TABLE AgLibraryCollection (id_local INTEGER PRIMARY KEY, creationId, name, parent, systemOnly NOT NULL DEFAULT '');
             CREATE TABLE AgLibraryCollectionImage (id_local INTEGER PRIMARY KEY, collection, image, positionInCollection);
             INSERT INTO AgLibraryRootFolder VALUES (1, '/p/Trips/', 'Trips'), (2, '/p/Trips/2024/', '2024'), (3, '/q/Card/', 'Card'), (4, '/r/Empty/', 'Empty');
             INSERT INTO AgLibraryFolder VALUES (10, '2024/Japan/', 1), (11, '2025/Wales/', 1), (12, '', 3);
             INSERT INTO AgLibraryFile VALUES (100, 'a', 'RAF', 10), (101, 'b', 'RAF', 10), (102, 'c', 'ARW', 11), (103, 'd', 'NEF', 12);
             INSERT INTO Adobe_images VALUES (1, 100, 5, 1, 'Red', NULL), (2, 101, NULL, -1, '', NULL), (3, 102, 3.0, 0, 'Purple', NULL),
                 (4, 103, 0, 0, 'Blauw', NULL), (5, 100, 2, 0, '', 1);
             INSERT INTO AgLibraryKeyword VALUES (1, NULL, NULL), (2, 'Places', 1), (3, 'Japan', 2), (4, 'Birds', 1);
             INSERT INTO AgLibraryKeywordImage VALUES (1, 1, 3), (2, 1, 4);
             INSERT INTO AgLibraryCollection VALUES (6, 'com.adobe.ag.library.collection', 'quick collection', NULL, 1.0),
                 (7, 'com.adobe.ag.library.collection', 'Best', NULL, ''), (8, 'com.adobe.ag.library.smart_collection', 'Five Stars', NULL, '');
             INSERT INTO AgLibraryCollectionImage VALUES (1, 7, 3, 1), (2, 7, 1, 2), (3, 6, 2, 1), (4, 8, 1, 1);",
        )
        .unwrap();
    }

    #[test]
    fn a_lightroom_catalogue_gives_its_folders_and_marks() {
        let dir = scratch("lr");
        let path = dir.join("Lightroom Catalog.lrcat");
        lightroom_fixture(&path);
        let read = lightroom(&path).unwrap();
        assert_eq!(read.roots, vec![PathBuf::from("/p/Trips"), PathBuf::from("/q/Card")]);
        assert_eq!(read.photo_count(), 4, "the virtual copy is one file");
        assert_eq!(
            read.folders,
            vec![
                (PathBuf::from("/p/Trips/2024/Japan"), 2),
                (PathBuf::from("/p/Trips/2025/Wales"), 1),
                (PathBuf::from("/q/Card"), 1)
            ]
        );
        let a = &read.photos[0];
        assert_eq!(
            (a.path.as_path(), a.rating, a.flag, a.label),
            (Path::new("/p/Trips/2024/Japan/a.RAF"), Some(5), Flag::Picked, Label::Red)
        );
        assert_eq!(a.keywords, vec!["Places|Japan".to_string(), "Birds".to_string()]);
        assert_eq!((read.photos[1].rating, read.photos[1].flag), (None, Flag::Rejected));
        assert_eq!((read.photos[2].rating, read.photos[2].label), (Some(3), Label::None), "purple has no place");
        assert_eq!(read.photos[3].label, Label::Blue);
        assert_eq!(
            read.albums,
            vec![(
                "Best".to_string(),
                vec![PathBuf::from("/p/Trips/2025/Wales/c.ARW"), PathBuf::from("/p/Trips/2024/Japan/a.RAF")]
            )]
        );
        assert!(std::fs::read_dir(&dir).unwrap().count() == 1, "nothing is left beside the catalogue");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_darktable_library_gives_its_film_rolls_and_tags() {
        let dir = scratch("dt");
        let library = dir.join("library.db");
        Connection::open(&library)
            .unwrap()
            .execute_batch(
                "CREATE TABLE film_rolls (id INTEGER PRIMARY KEY, folder VARCHAR);
                 CREATE TABLE images (id INTEGER PRIMARY KEY, film_id INTEGER, filename VARCHAR, flags INTEGER, version INTEGER);
                 CREATE TABLE tagged_images (imgid INTEGER, tagid INTEGER, position INTEGER);
                 CREATE TABLE color_labels (imgid INTEGER, color INTEGER);
                 INSERT INTO film_rolls VALUES (1, '/run/media/sam/Disk/Photos/2025/Summer'), (2, '/run/media/sam/Disk/Photos/2024/Spring'), (3, '/home/sam/Pictures/Rome');
                 INSERT INTO images VALUES (1, 1, 'a.RAF', 4, 0), (2, 1, 'a.RAF', 1, 1), (3, 2, 'b.RAF', 8 | 3, 0), (4, 3, 'c.ARW', 6, 0);
                 INSERT INTO tagged_images VALUES (1, 1, 0), (1, 2, 1);
                 INSERT INTO color_labels VALUES (1, 4), (1, 2);",
            )
            .unwrap();
        Connection::open(dir.join("data.db"))
            .unwrap()
            .execute_batch("CREATE TABLE tags (id INTEGER PRIMARY KEY, name VARCHAR); INSERT INTO tags VALUES (1, 'Places|Wales'), (2, 'darktable|format|raf');")
            .unwrap();
        let read = darktable(&library).unwrap();
        assert_eq!(read.photo_count(), 3, "the duplicate is one file");
        assert_eq!(read.on_this_computer().photo_count(), 0, "none of its folders is here");
        assert_eq!(
            read.roots,
            vec![PathBuf::from("/home/sam/Pictures/Rome"), PathBuf::from("/run/media/sam/Disk/Photos")]
        );
        let a = &read.photos[0];
        assert_eq!(
            (a.rating, a.flag, a.label, a.keywords.clone()),
            (Some(4), Flag::None, Label::Green, vec!["Places|Wales".to_string()])
        );
        assert_eq!((read.photos[1].rating, read.photos[1].flag), (None, Flag::Rejected));
        assert_eq!((read.photos[2].rating, read.photos[2].flag), (None, Flag::Rejected), "6 is the old reject");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn catalogues_are_found_in_the_usual_places() {
        let home = scratch("home");
        let config = home.join(".config");
        std::fs::create_dir_all(config.join("darktable")).unwrap();
        std::fs::write(config.join("darktable/library.db"), b"").unwrap();
        for folder in [
            "Pictures/Lightroom",
            "Pictures/Lightroom/Backups/2026",
            "Pictures/a/b/c/d",
            "Pictures/Lightroom/Lightroom Catalog.lrcat-data",
        ] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        for file in [
            "Pictures/Lightroom/Lightroom Catalog.lrcat",
            "Pictures/Lightroom/Backups/2026/old.lrcat",
            "Pictures/a/b/c/d/deep.lrcat",
        ] {
            std::fs::write(home.join(file), b"").unwrap();
        }
        assert_eq!(
            find(&home, &config),
            vec![
                (Kind::Darktable, config.join("darktable/library.db")),
                (Kind::Lightroom, home.join("Pictures/Lightroom/Lightroom Catalog.lrcat"))
            ]
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    #[ignore]
    fn a_real_catalogue() {
        let path = PathBuf::from(std::env::var("NUMA_CATALOGUE").unwrap());
        let read =
            if path.extension().is_some_and(|e| e == "lrcat") { lightroom(&path) } else { darktable(&path) }.unwrap();
        let marked = |test: fn(&Marked) -> bool| read.photos.iter().filter(|p| test(p)).count();
        println!("roots {:?}", read.roots);
        println!("{} photos in {} folders, {} albums", read.photo_count(), read.folders.len(), read.albums.len());
        println!(
            "stars {} rejected {} labels {} keywords {}",
            marked(|p| p.rating.is_some()),
            marked(|p| p.flag == Flag::Rejected),
            marked(|p| p.label != Label::None),
            marked(|p| !p.keywords.is_empty())
        );
    }
}
