use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use numa_io::catalog::Photo;
use numa_io::trip_card;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::album::{load, Loaded, Narrow};
use crate::auth::Signed;
use crate::{Fail, Server};

#[derive(Deserialize, Default)]
pub struct Which {
    chapter: Option<String>,
    day: Option<i64>,
}

fn of(loaded: &Loaded, which: &Which) -> trip_card::Of {
    let positions: HashMap<i64, (f64, f64)> =
        loaded.positions.iter().map(|(&id, &(lat, lon))| (id, (f64::from(lat), f64::from(lon)))).collect();
    trip_card::of(
        &loaded.photos,
        &loaded.chapters,
        &loaded.layout,
        &positions,
        which.day.map(|day| (which.chapter.as_deref().filter(|key| !key.is_empty()), day)),
    )
}

pub async fn asked(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Query(which): Query<Which>,
) -> Result<Json<Value>, Fail> {
    let loaded = load(&server, &me, &key, &Narrow::default()).await?;
    let card = of(&loaded, &which);
    Ok(Json(
        json!({ "name": loaded.name, "dates": card.dates, "offered": card.offered, "picked": card.picked, "route": card.route.len() >= 2 }),
    ))
}

#[derive(Deserialize)]
pub struct Make {
    chapter: Option<String>,
    day: Option<i64>,

    ids: Vec<i64>,
    route: bool,
}

pub async fn make(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Make>,
) -> Result<Response, Fail> {
    let loaded = load(&server, &me, &key, &Narrow::default()).await?;
    let card = of(&loaded, &Which { chapter: asked.chapter, day: asked.day });
    let by_id: HashMap<i64, &Photo> = loaded.photos.iter().map(|photo| (photo.id, photo)).collect();
    let mut shots = Vec::new();
    for id in asked.ids.iter().filter(|id| card.offered.contains(id)).take(trip_card::MOST) {
        let Some(photo) = by_id.get(id) else { continue };
        shots.push(trip_card::Shot {
            path: photo.path.clone(),
            mtime: photo.mtime,
            edits: crate::photos::edits(&server, photo).await?,
        });
    }
    if shots.is_empty() {
        return Err(Fail::bad("Choose a photo for the card."));
    }
    let (name, dates, route) = (loaded.name.clone(), card.dates, if asked.route { card.route } else { Vec::new() });
    let _turn = server.decodes.acquire().await.map_err(Fail::internal)?;
    let png = tokio::task::spawn_blocking(move || trip_card::make(&name, &dates, &shots, &route))
        .await
        .map_err(Fail::internal)?
        .map_err(Fail::internal)?;
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "no-store")], png).into_response())
}
