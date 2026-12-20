use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde_json::{json, Value};

use crate::auth::{self, Signed};
use crate::grants::Level;
use crate::manage::Ids;
use crate::selection::chosen;
use crate::{Fail, Server};

const STALE: i64 = 30 * 86_400;

pub fn deletes(server: &Server, library: i64, since: i64) -> Vec<Value> {
    let rows = server.store.trashed().into_iter().filter(|row| row.library == library && row.at > since);
    rows.map(|row| {
        let id =
            serde_json::from_str::<Value>(&row.kept).ok().and_then(|kept| kept["photo"].as_i64()).filter(|id| *id != 0);
        json!({ "id": id, "path": row.path, "deleted": row.at, "updated": row.at })
    })
    .collect()
}

pub async fn with_albums(server: &Server, rows: &mut [Value]) -> Result<(), Fail> {
    let ids: Vec<i64> = rows.iter().filter_map(|row| row["id"].as_i64()).collect();
    let albums: HashMap<i64, Vec<String>> =
        server.home.ask(move |catalog| catalog.albums_of(&ids)).await?.map_err(Fail::internal)?;
    for row in rows {
        let names = row["id"].as_i64().and_then(|id| albums.get(&id)).cloned().unwrap_or_default();
        row["albums"] = json!(names);
    }
    Ok(())
}

pub async fn with_captions(server: &Server, library: i64, rows: &mut [Value]) -> Result<(), Fail> {

    let captions = server.home.ask(move |catalog| catalog.captions(library)).await?.map_err(Fail::internal)?;
    for row in rows {
        let caption = row["id"]
            .as_i64()
            .and_then(|id| captions.get(&id))
            .map(|(caption, _)| caption.as_str())
            .unwrap_or_default();
        row["caption"] = json!(caption);
    }
    Ok(())
}

pub async fn with_infos(server: &Server, library: i64, rows: &mut [Value]) -> Result<(), Fail> {
    let infos = server.home.ask(move |catalog| catalog.infos(library)).await?.map_err(Fail::internal)?;
    for row in rows {
        let info = row["id"].as_i64().and_then(|id| infos.get(&id)).map(|(info, _)| info.clone()).unwrap_or_default();
        row["info"] = json!(info);
    }
    Ok(())
}

pub fn note(server: &Server, headers: &HeaderMap, account: &str, library: i64) {
    let device = auth::presented(headers)
        .and_then(|token| server.store.session_device(&auth::digest(&token)))
        .unwrap_or_default();
    server.store.note_synced(library, account, &device);
}

pub async fn stop(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode, Fail> {
    let device = auth::presented(&headers)
        .and_then(|token| server.store.session_device(&auth::digest(&token)))
        .unwrap_or_default();
    server.store.unsynced(id, &me.name, &device);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn hashes(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Ids>,
) -> Result<Json<Vec<Value>>, Fail> {
    if asked.ids.len() > numa_io::home::same::SAMPLE {
        return Err(Fail::bad("Too many photographs at once."));
    }
    let photos = chosen(&server, &me, &asked.ids, false, false, Level::View)?;
    let hashed = tokio::task::spawn_blocking(move || {
        photos
            .iter()
            .filter_map(|(_, photo)| Some(json!({ "id": photo.id, "hash": crate::tidy::hash_of(&server, photo)? })))
            .collect()
    })
    .await
    .map_err(Fail::internal)?;
    Ok(Json(hashed))
}

#[derive(serde::Deserialize)]
pub struct Files {
    files: Vec<Sized>,
}

#[derive(serde::Deserialize)]
struct Sized {
    hash: String,
    size: u64,
}

pub async fn lookup(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Files>,
) -> Result<Json<Vec<Value>>, Fail> {
    if asked.files.len() > numa_io::home::album_sync::LOOKUP {
        return Err(Fail::bad("Too many files at once."));
    }
    let hex = |hash: &str| hash.len() == 32 && hash.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
    if !asked.files.iter().all(|file| hex(&file.hash)) {
        return Err(Fail::bad("A file's hash is not one Numa Home makes."));
    }
    let files: Vec<(String, u64)> = asked.files.into_iter().map(|file| (file.hash, file.size)).collect();
    let (asked_hashes, server2, me2): (Vec<String>, _, _) =
        (files.iter().map(|(hash, _)| hash.clone()).collect(), server.clone(), me.clone());
    let found =
        tokio::task::spawn_blocking(move || crate::tidy::found(&server, &me, &files)).await.map_err(Fail::internal)?;
    let said = |(hash, found): (String, Option<(i64, bool, Vec<i64>)>)| match found {
        Some((id, may_add, also)) => json!({ "hash": hash, "id": id, "may_add": may_add, "also": also }),
        None => json!({ "hash": hash, "later": true }),
    };
    let answered: HashSet<String> = found.iter().map(|(hash, _)| hash.clone()).collect();
    let mut said: Vec<Value> = found.into_iter().map(said).collect();

    for hash in asked_hashes.into_iter().filter(|hash| !answered.contains(hash)) {
        if let Some(id) = server2.store.stand_in(&hash).filter(|id| me2.sight.level(*id) >= crate::grants::Level::View && server2.home.any_photo(*id).is_some()) {
            said.push(json!({ "hash": hash, "stand_in": id }));
        }
    }
    Ok(Json(said))
}

pub async fn devices(State(server): State<Arc<Server>>, Signed(me): Signed) -> Json<Value> {
    let seen: Vec<i64> = server.home.libraries(&me).iter().map(|library| library.id).collect();
    let mut by_library: HashMap<i64, Vec<(String, String)>> = HashMap::new();
    for (library, account, device) in server.store.synced(crate::store::now() - STALE) {
        if seen.contains(&library) {
            by_library.entry(library).or_default().push((account, device));
        }
    }
    let said: serde_json::Map<String, Value> =
        by_library.into_iter().map(|(library, devices)| (library.to_string(), json!(labels(devices)))).collect();
    Json(Value::Object(said))
}

fn labels(mut devices: Vec<(String, String)>) -> Vec<String> {
    devices.sort_by_key(|(account, device)| (account.to_lowercase(), device.to_lowercase()));
    let mut last: Option<String> = None;
    devices
        .into_iter()
        .map(|(account, device)| {
            let label = numa_io::home::sync::device_label(&account, &device);
            let again = last.as_deref().is_some_and(|last| last.eq_ignore_ascii_case(&account));
            last = Some(account.clone());
            match again {
                true => label.strip_prefix(&format!("{account}'s ")).map(str::to_string).unwrap_or(label),
                false => label,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_accounts_devices_say_its_name_once() {
        let devices = vec![
            ("Tijmen".into(), "iPhone".into()),
            ("Anna".into(), "Anna's iPad".into()),
            ("Tijmen".into(), "MacBook".into()),
        ];
        assert_eq!(labels(devices), ["Anna's iPad", "Tijmen's iPhone", "MacBook"]);
    }
}
