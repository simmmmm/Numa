use std::collections::{HashMap, HashSet};
use std::sync::{Arc, MutexGuard};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use numa_io::catalog::{library_of, Filter, Library, Photo, Sort};
use numa_io::words::{self, Index};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Signed;
use crate::grants::Level;
use crate::home::when;
use crate::store::Account;
use crate::{Fail, Server};

#[derive(Deserialize, Default)]
pub struct Wanted {
    library: Option<i64>,
    person: Option<String>,
    album: Option<String>,
    q: Option<String>,

    thing: Option<String>,

    by: Option<String>,

    flag: Option<String>,

    rating: Option<u8>,

    label: Option<String>,

    keyword: Option<String>,

    camera: Option<String>,

    place: Option<String>,

    region: Option<String>,

    date: Option<String>,

    sort: Option<String>,

    reversed: Option<String>,

    chapter: Option<String>,
}

impl Wanted {

    pub(crate) fn of_album(album: &str, flag: Option<String>, rating: Option<u8>) -> Self {
        Wanted { album: Some(album.to_string()), flag, rating, ..Wanted::default() }
    }

    fn plain(&self) -> Option<String> {
        let elsewhere = [
            &self.person,
            &self.album,
            &self.q,
            &self.thing,
            &self.by,
            &self.camera,
            &self.place,
            &self.region,
            &self.chapter,
            &self.keyword,
        ];
        if elsewhere.iter().any(|filter| given(filter).is_some()) {
            return None;
        }
        Some(format!(
            "{:?}",
            (
                self.library,
                given(&self.flag),
                self.rating,
                given(&self.label),
                given(&self.date),
                given(&self.sort),
                given(&self.reversed)
            )
        ))
    }

    fn sorted(&self) -> Option<Sort> {
        match given(&self.sort).as_deref() {
            Some("name") => Some(Sort::Name),
            Some("rating") => Some(Sort::Rating),
            Some("sharpness") => Some(Sort::Sharpness),
            Some("suggestion") => Some(Sort::Suggested),
            Some("label") => Some(Sort::Label),
            _ => None,
        }
    }
}

use crate::listing::{Listed, EVERYTHING};

fn given(text: &Option<String>) -> Option<String> {
    text.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
}

pub async fn libraries(State(server): State<Arc<Server>>, Signed(me): Signed) -> Json<Vec<Value>> {
    let mine = server.home.sent_folder(&me.name);

    let mut libraries = server.home.libraries(&me);
    libraries.sort_by_cached_key(|library| std::cmp::Reverse(server.home.newest(library.id)));
    let rows = libraries.into_iter().map(|library| {

        let card = card(&server, library.id);
        json!({ "id": library.id, "name": library.label(), "count": server.home.count(library.id), "mine": library.path == mine, "level": me.sight.library(library.id), "card": shown(&card) })
    });
    Json(rows.collect())
}

fn card(server: &Server, library: i64) -> Arc<numa_io::folder_card::Card> {
    static CARDS: std::sync::Mutex<(u64, Option<HashMap<i64, Arc<numa_io::folder_card::Card>>>)> =
        std::sync::Mutex::new((0, None));
    let turn = server.home.turn();
    let mut cards = CARDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if cards.0 != turn || cards.1.is_none() {
        *cards = (turn, Some(HashMap::new()));
    }
    let kept = cards.1.get_or_insert_with(HashMap::new);
    kept.entry(library).or_insert_with(|| Arc::new(server.home.card(library))).clone()
}

fn shown(card: &numa_io::folder_card::Card) -> Value {
    json!({
        "year": card.year(), "last": card.last, "mosaic": card.mosaic.iter().map(|shot| shot.id).collect::<Vec<_>>(),
        "facts": card.facts(card.year()), "factsAlone": card.facts(None),
    })
}

async fn listed(server: &Arc<Server>, me: &Account, wanted: &Wanted) -> Result<Arc<Listed>, Fail> {
    let (plain, turn) = (wanted.plain(), server.home.turn());
    if let Some(kept) = plain.as_deref().and_then(|query| server.listings.kept(&me.sight, query, turn)) {
        return Ok(kept);
    }
    let listed = Arc::new(Listed::of(chosen(server, me, wanted).await?, wanted.sorted().is_some()));

    if let Some(query) = plain.filter(|_| server.home.turn() == turn) {
        server.listings.keep(me.sight.clone(), query, turn, listed.clone());
    }
    Ok(listed)
}

pub async fn months(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Vec<Value>>, Fail> {
    let listed = listed(&server, &me, &wanted).await?;

    let rows = listed.months.iter().map(|(month, run)| {
        let mut libraries: Vec<(i64, usize)> = Vec::new();
        for photo in &listed.photos[run.clone()] {
            let library = library_of(photo.id);
            match libraries.iter_mut().find(|(id, _)| *id == library) {
                Some((_, n)) => *n += 1,
                None => libraries.push((library, 1)),
            }
        }
        libraries.sort_by_key(|library| std::cmp::Reverse(library.1));
        let libraries: Vec<Value> =
            libraries.into_iter().map(|(id, count)| json!({ "id": id, "count": count })).collect();
        json!({ "month": month, "count": run.len(), "libraries": libraries })
    });
    Ok(Json(rows.collect()))
}

pub async fn month(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(month): Path<String>,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Vec<Value>>, Fail> {
    let shaped = month == EVERYTHING
        || month.len() == 7
            && month.as_bytes()[4] == b'-'
            && month.chars().enumerate().all(|(at, c)| at == 4 || c.is_ascii_digit());
    if !shaped {
        return Err(Fail::bad("A month is written 2026-03."));
    }
    let photos = listed(&server, &me, &wanted).await?.month(&month);
    let marks = Marks::of(&server, &photos);
    let rows =
        tokio::task::spawn_blocking(move || photos.iter().map(|photo| marks.shaped(photo)).collect::<Vec<Value>>())
            .await
            .map_err(Fail::internal)?;
    Ok(Json(rows))
}

pub(crate) struct Marks {
    bursts: HashMap<(i64, i64), usize>,
    live: HashSet<i64>,
}

impl Marks {
    pub(crate) fn of<'a>(server: &Server, photos: impl IntoIterator<Item = &'a Photo>) -> Self {
        let libraries = photos.into_iter().map(|photo| library_of(photo.id)).collect::<HashSet<i64>>();
        Marks { bursts: server.home.bursts(libraries), live: server.home.live() }
    }

    pub(crate) fn shaped(&self, photo: &Photo) -> Value {
        let aspect = photo.aspect.or_else(|| {
            numa_io::thumbs::cached_size(&photo.path, photo.mtime, numa_io::thumbs::LIBRARY_EDGE)
                .map(|(w, h)| w as f32 / h as f32)
        });
        let video = numa_io::video::is_video(&photo.path);
        let aspect = aspect.or_else(|| {
            video
                .then(|| numa_io::video::probe(&photo.path))
                .flatten()
                .and_then(|film| film.size)
                .map(|(w, h)| w as f32 / h as f32)
        });
        let mut row = self.tile(photo);
        row["aspect"] = json!(aspect.unwrap_or(1.5));
        row
    }

    fn tile(&self, photo: &Photo) -> Value {
        let library = library_of(photo.id);
        let stack = photo.burst.filter(|_| photo.best_of_burst).and_then(|burst| self.bursts.get(&(library, burst)));

        let mut row = json!({
            "id": photo.id, "name": photo.path.file_name().map(|name| name.to_string_lossy()), "taken": when(photo),
            "rating": photo.rating, "flag": crate::photos::flag_name(photo.flag), "label": photo.label.name(), "edited": photo.edited, "raw": numa_io::raw::is_raw(&photo.path),
            "stack": stack, "v": crate::photos::version(photo),
        });

        if numa_io::video::is_video(&photo.path) {
            row["video"] = json!(true);
            row["seconds"] = json!(numa_io::video::probe(&photo.path).and_then(|film| film.seconds));
            row["poster"] = json!(crate::video::ffmpeg().is_some());
        }
        if self.live.contains(&photo.id) {
            row["live"] = json!(true);
        }
        row
    }
}

pub(crate) async fn chosen(server: &Arc<Server>, me: &Account, wanted: &Wanted) -> Result<Vec<Photo>, Fail> {
    let mut libraries = server.home.reach(me);
    if let Some(only) = wanted.library {
        libraries.retain(|library| library.id == only);
        if libraries.is_empty() {
            return Err(Fail(StatusCode::NOT_FOUND, "There is no such folder.".into()));
        }
    }
    let ids: Vec<i64> = libraries.iter().map(|library| library.id).collect();
    let mut photos = server.home.shown(me, &ids);
    let tests = tests(server, &libraries, &photos, wanted).await?;
    photos.retain(|photo| tests.iter().all(|(_, test)| test(photo)));
    let reversed = given(&wanted.reversed).is_some_and(|value| value == "1");
    match wanted.sorted() {
        Some(sort) => photos.sort_by(|a, b| sort.compare(reversed, a, b)),
        None => {
            let oldest_first = (wanted.library.is_some() || given(&wanted.album).is_some()) != reversed;
            photos.sort_by(|a, b| order(when(a), when(b), oldest_first).then_with(|| a.path.cmp(&b.path)));
        }
    }
    Ok(photos)
}

fn order(a: i64, b: i64, oldest_first: bool) -> std::cmp::Ordering {
    const DAY: i64 = 86_400;
    match oldest_first {
        true => a.cmp(&b),
        false => b.div_euclid(DAY).cmp(&a.div_euclid(DAY)).then(a.cmp(&b)),
    }
}

type Test = (&'static str, Box<dyn Fn(&Photo) -> bool + Send + Sync>);

async fn tests(
    server: &Arc<Server>,
    libraries: &[Library],
    photos: &[Photo],
    wanted: &Wanted,
) -> Result<Vec<Test>, Fail> {
    let ids: Vec<i64> = libraries.iter().map(|library| library.id).collect();
    let mut tests: Vec<Test> = Vec::new();
    if let Some(only) = wanted.library {
        tests.push(("library", Box::new(move |photo: &Photo| library_of(photo.id) == only)));
    }
    if let Some(person) = given(&wanted.person) {
        let ids = ids.clone();
        let keep = server.home.ask(move |catalog| in_person(catalog, &ids, &person)).await?;
        tests.push(("person", Box::new(move |photo: &Photo| keep.contains(&photo.id))));
    }
    if let Some(album) = given(&wanted.album) {
        let ids = ids.clone();
        let keep = server.home.ask(move |catalog| in_album(catalog, &ids, &album)).await?;
        tests.push(("album", Box::new(move |photo: &Photo| keep.contains(&photo.id))));
    }
    if let Some(by) = given(&wanted.by) {
        let owners = crate::by::owners(server, libraries).await?;
        let nobody = by.eq_ignore_ascii_case(crate::by::UNKNOWN);
        tests.push((
            "by",
            Box::new(move |photo: &Photo| {
                owners.get(&photo.id).map_or(nobody, |owner| owner.eq_ignore_ascii_case(&by))
            }),
        ));
    }
    if let Some(thing) = given(&wanted.thing) {
        let at = words::THINGS.iter().position(|known| known.eq_ignore_ascii_case(&thing));
        let at = at.ok_or_else(|| Fail(StatusCode::NOT_FOUND, "Numa does not look for that thing.".into()))?;
        let keep: HashSet<i64> =
            saw(server, libraries, photos).into_iter().filter(|(_, saw)| saw.contains(&at)).map(|(id, _)| id).collect();
        tests.push(("thing", Box::new(move |photo: &Photo| keep.contains(&photo.id))));
    }
    if let Some(q) = given(&wanted.q) {
        let keep: HashSet<i64> = found(server, libraries.to_vec(), q).await?.into_iter().map(|(id, _)| id).collect();
        tests.push(("q", Box::new(move |photo: &Photo| keep.contains(&photo.id))));
    }
    if let Some(flag) = given(&wanted.flag) {
        tests.push(("flag", Box::new(move |photo: &Photo| crate::photos::flag_name(photo.flag) == flag)));
    }
    if let Some(stars) = wanted.rating {
        tests.push(("rating", Box::new(move |photo: &Photo| photo.rating >= stars)));
    }
    if let Some(label) = given(&wanted.label) {
        let label = crate::photos::label_from(&label)?;
        tests.push(("label", Box::new(move |photo: &Photo| photo.label == label)));
    }
    if let Some(keyword) = given(&wanted.keyword) {
        let keep: HashSet<i64> = infos(server, &ids)
            .await?
            .into_iter()
            .filter(|(_, info)| info.filed_under(&keyword))
            .map(|(id, _)| id)
            .collect();
        tests.push(("keyword", Box::new(move |photo: &Photo| keep.contains(&photo.id))));
    }
    if let (Some(chapter), Some(album)) = (given(&wanted.chapter), given(&wanted.album)) {
        let of_chapter = server.home.ask(move |catalog| catalog.chapter_of(&album).unwrap_or_default()).await?;
        tests.push((
            "chapter",
            Box::new(move |photo: &Photo| match chapter.as_str() {
                "none" => !of_chapter.contains_key(&photo.id),
                key => of_chapter.get(&photo.id).is_some_and(|have| have == key),
            }),
        ));
    }
    if let Some(date) = given(&wanted.date) {
        tests.push(("date", Box::new(move |photo: &Photo| numa_io::import::day(when(photo), 0).starts_with(&date))));
    }
    if let Some(camera) = given(&wanted.camera) {
        let names = cameras(server, &ids).await?;
        tests.push((
            "camera",
            Box::new(move |photo: &Photo| names.get(&photo.id).is_some_and(|name| name.eq_ignore_ascii_case(&camera))),
        ));
    }
    if let Some(place) = given(&wanted.place) {
        let keep = crate::map::taken_in(server, photos, &place, false);
        tests.push(("place", Box::new(move |photo: &Photo| keep.contains(&photo.id))));
    }
    if let Some(region) = given(&wanted.region) {
        let keep = crate::map::taken_in(server, photos, &region, true);
        tests.push(("region", Box::new(move |photo: &Photo| keep.contains(&photo.id))));
    }
    Ok(tests)
}

async fn infos(server: &Server, libraries: &[i64]) -> Result<HashMap<i64, numa_io::catalog::Info>, Fail> {
    let ids = libraries.to_vec();
    let infos = server
        .home
        .ask(move |catalog| {
            ids.iter().filter_map(|&id| catalog.infos(id).ok()).flatten().map(|(id, (info, _))| (id, info)).collect()
        })
        .await?;
    Ok(infos)
}

async fn cameras(server: &Server, libraries: &[i64]) -> Result<HashMap<i64, String>, Fail> {
    let ids = libraries.to_vec();
    let bodies = server
        .home
        .ask(move |catalog| {
            ids.iter().filter_map(|&id| catalog.bodies(id).ok()).flatten().collect::<Vec<(i64, String)>>()
        })
        .await?;
    Ok(bodies
        .into_iter()
        .filter(|(_, key)| !key.is_empty())
        .map(|(id, key)| (id, numa_io::clocks::camera_name(&key, &[])))
        .collect())
}

fn saw(server: &Server, libraries: &[Library], photos: &[Photo]) -> HashMap<i64, Vec<usize>> {
    let indexes = indexes(server, libraries);
    photos
        .iter()
        .filter_map(|photo| {
            Some((photo.id, indexes.get(&library_of(photo.id))?.saw(&photo.path, photo.mtime)?.to_vec()))
        })
        .collect()
}

fn in_person(catalog: &numa_io::catalog::Catalog, libraries: &[i64], person: &str) -> HashSet<i64> {
    let everyone = libraries.iter().flat_map(|&library| catalog.people(library).unwrap_or_default());
    everyone.filter(|(name, _)| name.eq_ignore_ascii_case(person)).flat_map(|(_, ids)| ids).collect()
}

fn in_album(catalog: &numa_io::catalog::Catalog, libraries: &[i64], album: &str) -> HashSet<i64> {
    let filter = Filter { album: Some(album.to_string()), ..Filter::default() };
    libraries
        .iter()
        .flat_map(|&library| catalog.photos(library, &filter).unwrap_or_default())
        .map(|photo| photo.id)
        .collect()
}

pub async fn people(State(server): State<Arc<Server>>, Signed(me): Signed) -> Result<Json<Vec<Value>>, Fail> {
    let libraries: Vec<i64> = server.home.reach(&me).iter().map(|library| library.id).collect();
    let shown = server.home.shown(&me, &libraries);
    let found = server
        .home
        .ask(move |catalog| {
            libraries.iter().flat_map(|&library| catalog.people(library).unwrap_or_default()).collect::<Vec<_>>()
        })
        .await?;
    let mut everyone: Vec<(String, HashSet<i64>)> = Vec::new();
    for (name, ids) in found {
        match everyone.iter_mut().find(|(have, _)| have.eq_ignore_ascii_case(&name)) {
            Some((_, have)) => have.extend(ids),
            None => everyone.push((name, ids.into_iter().collect())),
        }
    }

    let mut rows: Vec<(String, usize, i64)> = everyone
        .into_iter()
        .filter_map(|(name, ids)| {
            let theirs: Vec<&Photo> = shown.iter().filter(|photo| ids.contains(&photo.id)).collect();
            Some((name, theirs.len(), theirs.first()?.id))
        })
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    Ok(Json(
        rows.into_iter()
            .map(|(name, count, portrait)| json!({ "name": name, "count": count, "portrait": portrait }))
            .collect(),
    ))
}

pub async fn albums(State(server): State<Arc<Server>>, Signed(me): Signed) -> Result<Json<Vec<Value>>, Fail> {
    let libraries: Vec<i64> = server.home.reach(&me).iter().map(|library| library.id).collect();
    let shown: HashMap<i64, i64> =
        server.home.shown(&me, &libraries).iter().map(|photo| (photo.id, when(photo))).collect();
    let (albums, kinds) = server
        .home
        .ask(move |catalog| {
            let albums = catalog.albums().unwrap_or_default();

            let albums = albums
                .into_iter()
                .map(|(key, name)| {
                    (
                        in_album(catalog, &libraries, &key),
                        catalog.chapters(&key).map_or(0, |chapters| chapters.len()),
                        key,
                        name,
                    )
                })
                .collect::<Vec<_>>();
            (albums, catalog.album_kinds().unwrap_or_default())
        })
        .await?;
    let mut rows = Vec::new();
    for (ids, chapters, key, name) in albums {
        let times: Vec<i64> = ids.iter().filter_map(|id| shown.get(id).copied()).collect();
        let owner = server.store.album_owner(&key);
        let mine = owner.as_deref().is_some_and(|owner| owner.eq_ignore_ascii_case(&me.name));

        let person = crate::shared::is_person(&server.store, &me, &key, false);
        if times.is_empty() && !person && !((me.admin || mine) && server.home.album(&key).await?.is_empty()) {
            continue;
        }

        let all = server.home.album(&key).await?;
        let may_change = me.admin || mine || owner.is_none() && all.iter().all(|id| me.sight.level(*id) == Level::Edit);
        let people = server.store.album_people(&key).len();
        let add = crate::shared::may_add(&server.store, &me, &key);
        let kind = kinds.get(&key).map_or("album", |kind| kind.name());
        rows.push(json!({
            "key": key, "name": name, "count": times.len(), "owner": owner, "mine": mine, "people": people, "add": add,
            "may_change": may_change, "kind": kind, "chapters": chapters, "first": times.iter().min(), "last": times.iter().max(),
        }));
    }
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct Renamed {
    name: String,
}

pub(crate) async fn seen(server: &Arc<Server>, me: &Account, key: &str) -> Result<(), Fail> {
    let ids = server.home.album(key).await?;
    let known = server.home.ask({
        let key = key.to_string();
        move |catalog| catalog.albums().unwrap_or_default().iter().any(|(have, _)| *have == key)
    });

    let owner = server.store.album_owner(key);
    let owns = owner.as_deref().is_some_and(|owner| owner.eq_ignore_ascii_case(&me.name));
    if !known.await?
        || !me.admin
            && !owns
            && !crate::shared::is_person(&server.store, me, key, false)
            && !ids.iter().any(|id| me.sight.level(*id) >= Level::View || me.sight.blurred.contains(id))
    {
        return Err(Fail(StatusCode::NOT_FOUND, "There is no such album.".into()));
    }
    match me.admin || owns || owner.is_none() && ids.iter().all(|id| me.sight.level(*id) == Level::Edit) {
        true => Ok(()),
        false if owner.is_some() => {
            Err(Fail(StatusCode::FORBIDDEN, "Only the album's owner changes this album.".into()))
        }
        false => Err(Fail(
            StatusCode::FORBIDDEN,
            "Only someone who may edit every photograph in it changes this album.".into(),
        )),
    }
}

pub(crate) async fn writes_days(server: &Arc<Server>, me: &Account, key: &str) -> Result<(), Fail> {
    match seen(server, me, key).await {
        Err(Fail(StatusCode::FORBIDDEN, _)) if crate::shared::is_person(&server.store, me, key, true) => Ok(()),
        said => said,
    }
}

pub async fn rename_album(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(renamed): Json<Renamed>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let (name, at) = (renamed.name.trim().to_string(), key.clone());
    server.home.ask(move |catalog| catalog.rename_album(&at, &name)).await?.map_err(Fail::bad)?;
    server.home.forget_albums();
    Ok(Json(json!({ "key": key, "name": renamed.name.trim() })))
}

pub async fn delete_album(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {
    seen(&server, &me, &key).await?;
    let gone = key.clone();

    let were = crate::album::delete_kept(&server, &me, &key).await?;
    server.store.forget_album(&gone);
    server.home.forget_albums();
    crate::album_sync::gone(&server.store, &gone);
    for id in were {
        server.store.touch(id);
    }
    Ok(Json(json!({ "deleted": true })))
}

pub async fn search(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Vec<Value>>, Fail> {
    let q = given(&wanted.q).ok_or_else(|| Fail::bad("Say what to look for."))?;
    let found = found(&server, server.home.reach(&me), q).await?;
    let kept: HashMap<i64, Photo> =
        chosen(&server, &me, &Wanted { q: None, ..wanted }).await?.into_iter().map(|photo| (photo.id, photo)).collect();
    let photos: Vec<(&Photo, f32)> =
        found.into_iter().filter_map(|(id, score)| Some((kept.get(&id)?, score))).collect();
    let marks = Marks::of(&server, photos.iter().map(|(photo, _)| *photo));
    Ok(Json(
        photos
            .iter()
            .map(|(photo, score)| {
                let mut row = marks.tile(photo);
                row["score"] = json!(score);
                row
            })
            .collect(),
    ))
}

async fn found(server: &Arc<Server>, libraries: Vec<Library>, q: String) -> Result<Vec<(i64, f32)>, Fail> {
    let named = libraries.clone();
    let (who, rest) = server.home.ask(move |catalog| words::people_in(catalog, &named, &q)).await?;
    let ids: Vec<i64> = libraries.iter().map(|library| library.id).collect();
    let photos = server.home.photos(&ids);
    if rest.trim().is_empty() {
        let who = who.unwrap_or_default();
        return Ok(photos.iter().filter(|photo| who.contains(&photo.id)).map(|photo| (photo.id, 1.0)).collect());
    }
    let (asked, within) = (rest.clone(), ids.clone());
    let captions: HashMap<i64, String> = server
        .home
        .ask(move |catalog| {
            within
                .iter()
                .flat_map(|library| catalog.captions(*library).unwrap_or_default())
                .map(|(id, (caption, _))| (id, caption))
                .collect()
        })
        .await?;
    let said: Vec<(i64, f32)> = photos
        .iter()
        .filter(|photo| who.as_ref().is_none_or(|who| who.contains(&photo.id)))
        .filter(|photo| captions.get(&photo.id).is_some_and(|caption| numa_io::catalog::caption_says(caption, &asked)))
        .map(|photo| (photo.id, 1.0))
        .collect();
    if !words::installed() {
        let why = "Search in words starts once its model has downloaded; names and captions work already.";
        return if said.is_empty() { Err(Fail(StatusCode::SERVICE_UNAVAILABLE, why.into())) } else { Ok(said) };
    }
    let server = server.clone();
    let seen: Vec<(i64, f32)> = tokio::task::spawn_blocking(move || {
        let numbers = words::embed_text(&rest).map_err(Fail::internal)?;
        let indexes = indexes(&server, &libraries);
        let scored: Vec<(i64, f32)> = photos
            .iter()
            .filter(|photo| who.as_ref().is_none_or(|who| who.contains(&photo.id)))
            .filter_map(|photo| {
                let index = indexes.get(&library_of(photo.id))?;
                Some((photo.id, words::cosine(index.get(&photo.path, photo.mtime)?, &numbers)))
            })
            .collect();
        Ok::<_, Fail>(words::ranked(scored))
    })
    .await
    .map_err(Fail::internal)??;
    Ok(captioned_first(said, seen))
}

fn captioned_first(said: Vec<(i64, f32)>, seen: Vec<(i64, f32)>) -> Vec<(i64, f32)> {
    let named: std::collections::HashSet<i64> = said.iter().map(|(id, _)| *id).collect();
    said.into_iter().chain(seen.into_iter().filter(|(id, _)| !named.contains(id))).collect()
}

pub fn indexes<'a>(server: &'a Server, libraries: &[Library]) -> MutexGuard<'a, HashMap<i64, Index>> {
    let mut indexes = server.words.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for library in libraries {
        indexes.entry(library.id).or_insert_with(|| Index::open(&library.path));
    }
    indexes
}

pub async fn filters(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Value>, Fail> {
    let libraries = server.home.reach(&me);
    let ids: Vec<i64> = libraries.iter().map(|library| library.id).collect();
    let photos = server.home.shown(&me, &ids);
    let tests = tests(&server, &libraries, &photos, &wanted).await?;
    let people = {
        let ids = ids.clone();
        server
            .home
            .ask(move |catalog| ids.iter().flat_map(|&id| catalog.people(id).unwrap_or_default()).collect::<Vec<_>>())
            .await?
    };
    let mut named: HashMap<i64, Vec<String>> = HashMap::new();
    for (name, photos) in people {
        photos.into_iter().for_each(|id| named.entry(id).or_default().push(name.clone()));
    }
    let cameras = cameras(&server, &ids).await?;
    let infos = infos(&server, &ids).await?;
    let owners = crate::by::owners(&server, &libraries).await?;
    let (places, looking) = crate::places::known(&server, &photos);
    let answer = tokio::task::spawn_blocking(move || {
        let saw = saw(&server, &libraries, &photos);

        let within = |own: &str| photos.iter().filter(|photo| tests.iter().all(|(key, test)| *key == own || test(photo))).collect::<Vec<&Photo>>();
        let here: Vec<(&str, &str)> = within("place").iter().filter_map(|photo| places.get(&photo.id).copied()).collect();
        let lands = tally(here.iter().map(|(_, country)| *country)).into_iter().map(|(country, count)| {
            let towns = tally(here.iter().filter(|(_, land)| *land == country).map(|(town, _)| *town));
            json!({ "country": country, "count": count, "towns": towns })
        });
        let mut years = tally(within("date").iter().map(|photo| numa_io::import::day(when(photo), 0)[..4].to_string()));
        years.sort_by(|a, b| b.0.cmp(&a.0));
        let mut by = tally(within("by").iter().map(|photo| owners.get(&photo.id).map(String::as_str)));
        by.sort_by_key(|(account, count)| (account.is_none(), std::cmp::Reverse(*count)));
        let mut ratings = [0usize; 6];
        within("rating").iter().for_each(|photo| ratings[photo.rating.min(5) as usize] += 1);
        json!({
            "libraries": tally(within("library").iter().map(|photo| library_of(photo.id))),
            "people": tally(within("person").iter().flat_map(|photo| named.get(&photo.id).into_iter().flatten().map(String::as_str))),
            "places": lands.collect::<Vec<Value>>(),
            "looking": looking,
            "cameras": tally(within("camera").iter().filter_map(|photo| cameras.get(&photo.id).map(String::as_str))),
            "years": years,
            "by": by,
            "things": tally(within("thing").iter().flat_map(|photo| saw.get(&photo.id).into_iter().flatten().map(|&at| words::THINGS[at]))),
            "flags": tally(within("flag").iter().map(|photo| crate::photos::flag_name(photo.flag))),
            "labels": tally(within("label").iter().map(|photo| photo.label.name())),
            "keywords": tally(within("keyword").iter().flat_map(|photo| infos.get(&photo.id).into_iter().flat_map(|info| info.keywords.iter().map(String::as_str)))),
            "ratings": ratings,
        })
    })
    .await
    .map_err(Fail::internal)?;
    Ok(Json(answer))
}

fn tally<T: Ord + std::hash::Hash>(values: impl Iterator<Item = T>) -> Vec<(T, usize)> {
    let mut counts: HashMap<T, usize> = HashMap::new();
    values.for_each(|value| *counts.entry(value).or_default() += 1);
    let mut rows: Vec<(T, usize)> = counts.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

#[derive(Deserialize)]
pub struct Since {
    since: Option<i64>,

    gone: Option<u8>,

    rules: Option<u32>,

    synced: Option<u8>,

    videos: Option<u8>,
}

pub async fn in_step(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    headers: axum::http::HeaderMap,
    Path(id): Path<i64>,
    Query(asked): Query<Since>,
) -> Result<axum::response::Response, Fail> {
    use axum::response::IntoResponse;
    let now = crate::store::now();
    let library = server.home.libraries(&me).into_iter().find(|library| library.id == id);
    let library = library.ok_or_else(|| Fail(StatusCode::NOT_FOUND, "There is no such folder.".into()))?;
    let behind = asked.rules.is_some_and(|rules| rules < numa_io::home::sync::RULES);
    let since = if behind { 0 } else { asked.since.unwrap_or(0) };
    let updated = server.store.updated();
    let videos = asked.videos == Some(1);
    let photos = server.home.files(id);

    let times = server.home.ask(move |catalog| catalog.times(id)).await?.map_err(Fail::internal)?;
    let mut rows = tokio::task::spawn_blocking(move || {
        photos
            .iter()
            .filter(|photo| videos || !numa_io::video::is_video(&photo.path))
            .filter_map(|photo| {
                let changed = updated.get(&photo.id).copied().unwrap_or(0).max(photo.mtime);
                (changed > since).then(|| {
                    let path = photo.path.strip_prefix(&library.path).unwrap_or(&photo.path);
                    json!({
                        "id": photo.id,
                        "path": path.to_string_lossy(),
                        "size": std::fs::metadata(&photo.path).map(|meta| meta.len()).ok(),
                        "mtime": photo.mtime,
                        "taken": when(photo),
                        "rating": photo.rating,
                        "flag": crate::photos::flag_name(photo.flag),
                        "label": photo.label.name(),
                        "time": numa_io::catalog::SetTime::text(times.get(&photo.id)),
                        "edited": photo.edited,
                        "updated": changed,
                    })
                })
            })
            .collect::<Vec<Value>>()
    })
    .await
    .map_err(Fail::internal)?;
    if asked.gone == Some(1) {
        crate::sync::with_albums(&server, &mut rows).await?;
        crate::sync::with_captions(&server, id, &mut rows).await?;
        crate::sync::with_infos(&server, id, &mut rows).await?;
        rows.extend(crate::sync::deletes(&server, id, since));
    }
    if asked.synced == Some(1) {
        crate::sync::note(&server, &headers, &me.name, id);
    }
    Ok(([("x-numa-now", now.to_string())], Json(rows)).into_response())
}

#[cfg(test)]
mod tests {
    use super::{order, Sort, Wanted};

    #[test]
    fn what_a_caption_names_comes_before_what_the_model_finds() {
        let found = super::captioned_first(vec![(3, 1.0)], vec![(1, 0.4), (3, 0.3), (2, 0.2)]);
        assert_eq!(found, [(3, 1.0), (1, 0.4), (2, 0.2)]);
    }

    #[test]
    fn a_day_reads_forward_with_the_newest_day_on_top() {
        let day = 86_400;
        let mut times = vec![day + 10, 2 * day + 5, day + 3, 2 * day + 9];
        times.sort_by(|a, b| order(*a, *b, false));
        assert_eq!(times, [2 * day + 5, 2 * day + 9, day + 3, day + 10]);

        times.sort_by(|a, b| order(*a, *b, true));
        assert_eq!(times, [day + 3, day + 10, 2 * day + 5, 2 * day + 9]);
    }

    #[test]
    fn a_still_without_a_shape_is_not_read_as_a_video() {

        let boxed =
            |kind: &[u8], content: &[u8]| [&((content.len() + 8) as u32).to_be_bytes()[..], kind, content].concat();
        let mut tkhd = vec![0u8; 84];
        tkhd[40..44].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        tkhd[76..80].copy_from_slice(&(1000u32 << 16).to_be_bytes());
        tkhd[80..84].copy_from_slice(&(2000u32 << 16).to_be_bytes());
        let path = std::env::temp_dir().join(format!("numa-shaped-{}.jpg", std::process::id()));
        std::fs::write(&path, boxed(b"moov", &boxed(b"trak", &boxed(b"tkhd", &tkhd)))).unwrap();
        let photo = numa_io::catalog::Photo {
            id: 1,
            path: path.clone(),
            mtime: 0,
            taken: None,
            rating: 0,
            flag: numa_io::catalog::Flag::None,
            label: numa_io::catalog::Label::None,
            sharpness: None,
            blown: None,
            best_of_burst: false,
            burst: None,
            echo: None,
            exposure: None,
            focal35: None,
            raw_clipped: None,
            raw_dark: None,
            eyes_closed: None,
            faces: None,
            face_sharpness: None,
            brightness: None,
            contrast: None,
            suggested: None,
            edited: false,
            aspect: None,
        };
        let marks = super::Marks { bursts: Default::default(), live: Default::default() };
        let row = marks.shaped(&photo);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(row["aspect"], 1.5);
    }

    #[test]
    fn only_a_named_sort_is_a_sort() {
        let sort = |name: &str| Wanted { sort: Some(name.into()), ..Wanted::default() }.sorted();
        assert!(sort("date").is_none() && sort("").is_none() && sort("nonsense").is_none());
        assert!(matches!(sort("name"), Some(Sort::Name)) && matches!(sort("suggestion"), Some(Sort::Suggested)));
    }
}
