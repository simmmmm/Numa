use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use numa_io::album_page::DayLayout;
use numa_io::catalog::{AlbumKind, Photo};
use numa_io::markdown::parse;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::album::{load, place_row, Loaded, Narrow};
use crate::auth::Signed;
use crate::grants::Level;
use crate::home::when;
use crate::share::{self, closed, file, paced, robots, Share, DAYS, MOST_DAYS};
use crate::store::{now, Account};
use crate::timeline::{seen, Marks};
use crate::{Fail, Server};

const SMALL: u32 = 1024;
const LARGE: u32 = 2048;

const WORLD: u8 = 6;

const DETAIL: u8 = 14;
const BESIDE: u8 = 10;

const AT_ONCE: f32 = 600.0;
const A_SECOND: f32 = 10.0;

struct Extra {
    route: bool,

    positions: bool,
    follows: bool,
    kept: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    guest: Value,
    ids: Vec<i64>,
}

struct Open {
    share: Share,
    owner: Account,
    key: String,
    extra: Extra,
}

fn extra(server: &Server, id: i64) -> Result<Extra, Fail> {
    server
        .store
        .with(|conn| {
            conn.query_row("SELECT route, follows, kept, positions FROM shares WHERE id = ?1", [id], |row| {
                Ok(Extra {
                    route: row.get::<_, i64>(0)? != 0,
                    follows: row.get::<_, i64>(1)? != 0,
                    kept: row.get(2)?,
                    positions: row.get::<_, i64>(3)? != 0,
                })
            })
        })
        .map_err(Fail::internal)
}

async fn still(server: &Arc<Server>, share: Share) -> Result<Open, Fail> {
    let key = share.album.clone().ok_or_else(closed)?;
    let owner = share::owner(server, &share.owner).await?;
    seen(server, &owner, &key).await.map_err(|_| closed())?;
    let asked = key.clone();
    let kind = server.home.ask(move |catalog| catalog.album_kind(&asked)).await?.map_err(Fail::internal)?;
    if kind != AlbumKind::Trip {
        return Err(closed());
    }
    let extra = extra(server, share.id)?;
    Ok(Open { share, owner, key, extra })
}

async fn open(server: &Arc<Server>, token: &str) -> Result<Open, Fail> {
    still(server, share::find_kind(&server.store, token, now(), "trip")?).await
}

struct Shown<'a> {
    marks: Marks,
    photos: HashMap<i64, &'a Photo>,
    captions: &'a HashMap<i64, String>,
    ids: Vec<i64>,
    taken: Vec<i64>,

    listed: HashMap<i64, usize>,

    positions: Option<&'a HashMap<i64, (f64, f64)>>,
}

impl<'a> Shown<'a> {
    fn of(server: &Server, loaded: &'a Loaded) -> Self {
        Shown {
            marks: Marks::of(server, loaded.photos.iter()),
            photos: loaded.photos.iter().map(|photo| (photo.id, photo)).collect(),
            captions: &loaded.captions,
            ids: Vec::new(),
            taken: Vec::new(),
            listed: HashMap::new(),
            positions: None,
        }
    }

    fn tiles(&mut self, shown: &[i64]) -> Vec<Value> {
        let mut rows = Vec::new();
        for photo in shown.iter().filter_map(|id| self.photos.get(id)).copied() {
            let n = match self.listed.get(&photo.id) {
                Some(&n) => n,
                None => {
                    self.ids.push(photo.id);
                    self.taken.push(when(photo));
                    self.listed.insert(photo.id, self.ids.len() - 1);
                    self.ids.len() - 1
                }
            };
            let mut row = json!({ "n": n, "aspect": self.marks.shaped(photo)["aspect"] });
            if let Some(caption) = self.captions.get(&photo.id) {
                row["caption"] = json!(caption);
            }

            if let Some((latitude, longitude)) = self.positions.and_then(|positions| positions.get(&photo.id)) {
                row["at"] = json!([(latitude * 1000.0).round() / 1000.0, (longitude * 1000.0).round() / 1000.0]);
            }
            rows.push(row);
        }
        rows
    }
}

fn told(
    server: &Server,
    loaded: &Loaded,
    by: &str,
    expires: i64,
    route: bool,
    tracks: Option<&HashMap<i64, (f64, f64)>>,
) -> Kept {
    let mut shown = Shown::of(server, loaded);
    shown.positions = tracks.filter(|_| route);
    let chapters: Vec<Value> = loaded
        .chapters
        .iter()
        .zip(&loaded.layout.chapters)
        .map(|(chapter, laid)| {
            let photos = shown.tiles(&laid.shown);
            let by_day = guest_days(&mut shown, &laid.by_day, route, tracks);
            json!({
                "name": chapter.name, "words": chapter.words, "spans": parse(&chapter.words), "place": chapter.place.as_ref().filter(|_| route).map(place_row),
                "days": chapter.days.map(|(first, last)| [first, last]), "count": photos.len(), "photos": photos, "by_day": by_day,
            })
        })
        .collect();
    let days = guest_days(&mut shown, &loaded.layout.days, route, tracks);

    let cover = numa_io::album_page::cover(shown.ids.iter().filter_map(|id| shown.photos.get(id).copied()))
        .and_then(|photo| shown.listed.get(&photo.id));
    let positions: Vec<(f64, f64)> = loaded
        .chapters
        .iter()
        .filter_map(|chapter| chapter.place.as_ref())
        .map(|place| (place.latitude, place.longitude))
        .collect();
    let guest = json!({
        "name": loaded.name, "by": by, "expires": expires, "route": route, "tracks": tracks.is_some(), "text": loaded.text, "spans": parse(&loaded.text),
        "first": shown.taken.iter().min(), "last": shown.taken.iter().max(), "count": shown.ids.len(), "km": route.then(|| numa_io::album_page::route_km(&positions)),
        "cover": cover, "chapters": chapters, "days": days,
    });
    Kept { guest, ids: shown.ids }
}

fn guest_days(
    shown: &mut Shown,
    days: &[DayLayout],
    route: bool,
    tracks: Option<&HashMap<i64, (f64, f64)>>,
) -> Vec<Value> {
    let mut rows = Vec::new();
    for day in days.iter().filter(|day| day.count > 0 || !day.report.trim().is_empty()) {
        let places = if route { day.towns.clone() } else { Vec::new() };
        let mut row = json!({ "day": numa_io::import::day(day.day * 86_400, 0), "places": places, "photos": shown.tiles(&day.shown), "rest": day.rest });
        if let Some(at) = tracks {

            let points = day
                .shown
                .iter()
                .enumerate()
                .filter_map(|(order, id)| Some((order as i64, at.get(id)?.0, at.get(id)?.1)))
                .collect();
            let track = numa_io::album_page::track(points);
            if track.len() > 1 {
                row["track"] = json!(track);
            }
        }
        if !day.report.trim().is_empty() {
            row["report"] = json!(day.report);
            row["spans"] = json!(parse(&day.report));
        }
        rows.push(row);
    }
    rows
}

async fn lay(
    server: &Arc<Server>,
    owner: &Account,
    key: &str,
    by: String,
    expires: i64,
    (route, positions): (bool, bool),
) -> Result<Kept, Fail> {
    let loaded = load(server, owner, key, &Narrow::link()).await?;
    let tracks = match route && positions {
        true => {

            let photos = loaded.photos.clone();
            Some(
                server
                    .home
                    .ask(move |catalog| catalog.where_taken(&photos).map(|(found, _)| found))
                    .await?
                    .map_err(Fail::internal)?,
            )
        }
        false => None,
    };
    let server = server.clone();
    tokio::task::spawn_blocking(move || told(&server, &loaded, &by, expires, route, tracks.as_ref()))
        .await
        .map_err(Fail::internal)
}

async fn laid(server: &Arc<Server>, open: &Open) -> Result<Kept, Fail> {
    if open.extra.follows {
        return lay(
            server,
            &open.owner,
            &open.key,
            open.share.watermark.clone(),
            open.share.expires,
            (open.extra.route, open.extra.positions),
        )
        .await;
    }
    let mut kept: Kept =
        open.extra.kept.as_deref().and_then(|text| serde_json::from_str(text).ok()).ok_or_else(closed)?;
    let gone: std::collections::HashSet<usize> = kept
        .ids
        .iter()
        .enumerate()
        .filter(|(_, id)| server.home.photo(&open.owner, **id, Level::Edit).is_err())
        .map(|(n, _)| n)
        .collect();
    if !gone.is_empty() {
        leave_out(&mut kept.guest, &gone);
    }
    Ok(kept)
}

fn leave_out(guest: &mut Value, gone: &std::collections::HashSet<usize>) {
    let out = |photos: &mut Value| -> bool {
        let Some(list) = photos.as_array_mut() else { return false };
        let before = list.len();
        list.retain(|tile| tile["n"].as_u64().is_none_or(|n| !gone.contains(&(n as usize))));
        list.len() != before
    };
    let mut count = 0;
    let mut day_out = |day: &mut Value| {
        if out(&mut day["photos"]) {
            if let Some(day) = day.as_object_mut() {
                day.remove("track");
            }
        }
        count += day["photos"].as_array().map_or(0, Vec::len);
    };
    for chapter in guest["chapters"].as_array_mut().into_iter().flatten() {
        out(&mut chapter["photos"]);
        chapter["count"] = json!(chapter["photos"].as_array().map_or(0, Vec::len));
        chapter["by_day"].as_array_mut().into_iter().flatten().for_each(&mut day_out);
    }
    guest["days"].as_array_mut().into_iter().flatten().for_each(&mut day_out);
    guest["count"] = json!(count);
}

async fn trip(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> Result<Response, Fail> {
    let share = share::find_kind(&server.store, &token, now(), "trip")?;

    paced(share.id, AT_ONCE, A_SECOND)?;
    let open = still(&server, share).await?;

    share::let_in(&open.share, &headers)?;
    Ok(robots(Json(laid(&server, &open).await?.guest)))
}

#[derive(Deserialize)]
struct Edge {
    edge: Option<u32>,
}

async fn picture(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    Path((token, n)): Path<(String, usize)>,
    Query(asked): Query<Edge>,
) -> Result<Response, Fail> {
    let share = share::find_kind(&server.store, &token, now(), "trip")?;
    paced(share.id, AT_ONCE, A_SECOND)?;
    let open = still(&server, share).await?;
    share::let_in(&open.share, &headers)?;
    let laid = laid(&server, &open).await?;
    let id = *laid.ids.get(n).ok_or_else(closed)?;

    let photo = server.home.photo(&open.owner, id, Level::Edit).map_err(|_| closed())?;
    let edits = crate::photos::edits(&server, &photo).await?;

    let cover = laid.guest["cover"].as_u64() == Some(n as u64);
    let (edge, edits) = match asked.edge.unwrap_or(LARGE).min(if cover { u32::MAX } else { LARGE }) {
        asked if asked <= SMALL => (SMALL, edits),
        asked if asked <= LARGE => (LARGE, edits),
        asked => (numa_io::thumbs::cover_edge(asked), numa_io::thumbs::developed(&photo.path, edits)),
    };
    let _turn = server.decodes.acquire().await.map_err(Fail::internal)?;
    let share = open.share.id;
    let bytes = tokio::task::spawn_blocking(move || {
        numa_io::thumbs::load(&photo.path, photo.mtime, edge, edits.as_deref())
            .and_then(|picture| crate::proof::jpeg(&picture, 85))
    })
    .await
    .map_err(Fail::internal)?

    .map_err(|err| {
        log::warn!("trip link {share}: {err}");
        Fail(StatusCode::UNPROCESSABLE_ENTITY, "Numa could not read this photograph.".into())
    })?;
    Ok(robots(([(header::CONTENT_TYPE, "image/jpeg")], bytes)))
}

fn tile_of((latitude, longitude): (f64, f64), z: u8) -> (u32, u32) {
    let n = f64::from(1u32 << z);
    let (x, y) = (
        (longitude + 180.0) / 360.0 * n,
        (1.0 - latitude.clamp(-85.0, 85.0).to_radians().tan().asinh() / std::f64::consts::PI) / 2.0 * n,
    );
    (x.floor().clamp(0.0, n - 1.0) as u32, y.floor().clamp(0.0, n - 1.0) as u32)
}

pub(crate) fn may_send(places: &[(f64, f64)], z: u8, x: u32, y: u32) -> bool {
    match z {
        0..=WORLD => true,
        z if z <= DETAIL => places.iter().any(|&place| {
            let (at_x, at_y) = tile_of(place, z);
            let reach = u32::from(z >= BESIDE);
            at_x.abs_diff(x) <= reach && at_y.abs_diff(y) <= reach
        }),
        _ => false,
    }
}

async fn places_of(server: &Arc<Server>, open: &Open) -> Result<Vec<(f64, f64)>, Fail> {
    if open.extra.follows {
        let key = open.key.clone();
        let chapters = server.home.ask(move |catalog| catalog.chapters(&key)).await?.map_err(Fail::internal)?;
        return Ok(chapters
            .iter()
            .filter_map(|chapter| chapter.place.as_ref())
            .map(|place| (place.latitude, place.longitude))
            .collect());
    }
    let kept = laid(server, open).await?;
    let at = |place: &Value| Some((place["position"][0].as_f64()?, place["position"][1].as_f64()?));
    let chapters = kept.guest["chapters"].as_array().into_iter().flatten();
    let mut places: Vec<(f64, f64)> = chapters.clone().filter_map(|chapter| at(&chapter["place"])).collect();

    let days = chapters
        .flat_map(|chapter| chapter["by_day"].as_array().into_iter().flatten())
        .chain(kept.guest["days"].as_array().into_iter().flatten());
    places.extend(
        days.flat_map(|day| day["track"].as_array().into_iter().flatten())
            .filter_map(|point| Some((point[0].as_f64()?, point[1].as_f64()?))),
    );
    Ok(places)
}

async fn tile(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    Path((token, z, x, y)): Path<(String, u8, u32, u32)>,
) -> Result<Response, Fail> {
    let open = open(&server, &token).await?;
    share::let_in(&open.share, &headers)?;
    if !open.extra.route {
        return Err(closed());
    }
    if !may_send(&places_of(&server, &open).await?, z, x, y) {
        return Ok(robots(StatusCode::NO_CONTENT));
    }
    let file = server.data.join(crate::map::FILE);
    let data = tokio::task::spawn_blocking(move || numa_io::map::tile(&file, z, x, y)).await.map_err(Fail::internal)?;
    Ok(match data {
        Some(data) if !data.is_empty() => robots((
            [(header::CONTENT_TYPE, "application/vnd.mapbox-vector-tile"), (header::CONTENT_ENCODING, "gzip")],
            data,
        )),
        _ => robots(StatusCode::NO_CONTENT),
    })
}

#[derive(Deserialize)]
struct New {
    route: Option<bool>,

    positions: Option<bool>,

    follows: Option<bool>,
    days: Option<i64>,

    password: Option<String>,
}

async fn settle(
    server: &Arc<Server>,
    me: &Account,
    key: &str,
    id: i64,
    (route, positions, follows): (bool, bool, bool),
) -> Result<(), Fail> {
    let kept = match follows {
        true => None,
        false => {
            let share = share::of(&server.store, id).ok_or_else(closed)?;
            let kept = lay(server, me, key, share.watermark, share.expires, (route, positions)).await?;
            Some(serde_json::to_string(&kept).map_err(Fail::internal)?)
        }
    };
    server
        .store
        .with(|conn| {
            conn.execute(
                "UPDATE shares SET route = ?2, follows = ?3, kept = ?4, positions = ?5 WHERE id = ?1",
                params![id, route, follows, kept, positions],
            )
        })
        .map_err(Fail::internal)?;
    Ok(())
}

async fn create(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Json(new): Json<New>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let asked = key.clone();
    let (kind, name) = server
        .home
        .ask(move |catalog| -> Result<_, String> {
            let name = catalog
                .albums()?
                .into_iter()
                .find(|(have, _)| *have == asked)
                .map(|(_, name)| name)
                .unwrap_or_default();
            Ok((catalog.album_kind(&asked)?, name))
        })
        .await?
        .map_err(Fail::internal)?;
    if kind != AlbumKind::Trip {
        return Err(Fail::bad("Only a trip has a link of its own."));
    }
    let days = new.days.unwrap_or(DAYS).clamp(1, MOST_DAYS);
    let pass = share::pass_of(new.password).await?;
    let (id, token) =
        share::add_kind(&server.store, &me.name, &name, &me.name, Some(&key), &[], days, ("trip", 0, 0, None))
            .map_err(Fail::internal)?;
    if pass.is_some() {
        server
            .store
            .with(|conn| conn.execute("UPDATE shares SET pass = ?2 WHERE id = ?1", params![id, pass]))
            .map_err(Fail::internal)?;
    }
    if let Err(err) = settle(
        &server,
        &me,
        &key,
        id,
        (new.route.unwrap_or(true), new.positions.unwrap_or(false), new.follows.unwrap_or(false)),
    )
    .await
    {
        let _ = server.store.with(|conn| {
            conn.execute_batch(&format!(
                "DELETE FROM share_tokens WHERE share = {id}; DELETE FROM shares WHERE id = {id};"
            ))
        });
        return Err(err);
    }
    let expires = share::of(&server.store, id).map(|share| share.expires);
    Ok(Json(crate::reach::with_base(
        json!({ "id": id, "link": format!("/t/{token}"), "expires": expires }),
        &server.store,
        peer,
        &headers,
    )))
}

async fn list(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Vec<Value>>, Fail> {
    seen(&server, &me, &key).await?;
    let rows = server
        .store
        .with(|conn| {
            let mut statement = conn.prepare(
                "SELECT id, made, expires, route, follows, positions, pass IS NOT NULL FROM shares
                 WHERE kind = 'trip' AND album = ?1 AND revoked IS NULL AND expires > ?2 AND (?3 OR owner = ?4) ORDER BY made DESC, id DESC",
            )?;
            let rows = statement.query_map(params![key, now(), me.admin, me.name], |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?, "made": row.get::<_, i64>(1)?, "expires": row.get::<_, i64>(2)?, "route": row.get::<_, i64>(3)? != 0,
                    "follows": row.get::<_, i64>(4)? != 0, "positions": row.get::<_, i64>(5)? != 0, "password": row.get::<_, i64>(6)? != 0,
                }))
            })?;
            rows.collect::<rusqlite::Result<Vec<Value>>>()
        })
        .map_err(Fail::internal)?;
    Ok(Json(rows))
}

async fn copy(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Path((key, id)): Path<(String, i64)>,
) -> Result<Json<Value>, Fail> {
    let share = share::of(&server.store, id)
        .filter(|share| share.kind == "trip" && share.album.as_deref() == Some(key.as_str()))
        .ok_or_else(closed)?;
    share::copy(&server, &me, &share, peer, &headers)
}

async fn invite(State(server): State<Arc<Server>>, Path(token): Path<String>) -> Result<Response, Fail> {
    Ok(share::invite(&open(&server, &token).await?.share))
}

async fn unlock(
    State(server): State<Arc<Server>>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(given): Json<share::Given>,
) -> Result<Response, Fail> {
    share::unlock(open(&server, &token).await?.share, peer, &headers, given).await
}

fn links_of(server: &Server, key: &str) -> Result<Vec<(i64, String, bool)>, Fail> {
    server
        .store
        .with(|conn| {
            let mut statement = conn.prepare("SELECT id, owner, follows FROM shares WHERE kind = 'trip' AND album = ?1 AND revoked IS NULL AND expires > ?2 ORDER BY id")?;
            let rows = statement.query_map(params![key, now()], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0)))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(Fail::internal)
}

fn words_of(guest: &Value) -> HashMap<String, String> {
    let mut words = HashMap::from([("".to_string(), guest["text"].as_str().unwrap_or_default().to_string())]);
    let chapters = guest["chapters"].as_array().into_iter().flatten();
    for chapter in chapters.clone() {
        let name = chapter["name"].as_str().unwrap_or_default();
        words.insert(format!("c {name}"), chapter["words"].as_str().unwrap_or_default().to_string());
    }
    let days = chapters
        .flat_map(|chapter| chapter["by_day"].as_array().into_iter().flatten())
        .chain(guest["days"].as_array().into_iter().flatten());
    for day in days.filter(|day| day["report"].is_string()) {
        words.insert(format!("d {}", day["day"]), day["report"].as_str().unwrap_or_default().to_string());
    }
    words
}

fn changes(published: &Kept, now: &Kept) -> Value {
    let (was, is): (std::collections::HashSet<_>, std::collections::HashSet<_>) =
        (published.ids.iter().collect(), now.ids.iter().collect());
    let (words_was, words_is) = (words_of(&published.guest), words_of(&now.guest));
    let words =
        words_is.iter().filter(|(at, text)| words_was.get(*at).map_or(!text.is_empty(), |old| old != *text)).count()
            + words_was.iter().filter(|(at, text)| !text.is_empty() && !words_is.contains_key(*at)).count();
    let names = |guest: &Value| {
        guest["chapters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|chapter| chapter["name"].as_str().map(str::to_string))
            .collect::<std::collections::HashSet<_>>()
    };
    let (chapters_was, chapters_is) = (names(&published.guest), names(&now.guest));
    json!({
        "added": is.difference(&was).count(), "removed": was.difference(&is).count(), "words": words,
        "chapters_added": chapters_is.difference(&chapters_was).count(), "chapters_removed": chapters_was.difference(&chapters_is).count(),
        "draft": published.guest != now.guest,
    })
}

async fn may_publish(server: &Arc<Server>, me: &Account, key: &str) -> Result<(), Fail> {
    seen(server, me, key).await?;
    let asked = key.to_string();
    let kind = server.home.ask(move |catalog| catalog.album_kind(&asked)).await?.map_err(Fail::internal)?;
    match kind {
        AlbumKind::Trip => Ok(()),
        _ => Err(Fail::bad("Only a trip has a link of its own.")),
    }
}

async fn publishing(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {
    may_publish(&server, &me, &key).await?;
    let links = links_of(&server, &key)?;
    let Some((id, owner, _)) = links.iter().find(|(_, _, follows)| !follows) else {
        return Ok(Json(json!({ "links": links.len(), "draft": false })));
    };
    let open = still(&server, share::of(&server.store, *id).ok_or_else(closed)?).await?;
    let published = laid(&server, &open).await?;
    let now = lay(
        &server,
        &share::owner(&server, owner).await?,
        &key,
        open.share.watermark.clone(),
        open.share.expires,
        (open.extra.route, open.extra.positions),
    )
    .await?;
    let mut said = changes(&published, &now);
    said["links"] = json!(links.len());
    Ok(Json(said))
}

async fn publish(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {
    may_publish(&server, &me, &key).await?;
    for (id, owner, _) in links_of(&server, &key)? {

        let Ok(open) = still(&server, share::of(&server.store, id).ok_or_else(closed)?).await else { continue };
        settle(
            &server,
            &share::owner(&server, &owner).await?,
            &key,
            id,
            (open.extra.route, open.extra.positions, false),
        )
        .await?;
    }
    publishing(State(server), Signed(me), Path(key)).await
}

pub fn routes() -> Router<Arc<Server>> {
    Router::new()
        .route("/t/{token}", get(|| async { file("text/html; charset=utf-8", include_bytes!("web/trip.html")) }))
        .route("/trip.js", get(|| async { file("text/javascript; charset=utf-8", include_bytes!("web/trip.js")) }))
        .route("/trip.css", get(|| async { file("text/css; charset=utf-8", include_bytes!("web/trip.css")) }))
        .route("/api/v1/t/{token}", get(trip))
        .route("/api/v1/t/{token}/{n}", get(picture))
        .route("/api/v1/t/{token}/map/{z}/{x}/{y}", get(tile))
        .route("/api/v1/t/{token}/pass", get(invite).post(unlock))
        .route("/api/v1/albums/{key}/links", get(list).post(create))
        .route("/api/v1/albums/{key}/links/{id}/copy", post(copy))
        .route("/api/v1/albums/{key}/publish", get(publishing).post(publish))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::album_sync::tests::json_of;
    use crate::share::tests::http::{account, ask, fixture, gallery_by, get};

    const KYOTO: [f64; 2] = [35.0116, 135.7681];
    const TOKYO: [f64; 2] = [35.6895, 139.6917];

    fn a_trip(name: &str, ids: &[i64]) -> (String, Vec<String>) {
        let sam = &fixture().sam;
        let (status, album) =
            json_of("POST", "/api/v1/photos/album", sam, json!({ "ids": ids, "name": name, "inside": true }));
        assert_eq!(status, 200, "{album}");
        let key = album["album"].as_str().unwrap().to_string();
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/kind"), sam, json!({ "kind": "trip" })).0, 200);
        let mut chapters = Vec::new();
        for (words, place) in [("Four days of walking.", KYOTO), ("", TOKYO)] {
            let (status, made) = json_of(
                "POST",
                &format!("/api/v1/albums/{key}/chapters"),
                sam,
                json!({ "name": if place == KYOTO { "Kyoto" } else { "Tokyo" } }),
            );
            assert_eq!(status, 200, "{made}");
            let chapter = made["key"].as_str().unwrap().to_string();
            let said = json!({ "words": words, "place": { "name": if place == KYOTO { "Kyoto" } else { "Tokyo" }, "position": place }, "days": [20_548, 20_550] });
            assert_eq!(json_of("PUT", &format!("/api/v1/chapters/{chapter}"), sam, said).0, 204);
            chapters.push(chapter);
        }
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/chapters/{}/photos", chapters[0]),
                sam,
                json!({ "ids": &ids[..1], "inside": true })
            )
            .0,
            200
        );
        (key, chapters)
    }

    fn link(who: &str, key: &str, wanted: Value) -> (i64, String) {
        let (status, made) = json_of("POST", &format!("/api/v1/albums/{key}/links"), who, wanted);
        assert_eq!(status, 200, "{made}");
        assert!(made["expires"].as_i64().unwrap() > now());
        (made["id"].as_i64().unwrap(), made["link"].as_str().unwrap().strip_prefix("/t/").unwrap().to_string())
    }

    fn captions() -> std::sync::MutexGuard<'static, ()> {
        static CAPTIONS: std::sync::Mutex<()> = std::sync::Mutex::new(());
        CAPTIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn not_open() -> Vec<u8> {
        get("/api/v1/t/not-a-token").body
    }

    fn assert_closed(path: &str) {
        let answer = get(path);
        assert_eq!((answer.status, answer.body), (404, not_open()), "{path}");
    }

    fn assert_ended(token: &str) {
        for path in [
            format!("/api/v1/t/{token}"),
            format!("/api/v1/t/{token}/0"),
            format!("/api/v1/t/{token}/map/3/1/2"),
            format!("/api/v1/t/{token}/pass"),
        ] {
            assert_closed(&path);
        }
    }

    #[test]
    fn a_trips_link_reads_its_chapters_and_every_photograph_is_a_picture() {
        let fixture = fixture();

        let (key, _) = a_trip("Link Shape Holiday", &fixture.ids[..2]);
        let (_, token) = link(&fixture.sam, &key, json!({ "days": 7 }));
        let page = get(&format!("/t/{token}"));
        assert_eq!(
            (page.status, page.header("x-robots-tag").is_some(), page.header("cache-control")),
            (200, true, Some("no-store"))
        );
        let answer = get(&format!("/api/v1/t/{token}"));
        assert_eq!(
            (answer.status, answer.header("cache-control"), answer.header("x-robots-tag").is_some()),
            (200, Some("no-store"), true)
        );
        let trip = answer.json();
        assert_eq!(
            (trip["name"].as_str(), trip["by"].as_str(), trip["route"].as_bool(), trip["count"].as_i64()),
            (Some("Link Shape Holiday"), Some("Sam"), Some(true), Some(2))
        );
        assert!(
            trip["expires"].as_i64().unwrap() <= now() + 7 * 86_400
                && trip["first"].as_i64().is_some()
                && trip["last"].as_i64().is_some()
        );

        assert!((350..400).contains(&trip["km"].as_i64().unwrap()), "{trip}");
        let chapters = trip["chapters"].as_array().unwrap();
        assert_eq!(chapters.len(), 2);
        assert_eq!(
            (chapters[0]["name"].as_str(), chapters[0]["words"].as_str(), chapters[0]["count"].as_i64()),
            (Some("Kyoto"), Some("Four days of walking."), Some(1))
        );

        let days = chapters[0]["days"].as_array().unwrap();
        assert!(days[0] == 20_548 && days[1].as_i64().unwrap() >= 20_550, "{days:?}");
        assert_eq!(
            (chapters[0]["place"]["name"].as_str(), chapters[0]["place"]["position"].clone()),
            (Some("Kyoto"), json!(KYOTO))
        );
        assert_eq!(
            (chapters[0]["photos"][0]["n"].as_i64(), chapters[0]["photos"][0]["aspect"].is_number()),
            (Some(0), true)
        );
        assert_eq!(
            (chapters[1]["photos"].clone(), chapters[1]["count"].as_i64()),
            (json!([]), Some(0)),
            "what is ahead is listed"
        );
        let days = trip["days"].as_array().unwrap();
        let loose: Vec<i64> = days
            .iter()
            .flat_map(|day| day["photos"].as_array().unwrap())
            .map(|photo| photo["n"].as_i64().unwrap())
            .collect();
        assert_eq!(loose, [1], "the days go on where the chapters stopped");
        assert!(days[0]["day"].as_str().unwrap().len() == 10 && days[0]["places"].is_array());

        assert_eq!(
            json_of("PUT", &format!("/api/v1/albums/{key}/text"), &fixture.sam, json!({ "text": "Two **cities**." })).0,
            200
        );
        let day = chapters[0]["by_day"][0]["day"].as_str().unwrap().to_string();
        let page = json_of("GET", &format!("/api/v1/albums/{key}/page"), &fixture.sam, Value::Null).1;

        let photo_day = page["chapters"][0]["by_day"]
            .as_array()
            .unwrap()
            .iter()
            .find(|have| have["day"].as_str() == Some(day.as_str()))
            .expect("the guest's day is on the page");
        let (kyoto, first) =
            (page["chapters"][0]["key"].as_str().unwrap().to_string(), photo_day["number"].as_i64().unwrap());
        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/albums/{key}/days/{first}"),
                &fixture.sam,
                json!({ "chapter": kyoto, "text": "Gardens, *all morning*." })
            )
            .0,
            200
        );
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/albums/{key}/days"),
                &fixture.sam,
                json!({ "chapter": kyoto, "day": first + 1 })
            )
            .0,
            204
        );

        assert_eq!(json_of("POST", &format!("/api/v1/albums/{key}/publish"), &fixture.sam, Value::Null).0, 200);
        let told = get(&format!("/api/v1/t/{token}")).json();
        assert_eq!(
            (told["text"].as_str(), told["spans"][0]["lines"][0][1]["bold"].as_bool()),
            (Some("Two **cities**."), Some(true))
        );
        let kyoto_days = told["chapters"][0]["by_day"].as_array().unwrap();
        assert_eq!(kyoto_days.len(), 1, "the written day without words is left out: {kyoto_days:?}");
        assert_eq!(
            (kyoto_days[0]["report"].as_str(), kyoto_days[0]["spans"][0]["lines"][0][1]["italic"].as_bool()),
            (Some("Gardens, *all morning*."), Some(true))
        );
        assert_eq!(
            kyoto_days[0]["photos"][0]["n"], told["chapters"][0]["photos"][0]["n"],
            "a photograph in a chapter and its day is one picture"
        );
        assert_eq!(told["count"].as_i64(), Some(2));

        for n in 0..2 {
            let picture = get(&format!("/api/v1/t/{token}/{n}"));
            assert_eq!(
                (picture.status, picture.header("content-type"), picture.header("cache-control")),
                (200, Some("image/jpeg"), Some("no-store")),
                "n = {n}"
            );
            let long = image::load_from_memory(&picture.body).unwrap();
            assert_eq!(long.width().max(long.height()), 2048);
        }
        let small = image::load_from_memory(&get(&format!("/api/v1/t/{token}/0?edge=1024")).body).unwrap();
        assert_eq!(small.width().max(small.height()), 1024);
        let odd = image::load_from_memory(&get(&format!("/api/v1/t/{token}/0?edge=500")).body).unwrap();
        assert_eq!(odd.width().max(odd.height()), 1024, "anything else is one of the two");
        assert_closed(&format!("/api/v1/t/{token}/2"));
    }

    #[test]
    fn a_trips_link_says_no_names() {
        let fixture = fixture();
        let (key, chapters) = a_trip("Link Names Holiday", &fixture.ids);
        let _captions = captions();
        let caption = "From the hotel roof.";
        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/photos/{}/caption", fixture.ids[0]),
                &fixture.sam,
                json!({ "caption": caption })
            )
            .0,
            200
        );
        for wanted in [
            json!({}),
            json!({ "route": false }),
            json!({ "follows": false }),
            json!({ "route": false, "follows": false }),
        ] {
            let (_, token) = link(&fixture.sam, &key, wanted.clone());
            let text = String::from_utf8(get(&format!("/api/v1/t/{token}")).body).unwrap();
            assert!(text.contains(caption), "the caption is the guest's: {wanted}");
            let mut hidden: Vec<String> = [
                "DSC_0001",
                "DSC_0002",
                "DSC_0003",
                "IMG_0100",
                "Annas Wedding",
                ".jpg",
                "/photos",
                "\"id\"",
                "\"key\"",
            ]
            .iter()
            .map(|text| text.to_string())
            .collect();
            hidden.push(key.clone());
            hidden.extend(chapters.clone());
            hidden.extend(fixture.ids.iter().map(|id| id.to_string()));
            for name in hidden {
                assert!(!text.contains(&name), "{name} in {wanted}: {text}");
            }
        }
        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/photos/{}/caption", fixture.ids[0]),
                &fixture.sam,
                json!({ "caption": "" })
            )
            .0,
            200
        );
    }

    #[test]
    fn a_link_with_the_map_off_has_no_places_and_no_tiles() {
        let fixture = fixture();
        let (key, _) = a_trip("Link No Map Holiday", &fixture.ids);
        let (_, token) = link(&fixture.sam, &key, json!({ "route": false }));
        let answer = get(&format!("/api/v1/t/{token}"));
        let text = String::from_utf8(answer.body.clone()).unwrap();
        let trip = answer.json();
        assert_eq!((trip["route"].as_bool(), trip["km"].is_null()), (Some(false), true));
        assert!(!text.contains("position") && !text.contains("35.0") && !text.contains("135.7"), "{text}");
        for chapter in trip["chapters"].as_array().unwrap() {
            assert!(chapter["place"].is_null(), "{chapter}");
        }
        assert_eq!(trip["chapters"][0]["name"], "Kyoto", "a chapter made from a place is still called by it");
        let days = trip["chapters"][0]["days"].as_array().unwrap();
        assert!(
            days[0] == 20_548 && days[1].as_i64().unwrap() >= 20_550,
            "its days are dates, widened to its photographs': {days:?}"
        );
        for day in trip["days"].as_array().unwrap() {
            assert_eq!(day["places"], json!([]));
        }
        assert_closed(&format!("/api/v1/t/{token}/map/3/1/2"));
        assert_closed(&format!("/api/v1/t/{token}/map/0/0/0"));
        let (_, with) = link(&fixture.sam, &key, json!({}));
        let on = get(&format!("/api/v1/t/{with}/map/3/1/2"));
        assert!(matches!(on.status, 200 | 204), "{}", on.status);
        assert_eq!(on.header("cache-control"), Some("no-store"));
    }

    #[test]
    fn a_link_sends_only_the_tiles_a_places_view_needs() {
        let places = [(35.0116, 135.7681)];
        for z in 0..=6 {
            assert!(may_send(&[], z, 0, 0), "the world at zoom {z}");
        }
        for z in [7, 9, 10, 14] {
            let (x, y) = tile_of(places[0], z);
            assert!(may_send(&places, z, x, y), "its own tile at {z}");
            assert!(!may_send(&[], z, x, y), "no place, no tile at {z}");
        }
        let (x, y) = tile_of(places[0], 10);
        assert!(
            may_send(&places, 10, x + 1, y) && may_send(&places, 10, x, y - 1) && may_send(&places, 10, x + 1, y + 1),
            "beside it at 10"
        );
        let (x, y) = tile_of(places[0], 9);
        assert!(!may_send(&places, 9, x + 1, y) && !may_send(&places, 9, x, y + 1), "not beside it at 9");
        let (x, y) = tile_of(places[0], 14);
        assert!(may_send(&places, 14, x - 1, y + 1) && !may_send(&places, 14, x + 2, y), "one beside at 14, not two");
        for z in 7..=14 {
            assert!(!may_send(&places, z, 0, 0), "a far tile at {z}");
            let (x, y) = tile_of((-33.9, 151.2), z);
            assert!(!may_send(&places, z, x, y), "the other side of the world at {z}");
        }
        assert!(!may_send(&places, 15, 0, 0), "beyond the map's detail");
        assert_eq!(tile_of((0.0, 0.0), 1), (1, 1));
        assert_eq!(tile_of((89.0, -181.0), 3), (0, 0), "off the map is clamped to its edge");
    }

    #[test]
    fn kinds_of_links_do_not_cross() {
        let fixture = fixture();
        let (key, _) = a_trip("Link Kinds Holiday", &fixture.ids);
        let (_, token) = link(&fixture.sam, &key, json!({}));
        let (_, proof) = gallery_by(&fixture.sam, json!({ "ids": &fixture.ids[..2] }));
        assert_eq!(get(&format!("/api/v1/s/{proof}")).status, 200, "the proof opens as a proof");
        for path in [
            format!("/api/v1/s/{token}"),
            format!("/api/v1/s/{token}/0"),
            format!("/api/v1/c/{token}"),
            format!("/api/v1/t/{proof}"),
            format!("/api/v1/t/{proof}/0"),
            format!("/api/v1/t/{proof}/map/3/1/2"),
        ] {
            let (answer, unknown) = (get(&path), get(&path.replace(&token, "unknown").replace(&proof, "unknown")));
            assert_eq!((answer.status, answer.body), (unknown.status, unknown.body), "{path}");
        }
        assert_eq!(get(&format!("/api/v1/t/{token}")).status, 200);
    }

    #[test]
    fn a_link_ends_when_it_is_revoked_runs_out_or_its_trip_goes() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (key, _) = a_trip("Link Ends Holiday", &fixture.ids);
        let (revoked, a) = link(sam, &key, json!({}));
        let (late, b) = link(sam, &key, json!({}));
        let (_, c) = link(sam, &key, json!({ "follows": false }));
        for token in [&a, &b, &c] {
            assert_eq!(get(&format!("/api/v1/t/{token}/0")).status, 200);
        }
        assert_eq!(json_of("POST", &format!("/api/v1/shares/{revoked}/revoke"), sam, Value::Null).0, 204);
        fixture
            .server
            .store
            .with(|conn| conn.execute("UPDATE shares SET expires = ?2 WHERE id = ?1", params![late, now() - 1]))
            .unwrap();
        assert_ended(&a);
        assert_ended(&b);

        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/kind"), sam, json!({ "kind": "album" })).0, 200);
        assert_ended(&c);
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/kind"), sam, json!({ "kind": "trip" })).0, 200);
        assert_eq!(get(&format!("/api/v1/t/{c}")).status, 200);
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}"), sam, Value::Null).0, 200);
        assert_ended(&c);
    }

    #[test]
    fn only_who_may_change_a_trip_makes_or_lists_its_links() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (key, _) = a_trip("Link Whose Holiday", &fixture.ids);
        let (id, _) = link(sam, &key, json!({ "route": false, "follows": false }));
        let path = format!("/api/v1/albums/{key}/links");
        let looker = account("Link Looker", Level::View);
        let editor = account("Link Editor", Level::Edit);
        let stranger = account("Link Stranger", Level::None);
        for who in [&looker, &editor] {
            assert_eq!(json_of("POST", &path, who, json!({})).0, 403);
            assert_eq!(json_of("GET", &path, who, Value::Null).0, 403, "another's links are not listed");
        }
        assert_eq!(json_of("POST", &path, &stranger, json!({})).0, 404);
        assert_eq!(json_of("GET", &path, &stranger, Value::Null).0, 404);
        assert_eq!(ask("POST", &path, None, "{}", "").status, 401);
        assert_eq!(
            json_of("POST", &format!("/api/v1/shares/{id}/revoke"), &looker, Value::Null).0,
            404,
            "and ends none"
        );

        let (status, listed) = json_of("GET", &path, sam, Value::Null);
        let listed = listed.as_array().unwrap().clone();
        assert_eq!(
            (
                status,
                listed.len(),
                listed[0]["id"].as_i64(),
                listed[0]["route"].as_bool(),
                listed[0]["follows"].as_bool()
            ),
            (200, 1, Some(id), Some(false), Some(false))
        );
        assert!(listed[0]["made"].is_number() && listed[0]["expires"].is_number());
        assert!(!listed[0].to_string().contains("token") && !listed[0].to_string().contains("/t/"), "never the token");

        let album = a_plain("Link Plain Album", &fixture.ids);
        let (status, refused) = json_of("POST", &format!("/api/v1/albums/{album}/links"), sam, json!({}));
        assert_eq!((status, refused["error"].as_str()), (400, Some("Only a trip has a link of its own.")));
        let (status, made) = json_of("POST", &path, sam, json!({ "days": 4000 }));
        assert_eq!(status, 200, "a longer wish is a year");
        assert!(made["expires"].as_i64().unwrap() <= now() + 365 * 86_400 + 5);
        assert_eq!(json_of("GET", &path, sam, Value::Null).1.as_array().unwrap().len(), 2);
        assert_eq!(json_of("POST", &format!("/api/v1/shares/{id}/revoke"), sam, Value::Null).0, 204);
        assert_eq!(
            json_of("GET", &path, sam, Value::Null).1.as_array().unwrap().len(),
            1,
            "an ended link is not listed"
        );
    }

    fn a_plain(name: &str, ids: &[i64]) -> String {
        let (status, album) = json_of(
            "POST",
            "/api/v1/photos/album",
            &fixture().sam,
            json!({ "ids": ids, "name": name, "inside": true }),
        );
        assert_eq!(status, 200, "{album}");
        album["album"].as_str().unwrap().to_string()
    }

    #[test]
    fn a_link_that_follows_shows_what_is_added_and_a_kept_one_does_not() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (key, _) = a_trip("Link Follows Holiday", &fixture.ids[..1]);
        let _captions = captions();
        let (_, follows) = link(sam, &key, json!({ "follows": true }));
        let (_, kept) = link(sam, &key, json!({ "follows": false }));
        let (before, kept_before) =
            (get(&format!("/api/v1/t/{follows}")).json(), get(&format!("/api/v1/t/{kept}")).json());
        assert_eq!((before["count"].as_i64(), before["chapters"].as_array().unwrap().len()), (Some(1), 2));
        assert_eq!(before["chapters"], kept_before["chapters"]);

        let (status, added) =
            json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Osaka" }));
        assert_eq!(status, 200);
        let osaka = added["key"].as_str().unwrap().to_string();
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/chapters/{osaka}/photos"),
                sam,
                json!({ "ids": [fixture.ids[1]], "inside": true })
            )
            .0,
            200
        );

        let (now_follows, now_kept) =
            (get(&format!("/api/v1/t/{follows}")).json(), get(&format!("/api/v1/t/{kept}")).json());
        assert_eq!((now_follows["count"].as_i64(), now_follows["chapters"].as_array().unwrap().len()), (Some(2), 3));
        assert_eq!(now_follows["chapters"][2]["name"], "Osaka");
        assert_eq!(now_kept, kept_before, "kept is the trip as it was");
        assert_eq!(get(&format!("/api/v1/t/{follows}/1")).status, 200);
        assert_closed(&format!("/api/v1/t/{kept}/1"));
        assert_eq!(get(&format!("/api/v1/t/{kept}/0")).status, 200, "a kept link still serves its own n");

        assert!(matches!(get(&format!("/api/v1/t/{kept}/map/3/1/2")).status, 200 | 204));
    }

    #[test]
    fn a_link_leaves_out_what_its_owner_may_no_longer_edit() {
        let fixture = fixture();
        let owner = "Link Owner";
        let token = account(owner, Level::Edit);
        let (status, album) = json_of(
            "POST",
            "/api/v1/photos/album",
            &token,
            json!({ "ids": &fixture.ids, "name": "Link Owner Holiday", "inside": true }),
        );
        assert_eq!(status, 200, "{album}");
        let key = album["album"].as_str().unwrap().to_string();
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/kind"), &token, json!({ "kind": "trip" })).0, 200);
        let (_, link_token) = link(&token, &key, json!({}));
        assert_eq!(get(&format!("/api/v1/t/{link_token}")).json()["count"], 3);

        fixture
            .server
            .store
            .set_grants(owner, &crate::grants::Grants { access: Level::View, ..Default::default() })
            .unwrap();
        let shrunk = get(&format!("/api/v1/t/{link_token}")).json();
        assert_eq!((shrunk["count"].as_i64(), shrunk["chapters"].as_array().unwrap().len()), (Some(0), 0), "{shrunk}");
        assert!(!shrunk.to_string().contains("\"n\""), "and the published trip lists none of them: {shrunk}");
        assert_closed(&format!("/api/v1/t/{link_token}/0"));
        fixture
            .server
            .store
            .set_grants(owner, &crate::grants::Grants { access: Level::Edit, ..Default::default() })
            .unwrap();
        assert_eq!(get(&format!("/api/v1/t/{link_token}")).json()["count"], 3, "and they are back with the right");

        fixture
            .server
            .store
            .with(|conn| {
                conn.execute(
                    "UPDATE shares SET owner = 'Nobody Here' WHERE token = ?1",
                    [crate::auth::digest(&link_token)],
                )
            })
            .unwrap();
        assert_ended(&link_token);
    }

    #[test]
    fn the_picture_carries_its_pixels_and_the_reservation_and_nothing_else() {
        let fixture = fixture();
        let (key, _) = a_trip("Link Picture Holiday", &fixture.ids);
        let (_, token) = link(&fixture.sam, &key, json!({}));
        let bytes = get(&format!("/api/v1/t/{token}/0")).body;
        assert_eq!(&bytes[..2], &[0xff, 0xd8], "a JPEG");
        let holds = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
        for needle in [
            "Exif",
            "GPS",
            "DSC_0001",
            "Annas Wedding",
            "Link Picture Holiday",
            "dc:description",
            "dc:subject",
            "xmp:Rating",
        ] {
            assert!(!holds(needle.as_bytes()), "{needle}");
        }
        assert!(holds(b"DMI-PROHIBITED-AIMLTRAINING"), "the reservation every file Home sends carries");
    }

    #[test]
    fn a_link_asked_too_much_says_wait_and_is_not_closed() {
        let fixture = fixture();
        let (key, _) = a_trip("Link Pace Holiday", &fixture.ids);
        let (id, token) = link(&fixture.sam, &key, json!({}));
        assert_eq!(get(&format!("/api/v1/t/{token}")).status, 200);

        share::spend(id, 60.0 * A_SECOND);
        for path in [format!("/api/v1/t/{token}"), format!("/api/v1/t/{token}/0")] {
            let answer = get(&path);
            assert_eq!(answer.status, 429, "{path}");
            assert_ne!(answer.body, not_open(), "{path}");
        }

        assert!(matches!(get(&format!("/api/v1/t/{token}/map/0/0/0")).status, 200 | 204));
    }

    #[test]
    fn the_proofs_list_does_not_hold_a_trips_link() {
        let fixture = fixture();
        let (key, _) = a_trip("Link Proofs Holiday", &fixture.ids);
        let (id, _) = link(&fixture.sam, &key, json!({}));
        let proof = gallery_by(&fixture.sam, json!({ "ids": &fixture.ids[..1] }));
        let listed = ask("GET", "/api/v1/shares", Some(&fixture.sam), "", "").json();
        let ids: Vec<i64> = listed.as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect();
        assert!(!ids.contains(&id) && ids.contains(&proof.0), "{ids:?}");

        let (status, again) = json_of("POST", &format!("/api/v1/shares/{id}/link"), &fixture.sam, Value::Null);
        assert_eq!(status, 200);
        assert!(again["link"].as_str().unwrap().starts_with("/t/"), "{again}");
    }

    #[test]
    fn a_link_shows_what_was_published_until_publish() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (key, _) = a_trip("Link Publish Holiday", &fixture.ids[..1]);
        let path = format!("/api/v1/albums/{key}/publish");
        assert_eq!(json_of("GET", &path, sam, Value::Null).1, json!({ "links": 0, "draft": false }));
        let (_, token) = link(sam, &key, json!({}));
        let (status, state) = json_of("GET", &path, sam, Value::Null);
        assert_eq!(
            (status, state["links"].as_i64(), state["draft"].as_bool()),
            (200, Some(1), Some(false)),
            "the first share publishes: {state}"
        );
        let before = get(&format!("/api/v1/t/{token}")).json();

        assert_eq!(
            json_of(
                "POST",
                "/api/v1/photos/album",
                sam,
                json!({ "ids": &fixture.ids[1..2], "album": key, "inside": true })
            )
            .0,
            200
        );
        assert_eq!(
            json_of("PUT", &format!("/api/v1/albums/{key}/text"), sam, json!({ "text": "Half a sentence" })).0 / 100,
            2
        );
        assert_eq!(json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Osaka" })).0, 200);
        let (_, state) = json_of("GET", &path, sam, Value::Null);
        assert_eq!(
            (
                state["draft"].as_bool(),
                state["added"].as_i64(),
                state["removed"].as_i64(),
                state["words"].as_i64(),
                state["chapters_added"].as_i64()
            ),
            (Some(true), Some(1), Some(0), Some(1), Some(1)),
            "{state}"
        );
        assert_eq!(get(&format!("/api/v1/t/{token}")).json(), before, "the link still shows what was published");
        assert_eq!(get(&format!("/api/v1/t/{token}/1")).status, 404);

        let looker = account("Publish Looker", Level::View);
        assert_eq!(json_of("POST", &path, &looker, Value::Null).0, 403, "who may only look publishes nothing");
        let (status, state) = json_of("POST", &path, sam, Value::Null);
        assert_eq!((status, state["draft"].as_bool()), (200, Some(false)), "{state}");
        let after = get(&format!("/api/v1/t/{token}")).json();
        assert_eq!((after["count"].as_i64(), after["text"].as_str()), (Some(2), Some("Half a sentence")));
        assert_eq!(get(&format!("/api/v1/t/{token}/1")).status, 200);
    }

    #[test]
    fn a_link_with_a_password_opens_to_a_browser_that_gave_it() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (key, _) = a_trip("Link Password Holiday", &fixture.ids[..1]);
        let (id, token) = link(sam, &key, json!({ "password": "blue door" }));
        let paths =
            [format!("/api/v1/t/{token}"), format!("/api/v1/t/{token}/0"), format!("/api/v1/t/{token}/map/3/1/2")];
        for path in &paths {
            assert_eq!(get(path).status, 401, "{path}");
        }
        let listed = json_of("GET", &format!("/api/v1/albums/{key}/links"), sam, Value::Null).1;
        assert_eq!(listed[0]["password"], true);
        let unlock = format!("/api/v1/t/{token}/pass");
        assert_eq!(ask("POST", &unlock, None, &json!({ "password": "red door" }).to_string(), "").status, 401);
        let given = ask("POST", &unlock, None, &json!({ "password": "blue door" }).to_string(), "");
        assert_eq!(given.status, 204);
        let cookie = given.header("set-cookie").unwrap().split(';').next().unwrap().to_string();
        assert!(!cookie.contains("blue"), "the cookie is not the password");
        let with = format!("Cookie: {cookie}\r\n");
        for path in &paths[..2] {
            assert_eq!(ask("GET", path, None, "", &with).status, 200, "{path}");
        }
        assert_eq!(
            json_of("PUT", &format!("/api/v1/shares/{id}/password"), sam, json!({ "password": "green door" })).0,
            204
        );
        assert_eq!(ask("GET", &paths[0], None, "", &with).status, 401, "a changed password closes the old browser");
        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/shares/{id}/password"),
                &account("Password Stranger", Level::Edit),
                json!({ "password": null })
            )
            .0,
            404
        );
        assert_eq!(json_of("PUT", &format!("/api/v1/shares/{id}/password"), sam, json!({ "password": null })).0, 204);
        assert_eq!(get(&paths[0]).status, 200, "none: open to whoever has the link");

        let (gallery, proof) = gallery_by(sam, json!({ "ids": &fixture.ids[..1] }));
        assert_eq!(
            json_of("PUT", &format!("/api/v1/shares/{gallery}/password"), sam, json!({ "password": "blue door" })).0,
            204
        );
        assert_eq!(get(&format!("/api/v1/s/{proof}")).status, 401);
        let given =
            ask("POST", &format!("/api/v1/s/{proof}/pass"), None, &json!({ "password": "blue door" }).to_string(), "");
        let cookie = given.header("set-cookie").unwrap().split(';').next().unwrap().to_string();
        assert_eq!(ask("GET", &format!("/api/v1/s/{proof}"), None, "", &format!("Cookie: {cookie}\r\n")).status, 200);
        assert_eq!(
            ask("GET", &format!("/api/v1/t/{token}"), None, "", &format!("Cookie: {cookie}\r\n")).status,
            200,
            "one link's cookie is its own"
        );
    }

    #[test]
    fn a_link_shows_positions_only_when_asked_and_with_the_map() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (key, _) = a_trip("Link Positions Holiday", &fixture.ids[..1]);
        for (wanted, shown) in [
            (json!({}), false),
            (json!({ "positions": true, "route": false }), false),
            (json!({ "positions": true }), true),
        ] {
            let (_, token) = link(sam, &key, wanted.clone());
            let trip = get(&format!("/api/v1/t/{token}")).json();
            assert_eq!(trip["tracks"].as_bool(), Some(shown), "{wanted}");
            if !shown {
                assert!(!trip.to_string().contains("\"track\""), "{wanted}");
            }
        }
    }

    #[test]
    fn a_copied_link_opens_beside_the_old_and_ends_with_it() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (key, _) = a_trip("Link Copy Holiday", &fixture.ids[..1]);
        let (id, old) = link(sam, &key, json!({ "password": "blue door" }));
        let path = format!("/api/v1/albums/{key}/links/{id}/copy");
        let (status, copied) = json_of("POST", &path, sam, Value::Null);
        assert_eq!(status, 200, "{copied}");
        assert_eq!(copied["id"].as_i64(), Some(id));
        let new = copied["link"].as_str().unwrap().strip_prefix("/t/").unwrap().to_string();
        assert_ne!(new, old);
        for token in [&old, &new] {
            assert_eq!(get(&format!("/api/v1/t/{token}")).status, 401, "the same link, with its password");
        }
        let given =
            ask("POST", &format!("/api/v1/t/{new}/pass"), None, &json!({ "password": "blue door" }).to_string(), "");
        let cookie = format!("Cookie: {}\r\n", given.header("set-cookie").unwrap().split(';').next().unwrap());
        for token in [&old, &new] {
            assert_eq!(ask("GET", &format!("/api/v1/t/{token}/0"), None, "", &cookie).status, 200);
        }
        assert_closed(&format!("/api/v1/s/{new}"));
        assert_eq!(
            json_of("GET", &format!("/api/v1/albums/{key}/links"), sam, Value::Null).1.as_array().unwrap().len(),
            1,
            "still one link"
        );

        let stranger = account("Copy Stranger", Level::Edit);
        assert_eq!(json_of("POST", &path, &stranger, Value::Null).0, 404, "not theirs to copy");
        assert_eq!(json_of("POST", &format!("/api/v1/shares/{id}/copy"), &stranger, Value::Null).0, 404);
        assert_eq!(ask("POST", &path, None, "", "").status, 401);
        let other = a_plain("Link Copy Other", &fixture.ids[..1]);
        assert_eq!(
            json_of("POST", &format!("/api/v1/albums/{other}/links/{id}/copy"), sam, Value::Null).0,
            404,
            "under another album"
        );

        assert_eq!(json_of("POST", &format!("/api/v1/shares/{id}/revoke"), sam, Value::Null).0, 204);
        assert_ended(&old);
        assert_ended(&new);
        assert_eq!(json_of("POST", &path, sam, Value::Null).0, 404, "an ended link makes no copy");
    }

    #[test]
    fn a_proofs_link_copies_and_an_older_link_still_opens() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (id, old) = gallery_by(sam, json!({ "ids": &fixture.ids[..1] }));
        let (status, copied) = json_of("POST", &format!("/api/v1/shares/{id}/copy"), sam, Value::Null);
        assert_eq!(status, 200, "{copied}");
        let new = copied["link"].as_str().unwrap().strip_prefix("/s/").expect("a proof's link").to_string();
        for token in [&old, &new] {
            assert_eq!(get(&format!("/api/v1/s/{token}")).status, 200);
        }
        assert_eq!(json_of("POST", &format!("/api/v1/shares/{id}/link"), sam, Value::Null).0, 200);
        for token in [&old, &new] {
            assert_eq!(get(&format!("/api/v1/s/{token}")).status, 404, "New Link stops every older address");
        }

        let (older, token) = gallery_by(sam, json!({ "ids": &fixture.ids[..1] }));
        let store = &fixture.server.store;
        store.with(|conn| conn.execute("DELETE FROM share_tokens WHERE share = ?1", [older])).unwrap();
        assert_eq!(get(&format!("/api/v1/s/{token}")).status, 404);
        share::tables(store).unwrap();
        assert_eq!(get(&format!("/api/v1/s/{token}")).status, 200, "taken over at start");
    }
}
