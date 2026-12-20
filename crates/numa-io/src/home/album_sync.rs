use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::{AlbumChapter, AlbumDay, AlbumKind, Catalog, ChapterPlace, Clock, Filter};
use crate::home::sync::{Link, LINK};
use crate::tidy::Ledger;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaceDoc {
    pub name: String,
    pub position: [f64; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChapterDoc {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub words: String,
    #[serde(default)]
    pub place: Option<PlaceDoc>,
    #[serde(default)]
    pub days: Option<[i64; 2]>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times: Option<Vec<i64>>,

    #[serde(default)]
    pub photos: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextDoc {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub changed: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DayDoc {

    #[serde(default)]
    pub chapter: String,
    pub day: i64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub changed: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AlbumDoc {

    pub id: String,
    pub name: String,

    pub kind: String,
    #[serde(default)]
    pub chapters: Vec<ChapterDoc>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextDoc>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reports: Option<Vec<DayDoc>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loose: Option<BTreeSet<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<BTreeMap<String, i64>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<BTreeMap<String, i64>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covers: Option<BTreeMap<String, String>>,
}

fn placed<K: Ord + Clone, V: Clone + PartialEq>(
    agreed: Option<&BTreeMap<K, V>>,
    ours: &BTreeMap<K, V>,
    theirs: &BTreeMap<K, V>,
) -> BTreeMap<K, V> {
    let ids: BTreeSet<&K> =
        ours.keys().chain(theirs.keys()).chain(agreed.into_iter().flat_map(|agreed| agreed.keys())).collect();
    ids.into_iter()
        .filter_map(|id| {
            three(
                agreed.map(|agreed| agreed.get(id).cloned()).as_ref(),
                &ours.get(id).cloned(),
                &theirs.get(id).cloned(),
            )
            .map(|day| (id.clone(), day))
        })
        .collect()
}

fn placed_moves<K: Ord + Clone, V: Clone + PartialEq>(
    now: Option<&BTreeMap<K, V>>,
    theirs: Option<&BTreeMap<K, V>>,
) -> Option<BTreeMap<K, Option<V>>> {
    let none = BTreeMap::new();
    let (now, before) = (now?, theirs.unwrap_or(&none));
    let ids: BTreeSet<&K> = now.keys().chain(before.keys()).collect();
    let moves: BTreeMap<K, Option<V>> = ids
        .into_iter()
        .filter(|id| now.get(*id) != before.get(*id))
        .map(|id| (id.clone(), now.get(id).cloned()))
        .collect();
    Some(moves).filter(|moves| !moves.is_empty())
}

pub fn some(set: BTreeSet<String>) -> Option<BTreeSet<String>> {
    Some(set).filter(|set| !set.is_empty())
}

pub fn day_doc(day: &AlbumDay) -> DayDoc {
    DayDoc {
        chapter: day.chapter.clone().unwrap_or_default(),
        day: day.day,
        text: day.text.clone(),
        changed: day.changed,
    }
}

pub fn day_kept(doc: &DayDoc) -> AlbumDay {
    AlbumDay {
        chapter: Some(doc.chapter.clone()).filter(|key| !key.is_empty()),
        day: doc.day,
        text: doc.text.clone(),
        changed: doc.changed,
    }
}

fn three<T: PartialEq + Clone>(agreed: Option<&T>, ours: &T, theirs: &T) -> T {
    match agreed {
        Some(agreed) if theirs == agreed => ours.clone(),
        _ => theirs.clone(),
    }
}

fn words(agreed: Option<&String>, ours: &str, theirs: &str) -> String {
    crate::paragraphs::merge(agreed.map(String::as_str), theirs, ours)
}

fn set(agreed: Option<&BTreeSet<String>>, ours: &BTreeSet<String>, theirs: &BTreeSet<String>) -> BTreeSet<String> {
    ours.union(theirs)
        .filter(|id| (ours.contains(*id) && theirs.contains(*id)) || !agreed.is_some_and(|agreed| agreed.contains(*id)))
        .cloned()
        .collect()
}

fn said(chapter: &ChapterDoc) -> ChapterDoc {
    ChapterDoc { photos: BTreeSet::new(), ..chapter.clone() }
}

fn chapter(agreed: Option<&ChapterDoc>, ours: &ChapterDoc, theirs: &ChapterDoc) -> ChapterDoc {
    ChapterDoc {
        key: theirs.key.clone(),
        name: three(agreed.map(|a| &a.name), &ours.name, &theirs.name),
        words: words(agreed.map(|a| &a.words), &ours.words, &theirs.words),
        place: three(agreed.map(|a| &a.place), &ours.place, &theirs.place),
        days: three(agreed.map(|a| &a.days), &ours.days, &theirs.days),
        times: known(agreed.and_then(|a| a.times.as_ref()), &ours.times, &theirs.times, three),
        photos: set(agreed.map(|a| &a.photos), &ours.photos, &theirs.photos),
    }
}

fn text(agreed: Option<&TextDoc>, ours: &TextDoc, theirs: &TextDoc) -> TextDoc {

    let (later, earlier) = match theirs.changed > ours.changed {
        true => (&theirs.text, &ours.text),
        false => (&ours.text, &theirs.text),
    };
    let words = crate::paragraphs::merge(agreed.map(|a| a.text.as_str()), later, earlier);
    let changed = match (words == ours.text, words == theirs.text) {
        (true, false) => ours.changed,
        (false, true) => theirs.changed,
        _ => ours.changed.max(theirs.changed),
    };
    TextDoc { text: words, changed }
}

fn reports(agreed: Option<&Vec<DayDoc>>, ours: &[DayDoc], theirs: &[DayDoc]) -> Vec<DayDoc> {
    let by_key = |days: &[DayDoc]| -> BTreeMap<(String, i64), DayDoc> {
        days.iter().map(|day| ((day.chapter.clone(), day.day), day.clone())).collect()
    };
    let (a, o, t) = (agreed.map(|days| by_key(days)).unwrap_or_default(), by_key(ours), by_key(theirs));
    let keys: BTreeSet<&(String, i64)> = o.keys().chain(t.keys()).collect();
    let mut merged = Vec::new();
    for key in keys {
        let was = a.get(key);
        let now = match (o.get(key), t.get(key)) {
            (Some(ours), Some(theirs)) => {
                let words = text(
                    was.map(|was| TextDoc { text: was.text.clone(), changed: was.changed }).as_ref(),
                    &TextDoc { text: ours.text.clone(), changed: ours.changed },
                    &TextDoc { text: theirs.text.clone(), changed: theirs.changed },
                );
                Some(DayDoc { text: words.text, changed: words.changed, ..theirs.clone() })
            }
            (Some(one), None) | (None, Some(one)) => (was != Some(one)).then(|| one.clone()),
            (None, None) => None,
        };
        merged.extend(now);
    }
    merged
}

fn known<T: Clone>(
    agreed: Option<&T>,
    ours: &Option<T>,
    theirs: &Option<T>,
    merge: impl Fn(Option<&T>, &T, &T) -> T,
) -> Option<T> {
    match (ours, theirs) {
        (Some(ours), Some(theirs)) => Some(merge(agreed, ours, theirs)),
        (one, None) | (None, one) => one.clone(),
    }
}

fn order(agreed: Option<&AlbumDoc>, ours: &AlbumDoc, theirs: &AlbumDoc, kept: &HashSet<&str>) -> Vec<String> {
    let keys = |doc: &AlbumDoc| -> Vec<String> {
        doc.chapters.iter().map(|chapter| chapter.key.clone()).filter(|key| kept.contains(key.as_str())).collect()
    };
    let (o, t) = (keys(ours), keys(theirs));
    let common = |list: &[String], other: &[String]| -> Vec<String> {
        list.iter().filter(|key| other.contains(key)).cloned().collect()
    };
    let ours_moved = agreed.is_some_and(|agreed| {
        let a = keys(agreed);
        common(&o, &a) != common(&a, &o) && common(&t, &a) == common(&a, &t)
    });
    let (mut base, other) = if ours_moved { (o, t) } else { (t, o) };
    for (at, key) in other.iter().enumerate() {
        if base.contains(key) {
            continue;
        }

        let after = other[..at].iter().rev().find_map(|before| base.iter().position(|have| have == before));
        base.insert(after.map_or(0, |place| place + 1), key.clone());
    }
    base
}

pub fn merge(agreed: Option<&AlbumDoc>, ours: &AlbumDoc, theirs: &AlbumDoc) -> AlbumDoc {
    let by_key = |doc: &'_ AlbumDoc| -> HashMap<String, ChapterDoc> {
        doc.chapters.iter().map(|chapter| (chapter.key.clone(), chapter.clone())).collect()
    };
    let (a, o, t) = (agreed.map(by_key).unwrap_or_default(), by_key(ours), by_key(theirs));
    let mut merged: HashMap<String, ChapterDoc> = HashMap::new();
    for key in o.keys().chain(t.keys()) {
        let was = a.get(key);
        let now = match (o.get(key), t.get(key)) {
            (Some(ours), Some(theirs)) => Some(chapter(was, ours, theirs)),

            (Some(one), None) | (None, Some(one)) => match was {
                Some(was) if said(was) == said(one) => None,
                _ => Some(one.clone()),
            },
            (None, None) => None,
        };
        if let Some(now) = now {
            merged.insert(key.clone(), now);
        }
    }

    let kind = match agreed {
        None if theirs.kind == "album" => ours.kind.clone(),
        _ => three(agreed.map(|a| &a.kind), &ours.kind, &theirs.kind),
    };
    let kept: HashSet<&str> = merged.keys().map(String::as_str).collect();
    let keys = order(agreed, ours, theirs, &kept);
    let mut chapters: Vec<ChapterDoc> = keys.iter().filter_map(|key| merged.get(key).cloned()).collect();

    let mut held: HashMap<String, usize> = HashMap::new();
    for at in 0..chapters.len() {
        for id in chapters[at].photos.clone() {
            match held.get(&id).copied() {
                None => drop(held.insert(id, at)),
                Some(first) => {
                    let theirs_here = t.get(&chapters[at].key).is_some_and(|chapter| chapter.photos.contains(&id));
                    let (out, stays) = if theirs_here { (first, at) } else { (at, first) };
                    chapters[out].photos.remove(&id);
                    held.insert(id, stays);
                }
            }
        }
    }
    let text = known(agreed.and_then(|a| a.text.as_ref()), &ours.text, &theirs.text, text);
    let reports =
        known(agreed.and_then(|a| a.reports.as_ref()), &ours.reports, &theirs.reports, |a, o, t| reports(a, o, t));

    let none = BTreeSet::new();
    let loose = set(
        agreed.and_then(|a| a.loose.as_ref()).or(Some(&none)),
        ours.loose.as_ref().unwrap_or(&none),
        theirs.loose.as_ref().unwrap_or(&none),
    );
    let loose =
        some(loose.into_iter().filter(|id| !chapters.iter().any(|chapter| chapter.photos.contains(id))).collect());

    let no_covers = BTreeMap::new();
    let covers = known(agreed.and_then(|a| a.covers.as_ref()), &ours.covers, &theirs.covers, |a, o, t| {
        placed(a.or(Some(&no_covers)), o, t)
    });
    let order = known(agreed.and_then(|a| a.order.as_ref()), &ours.order, &theirs.order, placed);
    let placed = known(agreed.and_then(|a| a.placed.as_ref()), &ours.placed, &theirs.placed, placed);
    AlbumDoc {
        id: theirs.id.clone(),
        name: three(agreed.map(|a| &a.name), &ours.name, &theirs.name),
        kind,
        chapters,
        text,
        reports,
        loose,
        placed,
        order,
        covers,
    }
}

pub struct Held {
    pub home: HashMap<i64, String>,
    pub here: HashMap<String, i64>,

    pub found: HashSet<String>,
}

pub fn held(catalog: &Catalog) -> Result<Held, String> {
    let mut held = Held { home: HashMap::new(), here: HashMap::new(), found: HashSet::new() };
    for library in catalog.libraries()? {
        let Some(link) =
            catalog.library_setting(library.id, LINK).and_then(|json| serde_json::from_str::<Link>(&json).ok())
        else {
            continue;
        };

        let Ok(photos) = catalog.photos(library.id, &Filter::default()) else { continue };
        for photo in photos {
            let Ok(inside) = photo.path.strip_prefix(&library.path) else { continue };
            let Some(kept) = link.photos.get(&inside.to_string_lossy().replace('\\', "/")) else { continue };
            if !kept.id.is_empty() {
                held.home.insert(photo.id, kept.id.clone());
                held.here.insert(kept.id.clone(), photo.id);
            }
        }
    }
    Ok(held)
}

fn chapter_doc(chapter: &AlbumChapter) -> ChapterDoc {
    ChapterDoc {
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
    }
}

pub fn times_kept(doc: &ChapterDoc) -> Option<(i64, i64)> {
    match doc.times.as_deref() {
        Some([starts, ends]) => Some((*starts, *ends)),
        _ => None,
    }
}

fn chapter_kept(album: &str, doc: &ChapterDoc) -> AlbumChapter {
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
        times: times_kept(doc),
    }
}

pub fn local_doc(catalog: &Catalog, album: &str, id: &str, held: &Held) -> Result<AlbumDoc, String> {
    let name = catalog
        .albums()?
        .into_iter()
        .find(|(key, _)| key == album)
        .map(|(_, name)| name)
        .ok_or("There is no such album.")?;
    let mut chapters: Vec<ChapterDoc> = catalog.chapters(album)?.iter().map(chapter_doc).collect();
    for (photo, key) in catalog.chapter_of(album)? {
        if let (Some(home), Some(chapter)) =
            (held.home.get(&photo), chapters.iter_mut().find(|chapter| chapter.key == key))
        {
            chapter.photos.insert(home.clone());
        }
    }
    let (words, changed) = catalog.album_text_kept(album)?.unwrap_or_default();
    let reports = catalog.album_days(album)?.iter().map(day_doc).collect();
    let mut loose = BTreeSet::new();
    if !held.found.is_empty() {
        let in_chapters = catalog.chapter_of(album)?;
        for photo in catalog.photos_everywhere(&Filter { album: Some(album.to_string()), ..Filter::default() })? {
            match held.home.get(&photo.id) {
                Some(home) if held.found.contains(home) && !in_chapters.contains_key(&photo.id) => {
                    loose.insert(home.clone());
                }
                _ => {}
            }
        }
    }
    Ok(AlbumDoc {
        id: id.to_string(),
        name,
        kind: catalog.album_kind(album)?.name().to_string(),
        chapters,
        text: Some(TextDoc { text: words, changed }),
        reports: Some(reports),
        loose: some(loose),
        placed: Some(
            catalog
                .placed_of(album)?
                .into_iter()
                .filter_map(|(photo, day)| Some((held.home.get(&photo)?.clone(), day)))
                .collect(),
        ),
        order: Some(
            catalog
                .order_of(album)?
                .into_iter()
                .filter_map(|(photo, at)| Some((held.home.get(&photo)?.clone(), at)))
                .collect(),
        ),
        covers: Some(
            catalog
                .day_covers(album)?
                .into_iter()
                .filter_map(|(day, photo)| Some((day.to_string(), held.home.get(&photo)?.clone())))
                .collect(),
        ),
    })
}

fn within(doc: &AlbumDoc, held: &Held) -> AlbumDoc {
    let mut doc = doc.clone();
    for chapter in &mut doc.chapters {
        chapter.photos.retain(|id| held.here.contains_key(id));
    }
    doc.loose =
        doc.loose.take().and_then(|loose| some(loose.into_iter().filter(|id| held.found.contains(id)).collect()));
    if let Some(placed) = &mut doc.placed {
        placed.retain(|id, _| held.here.contains_key(id));
    }
    if let Some(order) = &mut doc.order {
        order.retain(|id, _| held.here.contains_key(id));
    }
    if let Some(covers) = &mut doc.covers {
        covers.retain(|_, id| held.here.contains_key(id));
    }
    doc
}

pub fn apply(catalog: &Catalog, album: &str, merged: &AlbumDoc, held: &Held) -> Result<(), String> {
    let now = local_doc(catalog, album, &merged.id, held)?;
    if now.name != merged.name && catalog.rename_album(album, &merged.name).is_ok() {
        rename_in_links(catalog, &now.name, Some(&merged.name))?;
    }
    if now.kind != merged.kind {
        catalog.put_album_kind(album, AlbumKind::named(&merged.kind).unwrap_or(AlbumKind::Album))?;
    }
    for gone in now.chapters.iter().filter(|have| !merged.chapters.iter().any(|chapter| chapter.key == have.key)) {
        catalog.remove_chapter(&gone.key)?;
    }
    for chapter in &merged.chapters {
        catalog.put_chapter(album, &chapter_kept(album, chapter))?;
    }
    catalog.order_chapters(album, &merged.chapters.iter().map(|chapter| chapter.key.clone()).collect::<Vec<_>>())?;

    let here =
        |ids: &BTreeSet<String>| -> Vec<i64> { ids.iter().filter_map(|id| held.here.get(id).copied()).collect() };
    for chapter in &merged.chapters {
        let before = now
            .chapters
            .iter()
            .find(|have| have.key == chapter.key)
            .map(|have| have.photos.clone())
            .unwrap_or_default();
        let out = here(&before.difference(&chapter.photos).cloned().collect());
        if !out.is_empty() {
            catalog.take_from_chapter(&chapter.key, &out)?;
        }
    }
    for chapter in &merged.chapters {
        let before = now
            .chapters
            .iter()
            .find(|have| have.key == chapter.key)
            .map(|have| have.photos.clone())
            .unwrap_or_default();
        let into = here(&chapter.photos.difference(&before).cloned().collect());
        if !into.is_empty() {

            let _ = catalog.put_in_chapter(album, Some(&chapter.key), &into);
        }
    }

    let none = BTreeSet::new();
    let (was, loose) = (now.loose.as_ref().unwrap_or(&none), merged.loose.as_ref().unwrap_or(&none));
    let chaptered = |id: &String| merged.chapters.iter().any(|chapter| chapter.photos.contains(id));
    let into = here(&loose.difference(was).cloned().collect());
    if !into.is_empty() {
        let _ = catalog.set_in_album(album, &into, true);
    }
    let out = here(&was.difference(loose).filter(|id| !chaptered(id)).cloned().collect());
    if !out.is_empty() {
        let _ = catalog.set_in_album(album, &out, false);
    }

    if let (Some(placed), Some(was)) = (&merged.placed, &now.placed) {
        let ids: BTreeSet<&String> = placed.keys().chain(was.keys()).collect();
        for id in ids.into_iter().filter(|id| placed.get(*id) != was.get(*id)) {
            if let Some(&photo) = held.here.get(id) {
                let _ = catalog.place_on_day(album, &[photo], placed.get(id).copied());
            }
        }
    }

    if let (Some(order), Some(was)) = (&merged.order, &now.order) {
        let changed: Vec<(i64, Option<i64>)> = order
            .keys()
            .chain(was.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|id| order.get(*id) != was.get(*id))
            .filter_map(|id| Some((*held.here.get(id)?, order.get(id).copied())))
            .collect();
        if !changed.is_empty() {
            let _ = catalog.put_back_order(album, &changed);
        }
    }

    if let (Some(covers), Some(was)) = (&merged.covers, &now.covers) {
        for (day, id) in placed_moves(Some(covers), Some(was)).unwrap_or_default() {
            let Ok(day) = day.parse() else { continue };
            let photo = match id {
                Some(id) => match held.here.get(&id) {
                    Some(&photo) => Some(photo),
                    None => continue,
                },
                None => None,
            };
            catalog.set_day_cover(album, day, photo)?;
        }
    }

    if let Some(text) = merged.text.as_ref().filter(|text| now.text.as_ref() != Some(*text)) {
        catalog.put_album_text(album, &text.text, text.changed)?;
    }
    if let Some(reports) = &merged.reports {
        let days: Vec<AlbumDay> = reports.iter().map(day_kept).collect();
        if catalog.album_days(album)? != days {
            catalog.put_album_days(album, &days)?;
        }
    }
    Ok(())
}

pub fn rename_in_links(catalog: &Catalog, old: &str, new: Option<&str>) -> Result<(), String> {
    for library in catalog.libraries()? {
        let Some(mut link) =
            catalog.library_setting(library.id, LINK).and_then(|json| serde_json::from_str::<Link>(&json).ok())
        else {
            continue;
        };
        let mut changed = false;
        for kept in link.photos.values_mut() {
            let Some(names) = kept.albums.as_mut() else { continue };
            let Some(at) = names.iter().position(|name| name.eq_ignore_ascii_case(old)) else { continue };
            match new {
                Some(new) => names[at] = new.to_string(),
                None => drop(names.remove(at)),
            }
            changed = true;
        }
        if changed {
            let json = serde_json::to_string(&link).map_err(|err| err.to_string())?;

            let _ = catalog.set_library_setting(library.id, LINK, Some(&json));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    pub method: &'static str,
    pub path: String,
    pub body: Option<String>,

    pub file: Option<PathBuf>,
}

pub const SENDS: usize = 10;

pub const LOOKUP: usize = 500;

pub const HASHES: usize = 100;

const REACHED: &str = "home.album_reach";

const STANDING: &str = "home.album_standing";

const UNREACHED: &str = "home.unreached";

const CLOCKS_AGREED: &str = "home.clocks";

pub fn unreached(catalog: &Catalog) -> bool {
    catalog.setting(UNREACHED).as_deref() == Some("1")
}

pub fn waiting(catalog: &Catalog, album: &str) -> usize {
    let reached: HashSet<i64> = catalog
        .setting(REACHED)
        .and_then(|json| serde_json::from_str::<HashMap<String, i64>>(&json).ok())
        .map(|reached| reached.into_values().collect())
        .unwrap_or_default();
    let Ok(photos) = catalog.photos_everywhere(&Filter { album: Some(album.to_string()), ..Filter::default() }) else {
        return 0;
    };
    let libraries = catalog.libraries().unwrap_or_default();
    let mut links: HashMap<i64, Option<(PathBuf, Link)>> = HashMap::new();
    let at_home = |photo: &crate::catalog::Photo, links: &mut HashMap<i64, Option<(PathBuf, Link)>>| {
        let library = crate::catalog::library_of(photo.id);
        let link = links.entry(library).or_insert_with(|| {
            let path = libraries.iter().find(|have| have.id == library)?.path.clone();
            Some((path, serde_json::from_str::<Link>(&catalog.library_setting(library, LINK)?).ok()?))
        });
        link.as_ref().is_some_and(|(path, link)| {
            photo
                .path
                .strip_prefix(path)
                .ok()
                .and_then(|inside| link.photos.get(&inside.to_string_lossy().replace('\\', "/")))
                .is_some_and(|kept| !kept.id.is_empty())
        })
    };
    photos.iter().filter(|photo| !reached.contains(&photo.id) && !at_home(photo, &mut links)).count()
}

struct Missing {
    photo: i64,
    path: PathBuf,
    mtime: i64,
    size: u64,
    hash: Option<String>,
}

#[derive(Deserialize)]
struct Hit {
    hash: String,
    #[serde(default)]
    id: Option<i64>,

    #[serde(default)]
    later: bool,

    #[serde(default)]
    also: Vec<i64>,

    #[serde(default)]
    stand_in: Option<i64>,
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    name: String,
    #[serde(default)]
    may_change: bool,
    #[serde(default)]
    digest: String,
}

#[derive(Deserialize, Default)]
struct Listing {
    #[serde(default)]
    albums: Vec<Listed>,
    #[serde(default)]
    gone: Vec<String>,

    #[serde(default)]
    clocks: Option<BTreeMap<String, i64>>,
}

#[derive(Deserialize)]
struct Fetched {
    #[serde(flatten)]
    doc: AlbumDoc,
    #[serde(default)]
    digest: String,

    #[serde(default)]
    taken: BTreeMap<String, i64>,

    #[serde(default)]
    hidden: Vec<String>,

    #[serde(default)]
    whose: BTreeMap<String, String>,
}

const MEMBERS: &str = "album-at-home:";

#[derive(Serialize, Deserialize, Default, PartialEq)]
struct Members {
    all: BTreeSet<String>,
    away: Vec<String>,

    #[serde(default)]
    taken: BTreeMap<String, i64>,
    #[serde(default)]
    chapter: BTreeMap<String, String>,
    #[serde(default)]
    placed: BTreeMap<String, i64>,
    #[serde(default)]
    hidden: Vec<String>,
    #[serde(default)]
    whose: BTreeMap<String, String>,

    #[serde(default)]
    shape: u32,
}

const SHAPE: u32 = 2;

fn members(catalog: &Catalog, album: &str) -> Option<Members> {
    catalog.setting(&format!("{MEMBERS}{album}")).and_then(|json| serde_json::from_str(&json).ok())
}

pub fn at_home(catalog: &Catalog, album: &str) -> Vec<String> {

    let paired = catalog.albums_at_home().is_ok_and(|all| all.iter().any(|(have, ..)| have == album));
    members(catalog, album).filter(|_| paired).map(|members| members.away).unwrap_or_default()
}

pub fn whose(catalog: &Catalog, album: &str) -> BTreeMap<String, String> {
    members(catalog, album).map(|members| members.whose).unwrap_or_default()
}

pub fn hidden(catalog: &Catalog, album: &str) -> usize {
    members(catalog, album).map_or(0, |members| members.hidden.len())
}

pub fn show(catalog: &Catalog, album: &str) -> Option<Call> {
    let members = members(catalog, album).filter(|members| !members.hidden.is_empty())?;
    let (_, id, ..) = catalog.albums_at_home().ok()?.into_iter().find(|(have, ..)| have == album)?;
    Some(Call {
        method: "PUT",
        path: format!("sync/albums/{id}/shown"),
        body: Some(serde_json::json!({ "ids": members.hidden }).to_string()),
        ..Call::default()
    })
}

pub fn showed(catalog: &Catalog, album: &str, status: u16) -> Result<(), String> {
    let Some(mut kept) = members(catalog, album).filter(|_| ok(status)) else { return Ok(()) };
    kept.hidden.clear();
    catalog.set_setting(&format!("{MEMBERS}{album}"), &serde_json::to_string(&kept).map_err(|err| err.to_string())?)
}

pub fn at_home_undated(catalog: &Catalog, album: &str) -> Vec<String> {
    let dated: HashSet<String> = away(catalog, album).iter().map(|away| away.id.to_string()).collect();
    at_home(catalog, album).into_iter().filter(|id| !dated.contains(id)).collect()
}

pub struct Away {

    pub id: i64,
    pub taken: i64,
    pub chapter: Option<String>,
    pub placed: Option<i64>,
}

pub fn away(catalog: &Catalog, album: &str) -> Vec<Away> {
    let Some(members) = members(catalog, album) else { return Vec::new() };
    at_home(catalog, album)
        .iter()
        .filter_map(|id| {
            Some(Away {
                id: id.parse().ok()?,
                taken: *members.taken.get(id)?,
                chapter: members.chapter.get(id).cloned(),
                placed: members.placed.get(id).copied(),
            })
        })
        .collect()
}

enum Waiting {

    Doc { id: String, album: Option<String> },

    Put { album: String, id: String, merged: AlbumDoc },

    Delete { album: String },

    Clocks { merged: BTreeMap<String, i64> },
}

#[derive(Debug, Default, PartialEq)]
pub struct Done {
    pub came: usize,
    pub went: usize,

    pub before: bool,

    pub more: bool,
}

pub struct Round {
    listing: Listing,
    waiting: Vec<Waiting>,
    held: Held,
    done: Done,

    open: bool,
    missing: Vec<Missing>,

    sending: Vec<i64>,

    looked: bool,

    fresh: HashSet<String>,
    reached: HashMap<String, i64>,

    only: Option<String>,

    originals: bool,

    stand_ins: Vec<(PathBuf, PathBuf)>,

    standing: HashSet<String>,
    standing_sent: HashSet<i64>,
}

pub const STAND_IN_EDGE: u32 = 1024;

fn ok(status: u16) -> bool {
    (200..300).contains(&status)
}

impl Round {

    pub fn begin(catalog: &Catalog) -> Result<(Round, Call), String> {
        let mut round = Round {
            listing: Listing::default(),
            waiting: Vec::new(),
            held: held(catalog)?,
            done: Done::default(),
            open: false,
            missing: Vec::new(),
            sending: Vec::new(),
            looked: false,
            reached: HashMap::new(),
            fresh: HashSet::new(),
            only: None,
            originals: true,
            stand_ins: Vec::new(),
            standing: catalog.setting(STANDING).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default(),
            standing_sent: HashSet::new(),
        };
        round.originals_hold(catalog);
        Ok((round, Call { method: "GET", path: "sync/albums".into(), ..Call::default() }))
    }

    pub fn one(catalog: &Catalog, album: &str) -> Result<Option<(Round, Call)>, String> {
        let Some((_, id, ..)) = Self::paired(catalog)?.into_iter().find(|(have, ..)| have == album) else {
            return Ok(None);
        };
        let (mut round, _) = Self::begin(catalog)?;
        round.open = true;
        round.only = Some(album.to_string());

        let name =
            catalog.albums()?.into_iter().find(|(key, _)| key == album).map(|(_, name)| name).unwrap_or_default();
        round.listing.albums.push(Listed { id: id.clone(), name, may_change: true, digest: String::new() });
        round.waiting.push(Waiting::Doc { id: id.clone(), album: Some(album.to_string()) });
        Ok(Some((round, Call { method: "GET", path: format!("sync/albums/{id}"), ..Call::default() })))
    }

    fn paired(catalog: &Catalog) -> Result<Vec<(String, String, Option<AlbumDoc>, String)>, String> {
        Ok(catalog
            .albums_at_home()?
            .into_iter()
            .map(|(album, id, agreed, digest)| {
                (album, id, agreed.and_then(|json| serde_json::from_str(&json).ok()), digest.unwrap_or_default())
            })
            .collect())
    }

    pub fn listed(&mut self, catalog: &Catalog, status: u16, body: &str) -> Result<Vec<Call>, String> {
        if unreached(catalog) != (status == 0) {
            catalog.set_setting(UNREACHED, if status == 0 { "1" } else { "0" })?;
            self.done.came += 1;
        }
        if !ok(status) {
            self.done.before = matches!(status, 404 | 405);
            return Ok(Vec::new());
        }
        self.listing = serde_json::from_str(body).map_err(|err| err.to_string())?;
        self.open = true;
        let paired = Self::paired(catalog)?;
        let here = catalog.albums()?;
        for listed in &self.listing.albums {
            let pair =
                paired.iter().find(|(album, id, ..)| id == &listed.id && here.iter().any(|(key, _)| key == album));
            match pair {

                Some((album, _, Some(_), digest))
                    if digest == &listed.digest
                        && !digest.is_empty()
                        && members(catalog, album).is_some_and(|kept| kept.shape == SHAPE) => {}
                Some((album, ..)) => {
                    self.waiting.push(Waiting::Doc { id: listed.id.clone(), album: Some(album.clone()) })
                }
                None if paired.iter().any(|(_, id, ..)| id == &listed.id) => {}
                None => {

                    let same = here.iter().find(|(key, name)| {
                        name.eq_ignore_ascii_case(&listed.name) && !paired.iter().any(|(album, ..)| album == key)
                    });
                    self.waiting.push(Waiting::Doc { id: listed.id.clone(), album: same.map(|(key, _)| key.clone()) });
                }
            }
        }
        Ok(self
            .waiting
            .iter()
            .filter_map(|waiting| match waiting {
                Waiting::Doc { id, .. } => {
                    Some(Call { method: "GET", path: format!("sync/albums/{id}"), ..Call::default() })
                }
                _ => None,
            })
            .collect())
    }

    pub fn to_hash(&mut self, catalog: &Catalog) -> Result<Vec<PathBuf>, String> {
        self.missing.clear();
        if !self.open {
            return Ok(Vec::new());
        }
        let linked: HashSet<i64> = catalog
            .libraries()?
            .iter()
            .filter(|library| catalog.has_library_setting(library.id, LINK))
            .map(|library| library.id)
            .collect();

        let only_look: HashSet<String> = Self::paired(catalog)?
            .into_iter()
            .filter(|(_, id, ..)| self.listing.albums.iter().any(|listed| &listed.id == id && !listed.may_change))
            .map(|(album, ..)| album)
            .collect();
        self.reached = catalog.setting(REACHED).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
        let known = catalog.hashes();
        let mut seen = HashSet::new();
        for (album, _) in catalog.albums()?.into_iter().filter(|(album, _)| !only_look.contains(album)) {
            for photo in catalog.photos_everywhere(&Filter { album: Some(album), ..Filter::default() })? {
                if linked.contains(&crate::catalog::library_of(photo.id)) || !seen.insert(photo.id) {
                    continue;
                }
                let Ok(size) = std::fs::metadata(&photo.path).map(|meta| meta.len()) else { continue };
                let path = photo.path.to_string_lossy().into_owned();
                let hash = known
                    .get(&path)
                    .filter(|(mtime, was, _)| *mtime == photo.mtime && *was == size)
                    .map(|(.., hash)| hash.clone());
                if hash.is_none() && self.missing.iter().filter(|missing| missing.hash.is_none()).count() >= HASHES {
                    self.done.more = true;
                    continue;
                }
                self.missing.push(Missing { photo: photo.id, path: photo.path, mtime: photo.mtime, size, hash });
            }
        }
        Ok(self.missing.iter().filter(|missing| missing.hash.is_none()).map(|missing| missing.path.clone()).collect())
    }

    pub fn lookup(&mut self, catalog: &Catalog, hashes: &[Option<String>]) -> Result<Vec<Call>, String> {
        let mut made = hashes.iter();
        for missing in self.missing.iter_mut().filter(|missing| missing.hash.is_none()) {
            missing.hash = made.next().cloned().flatten();
            if let Some(hash) = &missing.hash {
                catalog.note_hash(&missing.path.to_string_lossy(), missing.mtime, missing.size, hash);
            }
        }
        self.missing.retain(|missing| missing.hash.is_some());
        Ok(self
            .missing
            .chunks(LOOKUP)
            .map(|chunk| {
                let files: Vec<serde_json::Value> = chunk
                    .iter()
                    .map(|missing| serde_json::json!({ "hash": missing.hash, "size": missing.size }))
                    .collect();
                Call {
                    method: "POST",
                    path: "photos/lookup".into(),
                    body: Some(serde_json::json!({ "files": files }).to_string()),
                    ..Call::default()
                }
            })
            .collect())
    }

    pub fn looked_up(&mut self, answers: &[(u16, String)]) -> Result<Vec<Call>, String> {
        let missing = std::mem::take(&mut self.missing);
        if missing.is_empty()
            || answers.len() != missing.chunks(LOOKUP).count()
            || !answers.iter().all(|(status, _)| ok(*status))
        {
            return Ok(Vec::new());
        }
        let mut hits: Vec<Hit> = Vec::new();
        for (_, body) in answers {
            hits.extend(serde_json::from_str::<Vec<Hit>>(body).map_err(|err| err.to_string())?);
        }
        self.looked = true;

        let found: HashMap<&str, i64> = hits
            .iter()
            .filter_map(|hit| {
                let id = hit.id?;
                let held = hit.also.iter().copied().find(|other| self.held.here.contains_key(&other.to_string()));
                Some((hit.hash.as_str(), held.unwrap_or(id)))
            })
            .collect();
        let later: HashSet<&str> = hits.iter().filter(|hit| hit.later).map(|hit| hit.hash.as_str()).collect();
        let standing: HashMap<&str, i64> =
            hits.iter().filter_map(|hit| Some((hit.hash.as_str(), hit.stand_in?))).collect();
        self.standing = standing.values().map(i64::to_string).collect();
        let mut calls = Vec::new();
        let mut going = HashSet::new();
        for missing in missing {
            let hash = missing.hash.as_deref().unwrap_or_default();
            if let Some(id) = found.get(hash) {
                self.hold(missing.photo, id.to_string());
                continue;
            }

            let stand_in = standing.get(hash).copied();
            if let Some(id) = stand_in {
                self.hold(missing.photo, id.to_string());
                self.stand_in_here(missing.photo, &id.to_string());
                if !self.originals {
                    continue;
                }
            }
            if later.contains(hash) {
                self.done.more = true;
                continue;
            }
            let Some(name) = missing.path.file_name().map(|name| name.to_string_lossy().into_owned()) else { continue };
            if calls.len() >= SENDS {
                self.done.more = true;
            } else if !going.insert(hash.to_string()) {
                continue;
            } else if self.originals {
                self.sending.push(missing.photo);
                calls.push(Call {
                    method: "PUT",
                    path: format!("send/{}", crate::home::escaped(&name)),
                    file: Some(missing.path),
                    ..Call::default()
                });
            } else if stand_in.is_none() {

                let stem = Path::new(&name).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or(name);
                let made = std::env::temp_dir().join("numa-stand-ins").join(format!("{hash}.jpg"));
                self.stand_ins.push((missing.path, made.clone()));
                self.standing_sent.insert(missing.photo);
                self.sending.push(missing.photo);
                calls.push(Call {
                    method: "PUT",
                    path: format!("send/{}.jpg?stand_in={hash}", crate::home::escaped(&stem)),
                    file: Some(made),
                    ..Call::default()
                });
                self.done.more = true;
            }
        }
        Ok(calls)
    }

    fn originals_hold(&mut self, catalog: &Catalog) {
        let reached: HashMap<String, i64> =
            catalog.setting(REACHED).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
        for id in self.standing.clone() {
            if let Some(&photo) = reached.get(&id) {
                self.stand_in_here(photo, &id);
            }
        }
    }

    fn stand_in_here(&mut self, photo: i64, id: &str) {
        self.held.here.insert(id.to_string(), photo);
        self.held.home.insert(photo, id.to_string());
    }

    pub fn originals(&mut self, may: bool) {
        self.originals = may;
    }

    pub fn stand_ins(&self) -> Vec<(PathBuf, PathBuf)> {
        self.stand_ins.clone()
    }

    pub fn sent(&mut self, answers: &[(u16, String)]) {
        for (_, made) in std::mem::take(&mut self.stand_ins) {
            let _ = std::fs::remove_file(made);
        }
        for (photo, (status, body)) in std::mem::take(&mut self.sending).into_iter().zip(answers) {
            let id = serde_json::from_str::<serde_json::Value>(body).ok().and_then(|said| said["id"].as_i64());
            if let (true, Some(id)) = (ok(*status), id) {
                self.fresh.insert(id.to_string());
                self.hold(photo, id.to_string());
                if self.standing_sent.contains(&photo) {
                    self.standing.insert(id.to_string());
                    self.stand_in_here(photo, &id.to_string());
                }
            }
        }
    }

    fn one_each(&self, catalog: &Catalog, album: &str) -> Result<bool, String> {
        let reached: HashMap<i64, &String> = self.reached.iter().map(|(id, photo)| (*photo, id)).collect();
        let home_of = |photo: i64| self.held.home.get(&photo).or_else(|| reached.get(&photo).copied()).cloned();
        let mut by_home: HashMap<String, Vec<i64>> = HashMap::new();
        for photo in catalog.photos_everywhere(&Filter { album: Some(album.to_string()), ..Filter::default() })? {
            if let Some(id) = home_of(photo.id) {
                by_home.entry(id).or_default().push(photo.id);
            }
        }
        let mut extra = Vec::new();
        for (id, mut photos) in by_home.into_iter().filter(|(_, photos)| photos.len() > 1) {
            let synced = self.held.here.get(&id).copied().filter(|kept| photos.contains(kept));

            let keep = match (synced, self.standing.contains(&id)) {
                (Some(synced), true) => photos.iter().copied().find(|photo| *photo != synced).unwrap_or(synced),
                (synced, _) => synced.unwrap_or(photos[0]),
            };
            photos.retain(|photo| *photo != keep);
            extra.extend(photos);
        }
        if !extra.is_empty() {
            catalog.set_in_album(album, &extra, false)?;
        }
        Ok(!extra.is_empty())
    }

    fn hold(&mut self, photo: i64, id: String) {
        self.held.home.entry(photo).or_insert_with(|| id.clone());
        self.held.here.entry(id.clone()).or_insert(photo);
        self.reached.insert(id.clone(), photo);
        self.held.found.insert(id);
    }

    fn left(&mut self, catalog: &Catalog) -> Result<(), String> {
        if !self.looked {
            return Ok(());
        }

        catalog.set_setting(REACHED, &serde_json::to_string(&self.reached).map_err(|err| err.to_string())?)?;
        catalog.set_setting(STANDING, &serde_json::to_string(&self.standing).map_err(|err| err.to_string())?)?;
        let names: HashMap<String, String> = catalog.albums()?.into_iter().collect();
        for (album, _, agreed, _) in Self::paired(catalog)? {
            let Some(agreed) = agreed else { continue };
            let ids =
                agreed.chapters.iter().flat_map(|chapter| chapter.photos.iter()).chain(agreed.loose.iter().flatten());
            for id in ids {
                let Some(photo) = self.reached.get(id).filter(|_| !self.held.here.contains_key(id)) else { continue };
                if catalog.is_offline(crate::catalog::library_of(*photo)) {
                    continue;
                }
                let Ok(of) = catalog.albums_of(&[*photo]) else { continue };
                let name = names.get(&album);
                if !of.get(photo).is_some_and(|names| names.iter().any(|have| Some(have) == name)) {
                    self.held.found.insert(id.clone());
                }
            }
        }
        Ok(())
    }

    fn settle(
        &mut self,
        catalog: &Catalog,
        album: &str,
        agreed: Option<&AlbumDoc>,
        theirs: &AlbumDoc,
        digest: &str,
        may_change: bool,
    ) -> Result<Option<Call>, String> {
        let theirs_held = within(theirs, &self.held);
        let mut agreed_held = agreed.map(|agreed| within(agreed, &self.held));

        for doc in agreed_held.iter_mut() {
            for chapter in &mut doc.chapters {
                chapter.photos.retain(|id| !self.fresh.contains(id));
            }
            doc.loose = doc
                .loose
                .take()
                .and_then(|loose| some(loose.into_iter().filter(|id| !self.fresh.contains(id)).collect()));
        }

        if agreed.is_none() {
            let here = catalog.chapters(album)?;
            for chapter in &here {
                let same: Vec<&ChapterDoc> =
                    theirs.chapters.iter().filter(|one| one.name.eq_ignore_ascii_case(&chapter.name)).collect();
                let twice_here = here.iter().filter(|have| have.name.eq_ignore_ascii_case(&chapter.name)).count() > 1;
                if let ([one], false) = (&same[..], twice_here) {
                    if one.key != chapter.key && !catalog.chapters(album)?.iter().any(|have| have.key == one.key) {
                        catalog.rekey_chapter(&chapter.key, &one.key)?;
                    }
                }
            }
        }
        let ours = local_doc(catalog, album, &theirs.id, &self.held)?;
        let merged = merge(agreed_held.as_ref(), &ours, &theirs_held);
        if merged != ours {
            apply(catalog, album, &merged, &self.held)?;
            self.done.came += 1;
        }

        let now = local_doc(catalog, album, &theirs.id, &self.held)?;
        if now == theirs_held || !may_change {
            let kept = if now == theirs_held {
                Some(serde_json::to_string(&now).map_err(|err| err.to_string())?)
            } else {
                agreed.and_then(|agreed| serde_json::to_string(agreed).ok())
            };
            catalog.pair_album(album, &theirs.id, kept.as_deref(), Some(digest))?;
            return Ok(None);
        }

        catalog.pair_album(
            album,
            &theirs.id,
            agreed.and_then(|agreed| serde_json::to_string(agreed).ok()).as_deref(),
            None,
        )?;
        let body = up(&now, &theirs_held, Some(digest));
        self.waiting.push(Waiting::Put { album: album.to_string(), id: theirs.id.clone(), merged: now });
        Ok(Some(Call {
            method: "PUT",
            path: format!("sync/albums/{}", theirs.id),
            body: Some(body),
            ..Call::default()
        }))
    }

    pub fn fetched(&mut self, catalog: &Catalog, answers: &[(u16, String)]) -> Result<Vec<Call>, String> {
        if !self.open {
            return Ok(Vec::new());
        }
        self.left(catalog)?;
        let only = self.only.clone();
        let other = |album: &str| only.as_deref().is_some_and(|only| only != album);
        for (album, ..) in Self::paired(catalog)? {
            if other(&album) {
                continue;
            }
            if self.one_each(catalog, &album)? {
                self.done.came += 1;
            }
        }
        let asked: Vec<Waiting> = std::mem::take(&mut self.waiting);
        let mut calls: Vec<Call> = self.clocks(catalog)?.into_iter().collect();
        let mut settled: HashSet<String> = HashSet::new();
        let may = |listing: &Listing, id: &str| {
            listing.albums.iter().find(|listed| listed.id == id).is_some_and(|listed| listed.may_change)
        };
        for (waiting, (status, body)) in asked.iter().zip(answers) {
            let Waiting::Doc { id, album } = waiting else { continue };
            let Some(fetched) = ok(*status).then(|| serde_json::from_str::<Fetched>(body).ok()).flatten() else {
                continue;
            };
            let agreed = Self::paired(catalog)?
                .into_iter()
                .find(|(_, have, ..)| have == id)
                .and_then(|(_, _, agreed, _)| agreed);
            let album = match album {
                Some(album) => album.clone(),

                None => match catalog.create_album_keyed(id, &fetched.doc.name)? {
                    true => id.clone(),
                    false => continue,
                },
            };
            settled.insert(album.clone());

            let all = fetched
                .doc
                .chapters
                .iter()
                .flat_map(|chapter| chapter.photos.iter())
                .chain(fetched.doc.loose.iter().flatten())
                .cloned()
                .collect();
            let away = members(catalog, &album).map(|members| members.away).unwrap_or_default();
            let chapter = fetched
                .doc
                .chapters
                .iter()
                .flat_map(|chapter| chapter.photos.iter().map(|id| (id.clone(), chapter.key.clone())))
                .collect();
            let placed = fetched.doc.placed.clone().unwrap_or_default();
            let kept = Members {
                all,
                away,
                taken: fetched.taken.clone(),
                chapter,
                placed,
                hidden: fetched.hidden.clone(),
                whose: fetched.whose.clone(),
                shape: SHAPE,
            };

            if members(catalog, &album).is_some_and(|was| was != kept) {
                self.done.came += 1;
            }
            catalog.set_setting(
                &format!("{MEMBERS}{album}"),
                &serde_json::to_string(&kept).map_err(|err| err.to_string())?,
            )?;
            let may_change = may(&self.listing, id);
            calls.extend(self.settle(catalog, &album, agreed.as_ref(), &fetched.doc, &fetched.digest, may_change)?);
        }
        let here = catalog.albums()?;
        for (album, id, agreed, digest) in Self::paired(catalog)? {
            if settled.contains(&album) || other(&album) {
                continue;
            }
            let listed = self.listing.albums.iter().find(|listed| listed.id == id);
            let exists = here.iter().any(|(key, _)| key == &album);
            match (exists, listed, agreed) {

                (false, Some(listed), _) if listed.digest == digest && listed.may_change => {
                    self.waiting.push(Waiting::Delete { album: album.clone() });
                    calls.push(Call { method: "DELETE", path: format!("albums/{id}"), ..Call::default() });
                }
                (false, ..) => catalog.unpair_album(&album)?,

                (true, None, Some(agreed)) if self.listing.gone.contains(&id) => {
                    let unchanged = local_doc(catalog, &album, &id, &self.held)? == within(&agreed, &self.held);
                    catalog.unpair_album(&album)?;
                    if unchanged {
                        rename_in_links(catalog, &agreed.name, None)?;
                        catalog.delete_album(&album)?;
                        self.done.came += 1;
                    }
                }

                (true, Some(listed), Some(agreed)) => {
                    let (digest, may_change) = (listed.digest.clone(), listed.may_change);
                    calls.extend(self.settle(catalog, &album, Some(&agreed), &agreed, &digest, may_change)?);
                }
                _ => {}
            }
        }
        if only.is_some() {
            return Ok(calls);
        }
        self.done.came += self.away(catalog)?;

        let paired: HashSet<String> = Self::paired(catalog)?.into_iter().map(|(album, ..)| album).collect();

        let here = catalog.albums()?;
        for (album, _) in here.iter().filter(|(key, _)| !paired.contains(key)) {
            let photos = catalog.photos_everywhere(&Filter { album: Some(album.clone()), ..Filter::default() })?;

            if !photos.is_empty()
                && !photos.iter().any(|photo| self.held.home.contains_key(&photo.id))
                && catalog.album_kind(album)? != AlbumKind::Trip
            {
                continue;
            }
            let ours = local_doc(catalog, album, album, &self.held)?;
            let nothing =
                AlbumDoc { id: album.clone(), name: ours.name.clone(), kind: "album".into(), ..AlbumDoc::default() };
            let body = up(&ours, &nothing, None);
            self.waiting.push(Waiting::Put { album: album.clone(), id: album.clone(), merged: ours });
            calls.push(Call {
                method: "PUT",
                path: format!("sync/albums/{album}"),
                body: Some(body),
                ..Call::default()
            });
        }
        Ok(calls)
    }

    fn clocks(&mut self, catalog: &Catalog) -> Result<Option<Call>, String> {
        let Some(theirs) = self.listing.clocks.clone() else { return Ok(None) };
        let agreed: Option<BTreeMap<String, i64>> =
            catalog.setting(CLOCKS_AGREED).and_then(|json| serde_json::from_str(&json).ok());
        let ours = catalog.camera_clocks()?;

        let merged = placed(Some(agreed.as_ref().unwrap_or(&BTreeMap::new())), &ours, &theirs);
        for camera in merged.keys().chain(ours.keys()).collect::<BTreeSet<_>>() {
            if merged.get(camera) == ours.get(camera) {
                continue;
            }
            let clock = match merged.get(camera) {
                Some(&seconds) => Some(Clock { seconds, applied: true }),
                None => catalog.camera_clock(camera).map(|clock| Clock { applied: false, ..clock }),
            };
            catalog.set_camera_clock(camera, clock)?;
            self.done.came += 1;
        }
        if merged == theirs {
            catalog.set_setting(CLOCKS_AGREED, &serde_json::to_string(&merged).map_err(|err| err.to_string())?)?;
            return Ok(None);
        }
        let body = serde_json::json!(placed_moves(Some(&merged), Some(&theirs))).to_string();
        self.waiting.push(Waiting::Clocks { merged });
        Ok(Some(Call { method: "PUT", path: "sync/clocks".into(), body: Some(body), ..Call::default() }))
    }

    fn away(&self, catalog: &Catalog) -> Result<usize, String> {
        let mut changed = 0;
        for (album, ..) in Self::paired(catalog)? {
            let Some(mut kept) = members(catalog, &album) else { continue };
            let mut away: Vec<String> =
                kept.all.iter().filter(|id| !self.held.here.contains_key(*id)).cloned().collect();
            away.sort_by_key(|id| (id.parse::<i64>().unwrap_or(i64::MAX), id.clone()));
            if away != kept.away {
                changed += 1;
                kept.away = away;
                catalog.set_setting(
                    &format!("{MEMBERS}{album}"),
                    &serde_json::to_string(&kept).map_err(|err| err.to_string())?,
                )?;
            }
        }
        Ok(changed)
    }

    pub fn answered(mut self, catalog: &Catalog, answers: &[(u16, String)]) -> Result<Done, String> {
        for (waiting, (status, body)) in self.waiting.iter().zip(answers) {
            match waiting {
                Waiting::Put { album, id, merged } if ok(*status) => {
                    let digest = serde_json::from_str::<serde_json::Value>(body)
                        .ok()
                        .and_then(|said| said["digest"].as_str().map(str::to_string));
                    let agreed = serde_json::to_string(merged).map_err(|err| err.to_string())?;
                    catalog.pair_album(album, id, Some(&agreed), digest.as_deref())?;
                    self.done.went += 1;
                }
                Waiting::Clocks { merged } if ok(*status) => {
                    catalog
                        .set_setting(CLOCKS_AGREED, &serde_json::to_string(merged).map_err(|err| err.to_string())?)?;
                }

                Waiting::Delete { album } if ok(*status) || *status == 404 => {
                    catalog.unpair_album(album)?;
                    self.done.went += 1;
                }
                _ => {}
            }
        }
        Ok(self.done)
    }
}

fn up(now: &AlbumDoc, theirs: &AlbumDoc, base: Option<&str>) -> String {
    let chapters: Vec<serde_json::Value> = now
        .chapters
        .iter()
        .map(|chapter| {
            let before = theirs.chapters.iter().find(|have| have.key == chapter.key).map(|have| have.photos.clone()).unwrap_or_default();
            let (into, out): (Vec<&String>, Vec<&String>) = (chapter.photos.difference(&before).collect(), before.difference(&chapter.photos).collect());
            serde_json::json!({ "key": chapter.key, "name": chapter.name, "words": chapter.words, "place": chapter.place, "days": chapter.days, "in": into, "out": out })
        })
        .collect();
    let mut said = serde_json::json!({ "base": base, "name": now.name, "kind": now.kind, "chapters": chapters, "text": now.text, "reports": now.reports });
    let none = BTreeSet::new();
    let (loose, before) = (now.loose.as_ref().unwrap_or(&none), theirs.loose.as_ref().unwrap_or(&none));
    let (into, out): (Vec<&String>, Vec<&String>) =
        (loose.difference(before).collect(), before.difference(loose).collect());
    if !into.is_empty() || !out.is_empty() {
        said["loose"] = serde_json::json!({ "in": into, "out": out });
    }
    if let Some(moves) = placed_moves(now.placed.as_ref(), theirs.placed.as_ref()) {
        said["placed"] = serde_json::json!(moves);
    }
    if let Some(moves) = placed_moves(now.order.as_ref(), theirs.order.as_ref()) {
        said["order"] = serde_json::json!(moves);
    }
    if let Some(moves) = placed_moves(now.covers.as_ref(), theirs.covers.as_ref()) {
        said["covers"] = serde_json::json!(moves);
    }
    said.to_string()
}

#[derive(Deserialize)]
pub struct Sent {
    #[serde(default)]
    pub base: Option<String>,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub chapters: Vec<SentChapter>,

    #[serde(default)]
    pub text: Option<TextDoc>,
    #[serde(default)]
    pub reports: Option<Vec<DayDoc>>,

    #[serde(default)]
    pub loose: Option<Moves>,

    #[serde(default)]
    pub placed: Option<BTreeMap<String, Option<i64>>>,

    #[serde(default)]
    pub order: Option<BTreeMap<String, Option<i64>>>,

    #[serde(default)]
    pub covers: Option<BTreeMap<i64, Option<String>>>,
}

#[derive(Deserialize, Default)]
pub struct Moves {
    #[serde(default, rename = "in")]
    pub into: Vec<String>,
    #[serde(default)]
    pub out: Vec<String>,
}

pub fn hash_files(paths: &[PathBuf]) -> Vec<Option<String>> {
    paths.iter().map(|path| crate::offload::hash_file(path).ok().map(crate::offload::hex)).collect()
}

pub fn make_stand_ins(pairs: &[(PathBuf, PathBuf)]) -> Vec<bool> {
    pairs
        .iter()
        .map(|(from, to)| {
            let image = if crate::raw::is_raw(from) { crate::raw::preview(from).ok() } else { image::open(from).ok() };
            let Some(image) = image else { return false };
            let small = image.thumbnail(STAND_IN_EDGE, STAND_IN_EDGE).to_rgb8();
            let mut jpeg = std::io::Cursor::new(Vec::new());
            if small.write_to(&mut jpeg, image::ImageFormat::Jpeg).is_err() {
                return false;
            }
            let jpeg = crate::export::upright_with_exif(jpeg.into_inner(), from);
            to.parent().is_some_and(|dir| std::fs::create_dir_all(dir).is_ok()) && std::fs::write(to, jpeg).is_ok()
        })
        .collect()
}

#[derive(Deserialize)]
pub struct SentChapter {
    #[serde(flatten)]
    pub chapter: ChapterDoc,
    #[serde(default, rename = "in")]
    pub into: Vec<String>,
    #[serde(default)]
    pub out: Vec<String>,
}

pub fn digest(doc: &AlbumDoc) -> String {
    let ordered: BTreeMap<&str, serde_json::Value> =
        [("doc", serde_json::to_value(doc).unwrap_or_default())].into_iter().collect();
    crate::home::sync::digest(Some(&serde_json::to_string(&ordered).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::CHAPTER_WORDS_LIMIT;

    fn chapter(key: &str, name: &str, words: &str, photos: &[&str]) -> ChapterDoc {
        ChapterDoc {
            key: key.into(),
            name: name.into(),
            words: words.into(),
            place: None,
            days: None,
            times: None,
            photos: photos.iter().map(|id| id.to_string()).collect(),
        }
    }

    fn album(name: &str, kind: &str, chapters: Vec<ChapterDoc>) -> AlbumDoc {
        AlbumDoc { id: "h1".into(), name: name.into(), kind: kind.into(), chapters, ..AlbumDoc::default() }
    }

    fn day(chapter: &str, day: i64, text: &str, changed: i64) -> DayDoc {
        DayDoc { chapter: chapter.into(), day, text: text.into(), changed }
    }

    fn with(text: Option<(&str, i64)>, days: Option<Vec<DayDoc>>) -> AlbumDoc {
        AlbumDoc {
            text: text.map(|(text, changed)| TextDoc { text: text.into(), changed }),
            reports: days,
            ..album("J", "trip", vec![])
        }
    }

    #[test]
    fn a_photographs_day_goes_three_ways_and_a_side_from_before_takes_none_away() {
        let on = |pairs: &[(&str, i64)]| -> AlbumDoc {
            AlbumDoc {
                placed: Some(pairs.iter().map(|(id, day)| (id.to_string(), *day)).collect()),
                ..album("J", "trip", vec![])
            }
        };
        let agreed = on(&[("1", 10), ("2", 11)]);

        let (ours, theirs) = (on(&[("1", 12), ("2", 11), ("3", 5)]), on(&[("1", 10)]));
        assert_eq!(merge(Some(&agreed), &ours, &theirs).placed, on(&[("1", 12), ("3", 5)]).placed);
        let before = album("J", "trip", vec![]);
        assert_eq!(
            merge(Some(&agreed), &ours, &before).placed,
            ours.placed,
            "a Numa from before says nothing, and takes nothing away"
        );
        let fetched: Fetched = serde_json::from_str(&serde_json::to_string(&ours).unwrap()).unwrap();
        assert_eq!(fetched.doc.covers, ours.covers, "through Fetched's flatten");
        let merged = merge(Some(&agreed), &ours, &theirs);
        let said: serde_json::Value = serde_json::from_str(&up(&merged, &theirs, None)).unwrap();
        assert_eq!(said["placed"], serde_json::json!({ "1": 12, "3": 5 }));
        let said: serde_json::Value = serde_json::from_str(&up(&theirs, &ours, None)).unwrap();
        assert_eq!(said["placed"], serde_json::json!({ "1": 10, "2": null, "3": null }), "null: back on its own date");
        assert!(serde_json::from_str::<serde_json::Value>(&up(&theirs, &theirs, None))
            .unwrap()
            .get("placed")
            .is_none());
    }

    #[test]
    fn a_days_order_goes_three_ways() {
        let doc = |order: &[(&str, i64)]| -> AlbumDoc {
            AlbumDoc {
                order: Some(order.iter().map(|(id, at)| (id.to_string(), *at)).collect()),
                ..album("J", "trip", vec![])
            }
        };
        let agreed = doc(&[("1", 0), ("2", 1)]);

        let ours = doc(&[("1", 1), ("2", 0)]);
        let theirs = doc(&[]);
        assert_eq!(merge(Some(&agreed), &ours, &theirs).order, doc(&[]).order, "both changed: Numa Home's");
        let said: serde_json::Value = serde_json::from_str(&up(&ours, &theirs, None)).unwrap();
        assert_eq!(said["order"], serde_json::json!({ "1": 1, "2": 0 }));
    }

    #[test]
    fn a_days_cover_goes_three_ways_and_a_side_from_before_takes_none_away() {
        let on = |pairs: &[(i64, &str)]| -> AlbumDoc {
            AlbumDoc {
                covers: Some(pairs.iter().map(|(day, id)| (day.to_string(), id.to_string())).collect()),
                ..album("J", "trip", vec![])
            }
        };
        let agreed = on(&[(10, "1"), (11, "2")]);

        let (ours, theirs) = (on(&[(10, "3"), (11, "2"), (12, "4")]), on(&[(10, "1")]));
        assert_eq!(merge(Some(&agreed), &ours, &theirs).covers, on(&[(10, "3"), (12, "4")]).covers);
        let before = album("J", "trip", vec![]);
        assert_eq!(merge(Some(&agreed), &ours, &before).covers, ours.covers, "a Home from before takes none away");
        assert_eq!(
            merge(Some(&before), &on(&[(5, "9")]), &on(&[])).covers,
            on(&[(5, "9")]).covers,
            "agreed before covers: one chosen here since stays"
        );
        let merged = merge(Some(&agreed), &ours, &theirs);
        let said: serde_json::Value = serde_json::from_str(&up(&merged, &theirs, None)).unwrap();
        assert_eq!(said["covers"], serde_json::json!({ "10": "3", "12": "4" }));
        let sent: Sent = serde_json::from_str(&up(&theirs, &ours, None)).unwrap();
        assert_eq!(
            sent.covers.unwrap(),
            BTreeMap::from([(10, Some("1".to_string())), (11, None), (12, None)]),
            "null: the day's first again"
        );

        let held = Held {
            home: HashMap::from([(7, "1".into())]),
            here: HashMap::from([("1".into(), 7)]),
            found: HashSet::new(),
        };
        let home = on(&[(10, "1"), (20, "99")]);
        let (theirs_held, agreed_held) = (within(&home, &held), within(&home, &held));
        let merged = merge(Some(&agreed_held), &on(&[(10, "1")]), &theirs_held);
        assert!(serde_json::from_str::<serde_json::Value>(&up(&merged, &theirs_held, None))
            .unwrap()
            .get("covers")
            .is_none());
    }

    #[test]
    fn the_cameras_clocks_go_three_ways_with_numa_home() {
        let root = std::env::temp_dir().join(format!("numa-test-clock-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.RAF"), b"x").unwrap();
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let id = catalog.photos(library.id, &Filter::default()).unwrap()[0].id;
        catalog.set_camera_of(id, "SONY|A|1");
        catalog.shift_camera("SONY|A|1", 3600).unwrap();
        let round = |clocks: serde_json::Value, status: u16| -> Vec<Call> {
            let (mut round, _) = Round::begin(&catalog).unwrap();
            let listing = serde_json::json!({ "albums": [], "gone": [], "clocks": clocks });
            round.listed(&catalog, 200, &listing.to_string()).unwrap();
            let calls = round.fetched(&catalog, &[]).unwrap();
            let answers: Vec<(u16, String)> = calls.iter().map(|_| (status, String::new())).collect();
            round.answered(&catalog, &answers).unwrap();
            calls
        };

        let calls = round(serde_json::json!({ "FUJI|B|2": 60 }), 204);
        assert_eq!(calls[0].path, "sync/clocks");
        let sent: serde_json::Value = serde_json::from_str(calls[0].body.as_deref().unwrap()).unwrap();
        assert_eq!(sent, serde_json::json!({ "SONY|A|1": 3600 }));
        assert_eq!(catalog.camera_clock("FUJI|B|2").map(|clock| clock.seconds), Some(60));
        assert!(round(serde_json::json!({ "FUJI|B|2": 60, "SONY|A|1": 3600 }), 204).is_empty(), "agreed: nothing goes");

        round(serde_json::json!({}), 204);
        assert_eq!(catalog.camera_clock("SONY|A|1"), Some(Clock { seconds: 3600, applied: false }));
        assert!(!catalog.camera_clocks().unwrap().contains_key("FUJI|B|2"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_photos_that_wait_are_those_numa_home_holds_none_of() {
        use crate::home::sync::Kept;
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let root = std::env::temp_dir().join(format!("numa-test-waiting-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for name in ["a.RAF", "b.RAF", "c.RAF", "d.RAF"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let catalog = Catalog::in_memory().unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        let ids: Vec<i64> = catalog.photos(library.id, &Filter::default()).unwrap().iter().map(|p| p.id).collect();
        let album = catalog.create_album("Baltic Trip").unwrap();
        catalog.set_in_album(&album, &ids[..3], true).unwrap();
        assert_eq!(waiting(&catalog, &album), 3, "nothing at Home yet");
        let kept = Kept { id: "7".into(), ..Kept::default() };
        let first =
            catalog.photos(library.id, &Filter::default()).unwrap().into_iter().find(|p| p.id == ids[0]).unwrap();
        let file = first.path.file_name().unwrap().to_string_lossy().into_owned();
        let link = Link { photos: [(file, kept)].into(), ..Link::default() };
        catalog.set_library_setting(library.id, LINK, Some(&serde_json::to_string(&link).unwrap())).unwrap();
        assert_eq!(waiting(&catalog, &album), 2, "one came home with its folder");
        catalog.set_setting(REACHED, &serde_json::json!({ "9": ids[1] }).to_string()).unwrap();
        assert_eq!(waiting(&catalog, &album), 1, "one came home with the album");
        catalog.set_in_album(&album, &ids[3..], true).unwrap();
        assert_eq!(waiting(&catalog, &album), 2, "one added since waits too");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_albums_text_and_its_days_go_three_ways_and_both_sides_words_are_kept_the_later_first() {
        let agreed = with(
            Some(("Ten days.", 10)),
            Some(vec![day("k", 1, "Rain.", 10), day("", 2, "", 10), day("k", 3, "Boat.", 10)]),
        );

        let ours = with(
            Some(("Ten days by train.", 30)),
            Some(vec![day("k", 1, "Rain all day.", 30), day("k", 3, "Boat.", 10), day("k", 4, "", 30)]),
        );
        let theirs = with(Some(("Ten days, north.", 20)), Some(vec![day("k", 1, "Wet.", 20), day("", 2, "", 10)]));
        let merged = merge(Some(&agreed), &ours, &theirs);
        assert_eq!(merged.text, Some(TextDoc { text: "Ten days by train.\n\nTen days, north.".into(), changed: 30 }));
        let days = merged.reports.unwrap();
        assert_eq!(
            days,
            [day("k", 1, "Rain all day.\n\nWet.", 30), day("k", 4, "", 30)],
            "both removals hold; both words kept, the later first"
        );

        let changed = with(
            Some(("Ten days.", 10)),
            Some(vec![day("", 2, "Packed.", 40), day("k", 1, "Rain.", 10), day("k", 3, "Boat.", 10)]),
        );
        let removed = with(Some(("Ten days.", 10)), Some(vec![]));
        assert_eq!(merge(Some(&agreed), &changed, &removed).reports.unwrap(), [day("", 2, "Packed.", 40)]);
        assert_eq!(merge(Some(&agreed), &agreed, &changed).reports.unwrap(), changed.reports.clone().unwrap());
    }

    #[test]
    fn days_added_in_add_days_go_over_and_an_untick_goes_too() {
        let agreed = with(None, Some(vec![day("osaka", 2, "Castle.", 10)]));

        let ours =
            with(None, Some(vec![day("osaka", 2, "Castle.", 10), day("osaka", 3, "", 20), day("osaka", 5, "", 20)]));
        let merged = merge(Some(&agreed), &ours, &agreed);
        assert_eq!(merged.reports.clone().unwrap(), ours.reports.clone().unwrap(), "the added days go to Numa Home");
        let said: serde_json::Value = serde_json::from_str(&up(&merged, &agreed, None)).unwrap();
        assert_eq!(said["reports"].as_array().unwrap().len(), 3, "sent with no words");

        let theirs = with(None, Some(vec![day("osaka", 3, "Rain.", 30), day("osaka", 5, "", 20)]));
        assert_eq!(
            merge(Some(&merged), &merged, &theirs).reports.unwrap(),
            [day("osaka", 3, "Rain.", 30), day("osaka", 5, "", 20)]
        );
    }

    #[test]
    fn a_side_that_does_not_know_texts_takes_none_away() {
        let ours = with(Some(("Ten days.", 10)), Some(vec![day("", 1, "Rain.", 10)]));
        let before = with(None, None);

        let merged = merge(Some(&ours), &ours, &before);
        assert_eq!((merged.text, merged.reports), (ours.text.clone(), ours.reports.clone()));

        let merged = merge(Some(&before), &ours, &with(Some(("Ten days.", 10)), Some(vec![])));
        assert_eq!(merged.reports.unwrap(), [day("", 1, "Rain.", 10)], "nothing agreed of it: nothing was removed");

        let old: AlbumDoc = serde_json::from_str(r#"{"id":"h1","name":"J","kind":"trip","chapters":[]}"#).unwrap();
        assert_eq!((old.text.clone(), old.reports.clone()), (None, None));
        assert!(!serde_json::to_string(&old).unwrap().contains("reports"));
        let sent: Sent = serde_json::from_str(r#"{"base":null,"name":"J","kind":"trip","chapters":[]}"#).unwrap();
        assert!(sent.text.is_none() && sent.reports.is_none());
    }

    #[test]
    fn what_one_side_changed_goes_to_the_other_and_home_stands_where_both_did() {
        let agreed = album("Japan", "album", vec![chapter("a", "Tokyo", "", &["1"])]);

        let merged = merge(
            Some(&agreed),
            &album("Japan 2026", "album", agreed.chapters.clone()),
            &album("Japan", "trip", agreed.chapters.clone()),
        );
        assert_eq!((merged.name.as_str(), merged.kind.as_str()), ("Japan 2026", "trip"));

        let merged = merge(Some(&agreed), &album("Nippon", "album", vec![]), &album("Nihon", "album", vec![]));
        assert_eq!(merged.name, "Nihon");

        let merged = merge(None, &album("japan", "wedding", vec![]), &album("Japan", "album", vec![]));
        assert_eq!((merged.name.as_str(), merged.kind.as_str()), ("Japan", "wedding"));
    }

    #[test]
    fn words_both_wrote_are_both_kept_and_one_sides_alone_goes_over() {
        let agreed = album("W", "wedding", vec![chapter("a", "Ceremony", "At two.", &[])]);
        let ours = album("W", "wedding", vec![chapter("a", "Ceremony", "At two. Rings: his brother.", &[])]);
        let theirs = album("W", "wedding", vec![chapter("a", "Ceremony", "In the orchard.", &[])]);
        assert_eq!(
            merge(Some(&agreed), &ours, &theirs).chapters[0].words,
            "In the orchard.\n\nAt two. Rings: his brother."
        );
        assert_eq!(merge(Some(&agreed), &ours, &agreed).chapters[0].words, "At two. Rings: his brother.");
        assert_eq!(merge(Some(&agreed), &agreed, &theirs).chapters[0].words, "In the orchard.");

        let cleared = album("W", "wedding", vec![chapter("a", "Ceremony", "", &[])]);
        assert_eq!(merge(Some(&agreed), &cleared, &agreed).chapters[0].words, "");

        let long = "x".repeat(CHAPTER_WORDS_LIMIT - 3);
        let theirs = album("W", "wedding", vec![chapter("a", "Ceremony", &long, &[])]);
        assert_eq!(
            merge(Some(&agreed), &ours, &theirs).chapters[0].words,
            format!("{long}\n\nAt two. Rings: his brother.")
        );
    }

    #[test]
    fn a_town_visited_twice_is_two_chapters_and_stays_two() {
        let ours = album(
            "Japan",
            "trip",
            vec![
                chapter("t1", "Tokyo", "", &["1"]),
                chapter("k", "Kyoto", "", &["2"]),
                chapter("t2", "Tokyo", "", &["3"]),
            ],
        );
        let theirs =
            album("Japan", "trip", vec![chapter("t1", "Tokyo", "", &["1"]), chapter("k", "Kyoto", "", &["2"])]);
        let merged = merge(Some(&theirs), &ours, &theirs);
        let names: Vec<(&str, &str)> =
            merged.chapters.iter().map(|one| (one.key.as_str(), one.name.as_str())).collect();
        assert_eq!(
            names,
            [("t1", "Tokyo"), ("k", "Kyoto"), ("t2", "Tokyo")],
            "the return to Tokyo is a chapter of its own, in trip order"
        );
    }

    #[test]
    fn a_chapters_order_moved_here_and_its_times_go_over_and_a_side_without_times_takes_none_away() {
        let timed = |times: Option<Vec<i64>>| ChapterDoc { times, ..chapter("c", "Ceremony", "", &[]) };
        let agreed = album("W", "wedding", vec![timed(Some(vec![])), chapter("d", "Dinner", "", &[])]);

        let ours = album("W", "wedding", vec![chapter("d", "Dinner", "", &[]), timed(Some(vec![39_600, 50_400]))]);
        let merged = merge(Some(&agreed), &ours, &agreed);
        assert_eq!(merged.chapters.iter().map(|chapter| chapter.key.as_str()).collect::<Vec<_>>(), ["d", "c"]);
        assert_eq!(merged.chapters[1].times, Some(vec![39_600, 50_400]));

        let before = album("W", "wedding", vec![timed(None), chapter("d", "Dinner", "", &[])]);
        assert_eq!(
            merge(Some(&merged), &merged, &before).chapters.iter().find(|chapter| chapter.key == "c").unwrap().times,
            Some(vec![39_600, 50_400])
        );

        let cleared = album("W", "wedding", vec![chapter("d", "Dinner", "", &[]), timed(Some(vec![]))]);
        assert_eq!(merge(Some(&merged), &merged, &cleared).chapters[1].times, Some(vec![]));
    }

    #[test]
    fn chapters_are_added_removed_and_ordered_three_ways() {
        let agreed = album(
            "W",
            "wedding",
            vec![chapter("a", "Ready", "", &[]), chapter("b", "Ceremony", "", &[]), chapter("c", "Party", "", &[])],
        );

        let ours = album(
            "W",
            "wedding",
            vec![
                chapter("a", "Ready", "", &[]),
                chapter("b", "Ceremony", "", &[]),
                chapter("n", "Portraits", "", &[]),
                chapter("c", "Party", "", &[]),
            ],
        );
        let theirs = album("W", "wedding", vec![chapter("b", "Ceremony", "", &[]), chapter("c", "Party", "", &[])]);
        let keys = |doc: &AlbumDoc| doc.chapters.iter().map(|chapter| chapter.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&merge(Some(&agreed), &ours, &theirs)), ["b", "n", "c"]);

        let mut changed = ours.clone();
        changed.chapters[0].words = "Dress at the window.".into();
        assert_eq!(keys(&merge(Some(&agreed), &changed, &theirs)), ["a", "b", "n", "c"]);

        let moved = album(
            "W",
            "wedding",
            vec![agreed.chapters[2].clone(), agreed.chapters[0].clone(), agreed.chapters[1].clone()],
        );
        assert_eq!(keys(&merge(Some(&agreed), &moved, &agreed)), ["c", "a", "b"]);
        let theirs_moved = album(
            "W",
            "wedding",
            vec![agreed.chapters[1].clone(), agreed.chapters[0].clone(), agreed.chapters[2].clone()],
        );
        assert_eq!(keys(&merge(Some(&agreed), &moved, &theirs_moved)), ["b", "a", "c"]);

        assert_eq!(
            keys(&merge(None, &album("W", "album", vec![chapter("x", "Mine", "", &[])]), &theirs)),
            ["x", "b", "c"]
        );
    }

    #[test]
    fn photographs_go_in_and_out_three_ways_and_are_in_one_chapter() {
        let agreed =
            album("J", "trip", vec![chapter("a", "Tokyo", "", &["1", "2"]), chapter("b", "Kyoto", "", &["3"])]);

        let ours = album("J", "trip", vec![chapter("a", "Tokyo", "", &["1", "4"]), chapter("b", "Kyoto", "", &["3"])]);
        let theirs =
            album("J", "trip", vec![chapter("a", "Tokyo", "", &["1", "2"]), chapter("b", "Kyoto", "", &["3", "5"])]);
        let merged = merge(Some(&agreed), &ours, &theirs);
        let ids = |at: usize| merged.chapters[at].photos.iter().cloned().collect::<Vec<_>>();
        assert_eq!((ids(0), ids(1)), (vec!["1".to_string(), "4".into()], vec!["3".to_string(), "5".into()]));

        let ours = album(
            "J",
            "trip",
            vec![
                chapter("a", "Tokyo", "", &["2"]),
                chapter("b", "Kyoto", "", &["3"]),
                chapter("c", "Nara", "", &["1"]),
            ],
        );
        let theirs =
            album("J", "trip", vec![chapter("a", "Tokyo", "", &["2"]), chapter("b", "Kyoto", "", &["1", "3"])]);
        let merged = merge(Some(&agreed), &ours, &theirs);
        assert!(merged.chapters[1].photos.contains("1") && !merged.chapters[2].photos.contains("1"));
    }

    #[test]
    fn what_goes_up_names_what_changed_and_never_a_whole_set() {
        let theirs = album("J", "trip", vec![chapter("a", "Tokyo", "", &["1", "2"])]);
        let now = album("J", "trip", vec![chapter("a", "Tokyo", "Four days.", &["1", "4"])]);
        let sent: Sent = serde_json::from_str(&up(&now, &theirs, Some("d1"))).unwrap();
        assert_eq!((sent.base.as_deref(), sent.name.as_str(), sent.kind.as_str()), (Some("d1"), "J", "trip"));
        assert_eq!(
            (sent.chapters[0].into.clone(), sent.chapters[0].out.clone(), sent.chapters[0].chapter.words.as_str()),
            (vec!["4".to_string()], vec!["2".to_string()], "Four days.")
        );
        assert!(sent.chapters[0].chapter.photos.is_empty());
        assert_ne!(digest(&theirs), digest(&now));
        assert_eq!(digest(&theirs), digest(&theirs.clone()));
    }
}
