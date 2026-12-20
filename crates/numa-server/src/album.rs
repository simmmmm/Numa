use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use numa_io::album_export::{long_edge, Album as ExportAlbum, Folders, Shot as ExportShot};
use numa_io::album_page::{grid_sections, is_grid, lay_out, short, town_at, DayLayout, Facts, Layout};
use numa_io::catalog::{library_of, AlbumChapter, AlbumKind, ChapterPlace, Clock, Photo};
use numa_io::chapters::{Shot, Town};
use numa_io::markdown::parse;
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

use crate::auth::Signed;
use crate::grants::Level;
use crate::home::when;
use crate::map::Spot;
use crate::store::Account;
use crate::timeline::{chosen, seen, Marks, Wanted};
use crate::{Fail, Server};

const MOST_FOUND: usize = 8;

#[derive(Deserialize, Default)]
pub struct Narrow {
    flag: Option<String>,
    rating: Option<u8>,

    #[serde(skip)]
    pub(crate) link: bool,

    trips: Option<u8>,
}

impl Narrow {

    pub(crate) fn link() -> Self {
        Narrow { link: true, ..Narrow::default() }
    }
}

pub(crate) struct Loaded {
    key: String,
    pub name: String,
    pub kind: AlbumKind,

    pub text: String,
    may_change: bool,

    writes_days: bool,
    looking: bool,
    pub photos: Vec<Photo>,
    pub captions: HashMap<i64, String>,
    pub chapters: Vec<AlbumChapter>,
    pub layout: Layout,

    pub positions: HashMap<i64, (f32, f32)>,
}

pub(crate) fn shots_of(
    photos: &[Photo],
    spots: &HashMap<i64, Option<Spot>>,
    captions: &HashMap<i64, String>,
    memo: &mut HashMap<(u32, u32), Option<Town>>,
) -> Vec<Shot> {
    photos
        .iter()
        .map(|photo| Shot {
            id: photo.id,
            taken: when(photo),
            town: town_at(spots.get(&photo.id).copied().flatten().map(|spot| spot.at), memo),
            captioned: captions.contains_key(&photo.id),
            picked: crate::photos::flag_name(photo.flag) == "pick",
            rank: numa_io::folder_card::rank_of(photo),
        })
        .collect()
}

async fn may_change(server: &Arc<Server>, me: &Account, key: &str) -> Result<bool, Fail> {
    match seen(server, me, key).await {
        Ok(()) => Ok(true),
        Err(Fail(StatusCode::NOT_FOUND, why)) => Err(Fail(StatusCode::NOT_FOUND, why)),
        Err(_) => Ok(false),
    }
}

async fn grid(server: &Arc<Server>, me: &Account, key: &str, trips: bool) -> Result<Option<Value>, Fail> {
    let may_change = may_change(server, me, key).await?;
    let asked = key.to_string();
    let (name, kind, chapters, chapter_of, text) = server
        .home
        .ask(move |catalog| -> Result<_, String> {
            let name = catalog
                .albums()?
                .into_iter()
                .find(|(have, _)| *have == asked)
                .map(|(_, name)| name)
                .unwrap_or_default();
            Ok((
                name,
                catalog.album_kind(&asked)?,
                catalog.chapters(&asked)?,
                catalog.chapter_of(&asked)?,
                catalog.album_text(&asked)?,
            ))
        })
        .await?
        .map_err(Fail::internal)?;
    let kind = if kind == AlbumKind::Trip && !trips { AlbumKind::Album } else { kind };
    if kind == AlbumKind::Trip {
        return Ok(None);
    }
    let mut photos = chosen(server, me, &Wanted::of_album(key, None, None)).await?;
    photos.sort_by_key(|photo| (when(photo), photo.id));
    let times: Vec<i64> = photos.iter().map(when).collect();
    let ids: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
    let hidden = crate::album_sync::hidden(server, me, key, &ids).await?;
    let sections: Vec<Value> = grid_sections(&chapters, &chapter_of, &ids)
        .into_iter()
        .map(|section| json!({ "chapter": section.chapter.as_deref().unwrap_or(numa_io::catalog::NO_CHAPTER), "name": section.name, "count": section.ids.len() }))
        .collect();
    Ok(is_grid(kind, times.len()).then(|| {
        json!({
            "key": key, "name": name, "kind": kind.name(), "may_change": may_change, "count": times.len(), "first": times.iter().min(), "last": times.iter().max(), "grid": true,
            "sections": sections,

            "chapters": chapters.iter().map(|chapter| json!({ "key": chapter.key, "name": chapter.name })).collect::<Vec<_>>(),
            "text": text, "spans": parse(&text),
            "text_limit": numa_io::markdown::TEXT_LIMIT, "text_full": numa_io::markdown::at_limit(), "hidden": hidden,
        })
    }))
}

pub(crate) async fn load(server: &Arc<Server>, me: &Account, key: &str, narrow: &Narrow) -> Result<Loaded, Fail> {
    let may_change = may_change(server, me, key).await?;
    let writes_days = may_change || crate::shared::is_person(&server.store, me, key, true);
    let filtered = narrow.flag.as_deref().is_some_and(|flag| !flag.trim().is_empty())
        || narrow.rating.is_some_and(|stars| stars > 0);
    let mut photos = chosen(server, me, &Wanted::of_album(key, narrow.flag.clone(), narrow.rating)).await?;

    if !filtered && !narrow.link && !me.sight.blurred.is_empty() {
        let have: HashSet<i64> = photos.iter().map(|photo| photo.id).collect();
        for id in server.home.album(key).await? {
            if me.sight.blurred.contains(&id) && !have.contains(&id) {
                photos.extend(server.home.any_photo(id));
            }
        }
    }

    if narrow.link {
        photos.retain(|photo| me.sight.level(photo.id) >= Level::Edit && !numa_io::video::is_video(&photo.path));
    }
    let (album, ids): (String, HashSet<i64>) = (key.to_string(), photos.iter().map(|photo| photo.id).collect());
    let libraries: HashSet<i64> = ids.iter().map(|&id| library_of(id)).collect();
    let (name, kind, chapters, (chapter_of, times, order), captions, (text, days, covers)) = server
        .home
        .ask(move |catalog| -> Result<_, String> {
            let name = catalog
                .albums()?
                .into_iter()
                .find(|(have, _)| *have == album)
                .map(|(_, name)| name)
                .unwrap_or_default();
            let mut captions: HashMap<i64, String> = libraries
                .iter()
                .flat_map(|&library| catalog.captions(library).unwrap_or_default())
                .map(|(id, (text, _))| (id, text))
                .collect();
            captions.retain(|id, _| ids.contains(id));
            let words = (catalog.album_text(&album)?, catalog.album_days(&album)?, catalog.day_covers(&album)?);
            Ok((
                name,
                catalog.album_kind(&album)?,
                catalog.chapters(&album)?,
                (catalog.chapter_of(&album)?, catalog.album_times(&album)?, catalog.order_of(&album)?),
                captions,
                words,
            ))
        })
        .await?
        .map_err(Fail::internal)?;

    let offering = may_change && !filtered && !narrow.link;
    let outside: Vec<Photo> = match offering && chapters.iter().any(|chapter| chapter.place.is_some()) {
        true => {
            let inside: HashSet<i64> = server.home.album(key).await?.into_iter().collect();
            let libraries: Vec<i64> = server.home.reach(me).iter().map(|library| library.id).collect();
            server
                .home
                .shown(me, &libraries)
                .into_iter()
                .filter(|photo| !inside.contains(&photo.id) && me.sight.level(photo.id) >= Level::Edit)
                .collect()
        }
        false => Vec::new(),
    };
    let (trip, link, owned, server) = (kind == AlbumKind::Trip, narrow.link, key.to_string(), server.clone());
    tokio::task::spawn_blocking(move || {
        let (spots, reading) = crate::map::spots(&server, &photos);
        let (further, reading_outside) = match outside.is_empty() {
            true => (HashMap::new(), false),
            false => crate::map::spots(&server, &outside),
        };
        let mut memo = HashMap::new();
        let shots = shots_of(&photos, &spots, &captions, &mut memo);
        let others = shots_of(&outside, &further, &HashMap::new(), &mut memo);
        let unread: HashSet<i64> = photos
            .iter()
            .chain(&outside)
            .map(|photo| photo.id)
            .filter(|id| !spots.contains_key(id) && !further.contains_key(id))
            .collect();
        let layout = lay_out(&Facts {
            shots: &shots,
            chapter_of: &chapter_of,
            chapters: &chapters,
            days: &days,
            outside: &others,
            unread: &unread,
            trip,
            may_change: may_change && !link,
            filtered,
            times: &times,
            order: &order,
        });
        let mut layout = layout;
        numa_io::album_page::with_covers(&mut layout, &covers);
        let mut chapters = chapters;
        numa_io::album_page::widen_days(&mut chapters, &layout);
        let positions = spots.iter().filter_map(|(&id, spot)| Some((id, spot.as_ref()?.at))).collect();
        Loaded {
            key: owned,
            name,
            kind,
            text,
            may_change,
            writes_days,
            looking: reading || reading_outside,
            photos,
            captions,
            chapters,
            layout,
            positions,
        }
    })
    .await
    .map_err(Fail::internal)
}

pub(crate) fn place_row(place: &ChapterPlace) -> Value {
    json!({ "name": place.name, "position": [place.latitude, place.longitude] })
}

fn chapter_row(chapter: &AlbumChapter) -> Value {
    json!({
        "key": chapter.key, "name": chapter.name, "words": chapter.words, "spans": parse(&chapter.words),
        "place": chapter.place.as_ref().map(place_row), "days": chapter.days.map(|(first, last)| [first, last]),
        "times": chapter.times.map(|(starts, ends)| [starts, ends]),
    })
}

pub(crate) fn day_row(day: &DayLayout, shown: Vec<Value>) -> Value {
    json!({
        "day": numa_io::import::day(day.day * 86_400, 0), "number": day.day, "places": day.towns, "count": day.count, "shown": shown,
        "rest": day.rest, "strip": day.strip, "report": day.report, "spans": parse(&day.report), "written": day.count == 0,
        "removable": day.removable, "ordered": day.ordered, "cover": day.cover,
    })
}

fn said(server: &Server, loaded: &Loaded) -> Value {
    let marks = Marks::of(server, loaded.photos.iter());
    let photos: HashMap<i64, &Photo> = loaded.photos.iter().map(|photo| (photo.id, photo)).collect();

    let tiles = |ids: &[i64]| -> Vec<Value> {
        ids.iter()
            .filter_map(|id| photos.get(id))
            .map(|photo| {
                let mut row = marks.shaped(photo);
                if let Some(caption) = loaded.captions.get(&photo.id) {
                    row["caption"] = json!(caption);
                }
                if let Some(&(latitude, longitude)) = loaded.positions.get(&photo.id) {
                    row["at"] = json!([latitude, longitude]);
                }
                row
            })
            .collect()
    };
    let name_of =
        |key: &str| loaded.chapters.iter().find(|chapter| chapter.key == key).map(|chapter| chapter.name.as_str());
    let layout = &loaded.layout;
    let chapters: Vec<Value> = loaded
        .chapters
        .iter()
        .zip(&layout.chapters)
        .map(|(chapter, laid)| {
            let offers: Vec<Value> = laid
                .offers
                .iter()
                .map(|offer| {
                    let after = offer.after.as_deref().and_then(name_of);
                    json!({ "why": offer.why, "count": offer.ids.len(), "ids": offer.ids, "best": offer.best, "first": offer.first, "last": offer.last, "after": after })
                })
                .collect();
            let mut row = chapter_row(chapter);
            row["count"] = json!(laid.count);
            row["first"] = json!(laid.first);
            row["last"] = json!(laid.last);
            row["shown"] = json!(tiles(&laid.shown));
            row["offers"] = json!(offers);
            row["by_day"] = json!(laid.by_day.iter().map(|day| day_row(day, tiles(&day.shown))).collect::<Vec<_>>());
            row
        })
        .collect();
    let days: Vec<Value> = layout.days.iter().map(|day| day_row(day, tiles(&day.shown))).collect();
    let places: Vec<Value> = layout
        .places
        .iter()
        .map(|offered| {
            let town = &offered.town;
            json!({
                "name": town.name, "region": town.region, "country": town.country, "position": [town.latitude, town.longitude],
                "count": offered.ids.len(), "days": [offered.first_day, offered.last_day],
            })
        })
        .collect();

    let shown =
        layout.chapters.iter().flat_map(|laid| &laid.shown).chain(layout.days.iter().flat_map(|day| &day.shown));
    let cover = numa_io::album_page::cover(shown.filter_map(|id| photos.get(id).copied())).map(|photo| photo.id);
    json!({
        "key": loaded.key, "name": loaded.name, "kind": loaded.kind.name(), "may_change": loaded.may_change, "writes_days": loaded.writes_days, "grid": false, "cover": cover,
        "text": loaded.text, "spans": parse(&loaded.text),
        "text_limit": numa_io::markdown::TEXT_LIMIT, "text_full": numa_io::markdown::at_limit(),
        "count": layout.count, "photographs": loaded.photos.iter().filter(|photo| !numa_io::video::is_video(&photo.path)).count(), "picks": layout.picks, "first": layout.first, "last": layout.last, "looking": loaded.looking,
        "chapters": chapters, "days": days, "loose": layout.loose, "places": places,
        "times": layout.times.iter().map(|(key, first, last)| json!({ "key": key, "first": first, "last": last })).collect::<Vec<_>>(),
    })
}

pub async fn page(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Query(narrow): Query<Narrow>,
) -> Result<Json<Value>, Fail> {
    if let Some(short) = grid(&server, &me, &key, narrow.trips != Some(0)).await? {
        return Ok(Json(short));
    }
    let loaded = load(&server, &me, &key, &narrow).await?;

    let ids: Vec<i64> = loaded.photos.iter().map(|photo| photo.id).collect();
    let hidden = crate::album_sync::hidden(&server, &me, &key, &ids).await?;
    let mut body = tokio::task::spawn_blocking(move || said(&server, &loaded)).await.map_err(Fail::internal)?;
    body["hidden"] = json!(hidden);
    Ok(Json(body))
}

#[derive(Deserialize)]
pub struct Kind {
    kind: String,
}

pub async fn kind(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Kind>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let kind =
        AlbumKind::named(&asked.kind).ok_or_else(|| Fail::bad("An album is made an album, a trip or a wedding."))?;
    server.home.ask(move |catalog| catalog.set_album_kind(&key, kind)).await?.map_err(Fail::bad)?;
    Ok(Json(json!({ "kind": kind.name() })))
}

#[derive(Deserialize)]
pub struct PlaceIn {
    name: String,
    position: [f64; 2],
}

impl PlaceIn {
    fn kept(self) -> Result<ChapterPlace, Fail> {
        let [latitude, longitude] = self.position;
        if self.name.trim().is_empty() {
            return Err(Fail::bad("A place needs a name."));
        }
        if !(latitude.abs() <= 90.0 && longitude.abs() <= 180.0) {
            return Err(Fail::bad("A place's position is a latitude and a longitude."));
        }
        Ok(ChapterPlace { name: self.name.trim().to_string(), latitude, longitude })
    }
}

#[derive(Deserialize)]
pub struct NewChapter {
    name: String,
    place: Option<PlaceIn>,
    days: Option<[i64; 2]>,
}

pub async fn add_chapter(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<NewChapter>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let place = asked.place.map(PlaceIn::kept).transpose()?;
    let days = asked.days.map(|[first, last]| (first, last));
    let chapter = server
        .home
        .ask(move |catalog| catalog.add_chapter(&key, &asked.name, place, days))
        .await?
        .map_err(Fail::bad)?;
    let mut row = chapter_row(&chapter);
    row["count"] = json!(0);
    row["first"] = Value::Null;
    row["last"] = Value::Null;
    Ok(Json(row))
}

async fn guarded(server: &Arc<Server>, me: &Account, key: &str) -> Result<AlbumChapter, Fail> {
    let asked = key.to_string();
    let chapter = server.home.ask(move |catalog| catalog.chapter(&asked)).await?.map_err(Fail::internal)?;
    let chapter = chapter.ok_or_else(|| Fail(StatusCode::NOT_FOUND, "There is no such chapter.".into()))?;
    seen(server, me, &chapter.album).await?;
    Ok(chapter)
}

pub async fn take_places(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let loaded = load(&server, &me, &key, &Narrow::default()).await?;
    let places = loaded.layout.places;
    let added = places.len();
    let taken = server
        .home
        .ask(move |catalog| -> Result<Vec<i64>, String> {
            let mut taken = Vec::new();
            for offered in &places {
                let place = ChapterPlace {
                    name: offered.town.name.clone(),
                    latitude: offered.town.latitude,
                    longitude: offered.town.longitude,
                };
                let chapter = catalog.add_chapter(
                    &key,
                    &offered.town.name,
                    Some(place),
                    Some((offered.first_day, offered.last_day)),
                )?;
                catalog.put_in_chapter(&key, Some(&chapter.key), &offered.ids)?;
                taken.extend(offered.ids.iter().copied());
            }
            Ok(taken)
        })
        .await?
        .map_err(Fail::bad)?;
    server.home.forget_albums();
    for id in &taken {
        server.store.touch(*id);
    }
    Ok(Json(json!({ "added": added })))
}

fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(from: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(from).map(Some)
}

#[derive(Deserialize)]
pub struct Change {
    name: Option<String>,
    words: Option<String>,
    #[serde(default, deserialize_with = "present")]
    place: Option<Option<PlaceIn>>,
    #[serde(default, deserialize_with = "present")]
    days: Option<Option<[i64; 2]>>,

    #[serde(default, deserialize_with = "present")]
    times: Option<Option<[i64; 2]>>,
    position: Option<usize>,
}

pub async fn change_chapter(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Change>,
) -> Result<StatusCode, Fail> {
    guarded(&server, &me, &key).await?;
    let place = asked.place.map(|place| place.map(PlaceIn::kept).transpose()).transpose()?;
    let days = asked.days.map(|days| days.map(|[first, last]| (first, last)));
    let times = asked.times.map(|times| times.map(|[starts, ends]| (starts, ends)));
    server
        .home
        .ask(move |catalog| -> Result<(), String> {

            if let Some(days) = days {
                catalog.set_chapter_days(&key, days)?;
            }

            match (times, days) {
                (Some(Some(times)), _) => catalog.set_chapter_times(&key, Some(times))?,
                (Some(None), None) => catalog.set_chapter_times(&key, None)?,
                _ => {}
            }
            if let Some(name) = &asked.name {
                catalog.rename_chapter(&key, name)?;
            }
            if let Some(words) = &asked.words {
                catalog.set_chapter_words(&key, words)?;
            }
            if let Some(place) = place {
                catalog.set_chapter_place(&key, place)?;
            }
            asked.position.map_or(Ok(()), |at| catalog.move_chapter(&key, at))
        })
        .await?
        .map_err(Fail::bad)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_chapter(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<StatusCode, Fail> {
    guarded(&server, &me, &key).await?;
    server.home.ask(move |catalog| catalog.remove_chapter(&key)).await?.map_err(Fail::bad)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Photos {
    ids: Vec<i64>,
    inside: bool,
}

pub async fn put_photos(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Photos>,
) -> Result<Json<Value>, Fail> {
    let chapter = guarded(&server, &me, &key).await?;
    if asked.ids.is_empty() {
        return Err(Fail::bad("Choose a photograph first."));
    }
    for id in &asked.ids {
        server.home.photo(&me, *id, Level::Edit)?;
    }
    if asked.inside && !crate::shared::may_add(&server.store, &me, &chapter.album) {
        return Err(Fail(StatusCode::FORBIDDEN, "You may look at this album, not add to it.".into()));
    }

    let before: HashSet<i64> = server.home.album(&chapter.album).await?.into_iter().collect();
    let mut new: Vec<i64> = asked.ids.iter().copied().filter(|id| !before.contains(id)).collect();
    new.sort_unstable();
    new.dedup();
    let (album, inside) = (chapter.album, asked.inside);
    let album_key = album.clone();
    let changed = server
        .home
        .ask(move |catalog| -> Result<Vec<i64>, String> {
            if inside {
                catalog.put_in_chapter(&album, Some(&key), &asked.ids)?;
                return Ok(asked.ids);
            }
            let there = catalog.chapter_of(&album)?;
            let out: Vec<i64> = asked.ids.into_iter().filter(|id| there.get(id) == Some(&key)).collect();
            catalog.put_in_chapter(&album, None, &out)?;
            Ok(out)
        })
        .await?
        .map_err(Fail::bad)?;
    server.home.forget_albums();
    if inside {

        server.store.offer_to_album(&album_key, &server.home.with_twins(&changed));
    }

    let updated = changed.iter().map(|id| server.store.touch(*id)).max();
    match inside {
        true => Ok(Json(json!({ "updated": updated, "new": new }))),
        false => Ok(Json(json!({ "updated": updated }))),
    }
}

#[derive(Deserialize)]
pub struct Moving {
    ids: Vec<i64>,
    chapter: Option<String>,
}

#[derive(Deserialize)]
pub struct Moved {
    was: Vec<(i64, Option<String>)>,
}

async fn moving(
    server: &Arc<Server>,
    me: &Account,
    key: &str,
    ids: &[i64],
    chapters: &[Option<String>],
) -> Result<Vec<i64>, Fail> {
    seen(server, me, key).await?;
    let inside: HashSet<i64> = server.home.album(key).await?.into_iter().collect();
    let ids: Vec<i64> = ids.iter().copied().filter(|id| inside.contains(id)).collect();
    if ids.is_empty() {
        return Err(Fail::bad("Choose a photograph of this album first."));
    }
    for id in &ids {
        server.home.photo(me, *id, Level::Edit)?;
    }
    let (album, asked): (String, Vec<String>) = (key.to_string(), chapters.iter().flatten().cloned().collect());
    let known = server
        .home
        .ask(move |catalog| {
            catalog.chapters(&album).map(|have| asked.iter().all(|key| have.iter().any(|chapter| chapter.key == *key)))
        })
        .await?
        .map_err(Fail::bad)?;
    match known {
        true => Ok(ids),
        false => Err(Fail(StatusCode::NOT_FOUND, "There is no such chapter.".into())),
    }
}

pub async fn move_to_chapter(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Moving>,
) -> Result<Json<Value>, Fail> {
    let ids = moving(&server, &me, &key, &asked.ids, std::slice::from_ref(&asked.chapter)).await?;
    let at = ids.clone();
    let was = server
        .home
        .ask(move |catalog| catalog.move_to_chapter(&key, asked.chapter.as_deref(), &ids))
        .await?
        .map_err(Fail::bad)?;
    touched(&server, &at);
    Ok(Json(json!({ "was": was })))
}

pub async fn put_back_moved(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Moved>,
) -> Result<StatusCode, Fail> {
    let (ids, chapters): (Vec<i64>, Vec<Option<String>>) = asked.was.iter().cloned().unzip();
    let ids = moving(&server, &me, &key, &ids, &chapters).await?;
    let was: Vec<(i64, Option<String>)> = asked.was.into_iter().filter(|(id, _)| ids.contains(id)).collect();
    server.home.ask(move |catalog| catalog.put_back_chapters(&key, &was)).await?.map_err(Fail::bad)?;
    touched(&server, &ids);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn losses(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let asked = key.clone();
    let losses = server.home.ask(move |catalog| catalog.album_losses(&asked)).await?.map_err(Fail::bad)?;
    Ok(Json(
        json!({ "photos": losses.photos, "chapters": losses.chapters, "words": losses.words, "link": open_link(&server, &key), "typed": losses.asks_word() }),
    ))
}

fn open_link(server: &Server, key: &str) -> bool {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |at| at.as_secs() as i64);
    server
        .store
        .with(|conn| conn.query_row("SELECT EXISTS (SELECT 1 FROM shares WHERE kind = 'trip' AND album = ?1 AND revoked IS NULL AND expires > ?2)", rusqlite::params![key, now], |row| row.get(0)))
        .unwrap_or(false)
}

const UNDO_WINDOW: std::time::Duration = std::time::Duration::from_secs(10 * 60);

pub struct Gone {
    kept: numa_io::catalog::AlbumKept,
    owner: Option<String>,
    people: Vec<(String, bool)>,
    held: Vec<i64>,
    ids: Vec<i64>,
    by: String,
    at: std::time::Instant,
}

pub(crate) async fn delete_kept(server: &Arc<Server>, me: &Account, key: &str) -> Result<Vec<i64>, Fail> {
    let ids = server.home.album(key).await?;
    let (owner, people, held) =
        (server.store.album_owner(key), server.store.album_people(key), server.store.album_held(key));
    let asked = key.to_string();
    let kept = server.home.ask(move |catalog| catalog.delete_album_kept(&asked)).await?.map_err(Fail::bad)?;

    let mut gone = server.gone.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    gone.retain(|_, was| was.at.elapsed() < UNDO_WINDOW);
    gone.insert(
        key.to_string(),
        Gone { kept, owner, people, held, ids: ids.clone(), by: me.name.clone(), at: std::time::Instant::now() },
    );
    Ok(ids)
}

pub async fn restore(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {
    let was = {
        let mut gone = server.gone.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match gone.get(&key) {
            Some(was) if was.at.elapsed() < UNDO_WINDOW && (me.admin || was.by.eq_ignore_ascii_case(&me.name)) => {
                gone.remove(&key)
            }
            _ => None,
        }
    };
    let was = was.ok_or_else(|| Fail(StatusCode::NOT_FOUND, "That album can no longer come back.".into()))?;
    let kept = std::sync::Arc::new(was.kept);
    let back = kept.clone();
    if let Err(why) = server.home.ask(move |catalog| catalog.restore_album(&back)).await? {
        return Err(Fail(StatusCode::CONFLICT, why));
    }
    if let Some(owner) = &was.owner {
        server.store.claim_album(&key, owner).map_err(Fail::internal)?;
    }
    server.store.set_album_people(&key, &was.people).map_err(Fail::internal)?;
    server.store.hold_in_album(&key, &was.held).map_err(Fail::internal)?;
    crate::album_sync::back(&server.store, &key);
    touched(&server, &was.ids);
    Ok(Json(json!({ "key": key, "name": kept.name })))
}

#[derive(Deserialize)]
pub struct Words {
    text: String,
}

fn words_said(text: String) -> Json<Value> {
    let spans = parse(&text);
    Json(json!({ "text": text, "spans": spans }))
}

pub async fn clean_text(Signed(_): Signed, Json(asked): Json<Words>) -> Result<Json<Value>, Fail> {
    if asked.text.chars().count() > 10 * numa_io::markdown::TEXT_LIMIT {
        return Err(Fail::bad("The text is too long to paste."));
    }
    Ok(words_said(numa_io::markdown::clean(&asked.text)))
}

pub async fn album_text(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Words>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let kept = server
        .home
        .ask(move |catalog| -> Result<String, String> {
            catalog.set_album_text(&key, &asked.text)?;
            catalog.album_text(&key)
        })
        .await?
        .map_err(Fail::bad)?;
    Ok(words_said(kept))
}

#[derive(Deserialize)]
pub struct NewDay {

    day: i64,

    chapter: Option<String>,
}

pub async fn add_day(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<NewDay>,
) -> Result<StatusCode, Fail> {
    seen(&server, &me, &key).await?;
    server
        .home
        .ask(move |catalog| {
            catalog.add_day(&key, asked.chapter.as_deref().filter(|chapter| !chapter.is_empty()), asked.day)
        })
        .await?
        .map_err(Fail::bad)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Placing {
    ids: Vec<i64>,

    day: Option<i64>,
}

pub async fn place(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Placing>,
) -> Result<Json<Value>, Fail> {
    placing(&server, &me, &key, &asked.ids).await?;
    let ids = asked.ids.clone();
    let was =
        server.home.ask(move |catalog| catalog.place_on_day(&key, &asked.ids, asked.day)).await?.map_err(Fail::bad)?;
    touched(&server, &ids);
    Ok(Json(json!({ "was": was })))
}

#[derive(Deserialize)]
pub struct Placed {
    was: Vec<(i64, Option<i64>)>,
}

pub async fn put_back_placed(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Placed>,
) -> Result<StatusCode, Fail> {
    let ids: Vec<i64> = asked.was.iter().map(|(id, _)| *id).collect();
    placing(&server, &me, &key, &ids).await?;
    server.home.ask(move |catalog| catalog.put_back_placed(&key, &asked.was)).await?.map_err(Fail::bad)?;
    touched(&server, &ids);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Ordering {

    ids: Vec<i64>,
    #[serde(default)]
    reset: bool,
}

pub async fn order(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Ordering>,
) -> Result<Json<Value>, Fail> {
    placing(&server, &me, &key, &asked.ids).await?;
    let ids = asked.ids.clone();
    let was = server
        .home
        .ask(move |catalog| match asked.reset {
            true => catalog.reset_day_order(&key, &asked.ids),
            false => catalog.set_day_order(&key, &asked.ids),
        })
        .await?
        .map_err(Fail::bad)?;
    touched(&server, &ids);
    Ok(Json(json!({ "was": was })))
}

pub async fn put_back_order(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Placed>,
) -> Result<StatusCode, Fail> {
    let ids: Vec<i64> = asked.was.iter().map(|(id, _)| *id).collect();
    placing(&server, &me, &key, &ids).await?;
    server.home.ask(move |catalog| catalog.put_back_order(&key, &asked.was)).await?.map_err(Fail::bad)?;
    touched(&server, &ids);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Offering {

    ids: Vec<i64>,
    moved: i64,

    to: usize,
}

pub async fn shift_offer(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Offering>,
) -> Result<Json<Value>, Fail> {
    placing(&server, &me, &key, &[asked.moved]).await?;
    let offer = server
        .home
        .ask(move |catalog| catalog.shift_offer(&key, &asked.ids, asked.moved, asked.to))
        .await?
        .map_err(Fail::bad)?;
    Ok(Json(match offer {
        Some((camera, seconds)) => {
            json!({ "camera": camera, "seconds": seconds, "words": numa_io::album_page::shift_words(seconds) })
        }
        None => Value::Null,
    }))
}

#[derive(Deserialize)]
pub struct Clocking {
    camera: String,

    #[serde(default)]
    by: Option<i64>,

    #[serde(default)]
    clock: Option<Clock>,
}

pub async fn set_clock(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Clocking>,
) -> Result<Json<Value>, Fail> {
    let ids = may_set(&server, &me, &asked.camera).await?;
    let was = server
        .home
        .ask(move |catalog| match asked.by {
            Some(by) => catalog.shift_camera(&asked.camera, by),
            None => catalog.set_camera_clock(&asked.camera, asked.clock),
        })
        .await?
        .map_err(Fail::bad)?;
    touched(&server, &ids);
    Ok(Json(json!({ "was": was })))
}

async fn may_set(server: &Arc<Server>, me: &Account, camera: &str) -> Result<Vec<i64>, Fail> {
    let camera = camera.to_string();
    let ids = server.home.ask(move |catalog| catalog.camera_photos(&camera)).await?.map_err(Fail::internal)?;
    if !ids.iter().any(|id| me.sight.level(*id) >= Level::Edit) {
        return Err(Fail(StatusCode::FORBIDDEN, "You may not change this camera's clock.".into()));
    }
    Ok(ids)
}

#[derive(Deserialize)]
pub struct Declining {
    camera: String,
    seconds: i64,
}

pub async fn decline_clock(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(asked): Json<Declining>,
) -> Result<Json<Value>, Fail> {
    may_set(&server, &me, &asked.camera).await?;
    server
        .home
        .ask(move |catalog| numa_io::clocks::decline(catalog, &asked.camera, asked.seconds))
        .await?
        .map_err(Fail::bad)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Moment {
    millis: i64,
}

pub async fn clock_code(Signed(_): Signed, Query(asked): Query<Moment>) -> Result<Json<Value>, Fail> {
    let (width, modules) = numa_io::clocks::code(&numa_io::clocks::payload(asked.millis))
        .ok_or_else(|| Fail(StatusCode::BAD_REQUEST, "No code for that moment.".into()))?;
    let modules: String = modules.into_iter().map(|dark| if dark { '1' } else { '0' }).collect();
    Ok(Json(json!({ "width": width, "modules": modules })))
}

pub async fn camera_clocks(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let ids: Vec<i64> = server.home.album(&key).await?;
    let listed = server
        .home
        .ask(move |catalog| Ok::<_, String>(numa_io::clocks::listed(catalog, catalog.clocks_of(Some(&ids))?)))
        .await?
        .map_err(Fail::internal)?;
    Ok(Json(json!(listed)))
}

pub async fn library_clocks(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Fail> {
    if !server.home.libraries(&me).iter().any(|library| library.id == id) {
        return Err(Fail(StatusCode::NOT_FOUND, "There is no such folder.".into()));
    }
    let listed = server
        .home
        .ask(move |catalog| Ok::<_, String>(numa_io::clocks::listed(catalog, catalog.cameras(id)?)))
        .await?
        .map_err(Fail::internal)?;
    Ok(Json(json!(listed)))
}

#[derive(Deserialize)]
pub struct Covering {
    day: i64,

    id: Option<i64>,
}

pub async fn cover(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Covering>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    if !crate::shared::may_add(&server.store, &me, &key) {
        return Err(Fail(StatusCode::FORBIDDEN, "You may look at this album, not add to it.".into()));
    }
    if let Some(id) = asked.id {
        server.home.photo(&me, id, Level::View)?;
    }
    let was =
        server.home.ask(move |catalog| catalog.set_day_cover(&key, asked.day, asked.id)).await?.map_err(Fail::bad)?;
    server.home.forget_albums();
    Ok(Json(json!({ "was": was })))
}

async fn placing(server: &Arc<Server>, me: &Account, key: &str, ids: &[i64]) -> Result<(), Fail> {
    seen(server, me, key).await?;
    if !crate::shared::may_add(&server.store, me, key) {
        return Err(Fail(StatusCode::FORBIDDEN, "You may look at this album, not add to it.".into()));
    }
    for id in ids {
        server.home.photo(me, *id, Level::Edit)?;
    }
    Ok(())
}

fn touched(server: &Server, ids: &[i64]) {
    server.home.forget_albums();
    for id in ids {
        server.store.touch(*id);
    }
}

#[derive(Deserialize)]
pub struct Report {
    chapter: Option<String>,
    text: String,

    #[serde(default)]
    base: Option<String>,
}

pub async fn day_report(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path((key, day)): Path<(String, i64)>,
    Json(asked): Json<Report>,
) -> Result<Json<Value>, Fail> {
    crate::timeline::writes_days(&server, &me, &key).await?;
    let kept = server
        .home
        .ask(move |catalog| -> Result<String, String> {
            let chapter = asked.chapter.filter(|chapter| !chapter.is_empty());
            let now = catalog
                .album_days(&key)?
                .into_iter()
                .find(|have| have.day == day && have.chapter == chapter)
                .map(|have| have.text)
                .unwrap_or_default();
            let text = match &asked.base {
                Some(base) if *base != now => numa_io::paragraphs::merge(Some(base), &asked.text, &now),
                _ => asked.text.clone(),
            };
            catalog.set_day_report(&key, chapter.as_deref(), day, &text)?;
            Ok(catalog
                .album_days(&key)?
                .into_iter()
                .find(|have| have.day == day && have.chapter == chapter)
                .map(|have| have.text)
                .unwrap_or_default())
        })
        .await?
        .map_err(Fail::bad)?;
    Ok(words_said(kept))
}

#[derive(Deserialize)]
pub struct WhichDay {
    chapter: Option<String>,
}

pub async fn remove_day(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path((key, day)): Path<(String, i64)>,
    Query(asked): Query<WhichDay>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let removed = server
        .home
        .ask(move |catalog| catalog.take_day(&key, asked.chapter.as_deref().filter(|chapter| !chapter.is_empty()), day))
        .await?
        .map_err(Fail::bad)?;
    server.home.forget_albums();
    Ok(Json(json!(removed)))
}

pub async fn put_back_day(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(removed): Json<numa_io::catalog::RemovedDay>,
) -> Result<StatusCode, Fail> {
    seen(&server, &me, &key).await?;
    server.home.ask(move |catalog| catalog.put_back_day(&key, &removed)).await?.map_err(Fail::bad)?;
    server.home.forget_albums();
    Ok(StatusCode::NO_CONTENT)
}

pub async fn dates(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    if grid(&server, &me, &key, true).await?.is_some() {
        return Ok(Json(json!([])));
    }

    let loaded = load(&server, &me, &key, &Narrow::default()).await?;
    let places = numa_io::album_page::place_dates(&loaded.chapters, &loaded.layout);
    let row = |place: &numa_io::album_page::PlaceDates| {
        let dates: Vec<Value> = place
            .dates
            .iter()
            .map(|slot| json!({ "number": slot.day, "added": slot.added, "photo": slot.photo, "line": slot.line }))
            .collect();
        json!({ "chapter": place.chapter, "name": place.name, "days": place.days.map(|(first, last)| [first, last]), "dates": dates })
    };
    Ok(Json(json!(places.iter().map(row).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct Ticked {

    wanted: Vec<(String, i64)>,
}

pub async fn set_dates(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<Ticked>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let changed =
        server.home.ask(move |catalog| catalog.set_added_days(&key, &asked.wanted)).await?.map_err(Fail::bad)?;
    server.home.forget_albums();
    Ok(Json(json!(changed)))
}

pub async fn dates_back(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(changed): Json<numa_io::catalog::DaysChanged>,
) -> Result<StatusCode, Fail> {
    seen(&server, &me, &key).await?;
    server.home.ask(move |catalog| catalog.undo_added_days(&key, &changed)).await?.map_err(Fail::bad)?;
    server.home.forget_albums();
    Ok(StatusCode::NO_CONTENT)
}

pub async fn next_day(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(asked): Json<WhichDay>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let day = server
        .home
        .ask(move |catalog| catalog.add_next_day(&key, asked.chapter.as_deref().filter(|chapter| !chapter.is_empty())))
        .await?
        .map_err(Fail::bad)?;
    Ok(Json(json!({ "number": day })))
}

#[derive(Deserialize)]
pub struct NewDate {
    chapter: Option<String>,

    to: i64,
}

pub async fn move_day(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path((key, day)): Path<(String, i64)>,
    Json(asked): Json<NewDate>,
) -> Result<StatusCode, Fail> {
    seen(&server, &me, &key).await?;
    server
        .home
        .ask(move |catalog| {
            catalog.move_day(&key, asked.chapter.as_deref().filter(|chapter| !chapter.is_empty()), day, asked.to)
        })
        .await?
        .map_err(Fail::bad)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ExportAsked {

    folders: Option<String>,

    texts: Option<bool>,

    mm: Option<f32>,

    edge: Option<u32>,
}

pub async fn export(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Query(asked): Query<ExportAsked>,
) -> Result<Response, Fail> {
    may_change(&server, &me, &key).await?;
    let photos: Vec<Photo> = chosen(&server, &me, &Wanted::of_album(&key, None, None))
        .await?
        .into_iter()
        .filter(|photo| !numa_io::video::is_video(&photo.path))
        .collect();
    let album = key.clone();
    let (name, kind, chapters, (chapter_of, times, order), days, text) = server
        .home
        .ask(move |catalog| -> Result<_, String> {
            let name = catalog
                .albums()?
                .into_iter()
                .find(|(have, _)| *have == album)
                .map(|(_, name)| name)
                .unwrap_or_default();
            Ok((
                name,
                catalog.album_kind(&album)?,
                catalog.chapters(&album)?,
                (catalog.chapter_of(&album)?, catalog.album_times(&album)?, catalog.order_of(&album)?),
                catalog.album_days(&album)?,
                catalog.album_text(&album)?,
            ))
        })
        .await?
        .map_err(Fail::internal)?;
    let folders = match asked.folders.as_deref() {
        None | Some("") => Folders::first_for(kind, chapters.len()),
        Some("place") => Folders::ByPlaceAndDay,
        Some("chapter") => Folders::ByChapterAndDay,
        Some("day") => Folders::ByDay,
        Some("one") => Folders::OneFolder,
        Some(_) => return Err(Fail::bad("Folders are by place, chapter or day, or one folder.")),
    };

    let shots: Vec<ExportShot> = photos
        .iter()
        .map(|photo| ExportShot { id: photo.id, taken: times.at(photo.id, when(photo)), path: photo.path.clone() })
        .collect();
    let plan = numa_io::album_export::plan(
        &ExportAlbum {
            name: &name,
            text: &text,
            chapters: &chapters,
            chapter_of: &chapter_of,
            shots: &shots,
            days: &days,
            order: &order,
        },
        folders,
        asked.texts.unwrap_or(true),
    );
    let edge = match (asked.mm, asked.edge) {
        (Some(mm), _) => long_edge(mm.clamp(50.0, 1_000.0)),
        (None, Some(edge)) => edge.clamp(256, 16_384),
        (None, None) => u32::MAX,
    };
    let inside = |folder: &str, name: &str| {
        if folder.is_empty() {
            format!("{}/{name}", plan.root)
        } else {
            format!("{}/{folder}/{name}", plan.root)
        }
    };
    let by_id: HashMap<i64, Photo> = photos.into_iter().map(|photo| (photo.id, photo)).collect();
    let zipped = crate::selection::Zipped {
        folders: std::iter::once(format!("{}/", plan.root))
            .chain(plan.folders.iter().map(|folder| format!("{}/{folder}/", plan.root)))
            .collect(),
        texts: plan.texts.iter().map(|text| (inside(&text.folder, &text.name), format!("{}\n", text.text))).collect(),
        photos: plan
            .files
            .iter()
            .filter_map(|file| {
                Some((inside(&file.folder, &format!("{}.jpg", file.name)), by_id.get(&file.id)?.clone()))
            })
            .collect(),
        edge,
    };
    crate::selection::streamed(server, zipped, &format!("{}.zip", plan.root)).await
}

#[derive(Deserialize)]
pub struct Find {
    q: Option<String>,
}

pub async fn find_places(Signed(_): Signed, Query(asked): Query<Find>) -> Json<Vec<Value>> {
    let towns = numa_io::places::find(asked.q.as_deref().unwrap_or(""), MOST_FOUND);
    let row = |town: &numa_io::places::Place| json!({ "name": town.name, "region": town.region, "country": town.country, "position": [short(town.latitude), short(town.longitude)] });
    Json(towns.into_iter().map(row).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::album_sync::tests::json_of;
    use crate::share::tests::http::{account, ask, fixture};

    fn made(who: &str, name: &str, ids: &[i64]) -> String {
        let (status, said) =
            json_of("POST", "/api/v1/photos/album", who, json!({ "ids": ids, "name": name, "inside": true }));
        assert_eq!(status, 200, "{said}");
        said["album"].as_str().unwrap().to_string()
    }

    fn trip(who: &str, name: &str, ids: &[i64]) -> String {
        let key = made(who, name, ids);
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/kind"), who, json!({ "kind": "trip" })).0, 200);
        key
    }

    fn page(who: &str, key: &str) -> (u16, Value) {
        json_of("GET", &format!("/api/v1/albums/{key}/page"), who, Value::Null)
    }

    fn names(page: &Value) -> Vec<String> {
        page["chapters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|chapter| chapter["name"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn pasted_text_is_cleaned_as_the_core_cleans_it() {
        let sam = &fixture().sam;
        let (status, said) = json_of(
            "POST",
            "/api/v1/texts/clean",
            sam,
            json!({ "text": "# Day\r\n\n* **six** o'clock\n1. the *train*" }),
        );
        assert_eq!((status, said["text"].as_str()), (200, Some("Day\n\n- **six** o'clock\n- the *train*")), "{said}");
        assert_eq!(
            (said["spans"][1]["list"].as_bool(), said["spans"][1]["lines"][0][0]["bold"].as_bool()),
            (Some(true), Some(true))
        );
        let (_, headed) =
            json_of("POST", "/api/v1/texts/clean", sam, json!({ "text": "## Tallinn\n### The old town\nWalked." }));
        assert_eq!(headed["text"].as_str(), Some("## Tallinn\n\n### The old town\n\nWalked."), "{headed}");
        assert_eq!(
            [0, 1, 2].map(|at| headed["spans"][at]["heading"].as_u64()),
            [Some(2), Some(3), Some(0)],
            "a title and a subtitle reach the page as the core read them"
        );
        let long = "a".repeat(10 * numa_io::markdown::TEXT_LIMIT + 1);
        assert_eq!(json_of("POST", "/api/v1/texts/clean", sam, json!({ "text": long })).0, 400);
        assert_eq!(ask("POST", "/api/v1/texts/clean", None, r#"{"text":"x"}"#, "").status, 401);
    }

    #[test]
    fn an_empty_album_is_its_makers_to_list_read_and_make_a_wedding() {
        let sam = &fixture().sam;
        let key = made(sam, "Empty Wedding Plans", &[]);
        let listed = ask("GET", "/api/v1/albums", Some(sam), "", "").json();
        let row =
            listed.as_array().unwrap().iter().find(|row| row["key"] == key.as_str()).expect("listed for its maker");
        assert_eq!(
            (row["count"].as_i64(), row["kind"].as_str(), row["first"].is_null(), row["last"].is_null()),
            (Some(0), Some("album"), true, true)
        );
        assert_eq!(row["chapters"], 0);

        let (status, empty) = page(sam, &key);
        assert_eq!(status, 200, "{empty}");
        assert_eq!(empty["photographs"], 0);
        assert_eq!(
            (
                empty["name"].as_str(),
                empty["kind"].as_str(),
                empty["may_change"].as_bool(),
                empty["count"].as_i64(),
                empty["loose"].as_i64()
            ),
            (Some("Empty Wedding Plans"), Some("album"), Some(true), Some(0), Some(0))
        );
        assert!(
            empty["chapters"].as_array().unwrap().is_empty()
                && empty["days"].as_array().unwrap().is_empty()
                && empty["places"].as_array().unwrap().is_empty()
        );

        let stranger = account("Album Stranger", Level::None);
        assert!(
            ask("GET", "/api/v1/albums", Some(&stranger), "", "")
                .json()
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["key"] != key.as_str()),
            "not listed for a stranger"
        );
        assert_eq!(page(&stranger, &key).0, 404);
        for (method, path, body) in [
            ("PUT", format!("/api/v1/albums/{key}/kind"), json!({ "kind": "wedding" })),
            ("POST", format!("/api/v1/albums/{key}/chapters"), json!({ "name": "Cake" })),
            ("POST", format!("/api/v1/albums/{key}/places"), json!({})),
        ] {
            assert_eq!(json_of(method, &path, &stranger, body).0, 404, "{method} {path}");
        }

        let (status, said) = json_of("PUT", &format!("/api/v1/albums/{key}/kind"), sam, json!({ "kind": "wedding" }));
        assert_eq!((status, said["kind"].as_str()), (200, Some("wedding")));
        let (_, wedding) = page(sam, &key);
        assert_eq!(names(&wedding), ["Getting Ready", "Ceremony", "Portraits", "Dinner", "First Dance", "Party"]);
        assert_eq!(wedding["kind"], "wedding");
        assert!(
            wedding["chapters"][0]["place"].is_null()
                && wedding["chapters"][0]["days"].is_null()
                && wedding["chapters"][0]["first"].is_null()
        );
        assert_eq!(wedding["chapters"][0]["count"], 0);
        let kinds = ask("GET", "/api/v1/albums", Some(sam), "", "").json();
        let row = kinds.as_array().unwrap().iter().find(|row| row["key"] == key.as_str()).unwrap();
        assert_eq!(
            (row["kind"].as_str(), row["chapters"].as_i64()),
            (Some("wedding"), Some(6)),
            "with chapters it is not an empty album to the side list"
        );
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/kind"), sam, json!({ "kind": "boat" })).0, 400);

        let (status, added) =
            json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "  Speeches " }));
        assert_eq!((status, added["name"].as_str(), added["count"].as_i64()), (200, Some("Speeches"), Some(0)));
        let chapter = added["key"].as_str().unwrap().to_string();
        let path = format!("/api/v1/chapters/{chapter}");
        assert_eq!(json_of("PUT", &path, &stranger, json!({ "name": "Mine" })).0, 404, "a stranger changes no chapter");
        assert_eq!(json_of("PUT", &path, sam, json!({ "name": "Toasts", "words": "  Three toasts. " })).0, 204);
        assert_eq!(json_of("PUT", &path, sam, json!({ "position": 0 })).0, 204);
        let (_, moved) = page(sam, &key);
        assert_eq!(
            (names(&moved)[0].as_str(), moved["chapters"][0]["words"].as_str()),
            ("Toasts", Some("Three toasts."))
        );
        assert_eq!(names(&moved).len(), 7);

        let (status, refused) =
            json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "   " }));
        assert_eq!((status, refused["error"].as_str()), (400, Some("A chapter needs a name.")));
        assert_eq!(json_of("PUT", &path, sam, json!({ "name": "x".repeat(81) })).0, 400);
        let (status, refused) = json_of("PUT", &path, sam, json!({ "days": [20_550, 20_548] }));
        assert_eq!(
            (status, refused["error"].as_str()),
            (400, Some("A chapter's last day cannot come before its first."))
        );
        assert_eq!(
            json_of(
                "PUT",
                &path,
                sam,
                json!({ "place": { "name": "Kyoto", "position": [35.02, 135.75] }, "days": [20_548, 20_550] })
            )
            .0,
            204
        );
        let (_, placed) = page(sam, &key);
        assert_eq!(
            (placed["chapters"][0]["place"]["name"].as_str(), placed["chapters"][0]["days"].clone()),
            (Some("Kyoto"), json!([20_548, 20_550]))
        );
        assert_eq!(json_of("PUT", &path, sam, json!({ "place": null, "days": null })).0, 204);
        let (_, plain) = page(sam, &key);
        assert!(plain["chapters"][0]["place"].is_null() && plain["chapters"][0]["days"].is_null());

        let (status, gone) = json_of("PUT", "/api/v1/chapters/ffffffffffffffff", sam, json!({ "name": "Nothing" }));
        assert_eq!((status, gone["error"].as_str()), (404, Some("There is no such chapter.")));
        assert_eq!(json_of("DELETE", &path, &stranger, Value::Null).0, 404);
        assert_eq!(json_of("DELETE", &path, sam, Value::Null).0, 204);
        assert_eq!(names(&page(sam, &key).1).len(), 6);
    }

    fn months(who: &str, query: &str) -> i64 {
        let months = ask("GET", &format!("/api/v1/timeline?{query}"), Some(who), "", "").json();
        months.as_array().unwrap().iter().map(|month| month["count"].as_i64().unwrap()).sum()
    }

    #[test]
    fn a_trip_is_the_grid_for_a_client_with_trips_off() {
        let fixture = fixture();
        let (sam, ids) = (&fixture.sam, fixture.ids);
        let key = trip(sam, "Experiment Holiday", &ids);
        let (status, plain) = json_of("GET", &format!("/api/v1/albums/{key}/page?trips=0"), sam, Value::Null);
        assert_eq!((status, plain["grid"].as_bool(), plain["kind"].as_str()), (200, Some(true), Some("album")));
        let (_, whole) = page(sam, &key);
        assert_eq!((whole["grid"].as_bool(), whole["kind"].as_str()), (Some(false), Some("trip")));
    }

    #[test]
    fn photographs_in_a_chapter_are_counted_shown_found_and_leave_with_the_album() {
        let fixture = fixture();
        let (sam, ids) = (&fixture.sam, fixture.ids);
        let key = trip(sam, "Chapter Holiday", &ids);
        let (_, added) = json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Beach" }));
        let chapter = added["key"].as_str().unwrap().to_string();
        let photos = format!("/api/v1/chapters/{chapter}/photos");

        assert_eq!(json_of("POST", &photos, sam, json!({ "ids": [], "inside": true })).0, 400);
        let (status, said) = json_of("POST", &photos, sam, json!({ "ids": [ids[0], ids[1]], "inside": true }));
        assert_eq!(status, 200, "{said}");
        assert!(said["updated"].as_i64().is_some());
        assert_eq!(said["new"], json!([]), "all three were in the album already");
        let (_, whole) = page(sam, &key);
        assert_eq!((whole["count"].as_i64(), whole["loose"].as_i64()), (Some(3), Some(1)));
        let beach = &whole["chapters"][0];
        assert_eq!(beach["count"], 2);
        let shown: Vec<i64> =
            beach["shown"].as_array().unwrap().iter().map(|tile| tile["id"].as_i64().unwrap()).collect();
        assert!(shown.contains(&ids[0]) && shown.contains(&ids[1]) && shown.len() == 2, "{shown:?}");
        assert!(beach["shown"][0]["aspect"].as_f64().is_some(), "a tile with its shape");
        assert!(beach["first"].as_i64().is_some() && beach["first"].as_i64() <= beach["last"].as_i64());
        assert_eq!(
            whole["days"].as_array().unwrap().iter().map(|day| day["count"].as_i64().unwrap()).sum::<i64>(),
            1,
            "the days are the photographs in no chapter"
        );

        assert_eq!(months(sam, &format!("album={key}&chapter={chapter}")), 2);
        assert_eq!(months(sam, &format!("album={key}&chapter=none")), 1);
        assert_eq!(months(sam, &format!("album={key}")), 3);
        assert_eq!(months(sam, &format!("album={key}&chapter=ffff")), 0, "a chapter that is none of its");

        let (_, narrowed) = json_of("GET", &format!("/api/v1/albums/{key}/page?flag=pick"), sam, Value::Null);
        assert_eq!((narrowed["count"].as_i64(), narrowed["places"].as_array().map(Vec::len)), (Some(0), Some(0)));

        let looker = account("Album Looker", Level::View);
        let (status, seen) = page(&looker, &key);
        assert_eq!(
            (status, seen["may_change"].as_bool(), seen["chapters"][0]["count"].as_i64()),
            (200, Some(false), Some(2))
        );
        assert!(seen["chapters"][0]["offers"].as_array().unwrap().is_empty());
        assert_eq!(json_of("POST", &photos, &looker, json!({ "ids": [ids[2]], "inside": true })).0, 403);
        assert_eq!(json_of("PUT", &format!("/api/v1/chapters/{chapter}"), &looker, json!({ "name": "Mine" })).0, 403);

        let listed = |who: &str| {
            ask("GET", "/api/v1/albums", Some(who), "", "")
                .json()
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["key"] == key.as_str())
                .cloned()
                .unwrap()
        };
        assert_eq!(
            (listed(sam)["may_change"].as_bool(), listed(&looker)["may_change"].as_bool()),
            (Some(true), Some(false))
        );
        let stranger = account("Album Stranger Two", Level::None);
        for (method, path, body) in [
            ("GET", format!("/api/v1/albums/{key}/page"), Value::Null),
            ("POST", photos.clone(), json!({ "ids": [ids[2]], "inside": true })),
            ("PUT", format!("/api/v1/chapters/{chapter}"), json!({ "name": "Mine" })),
            ("DELETE", format!("/api/v1/chapters/{chapter}"), Value::Null),
        ] {
            assert_eq!(json_of(method, &path, &stranger, body).0, 404, "{method} {path}");
        }

        let (status, said) = json_of("POST", &photos, sam, json!({ "ids": [ids[1]], "inside": false }));
        assert_eq!((status, said["updated"].as_i64().is_some()), (200, true));
        let (_, out) = page(sam, &key);
        assert_eq!(
            (out["count"].as_i64(), out["chapters"][0]["count"].as_i64(), out["loose"].as_i64()),
            (Some(3), Some(1), Some(2))
        );

        let (status, said) =
            json_of("POST", "/api/v1/photos/album", sam, json!({ "ids": [ids[0]], "album": key, "inside": false }));
        assert_eq!(status, 200, "{said}");
        let (_, left) = page(sam, &key);
        assert_eq!((left["count"].as_i64(), left["chapters"][0]["count"].as_i64()), (Some(2), Some(0)));
        assert_eq!(months(sam, &format!("album={key}&chapter={chapter}")), 0);

        let deleted = ask("DELETE", &format!("/api/v1/albums/{key}"), Some(sam), "", "");
        assert_eq!(deleted.status, 200);
        assert_eq!(page(sam, &key).0, 404);
        let (status, gone) = json_of("PUT", &format!("/api/v1/chapters/{chapter}"), sam, json!({ "name": "Back" }));
        assert_eq!((status, gone["error"].as_str()), (404, Some("There is no such chapter.")));
        assert_eq!(json_of("POST", &photos, sam, json!({ "ids": [ids[0]], "inside": true })).0, 404);
    }

    #[test]
    fn the_albums_words_are_written_read_by_day_and_guarded() {
        let fixture = fixture();
        let (sam, ids) = (&fixture.sam, fixture.ids);
        let key = trip(sam, "Words Porto", &ids[..2]);
        let (status, kept) =
            json_of("PUT", &format!("/api/v1/albums/{key}/text"), sam, json!({ "text": "# Porto\n\n* by **train**" }));
        assert_eq!((status, kept["text"].as_str()), (200, Some("Porto\n\n- by **train**")), "{kept}");
        assert_eq!(
            (kept["spans"][1]["list"].as_bool(), kept["spans"][1]["lines"][0][1]["bold"].as_bool()),
            (Some(true), Some(true))
        );
        let (_, page_now) = page(sam, &key);
        let day = page_now["days"][0]["number"].as_i64().unwrap();
        assert_eq!(
            (
                page_now["text"].as_str(),
                page_now["days"][0]["report"].as_str(),
                page_now["days"][0]["written"].as_bool()
            ),
            (Some("Porto\n\n- by **train**"), Some(""), Some(false))
        );

        let (status, said) = json_of(
            "PUT",
            &format!("/api/v1/albums/{key}/days/{day}"),
            sam,
            json!({ "chapter": "", "text": "Rain, then *sun*." }),
        );
        assert_eq!((status, said["text"].as_str()), (200, Some("Rain, then *sun*.")), "{said}");
        assert_eq!(json_of("POST", &format!("/api/v1/albums/{key}/days"), sam, json!({ "day": day + 40 })).0, 204);
        let (_, read) = page(sam, &key);
        let days = read["days"].as_array().unwrap();
        let last = days.last().unwrap();
        assert_eq!(
            (days[0]["report"].as_str(), last["number"].as_i64(), last["written"].as_bool(), last["count"].as_i64()),
            (Some("Rain, then *sun*."), Some(day + 40), Some(true), Some(0))
        );

        let (_, added) = json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Ribeira" }));
        let chapter = added["key"].as_str().unwrap().to_string();
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/chapters/{chapter}/photos"),
                sam,
                json!({ "ids": [ids[0]], "inside": true })
            )
            .0,
            200
        );
        assert_eq!(
            json_of("PUT", &format!("/api/v1/chapters/{chapter}"), sam, json!({ "words": "The **river** side." })).0,
            204
        );
        let (_, read) = page(sam, &key);
        let ribeira = &read["chapters"][0];
        assert_eq!(
            (ribeira["spans"][0]["lines"][0][1]["text"].as_str(), ribeira["by_day"][0]["count"].as_i64()),
            (Some("river"), Some(1))
        );
        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/chapters/{chapter}"),
                sam,
                json!({ "words": "x".repeat(numa_io::markdown::TEXT_LIMIT + 1) })
            )
            .0,
            400
        );
        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/albums/{key}/days/{day}"),
                sam,
                json!({ "chapter": "ffff", "text": "Elsewhere." })
            )
            .0,
            400
        );

        let first = ribeira["by_day"][0]["number"].as_i64().unwrap();
        let (_, next) = json_of("POST", &format!("/api/v1/albums/{key}/days/next"), sam, json!({ "chapter": chapter }));
        assert_eq!(next["number"].as_i64(), Some(first + 1), "{next}");
        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/albums/{key}/days/{}/date", first + 1),
                sam,
                json!({ "chapter": chapter, "to": first + 3 })
            )
            .0,
            204
        );
        let laid = |read: &Value| -> Vec<(i64, bool)> {
            read["chapters"][0]["by_day"]
                .as_array()
                .unwrap()
                .iter()
                .map(|day| (day["number"].as_i64().unwrap() - first, day["removable"].as_bool().unwrap()))
                .collect()
        };
        assert_eq!(laid(&page(sam, &key).1), [(0, true), (3, true)], "dates make no days");
        let (status, removed) =
            json_of("DELETE", &format!("/api/v1/albums/{key}/days/{first}?chapter={chapter}"), sam, Value::Null);
        assert_eq!((status, removed["photos"].as_array().map(Vec::len)), (200, Some(1)), "{removed}");
        assert_eq!(page(sam, &key).1["chapters"][0]["count"].as_i64(), Some(0));
        assert_eq!(json_of("POST", &format!("/api/v1/albums/{key}/days/back"), sam, removed).0, 204);
        assert_eq!(laid(&page(sam, &key).1), [(0, true), (3, true)]);

        let (status, places) = json_of("GET", &format!("/api/v1/albums/{key}/dates"), sam, Value::Null);
        let slots = |places: &Value| -> Vec<(i64, bool)> {
            places[0]["dates"]
                .as_array()
                .unwrap()
                .iter()
                .map(|slot| (slot["number"].as_i64().unwrap() - first, slot["added"].as_bool().unwrap()))
                .collect()
        };
        assert_eq!((status, slots(&places)), (200, vec![(0, true), (1, false), (2, false), (3, true)]), "{places}");
        let (status, changed) = json_of(
            "PUT",
            &format!("/api/v1/albums/{key}/dates"),
            sam,
            json!({ "wanted": [[chapter, first], [chapter, first + 1], [chapter, first + 3]] }),
        );
        assert_eq!((status, changed["added"].as_array().map(Vec::len)), (200, Some(1)), "{changed}");
        assert_eq!(laid(&page(sam, &key).1), [(0, true), (1, true), (3, true)]);
        assert_eq!(json_of("POST", &format!("/api/v1/albums/{key}/dates/back"), sam, changed).0, 204);
        assert_eq!(laid(&page(sam, &key).1), [(0, true), (3, true)]);
        let noon = first * 86_400 + 43_200;
        assert_eq!(
            json_of("PUT", &format!("/api/v1/chapters/{chapter}"), sam, json!({ "times": [noon, noon + 3_600] })).0,
            204
        );
        assert_eq!(page(sam, &key).1["chapters"][0]["times"], json!([noon, noon + 3_600]));
        assert_eq!(
            json_of("PUT", &format!("/api/v1/chapters/{chapter}"), sam, json!({ "days": [first, first] })).0,
            204
        );

        let (looker, stranger) = (account("Words Looker", Level::View), account("Words Stranger", Level::None));
        assert_eq!(page(&looker, &key).1["text"].as_str(), Some("Porto\n\n- by **train**"));
        for (who, want) in [(&looker, 403), (&stranger, 404)] {
            assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/text"), who, json!({ "text": "Mine." })).0, want);
            assert_eq!(
                json_of("PUT", &format!("/api/v1/albums/{key}/days/{day}"), who, json!({ "text": "Mine." })).0,
                want
            );
            assert_eq!(json_of("POST", &format!("/api/v1/albums/{key}/days"), who, json!({ "day": day })).0, want);
            assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/dates"), who, json!({ "wanted": [] })).0, want);
            assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}/days/{}", day + 40), who, Value::Null).0, want);
        }
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}/days/{}", day + 40), sam, Value::Null).0, 200);
        assert_eq!(
            page(sam, &key).1["days"].as_array().unwrap().iter().filter(|day| day["written"] == true).count(),
            0
        );
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}"), sam, Value::Null).0, 200);
    }

    #[test]
    fn an_album_goes_out_as_a_zip_of_folders_by_chapter_and_day_with_its_texts() {
        let fixture = fixture();
        let (sam, ids) = (&fixture.sam, fixture.ids);
        let key = trip(sam, "Zip Café Porto", &ids[..2]);
        let (_, added) = json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Ribeira" }));
        let chapter = added["key"].as_str().unwrap().to_string();
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/chapters/{chapter}/photos"),
                sam,
                json!({ "ids": [ids[0]], "inside": true })
            )
            .0,
            200
        );
        assert_eq!(
            json_of("PUT", &format!("/api/v1/chapters/{chapter}"), sam, json!({ "words": "The river." })).0,
            204
        );
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/text"), sam, json!({ "text": "Two days." })).0, 200);
        let (_, page_now) = page(sam, &key);
        let day = page_now["chapters"][0]["by_day"][0]["number"].as_i64().unwrap();
        assert_eq!(
            json_of("POST", &format!("/api/v1/albums/{key}/days"), sam, json!({ "chapter": chapter, "day": day + 30 }))
                .0,
            204
        );

        let answer = ask("GET", &format!("/api/v1/albums/{key}/export?folders=chapter&edge=256"), Some(sam), "", "");
        assert_eq!((answer.status, answer.header("content-type")), (200, Some("application/zip")));
        assert!(
            answer
                .header("content-disposition")
                .is_some_and(|said| said.contains("UTF-8''Zip%20Caf%C3%A9%20Porto.zip")),
            "{:?}",
            answer.header("content-disposition")
        );
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(answer.body.clone())).unwrap();
        let names: Vec<String> =
            (0..zip.len()).map(|at| zip.by_index(at).unwrap().name().unwrap().to_string()).collect();
        let has = |want: &dyn Fn(&str) -> bool| names.iter().any(|name| want(name));
        assert!(has(&|name| name == "Zip Café Porto/Zip Café Porto.md"), "{names:?}");
        assert!(has(&|name| name == "Zip Café Porto/01 · Ribeira/01 · Ribeira.md"));
        assert!(
            has(&|name| name.starts_with("Zip Café Porto/01 · Ribeira/01 · ")
                && name.contains("/0001 · ")
                && name.ends_with(".jpg")),
            "{names:?}"
        );
        assert!(
            has(&|name| name.starts_with("Zip Café Porto/01 · Ribeira/02 · ") && name.ends_with('/')),
            "the written day's folder: {names:?}"
        );
        assert!(
            has(&|name| name.starts_with("Zip Café Porto/02 · ") && name.contains("/0002 · ")),
            "the photograph in no chapter, after the chapters: {names:?}"
        );
        let mut text = String::new();
        std::io::Read::read_to_string(
            &mut zip.by_name("Zip Café Porto/01 · Ribeira/01 · Ribeira.md").unwrap(),
            &mut text,
        )
        .unwrap();
        assert_eq!(text, "The river.\n");

        let quiet =
            ask("GET", &format!("/api/v1/albums/{key}/export?texts=false&folders=one&mm=210"), Some(sam), "", "");
        let zip = zip::ZipArchive::new(std::io::Cursor::new(quiet.body.clone())).unwrap();
        assert!(zip.file_names().all(|name| !name.unwrap().ends_with(".md")), "the switch off writes no text");
        assert_eq!(ask("GET", &format!("/api/v1/albums/{key}/export?folders=sideways"), Some(sam), "", "").status, 400);
        let stranger = account("Zip Stranger", Level::None);
        assert_eq!(ask("GET", &format!("/api/v1/albums/{key}/export"), Some(&stranger), "", "").status, 404);
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}"), sam, Value::Null).0, 200);
    }

    #[test]
    fn a_trip_goes_out_as_one_card_of_its_own_photographs() {
        let fixture = fixture();
        let (sam, ids) = (&fixture.sam, fixture.ids);
        let key = made(sam, "Card Coast", &ids[..2]);
        let (status, said) = json_of("GET", &format!("/api/v1/albums/{key}/card"), sam, Value::Null);
        assert_eq!(status, 200);
        assert_eq!(said["name"], "Card Coast");
        let offered: Vec<i64> = said["offered"].as_array().unwrap().iter().filter_map(Value::as_i64).collect();
        assert_eq!(offered.len(), 2, "{said}");
        let answer = ask(
            "POST",
            &format!("/api/v1/albums/{key}/card"),
            Some(sam),
            &json!({ "ids": offered, "route": true }).to_string(),
            "",
        );
        assert_eq!((answer.status, answer.header("content-type")), (200, Some("image/png")));
        let card = image::load_from_memory(&answer.body).unwrap();
        assert_eq!((card.width(), card.height()), (1080, 1350));
        let other = ids[2];
        assert_eq!(
            ask(
                "POST",
                &format!("/api/v1/albums/{key}/card"),
                Some(sam),
                &json!({ "ids": [other], "route": false }).to_string(),
                ""
            )
            .status,
            400,
            "a photograph not offered is not drawn"
        );
        let stranger = account("Card Stranger", Level::None);
        assert_eq!(ask("GET", &format!("/api/v1/albums/{key}/card"), Some(&stranger), "", "").status, 404);
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}"), sam, Value::Null).0, 200);
    }

    #[test]
    fn places_are_found_by_what_is_typed() {
        let sam = &fixture().sam;
        let (status, found) = json_of("GET", "/api/v1/places/find?q=kyo", sam, Value::Null);
        assert_eq!(status, 200);
        let found = found.as_array().unwrap();
        assert!(found.len() <= 8 && found.iter().any(|town| town["name"] == "Kyoto"), "{found:?}");
        let kyoto = found.iter().find(|town| town["name"] == "Kyoto").unwrap();
        assert!(kyoto["country"].as_str().is_some() && kyoto["position"].as_array().is_some_and(|at| at.len() == 2));
        assert!((kyoto["position"][0].as_f64().unwrap() - 35.02).abs() < 0.1, "{kyoto}");
        assert_eq!(json_of("GET", "/api/v1/places/find?q=k", sam, Value::Null).1, json!([]));
        assert_eq!(ask("GET", "/api/v1/places/find?q=kyo", None, "", "").status, 401);
    }

    #[test]
    fn a_plain_album_has_no_places_to_take() {
        let (sam, ids) = (&fixture().sam, fixture().ids);
        let key = made(sam, "Plain Places Holiday", &ids[..1]);
        let (status, said) = json_of("POST", &format!("/api/v1/albums/{key}/places"), sam, json!({}));
        assert_eq!((status, said["added"].as_i64()), (200, Some(0)));
    }

    #[test]
    fn a_put_in_a_chapter_says_which_photographs_were_new_to_the_album() {
        let (sam, ids) = (&fixture().sam, fixture().ids);
        let key = made(sam, "New To Album Holiday", &ids[..1]);
        let (_, added) = json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Hills" }));
        let path = format!("/api/v1/chapters/{}/photos", added["key"].as_str().unwrap());
        let (status, said) = json_of("POST", &path, sam, json!({ "ids": [ids[0], ids[1], ids[1]], "inside": true }));
        assert_eq!((status, said["new"].clone()), (200, json!([ids[1]])), "{said}");
        let (_, again) = json_of("POST", &path, sam, json!({ "ids": [ids[1]], "inside": true }));
        assert_eq!(again["new"], json!([]));
        let (_, out) = json_of("POST", &path, sam, json!({ "ids": [ids[1]], "inside": false }));
        assert!(out["updated"].as_i64().is_some() && out.get("new").is_none(), "{out}");
    }

    #[test]
    fn every_album_but_a_trip_is_the_grid_with_its_chapters_as_dividers() {
        let (sam, ids) = (&fixture().sam, fixture().ids);
        let key = made(sam, "Grid Plain Holiday", &ids);
        let (_, plain) = page(sam, &key);
        assert_eq!(
            (plain["grid"].as_bool(), plain["count"].as_i64(), plain["sections"].clone()),
            (Some(true), Some(3), json!([]))
        );
        let (_, added) = json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Vows" }));
        let chapter = added["key"].as_str().unwrap().to_string();
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/chapters/{chapter}/photos"),
                sam,
                json!({ "ids": [ids[1]], "inside": true })
            )
            .0,
            200
        );
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/kind"), sam, json!({ "kind": "wedding" })).0, 200);
        let (_, wedding) = page(sam, &key);
        assert_eq!(wedding["grid"].as_bool(), Some(true), "{wedding}");
        let dividers: Vec<(String, i64)> = wedding["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|section| (section["chapter"].as_str().unwrap().to_string(), section["count"].as_i64().unwrap()))
            .collect();
        assert_eq!(dividers[0], (chapter, 1));
        assert_eq!(dividers.last(), Some(&("none".to_string(), 2)));
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/kind"), sam, json!({ "kind": "trip" })).0, 200);
        let (_, trip) = page(sam, &key);
        assert!(trip["grid"].as_bool() != Some(true) && trip["days"].is_array(), "a trip keeps its page");
    }

    #[test]
    fn a_move_to_a_chapter_and_a_deleted_album_both_come_back() {
        let (sam, ids) = (&fixture().sam, fixture().ids);
        let key = made(sam, "Undo Garden Party", &ids[..2]);
        let (_, added) = json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Cake" }));
        let cake = added["key"].as_str().unwrap().to_string();
        let (status, moved) = json_of(
            "POST",
            &format!("/api/v1/albums/{key}/move"),
            sam,
            json!({ "ids": [ids[0], ids[2]], "chapter": cake }),
        );
        assert_eq!(
            (status, moved["was"].clone()),
            (200, json!([[ids[0], null]])),
            "only the album's own photograph moves"
        );
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/albums/{key}/move"),
                sam,
                json!({ "ids": [ids[0]], "chapter": "no-such" })
            )
            .0,
            404
        );
        let (_, page_moved) = page(sam, &key);
        assert_eq!(page_moved["sections"][0]["count"].as_i64(), Some(1), "{page_moved}");
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{key}/move"), sam, json!({ "was": moved["was"] })).0, 204);
        let (_, back) = page(sam, &key);
        assert_eq!(back["sections"], json!([]), "{back}");

        assert_eq!(
            json_of("POST", &format!("/api/v1/albums/{key}/move"), sam, json!({ "ids": [ids[1]], "chapter": cake })).0,
            200
        );
        let (_, losses) = json_of("GET", &format!("/api/v1/albums/{key}/losses"), sam, Value::Null);
        assert_eq!(
            (
                losses["photos"].as_i64(),
                losses["chapters"].as_i64(),
                losses["link"].as_bool(),
                losses["typed"].as_bool()
            ),
            (Some(2), Some(1), Some(false), Some(true)),
            "{losses}"
        );
        let (_, before) = page(sam, &key);
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}"), sam, Value::Null).0, 200);
        assert_eq!(page(sam, &key).0, 404);
        let (status, restored) = json_of("POST", &format!("/api/v1/albums/{key}/restore"), sam, Value::Null);
        assert_eq!((status, restored["name"].as_str()), (200, Some("Undo Garden Party")), "{restored}");
        let (_, after) = page(sam, &key);
        assert_eq!(after, before);
        assert_eq!(json_of("POST", &format!("/api/v1/albums/{key}/restore"), sam, Value::Null).0, 404, "an Undo once");
    }

    #[test]
    fn what_a_photograph_carries_through_the_trash_includes_its_chapter() {
        let (sam, ids) = (&fixture().sam, fixture().ids);
        let key = trip(sam, "Kept Chapter Holiday", &ids[..1]);
        let (_, added) = json_of("POST", &format!("/api/v1/albums/{key}/chapters"), sam, json!({ "name": "Sea" }));
        let chapter = added["key"].as_str().unwrap().to_string();
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/chapters/{chapter}/photos"),
                sam,
                json!({ "ids": [ids[0]], "inside": true })
            )
            .0,
            200
        );
        let server = &fixture().server;
        let photo = server.home.any_photo(ids[0]).unwrap();
        let kept = server.home.blocking(move |catalog| crate::manage::keep(catalog, &photo, None)).unwrap();
        let said = serde_json::to_value(&kept).unwrap();
        assert!(said["chapters"].as_array().unwrap().contains(&json!(chapter)), "{said}");

        let (album, id) = (key.clone(), ids[0]);
        server.home.blocking(move |catalog| {
            catalog.put_in_chapter(&album, None, &[id]).unwrap();
            catalog.set_in_album(&album, &[id], false).unwrap();
        });
        let (path, gives) = (server.home.any_photo(ids[0]).unwrap().path, kept);
        server.home.blocking(move |catalog| crate::manage::give(catalog, id, &path, &gives));
        server.home.forget_albums();
        let (_, back) = page(sam, &key);
        assert_eq!((back["count"].as_i64(), back["chapters"][0]["count"].as_i64()), (Some(1), Some(1)));
        let old: crate::manage::Kept =
            serde_json::from_value(json!({ "rating": 0, "flag": "none", "edits": null, "albums": [] })).unwrap();
        assert_eq!(serde_json::to_value(&old).unwrap()["chapters"], json!([]), "a trash from before has none");
    }

    #[test]
    fn a_photograph_put_on_a_day_stays_there() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let key = trip(sam, "Placed Holiday", &fixture.ids[..3]);
        let days_of = |page: &Value| -> Vec<(i64, i64)> {
            page["days"]
                .as_array()
                .unwrap()
                .iter()
                .map(|day| (day["number"].as_i64().unwrap(), day["count"].as_i64().unwrap()))
                .collect()
        };
        let before = days_of(&page(sam, &key).1);
        let far = before.iter().map(|(day, _)| *day).max().unwrap() + 10;
        let path = format!("/api/v1/albums/{key}/placed");
        let (status, said) = json_of("POST", &path, sam, json!({ "ids": [fixture.ids[0]], "day": far }));
        assert_eq!(status, 200, "{said}");
        assert_eq!(said["was"], json!([[fixture.ids[0], null]]));
        let now = days_of(&page(sam, &key).1);
        assert_eq!(now.last(), Some(&(far, 1)), "{now:?}");
        assert_eq!(now.iter().map(|(_, count)| count).sum::<i64>(), 3);

        let (status, given) =
            json_of("GET", &format!("/api/v1/albums/{key}/candidates?day={}", far + 1), sam, Value::Null);
        assert_eq!(status, 200, "{given}");
        let ids: Vec<i64> =
            given["photos"].as_array().unwrap().iter().map(|photo| photo["id"].as_i64().unwrap()).collect();
        assert_eq!((ids.len(), ids.first()), (3, Some(&fixture.ids[0])), "{given}");

        assert_eq!(json_of("PUT", &path, sam, json!({ "was": said["was"] })).0, 204);
        assert_eq!(days_of(&page(sam, &key).1), before, "Undo puts it back on its own date");

        let looker = account("Placed Looker", Level::View);
        assert_eq!(
            json_of("POST", &path, &looker, json!({ "ids": [fixture.ids[0]], "day": far })).0,
            403,
            "a reader places nothing"
        );
    }

    #[test]
    fn a_day_has_its_own_order_and_a_camera_its_clock() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let key = trip(sam, "Ordered Holiday", &fixture.ids[..3]);
        let (_, page_now) = page(sam, &key);
        let day = page_now["days"].as_array().unwrap().iter().find(|day| day["shown"].as_array().unwrap().len() > 1);
        let day = day.expect("a day with two photos");
        let shown: Vec<i64> =
            day["shown"].as_array().unwrap().iter().map(|tile| tile["id"].as_i64().unwrap()).collect();
        let reversed: Vec<i64> = shown.iter().rev().copied().collect();
        let path = format!("/api/v1/albums/{key}/order");
        let (status, said) = json_of("POST", &path, sam, json!({ "ids": reversed }));
        assert_eq!(status, 200, "{said}");
        let first = |page: &Value| -> (Vec<i64>, bool) {
            let day = page["days"].as_array().unwrap().iter().find(|have| have["number"] == day["number"]).unwrap();
            (
                day["shown"].as_array().unwrap().iter().map(|tile| tile["id"].as_i64().unwrap()).collect(),
                day["ordered"].as_bool().unwrap(),
            )
        };
        assert_eq!(first(&page(sam, &key).1), (reversed.clone(), true));
        let (_, reset) = json_of("POST", &path, sam, json!({ "ids": reversed, "reset": true }));
        assert_eq!(first(&page(sam, &key).1), (shown.clone(), false));
        assert_eq!(json_of("PUT", &path, sam, json!({ "was": reset["was"] })).0, 204);
        assert_eq!(first(&page(sam, &key).1).0, reversed, "Undo of Reset");

        let (status, cameras) = json_of("GET", &format!("/api/v1/albums/{key}/cameras"), sam, Value::Null);
        assert_eq!((status, cameras.is_array()), (200, true), "{cameras}");
        let clock = json!({ "camera": "SONY|ILCE-7M4|9", "by": 3600 });
        assert_eq!(json_of("PUT", "/api/v1/clocks", sam, clock).0, 403);
        let declined = json!({ "camera": "SONY|ILCE-7M4|9", "seconds": 3600 });
        assert_eq!(json_of("POST", "/api/v1/clocks/decline", sam, declined).0, 403, "nor its Not Now");
        assert_eq!(json_of("GET", "/api/v1/libraries/999999/cameras", sam, Value::Null).0, 404);
        let (status, code) = json_of("GET", "/api/v1/clocks/code?millis=1669000000123", sam, Value::Null);
        assert_eq!(
            (status, code["width"].as_u64(), code["modules"].as_str().map(str::len)),
            (200, Some(21), Some(441))
        );
        let looker = account("Ordered Looker", Level::View);
        assert_eq!(json_of("POST", &path, &looker, json!({ "ids": reversed })).0, 403, "a reader orders nothing");
    }

    #[test]
    fn a_days_cover_is_the_one_chosen() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let key = trip(sam, "Covered Holiday", &fixture.ids[..3]);

        let far = 30_000;
        let placed = json!({ "ids": [fixture.ids[0], fixture.ids[1]], "day": far });
        assert_eq!(json_of("POST", &format!("/api/v1/albums/{key}/placed"), sam, placed).0, 200);
        let day =
            |page: &Value| page["days"].as_array().unwrap().iter().find(|day| day["number"] == far).unwrap().clone();
        let first = day(&page(sam, &key).1);
        let other = first["shown"]
            .as_array()
            .unwrap()
            .iter()
            .map(|photo| photo["id"].clone())
            .find(|id| *id != first["cover"])
            .unwrap();
        let path = format!("/api/v1/albums/{key}/cover");
        let (status, said) = json_of("PUT", &path, sam, json!({ "day": first["number"], "id": other }));
        assert_eq!((status, said["was"].clone()), (200, Value::Null), "{said}");
        assert_eq!(day(&page(sam, &key).1)["cover"], other);
        assert_eq!(json_of("PUT", &path, sam, json!({ "day": first["number"], "id": null })).0, 200);
        assert_eq!(day(&page(sam, &key).1)["cover"], first["cover"], "Undo: its first again");
        let looker = account("Cover Looker", Level::View);
        assert_eq!(
            json_of("PUT", &path, &looker, json!({ "day": first["number"], "id": other })).0,
            403,
            "a reader chooses no cover"
        );
    }
}
