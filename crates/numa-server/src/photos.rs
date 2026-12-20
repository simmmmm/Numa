use std::path::Path as FilePath;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use numa_io::catalog::{library_of, Flag, Info, Label, Photo};
use numa_io::thumbs;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Signed;
use crate::grants::Level;
use crate::home::when;
use crate::{Fail, Server};

pub async fn detail(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Fail> {
    let photo = server.home.photo(&me, id, Level::View)?;
    let path = photo.path.clone();
    let video = numa_io::video::is_video(&path);

    let (summary, spot) = if video {
        (None, None)
    } else {
        let (server, photo) = (server.clone(), photo.clone());
        tokio::task::spawn_blocking(move || (numa_io::raw::summary(&path), crate::map::spot_of(&server, &photo)))
            .await
            .map_err(Fail::internal)?
    };
    let (people, albums, caption, info) = server
        .home
        .ask(move |catalog| {
            let people = catalog.people(library_of(id)).unwrap_or_default();
            let people: Vec<String> =
                people.into_iter().filter(|(_, ids)| ids.contains(&id)).map(|(name, _)| name).collect();
            let albums = catalog.albums_of(&[id]).unwrap_or_default().remove(&id).unwrap_or_default();
            (people, albums, catalog.caption(id).ok().flatten(), catalog.info(id).unwrap_or_default())
        })
        .await?;

    let library: Vec<_> = server.home.library(library_of(id)).into_iter().collect();
    let by = crate::by::owners(&server, &library).await?.remove(&id);
    let chosen = library
        .first()
        .is_some_and(|library| server.store.author(library.id, &crate::manage::within(library, &photo.path)).is_some());
    let summary = summary.as_ref();

    let exposure: Vec<String> = [
        summary.and_then(|summary| summary.shutter_text()),
        summary.and_then(|summary| summary.aperture).map(|aperture| format!("f/{aperture:.1}")),
        summary.and_then(|summary| summary.iso).map(|iso| format!("ISO {iso}")),
        summary.and_then(|summary| summary.focal_length).map(|focal| format!("{focal:.0} mm")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let size =
        summary.map(|summary| summary.sensor).filter(|(w, h)| *w > 0 && *h > 0).map(|(w, h)| format!("{w} × {h}"));
    let film = video.then(|| numa_io::video::probe(&photo.path)).flatten();
    let mut said = json!({
        "id": id,
        "video": video.then(|| json!({ "seconds": film.and_then(|film| film.seconds), "size": film.and_then(|film| film.size).map(|(w, h)| format!("{w} × {h}")), "type": numa_io::video::content_type(&photo.path) })),
        "live": server.home.hold_of(id).is_some(),
        "name": photo.path.file_name().map(|name| name.to_string_lossy()),
        "taken": when(&photo),
        "camera": summary.and_then(|summary| summary.camera.clone()),
        "lens": summary.and_then(|summary| summary.lens.clone()),
        "exposure": (!exposure.is_empty()).then(|| exposure.join(" · ")),
        "size": size,
        "people": people,
        "albums": albums,

        "caption": caption,
        "rating": photo.rating,
        "flag": flag_name(photo.flag),

        "label": photo.label.name(),
        "info": info,
        "edited": photo.edited,
        "library": library_of(id),
        "by": by,
        "chosen": chosen,
        "sharpness": sharpness(&server, &photo),
        "measured": photo.sharpness.is_some(),

        "level": me.sight.level(id),
    });
    if let Some((w, h)) = film.and_then(|film| film.size) {
        said["size"] = json!(format!("{w} × {h}"));
    }

    let clock = server.home.ask(move |catalog| catalog.clock_of(id)).await?;
    if let Some(clock) = clock.filter(|clock| clock.adjusted) {
        said["adjusted"] = json!(true);
        said["zone"] = json!(clock.zone);
        said["file_taken"] = json!(clock.own);
    }
    said.as_object_mut().expect("an object").extend(crate::map::said(spot).as_object().cloned().unwrap_or_default());
    Ok(Json(said))
}

fn sharpness(server: &Server, photo: &Photo) -> Option<String> {
    let scale = crate::tidy::scale(server, library_of(photo.id));
    numa_io::notes::issues(photo, &scale).into_iter().find(|said| said.starts_with("soft"))
}

pub async fn sharpness_now(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Fail> {
    let mut photo = server.home.photo(&me, id, Level::View)?;
    if photo.sharpness.is_none() {
        let _turn = server.decodes.acquire().await.map_err(Fail::internal)?;
        let path = photo.path.clone();
        let (frame, faces, face_sharpness, _) =
            tokio::task::spawn_blocking(move || numa_io::analysis::measure_photo(&path))
                .await
                .map_err(Fail::internal)?
                .map_err(Fail::unreadable)?;

        photo.sharpness = Some(frame.sharpness);
        photo.blown = Some(frame.blown);
        photo.brightness = Some(frame.brightness);
        photo.contrast = Some(frame.contrast);
        photo.exposure = (frame.exposure > 0.0).then_some(frame.exposure);
        photo.focal35 = (frame.focal35 > 0.0).then_some(frame.focal35);
        photo.raw_clipped = frame.raw_clipped;
        photo.eyes_closed = frame.eyes_closed;
        photo.faces = faces;
        photo.face_sharpness = face_sharpness;
    }
    Ok(Json(json!({ "sharpness": sharpness(&server, &photo) })))
}

#[derive(Deserialize)]
pub struct Edge {
    edge: Option<u32>,

    v: Option<String>,
}

pub async fn thumb(
    state: State<Arc<Server>>,
    signed: Signed,
    id: Path<i64>,
    Query(asked): Query<Edge>,
    headers: HeaderMap,
) -> Result<Response, Fail> {
    let edge = match asked.edge.unwrap_or(256) {
        0..=320 => thumbs::LIBRARY_EDGE,
        _ => thumbs::STEPS[0],
    };
    picture(state, signed, id, edge, asked.v, headers, false).await
}

pub async fn preview(
    state: State<Arc<Server>>,
    signed: Signed,
    id: Path<i64>,
    Query(asked): Query<Edge>,
    headers: HeaderMap,
) -> Result<Response, Fail> {
    picture(state, signed, id, 2048, asked.v, headers, false).await
}

pub async fn cover(
    state: State<Arc<Server>>,
    signed: Signed,
    id: Path<i64>,
    Query(asked): Query<Edge>,
    headers: HeaderMap,
) -> Result<Response, Fail> {
    let edge = thumbs::cover_edge(asked.edge.unwrap_or(2048));
    picture(state, signed, id, edge, asked.v, headers, true).await
}

pub(crate) fn version(photo: &Photo) -> Option<String> {
    stamp(&photo.path, photo.mtime, photo.edited)
}

fn stamp(path: &FilePath, mtime: i64, edited: bool) -> Option<String> {
    (!edited && !numa_io::video::is_video(path)).then(|| fnv(&format!("{}\0{mtime}", path.display())).to_string())
}

fn caching(current: Option<&str>, asked: Option<&str>) -> &'static str {
    match (current, asked) {
        (Some(current), Some(asked)) if current == asked => "private, max-age=31536000, immutable",
        _ => "private, no-cache",
    }
}

pub(crate) async fn edits(server: &Server, photo: &Photo) -> Result<Option<String>, Fail> {
    if !photo.edited {
        return Ok(None);
    }
    let id = photo.id;
    server.home.ask(move |catalog| catalog.edits_json(id)).await?.map_err(Fail::internal)
}

async fn picture(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
    edge: u32,
    asked: Option<String>,
    headers: HeaderMap,
    develop: bool,
) -> Result<Response, Fail> {
    if me.sight.level(id) == Level::None && me.sight.blurred.contains(&id) {
        return blurred(&server, id).await;
    }
    let photo = server.home.photo(&me, id, Level::View)?;
    let caching = caching(version(&photo).as_deref(), asked.as_deref());

    let video = numa_io::video::is_video(&photo.path);
    let edge = match (video, edge <= thumbs::LIBRARY_EDGE) {
        (false, _) => edge,
        (true, true) => thumbs::LIBRARY_EDGE,
        (true, false) => thumbs::STEPS[0],
    };
    let edits = if video { None } else { edits(&server, &photo).await? };
    let edits = if develop && !video { thumbs::developed(&photo.path, edits) } else { edits };
    let tag = format!(
        "\"{:x}\"",
        fnv(&format!("{}\0{}\0{edge}\0{}", photo.path.display(), photo.mtime, edits.as_deref().unwrap_or("")))
    );
    if headers.get(header::IF_NONE_MATCH).is_some_and(|asked| asked.as_bytes() == tag.as_bytes()) {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag), (header::CACHE_CONTROL, caching.to_string())])
            .into_response());
    }
    let (kept, id) = (photo.aspect, photo.id);

    let near =
        (edge == thumbs::LIBRARY_EDGE).then(|| thumbs::in_cache(&photo.path, photo.mtime, edge, edits.as_deref()));
    let bytes = match &near {
        Some(near) => tokio::fs::read(near).await.ok(),
        None => None,
    };
    let near = near.filter(|_| bytes.is_none() && apart(&photo.path));
    let bytes = match bytes {
        Some(bytes) => Some(bytes),
        None => match thumbs::cached(&photo.path, photo.mtime, edge, edits.as_deref()) {
            Some(file) => tokio::fs::read(file).await.ok(),
            None => None,
        },
    };
    let bytes = match bytes {
        Some(bytes) => bytes,
        None => {
            let _turn = server.decodes.acquire().await.map_err(Fail::internal)?;
            tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
                let image = match video {
                    true => crate::video::poster(&photo.path, photo.mtime, edge)
                        .unwrap_or_else(|_| crate::video::placeholder(&photo.path, edge)),
                    false => thumbs::load(&photo.path, photo.mtime, edge, edits.as_deref())?,
                };

                if let Some(bytes) = thumbs::cached(&photo.path, photo.mtime, edge, edits.as_deref())
                    .and_then(|file| std::fs::read(file).ok())
                {
                    return Ok(bytes);
                }
                let mut bytes = Vec::new();
                image
                    .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
                    .map_err(|err| err.to_string())?;
                Ok(bytes)
            })
            .await
            .map_err(Fail::internal)?
            .map_err(Fail::unreadable)?
        }
    };
    if let Some(near) = near {
        bring_near(near, bytes.clone());
    }
    reshape(&server, id, kept, &bytes).await;
    let headers = [
        (header::CONTENT_TYPE, "image/jpeg".to_string()),
        (header::CACHE_CONTROL, caching.to_string()),
        (header::ETAG, tag),
    ];
    Ok((headers, bytes).into_response())
}

async fn blurred(server: &Server, id: i64) -> Result<Response, Fail> {
    let photo =
        server.home.any_photo(id).ok_or_else(|| Fail(StatusCode::NOT_FOUND, "There is no such photograph.".into()))?;
    let _turn = server.decodes.acquire().await.map_err(Fail::internal)?;
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let image = thumbs::load(&photo.path, photo.mtime, thumbs::LIBRARY_EDGE, None)?;
        let (width, height) = image.dimensions();

        let small = image::imageops::resize(
            &image,
            12,
            (12 * height / width.max(1)).max(1),
            image::imageops::FilterType::Triangle,
        );
        let soft = image::imageops::resize(&small, width, height, image::imageops::FilterType::Triangle);
        let mut bytes = Vec::new();
        soft.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .map_err(|err| err.to_string())?;
        Ok(bytes)
    })
    .await
    .map_err(Fail::internal)?
    .map_err(Fail::unreadable)?;
    let headers = [
        (header::CONTENT_TYPE, "image/jpeg".to_string()),

        (header::CACHE_CONTROL, "private, no-store".to_string()),
    ];
    Ok((headers, bytes).into_response())
}

fn apart(photo: &FilePath) -> bool {
    use std::os::unix::fs::MetadataExt;
    static APART: std::sync::Mutex<Option<std::collections::HashMap<std::path::PathBuf, bool>>> =
        std::sync::Mutex::new(None);
    let Some(folder) = photo.parent() else { return false };
    let mut apart = APART.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *apart.get_or_insert_with(Default::default).entry(folder.to_path_buf()).or_insert_with(|| {
        let device =
            |dir: &FilePath| dir.ancestors().find_map(|dir| std::fs::metadata(dir).ok()).map(|meta| meta.dev());
        device(folder) != device(&thumbs::cache_dir())
    })
}

fn bring_near(near: std::path::PathBuf, bytes: Vec<u8>) {
    tokio::task::spawn_blocking(move || {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temp = near.with_extension(format!("{}.{count}.near", std::process::id()));
        let written = near
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&temp, &bytes))
            .and_then(|()| std::fs::rename(&temp, &near));
        if written.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
    });
}

pub fn reshaped(kept: Option<f32>, shape: f32) -> bool {
    kept.is_none_or(|kept| (kept - shape).abs() > 0.01 * shape)
}

async fn reshape(server: &Arc<Server>, id: i64, kept: Option<f32>, picture: &[u8]) {
    let size = image::ImageReader::new(std::io::Cursor::new(picture))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok());
    let Some(shape) = size.map(|(width, height)| width as f32 / height.max(1) as f32) else { return };
    if !reshaped(kept, shape) {
        return;
    }

    let saved = server.home.ask(move |catalog| catalog.set_aspects(&[(id, shape)])).await;
    match saved {
        Ok(Ok(())) => server.home.amend(id, |photo| photo.aspect = Some(shape)),
        Ok(Err(err)) | Err(Fail(_, err)) => log::warn!("the shape of photograph {id} was not kept: {err}"),
    }
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3))
}

pub async fn original(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
) -> Result<Response, Fail> {
    file(&server.home.photo(&me, id, Level::Edit)?).await
}

async fn file(photo: &Photo) -> Result<Response, Fail> {
    let name = photo.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let file = tokio::fs::File::open(&photo.path)
        .await
        .map_err(|_| Fail(StatusCode::NOT_FOUND, "The file is no longer there.".into()))?;
    let length = file.metadata().await.map(|meta| meta.len()).ok();
    let mut response = Body::from_stream(tokio_util::io::ReaderStream::new(file)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind(&photo.path)));
    headers.insert(header::CONTENT_DISPOSITION, attachment(&name));
    if let Some(length) = length {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    }
    Ok(response)
}

fn kind(path: &FilePath) -> &'static str {
    match path.extension().map(|ext| ext.to_string_lossy().to_lowercase()).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("heic" | "heif" | "hif") => "image/heif",
        Some("tif" | "tiff") => "image/tiff",
        _ => "application/octet-stream",
    }
}

pub fn attachment(name: &str) -> HeaderValue {
    let plain: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || "._- ".contains(c) { c } else { '_' }).collect();
    let encoded: String = name
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect();
    HeaderValue::from_str(&format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}"))
        .unwrap_or(HeaderValue::from_static("attachment"))
}

pub async fn jpeg(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
    Query(asked): Query<Edge>,
) -> Result<Response, Fail> {
    let photo = server.home.photo(&me, id, Level::View)?;
    let edge = asked.edge.map(|edge| edge.clamp(256, 8192));
    let settings = jpeg_settings(&server);

    let time = server.home.ask(move |catalog| catalog.time_of(id).ok().flatten()).await?;
    if edge.is_none() && !photo.edited && kind(&photo.path) == "image/jpeg" {

        let file = tokio::fs::read(&photo.path)
            .await
            .map_err(|_| Fail(StatusCode::NOT_FOUND, "The file is no longer there.".into()))?;
        if let Some(bytes) = numa_io::export::restamped(&file, &settings, time.as_ref()) {
            let name = photo.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            return Ok((
                [
                    (header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg")),
                    (header::CONTENT_DISPOSITION, attachment(&name)),
                ],
                bytes,
            )
                .into_response());
        }
    }
    let edits = match edits(&server, &photo).await? {
        Some(edits) => edits,
        None => serde_json::to_string(&numa_core::document::Document::new(photo.path.to_string_lossy().into_owned()))
            .map_err(Fail::internal)?,
    };
    let stem =
        photo.path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_else(|| "photograph".into());
    let scratch = server.data.join("tmp").join(format!("{id}-{}.jpg", std::process::id()));
    let _turn = server.renders.acquire().await.map_err(Fail::internal)?;
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        if let Some(edge) = edge {
            return develop(&photo, edge, &edits, scratch.parent().unwrap_or(&scratch), &settings, time);
        }
        let image = thumbs::render(&photo.path, u32::MAX, &edits)?;
        std::fs::create_dir_all(scratch.parent().unwrap_or(&scratch)).map_err(|err| err.to_string())?;
        let about = numa_io::export::Description { time, ..Default::default() };
        let written = numa_io::export::save_described(&image, &scratch, &settings, Some(&photo.path), &about);
        let bytes = written.and_then(|()| std::fs::read(&scratch).map_err(|err| err.to_string()));
        let _ = std::fs::remove_file(&scratch);
        bytes
    })
    .await
    .map_err(Fail::internal)?
    .map_err(|err| Fail(StatusCode::UNPROCESSABLE_ENTITY, format!("Numa could not develop this photograph: {err}")))?;
    let name = edge.map_or_else(|| format!("{stem}.jpg"), |edge| format!("{stem} {edge}.jpg"));
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg")),
        (header::CONTENT_DISPOSITION, attachment(&name)),
    ];
    Ok((headers, bytes).into_response())
}

const CREATOR: &str = "jpegs:creator";
const COPYRIGHT: &str = "jpegs:copyright";

pub(crate) fn jpeg_settings(server: &Server) -> numa_io::export::ExportSettings {
    shared(server.store.setting(CREATOR).unwrap_or_default(), server.store.setting(COPYRIGHT).unwrap_or_default())
}

pub(crate) fn develop(
    photo: &Photo,
    edge: u32,
    edits: &str,
    scratch: &std::path::Path,
    settings: &numa_io::export::ExportSettings,
    time: Option<numa_io::catalog::SetTime>,
) -> Result<Vec<u8>, String> {
    let mut image = numa_io::thumbs::render(&photo.path, edge, edits)?;
    if edge < u32::MAX && image.width().max(image.height()) < edge {
        let whole = numa_io::thumbs::render(&photo.path, u32::MAX, edits)?;
        image = match whole.width().max(whole.height()) > edge {
            true => image::DynamicImage::ImageRgb8(whole).thumbnail(edge, edge).into_rgb8(),
            false => whole,
        };
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let file = scratch.join(format!("jpeg-{}-{}-{at}.jpg", std::process::id(), photo.id));
    std::fs::create_dir_all(scratch).map_err(|err| err.to_string())?;
    let settings = numa_io::export::ExportSettings { quality: 95, ..settings.clone() };
    let about = numa_io::export::Description { time, ..Default::default() };
    let written = numa_io::export::save_described(&image, &file, &settings, Some(&photo.path), &about);
    let bytes = written.and_then(|()| std::fs::read(&file).map_err(|err| err.to_string()));
    let _ = std::fs::remove_file(&file);
    bytes
}

fn shared(creator: String, copyright: String) -> numa_io::export::ExportSettings {
    numa_io::export::ExportSettings { creator, copyright, no_ai_training: true, ..Default::default() }
}

#[derive(Deserialize)]
pub struct Rights {
    creator: String,
    copyright: String,
}

fn admin(me: &crate::store::Account) -> Result<(), Fail> {
    match me.admin {
        true => Ok(()),
        false => Err(Fail(StatusCode::FORBIDDEN, "Only an admin sets who made and owns Home's JPEGs.".into())),
    }
}

pub async fn rights(State(server): State<Arc<Server>>, Signed(me): Signed) -> Result<Json<Value>, Fail> {
    admin(&me)?;
    let settings = jpeg_settings(&server);
    Ok(Json(json!({ "creator": settings.creator, "copyright": settings.copyright })))
}

pub async fn rights_put(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Rights>,
) -> Result<Json<Value>, Fail> {
    admin(&me)?;
    for (key, value) in [(CREATOR, &asked.creator), (COPYRIGHT, &asked.copyright)] {
        server.store.set_setting(key, value.trim()).map_err(Fail::internal)?;
    }
    Ok(Json(json!({ "creator": asked.creator.trim(), "copyright": asked.copyright.trim() })))
}

pub async fn edits_put(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, Fail> {
    let photo = server.home.photo(&me, id, Level::Edit)?;
    let _one = server.editing.lock(id).await;
    if numa_core::document::schema_of(&String::from_utf8_lossy(&body)) > numa_core::document::SCHEMA {
        return Err(crate::edit::newer());
    }
    let mut document = match body.iter().all(u8::is_ascii_whitespace) {
        true => numa_core::document::Document::new(String::new()),
        false => serde_json::from_slice::<numa_core::document::Document>(&body)
            .map_err(|err| Fail::bad(format!("That is not an edit stack Numa reads: {err}")))?,
    };

    document.source.path = photo.path.to_string_lossy().into_owned();
    document.moment = None;
    let base = headers.get("x-numa-base").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok());
    let kept = server.home.ask(move |catalog| catalog.edits_json(id)).await?.map_err(Fail::internal)?;
    let incoming = serde_json::to_string(&document).map_err(Fail::internal)?;
    let conflict = server.store.put_edits(id, base, kept.as_deref(), &incoming);
    let Json(mut answer) =
        changed(&server, id, move |catalog| catalog.save_edits(id, &document).map_err(String::from)).await?;
    answer["conflict"] = json!(conflict);
    Ok(Json(answer))
}

pub async fn edits_get(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Fail> {
    let photo = server.home.photo(&me, id, Level::View)?;

    let edits = server.home.ask(move |catalog| catalog.edits_json(id)).await?.map_err(Fail::internal)?;
    let edits: Option<Value> = edits.map(|edits| serde_json::from_str(&edits)).transpose().map_err(Fail::internal)?;
    Ok(Json(json!({ "edits": edits, "updated": updated(&server, &photo) })))
}

#[derive(Deserialize)]
pub struct Marks {
    rating: u8,
    flag: String,

    label: Option<String>,

    time: Option<String>,
}

pub async fn marks(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
    Json(marks): Json<Marks>,
) -> Result<Json<Value>, Fail> {
    server.home.photo(&me, id, Level::Edit)?;
    let flag = flag_from(&marks.flag)?;
    if marks.rating > 5 {
        return Err(Fail::bad("A rating is 0 to 5 stars."));
    }

    let (rating, label) = (marks.rating, marks.label.as_deref().map(label_from).transpose()?);
    let time = marks.time.map(|time| numa_io::catalog::SetTime::parse(&time));
    let home = server.clone();
    server
        .home
        .ask(move |catalog| {
            let marked = catalog
                .set_rating(id, rating)
                .and_then(|()| catalog.set_flag(id, flag))
                .and_then(|()| label.map_or(Ok(()), |label| catalog.set_label(id, label)));
            let retimed = time.filter(|time| catalog.time_of(id).ok().as_ref() != Some(time));
            let timed = match &retimed {
                Some(Some(time)) => {
                    catalog.set_time(&[id], time.seconds, Some(time.zone.as_deref().unwrap_or_default()))
                }
                Some(None) => catalog.reset_time(&[id]),
                None => Ok(()),
            };

            if retimed.is_some() {
                home.home.shelve(Some(library_of(id)), catalog);
            }
            marked.and(timed)
        })
        .await?
        .map_err(Fail::internal)?;
    server.home.amend(id, |photo| {
        (photo.rating, photo.flag) = (rating, flag);
        photo.label = label.unwrap_or(photo.label);
    });
    Ok(Json(json!({ "updated": server.store.touch(id) })))
}

pub async fn info(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
    Json(said): Json<Info>,
) -> Result<Json<Value>, Fail> {
    server.home.photo(&me, id, Level::Edit)?;
    let info = said.tidy();
    if let Some(why) = info.refused() {
        return Err(Fail::bad(why));
    }
    let kept = info.clone();
    server.home.ask(move |catalog| catalog.set_info(id, &kept)).await?.map_err(Fail::internal)?;
    Ok(Json(json!({ "updated": server.store.touch(id), "info": info })))
}

#[derive(Deserialize)]
pub struct Caption {
    caption: String,
}

pub async fn caption(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
    Json(said): Json<Caption>,
) -> Result<Json<Value>, Fail> {
    server.home.photo(&me, id, Level::Edit)?;
    let limit = numa_io::catalog::CAPTION_LIMIT;
    if numa_io::catalog::tidy_caption(&said.caption).chars().count() > limit {
        return Err(Fail::bad(format!("A caption is at most {limit} characters.")));
    }
    server.home.ask(move |catalog| catalog.set_caption(id, &said.caption)).await?.map_err(Fail::internal)?;
    Ok(Json(json!({ "updated": server.store.touch(id) })))
}

pub async fn changed(
    server: &Arc<Server>,
    id: i64,
    change: impl FnOnce(&numa_io::catalog::Catalog) -> Result<(), String> + Send + 'static,
) -> Result<Json<Value>, Fail> {
    let home = server.clone();
    server
        .home
        .ask(move |catalog| {
            let done = change(catalog);
            home.shelve(Some(library_of(id)), catalog);
            done
        })
        .await?
        .map_err(Fail::internal)?;
    server.jobs.nudge();
    Ok(Json(json!({ "updated": server.store.touch(id) })))
}

pub fn updated(server: &Server, photo: &Photo) -> i64 {
    server.store.updated_at(photo.id).unwrap_or(0).max(photo.mtime)
}

pub fn flag_from(name: &str) -> Result<Flag, Fail> {
    match name {
        "none" => Ok(Flag::None),
        "pick" => Ok(Flag::Picked),
        "reject" => Ok(Flag::Rejected),
        _ => Err(Fail::bad("A flag is none, pick or reject.")),
    }
}

pub fn label_from(name: &str) -> Result<Label, Fail> {
    let label = Label::from_name(name);
    match label.name() == name.trim().to_ascii_lowercase() {
        true => Ok(label),
        false => Err(Fail::bad("A colour label is none, red, yellow, green or blue.")),
    }
}

pub fn flag_name(flag: Flag) -> &'static str {
    match flag {
        Flag::None => "none",
        Flag::Picked => "pick",
        Flag::Rejected => "reject",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_shape_is_kept_again_only_when_it_has_changed_by_more_than_rounding() {

        assert!(super::reshaped(Some(1.5), 1.0 / 1.5));

        assert!(!super::reshaped(Some(1.5006), 320.0 / 213.0));
        assert!(!super::reshaped(Some(0.6667), 213.0 / 320.0));

        assert!(super::reshaped(None, 1.5));
    }

    #[test]
    fn only_the_current_version_is_kept_for_good() {
        let path = std::path::Path::new("/photos/a.RAF");
        let now = super::stamp(path, 100, false).unwrap();
        assert_eq!(super::caching(Some(&now), Some(&now)), "private, max-age=31536000, immutable");
        let before = super::stamp(path, 99, false).unwrap();
        assert_eq!(super::caching(Some(&now), Some(&before)), "private, no-cache", "a stale address");
        assert_eq!(super::caching(Some(&now), None), "private, no-cache", "the apps' address");

        assert_eq!(super::stamp(path, 100, true), None);
        assert_eq!(super::stamp(std::path::Path::new("/photos/a.mp4"), 100, false), None);
        assert_eq!(super::caching(None, Some(&now)), "private, no-cache");
    }

    #[test]
    fn a_label_and_info_are_kept_and_listed() {
        use crate::share::tests::http::{account, ask, fixture};
        let fixture = fixture();
        let who = account("Label Setter", crate::grants::Level::Edit);
        let id = fixture.ids[2];
        let put = |path: &str, body: &str| ask("PUT", &format!("/api/v1/photos/{id}/{path}"), Some(&who), body, "");
        let listed = |query: &str| ask("GET", &format!("/api/v1/timeline/all?{query}"), Some(&who), "", "").json();
        let has = |rows: &serde_json::Value| rows.as_array().unwrap().iter().any(|row| row["id"] == id);
        assert_eq!(put("marks", r#"{"rating":0,"flag":"none","label":"Purple"}"#).status, 400);
        assert_eq!(put("marks", r#"{"rating":0,"flag":"none","label":"green"}"#).status, 200);
        assert!(has(&listed("label=green&sort=label")), "filtered by its label, from the shelf");
        assert!(!has(&listed("label=red&sort=label")));
        assert_eq!(put("marks", r#"{"rating":0,"flag":"none"}"#).status, 200, "an older client's marks");
        let detail = ask("GET", &format!("/api/v1/photos/{id}"), Some(&who), "", "").json();
        assert_eq!(detail["label"], "green", "a mark without a label leaves it");
        let bulk = ask("POST", "/api/v1/photos/marks", Some(&who), &format!(r#"{{"ids":[{id}],"label":"blue"}}"#), "");
        assert_eq!(bulk.status, 200);
        assert!(has(&listed("label=blue&sort=label")));

        let long = serde_json::json!({ "title": "x".repeat(numa_io::catalog::INFO_LIMIT + 1) }).to_string();
        assert_eq!(put("info", &long).status, 400);
        let kept = put("info", r#"{"title":" The ferry ","keywords":["Places | Japan|Kyoto","boats"]}"#).json();
        assert_eq!(kept["info"]["keywords"], serde_json::json!(["Places|Japan|Kyoto", "boats"]), "{kept}");
        assert!(has(&listed("keyword=Japan&sort=label")), "filed under every level");
        let filters = ask("GET", "/api/v1/filters", Some(&who), "", "").json();
        assert!(filters["labels"].as_array().unwrap().iter().any(|row| row[0] == "blue"), "{filters}");

        let library = numa_io::catalog::library_of(id);
        let rows =
            ask("GET", &format!("/api/v1/libraries/{library}/photos?gone=1&rules=0"), Some(&fixture.sam), "", "")
                .json();
        let rows: Vec<numa_io::home::sync::Remote> = serde_json::from_value(rows).unwrap();
        assert!(
            rows.iter().filter(|row| row.deleted.is_none()).all(|row| row.label.is_some() && row.info.is_some()),
            "said for every photograph"
        );
        let row = rows.iter().find(|row| row.id == id.to_string()).unwrap();
        assert_eq!(
            (row.label.as_deref(), row.info.as_ref().map(|info| info.title.as_str())),
            (Some("blue"), Some("The ferry"))
        );
        assert_eq!(numa_io::home::sync::rules_after(&Default::default(), &rows), numa_io::home::sync::RULES);
        assert!(
            rows.iter().filter(|row| row.deleted.is_none()).all(|row| row.time.is_some()),
            "LIB-075: said for every photograph"
        );

        let server = &fixture.server;
        let photo = server.home.any_photo(id).unwrap();
        let kept = server.home.blocking(move |catalog| crate::manage::keep(catalog, &photo, None)).unwrap();
        server
            .home
            .blocking(move |catalog| {
                catalog
                    .set_label(id, numa_io::catalog::Label::None)
                    .and_then(|()| catalog.set_info(id, &numa_io::catalog::Info::default()))
            })
            .unwrap()
            .unwrap();
        let path = server.home.any_photo(id).unwrap().path;
        server.home.blocking(move |catalog| crate::manage::give(catalog, id, &path, &kept));
        let (label, info) =
            server.home.blocking(move |catalog| (catalog.label(id).unwrap(), catalog.info(id).unwrap())).unwrap();
        assert_eq!((label, info.title.as_str()), (numa_io::catalog::Label::Blue, "The ferry"));

        assert_eq!(put("marks", r#"{"rating":0,"flag":"none","label":"none"}"#).status, 200);
        assert_eq!(put("info", "{}").status, 200);
    }

    #[test]
    fn a_time_set_by_hand_is_kept_listed_and_reset() {
        use crate::share::tests::http::{account, ask, fixture};
        let fixture = fixture();
        let who = account("Time Setter", crate::grants::Level::Edit);
        let id = fixture.timed;
        let time = |body: String| ask("POST", "/api/v1/photos/time", Some(&who), &body, "").status;
        let detail = || ask("GET", &format!("/api/v1/photos/{id}"), Some(&who), "", "").json();
        let file = detail()["taken"].as_i64().unwrap();
        assert_eq!(time(format!(r#"{{"ids":[{id}],"set":1785592920,"zone":"+9"}}"#)), 200);
        let said = detail();
        assert_eq!(
            (said["taken"].as_i64(), said["adjusted"].as_bool(), said["zone"].as_str()),
            (Some(1_785_592_920), Some(true), Some("+09:00"))
        );
        assert_eq!(said["file_taken"].as_i64().or(Some(file)), Some(file));
        assert_eq!(server_taken(fixture, id), Some(1_785_592_920), "on the shelf at once");
        assert_eq!(time(format!(r#"{{"ids":[{id}],"shift":-3600}}"#)), 200);
        assert_eq!(detail()["taken"].as_i64(), Some(1_785_589_320));
        assert_eq!(time(format!(r#"{{"ids":[{id}],"set":1,"zone":"nine"}}"#)), 400);
        assert_eq!(time(format!(r#"{{"ids":[{id}]}}"#)), 400);

        let library = numa_io::catalog::library_of(id);
        let rows =
            ask("GET", &format!("/api/v1/libraries/{library}/photos?rules=0"), Some(&fixture.sam), "", "").json();
        let rows: Vec<numa_io::home::sync::Remote> = serde_json::from_value(rows).unwrap();
        assert_eq!(
            rows.iter().find(|row| row.id == id.to_string()).and_then(|row| row.time.as_deref()),
            Some("1785589320 +09:00")
        );

        let put = |body: &str| ask("PUT", &format!("/api/v1/photos/{id}/marks"), Some(&who), body, "").status;
        assert_eq!(put(r#"{"rating":0,"flag":"none"}"#), 200);
        assert_eq!(detail()["taken"].as_i64(), Some(1_785_589_320));
        assert_eq!(put(r#"{"rating":0,"flag":"none","time":""}"#), 200);
        assert_eq!((detail()["taken"].as_i64(), detail()["adjusted"].as_bool()), (Some(file), None));
        assert_eq!(put(r#"{"rating":0,"flag":"none","time":"1785592920"}"#), 200);
        assert_eq!(server_taken(fixture, id), Some(1_785_592_920));
        assert_eq!(time(format!(r#"{{"ids":[{id}],"reset":true}}"#)), 200);
        assert_eq!(detail()["taken"].as_i64(), Some(file));
    }

    fn server_taken(fixture: &crate::share::tests::http::Fixture, id: i64) -> Option<i64> {
        fixture.server.home.any_photo(id).and_then(|photo| photo.taken)
    }

    #[test]
    fn homes_jpegs_keep_the_metadata_and_mark() {
        let settings = super::shared("Sam".into(), "© Sam".into());
        assert!(settings.metadata && !settings.strip_location && !settings.strip_serials && settings.no_ai_training);
        assert_eq!((settings.creator.as_str(), settings.copyright.as_str()), ("Sam", "© Sam"));
    }
}
