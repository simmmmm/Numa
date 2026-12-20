use std::collections::HashSet;
use std::io::Write;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use numa_io::catalog::{library_of, Library, Photo};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Signed;
use crate::grants::Level;
use crate::manage::{self, within, Ids};
use crate::store::Account;
use crate::{Fail, Server};

pub(crate) fn chosen(
    server: &Server,
    me: &Account,
    ids: &[i64],
    twins: bool,
    manage: bool,
    need: Level,
) -> Result<Vec<(Library, Photo)>, Fail> {
    if ids.is_empty() {
        return Err(Fail::bad("Choose a photograph first."));
    }
    let ids = if twins { server.home.with_twins(ids) } else { ids.to_vec() };
    let mut photos = Vec::new();
    for id in ids {
        let photo = server.home.photo(me, id, need)?;
        let library =
            server.home.library(library_of(id)).ok_or_else(|| Fail::internal("a photograph without its folder"))?;
        if manage && !manage::may_manage(server, me, &library) {
            return Err(manage::refused());
        }
        photos.push((library, photo));
    }
    Ok(photos)
}

async fn blocking<R: Send + 'static>(
    server: &Arc<Server>,
    work: impl FnOnce(&Arc<Server>) -> R + Send + 'static,
) -> Result<R, Fail> {
    let server = server.clone();
    tokio::task::spawn_blocking(move || work(&server)).await.map_err(Fail::internal)
}

pub async fn remove(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Ids>,
) -> Result<Json<Value>, Fail> {
    let photos = chosen(&server, &me, &asked.ids, true, true, Level::Edit)?;
    let removed = blocking(&server, move |server| {
        let mut libraries = HashSet::new();
        for (library, photo) in &photos {
            if server.store.remove(library.id, &within(library, &photo.path)).is_ok() {
                let id = photo.id;
                server.home.blocking(move |catalog| catalog.remove_photo(id));
                libraries.insert(library.id);
            }
        }
        manage::shelve(server, libraries);
        photos.len()
    })
    .await?;
    Ok(Json(json!({ "removed": removed })))
}

pub async fn delete(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Ids>,
) -> Result<Json<Value>, Fail> {
    let photos = chosen(&server, &me, &asked.ids, true, true, Level::Edit)?;
    let trashed = blocking(&server, move |server| manage::trash(server, photos)).await?;
    Ok(Json(json!({ "trashed": trashed })))
}

pub async fn keep_jpeg(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Ids>,
) -> Result<Json<Value>, Fail> {
    let raws: Vec<_> = chosen(&server, &me, &asked.ids, false, true, Level::Edit)?
        .into_iter()
        .filter(|(_, photo)| numa_io::raw::is_raw(&photo.path))
        .collect();
    if raws.is_empty() {
        return Err(Fail::bad("None of these is a raw."));
    }
    let n = raws.len();
    manage::KEEPING.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
    tokio::spawn(manage::keep_jpegs(server.clone(), raws));
    Ok(Json(json!({ "raws": n })))
}

pub async fn keeping(Signed(_): Signed) -> Json<Value> {
    Json(json!({ "left": manage::KEEPING.load(std::sync::atomic::Ordering::Relaxed) }))
}

#[derive(Deserialize)]
pub struct Moved {
    ids: Vec<i64>,
    library: i64,

    dir: Option<String>,
}

pub async fn moved(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Moved>,
) -> Result<Json<Value>, Fail> {
    let photos = chosen(&server, &me, &asked.ids, true, true, Level::Edit)?;
    let target = server
        .home
        .libraries(&me)
        .into_iter()
        .find(|library| library.id == asked.library)
        .ok_or_else(|| Fail::bad("There is no such folder."))?;
    if !manage::may_manage(&server, &me, &target) {
        return Err(manage::refused());
    }
    let folder = target.path.join(crate::send::folder_in(asked.dir.as_deref().unwrap_or(""))?);
    let moved =
        blocking(&server, move |server| manage::move_photos(server, photos, &target, |_, _| folder.clone())).await?;
    Ok(Json(json!({ "moved": moved })))
}

#[derive(Deserialize)]
pub struct Album {
    ids: Vec<i64>,

    album: Option<String>,
    name: Option<String>,
    inside: bool,
}

pub async fn album(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Album>,
) -> Result<Json<Value>, Fail> {

    let empty = asked.ids.is_empty() && asked.album.is_none() && asked.name.is_some();
    let ids: Vec<i64> = match empty {
        true => Vec::new(),
        false => chosen(&server, &me, &asked.ids, false, false, Level::Edit)?
            .into_iter()
            .map(|(_, photo)| photo.id)
            .collect(),
    };
    if asked.album.as_deref().is_some_and(|key| !crate::shared::may_add(&server.store, &me, key)) {
        return Err(Fail(StatusCode::FORBIDDEN, "You may look at this album, not add to it.".into()));
    }
    let changed = ids.clone();
    let (asked_name_was_new, asked_inside) = (asked.album.is_none(), asked.inside);
    let key = server
        .home
        .ask(move |catalog| {
            let key = match (asked.album, asked.name) {
                (Some(key), _) => key,
                (None, Some(name)) => catalog.create_album(&name)?,
                (None, None) => return Err("Choose an album.".to_string()),
            };
            catalog.set_in_album(&key, &ids, asked.inside).map(|()| key)
        })
        .await?
        .map_err(Fail::bad)?;
    server.home.forget_albums();
    if asked_name_was_new {
        server.store.claim_album(&key, &me.name).map_err(Fail::internal)?;
    }
    if asked_inside {

        server.store.offer_to_album(&key, &server.home.with_twins(&changed));
    }

    let updated = changed.iter().map(|id| server.store.touch(*id)).max();
    Ok(Json(json!({ "album": key, "updated": updated })))
}

#[derive(Deserialize)]
pub struct Marks {
    ids: Vec<i64>,
    rating: Option<u8>,
    flag: Option<String>,

    label: Option<String>,
}

pub async fn marks(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Marks>,
) -> Result<Json<Value>, Fail> {
    let photos = chosen(&server, &me, &asked.ids, false, false, Level::Edit)?;
    let flag = asked.flag.as_deref().map(crate::photos::flag_from).transpose()?;
    let label = asked.label.as_deref().map(crate::photos::label_from).transpose()?;
    if asked.rating.is_some_and(|rating| rating > 5) {
        return Err(Fail::bad("A rating is 0 to 5 stars."));
    }
    let ids: Vec<i64> = photos.iter().map(|(_, photo)| photo.id).collect();
    let libraries: HashSet<i64> = photos.iter().map(|(library, _)| library.id).collect();
    let (changed, home) = (ids.clone(), server.clone());
    server
        .home
        .ask(move |catalog| {
            let rated = asked.rating.map_or(Ok(()), |rating| catalog.set_ratings(&changed, rating));
            let flagged = flag.map_or(Ok(()), |flag| catalog.set_flags(&changed, flag));
            let labelled = label.map_or(Ok(()), |label| catalog.set_labels(&changed, label));
            libraries.into_iter().for_each(|id| home.shelve(Some(id), catalog));
            rated.and(flagged).and(labelled)
        })
        .await?
        .map_err(Fail::internal)?;
    let updated = ids.iter().map(|id| server.store.touch(*id)).max();
    server.jobs.nudge();
    Ok(Json(json!({ "updated": updated })))
}

#[derive(Deserialize)]
pub struct Time {
    ids: Vec<i64>,

    set: Option<i64>,

    shift: Option<i64>,

    zone: Option<String>,

    #[serde(default)]
    reset: bool,
}

pub async fn time(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Time>,
) -> Result<Json<Value>, Fail> {
    let photos = chosen(&server, &me, &asked.ids, false, false, Level::Edit)?;
    let ids: Vec<i64> = photos.iter().map(|(_, photo)| photo.id).collect();
    let libraries: HashSet<i64> = photos.iter().map(|(library, _)| library.id).collect();
    let (changed, home) = (ids.clone(), server.clone());
    server
        .home
        .ask(move |catalog| {
            let done = match (asked.set, asked.shift, asked.reset) {
                (_, _, true) => catalog.reset_time(&changed),
                (Some(seconds), None, false) => catalog.set_time(&changed, seconds, asked.zone.as_deref()),
                (None, Some(seconds), false) => catalog.shift_time(&changed, seconds, asked.zone.as_deref()),
                _ => Err("Say a time to set, an amount to shift by, or reset.".to_string()),
            };
            libraries.into_iter().for_each(|id| home.shelve(Some(id), catalog));
            done
        })
        .await?
        .map_err(Fail::bad)?;
    let updated = ids.iter().map(|id| server.store.touch(*id)).max();
    Ok(Json(json!({ "updated": updated })))
}

#[derive(Deserialize)]
pub struct By {
    ids: Vec<i64>,

    account: Option<String>,
}

pub async fn by(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<By>,
) -> Result<StatusCode, Fail> {
    let photos = chosen(&server, &me, &asked.ids, true, false, Level::Edit)?;
    let account = match asked.account.as_deref() {
        Some(name) => Some(server.store.account(name).ok_or_else(|| Fail::bad("There is no such account."))?.0),
        None => None,
    };
    for (library, photo) in photos {
        server
            .store
            .set_author(library.id, &within(&library, &photo.path), account.as_deref())
            .map_err(Fail::internal)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Listed {

    ids: String,

    #[serde(rename = "as")]
    kind: Option<String>,

    edge: Option<u32>,
}

pub async fn zip(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Query(listed): Query<Listed>,
) -> Result<Response, Fail> {
    let ids: Vec<i64> = listed.ids.split(',').filter_map(|id| id.trim().parse().ok()).collect();

    let jpeg = listed.kind.as_deref() == Some("jpeg");
    let photos = chosen(&server, &me, &ids, false, false, if jpeg { Level::View } else { Level::Edit })?;
    if jpeg {
        return jpegs(server, photos, listed.edge.map_or(u32::MAX, |edge| edge.clamp(256, 8192))).await;
    }
    let scratch = server.data.join("tmp").join(format!(
        "zip-{}-{}.zip",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos())
    ));
    let file = tokio::task::spawn_blocking(move || -> Result<std::fs::File, String> {
        std::fs::create_dir_all(scratch.parent().unwrap_or(&scratch)).map_err(|err| err.to_string())?;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&scratch).map_err(|err| err.to_string())?);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(true);
        let made = (|| -> Result<std::fs::File, String> {
            for (library, photo) in &photos {
                zip.start_file(format!("{}/{}", library.label(), within(library, &photo.path)), options)
                    .map_err(|err| err.to_string())?;
                let mut file =
                    std::fs::File::open(&photo.path).map_err(|err| format!("{}: {err}", photo.path.display()))?;
                std::io::copy(&mut file, &mut zip).map_err(|err| err.to_string())?;
            }
            zip.finish().map_err(|err| err.to_string())?;
            std::fs::File::open(&scratch).map_err(|err| err.to_string())
        })();

        let _ = std::fs::remove_file(&scratch);
        made
    })
    .await
    .map_err(Fail::internal)?
    .map_err(|err| Fail(StatusCode::UNPROCESSABLE_ENTITY, format!("The zip could not be made: {err}")))?;
    let length = file.metadata().map(|meta| meta.len()).ok();
    let mut response =
        Body::from_stream(tokio_util::io::ReaderStream::new(tokio::fs::File::from_std(file))).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    headers.insert(header::CONTENT_DISPOSITION, crate::photos::attachment("Numa Home.zip"));
    if let Some(length) = length {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    }
    Ok(response)
}

async fn jpegs(server: Arc<Server>, photos: Vec<(Library, Photo)>, edge: u32) -> Result<Response, Fail> {
    let mut names = HashSet::new();
    let mut named = Vec::with_capacity(photos.len());
    for (library, photo) in photos {
        let base =
            std::path::Path::new(&format!("{}/{}", library.label(), within(&library, &photo.path))).with_extension("");

        let mut name = format!("{}.jpg", base.display());
        for at in 2.. {
            if names.insert(name.clone()) {
                break;
            }
            name = format!("{} {at}.jpg", base.display());
        }
        named.push((name, photo));
    }
    streamed(server, Zipped { photos: named, edge, ..Zipped::default() }, "Numa Home.zip").await
}

#[derive(Default)]
pub(crate) struct Zipped {
    pub folders: Vec<String>,
    pub texts: Vec<(String, String)>,
    pub photos: Vec<(String, Photo)>,

    pub edge: u32,
}

pub(crate) async fn streamed(server: Arc<Server>, zipped: Zipped, file_name: &str) -> Result<Response, Fail> {
    let mut stacks = Vec::with_capacity(zipped.photos.len());
    for (_, photo) in &zipped.photos {
        stacks.push(match crate::photos::edits(&server, photo).await? {
            Some(edits) => edits,
            None => {
                serde_json::to_string(&numa_core::document::Document::new(photo.path.to_string_lossy().into_owned()))
                    .map_err(Fail::internal)?
            }
        });
    }
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let runtime = tokio::runtime::Handle::current();
    let scratch = server.data.join("tmp");
    let settings = crate::photos::jpeg_settings(&server);

    let ids: Vec<i64> = zipped.photos.iter().map(|(_, photo)| photo.id).collect();
    let mut times = server.home.ask(move |catalog| catalog.times_of(&ids).unwrap_or_default()).await?.into_iter();
    let times: Vec<_> = zipped.photos.iter().map(|_| times.next().flatten()).collect();
    tokio::task::spawn_blocking(move || {
        let mut zip = zip::ZipWriter::new_stream(std::io::BufWriter::with_capacity(1 << 20, Pipe(tx)));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for folder in &zipped.folders {
            if zip.add_directory(folder.as_str(), options).is_err() {
                return;
            }
        }
        for (name, text) in &zipped.texts {
            if zip.start_file(name.as_str(), options).is_err() || zip.write_all(text.as_bytes()).is_err() {
                return;
            }
        }
        let mut left_out = Vec::new();
        for (((name, photo), edits), time) in zipped.photos.iter().zip(&stacks).zip(times) {
            let developed = runtime
                .block_on(server.renders.acquire())
                .map_err(|err| err.to_string())
                .and_then(|_turn| crate::photos::develop(photo, zipped.edge, edits, &scratch, &settings, time));
            match developed {
                Ok(bytes) => {
                    if zip.start_file(name.as_str(), options).is_err() || zip.write_all(&bytes).is_err() {
                        return;
                    }
                }
                Err(why) => left_out.push(format!("{name}: {why}")),
            }
        }
        if !left_out.is_empty() && zip.start_file("Left Out.txt", options).is_ok() {
            let _ = zip.write_all(format!("Numa could not develop these:\n\n{}\n", left_out.join("\n")).as_bytes());
        }
        let _ = zip.finish();
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|chunk| (chunk, rx)) });
    let mut response = Body::from_stream(stream).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    headers.insert(header::CONTENT_DISPOSITION, crate::photos::attachment(file_name));
    Ok(response)
}

struct Pipe(tokio::sync::mpsc::Sender<Result<Vec<u8>, std::io::Error>>);

impl Write for Pipe {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.blocking_send(Ok(bytes.to_vec())).map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
