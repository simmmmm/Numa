use crate::album_page::MOST_OFFERED;
use crate::catalog::AlbumChapter;
use crate::chapters::{self, day_of, Shot, Town, SHOWN};

pub const GAP: i64 = 2;

pub const NEAR: i64 = 7;

#[derive(Debug, Clone, PartialEq)]
pub struct Proposed {
    pub name: String,

    pub place: Option<Town>,
    pub first_day: i64,
    pub last_day: i64,

    pub ids: Vec<i64>,

    pub shown: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {

    pub name: String,

    pub chapters: Vec<Proposed>,
    pub count: usize,

    pub placed: bool,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn date(day: i64) -> (i64, usize, i64) {
    let (year, month, date) = crate::import::civil(day * 86_400);
    (year, (month as usize).clamp(1, 12), date as i64)
}

pub fn days_named(first: i64, last: i64, year: bool) -> String {
    let ((y1, m1, d1), (y2, m2, d2)) = (date(first), date(last));
    let end = if year { format!(" {y2}") } else { String::new() };
    if y1 != y2 {
        return format!("{d1} {} {y1} – {d2} {} {y2}", MONTHS[m1 - 1], MONTHS[m2 - 1]);
    }
    match (first == last, m1 == m2) {
        (true, _) if !year => crate::album_export::day_name(first),
        (true, _) => format!("{d1} {}{end}", MONTHS[m1 - 1]),
        (false, true) => format!("{d1}–{d2} {}{end}", MONTHS[m1 - 1]),
        (false, false) => format!("{d1} {} – {d2} {}{end}", MONTHS[m1 - 1], MONTHS[m2 - 1]),
    }
}

pub fn propose(shots: &[Shot]) -> Proposal {
    let places = chapters::places_of(shots);
    let mut chapters: Vec<(Proposed, Vec<Shot>)> = places
        .iter()
        .map(|offered| {
            let mine = shots.iter().filter(|shot| offered.ids.contains(&shot.id)).cloned().collect();
            let proposed = Proposed {
                name: offered.town.name.clone(),
                place: Some(offered.town.clone()),
                first_day: offered.first_day,
                last_day: offered.last_day,
                ids: Vec::new(),
                shown: Vec::new(),
            };
            (proposed, mine)
        })
        .collect();
    let mut left: Vec<Shot> = Vec::new();
    for shot in shots.iter().filter(|shot| shot.town.is_none()) {
        match place_of_day(&chapters, day_of(shot.taken)) {
            Some(at) => chapters[at].1.push(shot.clone()),
            None => left.push(shot.clone()),
        }
    }
    for (first_day, last_day, mine) in by_gaps(left) {
        let proposed = Proposed {
            name: days_named(first_day, last_day, false),
            place: None,
            first_day,
            last_day,
            ids: Vec::new(),
            shown: Vec::new(),
        };
        chapters.push((proposed, mine));
    }
    let mut made: Vec<Proposed> = chapters
        .into_iter()
        .map(|(mut proposed, mut mine)| {
            mine.sort_by_key(|shot| (shot.taken, shot.id));

            if let (Some(first), Some(last)) = (mine.first(), mine.last()) {
                proposed.first_day = proposed.first_day.min(day_of(first.taken));
                proposed.last_day = proposed.last_day.max(day_of(last.taken));
            }
            proposed.ids = mine.iter().map(|shot| shot.id).collect();
            proposed.shown = chapters::shown(&mine, SHOWN);
            proposed
        })
        .collect();
    let first_of = |chapter: &Proposed| {
        shots.iter().filter(|shot| chapter.ids.contains(&shot.id)).map(|shot| shot.taken).min().unwrap_or(i64::MAX)
    };
    made.sort_by_cached_key(|chapter| (first_of(chapter), chapter.name.clone()));
    Proposal { name: trip_name(shots, &made), count: shots.len(), placed: !places.is_empty(), chapters: made }
}

fn place_of_day(chapters: &[(Proposed, Vec<Shot>)], day: i64) -> Option<usize> {

    let that_day = |(_, mine): &(Proposed, Vec<Shot>)| mine.iter().filter(|shot| day_of(shot.taken) == day).count();
    let busiest = (0..chapters.len())
        .map(|at| (that_day(&chapters[at]), at))
        .filter(|(count, _)| *count > 0)
        .max_by_key(|&(count, at)| (count, std::cmp::Reverse(at)));
    if let Some((_, at)) = busiest {
        return Some(at);
    }
    let holding = (0..chapters.len())
        .filter(|&at| (chapters[at].0.first_day..=chapters[at].0.last_day).contains(&day))
        .min_by_key(|&at| (chapters[at].0.last_day - chapters[at].0.first_day, at));

    let apart = |at: usize| (chapters[at].0.first_day - day).max(day - chapters[at].0.last_day);
    holding.or_else(|| {
        (0..chapters.len())
            .filter(|&at| chapters[at].0.place.is_some() && apart(at) == 1)
            .min_by_key(|&at| (chapters[at].0.first_day, at))
    })
}

fn by_gaps(mut shots: Vec<Shot>) -> Vec<(i64, i64, Vec<Shot>)> {
    shots.sort_by_key(|shot| (shot.taken, shot.id));
    let mut parts: Vec<(i64, i64, Vec<Shot>)> = Vec::new();
    for shot in shots {
        let day = day_of(shot.taken);
        match parts.last_mut() {
            Some((_, last, mine)) if day - *last < GAP => {
                *last = day;
                mine.push(shot);
            }
            _ => parts.push((day, day, vec![shot])),
        }
    }
    parts
}

fn trip_name(shots: &[Shot], chapters: &[Proposed]) -> String {
    let positions: Vec<(f64, f64)> =
        shots.iter().filter_map(|shot| shot.town.as_ref()).map(|town| (town.latitude, town.longitude)).collect();
    let mut towns: Vec<&str> = Vec::new();
    for town in chapters.iter().filter_map(|chapter| chapter.place.as_ref()) {

        if !towns.contains(&town.name.as_str()) {
            towns.push(&town.name);
        }
    }
    let named = match towns.len() {
        0 => None,
        1..=3 => Some(crate::places::joined(&towns)),
        _ => crate::places::from_positions(&positions).last().cloned(),
    };
    named.unwrap_or_else(|| {
        let days: Vec<i64> = shots.iter().map(|shot| day_of(shot.taken)).collect();
        match (days.iter().min(), days.iter().max()) {
            (Some(&first), Some(&last)) => days_named(first, last, true),
            _ => "New Trip".to_string(),
        }
    })
}

fn km(town: &Town, place: (f64, f64)) -> f64 {
    let x = (place.1 - town.longitude).to_radians() * ((town.latitude + place.0) / 2.0).to_radians().cos();
    let y = (place.0 - town.latitude).to_radians();
    6371.0 * (x * x + y * y).sqrt()
}

pub fn candidates(
    chapter: Option<&AlbumChapter>,
    day: Option<i64>,
    pool: &[&Shot],
    album_span: Option<(i64, i64)>,
) -> Vec<i64> {
    let place = chapter.and_then(|chapter| chapter.place.as_ref()).map(|place| (place.latitude, place.longitude));
    let span = album_span.map(|(first, last)| (day_of(first) - 1, day_of(last) + 1));
    let week = album_span.map(|(first, last)| (day_of(first) - NEAR, day_of(last) + NEAR));
    let days = day.map(|day| (day, day)).or_else(|| chapter.and_then(|chapter| chapter.days));
    let on = |shot: &Shot, days: Option<(i64, i64)>| {
        days.is_some_and(|(first, last)| (first..=last).contains(&day_of(shot.taken)))
    };
    let wanted = |shot: &&&Shot| match (days, place) {
        (Some(_), _) if day.is_some() => on(shot, days),
        (Some(_), Some(here)) => on(shot, days) || chapters::taken_there(shot, here, span),
        (Some(_), None) => on(shot, days),
        (None, Some(here)) => chapters::taken_there(shot, here, week),
        (None, None) => on(shot, span),
    };
    let mut found: Vec<&Shot> = pool.iter().filter(wanted).copied().collect();
    let far = |shot: &Shot| match (place, &shot.town) {
        (Some(here), Some(town)) => km(town, here),
        (Some(_), None) => f64::MAX,
        (None, _) => 0.0,
    };
    found.sort_by(|a, b| far(a).total_cmp(&far(b)).then((a.taken, a.id).cmp(&(b.taken, b.id))));
    found.truncate(MOST_OFFERED);
    found.iter().map(|shot| shot.id).collect()
}

pub fn nearest_first(day: i64, album: &[Shot], here: impl Fn(i64) -> bool) -> Vec<i64> {
    let mut found: Vec<&Shot> = album.iter().filter(|shot| !(here(shot.id) && day_of(shot.taken) == day)).collect();
    found.sort_by_key(|shot| ((day_of(shot.taken) - day).abs(), shot.taken, shot.id));
    found.truncate(MOST_OFFERED);
    found.iter().map(|shot| shot.id).collect()
}

#[cfg(test)]
mod tests;
