use std::path::{Component, Path as FilePath, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::StreamExt;
use numa_io::catalog::{Library, Scan};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::auth::{self, Signed};
use crate::{Fail, Server};

const LARGEST: u64 = 4 << 30;

#[derive(Deserialize)]
pub struct Into {
    library: Option<i64>,
    dir: Option<String>,

    stand_in: Option<String>,
}

pub(crate) fn file_name(asked: &str) -> Result<String, Fail> {
    let name = asked.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    let fine = !name.is_empty() && name.len() <= 255 && !name.starts_with('.') && !name.chars().any(char::is_control);
    match fine {
        true => Ok(name.to_string()),
        false => Err(Fail::bad("That file name cannot be kept.")),
    }
}

pub fn folder_in(dir: &str) -> Result<PathBuf, Fail> {
    let path = FilePath::new(dir.trim_end_matches('/'));
    let mut inside = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name)
                if !name.to_string_lossy().starts_with('.')
                    && !name.to_string_lossy().chars().any(char::is_control) =>
            {
                inside.push(name)
            }
            _ => return Err(Fail::bad("That folder is not inside this one.")),
        }
    }
    Ok(inside)
}

pub async fn send(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(asked): Path<String>,
    Query(into): Query<Into>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Fail> {
    let name = file_name(&asked)?;
    if !numa_io::raw::is_supported(FilePath::new(&name)) && !numa_io::video::is_video(FilePath::new(&name)) {
        return Err(Fail(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            format!("{name} is not a photograph or video Numa reads."),
        ));
    }
    if let Some(hash) = &into.stand_in {
        if hash.len() != 32 || !hash.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)) {
            return Err(Fail::bad("A stand-in names its file by the hash Numa Home makes."));
        }
        if let Some(id) = server.store.stand_in(hash).filter(|id| server.home.any_photo(*id).is_some()) {
            return Ok((StatusCode::OK, Json(serde_json::json!({ "id": id, "duplicate": true }))).into_response());
        }
    }

    let told = match headers.get("x-numa-sha256") {
        None => None,
        Some(value) => Some(
            value
                .to_str()
                .ok()
                .map(|value| value.trim().to_lowercase())
                .filter(|value| value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit()))
                .ok_or_else(|| Fail::bad("Send the file's SHA-256, in hex, as X-Numa-Sha256."))?,
        ),
    };
    let hinted: Option<i64> =
        headers.get("x-numa-taken").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse().ok());
    let folder = into.dir.as_deref().map(folder_in).transpose()?;
    let library = destination(&server, &me, into.library).await?;

    let already = |sha256: &str| {
        server
            .store
            .sent(&me.name, sha256, library.id)
            .map(|kept| library.path.join(kept))
            .and_then(|path| server.home.at(&path))
    };
    let duplicate =
        |id: i64| Ok((StatusCode::OK, Json(serde_json::json!({ "id": id, "duplicate": true }))).into_response());
    if let Some(id) = told.as_deref().and_then(already) {
        return duplicate(id);
    }

    let incoming = library.path.join(numa_io::catalog::LIBRARY_DIR).join("incoming");
    tokio::fs::create_dir_all(&incoming).await.map_err(Fail::internal)?;
    sweep(&incoming);
    let part = Part(incoming.join(format!("{}-{name}", &auth::token().0[..16])));
    let got = receive(body, &part.0, LARGEST, "That file is larger than any photograph.").await?;
    if told.as_ref().is_some_and(|told| *told != got) {
        return Err(Fail::bad("The file changed on the way: its SHA-256 is not the one sent with it."));
    }
    if let Some(id) = already(&got) {
        return duplicate(id);
    }

    if folder.is_none() {
        let (files, name, part, got) = (server.home.files(library.id), name.clone(), part.0.clone(), got.clone());
        let found = tokio::task::spawn_blocking(move || {
            same_file(files.iter().map(|photo| (photo.id, photo.path.as_path())), &name, &part, &got)
        })
        .await
        .map_err(Fail::internal)?;
        if let Some(id) = found {
            if let Some(token) = auth::presented(&headers) {
                server.store.note_arrival(&auth::digest(&token));
            }
            return duplicate(id);
        }
    }
    let sha256 = got;

    let placed = {
        let (part, library, name, sha256) = (part.0.clone(), library.clone(), name.clone(), sha256.clone());
        tokio::task::spawn_blocking(move || place(&part, &library, folder, &name, &sha256, hinted, true))
            .await
            .map_err(Fail::internal)?
    }?;
    let (target, duplicate) = placed;
    let kept = target.strip_prefix(&library.path).unwrap_or(&target).to_string_lossy().into_owned();
    server.store.note_sent(&me.name, &sha256, library.id, &kept).map_err(Fail::internal)?;

    if let Some(token) = auth::presented(&headers) {
        server.store.note_arrival(&auth::digest(&token));
    }

    let mut id = match server.home.at(&target) {
        Some(id) => id,
        None => catalogue(&server, &library, target).await?,
    };

    let hash = match server.home.any_photo(id) {
        Some(photo) => {
            let server = server.clone();
            tokio::task::spawn_blocking(move || crate::tidy::hash_of(&server, &photo)).await.ok().flatten()
        }
        None => None,
    };
    match (&into.stand_in, hash) {
        (Some(stands_for), _) => server.store.note_stand_in(stands_for, Some(id)).map_err(Fail::internal)?,

        (None, Some(hash)) => {
            if let Some(stand_in) = server.store.stand_in(&hash).filter(|stand_in| *stand_in != id) {
                id = take_place(&server, library.id, &hash, stand_in, id).await;
            }
        }
        (None, None) => {}
    }
    server.jobs.nudge();
    let status = if duplicate { StatusCode::OK } else { StatusCode::CREATED };
    Ok((status, Json(serde_json::json!({ "id": id, "duplicate": duplicate }))).into_response())
}

async fn take_place(server: &Arc<Server>, library: i64, hash: &str, stand_in: i64, original: i64) -> i64 {
    let home = server.clone();
    let old = server
        .home
        .ask(move |catalog| {
            let old = catalog.stand_in_replaced(stand_in, original);
            home.shelve(Some(library), catalog);
            old
        })
        .await;
    match old {
        Ok(Ok(old)) => {
            let _ = std::fs::remove_file(old);
            let _ = server.store.note_stand_in(hash, None);
            server.home.forget_albums();
            stand_in
        }
        Ok(Err(err)) => {
            log::warn!("A stand-in kept: {err}");
            original
        }
        Err(_) => original,
    }
}

pub(crate) struct Part(pub(crate) PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn sweep(incoming: &FilePath) {
    let Ok(entries) = std::fs::read_dir(incoming) else { return };
    let day = std::time::Duration::from_secs(86_400);
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > day));
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

pub(crate) async fn destination(
    server: &Arc<Server>,
    me: &crate::store::Account,
    asked: Option<i64>,
) -> Result<Library, Fail> {
    let account = me.name.as_str();
    let seen = server.home.libraries(me);
    if let Some(id) = asked {
        return server
            .home
            .editable(me)
            .into_iter()
            .find(|library| library.id == id)
            .ok_or_else(|| Fail(StatusCode::NOT_FOUND, "There is no such folder.".into()));
    }
    let own = server.home.sent_folder(account);
    if let Some(library) = seen.into_iter().find(|library| library.path == own) {
        return Ok(library);
    }
    std::fs::create_dir_all(&own).map_err(Fail::internal)?;
    let home = server.clone();
    server
        .home
        .ask(move |catalog| {
            let added = catalog.add_library(&own);
            home.shelve(added.as_ref().ok().map(|library| library.id), catalog);
            added
        })
        .await?
        .map_err(Fail::internal)
}

pub(crate) async fn receive(body: Body, part: &FilePath, largest: u64, too_large: &str) -> Result<String, Fail> {
    let mut file = tokio::fs::File::create(part).await.map_err(Fail::internal)?;
    let mut hasher = Sha256::new();
    let mut length = 0u64;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Fail::bad("The file stopped arriving part-way."))?;
        length += chunk.len() as u64;
        if length > largest {
            return Err(Fail(StatusCode::PAYLOAD_TOO_LARGE, too_large.into()));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(Fail::internal)?;
    }

    file.sync_all().await.map_err(Fail::internal)?;
    Ok(auth::hex(&hasher.finalize()))
}

pub(crate) fn place(
    part: &FilePath,
    library: &Library,
    folder: Option<PathBuf>,
    name: &str,
    sha256: &str,
    hinted: Option<i64>,
    compare: bool,
) -> Result<(PathBuf, bool), Fail> {
    let folder = match folder {
        Some(folder) => library.path.join(folder),
        None => {
            let taken = numa_io::exif::taken(part).or(hinted).unwrap_or_else(crate::store::now);
            let day = numa_io::import::day(taken, 0);
            library.path.join(&day[..4]).join(day)
        }
    };

    let root = library.path.canonicalize().map_err(Fail::internal)?;
    let there = folder.ancestors().find(|at| at.exists()).unwrap_or(&library.path);
    let outside = |at: &FilePath| at.canonicalize().map_or(true, |real| !real.starts_with(&root));
    if outside(there) || std::fs::create_dir_all(&folder).map_err(Fail::internal).map(|()| outside(&folder))? {
        let _ = std::fs::remove_file(part);
        return Err(Fail::bad("That folder is not inside this one."));
    }
    land(part, &folder, name, sha256, compare)
}

fn same_file<'a>(
    files: impl Iterator<Item = (i64, &'a FilePath)>,
    name: &str,
    part: &FilePath,
    sha256: &str,
) -> Option<i64> {
    let size = std::fs::metadata(part).ok()?.len();
    let mut named = files.filter(|(_, path)| path.file_name().is_some_and(|there| there == name));
    named
        .find(|(_, path)| {
            std::fs::metadata(path).is_ok_and(|meta| meta.len() == size)
                && auth::sha256_of(path).is_ok_and(|there| there == sha256)
        })
        .map(|(id, _)| id)
}

fn land(part: &FilePath, folder: &FilePath, name: &str, sha256: &str, compare: bool) -> Result<(PathBuf, bool), Fail> {
    let path = FilePath::new(name);
    let (stem, extension) =
        (path.file_stem().unwrap_or_default().to_string_lossy(), path.extension().map(|ext| ext.to_string_lossy()));
    for n in 1..1000 {
        let candidate = match (n, &extension) {
            (1, _) => folder.join(name),
            (_, Some(extension)) => folder.join(format!("{stem} ({n}).{extension}")),
            (_, None) => folder.join(format!("{stem} ({n})")),
        };
        match std::fs::hard_link(part, &candidate) {
            Ok(()) => {
                let _ = std::fs::remove_file(part);
                return Ok((candidate, false));
            }
            Err(err) if err.kind() != std::io::ErrorKind::AlreadyExists && !candidate.exists() => {
                std::fs::rename(part, &candidate).map_err(Fail::internal)?;
                return Ok((candidate, false));
            }
            Err(_) => {}
        }
        if compare && auth::sha256_of(&candidate).is_ok_and(|there| there == sha256) {
            let _ = std::fs::remove_file(part);
            return Ok((candidate, true));
        }
    }

    let tag = &sha256[..sha256.len().min(16)];
    let candidate = match &extension {
        Some(extension) => folder.join(format!("{stem} ({tag}).{extension}")),
        None => folder.join(format!("{stem} ({tag})")),
    };
    match std::fs::hard_link(part, &candidate) {
        Ok(()) => {
            let _ = std::fs::remove_file(part);
            Ok((candidate, false))
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(part);
            Ok((candidate, true))
        }
        Err(err) => Err(Fail::internal(err)),
    }
}

pub(crate) async fn catalogue(server: &Arc<Server>, library: &Library, target: PathBuf) -> Result<i64, Fail> {
    let (library, home) = (library.clone(), server.clone());
    let stamp = {
        let target = target.clone();
        tokio::task::spawn_blocking(move || match numa_io::video::is_video(&target) {
            true => numa_io::video::stamp(&target),
            false => numa_io::exif::stamp(&target),
        })
        .await
        .map_err(Fail::internal)?
    };
    let mtime = std::fs::metadata(&target)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs() as i64);
    let scan = Scan { files: vec![(target.clone(), mtime, stamp)], complete: false, ..Scan::default() };
    server
        .home
        .ask(move |catalog| {
            let applied = catalog.apply_scan(&library, &scan);
            home.shelve(Some(library.id), catalog);
            applied
        })
        .await?
        .map_err(Fail::internal)?;
    server
        .home
        .at(&target)
        .ok_or_else(|| Fail::internal(format!("{} is not in the catalog after its scan", target.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_component_and_a_folder_stays_inside() {
        assert_eq!(file_name("../../etc/DSCF1.RAF").unwrap(), "DSCF1.RAF");
        assert_eq!(file_name("C:\\x\\IMG_1.HEIC").unwrap(), "IMG_1.HEIC");
        for bad in ["", "..", ".hidden.jpg", "a/", "bad\nname.jpg"] {
            assert!(file_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(folder_in("2026/Holiday/").unwrap(), PathBuf::from("2026/Holiday"));
        for bad in ["../x", "a/../../b", "/etc", ".numa", "a/.git", "./a"] {
            assert!(folder_in(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_file_lands_beside_one_of_the_same_name() {
        let folder = std::env::temp_dir().join(format!("numa-land-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let send = |bytes: &[u8]| {
            let part = folder.join(format!("part-{}", bytes.len()));
            std::fs::write(&part, bytes).unwrap();
            let sha256 = auth::sha256_of(&part).unwrap();
            let landed = land(&part, &folder, "IMG_0001.HEIC", &sha256, true).unwrap();
            assert!(!part.exists(), "the part is gone once placed");
            landed
        };
        assert_eq!(send(b"first"), (folder.join("IMG_0001.HEIC"), false));
        assert_eq!(send(b"second"), (folder.join("IMG_0001 (2).HEIC"), false));
        assert_eq!(send(b"first"), (folder.join("IMG_0001.HEIC"), true));
        assert_eq!(std::fs::read(folder.join("IMG_0001.HEIC")).unwrap(), b"first");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_is_not_lost_for_the_want_of_a_name() {
        let folder = std::env::temp_dir().join(format!("numa-land-full-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let part = |bytes: &[u8]| {
            let part = folder.join("part");
            std::fs::write(&part, bytes).unwrap();
            (part.clone(), auth::sha256_of(&part).unwrap())
        };
        let (first, sha) = part(b"one");
        assert_eq!(land(&first, &folder, "IMG.HEIC", &sha, false).unwrap(), (folder.join("IMG.HEIC"), false));
        let (again, sha) = part(b"one");
        assert_eq!(
            land(&again, &folder, "IMG.HEIC", &sha, false).unwrap(),
            (folder.join("IMG (2).HEIC"), false),
            "not compared: a second file"
        );
        let (again, sha) = part(b"one");
        assert_eq!(
            land(&again, &folder, "IMG.HEIC", &sha, true).unwrap(),
            (folder.join("IMG.HEIC"), true),
            "compared: the one already there"
        );
        for n in 3..1000 {
            std::fs::write(folder.join(format!("IMG ({n}).HEIC")), b"other").unwrap();
        }
        let (last, sha) = part(b"the thousandth");
        let (placed, duplicate) = land(&last, &folder, "IMG.HEIC", &sha, false).unwrap();
        assert!(!duplicate && placed == folder.join(format!("IMG ({}).HEIC", &sha[..16])), "{placed:?}");
        assert_eq!(std::fs::read(&placed).unwrap(), b"the thousandth");
        assert!(!last.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_same_file_is_found_in_another_folder() {
        let folder = std::env::temp_dir().join(format!("numa-same-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(folder.join("japan")).unwrap();
        std::fs::create_dir_all(folder.join("italy")).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let part = write("part", b"first");
        let sha256 = auth::sha256_of(&part).unwrap();
        let same = write("japan/IMG.RAF", b"first");
        let other_bytes = write("italy/IMG.RAF", b"other");
        let renamed = write("japan/OTHER.RAF", b"first");
        let found = |files: &[(i64, &FilePath)]| same_file(files.iter().copied(), "IMG.RAF", &part, &sha256);
        assert_eq!(found(&[(1, &other_bytes), (2, &same)]), Some(2));
        assert_eq!(found(&[(1, &other_bytes), (3, &renamed)]), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_part_is_removed_when_the_request_ends() {
        let path = std::env::temp_dir().join(format!("numa-part-{}", std::process::id()));
        std::fs::write(&path, b"half").unwrap();
        drop(Part(path.clone()));
        assert!(!path.exists());
    }
}
