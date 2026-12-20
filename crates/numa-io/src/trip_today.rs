use crate::album_page::route_km;
use crate::catalog::{AlbumChapter, AlbumKind, Catalog, PageAsked};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnderWay {

    pub day: i64,
    pub of: i64,

    pub here: Option<usize>,

    pub chapter: Option<usize>,

    pub next: Option<usize>,
}

pub fn here_now(chapters: &[AlbumChapter], today: i64) -> Option<usize> {
    chapters.iter().position(|chapter| chapter.place.is_some() && holds(chapter, today))
}

fn holds(chapter: &AlbumChapter, today: i64) -> bool {
    chapter.days.is_some_and(|(first, last)| first <= today && today <= last)
}

pub fn under_way(chapters: &[AlbumChapter], today: i64) -> Option<UnderWay> {
    let first = chapters.iter().filter_map(|chapter| chapter.days.map(|(first, _)| first)).min()?;
    let last = chapters.iter().filter_map(|chapter| chapter.days.map(|(_, last)| last)).max()?;
    if today < first || last < today {
        return None;
    }
    let next = chapters
        .iter()
        .enumerate()
        .filter(|(_, chapter)| chapter.place.is_some())
        .filter_map(|(at, chapter)| chapter.days.filter(|(starts, _)| *starts > today).map(|(starts, _)| (starts, at)))
        .min()
        .map(|(_, at)| at);
    Some(UnderWay {
        day: today - first + 1,
        of: last - first + 1,
        here: here_now(chapters, today),
        chapter: chapters.iter().position(|chapter| holds(chapter, today)),
        next,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct TodayPhoto {
    pub id: i64,

    pub whose: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TripToday {
    pub album: String,
    pub name: String,
    pub day: i64,
    pub of: i64,

    pub here: Option<String>,

    pub chapter: Option<String>,

    pub photos: Vec<TodayPhoto>,

    pub report: String,

    pub next: Option<(String, i64)>,

    pub places: (usize, usize),
    pub km: i64,
    pub count: usize,
}

impl Catalog {

    pub fn trip_today(&self, today: i64) -> Result<Option<TripToday>, String> {
        let kinds = self.album_kinds_shown()?;
        let mut best: Option<(i64, String, String, Vec<AlbumChapter>, UnderWay)> = None;
        for (key, name) in self.albums()? {
            if kinds.get(&key) != Some(&AlbumKind::Trip) {
                continue;
            }
            let chapters = self.chapters(&key)?;
            let Some(way) = under_way(&chapters, today) else { continue };
            let started = today - way.day;
            if best.as_ref().is_none_or(|(was, ..)| started > *was) {
                best = Some((started, key, name, chapters, way));
            }
        }
        let Some((_, key, name, chapters, way)) = best else { return Ok(None) };
        let page = self.album_page(&key, &PageAsked::default())?;
        let whose = crate::home::album_sync::whose(self, &key);
        let chapter = way.chapter.map(|at| chapters[at].key.clone());
        let days = page.layout.chapters.iter().flat_map(|laid| laid.by_day.iter()).chain(page.layout.days.iter());
        let mut ids: Vec<i64> = Vec::new();
        let mut report = String::new();
        for day in days.filter(|day| day.day == today) {
            ids.extend(&day.shown);
            if report.is_empty() {
                report = day.report.clone();
            }
        }

        if report.is_empty() {
            report = self
                .album_days(&key)?
                .into_iter()
                .find(|day| day.day == today && day.chapter == chapter)
                .map(|day| day.text)
                .unwrap_or_default();
        }
        let taken: std::collections::HashMap<i64, i64> =
            page.photos.iter().map(|photo| (photo.id, photo.taken.unwrap_or(photo.mtime))).collect();
        ids.sort_by_key(|id| (taken.get(id).copied().unwrap_or(i64::MAX), *id));
        ids.dedup();
        let photos = ids
            .into_iter()
            .map(|id| TodayPhoto { id, whose: (id < 0).then(|| whose.get(&(-id).to_string()).cloned()).flatten() })
            .collect();
        let laid = &page.layout.chapters;
        let with_place = || chapters.iter().zip(laid).filter(|(chapter, _)| chapter.place.is_some());
        let been: Vec<(f64, f64)> = with_place()
            .filter(|(_, laid)| laid.count > 0)
            .filter_map(|(chapter, _)| chapter.place.as_ref().map(|place| (place.latitude, place.longitude)))
            .collect();
        Ok(Some(TripToday {
            album: key,
            name,
            day: way.day,
            of: way.of,
            here: way.here.and_then(|at| chapters[at].place.as_ref().map(|place| place.name.clone())),
            chapter,
            photos,
            report,
            next: way.next.and_then(|at| {
                Some((chapters[at].place.as_ref()?.name.clone(), chapters[at].days.map(|(first, _)| first)?))
            }),
            places: (been.len(), with_place().count()),
            km: route_km(&been),
            count: page.layout.count,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ChapterPlace;

    fn chapter(key: &str, place: bool, days: Option<(i64, i64)>) -> AlbumChapter {
        AlbumChapter {
            key: key.into(),
            album: "a".into(),
            name: key.into(),
            place: place.then(|| ChapterPlace { name: key.into(), latitude: 38.0, longitude: -9.0 }),
            days,
            words: String::new(),
            times: None,
        }
    }

    #[test]
    fn a_trip_is_under_way_while_its_chapters_dates_hold_today() {
        let trip = [
            chapter("lisbon", true, Some((100, 104))),
            chapter("sintra", true, Some((105, 106))),
            chapter("porto", true, Some((108, 113))),
        ];
        let way = under_way(&trip, 105).unwrap();
        assert_eq!((way.day, way.of, way.here, way.next), (6, 14, Some(1), Some(2)));

        let gap = under_way(&trip, 107).unwrap();
        assert_eq!((gap.day, gap.here, gap.chapter, gap.next), (8, None, None, Some(2)));
        assert_eq!(under_way(&trip, 99), None);
        assert_eq!(under_way(&trip, 114), None);
        assert_eq!(under_way(&trip, 113).unwrap().next, None, "the last day has no next place");
    }

    #[test]
    fn a_trip_without_places_is_under_way_but_has_no_here_now() {
        let trip = [chapter("one", false, Some((10, 12)))];
        let way = under_way(&trip, 11).unwrap();
        assert_eq!((way.here, way.chapter), (None, Some(0)));
        assert_eq!(here_now(&trip, 11), None);
        assert_eq!(under_way(&[chapter("undated", true, None)], 11), None);
    }
}
