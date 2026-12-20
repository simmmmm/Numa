use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use numa_io::catalog::Photo;
use numa_io::trip_plan::{candidates as given, propose, Proposal};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::album::{place_row, shots_of};
use crate::auth::Signed;
use crate::grants::Level;
use crate::home::when;
use crate::store::Account;
use crate::timeline::{seen, Marks};
use crate::{Fail, Server};

#[derive(Deserialize)]
pub struct From {
    #[serde(default)]
    ids: Vec<i64>,
    library: Option<i64>,
}

fn photos_of(server: &Server, me: &Account, from: &From) -> Result<Vec<Photo>, Fail> {
    let mut photos: Vec<Photo> = match from.library {
        Some(library) => server
            .home
            .shown(me, &[library])
            .into_iter()
            .filter(|photo| me.sight.level(photo.id) >= Level::Edit)
            .collect(),
        None => from.ids.iter().map(|&id| server.home.photo(me, id, Level::Edit)).collect::<Result<_, _>>()?,
    };
    if photos.is_empty() {
        return Err(Fail::bad("Choose a photograph first."));
    }
    photos.sort_by_key(|photo| (when(photo), photo.id));
    photos.dedup_by_key(|photo| photo.id);
    Ok(photos)
}

async fn proposed(server: &Arc<Server>, photos: Vec<Photo>) -> Result<(Proposal, bool, Vec<Photo>), Fail> {
    let server = server.clone();
    tokio::task::spawn_blocking(move || {
        let (spots, reading) = crate::map::spots(&server, &photos);
        let shots = shots_of(&photos, &spots, &HashMap::new(), &mut HashMap::new());
        (propose(&shots), reading, photos)
    })
    .await
    .map_err(Fail::internal)
}

pub async fn proposal(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(from): Json<From>,
) -> Result<Json<Value>, Fail> {
    let photos = photos_of(&server, &me, &from)?;
    let (proposal, looking, photos) = proposed(&server, photos).await?;
    let marks = Marks::of(&server, photos.iter());
    let by_id: HashMap<i64, &Photo> = photos.iter().map(|photo| (photo.id, photo)).collect();
    let chapters: Vec<Value> = proposal
        .chapters
        .iter()
        .map(|chapter| {
            let place = chapter.place.as_ref().map(|town| json!({ "name": town.name, "position": [town.latitude, town.longitude] }));
            let shown: Vec<Value> = chapter.shown.iter().filter_map(|id| by_id.get(id)).map(|photo| marks.shaped(photo)).collect();
            json!({ "name": chapter.name, "place": place, "days": [chapter.first_day, chapter.last_day], "count": chapter.ids.len(), "shown": shown })
        })
        .collect();
    Ok(Json(
        json!({ "name": proposal.name, "placed": proposal.placed, "count": proposal.count, "looking": looking, "chapters": chapters }),
    ))
}

#[derive(Deserialize)]
pub struct Make {
    #[serde(flatten)]
    from: From,
    #[serde(default)]
    name: String,

    #[serde(default)]
    names: Vec<String>,
}

pub async fn make(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Make>,
) -> Result<Json<Value>, Fail> {
    let photos = photos_of(&server, &me, &asked.from)?;
    let (mut proposal, _, photos) = proposed(&server, photos).await?;
    for (chapter, name) in proposal.chapters.iter_mut().zip(&asked.names) {
        if !name.trim().is_empty() {
            chapter.name = name.trim().to_string();
        }
    }
    let name = asked.name;
    let key = server.home.ask(move |catalog| catalog.make_trip(&name, &proposal)).await?.map_err(Fail::bad)?;
    server.home.forget_albums();
    server.store.claim_album(&key, &me.name).map_err(Fail::internal)?;
    let ids: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
    server.store.offer_to_album(&key, &server.home.with_twins(&ids));

    let updated = ids.iter().map(|id| server.store.touch(*id)).max();
    Ok(Json(json!({ "album": key, "updated": updated })))
}

#[derive(Deserialize)]
pub struct Asked {
    chapter: Option<String>,
    day: Option<i64>,

    ids: Option<String>,
}

pub async fn candidates(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    if !crate::shared::may_add(&server.store, &me, &key) {
        return Err(Fail(StatusCode::FORBIDDEN, "You may look at this album, not add to it.".into()));
    }
    let album = key.clone();
    let wanted = asked.chapter.clone();
    let (chapter, (chapter_of, placed), keys) = server
        .home
        .ask(move |catalog| -> Result<_, String> {
            let chapters = catalog.chapters(&album)?;
            let chapter = match wanted {
                Some(wanted) => Some(
                    chapters
                        .iter()
                        .find(|chapter| chapter.key == wanted)
                        .cloned()
                        .ok_or("There is no such chapter.")?,
                ),
                None => None,
            };
            let keys: HashSet<String> = chapters.into_iter().map(|chapter| chapter.key).collect();
            Ok((chapter, (catalog.chapter_of(&album)?, catalog.album_times(&album)?), keys))
        })
        .await?
        .map_err(|err| Fail(StatusCode::NOT_FOUND, err))?;
    let inside: HashSet<i64> = server.home.album(&key).await?.into_iter().collect();
    let libraries: Vec<i64> = server.home.reach(&me).iter().map(|library| library.id).collect();
    let mine: Vec<Photo> = server
        .home
        .shown(&me, &libraries)
        .into_iter()
        .filter(|photo| me.sight.level(photo.id) >= Level::Edit)
        .collect();
    let times: Vec<i64> = mine.iter().filter(|photo| inside.contains(&photo.id)).map(when).collect();
    let span = times.iter().min().copied().zip(times.iter().max().copied());
    let loose =
        |photo: &Photo| inside.contains(&photo.id) && chapter_of.get(&photo.id).is_none_or(|key| !keys.contains(key));

    let (pool, album): (Vec<Photo>, Vec<Photo>) =
        mine.into_iter().partition(|photo| !inside.contains(&photo.id) || (chapter.is_some() && loose(photo)));
    let server = server.clone();
    let said = tokio::task::spawn_blocking(move || {
        let (spots, looking) = crate::map::spots(&server, &pool);
        let shots = shots_of(&pool, &spots, &HashMap::new(), &mut HashMap::new());
        let these: Option<Vec<i64>> =
            asked.ids.as_deref().map(|ids| ids.split(',').filter_map(|id| id.trim().parse().ok()).collect());
        let best_first = asked.day.is_some() || these.is_some();
        let mut ids = match these {
            Some(these) => these,
            None => given(chapter.as_ref(), asked.day, &shots.iter().collect::<Vec<_>>(), span),
        };

        let mut pool = pool;
        if let (true, Some(day)) = (ids.is_empty(), asked.day) {
            pool.extend(album.iter().filter(|photo| inside.contains(&photo.id)).cloned());
            let whole: Vec<Photo> = pool.iter().filter(|photo| inside.contains(&photo.id)).cloned().collect();
            let shots = numa_io::album_page::as_placed(&shots_of(&whole, &HashMap::new(), &HashMap::new(), &mut HashMap::new()), &placed);
            let mine = chapter.as_ref().map(|chapter| chapter.key.as_str());
            ids = numa_io::trip_plan::nearest_first(day, &shots, |id| chapter_of.get(&id).map(String::as_str).filter(|key| keys.contains(*key)) == mine);
        }
        let by_id: HashMap<i64, &Photo> = pool.iter().map(|photo| (photo.id, photo)).collect();
        let marks = Marks::of(&server, ids.iter().filter_map(|id| by_id.get(id).copied()));
        let listed: Vec<&Photo> = ids.iter().filter_map(|id| by_id.get(id).copied()).collect();
        let listed = if best_first { numa_io::album_page::best_of_day_first(listed, |photo| photo) } else { listed };
        let photos: Vec<Value> = listed.into_iter().map(|photo| marks.shaped(photo)).collect();
        json!({ "photos": photos, "looking": looking, "place": chapter.as_ref().and_then(|chapter| chapter.place.as_ref()).map(place_row) })
    })
    .await
    .map_err(Fail::internal)?;
    Ok(Json(said))
}

#[cfg(test)]
mod tests;
