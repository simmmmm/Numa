use std::collections::{HashMap, HashSet};

use crate::catalog::{joined, AlbumChapter, AlbumDay, AlbumKind};
use crate::chapters::{self, day_of, DayOf, PlaceOffered, Run, Shot, Town, SHOWN};

pub const MOST_OFFERED: usize = 2_000;

pub const BEST_OFFERED: usize = 20;

pub const VISIT_GAP: i64 = 2;

pub const SAME_TOWN: f64 = 0.01;

pub struct Facts<'a> {

    pub shots: &'a [Shot],

    pub chapter_of: &'a HashMap<i64, String>,
    pub chapters: &'a [AlbumChapter],

    pub days: &'a [AlbumDay],

    pub outside: &'a [Shot],

    pub unread: &'a HashSet<i64>,
    pub trip: bool,
    pub may_change: bool,

    pub filtered: bool,

    pub times: &'a Times,

    pub order: &'a HashMap<i64, i64>,
}

pub fn on_day(taken: i64, day: i64) -> i64 {
    day * 86_400 + taken.rem_euclid(86_400)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Times {

    pub placed: HashMap<i64, i64>,
}

impl Times {
    pub fn placed(placed: HashMap<i64, i64>) -> Self {
        Times { placed }
    }

    pub fn at(&self, id: i64, taken: i64) -> i64 {
        self.placed.get(&id).map_or(taken, |&day| on_day(taken, day))
    }
}

pub fn as_placed(shots: &[Shot], times: &Times) -> Vec<Shot> {
    shots.iter().map(|shot| Shot { taken: times.at(shot.id, shot.taken), ..shot.clone() }).collect()
}

pub fn in_own_order(ids: Vec<i64>, order: &HashMap<i64, i64>, taken: &HashMap<i64, i64>) -> (Vec<i64>, bool) {
    let mut placed: Vec<i64> = ids.iter().copied().filter(|id| order.contains_key(id)).collect();
    if placed.is_empty() {
        return (ids, false);
    }
    placed.sort_by_key(|id| (order[id], *id));
    let time = |id: &i64| taken.get(id).copied().unwrap_or(0);
    let mut out = placed;
    let mut loose: Vec<i64> = ids.into_iter().filter(|id| !order.contains_key(id)).collect();
    loose.sort_by_key(|id| (time(id), *id));
    for id in loose {
        let at = out.iter().position(|other| order.contains_key(other) && time(other) > time(&id)).unwrap_or(out.len());
        out.insert(at, id);
    }
    (out, true)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayShot {
    pub id: i64,

    pub taken: i64,

    pub camera: String,
}

const MOST_HOURS: i64 = 14;

pub fn shift_offer(day: &[DayShot], moved: i64, to: usize) -> Option<i64> {
    let shot = day.iter().find(|shot| shot.id == moved)?;
    if shot.camera.is_empty() {
        return None;
    }
    let others: Vec<&DayShot> = day.iter().filter(|other| other.id != moved).collect();
    let to = to.min(others.len());
    let foreign = |other: &&&DayShot| other.camera != shot.camera;
    let before = others[..to].iter().rev().find(foreign).map(|other| other.taken);
    let after = others[to..].iter().find(foreign).map(|other| other.taken);
    let fits = |at: i64| before.is_none_or(|low| at > low) && after.is_none_or(|high| at < high);
    if (before.is_none() && after.is_none()) || fits(shot.taken) {
        return None;
    }
    let hours = (1..=MOST_HOURS).flat_map(|hours| [hours, -hours]).map(|hours| hours * 3600);
    if let Some(shift) = hours.into_iter().find(|shift| fits(shot.taken + shift)) {
        return Some(shift);
    }
    let target = match (before, after) {
        (Some(low), Some(high)) => low + (high - low) / 2,
        (Some(low), None) => low + 60,
        (None, Some(high)) => high - 60,
        (None, None) => return None,
    };
    let shift = target - shot.taken;
    let minute = (shift as f64 / 60.0).round() as i64 * 60;
    let shift = if fits(shot.taken + minute) { minute } else { shift };
    (shift != 0).then_some(shift)
}

pub fn shift_words(seconds: i64) -> String {
    format!("{}{}", if seconds < 0 { "−" } else { "+" }, crate::clocks::span(seconds))
}

pub struct Offer {

    pub why: &'static str,

    pub ids: Vec<i64>,

    pub best: Vec<i64>,
    pub first: i64,
    pub last: i64,

    pub after: Option<String>,
}

pub struct ChapterLayout {
    pub count: usize,
    pub first: Option<i64>,
    pub last: Option<i64>,

    pub days: Vec<(i64, usize)>,
    pub shown: Vec<i64>,
    pub offers: Vec<Offer>,

    pub by_day: Vec<DayLayout>,
}

pub struct DayLayout {
    pub day: i64,
    pub towns: Vec<String>,

    pub count: usize,

    pub shown: Vec<i64>,

    pub rest: usize,

    pub strip: bool,

    pub report: String,

    pub removable: bool,

    pub ordered: bool,

    pub cover: Option<i64>,
}

pub struct Layout {
    pub count: usize,
    pub picks: usize,
    pub first: Option<i64>,
    pub last: Option<i64>,
    pub chapters: Vec<ChapterLayout>,

    pub days: Vec<DayLayout>,
    pub loose: usize,
    pub places: Vec<PlaceOffered>,

    pub times: Vec<(String, i64, i64)>,
}

fn span(shots: &[Shot]) -> Option<(i64, i64)> {
    Some((shots.iter().map(|shot| shot.taken).min()?, shots.iter().map(|shot| shot.taken).max()?))
}

pub fn lay_out(facts: &Facts) -> Layout {
    let placed = as_placed(facts.shots, facts.times);
    let shots = placed.as_slice();
    let keys: HashSet<&str> = facts.chapters.iter().map(|chapter| chapter.key.as_str()).collect();
    let mut in_chapter: HashMap<&str, Vec<Shot>> = HashMap::new();
    let mut loose: Vec<Shot> = Vec::new();
    for shot in shots {

        match facts.chapter_of.get(&shot.id).map(String::as_str).filter(|key| keys.contains(key)) {
            Some(key) => in_chapter.entry(key).or_default().push(shot.clone()),
            None => loose.push(shot.clone()),
        }
    }

    let offering = facts.may_change && !facts.filtered;
    let pool: Vec<&Shot> = match offering {
        true => loose.iter().chain(facts.outside).filter(|shot| !facts.unread.contains(&shot.id)).collect(),
        false => Vec::new(),
    };
    let by_pause = if offering { pauses(facts.chapters, &in_chapter, &loose) } else { HashMap::new() };
    let album_span = span(shots);

    let mut rows: HashMap<Option<&str>, Vec<&AlbumDay>> = HashMap::new();
    for row in facts.days {
        let chapter = row.chapter.as_deref().filter(|key| keys.contains(key));
        if is_left_over(row, facts.chapters) {
            continue;
        }
        rows.entry(chapter).or_default().push(row);
    }
    let chapters = facts
        .chapters
        .iter()
        .map(|chapter| {
            let mine = in_chapter.get(chapter.key.as_str()).map_or(&[][..], Vec::as_slice);
            let (first, last) = span(mine).unzip();
            let offers = match offering {
                true => offers_of(chapter, mine.is_empty(), &pool, album_span, &by_pause),
                false => Vec::new(),
            };

            let by_day = with_written(
                by_day(mine, facts.order),
                rows.get(&Some(chapter.key.as_str())).map(Vec::as_slice).unwrap_or_default(),
            );
            ChapterLayout {
                count: mine.len(),
                first,
                last,
                days: days_of(mine),
                shown: chapters::shown(mine, SHOWN),
                offers,
                by_day,
            }
        })
        .collect();
    let places = match facts.trip && offering {
        true => chapters::places_of(&loose)
            .into_iter()
            .filter(|offered| !facts.chapters.iter().any(|chapter| is_visit_of(chapter, offered)))
            .collect(),
        false => Vec::new(),
    };
    let (first, last) = span(shots).unzip();
    let times = facts
        .chapters
        .iter()
        .filter(|chapter| chapter.days.is_none() && chapter.place.is_none())
        .filter_map(|chapter| {
            by_pause.get(&chapter.key).map(|(run, _)| (chapter.key.clone(), window(run.first, run.last)))
        })
        .map(|(key, (first, last))| (key, first, last))
        .collect();
    let mut loose_days =
        with_written(by_day(&loose, facts.order), rows.get(&None).map(Vec::as_slice).unwrap_or_default());
    for day in &mut loose_days {
        day.removable = day.count == 0;
    }
    Layout {
        count: shots.len(),
        picks: shots.iter().filter(|shot| shot.picked).count(),
        first,
        last,
        chapters,
        days: loose_days,
        loose: loose.len(),
        places,
        times,
    }
}

pub fn is_left_over(day: &AlbumDay, chapters: &[AlbumChapter]) -> bool {
    let in_none = day.chapter.as_deref().is_none_or(|key| !chapters.iter().any(|chapter| chapter.key == key));
    in_none && !chapters.is_empty() && day.text.trim().is_empty()
}

pub fn widen_days(chapters: &mut [AlbumChapter], layout: &Layout) {
    for (chapter, laid) in chapters.iter_mut().zip(&layout.chapters) {
        if let (Some((first, last)), Some(from), Some(to)) = (chapter.days, laid.first, laid.last) {
            chapter.days = Some((first.min(day_of(from)), last.max(day_of(to))));
        }
    }
}

fn days_of(shots: &[Shot]) -> Vec<(i64, usize)> {
    let mut days: Vec<(i64, usize)> = Vec::new();
    let mut each: Vec<i64> = shots.iter().map(|shot| day_of(shot.taken)).collect();
    each.sort_unstable();
    for day in each {
        match days.last_mut() {
            Some((last, count)) if *last == day => *count += 1,
            _ => days.push((day, 1)),
        }
    }
    days
}

fn is_visit_of(chapter: &AlbumChapter, offered: &PlaceOffered) -> bool {
    is_place_of(chapter, &offered.town)
        && chapter.days.is_none_or(|(first, last)| first <= offered.last_day && offered.first_day <= last)
}

fn is_place_of(chapter: &AlbumChapter, town: &Town) -> bool {
    chapter.place.as_ref().is_some_and(|place| {
        (place.latitude - town.latitude).abs() <= SAME_TOWN && (place.longitude - town.longitude).abs() <= SAME_TOWN
    })
}

fn by_day(loose: &[Shot], order: &HashMap<i64, i64>) -> Vec<DayLayout> {
    let mut of_day: HashMap<i64, Vec<Shot>> = HashMap::new();
    for shot in loose {
        of_day.entry(day_of(shot.taken)).or_default().push(shot.clone());
    }
    let taken: HashMap<i64, i64> = loose.iter().map(|shot| (shot.id, shot.taken)).collect();
    let day = |day: DayOf| {
        let shots = &of_day[&day.day];
        let strip = day.ids.len() > SHOWN;
        let shown = if strip { day.ids.clone() } else { chapters::shown(shots, SHOWN) };
        let (shown, ordered) = in_own_order(shown, order, &taken);
        DayLayout {
            ordered,
            day: day.day,
            towns: day.towns,
            count: day.ids.len(),
            cover: shown.first().copied(),
            rest: day.ids.len() - shown.len(),
            shown,
            strip,
            report: String::new(),
            removable: true,
        }
    };
    chapters::days(loose).into_iter().map(day).collect()
}

fn with_written(mut days: Vec<DayLayout>, rows: &[&AlbumDay]) -> Vec<DayLayout> {
    for row in rows {
        match days.iter_mut().find(|day| day.day == row.day) {
            Some(day) => day.report = joined(&day.report, &row.text),
            None => days.push(quiet(row.day, row.text.clone())),
        }
    }
    days.sort_by_key(|day| day.day);
    days
}

fn quiet(day: i64, report: String) -> DayLayout {
    DayLayout {
        day,
        towns: Vec::new(),
        count: 0,
        shown: Vec::new(),
        rest: 0,
        strip: false,
        report,
        removable: true,
        ordered: false,
        cover: None,
    }
}

pub fn with_covers(layout: &mut Layout, covers: &HashMap<i64, i64>) {
    let days = layout.days.iter_mut().chain(layout.chapters.iter_mut().flat_map(|chapter| chapter.by_day.iter_mut()));
    for day in days {
        if let Some(&photo) = covers.get(&day.day).filter(|photo| day.shown.contains(photo)) {
            day.cover = Some(photo);
        }
    }
}

pub const MOST_DAYS: i64 = 62;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateSlot {
    pub day: i64,
    pub added: bool,

    pub photo: Option<i64>,

    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceDates {
    pub chapter: String,
    pub name: String,
    pub days: Option<(i64, i64)>,
    pub dates: Vec<DateSlot>,
}

pub fn first_line(report: &str) -> String {
    crate::markdown::plain(report).lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().to_string()
}

pub fn place_dates(chapters: &[AlbumChapter], layout: &Layout) -> Vec<PlaceDates> {
    chapters
        .iter()
        .zip(&layout.chapters)
        .map(|(chapter, laid)| {
            let mut dates: Vec<DateSlot> = laid
                .by_day
                .iter()
                .map(|day| DateSlot { day: day.day, added: true, photo: day.cover, line: first_line(&day.report) })
                .collect();
            if let Some((first, last)) = chapter.days.filter(|(first, last)| last - first < MOST_DAYS) {
                for day in first..=last {
                    if !dates.iter().any(|have| have.day == day) {
                        dates.push(DateSlot { day, added: false, photo: None, line: String::new() });
                    }
                }
            }
            dates.sort_by_key(|slot| slot.day);
            PlaceDates { chapter: chapter.key.clone(), name: chapter.name.clone(), days: chapter.days, dates }
        })
        .collect()
}

fn window(first: i64, last: i64) -> (i64, i64) {
    let starts = first - first.rem_euclid(60);
    let ends = last.max(starts + chapters::PAUSE);
    (starts, ends - ends.rem_euclid(60) + 59)
}

pub fn next_day(layout: &Layout, chapter: Option<usize>, today: i64) -> i64 {
    let last_of = |days: &[DayLayout]| days.last().map(|day| day.day);
    let found = match chapter {
        Some(at) => last_of(&layout.chapters[at].by_day)
            .or_else(|| layout.chapters[..at].iter().rev().find_map(|before| last_of(&before.by_day))),
        None => last_of(&layout.days),
    };
    found.or(layout.last.map(day_of)).map_or(today, |day| day + 1)
}

pub fn picker_day(layout: &Layout, chapter: usize) -> Option<i64> {
    let chapters = &layout.chapters;
    chapters[chapter]
        .by_day
        .first()
        .map(|day| day.day)
        .or_else(|| chapters[..chapter].iter().rev().find_map(|before| before.by_day.last().map(|day| day.day)))
        .or_else(|| chapters[chapter + 1..].iter().find_map(|after| after.by_day.first().map(|day| day.day)))
        .or(layout.first.map(day_of))
}

fn pauses(
    chapters: &[AlbumChapter],
    in_chapter: &HashMap<&str, Vec<Shot>>,
    loose: &[Shot],
) -> HashMap<String, (Run, Option<String>)> {
    let spans: Vec<(String, Option<(i64, i64)>)> = chapters
        .iter()
        .filter_map(|chapter| {
            let taken = in_chapter.get(chapter.key.as_str()).and_then(|shots| span(shots));
            (taken.is_some() || chapter.place.is_none()).then(|| (chapter.key.clone(), taken))
        })
        .collect();
    let times: Vec<(i64, i64)> = loose.iter().map(|shot| (shot.id, shot.taken)).collect();
    chapters::offered_by_pauses(&spans, &times)
}

fn offers_of(
    chapter: &AlbumChapter,
    empty: bool,
    pool: &[&Shot],
    album_span: Option<(i64, i64)>,
    pauses: &HashMap<String, (Run, Option<String>)>,
) -> Vec<Offer> {
    let mut offers = Vec::new();
    match &chapter.place {
        Some(place) => {
            let here = (place.latitude, place.longitude);

            let window = chapter.days.or_else(|| match album_span {
                Some((first, last)) => {
                    Some((day_of(first) - crate::trip_plan::NEAR, day_of(last) + crate::trip_plan::NEAR))
                }
                None => newest_visit(pool, here),
            });
            offers.extend(offer(
                "place",
                pool.iter().copied().filter(|shot| chapters::taken_there(shot, here, window)).collect(),
            ));
            if chapter.days.is_some() {
                offers.extend(offer(
                    "days",
                    pool.iter().copied().filter(|shot| chapters::from_those_days(shot, chapter.days)).collect(),
                ));
            }
        }

        None if chapter.times.is_some() => {
            let (starts, ends) = chapter.times.unwrap_or_default();
            if let Some(found) =
                offer("times", pool.iter().copied().filter(|shot| (starts..=ends).contains(&shot.taken)).collect())
            {
                offers.push(Offer { first: starts, last: ends, ..found });
            }
        }

        None if chapter.days.is_some() => offers
            .extend(offer("days", pool.iter().copied().filter(|shot| chapters::on_days(shot, chapter.days)).collect())),
        None if empty => {
            if let Some((run, after)) = pauses.get(&chapter.key) {

                let ids: Vec<i64> = run.ids.iter().copied().take(MOST_OFFERED).collect();
                offers.push(Offer {
                    why: "pause",
                    best: ids.clone(),
                    ids,
                    first: run.first,
                    last: run.last,
                    after: after.clone(),
                });
            }
        }
        None => {}
    }
    offers
}

fn newest_visit(pool: &[&Shot], here: (f64, f64)) -> Option<(i64, i64)> {
    let mut days: Vec<i64> =
        pool.iter().filter(|shot| chapters::taken_there(shot, here, None)).map(|shot| day_of(shot.taken)).collect();
    days.sort_unstable_by(|a, b| b.cmp(a));
    days.dedup();
    let newest = *days.first()?;
    let mut first = newest;
    for day in days {
        if first - day > VISIT_GAP {
            break;
        }
        first = day;
    }
    Some((first, newest))
}

fn offer(why: &'static str, mut shots: Vec<&Shot>) -> Option<Offer> {
    shots.sort_by_key(|shot| (shot.taken, shot.id));
    shots.truncate(MOST_OFFERED);
    let (first, last) = (shots.first()?.taken, shots.last()?.taken);
    let ids: Vec<i64> = shots.iter().map(|shot| shot.id).collect();
    Some(Offer { why, best: best_of(&shots), ids, first, last, after: None })
}

fn best_of(shots: &[&Shot]) -> Vec<i64> {
    let mut ranked: Vec<(usize, &Shot)> =
        shots.iter().copied().enumerate().filter(|(_, shot)| shot.rank.is_some()).collect();

    ranked.sort_by(|(at, a), (bt, b)| b.rank.cmp(&a.rank).then(at.cmp(bt)));
    ranked.truncate(BEST_OFFERED);
    ranked.sort_by_key(|(at, _)| *at);
    ranked.iter().map(|(_, shot)| shot.id).collect()
}

pub fn short(number: f32) -> f64 {
    number.to_string().parse().unwrap_or(f64::from(number))
}

pub fn town_at(at: Option<(f32, f32)>, memo: &mut HashMap<(u32, u32), Option<Town>>) -> Option<Town> {
    let at = at?;
    memo.entry((at.0.to_bits(), at.1.to_bits()))
        .or_insert_with(|| {
            crate::places::nearest(at).map(|place| Town {
                name: place.name.clone(),
                region: place.region.clone(),
                country: place.country.clone(),
                latitude: short(place.latitude),
                longitude: short(place.longitude),
            })
        })
        .clone()
}

pub fn is_grid(kind: AlbumKind, photos: usize) -> bool {
    kind != AlbumKind::Trip && photos > 0
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct GridSection {
    pub chapter: Option<String>,
    pub name: String,
    pub ids: Vec<i64>,
}

pub fn grid_sections(chapters: &[AlbumChapter], chapter_of: &HashMap<i64, String>, ids: &[i64]) -> Vec<GridSection> {
    let mut sections: Vec<GridSection> = chapters
        .iter()
        .map(|chapter| GridSection { chapter: Some(chapter.key.clone()), name: chapter.name.clone(), ids: Vec::new() })
        .collect();
    let mut loose = Vec::new();
    for &id in ids {
        match chapter_of.get(&id).and_then(|key| chapters.iter().position(|chapter| chapter.key == *key)) {
            Some(at) => sections[at].ids.push(id),
            None => loose.push(id),
        }
    }
    sections.retain(|section| !section.ids.is_empty());
    if sections.is_empty() {
        return Vec::new();
    }
    if !loose.is_empty() {
        sections.push(GridSection { chapter: None, name: String::new(), ids: loose });
    }
    sections
}

pub fn best_of_day_first<T>(items: Vec<T>, photo: impl Fn(&T) -> &crate::catalog::Photo) -> Vec<T> {
    let tier = |photo: &crate::catalog::Photo| match (photo.flag, photo.rating) {
        (crate::catalog::Flag::Picked, _) => 0,
        (crate::catalog::Flag::Rejected, _) => 3,
        (_, 5) => 1,
        (_, 4) => 2,
        _ => 3,
    };
    let (mut best, rest): (Vec<T>, Vec<T>) = items.into_iter().partition(|item| tier(photo(item)) < 3);
    best.sort_by_key(|item| (tier(photo(item)), photo(item).taken.unwrap_or(photo(item).mtime)));
    best.extend(rest);
    best
}

pub fn is_best_of_day(photo: &crate::catalog::Photo) -> bool {
    photo.flag != crate::catalog::Flag::Rejected && (photo.flag == crate::catalog::Flag::Picked || photo.rating >= 4)
}

pub fn cover<'a>(shown: impl IntoIterator<Item = &'a crate::catalog::Photo>) -> Option<&'a crate::catalog::Photo> {
    crate::folder_card::cover(shown)
}

pub fn route_km(places: &[(f64, f64)]) -> i64 {
    let leg = |from: (f64, f64), to: (f64, f64)| {
        let (a, b) = (from.0.to_radians(), to.0.to_radians());
        let half =
            ((b - a) / 2.0).sin().powi(2) + a.cos() * b.cos() * ((to.1 - from.1).to_radians() / 2.0).sin().powi(2);
        2.0 * 6371.0 * half.sqrt().asin()
    };
    places.windows(2).map(|pair| leg(pair[0], pair[1])).sum::<f64>().round() as i64
}

pub fn track(mut points: Vec<(i64, f64, f64)>) -> Vec<[f64; 2]> {
    points.sort_by_key(|point| point.0);
    let near = |value: f64| (value * 1000.0).round() / 1000.0;
    let mut track: Vec<[f64; 2]> = Vec::new();
    for (_, latitude, longitude) in points {
        let at = [near(latitude), near(longitude)];
        if track.last() != Some(&at) {
            track.push(at);
        }
    }
    track
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ChapterPlace;

    #[test]
    fn a_days_track_runs_in_time_and_says_a_place_once() {
        let points = vec![(30, 35.01161, 135.76811), (10, 35.0, 135.7), (20, 35.00004, 135.70004), (40, 35.0, 135.7)];
        assert_eq!(track(points), vec![[35.0, 135.7], [35.012, 135.768], [35.0, 135.7]]);
    }

    const DAY: i64 = 20_548 * 86_400;

    fn at(day: i64, hours: i64, minutes: i64) -> i64 {
        DAY + day * 86_400 + hours * 3600 + minutes * 60
    }

    fn town(name: &str, latitude: f64, longitude: f64) -> Town {
        Town { name: name.into(), region: String::new(), country: String::new(), latitude, longitude }
    }

    fn shot(id: i64, taken: i64) -> Shot {
        Shot { id, taken, town: None, captioned: false, picked: false, rank: Some(Default::default()) }
    }

    fn shot_in(id: i64, taken: i64, name: &str, latitude: f64, longitude: f64) -> Shot {
        Shot { town: Some(town(name, latitude, longitude)), ..shot(id, taken) }
    }

    fn chapter(key: &str, place: Option<(&str, f64, f64)>, days: Option<(i64, i64)>) -> AlbumChapter {
        let place = place.map(|(name, latitude, longitude)| ChapterPlace { name: name.into(), latitude, longitude });
        AlbumChapter {
            key: key.into(),
            album: "a".into(),
            name: format!("Chapter {key}"),
            words: String::new(),
            place,
            days,
            times: None,
        }
    }

    struct Setup {
        shots: Vec<Shot>,
        outside: Vec<Shot>,
        chapters: Vec<AlbumChapter>,
        days: Vec<AlbumDay>,
        of: HashMap<i64, String>,
        trip: bool,
        may_change: bool,
        filtered: bool,
        placed: HashMap<i64, i64>,
        order: HashMap<i64, i64>,
    }

    impl Setup {
        fn new(shots: Vec<Shot>) -> Self {
            Setup {
                shots,
                outside: Vec::new(),
                chapters: Vec::new(),
                days: Vec::new(),
                of: HashMap::new(),
                trip: false,
                may_change: true,
                filtered: false,
                placed: HashMap::new(),
                order: HashMap::new(),
            }
        }

        fn in_chapter(mut self, key: &str, ids: &[i64]) -> Self {
            self.of.extend(ids.iter().map(|id| (*id, key.to_string())));
            self
        }

        fn laid(&self) -> Layout {
            let unread = HashSet::new();
            lay_out(&Facts {
                shots: &self.shots,
                chapter_of: &self.of,
                chapters: &self.chapters,
                days: &self.days,
                outside: &self.outside,
                unread: &unread,
                trip: self.trip,
                may_change: self.may_change,
                filtered: self.filtered,
                times: &Times::placed(self.placed.clone()),
                order: &self.order,
            })
        }
    }

    const KYOTO: (&str, f64, f64) = ("Kyoto", 35.02, 135.75);
    const TOKYO: (&str, f64, f64) = ("Tokyo", 35.69, 139.69);

    fn in_town(id: i64, taken: i64, (name, latitude, longitude): (&str, f64, f64)) -> Shot {
        shot_in(id, taken, name, latitude, longitude)
    }

    fn offered<'a>(layout: &'a Layout, chapter: usize, why: &str) -> Option<&'a Offer> {
        layout.chapters[chapter].offers.iter().find(|offer| offer.why == why)
    }

    #[test]
    fn an_unwritten_day_in_no_chapter_shows_only_in_an_album_without_chapters() {
        let day = |text: &str| AlbumDay { chapter: None, day: 20_790, text: text.into(), changed: 0 };
        let mut setup = Setup::new(vec![shot(1, at(0, 9, 0))]);
        setup.days = vec![day("")];
        assert_eq!(
            setup.laid().days.iter().filter(|laid| laid.count == 0).count(),
            1,
            "Add a Day… of an album without chapters"
        );
        setup.chapters = vec![chapter("k", None, None)];
        assert!(setup.laid().days.iter().all(|laid| laid.count > 0), "left by a chapter gone, under the chapters");
        setup.days = vec![day("Rain.")];
        assert_eq!(setup.laid().days.iter().filter(|laid| laid.report == "Rain.").count(), 1, "words are kept");
    }

    #[test]
    fn a_day_past_twelve_is_one_strip_of_all_its_photographs() {
        let mut shots: Vec<Shot> = (0..20).map(|n| shot(n, at(0, 9, n))).collect();
        shots[17].captioned = true;
        shots[18].picked = true;
        shots.push(in_town(100, at(1, 9, 0), ("Annecy", 45.9, 6.12)));
        shots.push(in_town(101, at(1, 9, 5), ("Annecy", 45.9, 6.12)));
        shots.push(in_town(102, at(1, 9, 9), ("Talloires", 45.84, 6.21)));
        let layout = Setup::new(shots).laid();
        assert_eq!((layout.count, layout.loose, layout.picks, layout.chapters.len()), (23, 23, 1, 0));
        assert_eq!(layout.days.iter().map(|day| day.day).collect::<Vec<_>>(), [20_548, 20_549], "the oldest day first");
        let first = &layout.days[0];
        assert_eq!(
            (first.count, first.shown.len(), first.rest, first.strip),
            (20, 20, 0, true),
            "all of them, no Show All"
        );
        assert!(first.shown.windows(2).all(|pair| pair[0] < pair[1]), "in time order");
        assert!(!layout.days[1].strip, "three are a grid");
        assert_eq!(layout.days[1].towns, ["Annecy", "Talloires"], "the town with most photographs first");
        assert_eq!((layout.first, layout.last), (Some(at(0, 9, 0)), Some(at(1, 9, 9))));
    }

    #[test]
    fn a_days_cover_is_the_one_chosen_while_it_is_on_the_day() {
        let shots = vec![shot(1, at(0, 9, 0)), shot(2, at(0, 10, 0)), shot(3, at(1, 8, 0))];
        let mut layout = Setup::new(shots).laid();
        assert_eq!(layout.days.iter().map(|day| day.cover).collect::<Vec<_>>(), [Some(1), Some(3)], "the first");

        with_covers(&mut layout, &HashMap::from([(20_548, 2), (20_549, 1)]));
        assert_eq!(layout.days.iter().map(|day| day.cover).collect::<Vec<_>>(), [Some(2), Some(3)]);
        assert_eq!(layout.days[0].shown, [1, 2], "the order stays");
    }

    #[test]
    fn a_photograph_put_on_a_day_stands_there() {
        let shots = vec![shot(1, at(0, 9, 0)), shot(2, at(0, 10, 0)), shot(3, at(3, 8, 0))];
        let mut setup = Setup::new(shots).in_chapter("a", &[1, 2, 3]);
        setup.chapters = vec![chapter("a", None, None)];
        setup.placed.insert(2, 20_548 + 5);
        let layout = setup.laid();
        let days: Vec<(i64, Vec<i64>)> =
            layout.chapters[0].by_day.iter().map(|day| (day.day - 20_548, day.shown.clone())).collect();
        assert_eq!(days, [(0, vec![1]), (3, vec![3]), (5, vec![2])]);
        assert_eq!(layout.last, Some(at(5, 10, 0)), "its time of day is its own");
    }

    #[test]
    fn a_chapter_counts_its_photographs_by_day() {
        let shots = vec![
            shot(1, at(2, 9, 0)),
            shot(2, at(0, 23, 59)),
            shot(3, at(2, 0, 0)),
            shot(4, at(0, 0, 0)),
            shot(5, at(5, 12, 0)),
            shot(6, at(1, 9, 0)),
        ];
        let mut setup = Setup::new(shots).in_chapter("a", &[1, 2, 3, 4, 5]);
        setup.chapters = vec![chapter("a", None, None), chapter("b", None, None)];
        let layout = setup.laid();
        assert_eq!(
            layout.chapters[0].days,
            [(20_548, 2), (20_550, 2), (20_553, 1)],
            "the oldest first, a day without photographs left out, 6 is in no chapter"
        );
        assert!(layout.chapters[1].days.is_empty());
    }

    #[test]
    fn chapters_show_their_own_and_an_empty_one_is_offered_the_run_after_its_neighbour_in_their_order() {
        let mut shots: Vec<Shot> = (0..4).map(|n| shot(n, at(0, 9, n))).collect();
        shots.extend((10..13).map(|n| shot(n, at(0, 11, n))));
        shots.extend((20..22).map(|n| shot(n, at(0, 13, n))));
        shots.extend((30..32).map(|n| shot(n, at(0, 16, n))));
        let mut setup = Setup::new(shots).in_chapter("a", &[0, 1, 2, 3]).in_chapter("d", &[30, 31]);
        setup.chapters = vec![
            chapter("a", None, None),
            chapter("b", None, None),
            chapter("c", None, None),
            chapter("d", None, None),
        ];
        let layout = setup.laid();
        assert_eq!(layout.chapters.iter().map(|laid| laid.count).collect::<Vec<_>>(), [4, 0, 0, 2]);
        assert_eq!((layout.chapters[0].first, layout.chapters[0].last), (Some(at(0, 9, 0)), Some(at(0, 9, 3))));
        assert_eq!((layout.chapters[1].first, layout.chapters[1].last), (None, None));
        let (b, c) = (offered(&layout, 1, "pause").unwrap(), offered(&layout, 2, "pause").unwrap());
        assert_eq!((b.ids.clone(), b.after.as_deref()), (vec![10, 11, 12], Some("a")));
        assert_eq!((c.ids.clone(), c.after.as_deref()), (vec![20, 21], Some("a")));
        assert!(
            layout.chapters[0].offers.is_empty() && layout.chapters[3].offers.is_empty(),
            "a chapter with photographs is offered no pause"
        );
        assert_eq!(layout.loose, 5);
        assert_eq!(layout.days.len(), 1, "the five loose ones are the one day's");
    }

    #[test]
    fn a_trips_chapter_is_offered_what_was_taken_there_and_what_has_no_position_on_its_days() {
        let mut setup = Setup::new(vec![
            in_town(1, at(0, 9, 0), KYOTO),
            in_town(2, at(1, 9, 0), KYOTO),
            in_town(3, at(9, 9, 0), KYOTO),
            shot(4, at(1, 12, 0)),
            shot(5, at(8, 12, 0)),
            in_town(6, at(1, 15, 0), TOKYO),
        ])
        .in_chapter("k", &[1]);
        setup.outside = vec![in_town(50, at(2, 8, 0), KYOTO), shot(51, at(2, 9, 0)), in_town(52, at(2, 10, 0), TOKYO)];
        setup.chapters = vec![chapter("k", Some(KYOTO), Some((20_548, 20_550)))];
        let layout = setup.laid();
        let (place, days) = (offered(&layout, 0, "place").unwrap(), offered(&layout, 0, "days").unwrap());
        assert_eq!(
            place.ids,
            [2, 50],
            "taken there on its days, from the album's loose and from outside, in time order"
        );
        assert_eq!((place.first, place.last), (at(1, 9, 0), at(2, 8, 0)));
        assert_eq!(days.ids, [4, 51]);
        assert!(place.after.is_none() && days.after.is_none());
        assert_eq!(layout.chapters[0].count, 1, "what is in the chapter is not offered to it");
        assert!(!place.ids.contains(&1) && !days.ids.contains(&1));
    }

    #[test]
    fn a_place_without_days_is_kept_to_the_albums_span_or_to_the_newest_visit() {
        let mut with_album = Setup::new(vec![
            in_town(1, at(10, 9, 0), TOKYO),
            in_town(2, at(12, 9, 0), TOKYO),
            in_town(3, at(30, 9, 0), TOKYO),
        ]);
        with_album.outside = vec![
            in_town(50, at(9, 9, 0), KYOTO),
            in_town(51, at(11, 9, 0), KYOTO),
            in_town(52, at(13, 9, 0), KYOTO),
            in_town(53, at(40, 9, 0), KYOTO),
        ];
        with_album.chapters = vec![chapter("k", Some(KYOTO), None)];

        let layout = with_album.laid();
        assert_eq!(offered(&layout, 0, "place").unwrap().ids, [50, 51, 52], "day 9 to day 31: not the visit of day 40");

        let mut empty = Setup::new(Vec::new());

        empty.outside = vec![
            in_town(1, at(3, 9, 0), KYOTO),
            in_town(2, at(4, 9, 0), KYOTO),
            in_town(3, at(30, 9, 0), KYOTO),
            in_town(4, at(31, 9, 0), KYOTO),
            in_town(5, at(33, 9, 0), KYOTO),
            in_town(6, at(36, 9, 0), KYOTO),
        ];
        empty.chapters = vec![chapter("k", Some(KYOTO), None)];
        let layout = empty.laid();
        assert_eq!(
            offered(&layout, 0, "place").unwrap().ids,
            [6],
            "the newest visit is day 36, alone: 33 is three days before"
        );
        empty.outside.pop();
        assert_eq!(offered(&empty.laid(), 0, "place").unwrap().ids, [3, 4, 5]);
        assert!(offered(&empty.laid(), 0, "days").is_none(), "a place without days has none to offer by");
    }

    #[test]
    fn a_trip_offers_its_places_less_those_that_are_a_chapters_already() {
        let mut setup = Setup::new(vec![
            in_town(1, at(0, 9, 0), TOKYO),
            in_town(2, at(1, 9, 0), TOKYO),
            in_town(3, at(3, 9, 0), KYOTO),
            in_town(4, at(4, 9, 0), KYOTO),
            in_town(5, at(5, 9, 0), ("Osaka", 34.69, 135.5)),
            shot(6, at(5, 10, 0)),
            in_town(7, at(6, 9, 0), TOKYO),
        ])
        .in_chapter("t", &[1, 2]);
        setup.trip = true;
        setup.chapters = vec![chapter("t", Some(TOKYO), Some((20_548, 20_549)))];
        let layout = setup.laid();
        let names: Vec<(&str, usize, (i64, i64))> = layout
            .places
            .iter()
            .map(|place| (place.town.name.as_str(), place.ids.len(), (place.first_day, place.last_day)))
            .collect();
        assert_eq!(
            names,
            [("Kyoto", 2, (20_551, 20_552)), ("Osaka", 1, (20_553, 20_553)), ("Tokyo", 1, (20_554, 20_554))],
            "the first Tokyo is a chapter already; the return to Tokyo after Osaka is a visit of its own (TRIP-010)"
        );
        setup.trip = false;
        assert!(setup.laid().places.is_empty(), "only a trip is offered places");
        setup.trip = true;
        setup.may_change = false;
        assert!(setup.laid().places.is_empty(), "and only to who may change it");
    }

    #[test]
    fn a_chip_or_no_right_to_change_gives_no_offers_but_the_lists_stay() {
        let mut setup = Setup::new(vec![in_town(1, at(1, 9, 0), KYOTO), shot(2, at(1, 12, 0))]);
        setup.outside = vec![in_town(50, at(1, 8, 0), KYOTO)];
        setup.chapters = vec![chapter("k", Some(KYOTO), Some((20_548, 20_550))), chapter("p", None, None)];
        setup.trip = true;
        assert_eq!(setup.laid().chapters[0].offers.len(), 2);
        setup.filtered = true;
        let layout = setup.laid();
        assert!(
            layout.chapters.iter().all(|laid| laid.offers.is_empty()) && layout.places.is_empty(),
            "a chip narrows: the page is being read"
        );
        assert_eq!((layout.count, layout.loose, layout.chapters.len()), (2, 2, 2));
        setup.filtered = false;
        setup.may_change = false;
        let layout = setup.laid();
        assert!(
            layout.chapters.iter().all(|laid| laid.offers.is_empty()) && layout.places.is_empty(),
            "a reader is offered nothing"
        );
    }

    #[test]
    fn a_photograph_whose_position_is_not_read_is_not_one_without_a_position() {
        let shots = vec![shot(1, at(1, 9, 0))];
        let outside = vec![shot(50, at(1, 8, 0))];
        let chapters = vec![chapter("k", Some(KYOTO), Some((20_548, 20_550)))];
        let (of, unread) = (HashMap::new(), HashSet::from([50]));
        let layout = lay_out(&Facts {
            shots: &shots,
            chapter_of: &of,
            chapters: &chapters,
            days: &[],
            outside: &outside,
            unread: &unread,
            trip: false,
            may_change: true,
            filtered: false,
            times: &Times::default(),
            order: &HashMap::new(),
        });
        assert_eq!(offered(&layout, 0, "days").unwrap().ids, [1], "50 may have a position yet to be read");
    }

    fn report(chapter: Option<&str>, day: i64, text: &str) -> AlbumDay {
        AlbumDay { chapter: chapter.map(str::to_string), day, text: text.into(), changed: 0 }
    }

    #[test]
    fn a_chapter_reads_by_day_with_its_reports_and_written_days_in_date_order() {
        let mut shots: Vec<Shot> = (0..15).map(|n| shot(n, at(1, 9, n))).collect();
        shots.push(shot(20, at(3, 9, 0)));
        shots.push(shot(30, at(2, 9, 0)));
        let mut setup = Setup::new(shots).in_chapter("k", &(0..15).chain([20]).collect::<Vec<_>>());
        setup.chapters = vec![chapter("k", Some(KYOTO), None)];
        setup.days = vec![
            report(Some("k"), 20_549, "Temples, *all day*."),
            report(Some("k"), 20_550, "A day to write on."),
            report(None, 20_552, ""),
            report(Some("gone"), 20_550, "Kept from a chapter that went."),
            report(None, 20_550, "Packed."),
        ];
        let layout = setup.laid();
        let kyoto: Vec<(i64, usize, usize, usize, bool, &str)> = layout.chapters[0]
            .by_day
            .iter()
            .map(|day| (day.day - 20_548, day.count, day.shown.len(), day.rest, day.strip, day.report.as_str()))
            .collect();
        assert_eq!(
            kyoto,
            [
                (1, 15, 15, 0, true, "Temples, *all day*."),
                (2, 0, 0, 0, false, "A day to write on."),
                (3, 1, 1, 0, false, "")
            ]
        );
        assert_eq!(
            layout.chapters[0].by_day[0].shown,
            (0..15).collect::<Vec<_>>(),
            "the strip holds them all, in time order"
        );
        assert_eq!(layout.chapters[0].days, [(20_549, 15), (20_551, 1)], "the counts clients had stay as they were");
        let loose: Vec<(i64, usize, &str)> =
            layout.days.iter().map(|day| (day.day - 20_548, day.count, day.report.as_str())).collect();
        assert_eq!(
            loose,
            [(2, 1, "Kept from a chapter that went.\n\nPacked.")],
            "an unwritten day in none is not shown beside chapters"
        );
        assert_eq!(layout.loose, 1, "a written day holds no photograph");
    }

    #[test]
    fn every_album_but_a_trip_is_the_grid_once_it_has_photographs() {
        assert!(is_grid(AlbumKind::Album, 1) && is_grid(AlbumKind::Wedding, 3));
        assert!(!is_grid(AlbumKind::Trip, 3), "a trip keeps its page");
        assert!(
            !is_grid(AlbumKind::Album, 0) && !is_grid(AlbumKind::Wedding, 0),
            "an empty album keeps its start page"
        );
    }

    #[test]
    fn the_grids_dividers_are_the_chapters_in_order_and_no_chapter_last() {
        let chapters = [chapter("a", None, None), chapter("b", None, None), chapter("c", None, None)];
        let of: HashMap<i64, String> =
            [(1, "b"), (2, "a"), (3, "b"), (5, "gone")].into_iter().map(|(id, key)| (id, key.to_string())).collect();
        let sections = grid_sections(&chapters, &of, &[1, 2, 3, 4, 5]);
        let laid: Vec<(Option<&str>, &[i64])> =
            sections.iter().map(|section| (section.chapter.as_deref(), section.ids.as_slice())).collect();
        assert_eq!(laid, vec![(Some("a"), &[2][..]), (Some("b"), &[1, 3][..]), (None, &[4, 5][..])]);
        assert!(
            grid_sections(&chapters, &HashMap::new(), &[1, 2]).is_empty(),
            "nothing in a chapter: the grid by date"
        );
    }

    #[test]
    fn a_route_is_the_sum_of_its_legs_as_the_crow_flies() {
        assert_eq!(route_km(&[]), 0);
        assert_eq!(route_km(&[(35.0, 135.0)]), 0);

        assert!((350..400).contains(&route_km(&[(35.0116, 135.7681), (35.6895, 139.6917)])));
        assert_eq!(route_km(&[(35.0, 135.0), (35.0, 135.0), (35.0, 135.0)]), 0, "no leg where none moves");
    }

    #[test]
    fn the_cover_is_a_pick_then_the_most_stars_then_numas_best_and_never_a_reject() {
        use crate::catalog::{Flag, Photo};
        let photo = |id: i64, flag, rating, suggested: Option<f32>| Photo {
            id,
            path: std::path::PathBuf::from(format!("/p/{id}.raf")),
            mtime: 0,
            taken: None,
            rating,
            flag,
            label: crate::catalog::Label::None,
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
            suggested,
            edited: false,
            aspect: None,
        };
        let (first, starred, best, pick, reject) = (
            photo(1, Flag::None, 0, None),
            photo(2, Flag::None, 4, None),
            photo(3, Flag::None, 0, Some(4.5)),
            photo(4, Flag::Picked, 1, None),
            photo(5, Flag::Rejected, 5, None),
        );
        assert_eq!(cover([&first, &best, &starred, &pick, &reject]).map(|p| p.id), Some(4));
        assert_eq!(cover([&first, &best, &starred, &reject]).map(|p| p.id), Some(2));
        assert_eq!(cover([&first, &best, &reject]).map(|p| p.id), Some(3));
        assert_eq!(cover([&reject]).map(|p| p.id), None);
    }

    #[test]
    fn an_offer_adds_the_days_best_twenty_in_time_order_and_keeps_the_rest_for_show_all() {

        let shots: Vec<Shot> = (0..57)
            .map(|n| {
                let rank = match n {
                    3 | 30 | 50 => Some((true, 0, false, 0)),
                    10..=14 => Some((false, 4, false, 0)),
                    40 => None,
                    _ => Some((false, 0, false, i64::from(n))),
                };
                Shot { rank, ..shot(n.into(), 1_000 + i64::from(n)) }
            })
            .collect();
        let found = offer("days", shots.iter().collect()).unwrap();
        assert_eq!(found.ids.len(), 57, "Show All still has every one");
        assert_eq!(found.best.len(), BEST_OFFERED);
        for must in [3, 30, 50, 10, 11, 12, 13, 14] {
            assert!(found.best.contains(&must), "{must}: a pick or four stars is among the best");
        }
        assert!(!found.best.contains(&40), "a reject is never offered first");
        assert!(found.best.windows(2).all(|pair| pair[0] < pair[1]), "in time order");

        assert!(found.best.contains(&56) && !found.best.contains(&0));
    }

    fn day_shot(id: i64, taken: i64, camera: &str) -> DayShot {
        DayShot { id, taken, camera: camera.into() }
    }

    #[test]
    fn a_drag_offers_the_shift_that_puts_the_camera_there() {

        let day = [
            day_shot(10, at(0, 3, 30), "B||"),
            day_shot(11, at(0, 4, 10), "B||"),
            day_shot(1, at(0, 9, 0), "A||"),
            day_shot(2, at(0, 10, 0), "A||"),
            day_shot(3, at(0, 11, 0), "A||"),
        ];

        assert_eq!(shift_offer(&day, 10, 3), Some(7 * 3600), "a whole number of hours where one fits");

        assert_eq!(shift_offer(&day, 11, 4), Some(7 * 3600));

        let close =
            [day_shot(1, at(0, 9, 0), "A||"), day_shot(2, at(0, 9, 4), "A||"), day_shot(9, at(0, 9, 30), "B||")];
        assert_eq!(shift_offer(&close, 9, 1), Some(at(0, 9, 2) - at(0, 9, 30)));

        assert_eq!(shift_offer(&day, 2, 3), None);
        let one = [day_shot(1, at(0, 9, 0), "A||"), day_shot(2, at(0, 10, 0), "A||")];
        assert_eq!(shift_offer(&one, 2, 0), None, "its neighbours are its own camera");
        let unknown = [day_shot(1, at(0, 9, 0), ""), day_shot(2, at(0, 10, 0), "A||")];
        assert_eq!(shift_offer(&unknown, 1, 1), None);
        assert_eq!((shift_words(7 * 3600), shift_words(-192)), ("+7 h".to_string(), "−3 min 12 s".to_string()));
    }

    #[test]
    fn a_day_keeps_its_own_order_and_newcomers_stand_by_time() {
        let taken: HashMap<i64, i64> = [(1, 100), (2, 200), (3, 300), (4, 250), (5, 50)].into();
        let none = HashMap::new();
        assert_eq!(in_own_order(vec![1, 2, 3], &none, &taken), (vec![1, 2, 3], false));
        let order: HashMap<i64, i64> = [(3, 0), (1, 1), (2, 2)].into();
        assert_eq!(in_own_order(vec![1, 2, 3], &order, &taken), (vec![3, 1, 2], true));

        assert_eq!(in_own_order(vec![1, 2, 3, 4, 5], &order, &taken), (vec![5, 4, 3, 1, 2], true));

        let mut setup = Setup::new(vec![shot(1, at(0, 9, 0)), shot(2, at(0, 10, 0)), shot(3, at(1, 9, 0))]);
        setup.order = [(2, 0), (1, 1)].into();
        let laid = setup.laid();
        let days: Vec<(Vec<i64>, bool)> = laid.days.iter().map(|day| (day.shown.clone(), day.ordered)).collect();
        assert_eq!(days, [(vec![2, 1], true), (vec![3], false)]);
    }
}
