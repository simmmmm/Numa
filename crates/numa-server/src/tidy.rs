use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use numa_cull::Scale;
use numa_io::catalog::{library_of, Library, Photo};
use numa_io::tidy::{self as shared, Card, Ledger};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Signed;
use crate::grants::Level;
use crate::manage::{may_manage, within};
use crate::store::Account;
use crate::{Fail, Server};

const SAMPLES: usize = 8;

#[derive(Default)]
pub struct Tidy {
    copies: Mutex<Option<Arc<(Vec<Vec<i64>>, usize)>>>,

    stale: std::sync::atomic::AtomicBool,
    hashes: Mutex<Option<HashMap<String, (i64, u64, String)>>>,

    sizes: Mutex<Option<Arc<HashMap<u64, Vec<i64>>>>>,
}

impl Tidy {

    pub fn stale(&self) {
        self.stale.store(true, std::sync::atomic::Ordering::Relaxed);
        *self.sizes.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

fn sizes(server: &Server) -> Arc<HashMap<u64, Vec<i64>>> {
    let mut sizes = server.tidy.sizes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    sizes
        .get_or_insert_with(|| {
            let mut by_size: HashMap<u64, Vec<i64>> = HashMap::new();
            for library in server.home.all_libraries() {
                for photo in server.home.files(library.id) {
                    if let Ok(meta) = std::fs::metadata(&photo.path) {
                        by_size.entry(meta.len()).or_default().push(photo.id);
                    }
                }
            }
            Arc::new(by_size)
        })
        .clone()
}

const FRESH: usize = 20;

pub fn found(server: &Server, me: &Account, files: &[(String, u64)]) -> Vec<(String, Option<(i64, bool, Vec<i64>)>)> {
    let seen = |id: i64| me.sight.level(id) >= Level::View;
    let by_path: HashMap<String, Photo> = server
        .home
        .all_libraries()
        .into_iter()
        .flat_map(|library| server.home.files(library.id))
        .filter(|photo| seen(photo.id))
        .map(|photo| (photo.path.to_string_lossy().into_owned(), photo))
        .collect();
    let wanted: HashSet<&str> = files.iter().map(|(hash, _)| hash.as_str()).collect();
    let mut hits: HashMap<String, Vec<i64>> = HashMap::new();
    {
        let mut known = server.tidy.hashes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for (path, (mtime, _, hash)) in known.get_or_insert_with(|| server.store.hashes()).iter() {
            if let Some(photo) =
                by_path.get(path).filter(|photo| photo.mtime == *mtime && wanted.contains(hash.as_str()))
            {
                hits.entry(hash.clone()).or_default().push(photo.id);
            }
        }
    }
    let mut by_size: HashMap<u64, HashSet<&str>> = HashMap::new();
    for (hash, size) in files.iter().filter(|(hash, _)| !hits.contains_key(hash)) {
        by_size.entry(*size).or_default().insert(hash.as_str());
    }
    let mut later: HashSet<String> = HashSet::new();
    if !by_size.is_empty() {
        let (sizes, mut fresh) = (sizes(server), 0);
        for (size, wanted) in by_size {
            for id in sizes.get(&size).into_iter().flatten().copied().filter(|id| seen(*id)) {
                let Some(photo) = server.home.any_photo(id) else { continue };
                let hash = match kept_hash(server, &photo) {
                    Some(hash) => hash,
                    None if fresh < FRESH => {
                        fresh += 1;
                        let Some(hash) = hash_of(server, &photo) else { continue };
                        hash
                    }
                    None => {
                        later.extend(wanted.iter().map(|hash| hash.to_string()));
                        continue;
                    }
                };
                if wanted.contains(hash.as_str()) {
                    hits.entry(hash).or_default().push(id);
                }
            }
        }
    }
    let mut answer: Vec<(String, Option<(i64, bool, Vec<i64>)>)> = hits
        .iter()
        .filter_map(|(hash, ids)| {
            let may_add = ids.iter().copied().filter(|id| me.sight.level(*id) >= Level::Edit).min();
            let id = may_add.or_else(|| ids.iter().copied().min())?;
            let also = server.home.with_twins(ids).into_iter().filter(|other| *other != id && seen(*other)).collect();
            Some((hash.clone(), Some((id, may_add.is_some(), also))))
        })
        .collect();
    answer.extend(later.into_iter().filter(|hash| !hits.contains_key(hash)).map(|hash| (hash, None)));
    answer
}

fn kept_hash(server: &Server, photo: &Photo) -> Option<String> {
    let size = std::fs::metadata(&photo.path).ok()?.len();
    let mut known = server.tidy.hashes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let known = known.get_or_insert_with(|| server.store.hashes());
    known
        .get(&*photo.path.to_string_lossy())
        .filter(|(mtime, was, _)| *mtime == photo.mtime && *was == size)
        .map(|(.., hash)| hash.clone())
}

pub fn prepare(server: &Server) -> HashMap<&'static str, usize> {
    let found = copies(server, true);
    *server.tidy.copies.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(found));
    server.tidy.stale.store(false, std::sync::atomic::Ordering::Relaxed);
    let libraries = server.home.all_libraries();
    let sight = crate::grants::resolve(
        true,
        std::path::Path::new(""),
        &server.home.photos,
        &libraries,
        &Default::default(),
        &[],
    );
    let everyone = Account { admin: true, manage: true, sight: Arc::new(sight), ..Account::default() };
    let mut counts = HashMap::new();
    for card in cards(server, &everyone, None, None) {
        *counts.entry(card.kind).or_default() += 1;
    }
    counts
}

fn copies(server: &Server, hash: bool) -> (Vec<Vec<i64>>, usize) {
    let photos = server.home.all_libraries().into_iter().flat_map(|library| server.home.photos(&[library.id]));
    let mut known = server.tidy.hashes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let known = known.get_or_insert_with(|| server.store.hashes());
    shared::copies(photos, known, |photo, size| {
        if !hash || server.activity.paused() {
            return shared::Hash::Later;
        }
        let made = shared::hash_file(photo);
        if let shared::Hash::Made(made) = &made {
            server.store.note_hash(&photo.path.to_string_lossy(), photo.mtime, size, made);
        }
        made
    })
}

pub fn hash_of(server: &Server, photo: &numa_io::catalog::Photo) -> Option<String> {
    let size = std::fs::metadata(&photo.path).ok()?.len();
    let path = photo.path.to_string_lossy().to_string();
    let mut known = server.tidy.hashes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let known = known.get_or_insert_with(|| server.store.hashes());
    if let Some((_, _, hash)) = known.get(&path).filter(|(mtime, was, _)| *mtime == photo.mtime && *was == size) {
        return Some(hash.clone());
    }
    let shared::Hash::Made(made) = shared::hash_file(photo) else { return None };
    server.store.note_hash(&path, photo.mtime, size, &made);
    known.insert(path, (photo.mtime, size, made.clone()));
    Some(made)
}

fn copies_now(server: &Server) -> Arc<(Vec<Vec<i64>>, usize)> {
    let found = server.tidy.copies.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    if let Some(found) = found.filter(|_| !server.tidy.stale.load(std::sync::atomic::Ordering::Relaxed)) {
        return found;
    }
    server.tidy.stale.store(false, std::sync::atomic::Ordering::Relaxed);
    let found = Arc::new(copies(server, false));
    *server.tidy.copies.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(found.clone());
    found
}

pub fn scale(server: &Server, library: i64) -> Scale {
    shared::scale(&server.home.files(library))
}

struct Shelved<'a>(&'a Server);

impl shared::Shelf for Shelved<'_> {
    fn library(&self, id: i64) -> Option<Library> {
        self.0.home.library(id)
    }
    fn photos(&self, library: &Library) -> Vec<Photo> {
        self.0.home.photos(&[library.id])
    }
    fn scale(&self, library: &Library) -> Scale {
        scale(self.0, library.id)
    }
    fn archive(&self, photo: &Photo) -> bool {
        photo.path.starts_with(&self.0.home.photos)
    }
}

pub fn cards(server: &Server, me: &Account, mine: Option<&HashSet<i64>>, only: Option<i64>) -> Vec<Card> {
    sets(server, me, &copies_now(server).0, mine, only)
}

pub fn waiting(server: &Server, me: &Account, mine: Option<&HashSet<i64>>) -> usize {
    let found = server.tidy.copies.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone().unwrap_or_default();
    sets(server, me, &found.0, mine, None).len()
}

pub async fn mine(server: &Arc<Server>, me: &Account, everyone: bool) -> Result<Option<HashSet<i64>>, Fail> {
    if everyone || server.store.accounts().map_err(Fail::internal)?.len() < 2 {
        return Ok(None);
    }
    let owners = crate::by::owners(server, &server.home.editable(me)).await?;
    Ok(Some(
        owners.into_iter().filter(|(_, owner)| owner.eq_ignore_ascii_case(&me.name)).map(|(photo, _)| photo).collect(),
    ))
}

fn sets(
    server: &Server,
    me: &Account,
    copies: &[Vec<i64>],
    mine: Option<&HashSet<i64>>,
    only: Option<i64>,
) -> Vec<Card> {
    let ours: Vec<Library> =
        server.home.libraries(me).into_iter().filter(|library| may_manage(server, me, library)).collect();
    let copies: Vec<Vec<Photo>> = copies
        .iter()
        .map(|group| group.iter().filter_map(|id| server.home.photo(me, *id, Level::View).ok()).collect())
        .collect();
    shared::cards(&Shelved(server), &ours, &copies, &server.store.settled(), mine, only)
}

async fn nobodys(
    server: &Arc<Server>,
    me: &Account,
    only: Option<i64>,
    accounts: &[String],
) -> Result<Vec<(i64, String, Vec<Photo>)>, Fail> {
    if accounts.len() < 2 {
        return Ok(Vec::new());
    }
    let settled = server.store.settled();
    let libraries: Vec<Library> =
        server.home.editable(me).into_iter().filter(|library| only.is_none_or(|only| library.id == only)).collect();
    let owners = crate::by::owners(server, &libraries).await?;
    let ids: Vec<i64> = libraries.iter().map(|library| library.id).collect();
    let bodies: HashMap<i64, String> = server
        .home
        .ask(move |catalog| ids.into_iter().filter_map(|id| catalog.bodies(id).ok()).flatten().collect())
        .await?;
    let mut by_camera: HashMap<(i64, String), Vec<Photo>> = HashMap::new();
    for library in &libraries {
        for photo in server.home.photos(&[library.id]) {
            if !owners.contains_key(&photo.id) {
                by_camera
                    .entry((library.id, bodies.get(&photo.id).cloned().unwrap_or_default()))
                    .or_default()
                    .push(photo);
            }
        }
    }
    let mut found: Vec<(i64, String, Vec<Photo>)> = by_camera
        .into_iter()
        .filter(|((_, camera), _)| !settled.contains(&format!("who:{camera}")))
        .map(|((library, camera), photos)| (library, camera, photos))
        .collect();
    found.sort_by(|a, b| b.2.len().cmp(&a.2.len()).then_with(|| (a.0, &a.1).cmp(&(b.0, &b.1))));
    Ok(found)
}

fn who(camera: &str, photos: &[Photo]) -> Value {
    let mut parts = camera.splitn(3, '|');
    let name = [parts.next().unwrap_or(""), parts.next().unwrap_or("")].join(" ").trim().to_string();
    let name = if name.is_empty() { "A camera that does not say its name".to_string() } else { name };
    let shown: Vec<Value> = photos
        .iter()
        .take(SAMPLES)
        .map(|photo| json!({ "id": photo.id, "aspect": photo.aspect, "notes": [] }))
        .collect();
    json!({
        "key": format!("who:{camera}"), "kind": "who", "title": name, "why": format!("{} photograph{} by nobody known yet", photos.len(), if photos.len() == 1 { "" } else { "s" }),
        "photos": shown, "ids": photos.iter().map(|photo| photo.id).collect::<Vec<_>>(), "keep": [],
    })
}

fn place(server: &Server, photo: &Photo) -> String {
    match server.home.library(library_of(photo.id)) {
        Some(library) => format!("{}/{}", library.label(), within(&library, &photo.path)),
        None => photo.path.to_string_lossy().into_owned(),
    }
}

#[derive(Deserialize, Default)]
pub struct Asked {
    library: Option<i64>,

    everyone: Option<String>,
}

pub async fn list(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Query(asked): Query<Asked>,
) -> Result<Json<Value>, Fail> {
    let everyone = matches!(asked.everyone.as_deref(), Some("1" | "true"));

    let seen = server.home.editable(&me);
    let only = match asked.library {
        Some(id) => Some(
            seen.iter()
                .find(|library| library.id == id)
                .cloned()
                .ok_or_else(|| Fail(StatusCode::NOT_FOUND, "There is no such folder.".into()))?,
        ),
        None => None,
    };

    let accounts: Vec<String> = match me.sight.household {
        true => server.store.accounts().map_err(Fail::internal)?.into_iter().map(|account| account.name).collect(),
        false => vec![me.name.clone()],
    };
    let chosen = mine(&server, &me, everyone).await?;
    let only_id = only.as_ref().map(|library| library.id);
    let (working, asking) = (server.clone(), me.clone());
    let (cards, pending) = tokio::task::spawn_blocking(move || {
        (cards(&working, &asking, chosen.as_ref(), only_id), copies_now(&working).1)
    })
    .await
    .map_err(Fail::internal)?;
    let nobody = if everyone { nobodys(&server, &me, only_id, &accounts).await? } else { Vec::new() };
    let waits = shared::per_library(
        cards.iter().map(|card| card.photos.iter().map(|photo| photo.id).collect::<Vec<i64>>()).chain(
            nobody.iter().map(|(_, _, photos)| photos.iter().take(SAMPLES).map(|photo| photo.id).collect::<Vec<i64>>()),
        ),
    );
    let (home, single) = (server.home.sent_folder(&me.name), accounts.len() < 2);

    let Some(library) = only else {
        let mut shown: Vec<Library> = seen.into_iter().filter(|library| waits.contains_key(&library.id)).collect();
        shown.sort_by_cached_key(|library| std::cmp::Reverse(server.home.newest(library.id)));
        let rows: Vec<Value> = shown
            .iter()
            .map(|library| {
                let waiting = &waits[&library.id];
                json!({ "id": library.id, "name": library.label(), "mine": library.path == home, "photos": waiting.photos, "sets": waiting.sets, "covers": waiting.covers })
            })
            .collect();
        return Ok(Json(
            json!({ "libraries": rows, "everyone": everyone, "single": single, "pending": pending, "accounts": accounts }),
        ));
    };

    let mut counts: HashMap<&str, usize> =
        HashMap::from([("copies", 0), ("bursts", 0), ("unusable", 0), ("who", nobody.len())]);
    let mut rows: Vec<Value> = cards
        .iter()
        .map(|card| {
            *counts.entry(card.kind).or_default() += 1;
            let photos: Vec<Value> = card
                .photos
                .iter()
                .map(|photo| {
                    json!({
                        "id": photo.id, "aspect": photo.aspect, "place": place(&server, photo), "suggested": photo.suggested,
                        "notes": card.notes.get(&photo.id).cloned().unwrap_or_default(),
                    })
                })
                .collect();
            json!({ "key": card.key, "kind": card.kind, "why": card.why, "keep": card.keep, "photos": photos })
        })
        .collect();
    rows.extend(nobody.iter().map(|(_, camera, photos)| who(camera, photos)));
    let may = may_manage(&server, &me, &library);
    let photos = waits.get(&library.id).map_or(0, |waiting| waiting.photos);
    let library = json!({ "id": library.id, "name": library.label(), "mine": library.path == home, "may": may, "photos": photos });
    Ok(Json(
        json!({ "library": library, "everyone": everyone, "single": single, "counts": counts, "cards": rows, "pending": pending, "accounts": accounts }),
    ))
}

#[derive(Deserialize)]
pub struct Kept {
    key: String,
    keep: Vec<i64>,

    library: Option<i64>,
    #[serde(default)]
    everyone: bool,
}

pub async fn keep(
    State(server): State<Arc<Server>>,
    Signed(me): Signed,
    Json(kept): Json<Kept>,
) -> Result<Json<Value>, Fail> {
    if kept.key.starts_with("who:") {

        if !me.sight.household {
            return Err(Fail(StatusCode::NOT_FOUND, "There is no such set.".into()));
        }
        server.store.settle(&[kept.key]);
        return Ok(Json(json!({ "trashed": 0 })));
    }
    let chosen = mine(&server, &me, kept.everyone).await?;
    let working = server.clone();
    let trashed = tokio::task::spawn_blocking(move || {
        let server = working;
        let card = cards(&server, &me, chosen.as_ref(), kept.library)
            .into_iter()
            .find(|card| card.key == kept.key)
            .ok_or_else(|| {
                Fail(StatusCode::CONFLICT, "That set has changed since the page was made; it is shown again.".into())
            })?;
        let going = shared::going(&card, &kept.keep);
        let mut photos = Vec::new();
        for id in server.home.with_twins(&going) {
            let library =
                server.home.library(library_of(id)).ok_or_else(|| Fail::internal("a photograph without its folder"))?;
            photos.push((library, server.home.photo(&me, id, Level::Edit)?));
        }
        let (held, gone) = (card.clone(), going.clone());
        server.home.blocking(move |catalog| shared::keep_albums(catalog, &held, &gone));
        let trashed = crate::manage::trash(&server, photos);
        server.store.settle(&shared::settle_for(&card, &kept.keep, |id| server.home.library(id)));
        server.tidy.stale();
        Ok::<_, Fail>(trashed)
    })
    .await
    .map_err(Fail::internal)??;
    Ok(Json(json!({ "trashed": trashed })))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use numa_io::tidy::fixture;

    use super::*;

    #[test]
    fn tidy_up_trashes_exactly_what_goes_and_the_trash_puts_it_back() {

        let dir = std::env::current_exe().unwrap().with_file_name(format!("tidy-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (photos, sent, data) = (dir.join("photos"), dir.join("sent"), dir.join("data"));
        for folder in [&photos, &sent, &data] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::env::set_var("XDG_DATA_HOME", &data);
        std::env::set_var("XDG_CACHE_HOME", data.join("cache"));
        let root = photos.join("Tidy");
        fixture::plant(&root);
        let store = crate::store::Store::open(&data.join("server.db")).unwrap();
        crate::share::tables(&store).unwrap();
        crate::shared::tables(&store).unwrap();
        crate::passkey::tables(&store).unwrap();
        assert!(store.add_account("Sam", "no password", true, true).unwrap());
        let server = Server::new(store, photos, sent, data).unwrap();
        let sam = crate::share::tests::http::session(&server, "Sam");
        crate::jobs::scan(&server, false);
        let library = server.home.all_libraries().into_iter().find(|library| library.path == root).unwrap();
        let id = library.id;

        let (home, marked) = (server.clone(), root.clone());
        server.home.blocking(move |catalog| {
            fixture::analyse(catalog, id);
            fixture::mark(catalog, id, &marked);
            home.shelve(Some(id), catalog);
        });
        server.tidy.stale();
        let before = fixture::files(&root);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let app = crate::router(server.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(async move {
                axum::serve(tokio::net::TcpListener::from_std(listener).unwrap(), app).await.unwrap()
            });
        });
        let ask = |method: &str, path: &str, body: &str| -> (u16, Value) {
            let mut stream = TcpStream::connect(address).unwrap();
            write!(stream, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAuthorization: Bearer {sam}\r\n\r\n{body}", body.len()).unwrap();
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).unwrap();
            let split = bytes.windows(4).position(|window| window == b"\r\n\r\n").unwrap();
            let status = String::from_utf8_lossy(&bytes[9..12]).parse().unwrap();
            (status, serde_json::from_slice(&bytes[split + 4..]).unwrap_or(Value::Null))
        };
        let page = format!("/api/v1/tidy?library={id}");

        let (status, by_day) = ask("GET", &page, "");
        assert_eq!(status, 200, "{by_day}");
        assert!(by_day["pending"].as_u64().unwrap() > 0, "by day the copies wait for the night: {by_day}");
        assert_eq!(by_day["counts"]["copies"], 0);
        prepare(&server);
        let (_, shown) = ask("GET", &page, "");
        assert_eq!(shown["pending"], 0, "{shown}");

        let libraries = server.home.all_libraries();
        let sight = crate::grants::resolve(
            true,
            std::path::Path::new(""),
            &server.home.photos,
            &libraries,
            &Default::default(),
            &[],
        );
        let me =
            Account { name: "Sam".into(), admin: true, manage: true, sight: Arc::new(sight), ..Account::default() };
        let cards = cards(&server, &me, None, Some(id));
        let keys: Vec<&str> =
            shown["cards"].as_array().unwrap().iter().map(|card| card["key"].as_str().unwrap()).collect();
        assert_eq!(keys, cards.iter().map(|card| card.key.as_str()).collect::<Vec<_>>());
        for card in &cards {
            let kept = json!({ "key": card.key, "keep": fixture::choose(card), "library": id, "everyone": false });
            let (status, answer) = ask("POST", "/api/v1/tidy/keep", &kept.to_string());
            assert_eq!(status, 200, "{}: {answer}", card.key);
        }

        let left: BTreeSet<String> =
            before.iter().filter(|place| !fixture::GOING.contains(&place.as_str())).cloned().collect();
        assert_eq!(fixture::files(&root), left, "exactly what goes is gone");
        let rows: BTreeSet<String> = server
            .home
            .files(id)
            .iter()
            .map(|photo| photo.path.strip_prefix(&root).unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(rows, left, "and off the shelf");
        let (album, at) = (root.clone(), id);
        assert_eq!(
            server.home.blocking(move |catalog| fixture::album(catalog, at, &album)).unwrap(),
            fixture::ALBUM_AFTER,
            "the album keeps its photographs"
        );
        let (_, again) = ask("GET", &page, "");
        assert_eq!(again["cards"], json!([]), "a second look finds nothing new");
        let (_, libraries) = ask("GET", "/api/v1/tidy", "");
        assert_eq!(libraries["libraries"], json!([]));

        let (_, trash) = ask("GET", "/api/v1/trash", "");
        let ids: Vec<i64> = trash.as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect();
        assert_eq!(ids.len(), fixture::GOING.len());
        let (status, restored) = ask("POST", "/api/v1/trash/restore", &json!({ "ids": ids }).to_string());
        assert_eq!((status, restored["restored"].as_u64()), (200, Some(fixture::GOING.len() as u64)));
        assert_eq!(fixture::files(&root), before, "the trash puts every file back");
        assert_eq!(server.home.files(id).len(), before.len(), "and on the shelf");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
