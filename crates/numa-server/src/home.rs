use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, RwLock};

use axum::http::StatusCode;
use numa_io::catalog::{library_of, Catalog, Filter, Library, Photo, Sort};

use crate::grants::Level;
use crate::store::Account;
use crate::Fail;

type Job = Box<dyn FnOnce(&Catalog) + Send>;

pub struct Home {
    tx: mpsc::Sender<Job>,
    pub photos: PathBuf,
    pub sent: PathBuf,

    found: RwLock<Vec<PathBuf>>,
    shelf: RwLock<Shelf>,

    albums: RwLock<HashMap<String, Vec<i64>>>,

    turn: AtomicU64,
}

#[derive(Default)]
struct Shelf {
    libraries: Vec<Library>,
    photos: HashMap<i64, Photo>,

    order: HashMap<i64, Vec<i64>>,

    files: HashMap<i64, Vec<i64>>,

    twins: HashMap<i64, Vec<i64>>,

    holds: HashMap<i64, i64>,

    bursts: HashMap<i64, HashMap<i64, usize>>,
}

pub fn found_under(root: &Path) -> Vec<PathBuf> {
    let folders = |dir: &Path| -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|entries| entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect())
            .unwrap_or_default();
        folders.retain(|folder| !folder.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')));
        folders.sort();
        folders
    };
    let year = |dir: &Path| {
        dir.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.len() == 4 && name.chars().all(|c| c.is_ascii_digit()))
    };
    let mut found = Vec::new();
    for folder in folders(root) {
        if folder.join(numa_io::catalog::LIBRARY_DIR).is_dir() || !year(&folder) {
            found.push(folder);
        } else {
            found.extend(folders(&folder));
        }
    }
    found
}

pub fn when(photo: &Photo) -> i64 {
    photo.taken.unwrap_or(photo.mtime)
}

pub fn month(photo: &Photo) -> String {
    numa_io::import::day(when(photo), 0)[..7].to_string()
}

fn newest_first(a: &Photo, b: &Photo) -> std::cmp::Ordering {
    when(b).cmp(&when(a)).then_with(|| a.path.cmp(&b.path))
}

impl Home {

    pub fn start(photos: PathBuf, sent: PathBuf) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<Job>();
        let (opened_tx, opened) = mpsc::channel();
        std::thread::Builder::new()
            .name("numa-catalog".into())
            .spawn(move || {
                let catalog = match Catalog::open_default() {
                    Ok(catalog) => {
                        let _ = opened_tx.send(Ok(()));
                        catalog
                    }
                    Err(err) => return drop(opened_tx.send(Err(err))),
                };

                for job in rx {
                    if std::panic::catch_unwind(AssertUnwindSafe(|| job(&catalog))).is_err() {
                        log::error!("a catalog job panicked");
                    }
                }
            })
            .map_err(|err| err.to_string())?;
        opened.recv().map_err(|err| err.to_string())??;
        Ok(Self {
            tx,
            photos,
            sent,
            found: RwLock::default(),
            shelf: RwLock::default(),
            albums: RwLock::default(),
            turn: AtomicU64::new(0),
        })
    }

    pub async fn ask<R: Send + 'static>(&self, work: impl FnOnce(&Catalog) -> R + Send + 'static) -> Result<R, Fail> {
        let (back, answer) = tokio::sync::oneshot::channel();
        self.tx
            .send(Box::new(move |catalog| drop(back.send(work(catalog)))))
            .map_err(|_| Fail::internal("the catalog stopped"))?;
        answer.await.map_err(|_| Fail::internal("the catalog could not answer"))
    }

    pub fn blocking<R: Send + 'static>(&self, work: impl FnOnce(&Catalog) -> R + Send + 'static) -> Option<R> {
        let (back, answer) = tokio::sync::oneshot::channel();
        self.tx.send(Box::new(move |catalog| drop(back.send(work(catalog))))).ok()?;
        answer.blocking_recv().ok()
    }

    pub fn sent_folder(&self, account: &str) -> PathBuf {
        self.sent.join(account)
    }

    pub fn whose(&self, photo: i64) -> Option<String> {
        let library = numa_io::catalog::library_of(photo);
        let libraries = self.all_libraries();
        let path = &libraries.iter().find(|one| one.id == library)?.path;
        Some(path.strip_prefix(&self.sent).ok()?.components().next()?.as_os_str().to_string_lossy().into_owned())
    }

    pub fn set_found(&self, found: Vec<PathBuf>) {
        *self.found.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = found;
    }

    fn ours(&self, library: &Library) -> bool {
        let found = self.found.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        (found.contains(&library.path) || library.path.parent() == Some(&self.sent)) && library.path.is_dir()
    }

    pub fn libraries(&self, me: &Account) -> Vec<Library> {
        self.with_level(me, Level::View)
    }

    pub fn editable(&self, me: &Account) -> Vec<Library> {
        self.with_level(me, Level::Edit)
    }

    fn with_level(&self, me: &Account, need: Level) -> Vec<Library> {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        shelf.libraries.iter().filter(|library| me.sight.library(library.id) >= need).cloned().collect()
    }

    pub fn reach(&self, me: &Account) -> Vec<Library> {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        shelf.libraries.iter().filter(|library| me.sight.reaches(library.id)).cloned().collect()
    }

    pub fn shown(&self, me: &Account, libraries: &[i64]) -> Vec<Photo> {
        let mut photos = self.photos(libraries);
        photos.retain(|photo| me.sight.level(photo.id) >= Level::View);
        photos
    }

    pub async fn album(&self, key: &str) -> Result<Vec<i64>, Fail> {
        if let Some(ids) = self.albums.read().unwrap_or_else(|poisoned| poisoned.into_inner()).get(key) {
            return Ok(ids.clone());
        }
        let libraries: Vec<i64> = self.all_libraries().iter().map(|library| library.id).collect();
        let filter = Filter { album: Some(key.to_string()), ..Filter::default() };
        let ids: Vec<i64> = self
            .ask(move |catalog| {
                libraries
                    .iter()
                    .flat_map(|&library| catalog.photos(library, &filter).unwrap_or_default())
                    .map(|photo| photo.id)
                    .collect()
            })
            .await?;
        self.albums.write().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(key.to_string(), ids.clone());
        Ok(ids)
    }

    pub fn forget_albums(&self) {
        self.albums.write().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
        self.turn.fetch_add(1, Ordering::SeqCst);
    }

    pub fn turn(&self) -> u64 {
        self.turn.load(Ordering::SeqCst)
    }

    pub fn amend(&self, id: i64, change: impl FnOnce(&mut Photo)) {
        if let Some(photo) = self.shelf.write().unwrap_or_else(|poisoned| poisoned.into_inner()).photos.get_mut(&id) {
            change(photo);
        }
        self.turn.fetch_add(1, Ordering::SeqCst);
    }

    pub fn bursts(&self, libraries: impl IntoIterator<Item = i64>) -> HashMap<(i64, i64), usize> {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        let of = |library: i64| {
            shelf.bursts.get(&library).into_iter().flatten().map(move |(burst, count)| ((library, *burst), *count))
        };
        libraries.into_iter().flat_map(of).collect()
    }

    pub fn all_libraries(&self) -> Vec<Library> {
        self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner()).libraries.clone()
    }

    pub fn card(&self, library: i64) -> numa_io::folder_card::Card {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut photos: Vec<Photo> =
            shelf.files.get(&library).into_iter().flatten().filter_map(|id| shelf.photos.get(id)).cloned().collect();
        drop(shelf);
        photos.sort_by_key(|photo| (photo.taken.unwrap_or(photo.mtime), photo.id));
        numa_io::folder_card::of(&photos, &Default::default())
    }

    pub fn count(&self, library: i64) -> usize {
        self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner()).order.get(&library).map_or(0, Vec::len)
    }

    pub fn newest(&self, library: i64) -> Option<i64> {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        shelf.order.get(&library)?.first().and_then(|id| shelf.photos.get(id)).map(when)
    }

    pub fn photo(&self, me: &Account, id: i64, need: Level) -> Result<Photo, Fail> {
        me.sight.check(id, need)?;
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        shelf.photos.get(&id).cloned().ok_or_else(|| Fail(StatusCode::NOT_FOUND, "There is no such photograph.".into()))
    }

    pub fn photos(&self, libraries: &[i64]) -> Vec<Photo> {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut photos: Vec<Photo> = libraries
            .iter()
            .filter_map(|id| shelf.order.get(id))
            .flatten()
            .filter_map(|id| shelf.photos.get(id))
            .cloned()
            .collect();
        if libraries.len() > 1 {
            photos.sort_by(newest_first);
        }
        photos
    }

    pub fn files(&self, library: i64) -> Vec<Photo> {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        shelf.files.get(&library).into_iter().flatten().filter_map(|id| shelf.photos.get(id)).cloned().collect()
    }

    pub fn any_photo(&self, id: i64) -> Option<Photo> {
        self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner()).photos.get(&id).cloned()
    }

    pub fn hold_of(&self, still: i64) -> Option<i64> {
        self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner()).holds.get(&still).copied()
    }

    pub fn live(&self) -> std::collections::HashSet<i64> {
        self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner()).holds.keys().copied().collect()
    }

    pub fn with_twins(&self, ids: &[i64]) -> Vec<i64> {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut all = ids.to_vec();
        all.extend(ids.iter().filter_map(|id| shelf.twins.get(id)).flatten());
        all.sort_unstable();
        all.dedup();
        all
    }

    pub fn library(&self, id: i64) -> Option<Library> {
        self.all_libraries().into_iter().find(|library| library.id == id)
    }

    pub fn at(&self, path: &Path) -> Option<i64> {
        let shelf = self.shelf.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        shelf.photos.values().find(|photo| photo.path == path).map(|photo| photo.id)
    }

    pub fn shelve(&self, only: Option<i64>, catalog: &Catalog) -> Vec<i64> {
        let libraries: Vec<Library> =
            catalog.libraries().unwrap_or_default().into_iter().filter(|library| self.ours(library)).collect();
        let mut read = Vec::new();
        for library in libraries.iter().filter(|library| only.is_none_or(|only| only == library.id)) {
            let filter = Filter { sort: Sort::Captured, reversed: true, ..Filter::default() };
            match catalog.photos(library.id, &filter) {
                Ok(photos) => read.push((library.id, photos)),
                Err(err) => log::warn!("{}: {err}", library.path.display()),
            }
        }
        let mut ids = Vec::new();
        self.forget_albums();
        let mut shelf = self.shelf.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        shelf.libraries = libraries;
        for (library, photos) in read {
            if let Some(old) = shelf.files.remove(&library) {
                old.iter().for_each(|id| drop(shelf.photos.remove(id)));
            }

            let twins = numa_io::analysis::twins(
                photos.iter().map(|photo| (photo.id, photo.path.as_path(), photo.taken)),
                numa_io::raw::is_raw,
            );

            let held = numa_io::video::holds(
                photos.iter().map(|photo| (photo.id, photo.path.as_path())),
                numa_io::raw::is_supported,
            );
            let hidden: std::collections::HashSet<i64> = held.values().copied().collect();
            shelf.order.insert(
                library,
                photos
                    .iter()
                    .map(|photo| photo.id)
                    .filter(|id| !twins.contains_key(id) && !hidden.contains(id))
                    .collect(),
            );
            shelf.twins.retain(|raw, _| library_of(*raw) != library);
            shelf.holds.retain(|still, _| library_of(*still) != library);
            for (twin, raw) in twins {
                shelf.twins.entry(raw).or_default().push(twin);
            }
            for (&still, &video) in &held {
                shelf.twins.entry(still).or_default().push(video);
            }
            shelf.holds.extend(held);
            let mut bursts: HashMap<i64, usize> = HashMap::new();
            photos.iter().filter_map(|photo| photo.burst).for_each(|burst| *bursts.entry(burst).or_default() += 1);
            shelf.bursts.insert(library, bursts);
            shelf.files.insert(library, photos.iter().map(|photo| photo.id).collect());
            ids.extend(photos.iter().map(|photo| photo.id));
            shelf.photos.extend(photos.into_iter().map(|photo| (photo.id, photo)));
        }

        drop(shelf);
        self.turn.fetch_add(1, Ordering::SeqCst);
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_are_found_as_the_desktop_has_them() {
        let root = std::env::temp_dir().join(format!("numa-home-found-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in
            ["2026/Holiday/.numa", "2026/Weekend", "2025/Summer", "Phone", "2019/.numa", ".hidden", "2024/.trash"]
        {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let found: Vec<String> =
            found_under(&root).iter().map(|path| path.strip_prefix(&root).unwrap().display().to_string()).collect();

        assert_eq!(found, ["2019", "2025/Summer", "2026/Holiday", "2026/Weekend", "Phone"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
