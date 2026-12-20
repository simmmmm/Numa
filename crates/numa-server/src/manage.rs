use std::collections::HashSet;
use std::path::{Path as FilePath, PathBuf};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use numa_io::catalog::{Catalog, Library, Photo};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::auth::Signed;
use crate::store::{now, Account};
use crate::{Fail, Server};

const KEEP_DAYS: i64 = 30;

pub fn within(library: &Library, path: &FilePath) -> String {
    numa_io::tidy::within(library, path)
}

pub fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
        && name.len() <= 120
}

fn year(name: &str) -> bool {
    name.len() == 4 && name.chars().all(|c| c.is_ascii_digit())
}

pub fn may_manage(server: &Server, me: &Account, library: &Library) -> bool {
    library.path == server.home.sent_folder(&me.name)
        || (me.admin || me.manage) && me.sight.library(library.id) == crate::grants::Level::Edit
}

pub fn refused() -> Fail {
    Fail(StatusCode::FORBIDDEN, "Only an admin, an account an admin lets delete and move photographs, or the account whose folder it is, may change it.".into())
}

fn admin(me: &Account) -> Result<(), Fail> {
    match me.admin {
        true => Ok(()),
        false => Err(Fail(StatusCode::FORBIDDEN, "Only an admin changes the folders in the photos folder.".into())),
    }
}

pub(crate) fn relative(server: &Server, folder: &FilePath) -> String {
    folder.strip_prefix(&server.home.photos).unwrap_or(folder).to_string_lossy().into_owned()
}

pub fn found(server: &Server) -> Vec<PathBuf> {
    let out = server.store.left_out();
    crate::home::found_under(&server.home.photos)
        .into_iter()
        .filter(|folder| !out.contains(&relative(server, folder)))
        .collect()
}

pub fn reshelve(server: &Arc<Server>) {
    server.home.set_found(found(server));
    let home = server.clone();
    server.home.blocking(move |catalog| home.shelve(None, catalog));
}

fn take_in(server: &Arc<Server>, folder: PathBuf) -> Result<Library, Fail> {
    server.home.set_found(found(server));
    let home = server.clone();
    let library = server
        .home
        .blocking(move |catalog| {
            let library = catalog.add_library(&folder);
            home.shelve(None, catalog);
            library
        })
        .ok_or_else(|| Fail::internal("the catalog stopped"))?
        .map_err(Fail::internal)?;
    crate::jobs::rescan(server, library.clone());
    server.jobs.nudge();
    Ok(library)
}

pub fn new_folders(server: &Server) -> Vec<PathBuf> {
    let shelved: HashSet<PathBuf> = server.home.all_libraries().into_iter().map(|library| library.path).collect();
    crate::home::found_under(&server.home.photos).into_iter().filter(|folder| !shelved.contains(folder)).collect()
}

pub async fn folders(State(server): State<Arc<Server>>, Signed(me): Signed) -> Result<Json<Vec<Value>>, Fail> {
    admin(&me)?;
    let photos = server.home.photos.clone();
    let rows = new_folders(&server)
        .into_iter()
        .map(|folder| json!({ "folder": folder.strip_prefix(&photos).unwrap_or(&folder).to_string_lossy() }));
    Ok(Json(rows.collect()))
}

#[derive(Deserialize)]
pub struct Made {
    name: Option<String>,
    year: Option<String>,
    folder: Option<String>,
}

pub async fn add(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(made): Json<Made>,
) -> Result<Response, Fail> {
    let folder = match (&made.folder, made.name.as_deref().map(str::trim)) {
        (Some(folder), _) => {
            admin(&me)?;
            let folder = server.home.photos.join(crate::send::folder_in(folder)?);
            if !new_folders(&server).contains(&folder) {
                return Err(Fail::bad(
                    "That folder is not one to take in: Numa has it already, or it is inside one Numa has.",
                ));
            }
            server.store.leave_out(&relative(&server, &folder), false).map_err(Fail::internal)?;
            folder
        }

        (None, Some(_)) if !me.sight.household => {
            return Err(Fail(StatusCode::FORBIDDEN, "Only the household adds folders to the photos folder.".into()))
        }
        (None, Some(name)) if plain(name) => {
            let year = made.year.as_deref().map(str::trim).filter(|year| !year.is_empty());
            if year.is_some_and(|year| !self::year(year)) {
                return Err(Fail::bad("A year is four digits."));
            }
            if year.is_none() && self::year(name) {
                return Err(Fail::bad("Four digits alone are a year's folder; give the folder a name."));
            }
            let folder = year.map_or(server.home.photos.clone(), |year| server.home.photos.join(year)).join(name);
            if folder.exists() {
                return Err(Fail(StatusCode::CONFLICT, "There is a folder of that name already.".into()));
            }
            std::fs::create_dir_all(&folder).map_err(Fail::internal)?;
            folder
        }
        _ => return Err(Fail::bad("A folder's name is one plain name.")),
    };
    let taking = server.clone();
    let library = tokio::task::spawn_blocking(move || take_in(&taking, folder)).await.map_err(Fail::internal)??;
    let row = json!({ "id": library.id, "name": library.label(), "count": 0, "mine": false });
    Ok((StatusCode::CREATED, Json(row)).into_response())
}

#[derive(Deserialize)]
pub struct Renamed {
    name: String,
}

pub async fn rename(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
    Json(renamed): Json<Renamed>,
) -> Result<Json<Value>, Fail> {
    let library = server
        .home
        .libraries(&me)
        .into_iter()
        .find(|library| library.id == id)
        .ok_or_else(|| Fail(StatusCode::NOT_FOUND, "There is no such folder.".into()))?;
    if !may_manage(&server, &me, &library) {
        return Err(refused());
    }
    if !library.path.starts_with(&server.home.photos) {
        return Err(Fail::bad("A Sent Home folder is named after its account."));
    }
    let name = renamed.name.trim().to_string();
    if !plain(&name) || (library.path.parent() == Some(server.home.photos.as_path()) && year(&name)) {
        return Err(Fail::bad("A folder's name is one plain name."));
    }
    let home = server.clone();
    server
        .home
        .ask(move |catalog| {
            let renamed = catalog.rename_library_folder(id, &name);
            home.home.set_found(found(&home));
            home.shelve(None, catalog);
            renamed
        })
        .await?
        .map_err(|err| Fail(StatusCode::CONFLICT, format!("Could not rename it: {err}.")))?;
    Ok(Json(json!({ "id": id, "name": renamed.name.trim() })))
}

#[derive(Serialize, Deserialize, Default)]
pub struct Kept {
    rating: u8,
    flag: String,
    edits: Option<String>,

    albums: Vec<String>,
    pub author: Option<String>,

    #[serde(default)]
    photo: i64,

    #[serde(default)]
    caption: Option<String>,

    #[serde(default)]
    chapters: Vec<String>,

    #[serde(default)]
    label: numa_io::catalog::Label,
    #[serde(default)]
    info: numa_io::catalog::Info,

    #[serde(default)]
    time: String,
}

pub fn keep(catalog: &Catalog, photo: &Photo, author: Option<String>) -> Kept {
    let names = catalog.albums_of(&[photo.id]).unwrap_or_default().remove(&photo.id).unwrap_or_default();
    let albums = catalog
        .albums()
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, name)| names.contains(name))
        .map(|(key, _)| key)
        .collect();
    let edits = catalog.edits_json(photo.id).ok().flatten();
    let caption = catalog.caption(photo.id).ok().flatten();
    let chapters = catalog.chapters_of(photo.id).unwrap_or_default();
    let info = catalog.info(photo.id).unwrap_or_default();
    let time = numa_io::catalog::SetTime::text(catalog.time_of(photo.id).ok().flatten().as_ref());
    Kept {
        rating: photo.rating,
        flag: crate::photos::flag_name(photo.flag).into(),
        edits,
        albums,
        author,
        photo: photo.id,
        caption,
        chapters,
        label: photo.label,
        info,
        time,
    }
}

impl Kept {

    fn without_edits(self) -> Self {
        Kept { edits: None, ..self }
    }

    fn onto_twin(self, label: numa_io::catalog::Label, info: numa_io::catalog::Info) -> Self {
        let label = if self.label == numa_io::catalog::Label::None { label } else { self.label };
        let info = if self.info.is_empty() { info } else { self.info.clone() };
        Kept { label, info, ..self.without_edits() }
    }
}

pub static KEEPING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub async fn keep_jpegs(server: Arc<Server>, raws: Vec<(Library, Photo)>) {
    for (library, raw) in raws {
        let _one = server.renders.acquire().await;
        let working = server.clone();
        let name = raw.path.display().to_string();
        let done = tokio::task::spawn_blocking(move || keep_jpeg(&working, library, raw)).await;
        match done {
            Ok(Err(err)) => log::warn!("{name}: not kept as a JPEG: {err}"),
            Err(err) => log::warn!("{name}: not kept as a JPEG: {err}"),
            Ok(Ok(())) => log::info!("{name}: kept as a JPEG, the raw in the trash"),
        }
        KEEPING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

fn keep_jpeg(server: &Arc<Server>, library: Library, raw: Photo) -> Result<(), String> {
    let path = within(&library, &raw.path);
    let author = server.store.author(library.id, &path);
    let held = raw.clone();
    let kept = server.home.blocking(move |catalog| keep(catalog, &held, author)).ok_or("the catalog did not answer")?;
    let twins: Vec<Photo> = server
        .home
        .with_twins(&[raw.id])
        .into_iter()
        .filter(|id| *id != raw.id)
        .filter_map(|id| server.home.any_photo(id))
        .collect();
    let camera = twins.iter().find(|twin| {
        matches!(
            twin.path.extension().and_then(|ext| ext.to_str()).map(str::to_ascii_lowercase).as_deref(),
            Some("jpg" | "jpeg")
        )
    });
    if let (Some(twin), None) = (camera, kept.edits.as_ref()) {

        let (id, at) = (twin.id, twin.path.clone());
        server.home.blocking(move |catalog| {
            let given = kept.onto_twin(catalog.label(id).unwrap_or_default(), catalog.info(id).unwrap_or_default());
            give(catalog, id, &at, &given)
        });
        server.store.touch(id);
        trash(server, vec![(library, raw)]);
        return Ok(());
    }
    let edits = match &kept.edits {
        Some(edits) => edits.clone(),
        None => serde_json::to_string(&numa_core::document::Document::new(raw.path.to_string_lossy().into_owned()))
            .map_err(|err| err.to_string())?,
    };
    let image = numa_io::thumbs::render(&raw.path, u32::MAX, &edits)?;

    let made = free(raw.path.with_extension("jpg"));
    let settings = numa_io::export::ExportSettings { quality: 95, ..Default::default() };
    numa_io::export::save(&image, &made, &settings, Some(&raw.path))?;
    let mut gone = vec![(library.clone(), raw)];
    gone.extend(twins.into_iter().map(|twin| (library.clone(), twin)));
    trash(server, gone);
    land(server, vec![(library, made, kept.without_edits())]);
    Ok(())
}

pub fn give(catalog: &Catalog, id: i64, path: &FilePath, kept: &Kept) {
    let _ = catalog.set_rating(id, kept.rating);
    if let Ok(flag) = crate::photos::flag_from(&kept.flag) {
        let _ = catalog.set_flag(id, flag);
    }
    if let Some(mut document) =
        kept.edits.as_deref().and_then(|edits| serde_json::from_str::<numa_core::document::Document>(edits).ok())
    {
        document.source.path = path.to_string_lossy().into_owned();
        document.moment = None;
        let _ = catalog.save_edits(id, &document);
    }
    for key in &kept.albums {
        let _ = catalog.set_in_album(key, &[id], true);
    }
    if let Some(caption) = &kept.caption {
        let _ = catalog.set_caption(id, caption);
    }

    let _ = catalog.set_label(id, kept.label);
    let _ = catalog.set_info(id, &kept.info);
    if let Some(time) = numa_io::catalog::SetTime::parse(&kept.time) {
        let _ = catalog.set_time(&[id], time.seconds, Some(time.zone.as_deref().unwrap_or_default()));
    }

    for key in &kept.chapters {
        if let Ok(Some(chapter)) = catalog.chapter(key) {
            let _ = catalog.put_in_chapter(&chapter.album, Some(key), &[id]);
        }
    }
}

pub fn free(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|ext| format!(".{}", ext.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| path.with_file_name(format!("{stem} {n}{ext}"))).find(|path| !path.exists()).expect("a free name")
}

pub fn move_file(from: &FilePath, to: &FilePath) -> std::io::Result<()> {
    move_with(from, to, |from, to| std::fs::rename(from, to), sync_file_and_folder)
}

fn sync_file_and_folder(path: &FilePath) -> std::io::Result<()> {
    std::fs::File::open(path)?.sync_all()?;
    match path.parent() {
        Some(parent) => std::fs::File::open(parent)?.sync_all(),
        None => Ok(()),
    }
}

fn move_with(
    from: &FilePath,
    to: &FilePath,
    rename: impl FnOnce(&FilePath, &FilePath) -> std::io::Result<()>,
    sync: impl FnOnce(&FilePath) -> std::io::Result<()>,
) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if rename(from, to).is_ok() {
        return Ok(());
    }
    let copied = std::fs::copy(from, to)?;
    if let Ok(modified) = std::fs::metadata(from).and_then(|meta| meta.modified()) {
        let _ = std::fs::File::options().write(true).open(to).and_then(|file| file.set_modified(modified));
    }
    let checked = sync(to).and_then(|()| {
        if copied == std::fs::metadata(from)?.len() && copied == std::fs::metadata(to)?.len() {
            Ok(())
        } else {
            Err(std::io::Error::other("the copy came out short"))
        }
    });
    if let Err(err) = checked {
        let _ = std::fs::remove_file(to);
        return Err(err);
    }
    std::fs::remove_file(from)
}

fn trash_dir(library: &Library) -> PathBuf {
    library.path.join(numa_io::catalog::LIBRARY_DIR).join("trash")
}

fn in_trash(library: &Library, row: &crate::store::Trashed) -> PathBuf {
    let name = FilePath::new(&row.path).file_name().map(|name| name.to_os_string()).unwrap_or_default();
    trash_dir(library).join(row.id.to_string()).join(name)
}

pub fn trash(server: &Arc<Server>, photos: Vec<(Library, Photo)>) -> usize {
    let authors = server.store.authors();
    let mut libraries = HashSet::new();
    let mut done = 0;
    for (library, photo) in photos {
        let path = within(&library, &photo.path);
        let author = authors.get(&(library.id, path.clone())).cloned();
        let held = photo.clone();
        let Some(kept) = server.home.blocking(move |catalog| keep(catalog, &held, author)) else { continue };
        let Ok(row) = server.store.trash(library.id, &path, &serde_json::to_string(&kept).unwrap_or_default()) else {
            continue;
        };
        let row =
            crate::store::Trashed { id: row, library: library.id, path: path.clone(), kept: String::new(), at: 0 };
        if let Err(err) = move_file(&photo.path, &in_trash(&library, &row)) {
            log::warn!("{}: {err}", photo.path.display());
            server.store.untrash(row.id);
            continue;
        }
        let _ = server.store.set_author(library.id, &path, None);
        server.home.blocking(move |catalog| catalog.remove_photo(photo.id));
        libraries.insert(library.id);
        done += 1;
    }
    shelve(server, libraries);
    done
}

pub fn shelve(server: &Arc<Server>, libraries: HashSet<i64>) {
    let home = server.clone();
    server.home.blocking(move |catalog| libraries.into_iter().for_each(|id| home.shelve(Some(id), catalog)));
}

pub fn empty_old(server: &Server) -> usize {
    let libraries = server.home.all_libraries();
    let mut emptied = 0;
    for row in server.store.trashed().into_iter().filter(|row| now() - row.at > KEEP_DAYS * 86_400) {
        if let Some(library) = libraries.iter().find(|library| library.id == row.library) {
            let file = in_trash(library, &row);
            if file.exists() && std::fs::remove_file(&file).is_err() {
                continue;
            }
            let _ = file.parent().map(std::fs::remove_dir);
        }
        server.store.untrash(row.id);
        emptied += 1;
    }
    for (id, folder, _) in server.store.dropped().into_iter().filter(|(_, _, at)| now() - at > KEEP_DAYS * 86_400) {
        let place = library_trash(server, id, &folder);
        if place.exists() && std::fs::remove_dir_all(&place).is_err() {
            continue;
        }
        let _ = place.parent().map(std::fs::remove_dir);
        server.store.undrop(id);
        emptied += 1;
    }
    emptied
}

fn its_trash(server: &Server, me: &Account) -> Vec<(Library, crate::store::Trashed)> {
    let libraries: Vec<Library> =
        server.home.libraries(me).into_iter().filter(|library| may_manage(server, me, library)).collect();
    server
        .store
        .trashed()
        .into_iter()
        .filter_map(|row| Some((libraries.iter().find(|library| library.id == row.library)?.clone(), row)))
        .collect()
}

pub async fn list(State(server): State<Arc<Server>>, Signed(me): Signed) -> Json<Vec<Value>> {
    let rows = its_trash(&server, &me).into_iter().map(|(library, row)| {
        let name = FilePath::new(&row.path).file_name().map(|name| name.to_string_lossy().into_owned());
        let left = (KEEP_DAYS - (now() - row.at) / 86_400).max(0);
        json!({ "id": row.id, "library": library.id, "name": name, "path": row.path, "at": row.at, "left": left })
    });
    Json(rows.collect())
}

pub async fn embedded(server: &Server, path: PathBuf, edge: u32) -> Result<Response, Fail> {
    let _turn = server.decodes.acquire().await.map_err(Fail::internal)?;
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let image = match numa_io::video::is_video(&path) {
            true => crate::video::placeholder(&path, edge),
            false => numa_io::raw::load_thumbnail(&path, edge)?,
        };
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .map_err(|err| err.to_string())?;
        Ok(bytes)
    })
    .await
    .map_err(Fail::internal)?
    .map_err(Fail::unreadable)?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=3600")], bytes)
        .into_response())
}

pub async fn thumb(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
) -> Result<Response, Fail> {
    let (library, row) = its_trash(&server, &me)
        .into_iter()
        .find(|(_, row)| row.id == id)
        .ok_or_else(|| Fail(StatusCode::NOT_FOUND, "That is not in the trash.".into()))?;
    embedded(&server, in_trash(&library, &row), 320).await
}

#[derive(Deserialize)]
pub struct Ids {
    pub ids: Vec<i64>,
}

pub async fn restore(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Ids>,
) -> Result<Json<Value>, Fail> {
    let rows: Vec<(Library, crate::store::Trashed)> =
        its_trash(&server, &me).into_iter().filter(|(_, row)| asked.ids.contains(&row.id)).collect();
    let working = server.clone();
    let restored = tokio::task::spawn_blocking(move || put_back(&working, rows)).await.map_err(Fail::internal)?;
    Ok(Json(json!({ "restored": restored.len() })))
}

#[derive(Deserialize)]
pub struct Paths {
    paths: Vec<String>,
}

pub async fn restore_paths(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
    Json(asked): Json<Paths>,
) -> Result<Json<Value>, Fail> {
    let mut rows: Vec<(Library, crate::store::Trashed)> = Vec::new();
    for (library, row) in its_trash(&server, &me) {
        if library.id == id && asked.paths.contains(&row.path) && !rows.iter().any(|(_, taken)| taken.path == row.path)
        {
            rows.push((library, row));
        }
    }
    let working = server.clone();
    let back = tokio::task::spawn_blocking(move || put_back(&working, rows)).await.map_err(Fail::internal)?;
    let photos: Vec<Value> = back.into_iter().map(|(id, path)| json!({ "id": id, "path": path })).collect();
    Ok(Json(json!({ "restored": photos.len(), "photos": photos })))
}

fn put_back(server: &Arc<Server>, rows: Vec<(Library, crate::store::Trashed)>) -> Vec<(i64, String)> {
    let mut back = Vec::new();
    for (library, row) in rows {
        let to = free(library.path.join(&row.path));
        let from = in_trash(&library, &row);
        if let Err(err) = move_file(&from, &to) {
            log::warn!("{}: {err}", from.display());
            continue;
        }
        let _ = from.parent().map(std::fs::remove_dir);
        server.store.untrash(row.id);
        back.push((library, to, serde_json::from_str::<Kept>(&row.kept).unwrap_or_default()));
    }
    let landed: Vec<(Library, PathBuf)> = back.iter().map(|(library, to, _)| (library.clone(), to.clone())).collect();
    land(server, back);
    landed.into_iter().filter_map(|(library, to)| Some((server.home.at(&to)?, within(&library, &to)))).collect()
}

pub fn move_photos(
    server: &Arc<Server>,
    photos: Vec<(Library, Photo)>,
    target: &Library,
    to: impl Fn(&Library, &Photo) -> PathBuf,
) -> usize {
    let authors = server.store.authors();
    let mut landed = Vec::new();
    let mut left = HashSet::new();
    for (library, photo) in photos {
        let Some(name) = photo.path.file_name() else { continue };
        let folder = to(&library, &photo);
        if photo.path.parent() == Some(folder.as_path()) {
            continue;
        }
        let to = free(folder.join(name));
        let path = within(&library, &photo.path);
        let author = authors.get(&(library.id, path.clone())).cloned();
        let held = photo.clone();
        let Some(kept) = server.home.blocking(move |catalog| keep(catalog, &held, author)) else { continue };
        if let Err(err) = move_file(&photo.path, &to) {
            log::warn!("{}: {err}", photo.path.display());
            continue;
        }
        let _ = server.store.set_author(library.id, &path, None);

        if library.id != target.id {
            let id = photo.id;
            server.home.blocking(move |catalog| catalog.remove_photo(id));
            left.insert(library.id);
        }
        landed.push((target.clone(), to, kept));
    }
    shelve(server, left);
    land(server, landed)
}

fn archive(server: &Server, me: &Account, ids: &[i64]) -> Result<Vec<Library>, Fail> {
    admin(me)?;
    if ids.is_empty() {
        return Err(Fail::bad("Choose a folder first."));
    }
    let libraries = server.home.libraries(me);
    ids.iter()
        .map(|id| {
            let library = libraries
                .iter()
                .find(|library| library.id == *id)
                .cloned()
                .ok_or_else(|| Fail(StatusCode::NOT_FOUND, "There is no such folder.".into()))?;
            match library.path.starts_with(&server.home.photos) {
                true => Ok(library),
                false => Err(Fail::bad(
                    "A Sent Home folder belongs to its account; it is not left out, deleted or combined.",
                )),
            }
        })
        .collect()
}

pub async fn remove_libraries(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Ids>,
) -> Result<Json<Value>, Fail> {
    let libraries = archive(&server, &me, &asked.ids)?;
    for library in &libraries {
        server.store.leave_out(&relative(&server, &library.path), true).map_err(Fail::internal)?;
    }
    let working = server.clone();
    tokio::task::spawn_blocking(move || reshelve(&working)).await.map_err(Fail::internal)?;
    Ok(Json(json!({ "removed": libraries.len() })))
}

fn library_trash(server: &Server, id: i64, folder: &str) -> PathBuf {
    let name = FilePath::new(folder).file_name().map(|name| name.to_os_string()).unwrap_or_default();
    server.home.photos.join(".trash").join(id.to_string()).join(name)
}

fn drop_folder(server: &Server, library: &Library) -> Result<(), String> {
    let folder = relative(server, &library.path);
    let id = server.store.drop_library(&folder)?;
    let to = library_trash(server, id, &folder);
    if let Err(err) =
        to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::rename(&library.path, &to))
    {
        server.store.undrop(id);
        return Err(format!("{}: {err}", library.path.display()));
    }
    if let Some(year) = library.path.parent().filter(|parent| *parent != server.home.photos) {
        let _ = std::fs::remove_dir(year);
    }
    Ok(())
}

pub async fn delete_libraries(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Ids>,
) -> Result<Json<Value>, Fail> {
    let libraries = archive(&server, &me, &asked.ids)?;
    let working = server.clone();
    let trashed = tokio::task::spawn_blocking(move || {
        let done = libraries
            .iter()
            .filter(|library| drop_folder(&working, library).map_err(|err| log::warn!("{err}")).is_ok())
            .count();
        reshelve(&working);
        done
    })
    .await
    .map_err(Fail::internal)?;
    Ok(Json(json!({ "trashed": trashed })))
}

fn files_under(dir: &FilePath) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()) {
        if path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')) {
            continue;
        }
        match path.is_dir() {
            true => files.extend(files_under(&path)),
            false => files.push(path),
        }
    }
    files
}

#[derive(Deserialize)]
pub struct Combined {
    ids: Vec<i64>,
    into: i64,
}

pub async fn combine(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Combined>,
) -> Result<Json<Value>, Fail> {
    let target = archive(&server, &me, &[asked.into])?.remove(0);
    let ids: Vec<i64> = asked.ids.into_iter().filter(|id| *id != target.id).collect();
    let from = archive(&server, &me, &ids)?;
    let working = server.clone();
    let moved = tokio::task::spawn_blocking(move || {
        let server = working;
        let mut moved = 0;
        for library in from {
            let photos = server.home.files(library.id).into_iter().map(|photo| (library.clone(), photo)).collect();
            moved += move_photos(&server, photos, &target, |library, photo| {
                target.path.join(
                    photo
                        .path
                        .parent()
                        .and_then(|dir| dir.strip_prefix(&library.path).ok())
                        .unwrap_or(FilePath::new("")),
                )
            });
            let removed = server.store.removed(library.id);
            for file in files_under(&library.path) {
                let path = within(&library, &file);
                let to = free(target.path.join(&path));
                match move_file(&file, &to) {
                    Ok(()) if removed.contains(&path) => drop(server.store.remove(target.id, &within(&target, &to))),
                    Ok(()) => {}
                    Err(err) => log::warn!("{}: {err}", file.display()),
                }
            }
            if let Err(err) = drop_folder(&server, &library) {
                log::warn!("{err}");
            }
        }
        reshelve(&server);
        crate::jobs::rescan(&server, target.clone());
        shelve(&server, HashSet::from([target.id]));
        server.jobs.nudge();
        moved
    })
    .await
    .map_err(Fail::internal)?;
    Ok(Json(json!({ "moved": moved })))
}

pub async fn dropped(State(server): State<Arc<Server>>, Signed(me): Signed) -> Result<Json<Vec<Value>>, Fail> {
    admin(&me)?;
    let rows = server.store.dropped().into_iter().map(|(id, folder, at)| {
        let name = FilePath::new(&folder).file_name().map(|name| name.to_string_lossy().into_owned());
        json!({ "id": id, "name": name, "folder": folder, "at": at, "left": (KEEP_DAYS - (now() - at) / 86_400).max(0) })
    });
    Ok(Json(rows.collect()))
}

pub async fn undrop(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Ids>,
) -> Result<Json<Value>, Fail> {
    admin(&me)?;
    let rows: Vec<(i64, String, i64)> =
        server.store.dropped().into_iter().filter(|(id, ..)| asked.ids.contains(id)).collect();
    let working = server.clone();
    let restored = tokio::task::spawn_blocking(move || {
        let server = working;
        let mut back = 0;
        for (id, folder, _) in rows {
            let to = server.home.photos.join(&folder);
            let from = library_trash(&server, id, &folder);
            if to.exists() {
                log::warn!("{}: a folder of that name is there again", to.display());
                continue;
            }
            if let Err(err) =
                to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::rename(&from, &to))
            {
                log::warn!("{}: {err}", from.display());
                continue;
            }
            let _ = from.parent().map(std::fs::remove_dir);
            server.store.undrop(id);
            let _ = server.store.leave_out(&folder, false);
            back += usize::from(take_in(&server, to).is_ok());
        }
        back
    })
    .await
    .map_err(Fail::internal)?;
    Ok(Json(json!({ "restored": restored })))
}

pub fn land(server: &Arc<Server>, landed: Vec<(Library, PathBuf, Kept)>) -> usize {
    let mut libraries: Vec<Library> = landed.iter().map(|(library, ..)| library.clone()).collect();
    libraries.sort_by_key(|library| library.id);
    libraries.dedup_by_key(|library| library.id);
    for library in &libraries {
        crate::jobs::rescan(server, library.clone());
    }
    let mut given = 0;
    for (library, path, kept) in landed {
        let Some(id) = server.home.at(&path) else { continue };
        if let Some(author) = &kept.author {
            let _ = server.store.set_author(library.id, &within(&library, &path), Some(author));
        }
        server.home.blocking(move |catalog| give(catalog, id, &path, &kept));
        server.store.touch(id);
        given += 1;
    }
    shelve(server, libraries.into_iter().map(|library| library.id).collect());
    server.jobs.nudge();
    given
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_twin_keeps_its_own_label_and_info_under_an_unlabelled_raw() {
        use numa_io::catalog::{Info, Label};
        let raw: Kept =
            serde_json::from_value(json!({ "rating": 3, "flag": "none", "edits": null, "albums": [] })).unwrap();
        let own = Info { title: "The JPEG's".into(), ..Info::default() };
        let given = raw.onto_twin(Label::Green, own.clone());
        assert_eq!((given.rating, given.label, given.info.title.as_str()), (3, Label::Green, "The JPEG's"));
        let labelled = Kept { label: Label::Red, info: Info { title: "The raw's".into(), ..Info::default() }, ..given };
        let given = labelled.onto_twin(Label::Green, own);
        assert_eq!((given.label, given.info.title.as_str()), (Label::Red, "The raw's"));
    }

    #[test]
    fn a_taken_name_gets_a_number_and_a_move_lands() {
        let root = std::env::temp_dir().join(format!("numa-home-manage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.jpg"), b"one").unwrap();
        std::fs::write(root.join("b.jpg"), b"two").unwrap();
        let to = free(root.join("b.jpg"));
        assert_eq!(to, root.join("b 2.jpg"));
        move_file(&root.join("a.jpg"), &root.join("deeper/a.jpg")).unwrap();
        assert_eq!(std::fs::read(root.join("deeper/a.jpg")).unwrap(), b"one");
        assert!(!root.join("a.jpg").exists());
        assert!(plain("Holiday") && !plain(".numa") && !plain("a/b") && !plain(""));

        std::fs::create_dir_all(root.join(".numa")).unwrap();
        std::fs::write(root.join(".numa/catalog.db"), b"").unwrap();
        let mut files = files_under(&root);
        files.sort();
        assert_eq!(files, [root.join("b 2.jpg").with_file_name("b.jpg"), root.join("deeper/a.jpg")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_copy_that_cannot_be_checked_keeps_the_original() {
        let root = std::env::temp_dir().join(format!("numa-home-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (from, to) = (root.join("a.jpg"), root.join("b/a.jpg"));
        std::fs::write(&from, b"photograph").unwrap();
        let no_rename = |_: &FilePath, _: &FilePath| Err(std::io::Error::other("another disk"));
        let failed = move_with(&from, &to, no_rename, |_| Err(std::io::Error::other("no sync")));
        assert!(failed.is_err());
        assert_eq!(std::fs::read(&from).unwrap(), b"photograph", "the original stays");
        assert!(!to.exists(), "and no half copy");
        move_with(&from, &to, no_rename, sync_file_and_folder).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"photograph");
        assert!(!from.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
