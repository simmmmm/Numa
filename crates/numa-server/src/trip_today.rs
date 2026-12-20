use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::Json;
use numa_io::album_page::route_km;
use numa_io::catalog::{AlbumKind, Filter};
use numa_io::markdown::parse;
use numa_io::trip_today::under_way;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Signed;
use crate::grants::Level;
use crate::store::Account;
use crate::{Fail, Server};

#[derive(Deserialize)]
pub struct Asked {

    day: i64,
}

fn on_trip(server: &Server, me: &Account, key: &str) -> bool {
    me.admin
        || server.store.album_owner(key).is_some_and(|owner| owner.eq_ignore_ascii_case(&me.name))
        || crate::shared::is_person(&server.store, me, key, false)
}

pub async fn trip(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Query(asked): Query<Asked>,
) -> Result<Json<Value>, Fail> {
    let today = asked.day;
    let found = server
        .home
        .ask(move |catalog| -> Result<_, String> {
            let kinds = catalog.album_kinds()?;
            let mut trips = Vec::new();
            for (key, name) in catalog.albums()? {
                if kinds.get(&key) == Some(&AlbumKind::Trip) {
                    let chapters = catalog.chapters(&key)?;
                    if let Some(way) = under_way(&chapters, today) {
                        trips.push((key, name, chapters, way));
                    }
                }
            }
            Ok(trips)
        })
        .await?
        .map_err(Fail::internal)?;

    let Some((key, name, chapters, way)) =
        found.into_iter().filter(|(key, ..)| on_trip(&server, &me, key)).max_by_key(|(_, _, _, way)| today - way.day)
    else {
        return Ok(Json(Value::Null));
    };
    let asked_key = key.clone();
    let (photos, placed, chapter_of, days) = server
        .home
        .ask(move |catalog| -> Result<_, String> {
            let photos = catalog.photos_everywhere(&Filter { album: Some(asked_key.clone()), ..Filter::default() })?;
            Ok((
                photos,
                catalog.placed_of(&asked_key)?,
                catalog.chapter_of(&asked_key)?,
                catalog.album_days(&asked_key)?,
            ))
        })
        .await?
        .map_err(Fail::internal)?;
    let seen: Vec<_> = photos.iter().filter(|photo| me.sight.level(photo.id) >= Level::View).collect();
    let day_of = |id: i64, taken: i64| placed.get(&id).copied().unwrap_or(taken.div_euclid(86_400));
    let mut shot: Vec<(i64, i64)> = seen
        .iter()
        .map(|photo| (photo.taken.unwrap_or(photo.mtime), photo.id))
        .filter(|(taken, id)| day_of(*id, *taken) == today)
        .collect();
    shot.sort();
    let filled: HashSet<&String> = seen.iter().filter_map(|photo| chapter_of.get(&photo.id)).collect();
    let places: Vec<_> = chapters.iter().filter(|chapter| chapter.place.is_some()).collect();
    let been: Vec<(f64, f64)> = places
        .iter()
        .filter(|chapter| filled.contains(&chapter.key))
        .filter_map(|chapter| chapter.place.as_ref().map(|place| (place.latitude, place.longitude)))
        .collect();
    let chapter = way.chapter.map(|at| chapters[at].key.clone());
    let report = days.iter().find(|day| day.day == today && day.chapter == chapter).map(|day| day.text.clone());
    let whose: HashMap<i64, String> = shot.iter().filter_map(|(_, id)| Some((*id, server.home.whose(*id)?))).collect();
    let writes = crate::timeline::writes_days(&server, &me, &key).await.is_ok();
    let report = report.unwrap_or_default();
    Ok(Json(json!({
        "key": key, "name": name, "day": way.day, "of": way.of, "today": today,
        "here": way.here.and_then(|at| chapters[at].place.as_ref().map(|place| place.name.clone())),
        "chapter": chapter,
        "photos": shot.iter().map(|(_, id)| json!({ "id": id, "whose": whose.get(id) })).collect::<Vec<_>>(),
        "report": report, "spans": parse(&report), "writes": writes,
        "text_limit": numa_io::markdown::TEXT_LIMIT, "text_full": numa_io::markdown::at_limit(),
        "next": way.next.and_then(|at| Some(json!({
            "name": chapters[at].place.as_ref()?.name, "day": chapters[at].days?.0,
        }))),
        "route": places.iter().filter_map(|chapter| {
            let place = chapter.place.as_ref()?;
            Some(json!({ "at": [place.latitude, place.longitude], "been": filled.contains(&chapter.key),
                "here": way.here.is_some_and(|at| chapters[at].key == chapter.key) }))
        }).collect::<Vec<_>>(),
        "places": [been.len(), places.len()], "km": route_km(&been), "count": seen.len(),
    })))
}
