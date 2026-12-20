use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use numa_io::catalog::Filter;
use numa_io::catalog::{AlbumChapter, AlbumKind, ChapterPlace};
use numa_io::home::album_sync::{day_doc, day_kept, digest, some, AlbumDoc, ChapterDoc, PlaceDoc, Sent, TextDoc};
use rusqlite::params;
use serde_json::{json, Value};

use crate::auth::Signed;
use crate::grants::Level;
use crate::store::{now, Account, Store};
use crate::timeline::seen;
use crate::{Fail, Server};

fn table(store: &Store) {
    let _ = store.with(|conn| {
        conn.execute("CREATE TABLE IF NOT EXISTS albums_gone (key TEXT PRIMARY KEY, at INTEGER NOT NULL)", [])
    });
}

pub(crate) fn gone(store: &Store, key: &str) {
    table(store);
    let _ = store
        .with(|conn| conn.execute("INSERT OR REPLACE INTO albums_gone (key, at) VALUES (?1, ?2)", params![key, now()]));
}

pub(crate) fn back(store: &Store, key: &str) {
    table(store);
    let _ = store.with(|conn| conn.execute("DELETE FROM albums_gone WHERE key = ?1", [key]));
}

fn all_gone(store: &Store) -> Vec<String> {
    table(store);
    store
        .with(|conn| {
            let mut statement = conn.prepare("SELECT key FROM albums_gone ORDER BY at")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()
        })
        .unwrap_or_default()
}

fn sees(me: &Account, photo: i64) -> bool {
    me.sight.level(photo) >= Level::View || me.sight.blurred.contains(&photo)
}

async fn doc(server: &Arc<Server>, me: &Account, key: &str) -> Result<AlbumDoc, Fail> {
    let (me, key) = (me.clone(), key.to_string());
    server.home.ask(move |catalog| doc_in(catalog, &me, &key)).await?.map_err(|why| Fail(StatusCode::NOT_FOUND, why))
}

fn doc_in(catalog: &numa_io::catalog::Catalog, me: &Account, key: &str) -> Result<AlbumDoc, String> {
    let name = catalog
        .albums()?
        .into_iter()
        .find(|(have, _)| *have == key)
        .map(|(_, name)| name)
        .ok_or("There is no such album.")?;
    let (text, days) = (catalog.album_text_kept(key)?.unwrap_or_default(), catalog.album_days(key)?);
    let members: Vec<i64> = catalog
        .photos_everywhere(&Filter { album: Some(key.to_string()), ..Filter::default() })?
        .iter()
        .map(|photo| photo.id)
        .collect();
    let (kind, chapters, chapter_of, placed) =
        (catalog.album_kind(key)?, catalog.chapters(key)?, catalog.chapter_of(key)?, catalog.placed_of(key)?);
    let covers = catalog.day_covers(key)?;
    let mut chapters: Vec<ChapterDoc> = chapters
        .iter()
        .map(|chapter| ChapterDoc {
            key: chapter.key.clone(),
            name: chapter.name.clone(),
            words: chapter.words.clone(),
            place: chapter
                .place
                .as_ref()
                .map(|place| PlaceDoc { name: place.name.clone(), position: [place.latitude, place.longitude] }),
            days: chapter.days.map(|(first, last)| [first, last]),
            times: Some(chapter.times.map_or_else(Vec::new, |(starts, ends)| vec![starts, ends])),
            photos: BTreeSet::new(),
        })
        .collect();

    let loose = some(
        members
            .into_iter()
            .filter(|photo| !chapter_of.contains_key(photo) && sees(me, *photo))
            .map(|photo| photo.to_string())
            .collect(),
    );
    for (photo, chapter) in chapter_of {
        if sees(me, photo) {
            if let Some(chapter) = chapters.iter_mut().find(|one| one.key == chapter) {
                chapter.photos.insert(photo.to_string());
            }
        }
    }
    let text = Some(TextDoc { text: text.0, changed: text.1 });

    let placed = Some(
        placed.into_iter().filter(|(photo, _)| sees(me, *photo)).map(|(photo, day)| (photo.to_string(), day)).collect(),
    );

    let order = Some(
        catalog
            .order_of(key)?
            .into_iter()
            .filter(|(photo, _)| sees(me, *photo))
            .map(|(photo, at)| (photo.to_string(), at))
            .collect(),
    );
    Ok(AlbumDoc {
        id: key.to_string(),
        name,
        kind: kind.name().to_string(),
        chapters,
        text,
        reports: Some(days.iter().map(day_doc).collect()),
        loose,
        placed,
        order,
        covers: Some(
            covers
                .into_iter()
                .filter(|(_, photo)| sees(me, *photo))
                .map(|(day, photo)| (day.to_string(), photo.to_string()))
                .collect(),
        ),
    })
}

async fn list(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, Fail> {

    if let Some(token) = crate::auth::presented(&headers) {
        server.store.note_arrival(&crate::auth::digest(&token));
    }
    let rows = crate::timeline::albums(State(server.clone()), Signed(me.clone())).await?.0;
    let mut albums = Vec::new();
    for row in rows {
        let Some(key) = row["key"].as_str() else { continue };

        let doc = match doc(&server, &me, key).await {
            Err(Fail(StatusCode::NOT_FOUND, _)) => continue,
            doc => doc?,
        };
        albums.push(json!({ "id": key, "name": doc.name, "kind": doc.kind, "may_change": row["may_change"], "digest": digest(&doc) }));
    }
    let clocks = cameras(&server, &me, Level::View).await?;
    let clocks: BTreeMap<String, i64> = clocks.into_iter().map(|(camera, (seconds, _))| (camera, seconds)).collect();
    Ok(Json(json!({ "albums": albums, "gone": all_gone(&server.store), "clocks": clocks })))
}

async fn cameras(server: &Arc<Server>, me: &Account, level: Level) -> Result<BTreeMap<String, (i64, Vec<i64>)>, Fail> {
    let all = server
        .home
        .ask(|catalog| -> Result<_, String> {
            let clocks = catalog.camera_clocks()?;
            let mut with = BTreeMap::new();
            for (camera, seconds) in clocks {
                let ids = catalog.camera_photos(&camera)?;
                with.insert(camera, (seconds, ids));
            }
            Ok(with)
        })
        .await?
        .map_err(Fail::internal)?;
    Ok(all.into_iter().filter(|(_, (_, ids))| ids.iter().any(|id| me.sight.level(*id) >= level)).collect())
}

async fn clocks(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(moves): Json<BTreeMap<String, Option<i64>>>,
) -> Result<StatusCode, Fail> {
    let mut allowed = BTreeMap::new();
    let mut touched = Vec::new();
    for (camera, seconds) in moves {
        let lookup = camera.clone();
        let ids = server.home.ask(move |catalog| catalog.camera_photos(&lookup)).await?.map_err(Fail::internal)?;
        if ids.iter().any(|id| me.sight.level(*id) >= Level::Edit) {
            allowed.insert(camera, seconds);
            touched.extend(ids);
        }
    }
    server.home.ask(move |catalog| catalog.take_clocks(&allowed)).await?.map_err(Fail::bad)?;
    server.home.forget_albums();
    for id in touched {
        server.store.touch(id);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn hidden(server: &Arc<Server>, me: &Account, key: &str, ids: &[i64]) -> Result<Vec<String>, Fail> {
    let people = server.store.album_people(key);
    if people.is_empty() {
        return Ok(Vec::new());
    }
    let shared = crate::shared::Shared { key: key.to_string(), owner: server.store.album_owner(key), people };
    let (_, reach) = crate::grants::shared_reach(server, &shared, &server.home.all_libraries()).await?;
    let (shown, linked) = (server.store.album_shown(key), server.store.album_linked(key));
    Ok(ids
        .iter()
        .copied()
        .filter(|id| {
            me.sight.level(*id) >= Level::Edit && linked.contains(id) && !reach.contains(id) && !shown.contains(id)
        })
        .map(|id| id.to_string())
        .collect())
}

#[derive(serde::Deserialize)]
struct Shown {
    ids: Vec<String>,
}

async fn show(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(said): Json<Shown>,
) -> Result<Json<Value>, Fail> {
    let asked = key.clone();
    let members: Vec<i64> = server
        .home
        .ask(move |catalog| catalog.photos_everywhere(&Filter { album: Some(asked), ..Filter::default() }))
        .await?
        .map_err(|_| Fail(StatusCode::NOT_FOUND, "There is no such album.".into()))?
        .iter()
        .map(|photo| photo.id)
        .collect();
    let ids: Vec<i64> = said
        .ids
        .iter()
        .filter_map(|id| id.parse().ok())
        .filter(|id| members.contains(id) && me.sight.level(*id) >= Level::Edit)
        .collect();
    server.store.show_in_album(&key, &server.home.with_twins(&ids)).map_err(Fail::internal)?;
    Ok(Json(json!({ "shown": ids.len() })))
}

async fn one(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
) -> Result<Json<Value>, Fail> {

    if let Err(Fail(StatusCode::NOT_FOUND, why)) = seen(&server, &me, &key).await {
        return Err(Fail(StatusCode::NOT_FOUND, why));
    }
    let doc = doc(&server, &me, &key).await?;
    let mut said = serde_json::to_value(&doc).map_err(Fail::internal)?;
    said["digest"] = json!(digest(&doc));

    let asked = key.clone();
    let photos = server
        .home
        .ask(move |catalog| catalog.photos_everywhere(&Filter { album: Some(asked), ..Filter::default() }))
        .await?
        .map_err(Fail::internal)?;

    let taken: serde_json::Map<String, Value> = photos
        .iter()
        .filter(|photo| sees(&me, photo.id))
        .map(|photo| {
            let taken = photo.taken.unwrap_or(photo.mtime);
            (photo.id.to_string(), json!(taken))
        })
        .collect();
    said["taken"] = Value::Object(taken);

    let whose: serde_json::Map<String, Value> = photos
        .iter()
        .filter(|photo| sees(&me, photo.id))
        .filter_map(|photo| Some((photo.id.to_string(), json!(server.home.whose(photo.id)?))))
        .collect();
    said["whose"] = Value::Object(whose);
    said["hidden"] = json!(hidden(&server, &me, &key, &photos.iter().map(|photo| photo.id).collect::<Vec<_>>()).await?);
    Ok(Json(said))
}

fn kept(album: &str, doc: &ChapterDoc) -> AlbumChapter {
    AlbumChapter {
        key: doc.key.clone(),
        album: album.to_string(),
        name: doc.name.clone(),
        words: doc.words.clone(),
        place: doc.place.as_ref().map(|place| ChapterPlace {
            name: place.name.clone(),
            latitude: place.position[0],
            longitude: place.position[1],
        }),
        days: doc.days.map(|[first, last]| (first, last)),
        times: numa_io::home::album_sync::times_kept(doc),
    }
}

fn conflict(why: &str) -> Fail {
    Fail(StatusCode::CONFLICT, why.into())
}

fn per_photo(me: &Account, sent: Option<&BTreeMap<String, Option<i64>>>) -> Vec<(i64, Option<i64>)> {
    sent.into_iter()
        .flatten()
        .filter_map(|(id, value)| {
            Some((id.parse::<i64>().ok().filter(|id| me.sight.level(*id) >= Level::View)?, *value))
        })
        .collect()
}

async fn put(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Path(key): Path<String>,
    Json(sent): Json<Sent>,
) -> Result<Json<Value>, Fail> {

    let (album, keys) =
        (key.clone(), sent.chapters.iter().map(|chapter| chapter.chapter.key.clone()).collect::<Vec<_>>());
    let theirs = server
        .home
        .ask(move |catalog| {
            keys.iter().any(|key| catalog.chapter(key).ok().flatten().is_some_and(|have| have.album != album))
        })
        .await?;
    if theirs {
        return Err(conflict("A chapter of another album."));
    }
    let (exists, partner) = opened(&server, &me, &key, &sent.name).await?;

    let owns = crate::shared::may_share(&server.store, &me, &key) || server.store.album_owner(&key).is_none();
    let may = |ids: &[String], need: Level| -> Vec<i64> {
        ids.iter().filter_map(|id| id.parse::<i64>().ok()).filter(|id| me.sight.level(*id) >= need).collect()
    };
    let out_need = if owns { Level::View } else { Level::Edit };
    let moves: Vec<(String, Vec<i64>, Vec<i64>)> = sent
        .chapters
        .iter()
        .map(|chapter| (chapter.chapter.key.clone(), may(&chapter.into, Level::View), may(&chapter.out, out_need)))
        .collect();
    let chapters: Vec<AlbumChapter> = sent.chapters.iter().map(|chapter| kept(&key, &chapter.chapter)).collect();
    let loose = sent.loose.as_ref().map(|loose| (may(&loose.into, Level::View), may(&loose.out, out_need)));
    let (placed, order) = (per_photo(&me, sent.placed.as_ref()), per_photo(&me, sent.order.as_ref()));

    let covers: Vec<(i64, Option<i64>)> = sent
        .covers
        .iter()
        .flatten()
        .filter_map(|(day, id)| match id {
            Some(id) => Some((*day, Some(*may(std::slice::from_ref(id), Level::View).first()?))),
            None => Some((*day, None)),
        })
        .collect();
    let (album, name, kind) =
        (key.clone(), sent.name.trim().to_string(), AlbumKind::named(&sent.kind).unwrap_or(AlbumKind::Album));

    let (text, days) = (sent.text, sent.reports.map(|days| days.iter().map(day_kept).collect::<Vec<_>>()));
    let (base, reader) = (exists.then_some(sent.base), me.clone());
    let touched = server
        .home
        .ask(move |catalog| -> Result<Vec<i64>, String> {

            if let Some(base) = base {
                if base.as_deref() != Some(digest(&doc_in(catalog, &reader, &album)?).as_str()) {
                    return Err("The album changed at Numa Home in between.".into());
                }
            }
            if partner {
                return partner_put(catalog, &album, days.as_deref(), &moves, loose.as_ref());
            }
            let now = catalog
                .albums()?
                .into_iter()
                .find(|(have, _)| *have == album)
                .map(|(_, name)| name)
                .unwrap_or_default();
            if now != name {
                catalog.rename_album(&album, &name).map_err(String::from)?;
            }
            catalog.put_album_kind(&album, kind)?;
            for have in catalog.chapters(&album)? {
                if !chapters.iter().any(|chapter| chapter.key == have.key) {
                    catalog.remove_chapter(&have.key)?;
                }
            }
            for chapter in &chapters {
                catalog.put_chapter(&album, chapter)?;
            }
            catalog.order_chapters(&album, &chapters.iter().map(|chapter| chapter.key.clone()).collect::<Vec<_>>())?;
            if let Some(text) = &text {
                catalog.put_album_text(&album, &text.text, text.changed)?;
            }
            if let Some(days) = &days {
                catalog.put_album_days(&album, days)?;
            }
            let mut touched = Vec::new();
            for (chapter, _, out) in &moves {
                catalog.take_from_chapter(chapter, out)?;
                touched.extend(out);
            }
            for (chapter, into, _) in &moves {
                if !into.is_empty() {
                    catalog.put_in_chapter(&album, Some(chapter), into)?;
                    touched.extend(into);
                }
            }

            if let Some((into, out)) = &loose {
                catalog.set_in_album(&album, into, true)?;
                let chaptered = catalog.chapter_of(&album)?;
                let out: Vec<i64> = out.iter().copied().filter(|id| !chaptered.contains_key(id)).collect();
                catalog.set_in_album(&album, &out, false)?;
                touched.extend(into.iter().chain(&out));
            }

            if !placed.is_empty() {
                catalog.put_back_placed(&album, &placed)?;
                touched.extend(placed.iter().map(|(id, _)| *id));
            }
            if !order.is_empty() {
                catalog.put_back_order(&album, &order)?;
            }
            for (day, photo) in &covers {
                catalog.set_day_cover(&album, *day, *photo)?;
            }
            Ok(touched)
        })
        .await?
        .map_err(|why| conflict(&why))?;
    server.home.forget_albums();

    let linked: Vec<i64> = touched.iter().copied().filter(|id| me.sight.level(*id) < Level::Edit).collect();
    server.store.link_in_album(&key, &server.home.with_twins(&linked)).map_err(Fail::internal)?;

    server.store.offer_to_album(&key, &server.home.with_twins(&touched));

    for id in touched {
        server.store.touch(id);
    }
    Ok(Json(json!({ "digest": digest(&doc(&server, &me, &key).await?) })))
}

async fn opened(server: &Arc<Server>, me: &Account, key: &str, name: &str) -> Result<(bool, bool), Fail> {
    let asked = key.to_string();
    let exists = server
        .home
        .ask(move |catalog| catalog.albums().unwrap_or_default().iter().any(|(have, _)| *have == asked))
        .await?;

    let mut partner = false;
    if exists {
        match seen(server, me, key).await {
            Err(Fail(StatusCode::FORBIDDEN, _)) if crate::shared::is_person(&server.store, me, key, true) => {
                partner = true
            }
            said => said?,
        }
    } else {
        let (at, name) = (key.to_string(), name.to_string());
        if !server.home.ask(move |catalog| catalog.create_album_keyed(&at, &name)).await?.map_err(Fail::bad)? {
            return Err(conflict("Another album at Numa Home has this name."));
        }
        let _ = server.store.claim_album(key, &me.name);
        back(&server.store, key);
    }
    Ok((exists, partner))
}

fn partner_put(
    catalog: &numa_io::catalog::Catalog,
    album: &str,
    days: Option<&[numa_io::catalog::AlbumDay]>,
    moves: &[(String, Vec<i64>, Vec<i64>)],
    loose: Option<&(Vec<i64>, Vec<i64>)>,
) -> Result<Vec<i64>, String> {
    let chapters: Vec<String> = catalog.chapters(album)?.into_iter().map(|chapter| chapter.key).collect();
    if let Some(days) = days {

        let mut kept: Vec<_> = catalog
            .album_days(album)?
            .into_iter()
            .filter(|have| have.chapter.as_ref().is_some_and(|chapter| !chapters.contains(chapter)))
            .collect();
        kept.extend(
            days.iter().filter(|day| day.chapter.as_ref().is_none_or(|chapter| chapters.contains(chapter))).cloned(),
        );
        catalog.put_album_days(album, &kept)?;
    }
    let mut touched = Vec::new();
    for (chapter, into, out) in moves.iter().filter(|(chapter, ..)| chapters.contains(chapter)) {
        catalog.take_from_chapter(chapter, out)?;
        if !into.is_empty() {
            catalog.put_in_chapter(album, Some(chapter), into)?;
        }
        touched.extend(into.iter().chain(out));
    }
    if let Some((into, _)) = loose {
        catalog.set_in_album(album, into, true)?;
        touched.extend(into);
    }
    Ok(touched)
}

pub fn routes() -> Router<Arc<Server>> {

    Router::new()
        .route("/api/v1/sync/albums", get(list))
        .route("/api/v1/sync/clocks", axum::routing::put(clocks))
        .route("/api/v1/sync/albums/{key}", get(one).put(put).layer(axum::extract::DefaultBodyLimit::max(64 << 20)))
        .route("/api/v1/sync/albums/{key}/shown", axum::routing::put(show))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::share::tests::http::{account, ask, fixture, raw};
    use numa_io::catalog::{AtHome, Catalog, Flag};
    use numa_io::home::album_sync::{hash_files, Done, Round};
    use numa_io::home::sync::LINK;

    pub(crate) fn json_of(method: &str, path: &str, who: &str, body: Value) -> (u16, Value) {
        let body = if body.is_null() { String::new() } else { body.to_string() };
        let answer = ask(method, path, Some(who), &body, "");
        let said = if answer.body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&answer.body).unwrap_or(Value::Null)
        };
        (answer.status, said)
    }

    pub(crate) fn device(tag: &str) -> (Catalog, [i64; 2]) {
        let dir = std::env::temp_dir().join(format!("numa-album-sync-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let library = catalog.add_library(&dir.join("lib")).unwrap();
        let ids = fixture().ids;
        let rows: Vec<AtHome> = (0..2)
            .map(|n| AtHome {
                path: format!("p{n}.jpg"),
                id: ids[n].to_string(),
                size: 1,
                mtime: 1_775_304_000 + n as i64,
                taken: None,
                rating: 0,
                flag: Flag::None,
                caption: String::new(),
                label: Default::default(),
                info: Default::default(),
                time: None,
            })
            .collect();
        catalog.add_at_home(library.id, &rows).unwrap();
        let photos: serde_json::Map<String, Value> = (0..2)
            .map(|n| {
                (
                    format!("p{n}.jpg"),
                    json!({ "id": ids[n].to_string(), "edits": "", "rating": 0, "flag": "none", "updated": 0 }),
                )
            })
            .collect();
        let link = json!({ "address": "home", "library": "1", "name": "lib", "since": 0, "photos": photos });
        catalog.set_library_setting(library.id, LINK, Some(&link.to_string())).unwrap();
        let here = catalog.photos(library.id, &Filter::default()).unwrap();
        let id = |name: &str| here.iter().find(|photo| photo.path.ends_with(name)).unwrap().id;
        (catalog, [id("p0.jpg"), id("p1.jpg")])
    }

    pub(crate) fn round(catalog: &Catalog, who: &str) -> Done {
        let said = |calls: Vec<numa_io::home::album_sync::Call>| -> Vec<(u16, String)> {
            calls
                .iter()
                .map(|call| {
                    let answer = ask(
                        call.method,
                        &format!("/api/v1/{}", call.path),
                        Some(who),
                        call.body.as_deref().unwrap_or(""),
                        "",
                    );
                    (answer.status, String::from_utf8_lossy(&answer.body).to_string())
                })
                .collect()
        };
        let (mut round, first) = Round::begin(catalog).unwrap();
        let listed = said(vec![first]);
        let docs = round.listed(catalog, listed[0].0, &listed[0].1).unwrap();
        let ups = round.fetched(catalog, &said(docs)).unwrap();
        round.answered(catalog, &said(ups)).unwrap()
    }

    pub(crate) fn sent(catalog: &Catalog, who: &str) -> bool {
        (0..4).any(|_| round(catalog, who).went >= 1)
    }

    pub(crate) fn key_of(catalog: &Catalog, name: &str) -> Option<String> {
        catalog.albums().unwrap().into_iter().find(|(_, have)| have == name).map(|(key, _)| key)
    }

    pub(crate) fn home_doc(who: &str, key: &str) -> Value {
        json_of("GET", &format!("/api/v1/sync/albums/{key}"), who, Value::Null).1
    }

    #[test]
    fn an_album_is_one_thing_on_two_devices_and_at_home() {
        let fixture = fixture();
        let sam = &fixture.sam;

        let (_, made) = json_of(
            "POST",
            "/api/v1/photos/album",
            sam,
            json!({ "ids": &fixture.ids[..2], "inside": true, "name": "Sync Lisbon" }),
        );
        let home = made["album"].as_str().unwrap().to_string();
        assert_eq!(json_of("PUT", &format!("/api/v1/albums/{home}/kind"), sam, json!({ "kind": "trip" })).0, 200);
        let (_, chapter) =
            json_of("POST", &format!("/api/v1/albums/{home}/chapters"), sam, json!({ "name": "Alfama" }));
        let alfama = chapter["key"].as_str().unwrap().to_string();
        assert_eq!(
            json_of(
                "POST",
                &format!("/api/v1/chapters/{alfama}/photos"),
                sam,
                json!({ "ids": &fixture.ids[..1], "inside": true })
            )
            .0,
            200
        );

        let (a, a_ids) = device("a");
        let mine = a.create_album("sync lisbon").unwrap();
        a.set_in_album(&mine, &a_ids, true).unwrap();

        let done = round(&a, sam);
        assert!(done.came >= 1 && !done.before, "{done:?}");
        assert_eq!(a.albums().unwrap().iter().filter(|(_, name)| name.eq_ignore_ascii_case("sync lisbon")).count(), 1);
        assert_eq!(key_of(&a, "Sync Lisbon"), Some(mine.clone()), "its name is Home's, its key its own");
        assert_eq!(a.album_kind(&mine).unwrap(), AlbumKind::Trip);
        assert_eq!(a.chapter_of(&mine).unwrap().get(&a_ids[0]), Some(&alfama));
        assert_eq!(round(&a, sam).went, 0, "a second round sends nothing");

        a.set_chapter_words(&alfama, "The tram, then the stairs.").unwrap();
        let belem = a.add_chapter(&mine, "Belem", None, None).unwrap().key;
        a.add_to_chapter(&belem, &a_ids[1..]).unwrap();
        assert!(sent(&a, sam));
        let doc = home_doc(sam, &home);
        assert_eq!(doc["chapters"][0]["words"], "The tram, then the stairs.");
        assert_eq!(
            (doc["chapters"][1]["key"].as_str(), doc["chapters"][1]["photos"].clone()),
            (Some(belem.as_str()), json!([fixture.ids[1].to_string()]))
        );

        let (b, b_ids) = device("b");
        assert!(round(&b, sam).came >= 1);
        assert_eq!(key_of(&b, "Sync Lisbon"), Some(home.clone()));
        assert_eq!(
            b.chapters(&home).unwrap().iter().map(|chapter| chapter.name.clone()).collect::<Vec<_>>(),
            ["Alfama", "Belem"]
        );
        assert_eq!(b.chapter_of(&home).unwrap().get(&b_ids[1]), Some(&belem));
        assert_eq!(
            b.photos_everywhere(&Filter { album: Some(home.clone()), ..Filter::default() }).unwrap().len(),
            2,
            "being in a chapter is being in the album"
        );

        b.rename_album(&home, "Sync Lisboa").unwrap();
        b.set_chapter_words(&belem, "Pasteis.").unwrap();
        a.set_chapter_words(&belem, "The tower at dusk.").unwrap();
        assert!(sent(&b, sam));
        assert_eq!(home_doc(sam, &home)["name"], "Sync Lisboa");
        assert!(sent(&a, sam));
        assert_eq!(key_of(&a, "Sync Lisboa"), Some(mine.clone()));
        assert_eq!(a.chapter(&belem).unwrap().unwrap().words, "Pasteis.\n\nThe tower at dusk.");
        assert_eq!(home_doc(sam, &home)["chapters"][1]["words"], "Pasteis.\n\nThe tower at dusk.");

        let looker = account("Album Sync Looker", Level::View);
        let (c, _) = device("c");
        assert!(round(&c, &looker).came >= 1);
        c.set_chapter_words(&alfama, "Not mine to say.").unwrap();
        assert_eq!(round(&c, &looker).went, 0);
        assert_eq!(home_doc(sam, &home)["chapters"][0]["words"], "The tram, then the stairs.");
        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/sync/albums/{home}"),
                &looker,
                json!({ "base": null, "name": "Theirs", "kind": "album", "chapters": [] })
            )
            .0,
            403
        );

        assert_eq!(
            json_of(
                "PUT",
                &format!("/api/v1/sync/albums/{home}"),
                sam,
                json!({ "base": "stale", "name": "Other", "kind": "album", "chapters": [] })
            )
            .0,
            409
        );
        assert_eq!(home_doc(sam, &home)["name"], "Sync Lisboa");

        round(&b, sam);
        a.set_chapter_words(&alfama, "Changed after.").unwrap();
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{home}"), sam, Value::Null).0, 200);
        assert!(round(&b, sam).came >= 1);
        assert_eq!(key_of(&b, "Sync Lisboa"), None);
        round(&a, sam);
        assert_eq!(key_of(&a, "Sync Lisboa"), Some(mine.clone()), "what was changed here is not thrown away");

        assert_eq!(home_doc(sam, &mine)["chapters"][0]["words"], "Changed after.");

        a.delete_album(&mine).unwrap();
        assert!(sent(&a, sam));
        assert_eq!(json_of("GET", &format!("/api/v1/sync/albums/{mine}"), sam, Value::Null).0, 404);
    }

    #[test]
    fn an_albums_text_and_its_reports_travel_and_a_device_from_before_takes_none_away() {
        let sam = &fixture().sam;
        let (a, a_ids) = device("texts-a");
        let album = a.create_album("Sync Texts Porto").unwrap();
        a.set_in_album(&album, &a_ids, true).unwrap();
        let ribeira = a.add_chapter(&album, "Ribeira", None, None).unwrap().key;
        a.set_album_text(&album, "Four days by the **river**.").unwrap();
        a.set_day_report(&album, Some(&ribeira), 20_760, "Boats at six.").unwrap();
        a.add_day(&album, None, 20_765).unwrap();
        assert!(sent(&a, sam));
        let doc = home_doc(sam, &album);
        assert_eq!(doc["text"]["text"], "Four days by the **river**.");
        let reports = doc["reports"].as_array().unwrap();
        assert_eq!(
            reports
                .iter()
                .map(|day| (
                    day["chapter"].as_str().unwrap(),
                    day["day"].as_i64().unwrap(),
                    day["text"].as_str().unwrap()
                ))
                .collect::<Vec<_>>(),
            [("", 20_765, ""), (ribeira.as_str(), 20_760, "Boats at six.")]
        );

        let (b, _) = device("texts-b");
        assert!(round(&b, sam).came >= 1);
        assert_eq!(b.album_text(&album).unwrap(), "Four days by the **river**.");
        assert_eq!(b.album_days(&album).unwrap(), a.album_days(&album).unwrap());

        let chapters: Vec<Value> = doc["chapters"].as_array().unwrap().iter().map(|chapter| json!({ "key": chapter["key"], "name": chapter["name"], "words": "Old words.", "place": null, "days": null, "in": [], "out": [] })).collect();
        let (status, _) = json_of(
            "PUT",
            &format!("/api/v1/sync/albums/{album}"),
            sam,
            json!({ "base": doc["digest"], "name": "Sync Texts Porto", "kind": "album", "chapters": chapters }),
        );
        assert_eq!(status, 200);
        let after = home_doc(sam, &album);
        assert_eq!(
            (after["text"].clone(), after["reports"].clone(), after["chapters"][0]["words"].as_str()),
            (doc["text"].clone(), doc["reports"].clone(), Some("Old words."))
        );

        round(&a, sam);
        round(&b, sam);
        a.set_day_report(&album, Some(&ribeira), 20_760, "Boats at six, then fog.").unwrap();
        b.set_day_report(&album, Some(&ribeira), 20_760, "Port at the lodge.").unwrap();
        assert!(sent(&a, sam));
        assert!(sent(&b, sam));
        let both = b.album_days(&album).unwrap().into_iter().find(|day| day.day == 20_760).unwrap().text;
        assert!(both.contains("Boats at six, then fog.") && both.contains("Port at the lodge."), "{both:?}");
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{album}"), sam, Value::Null).0, 200);
    }

    #[test]
    fn an_albums_photographs_only_at_home_are_listed_and_stay_through_an_unchanged_round() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (_, made) = json_of(
            "POST",
            "/api/v1/photos/album",
            sam,
            json!({ "ids": &fixture.ids, "inside": true, "name": "Sync Only At Home" }),
        );
        let home = made["album"].as_str().unwrap().to_string();
        let (device, _) = device("at-home");
        round(&device, sam);
        let away = vec![fixture.ids[2].to_string()];
        assert_eq!(numa_io::home::album_sync::at_home(&device, &home), away, "the third is not on this device");
        round(&device, sam);
        assert_eq!(numa_io::home::album_sync::at_home(&device, &home), away, "kept through an unchanged round");
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{home}"), sam, Value::Null).0, 200);
        round(&device, sam);
        assert!(numa_io::home::album_sync::at_home(&device, &home).is_empty());
    }

    #[test]
    fn a_home_from_before_ends_the_round_with_nothing_done_and_nothing_failed() {
        let (catalog, ids) = device("before");
        let album = catalog.create_album("Sync Before").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        for status in [404, 405] {
            let (mut round, first) = Round::begin(&catalog).unwrap();
            assert_eq!((first.method, first.path.as_str()), ("GET", "sync/albums"));
            assert!(round
                .listed(&catalog, status, "{\"error\":\"There is no such address in the API.\"}")
                .unwrap()
                .is_empty());
            assert!(
                round.fetched(&catalog, &[]).unwrap().is_empty(),
                "nothing is sent to a Home that does not know albums"
            );
            assert!(round.answered(&catalog, &[]).unwrap().before);
        }
        assert!(catalog.albums_at_home().unwrap().is_empty());
    }

    #[test]
    fn an_album_made_on_a_device_goes_up_only_where_home_has_a_photograph_of_it_or_it_is_empty() {
        let sam = &fixture().sam;
        let (catalog, ids) = device("up");
        let planned = catalog.create_album("Sync Planned Trip").unwrap();
        catalog.set_album_kind(&planned, AlbumKind::Trip).unwrap();
        catalog
            .add_chapter(
                &planned,
                "Porto",
                Some(ChapterPlace { name: "Porto".into(), latitude: 41.15, longitude: -8.61 }),
                None,
            )
            .unwrap();
        let filled = catalog.create_album("Sync Filled").unwrap();
        catalog.set_in_album(&filled, &ids[..1], true).unwrap();
        assert_eq!(round(&catalog, sam).went, 2);
        assert_eq!(round(&catalog, sam).went, 0);
        let doc = home_doc(sam, &planned);
        assert_eq!((doc["kind"].as_str(), doc["chapters"][0]["place"]["name"].as_str()), (Some("trip"), Some("Porto")));
        assert_eq!(home_doc(sam, &filled)["name"], "Sync Filled");
        for key in [planned, filled] {
            assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}"), sam, Value::Null).0, 200);
        }
    }

    fn round_reaching(catalog: &Catalog, who: &str, lookup: bool) -> Done {
        round_sending(catalog, who, lookup, true)
    }

    fn round_sending(catalog: &Catalog, who: &str, lookup: bool, originals: bool) -> Done {
        let said = |calls: Vec<numa_io::home::album_sync::Call>| -> Vec<(u16, String)> {
            calls
                .iter()
                .map(|call| {
                    let answer = match &call.file {
                        Some(file) => raw(
                            call.method,
                            &format!("/api/v1/{}", call.path),
                            Some(who),
                            &std::fs::read(file).unwrap(),
                        ),
                        None if !lookup && call.path == "photos/lookup" => {
                            ask(call.method, "/api/v1/photos/lookup-gone", Some(who), "", "")
                        }
                        None => ask(
                            call.method,
                            &format!("/api/v1/{}", call.path),
                            Some(who),
                            call.body.as_deref().unwrap_or(""),
                            "",
                        ),
                    };
                    (answer.status, String::from_utf8_lossy(&answer.body).to_string())
                })
                .collect()
        };
        let (mut round, first) = Round::begin(catalog).unwrap();
        let listed = said(vec![first]);
        let docs = round.listed(catalog, listed[0].0, &listed[0].1).unwrap();
        let fetched = said(docs);
        let paths = round.to_hash(catalog).unwrap();
        let asked = round.lookup(catalog, &hash_files(&paths)).unwrap();
        round.originals(originals);
        let sends = round.looked_up(&said(asked)).unwrap();
        numa_io::home::album_sync::make_stand_ins(&round.stand_ins());
        round.sent(&said(sends));
        let ups = round.fetched(catalog, &fetched).unwrap();
        round.answered(catalog, &said(ups)).unwrap()
    }

    fn unsynced(tag: &str) -> (Catalog, String, [i64; 2]) {
        let fixture = fixture();
        let dir = std::env::temp_dir().join(format!("numa-album-reach-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        let there = fixture.server.home.any_photo(fixture.ids[0]).unwrap().path;
        std::fs::copy(&there, dir.join("lib/there.jpg")).unwrap();
        let shade = tag.bytes().fold(std::process::id() as u8, |sum, byte| sum.wrapping_add(byte));
        image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([shade, x as u8, y as u8]))
            .save(dir.join(format!("lib/new-{tag}.jpg")))
            .unwrap();
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let library = catalog.add_library(&dir.join("lib")).unwrap();
        catalog.sync_library(&library).unwrap();
        let here = catalog.photos(library.id, &Default::default()).unwrap();
        let id = |name: &str| here.iter().find(|photo| photo.path.ends_with(name)).unwrap().id;
        let album = catalog.create_album(&format!("Reach Porto {tag}")).unwrap();
        (catalog, album, [id("there.jpg"), id(&format!("new-{tag}.jpg"))])
    }

    fn same_bytes(id: &str, file: &std::path::Path) -> bool {
        let at_home = fixture().server.home.any_photo(id.parse().unwrap()).unwrap().path;
        std::fs::read(at_home).unwrap() == std::fs::read(file).unwrap()
    }

    #[test]
    fn a_chapter_of_another_album_is_not_changed_from_ones_own() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (_, made) = json_of(
            "POST",
            "/api/v1/photos/album",
            sam,
            json!({ "ids": &fixture.ids[..1], "inside": true, "name": "Not Theirs" }),
        );
        let album = made["album"].as_str().unwrap().to_string();
        let (_, chapter) = json_of("POST", &format!("/api/v1/albums/{album}/chapters"), sam, json!({ "name": "Kept" }));
        let key = chapter["key"].as_str().unwrap();
        let kim = account("KimChapters", Level::View);
        let sent =
            json!({ "name": "Kim's own", "kind": "trip", "chapters": [{ "key": key, "name": "Gone", "times": null }] });
        assert_eq!(json_of("PUT", "/api/v1/sync/albums/kimsownalbumkey", &kim, sent).0, 409);
        assert_eq!(home_doc(sam, &album)["chapters"][0]["name"], "Kept");
    }

    #[test]
    fn a_stand_in_goes_first_and_its_original_takes_its_place_under_the_same_id() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (catalog, album, [_, new]) = unsynced("stand-in");
        catalog.set_in_album(&album, &[new], true).unwrap();
        let file = catalog.photos_everywhere(&Default::default()).unwrap().into_iter().find(|photo| photo.id == new).unwrap().path;

        assert!((0..4).any(|_| round_sending(&catalog, sam, true, false).went >= 1));
        let loose: Vec<String> = serde_json::from_value(home_doc(sam, &album)["loose"].clone()).unwrap();
        assert_eq!(loose.len(), 1);
        let id: i64 = loose[0].parse().unwrap();
        let standing = fixture.server.home.any_photo(id).unwrap().path;
        assert!(!same_bytes(&loose[0], &file), "a stand-in, not the file");
        assert_eq!(standing.extension().and_then(|ext| ext.to_str()), Some("jpg"));

        round_sending(&catalog, sam, true, false);
        assert_eq!(serde_json::from_value::<Vec<String>>(home_doc(sam, &album)["loose"].clone()).unwrap(), loose);

        for _ in 0..3 {
            round_sending(&catalog, sam, true, true);
        }
        let after: Vec<String> = serde_json::from_value(home_doc(sam, &album)["loose"].clone()).unwrap();
        assert_eq!(after, loose, "the id stays");
        assert!(same_bytes(&after[0], &file), "the original now");
        assert!(!standing.exists() || standing == fixture.server.home.any_photo(id).unwrap().path);
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{album}"), sam, Value::Null).0, 200);
    }

    #[test]
    fn a_trip_of_an_unsynced_library_keeps_its_photographs_here_through_every_round() {
        for originals in [false, true] {
            let fixture = fixture();
            let sam = &fixture.sam;
            let tag = if originals { "keeps-originals" } else { "keeps-stand-ins" };
            let (catalog, album, _) = unsynced(tag);

            let library = catalog.libraries().unwrap().into_iter().next().unwrap();
            for at in 0..11u8 {
                image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([at.wrapping_mul(23), x as u8 ^ at, y as u8]))
                    .save(library.path.join(format!("more-{tag}-{at}.jpg")))
                    .unwrap();
            }
            catalog.sync_library(&library).unwrap();
            let ids: Vec<i64> = catalog
                .photos(library.id, &Default::default())
                .unwrap()
                .into_iter()
                .filter(|photo| !photo.path.ends_with("there.jpg"))
                .map(|photo| photo.id)
                .collect();
            assert_eq!(ids.len(), 12);
            catalog.put_album_kind(&album, numa_io::catalog::AlbumKind::Trip).unwrap();
            let day = 20_480;
            let sintra = catalog.add_chapter(&album, "Sintra", None, Some((day, day + 1))).unwrap().key;
            catalog.add_to_chapter(&sintra, &ids).unwrap();
            let here = |step: &str| {
                let mut kept: Vec<i64> = catalog
                    .photos_everywhere(&numa_io::catalog::Filter { album: Some(album.clone()), ..Default::default() })
                    .unwrap()
                    .into_iter()
                    .map(|photo| photo.id)
                    .collect();
                kept.sort();
                assert_eq!(kept, { let mut sent = ids.to_vec(); sent.sort(); sent }, "{step}, originals {originals}");
                let away = numa_io::home::album_sync::at_home(&catalog, &album);
                assert!(away.is_empty(), "{step}: held here, shown again as at Home only {away:?}, originals {originals}");
                let doc = home_doc(sam, &album);
                let at_home = doc["chapters"][0]["photos"].as_array().map_or(0, Vec::len) + doc["loose"].as_array().map_or(0, Vec::len);
                assert_eq!(at_home, ids.len(), "{step} at Home, originals {originals}: {doc}");
            };
            round_sending(&catalog, sam, true, originals);
            round_sending(&catalog, sam, true, originals);
            here("second round");
            let (mut trip, first) = Round::one(&catalog, &album).unwrap().expect("paired");
            let said = |call: &numa_io::home::album_sync::Call| {
                let answer =
                    ask(call.method, &format!("/api/v1/{}", call.path), Some(sam), call.body.as_deref().unwrap_or(""), "");
                (answer.status, String::from_utf8_lossy(&answer.body).to_string())
            };
            catalog.set_day_report(&album, Some(&sintra), day, "Fog over Pena.").unwrap();
            let ups = trip.fetched(&catalog, &[said(&first)]).unwrap();
            let answered: Vec<_> = ups.iter().map(said).collect();
            trip.answered(&catalog, &answered).unwrap();
            here("the trip's round");
            round_sending(&catalog, sam, true, originals);
            here("a round after it");
            round_sending(&catalog, sam, true, true);
            here("originals allowed");
            assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{album}"), sam, Value::Null).0, 200);
        }
    }

    #[test]
    fn an_album_reaches_home_whole_linking_what_is_there_and_sending_the_rest() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (catalog, album, [there, new]) = unsynced("whole");
        let ribeira = catalog.add_chapter(&album, "Ribeira", None, None).unwrap().key;
        catalog.add_to_chapter(&ribeira, &[there]).unwrap();
        catalog.set_in_album(&album, &[new], true).unwrap();
        let file = |id: i64| {
            catalog
                .photos_everywhere(&Default::default())
                .unwrap()
                .into_iter()
                .find(|photo| photo.id == id)
                .unwrap()
                .path
        };

        assert_eq!(round_reaching(&catalog, sam, false).went, 0);
        assert!(json_of("GET", &format!("/api/v1/sync/albums/{album}"), sam, Value::Null).0 == 404);

        assert!((0..4).any(|_| round_reaching(&catalog, sam, true).went >= 1));
        let doc = home_doc(sam, &album);
        let linked = doc["chapters"][0]["photos"][0].as_str().unwrap().to_string();
        assert_eq!(doc["chapters"][0]["key"], ribeira.as_str());
        assert!(same_bytes(&linked, &file(there)));
        let at_home = fixture.server.home.any_photo(linked.parse().unwrap()).unwrap().path;
        assert!(at_home.starts_with(&fixture.photos), "linked, not sent: {at_home:?}");
        let loose: Vec<String> = serde_json::from_value(doc["loose"].clone()).unwrap();
        assert_eq!(loose.len(), 1, "{doc}");
        assert!(same_bytes(&loose[0], &file(new)));
        let sent = fixture.server.home.any_photo(loose[0].parse().unwrap()).unwrap().path;
        assert!(sent.starts_with(fixture.server.home.sent_folder("Sam")), "{sent:?}");

        assert_eq!(round_reaching(&catalog, sam, true).went, 0);
        let copies = std::fs::read_dir(sent.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("new-whole"))
            .count();
        assert_eq!(copies, 1);

        let gone: i64 = loose[0].parse().unwrap();
        assert_eq!(json_of("POST", "/api/v1/photos/delete", sam, json!({ "ids": [gone] })).0, 200);
        assert!((0..4).any(|_| round_reaching(&catalog, sam, true).went >= 1));
        assert_eq!(catalog.albums_of(&[new]).unwrap()[&new], vec!["Reach Porto whole".to_string()]);
        let loose: Vec<String> = serde_json::from_value(home_doc(sam, &album)["loose"].clone()).unwrap();
        assert!(loose.len() == 1 && same_bytes(&loose[0], &file(new)), "{loose:?}");
        let sent = fixture.server.home.any_photo(loose[0].parse().unwrap()).unwrap().path;

        catalog.set_in_album(&album, &[new], false).unwrap();
        assert!((0..4).any(|_| round_reaching(&catalog, sam, true).went >= 1));
        assert!(home_doc(sam, &album)["loose"].is_null());
        assert!(sent.exists());
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{album}"), sam, Value::Null).0, 200);
    }

    #[test]
    fn a_lookup_answers_only_what_the_account_sees_and_whether_it_may_add_it() {
        let fixture = fixture();
        let path = fixture.server.home.any_photo(fixture.ids[0]).unwrap().path;
        let hash = hash_files(std::slice::from_ref(&path))[0].clone().unwrap();
        let body = json!({ "files": [{ "hash": hash, "size": std::fs::metadata(&path).unwrap().len() }, { "hash": "0".repeat(32), "size": 1 }] }).to_string();
        let found = |who: &str| -> (u16, Value) {
            let answer = ask("POST", "/api/v1/photos/lookup", Some(who), &body, "");
            (answer.status, serde_json::from_slice(&answer.body).unwrap_or(Value::Null))
        };
        let (status, said) = found(&fixture.sam);
        assert_eq!(status, 200, "{said}");
        assert_eq!(said.as_array().unwrap().len(), 1, "{said}");
        assert_eq!((said[0]["hash"].as_str(), said[0]["may_add"].as_bool()), (Some(hash.as_str()), Some(true)));
        let first = said[0]["id"].clone();
        assert!(same_bytes(&first.to_string(), &path));
        assert_eq!(found(&fixture.sam).1[0]["id"], first, "the same one every time");
        let (_, said) = found(&account("Lookup Viewer", Level::View));
        assert_eq!(said[0]["may_add"], false);
        assert_eq!(found(&account("Lookup Stranger", Level::None)).1, json!([]));
        assert_eq!(ask("POST", "/api/v1/photos/lookup", None, &body, "").status, 401);
        assert_eq!(
            ask(
                "POST",
                "/api/v1/photos/lookup",
                Some(&fixture.sam),
                &json!({ "files": [{ "hash": "../x", "size": 1 }] }).to_string(),
                ""
            )
            .status,
            400
        );
        let many = json!({ "files": vec![json!({ "hash": hash, "size": 1 }); numa_io::home::album_sync::LOOKUP + 1] })
            .to_string();
        assert_eq!(ask("POST", "/api/v1/photos/lookup", Some(&fixture.sam), &many, "").status, 400);
    }

    #[test]
    fn a_photograph_the_account_may_only_look_at_is_linked_and_blurred_until_its_owner_shows_it() {
        let fixture = fixture();
        let viewer = account("Reach Viewer", Level::View);
        let (catalog, album, [there, _]) = unsynced("viewer");
        let chapter = catalog.add_chapter(&album, "Douro", None, None).unwrap().key;
        catalog.add_to_chapter(&chapter, &[there]).unwrap();
        assert!((0..4).any(|_| round_reaching(&catalog, &viewer, true).went >= 1));
        let doc = home_doc(&viewer, &album);
        let photos: Vec<String> = serde_json::from_value(doc["chapters"][0]["photos"].clone()).unwrap();
        assert_eq!(photos.len(), 1, "{doc}");
        let linked: i64 = photos[0].parse().unwrap();
        let file = fixture.server.home.any_photo(linked).unwrap().path;
        assert!(file.starts_with(&fixture.photos), "linked, not sent: {file:?}");

        let (second, _, [again, _]) = unsynced("viewer-second");
        let other = second.create_album("Reach second viewer").unwrap();
        second.set_in_album(&other, &[again], true).unwrap();
        for _ in 0..2 {
            round_reaching(&second, &viewer, true);
        }
        let copies = std::fs::read_dir(fixture.server.home.sent_folder("Reach Viewer"))
            .map(|dir| dir.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("there")).count())
            .unwrap_or(0);
        assert_eq!(copies, 0, "no copy of a photograph Home has");

        let third = account("Reach Third", Level::None);
        fixture.server.store.set_album_people(&album, &[("Reach Third".to_string(), false)]).unwrap();
        let path = format!("/api/v1/photos/{linked}/thumb");
        let sharp = ask("GET", &path, Some(&fixture.sam), "", "").body;
        let blurred = ask("GET", &path, Some(&third), "", "");
        assert_eq!(blurred.status, 200);
        assert_ne!(blurred.body, sharp, "blurred, not the photograph");
        assert_eq!(home_doc(&third, &album)["chapters"][0]["photos"][0], linked.to_string());
        assert_eq!(ask("GET", &format!("/api/v1/photos/{linked}/original"), Some(&third), "", "").status, 404);

        let (_, said) = json_of("GET", &format!("/api/v1/sync/albums/{album}"), &fixture.sam, Value::Null);
        assert_eq!(said["hidden"], json!([linked.to_string()]), "{said}");
        let (status, _) = json_of(
            "PUT",
            &format!("/api/v1/sync/albums/{album}/shown"),
            &third,
            json!({ "ids": [linked.to_string()] }),
        );
        assert_eq!(status, 200);
        assert_ne!(ask("GET", &path, Some(&third), "", "").body, sharp, "only its owner shows it");

        let (_, page) = json_of("GET", &format!("/api/v1/albums/{album}/page"), &fixture.sam, json!(null));
        assert_eq!(page["hidden"], json!([linked.to_string()]));

        let (owners, _) = device("shows-it");
        round(&owners, &fixture.sam);
        assert_eq!(numa_io::home::album_sync::hidden(&owners, &album), 1);
        let call = numa_io::home::album_sync::show(&owners, &album).unwrap();
        let answer =
            ask(call.method, &format!("/api/v1/{}", call.path), Some(&fixture.sam), call.body.as_deref().unwrap(), "");
        assert_eq!(answer.status, 200);
        numa_io::home::album_sync::showed(&owners, &album, answer.status).unwrap();
        assert_eq!(numa_io::home::album_sync::hidden(&owners, &album), 0);
        assert_eq!(ask("GET", &path, Some(&third), "", "").body, sharp);
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{album}"), &viewer, Value::Null).0, 200);
        let _ = json_of("DELETE", &format!("/api/v1/albums/{other}"), &viewer, Value::Null);
    }

    fn home_of(catalog: &Catalog, id: i64) -> String {
        if id < 0 {
            return (-id).to_string();
        }
        let reached: std::collections::HashMap<String, i64> =
            catalog.setting("home.album_reach").and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
        numa_io::home::album_sync::held(catalog)
            .unwrap()
            .home
            .get(&id)
            .cloned()
            .unwrap_or_else(|| reached.iter().find(|(_, here)| **here == id).map(|(home, _)| home.clone()).unwrap())
    }

    fn days_by_home(catalog: &Catalog, album: &str) -> std::collections::BTreeSet<(String, i64, String)> {
        let page = catalog.album_page(album, &Default::default()).unwrap();
        let mut said = std::collections::BTreeSet::new();
        for (chapter, laid) in page.chapters.iter().zip(&page.layout.chapters) {
            for day in &laid.by_day {
                for id in &day.shown {
                    said.insert((chapter.name.clone(), day.day, home_of(catalog, *id)));
                }
            }
        }
        said
    }

    #[test]
    fn a_photograph_in_an_album_twice_here_stays_once_the_synced_copy() {
        let fixture = fixture();
        let (catalog, album, [there, _]) = unsynced("twice");

        let dir = catalog.libraries().unwrap()[0].path.parent().unwrap().join("synced");
        std::fs::create_dir_all(&dir).unwrap();
        let library = catalog.add_library(&dir).unwrap();
        let row = AtHome {
            path: "p0.jpg".into(),
            id: fixture.ids[0].to_string(),
            size: 1,
            mtime: 1_775_304_000,
            taken: None,
            rating: 0,
            flag: Flag::None,
            caption: String::new(),
            label: Default::default(),
            info: Default::default(),
            time: None,
        };
        catalog.add_at_home(library.id, &[row]).unwrap();
        let photos = json!({ "p0.jpg": { "id": fixture.ids[0].to_string(), "edits": "", "rating": 0, "flag": "none", "updated": 0 } });
        let link = json!({ "address": "home", "library": "1", "name": "synced", "since": 0, "photos": photos });
        catalog.set_library_setting(library.id, LINK, Some(&link.to_string())).unwrap();
        let synced = catalog.photos(library.id, &Filter::default()).unwrap()[0].id;
        catalog.set_in_album(&album, &[there, synced], true).unwrap();
        for _ in 0..2 {
            round_reaching(&catalog, &fixture.sam, true);
        }
        let held: Vec<i64> = catalog
            .photos_everywhere(&Filter { album: Some(album.clone()), ..Filter::default() })
            .unwrap()
            .iter()
            .map(|photo| photo.id)
            .collect();
        assert_eq!(held, vec![synced]);
    }

    #[test]
    fn no_answer_from_home_is_kept_until_one_comes() {
        let (catalog, _) = device("unreached");
        let (mut away, _) = Round::begin(&catalog).unwrap();
        away.listed(&catalog, 0, "").unwrap();
        assert!(numa_io::home::album_sync::unreached(&catalog));
        round(&catalog, &fixture().sam);
        assert!(!numa_io::home::album_sync::unreached(&catalog));
    }

    #[test]
    fn a_trips_day_is_the_same_on_two_devices() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (one, album, [there, new]) = unsynced("trip-day");
        one.put_album_kind(&album, numa_io::catalog::AlbumKind::Trip).unwrap();
        let day = 20_440;
        let porto = one.add_chapter(&album, "Porto", None, Some((day, day + 1))).unwrap().key;
        one.add_to_chapter(&porto, &[there, new]).unwrap();
        one.place_on_day(&album, &[there, new], Some(day + 1)).unwrap();
        assert!((0..4).any(|_| round_reaching(&one, sam, true).went >= 1));
        let (other, _) = device("trip-day-other");
        round(&other, sam);
        let mine = days_by_home(&one, &album);
        assert_eq!(mine.len(), 2, "{mine:?}");
        assert_eq!(days_by_home(&other, &album), mine);
        assert!(mine.iter().all(|(chapter, on, _)| chapter == "Porto" && *on == day + 1));

        let dir = std::env::temp_dir().join(format!("numa-album-phone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let phone = Catalog::open(&dir.join("home.db")).unwrap();
        round(&phone, sam);
        let page = phone.album_page(&album, &Default::default()).unwrap();
        let _ = page;
        assert_eq!(days_by_home(&phone, &album), mine, "the iPhone's days");

        let kept = format!("album-at-home:{album}");
        let old: Value = serde_json::from_str(&phone.setting(&kept).unwrap()).unwrap();
        phone.set_setting(&kept, &json!({ "all": old["all"], "away": old["away"] }).to_string()).unwrap();
        round(&phone, sam);
        assert_eq!(days_by_home(&phone, &album), mine, "the iPhone's days after an older build");
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{album}"), sam, Value::Null).0, 200);
    }

    #[test]
    fn the_trips_own_round_carries_both_writers_words_and_cuts_nothing() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let (one, album, ids) = unsynced("trip-words");
        one.put_album_kind(&album, numa_io::catalog::AlbumKind::Trip).unwrap();
        one.set_in_album(&album, &ids, true).unwrap();
        let day = 20_470;
        let sintra = one.add_chapter(&album, "Sintra", None, Some((day, day + 2))).unwrap().key;
        assert!((0..4).any(|_| round_reaching(&one, sam, true).went >= 1));
        let (other, _) = device("trip-words-other");
        round(&other, sam);
        let trip_round = |catalog: &Catalog| {
            let (mut round, first) = Round::one(catalog, &album).unwrap().expect("paired");
            let said = |call: &numa_io::home::album_sync::Call| {
                let answer = ask(
                    call.method,
                    &format!("/api/v1/{}", call.path),
                    Some(sam),
                    call.body.as_deref().unwrap_or(""),
                    "",
                );
                (answer.status, String::from_utf8_lossy(&answer.body).to_string())
            };
            let ups = round.fetched(catalog, &[said(&first)]).unwrap();
            let answered: Vec<_> = ups.iter().map(said).collect();
            round.answered(catalog, &answered).unwrap();
        };
        let long = "x".repeat(numa_io::markdown::TEXT_LIMIT - 20);
        one.set_day_report(&album, Some(&sintra), day, &format!("Fog over Pena.\n\n{long}")).unwrap();
        other.set_day_report(&album, Some(&sintra), day, "Tom slept on the train.").unwrap();
        trip_round(&one);
        trip_round(&other);
        trip_round(&one);
        let text = |catalog: &Catalog| {
            catalog.album_days(&album).unwrap().into_iter().find(|have| have.day == day).map(|have| have.text).unwrap()
        };
        let both = text(&one);
        assert!(both.contains("Fog over Pena.") && both.contains("Tom slept on the train.") && both.contains(&long));
        assert!(both.chars().count() > numa_io::markdown::TEXT_LIMIT, "never cut");
        assert_eq!(text(&other), both, "the same on both");

        let mut kept: Vec<i64> = one
            .photos_everywhere(&numa_io::catalog::Filter { album: Some(album.clone()), ..Default::default() })
            .unwrap()
            .into_iter()
            .map(|photo| photo.id)
            .collect();
        kept.sort();
        let mut sent = ids.to_vec();
        sent.sort();
        assert_eq!(kept, sent, "the trip's round took its photographs out of the album here");
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{album}"), sam, Value::Null).0, 200);
    }

    #[test]
    fn a_days_cover_is_the_same_on_two_devices() {
        let fixture = fixture();
        let sam = &fixture.sam;
        let ((one, [a, b]), (two, _)) = (device("cover-one"), device("cover-two"));
        let album = one.create_album("Sync Covered Porto").unwrap();
        one.put_album_kind(&album, numa_io::catalog::AlbumKind::Trip).unwrap();
        let day = 20_450;
        let porto = one.add_chapter(&album, "Porto", None, Some((day, day))).unwrap().key;
        one.add_to_chapter(&porto, &[a, b]).unwrap();
        one.place_on_day(&album, &[a, b], Some(day)).unwrap();
        round(&one, sam);
        round(&two, sam);
        let cover = |catalog: &Catalog| {
            let page = catalog.album_page(&album, &Default::default()).unwrap();
            let laid = page.layout.days.iter().chain(page.layout.chapters.iter().flat_map(|chapter| &chapter.by_day));
            laid.into_iter().find(|laid| laid.day == day).and_then(|laid| laid.cover).map(|id| home_of(catalog, id))
        };
        let first = cover(&one).unwrap();
        assert_eq!(cover(&two), Some(first.clone()));
        let chosen = fixture.ids[..2].iter().map(|id| id.to_string()).find(|id| *id != first).unwrap();
        let here = numa_io::home::album_sync::held(&one).unwrap().here[&chosen];
        one.set_day_cover(&album, day, Some(here)).unwrap();
        assert!(round(&one, sam).went >= 1, "the cover goes up");
        assert_eq!(round(&one, sam).went, 0, "and once");
        round(&two, sam);
        assert_eq!(cover(&two), Some(chosen), "the other device's cover");
        two.set_day_cover(&album, day, None).unwrap();
        round(&two, sam);
        round(&one, sam);
        assert_eq!(cover(&one), Some(first), "back to the first, from the other device");
        assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{album}"), sam, Value::Null).0, 200);
    }
}
