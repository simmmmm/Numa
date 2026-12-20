use std::collections::{HashMap, HashSet};

use super::{AlbumChapter, AlbumKind, Catalog, ChapterPlace, Filter, Flag, Photo};
use crate::album_page::{
    grid_sections, is_grid, lay_out, place_dates, town_at, Facts, GridSection, Layout, PlaceDates,
};
use crate::chapters::{Shot, Town};

pub const NO_CHAPTER: &str = "none";

#[derive(Debug, Clone, Copy, Default)]
pub struct PageAsked {
    pub picks_only: bool,
    pub min_rating: u8,
    pub outside: bool,
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct RemovedDay {
    pub chapter: Option<String>,
    pub day: i64,

    pub text: Option<String>,
    pub photos: Vec<i64>,
    pub days: Option<(i64, i64)>,
    pub times: Option<(i64, i64)>,
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct DaysChanged {

    pub added: Vec<(String, i64)>,

    pub removed: Vec<RemovedDay>,
}

pub struct AlbumPage {
    pub key: String,
    pub name: String,
    pub kind: AlbumKind,

    pub text: String,

    pub grid: bool,

    pub sections: Vec<GridSection>,

    pub photos: Vec<Photo>,
    pub captions: HashMap<i64, String>,
    pub chapters: Vec<AlbumChapter>,

    pub layout: Layout,

    pub unread: Vec<i64>,
}

pub(super) fn when(photo: &Photo) -> i64 {
    photo.taken.unwrap_or(photo.mtime)
}

pub(super) type Memo = HashMap<(u32, u32), Option<Town>>;

impl Catalog {

    pub(super) fn chapter_clause(&self, album: &str, chapter: &str) -> Result<String, String> {
        let plain = |key: &str| !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric());
        let keys: Vec<String> =
            self.chapters(album)?.into_iter().map(|chapter| chapter.key).filter(|key| plain(key)).collect();
        if chapter == NO_CHAPTER {

            return Ok(match keys.is_empty() {
                true => String::new(),
                false => format!(
                    " AND p.id NOT IN (SELECT photo_id FROM chapter_photos WHERE chapter IN ('{}'))",
                    keys.join("','")
                ),
            });
        }
        Ok(match keys.iter().any(|key| key == chapter) {
            true => format!(" AND p.id IN (SELECT photo_id FROM chapter_photos WHERE chapter = '{chapter}')"),
            false => " AND 0".to_string(),
        })
    }

    pub(super) fn album_photos(&self, key: &str, asked: &PageAsked) -> Result<Vec<Photo>, String> {
        let filter = Filter {
            album: Some(key.to_string()),
            flag: asked.picks_only.then_some(Flag::Picked),
            min_rating: asked.min_rating,
            ..Filter::default()
        };
        let mut photos = self.photos_everywhere(&filter)?;
        photos.sort_by_key(|photo| (when(photo), photo.id));
        Ok(photos)
    }

    pub(super) fn outside_album(&self, inside: &HashSet<i64>) -> Result<Vec<Photo>, String> {
        let mut outside = Vec::new();
        for library in self.libraries()? {

            let Ok(photos) = self.photos(library.id, &Filter::default()) else { continue };
            outside.extend(photos.into_iter().filter(|photo| !inside.contains(&photo.id)));
        }
        Ok(outside)
    }

    pub(super) fn shots(
        &self,
        photos: &[Photo],
        captions: &HashMap<i64, String>,
        memo: &mut Memo,
        unread: &mut HashSet<i64>,
    ) -> Result<Vec<Shot>, String> {
        let (spots, waiting) = self.where_taken(photos)?;
        unread.extend(waiting.iter().map(|photo| photo.id));
        let shot = |photo: &Photo| Shot {
            id: photo.id,
            taken: when(photo),
            town: town_at(spots.get(&photo.id).map(|&(latitude, longitude)| (latitude as f32, longitude as f32)), memo),
            captioned: captions.contains_key(&photo.id),
            picked: photo.flag == Flag::Picked,
            rank: crate::folder_card::rank_of(photo),
        };
        Ok(photos.iter().map(shot).collect())
    }

    pub fn album_page(&self, key: &str, asked: &PageAsked) -> Result<AlbumPage, String> {
        let name = self
            .albums()?
            .into_iter()
            .find(|(have, _)| have == key)
            .map(|(_, name)| name)
            .ok_or("There is no such album.")?;
        let (kind, chapters) = (self.album_kind_shown(key)?, self.chapters(key)?);
        let filtered = asked.picks_only || asked.min_rating > 0;
        let photos = self.album_photos(key, asked)?;

        let all: Vec<Photo> = if filtered { self.album_photos(key, &PageAsked::default())? } else { Vec::new() };
        let whole = if filtered { &all } else { &photos };
        let times: Vec<i64> = whole.iter().map(when).collect();
        let grid = is_grid(kind, times.len());
        if grid && chapters.is_empty() {
            let layout = Layout {
                count: photos.len(),
                picks: 0,
                first: times.iter().min().copied(),
                last: times.iter().max().copied(),
                chapters: Vec::new(),
                days: Vec::new(),
                loose: 0,
                places: Vec::new(),
                times: Vec::new(),
            };
            let text = self.album_text(key)?;
            return Ok(AlbumPage {
                key: key.to_string(),
                name,
                kind,
                text,
                grid: true,
                sections: Vec::new(),
                photos,
                captions: HashMap::new(),
                chapters,
                layout,
                unread: Vec::new(),
            });
        }
        let ids: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
        let captions = self.captions_of(&ids)?;
        let chapter_of = self.chapter_of(key)?;

        let outside = match asked.outside && !filtered && chapters.iter().any(|chapter| chapter.place.is_some()) {
            true => self.outside_album(&ids.iter().copied().collect())?,
            false => Vec::new(),
        };
        let (mut memo, mut unread) = (Memo::new(), HashSet::new());
        let mut shots = self.shots(&photos, &captions, &mut memo, &mut unread)?;
        let others = self.shots(&outside, &HashMap::new(), &mut memo, &mut unread)?;
        let days = self.album_days(key)?;
        let mut times = self.album_times(key)?;
        let order = self.order_of(key)?;
        let mut chapter_of = chapter_of;

        if kind == AlbumKind::Trip && !filtered {
            for away in crate::home::album_sync::away(self, key) {
                let id = -away.id;
                shots.push(Shot { id, taken: away.taken, town: None, captioned: false, picked: false, rank: None });
                if let Some(chapter) = away.chapter.filter(|chapter| chapters.iter().any(|have| &have.key == chapter)) {
                    chapter_of.insert(id, chapter);
                }
                if let Some(day) = away.placed {
                    times.placed.insert(id, day);
                }
            }
        }

        let laid_unread: HashSet<i64> =
            unread.iter().copied().chain(shots.iter().filter(|shot| shot.id < 0).map(|shot| shot.id)).collect();
        let layout = lay_out(&Facts {
            shots: &shots,
            chapter_of: &chapter_of,
            chapters: &chapters,
            days: &days,
            outside: &others,
            unread: &laid_unread,
            trip: kind == AlbumKind::Trip,
            may_change: true,
            filtered,
            times: &times,
            order: &order,
        });
        let mut layout = layout;
        crate::album_page::with_covers(&mut layout, &self.day_covers(key)?);
        let mut chapters = chapters;
        crate::album_page::widen_days(&mut chapters, &layout);
        let mut unread: Vec<i64> = unread.into_iter().collect();
        unread.sort_unstable();
        let sections = match grid {
            true => grid_sections(&chapters, &chapter_of, &ids),
            false => Vec::new(),
        };
        Ok(AlbumPage {
            key: key.to_string(),
            name,
            kind,
            text: self.album_text(key)?,
            grid,
            sections,
            photos,
            captions,
            chapters,
            layout,
            unread,
        })
    }

    pub fn grid_sections(&self, album: &str, ids: &[i64]) -> Result<Vec<GridSection>, String> {
        if self.album_kind_shown(album)? == AlbumKind::Trip {
            return Ok(Vec::new());
        }
        Ok(grid_sections(&self.chapters(album)?, &self.chapter_of(album)?, ids))
    }

    pub fn take_places(&self, key: &str) -> Result<Vec<AlbumChapter>, String> {
        let page = self.album_page(key, &PageAsked::default())?;
        let mut made = Vec::new();
        for offered in &page.layout.places {
            let place = ChapterPlace {
                name: offered.town.name.clone(),
                latitude: offered.town.latitude,
                longitude: offered.town.longitude,
            };
            let chapter =
                self.add_chapter(key, &offered.town.name, Some(place), Some((offered.first_day, offered.last_day)))?;
            self.put_in_chapter(key, Some(&chapter.key), &offered.ids)?;
            made.push(chapter);
        }
        Ok(made)
    }

    pub fn add_next_day(&self, album: &str, chapter: Option<&str>) -> Result<i64, String> {
        let page = self.album_page(album, &PageAsked::default())?;
        let at = chapter
            .map(|key| {
                page.chapters.iter().position(|have| have.key == key).ok_or("That chapter is not in this album.")
            })
            .transpose()?;
        let today = crate::chapters::day_of(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs() as i64),
        );
        let day = crate::album_page::next_day(&page.layout, at, today);
        match at {

            Some(at) => {
                let first = page.chapters[at]
                    .days
                    .map(|(first, _)| first)
                    .or_else(|| page.layout.chapters[at].by_day.first().map(|day| day.day))
                    .unwrap_or(day);
                self.set_chapter_days(&page.chapters[at].key, Some((first.min(day), day)))?;
                self.add_day(album, chapter, day)?;
            }
            None => self.add_day(album, None, day)?,
        }
        Ok(day)
    }

    pub fn picker_day(&self, album: &str, chapter: &str) -> Result<Option<i64>, String> {
        let page = self.album_page(album, &PageAsked::default())?;
        let own = self.chapter(chapter)?.and_then(|chapter| chapter.days).map(|(first, _)| first);
        Ok(own.or_else(|| {
            page.chapters
                .iter()
                .position(|have| have.key == chapter)
                .and_then(|at| crate::album_page::picker_day(&page.layout, at))
        }))
    }

    pub fn place_dates(&self, album: &str) -> Result<Vec<PlaceDates>, String> {
        let page = self.album_page(album, &PageAsked::default())?;
        if page.grid {
            return Ok(Vec::new());
        }
        Ok(place_dates(&self.chapters(album)?, &page.layout))
    }

    pub fn set_added_days(&self, album: &str, wanted: &[(String, i64)]) -> Result<DaysChanged, String> {
        let places = self.place_dates(album)?;
        let tx = self.home.unchecked_transaction().map_err(super::text)?;
        let mut changed = DaysChanged::default();
        for place in &places {
            for slot in &place.dates {
                match (slot.added, wanted.iter().any(|(chapter, day)| *chapter == place.chapter && *day == slot.day)) {
                    (false, true) => {
                        self.add_day(album, Some(&place.chapter), slot.day)?;
                        changed.added.push((place.chapter.clone(), slot.day));
                    }
                    (true, false) => changed.removed.push(self.take_day(album, Some(&place.chapter), slot.day)?),
                    _ => {}
                }
            }
        }
        tx.commit().map_err(super::text)?;
        Ok(changed)
    }

    pub fn undo_added_days(&self, album: &str, changed: &DaysChanged) -> Result<(), String> {
        let tx = self.home.unchecked_transaction().map_err(super::text)?;
        for (chapter, day) in &changed.added {
            self.remove_day(album, Some(chapter), *day)?;
        }
        for removed in changed.removed.iter().rev() {
            self.put_back_day(album, removed)?;
        }
        tx.commit().map_err(super::text)
    }

    pub fn take_day(&self, album: &str, chapter: Option<&str>, day: i64) -> Result<RemovedDay, String> {
        let page = self.album_page(album, &PageAsked::default())?;
        let laid = match chapter {
            Some(key) => page
                .chapters
                .iter()
                .position(|have| have.key == key)
                .map(|at| &page.layout.chapters[at].by_day)
                .ok_or("That chapter is not in this album.")?,
            None => &page.layout.days,
        };

        let laid = laid.iter().find(|have| have.day == day);
        let text = self
            .album_days(album)?
            .into_iter()
            .find(|have| have.chapter.as_deref() == chapter && have.day == day)
            .map(|have| have.text);
        let kept = chapter.map(|key| self.chapter_named(key)).transpose()?;
        let removed = RemovedDay {
            chapter: chapter.map(str::to_string),
            day,
            text,
            photos: laid.filter(|_| chapter.is_some()).map(|laid| laid.shown.clone()).unwrap_or_default(),
            days: kept.as_ref().and_then(|kept| kept.days),
            times: kept.as_ref().and_then(|kept| kept.times),
        };
        self.remove_day(album, chapter, day)?;
        if let Some(key) = chapter {
            self.take_from_chapter(key, &removed.photos)?;
        }
        Ok(removed)
    }

    pub fn put_back_day(&self, album: &str, removed: &RemovedDay) -> Result<(), String> {
        let chapter = removed.chapter.as_deref();
        if let Some(key) = chapter {
            self.set_chapter_span(key, removed.days, removed.times)?;
            self.put_in_chapter(album, Some(key), &removed.photos)?;
        }
        if let Some(text) = &removed.text {
            self.add_day(album, chapter, removed.day)?;
            self.set_day_report(album, chapter, removed.day, text)?;
        }
        Ok(())
    }

    pub fn move_day(&self, album: &str, chapter: Option<&str>, from: i64, to: i64) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        let page = self.album_page(album, &PageAsked::default())?;
        let laid = match chapter {
            Some(key) => page
                .chapters
                .iter()
                .position(|have| have.key == key)
                .map(|at| &page.layout.chapters[at].by_day)
                .ok_or("That chapter is not in this album.")?,
            None => &page.layout.days,
        };
        if laid.iter().any(|have| have.day == from && have.count > 0) {
            return Err("A day with photos keeps the date they were taken.".into());
        }
        if let Some(row) =
            self.album_days(album)?.into_iter().find(|have| have.chapter.as_deref() == chapter && have.day == from)
        {
            self.remove_day(album, chapter, from)?;
            self.add_day(album, chapter, to)?;
            let there = self
                .album_days(album)?
                .into_iter()
                .find(|have| have.chapter.as_deref() == chapter && have.day == to)
                .map(|have| have.text)
                .unwrap_or_default();
            self.set_day_report(album, chapter, to, &super::joined(&there, &row.text))?;
        } else if chapter.is_none() {
            self.add_day(album, None, to)?;
        }
        if let Some(key) = chapter {
            let days = self.chapter_named(key)?.days.map_or((to, to), |(first, last)| (first.min(to), last.max(to)));
            self.set_chapter_days(key, Some(days))?;
        }
        Ok(())
    }

    fn chapter_named(&self, chapter: &str) -> Result<AlbumChapter, String> {
        self.chapter(chapter)?.ok_or_else(|| "There is no such chapter.".to_string())
    }

    pub fn add_to_chapter(&self, chapter: &str, photo_ids: &[i64]) -> Result<Vec<i64>, String> {
        let chapter = self.chapter_named(chapter)?;
        let before: HashSet<i64> =
            self.album_photos(&chapter.album, &PageAsked::default())?.iter().map(|photo| photo.id).collect();
        let mut new: Vec<i64> = photo_ids.iter().copied().filter(|id| !before.contains(id)).collect();
        new.sort_unstable();
        new.dedup();
        self.put_in_chapter(&chapter.album, Some(&chapter.key), photo_ids)?;
        Ok(new)
    }

    pub fn take_from_chapter(&self, chapter: &str, photo_ids: &[i64]) -> Result<(), String> {
        let chapter = self.chapter_named(chapter)?;
        let there = self.chapter_of(&chapter.album)?;
        let out: Vec<i64> = photo_ids.iter().copied().filter(|id| there.get(id) == Some(&chapter.key)).collect();
        self.put_in_chapter(&chapter.album, None, &out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Clock, Library};
    use super::*;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, UNIX_EPOCH};

    const DAY: i64 = 86_400;

    const START: i64 = 1_775_304_000;
    const TOKYO: (f64, f64) = (35.6895, 139.6917);
    const KYOTO: (f64, f64) = (35.0211, 135.7538);

    fn frame(folder: &Path, name: &str, at: i64) {
        std::fs::create_dir_all(folder).unwrap();
        let file = std::fs::File::create(folder.join(name)).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(at as u64)).unwrap();
    }

    fn trip(tag: &str) -> (Catalog, Vec<i64>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("numa-album-page-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (folder, name, at) in [
            ("One", "T1.JPG", START),
            ("One", "T2.JPG", START + 600),
            ("Two", "T3.JPG", START + DAY),
            ("Two", "K1.JPG", START + 7 * DAY),
            ("One", "K2.JPG", START + 7 * DAY + 300),
            ("One", "N1.JPG", START + 7 * DAY + 900),
        ] {
            frame(&dir.join(folder), name, at);
        }
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let libraries: Vec<Library> =
            ["One", "Two"].iter().map(|folder| catalog.add_library(&dir.join(folder)).unwrap()).collect();
        let mut ids = HashMap::new();
        for library in &libraries {
            catalog.sync_library(library).unwrap();
            for photo in catalog.photos(library.id, &Filter::default()).unwrap() {
                ids.insert(photo.path.file_name().unwrap().to_string_lossy().to_string(), (photo.id, photo.mtime));
            }
        }
        let at = |name: &str| ids[name];
        let placed = |names: &[&str], (latitude, longitude): (f64, f64)| -> Vec<(i64, i64, Option<(f64, f64)>)> {
            names.iter().map(|name| (at(name).0, at(name).1, Some((latitude, longitude)))).collect()
        };
        catalog.keep_where(&placed(&["T1.JPG", "T2.JPG", "T3.JPG"], TOKYO)).unwrap();
        catalog.keep_where(&placed(&["K1.JPG", "K2.JPG"], KYOTO)).unwrap();
        catalog.keep_where(&[(at("N1.JPG").0, at("N1.JPG").1, None)]).unwrap();
        let order =
            ["T1.JPG", "T2.JPG", "T3.JPG", "K1.JPG", "K2.JPG", "N1.JPG"].iter().map(|name| at(name).0).collect();
        (catalog, order, dir)
    }

    fn asked() -> PageAsked {
        PageAsked { outside: true, ..PageAsked::default() }
    }

    #[test]
    fn a_trip_reads_by_day_with_its_towns_and_every_other_album_is_the_grid() {
        let (catalog, ids, dir) = trip("days");
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        catalog.set_caption(ids[0], "From the hotel roof.").unwrap();

        assert!(catalog.album_page(&album, &asked()).unwrap().grid);
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
        let page = catalog.album_page(&album, &asked()).unwrap();
        assert!(!page.grid && page.unread.is_empty());
        assert_eq!(
            (page.name.as_str(), page.kind, page.layout.count, page.layout.loose),
            ("Japan", AlbumKind::Trip, 6, 6)
        );
        let days: Vec<(usize, Vec<String>)> =
            page.layout.days.iter().map(|day| (day.count, day.towns.clone())).collect();
        assert_eq!(
            days,
            [(2, vec!["Tokyo".to_string()]), (1, vec!["Tokyo".to_string()]), (3, vec!["Kyoto".to_string()])]
        );
        assert_eq!(page.captions.get(&ids[0]).map(String::as_str), Some("From the hotel roof."));
        assert_eq!(
            page.photos.iter().map(|photo| photo.id).collect::<Vec<_>>(),
            ids,
            "the oldest first, across libraries"
        );
        assert!(catalog.album_page("no-such-album", &asked()).is_err());

        catalog.set_album_text(&album, "Two weeks, *mostly* rain.").unwrap();
        catalog.add_day(&album, None, START / DAY + 3).unwrap();
        let page = catalog.album_page(&album, &asked()).unwrap();
        assert_eq!(page.text, "Two weeks, *mostly* rain.");
        assert_eq!(
            page.layout.days.iter().map(|day| day.count).collect::<Vec<_>>(),
            [2, 1, 0, 3],
            "the written day stands between the second and the third"
        );
        catalog.remove_day(&album, None, START / DAY + 3).unwrap();

        catalog.set_album_kind(&album, AlbumKind::Album).unwrap();
        let grid = catalog.album_page(&album, &asked()).unwrap();
        assert!(grid.grid && grid.sections.is_empty() && grid.layout.days.is_empty() && grid.layout.count == 6);
        assert_eq!(grid.text, "Two weeks, *mostly* rain.", "the grid has the album's text too");
        let kyoto = catalog.add_chapter(&album, "Kyoto", None, None).unwrap();
        catalog.put_in_chapter(&album, Some(&kyoto.key), &ids[3..5]).unwrap();
        let grid = catalog.album_page(&album, &asked()).unwrap();
        let dividers: Vec<(Option<String>, usize)> =
            grid.sections.iter().map(|section| (section.chapter.clone(), section.ids.len())).collect();
        assert!(grid.grid);
        assert_eq!(dividers, [(Some(kyoto.key), 2), (None, 4)], "the chapter, then In No Chapter");

        catalog.set_album_kind(&album, AlbumKind::Wedding).unwrap();
        assert!(catalog.album_page(&album, &asked()).unwrap().grid);
        let empty = catalog.create_album("Later").unwrap();
        assert!(!catalog.album_page(&empty, &asked()).unwrap().grid);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_deleted_album_comes_back_whole_and_a_move_to_a_chapter_undoes() {
        let (catalog, ids, dir) = trip("kept");
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Wedding).unwrap();
        let vows = catalog.add_chapter(&album, "Vows", None, Some((START / DAY, START / DAY + 1))).unwrap();
        let party = catalog.add_chapter(&album, "Party", None, None).unwrap();
        let was = catalog.move_to_chapter(&album, Some(&vows.key), &ids[..3]).unwrap();
        assert!(was.iter().all(|(_, chapter)| chapter.is_none()));
        catalog.move_to_chapter(&album, Some(&party.key), &ids[3..4]).unwrap();
        let moved = catalog.move_to_chapter(&album, Some(&party.key), &ids[..1]).unwrap();
        catalog.put_back_chapters(&album, &moved).unwrap();
        assert_eq!(catalog.chapter_of(&album).unwrap().get(&ids[0]), Some(&vows.key), "Undo puts it back in Vows");
        catalog.set_album_text(&album, "The whole day.").unwrap();
        catalog.set_chapter_words(&vows.key, "In the garden.").unwrap();
        catalog.place_on_day(&album, &ids[4..5], Some(START / DAY + 5)).unwrap();

        let losses = catalog.album_losses(&album).unwrap();
        assert_eq!(
            (losses.photos, losses.chapters, losses.words, losses.at_home),
            (ids.len(), 8, true, false),
            "the wedding's six and two"
        );
        let read = |catalog: &Catalog| {
            let page = catalog.album_page(&album, &asked()).unwrap();
            let sections: Vec<(Option<String>, Vec<i64>)> =
                page.sections.iter().map(|section| (section.chapter.clone(), section.ids.clone())).collect();
            (
                page.name,
                page.kind,
                page.text,
                page.chapters,
                page.photos.iter().map(|photo| photo.id).collect::<Vec<_>>(),
                sections,
                catalog.placed_of(&album).unwrap(),
            )
        };
        let before = read(&catalog);
        let kept = catalog.delete_album_kept(&album).unwrap();
        assert!(catalog.album_page(&album, &asked()).is_err() && catalog.chapters(&album).unwrap().is_empty());

        let kept: crate::catalog::AlbumKept = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        catalog.restore_album(&kept).unwrap();
        assert_eq!(read(&catalog), before);
        assert!(catalog.restore_album(&kept).is_err(), "not twice");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cameras_shift_and_a_days_own_order_reach_the_page_and_the_export() {
        let (catalog, ids, dir) = trip("shift-order");
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();

        for (at, camera) in [(0, "FUJIFILM|X-T5|1"), (1, "FUJIFILM|X-T5|1"), (2, "SONY|ILCE-7M4|9")] {
            let (open, local) = catalog.photo(ids[at]).unwrap();
            open.conn
                .execute(
                    "UPDATE photos SET camera = ?1, camera_time = COALESCE(taken, mtime), taken = COALESCE(taken, mtime) WHERE id = ?2",
                    rusqlite::params![camera, local],
                )
                .unwrap();
        }
        let days = |catalog: &Catalog| -> Vec<(Vec<i64>, bool)> {
            let page = catalog.album_page(&album, &asked()).unwrap();
            page.layout.days.iter().map(|day| (day.shown.clone(), day.ordered)).collect()
        };
        assert_eq!(days(&catalog)[..2], [(vec![ids[0], ids[1]], false), (vec![ids[2]], false)]);

        const SONY: &str = "SONY|ILCE-7M4|9";
        let shift = -(DAY - 300);
        assert_eq!(catalog.shift_camera(SONY, shift).unwrap(), None);
        assert_eq!(days(&catalog)[0], (vec![ids[0], ids[2], ids[1]], false));
        let plan = catalog.album_export_plan(&album, crate::album_export::Folders::OneFolder, false).unwrap();
        assert_eq!(plan.files.iter().map(|file| file.id).take(3).collect::<Vec<_>>(), [ids[0], ids[2], ids[1]]);
        let listed = catalog.clocks_of(Some(&ids)).unwrap();
        let sony = listed.iter().find(|camera| camera.key == SONY).unwrap();
        assert_eq!((sony.photos, sony.clock), (1, Some(Clock { seconds: shift, applied: true })));

        let was = catalog.shift_camera(SONY, 60).unwrap();
        assert_eq!(catalog.camera_clock(SONY), Some(Clock { seconds: shift + 60, applied: true }));
        catalog.set_camera_clock(SONY, was).unwrap();
        assert_eq!(catalog.camera_clock(SONY).map(|clock| clock.seconds), Some(shift));

        catalog.set_camera_clock(SONY, Some(Clock { seconds: shift, applied: false })).unwrap();
        catalog.shift_camera(SONY, 120).unwrap();
        assert_eq!(catalog.camera_clock(SONY), Some(Clock { seconds: 120, applied: true }));

        catalog.set_camera_clock(SONY, None).unwrap();
        assert_eq!(days(&catalog)[..2], [(vec![ids[0], ids[1]], false), (vec![ids[2]], false)], "Reset");
        let offer = catalog.shift_offer(&album, &[ids[0], ids[1], ids[2]], ids[2], 1).unwrap();
        assert!(offer.is_some_and(|(camera, seconds)| camera == SONY && seconds < 0));
        assert!(catalog.set_camera_clock("", Some(Clock { seconds: 60, applied: true })).is_err(), "no camera named");

        let was = catalog.set_day_order(&album, &[ids[1], ids[0]]).unwrap();
        assert_eq!(days(&catalog)[0], (vec![ids[1], ids[0]], true));
        let plan = catalog.album_export_plan(&album, crate::album_export::Folders::OneFolder, false).unwrap();
        assert_eq!(plan.files.iter().map(|file| file.id).take(2).collect::<Vec<_>>(), [ids[1], ids[0]]);
        let reset = catalog.reset_day_order(&album, &[ids[0], ids[1]]).unwrap();
        assert_eq!(days(&catalog)[0], (vec![ids[0], ids[1]], false));
        catalog.put_back_order(&album, &reset).unwrap();
        assert_eq!(days(&catalog)[0].0, [ids[1], ids[0]], "Undo of Reset");

        let before = catalog.order_of(&album).unwrap();
        let kept = catalog.delete_album_kept(&album).unwrap();
        assert!(catalog.order_of(&album).unwrap().is_empty());
        catalog.restore_album(&kept).unwrap();
        assert_eq!(catalog.order_of(&album).unwrap(), before);
        catalog.put_back_order(&album, &was).unwrap();
        assert!(catalog.order_of(&album).unwrap().is_empty(), "Undo of the drag");

        catalog.set_day_order(&album, &[ids[1], ids[0]]).unwrap();
        catalog.set_in_album(&album, &ids[..1], false).unwrap();
        assert_eq!(catalog.order_of(&album).unwrap().keys().copied().collect::<Vec<_>>(), [ids[1]]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn set_dates_opens_on_the_nearest_known_date() {
        let (catalog, ids, dir) = trip("picker-day");
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
        catalog.take_places(&album).unwrap();
        let first = START / DAY;
        let tokyo = catalog.chapters(&album).unwrap()[0].key.clone();
        assert_eq!(catalog.picker_day(&album, &tokyo).unwrap(), Some(first), "its own first day");

        catalog.add_chapter(&album, "Osaka", None, None).unwrap();
        let osaka = catalog.chapters(&album).unwrap().last().unwrap().key.clone();
        let before = catalog
            .album_page(&album, &asked())
            .unwrap()
            .layout
            .chapters
            .iter()
            .rev()
            .skip(1)
            .find_map(|chapter| chapter.by_day.last().map(|day| day.day));
        assert_eq!(catalog.picker_day(&album, &osaka).unwrap(), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn chapters_move_and_days_are_added_dated_and_removed_with_undo() {
        let (catalog, ids, dir) = trip("day-ops");
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
        catalog.take_places(&album).unwrap();
        let keys = |catalog: &Catalog| -> Vec<String> {
            catalog.chapters(&album).unwrap().into_iter().map(|chapter| chapter.name).collect()
        };
        let kyoto = catalog.chapters(&album).unwrap()[1].key.clone();
        catalog.move_chapter(&kyoto, 0).unwrap();
        assert_eq!(keys(&catalog), ["Kyoto", "Tokyo"], "moved by hand, and the page keeps it");
        let tokyo = catalog.chapters(&album).unwrap()[1].key.clone();
        let first = START / DAY;
        let days = |catalog: &Catalog| -> Vec<(i64, usize, bool)> {
            let page = catalog.album_page(&album, &asked()).unwrap();
            page.layout.chapters[1].by_day.iter().map(|day| (day.day - first, day.count, day.removable)).collect()
        };
        assert_eq!(days(&catalog), [(0, 2, true), (1, 1, true)]);

        assert_eq!(catalog.add_next_day(&album, Some(&tokyo)).unwrap(), first + 2);
        assert_eq!(catalog.chapter(&tokyo).unwrap().unwrap().days, Some((first, first + 2)));

        catalog.move_day(&album, Some(&tokyo), first + 2, first + 4).unwrap();
        assert_eq!(days(&catalog), [(0, 2, true), (1, 1, true), (4, 0, true)]);
        assert_eq!(catalog.chapter(&tokyo).unwrap().unwrap().days, Some((first, first + 4)));
        assert!(catalog.move_day(&album, Some(&tokyo), first, first + 9).is_err(), "a day with photos keeps its date");

        let removed = catalog.take_day(&album, Some(&tokyo), first + 1).unwrap();
        assert_eq!(removed.photos, [ids[2]]);
        let page = catalog.album_page(&album, &asked()).unwrap();
        assert_eq!((page.layout.chapters[1].count, page.layout.count), (2, 6), "out of the chapter, in the album");
        catalog.put_back_day(&album, &removed).unwrap();
        assert_eq!(catalog.album_page(&album, &asked()).unwrap().layout.chapters[1].count, 3);

        catalog.set_day_report(&album, Some(&tokyo), first, "Arrived in rain.").unwrap();
        let removed = catalog.take_day(&album, Some(&tokyo), first).unwrap();
        assert_eq!(catalog.chapter(&tokyo).unwrap().unwrap().days, Some((first, first + 4)));
        assert!(catalog.album_days(&album).unwrap().iter().all(|day| day.day != first));
        catalog.put_back_day(&album, &removed).unwrap();
        assert_eq!(
            catalog.album_days(&album).unwrap().iter().find(|day| day.day == first).unwrap().text,
            "Arrived in rain."
        );
        assert_eq!(days(&catalog)[0], (0, 2, true));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn five_days(tag: &str) -> (Catalog, Vec<i64>, PathBuf, String, String, i64) {
        let (catalog, ids, dir) = trip(tag);
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
        catalog.take_places(&album).unwrap();
        let tokyo = catalog.chapters(&album).unwrap()[0].key.clone();
        let first = START / DAY;
        catalog.set_chapter_days(&tokyo, Some((first, first + 4))).unwrap();
        (catalog, ids, dir, album, tokyo, first)
    }

    fn tokyo_days(catalog: &Catalog, album: &str, first: i64) -> Vec<i64> {
        catalog.album_page(album, &asked()).unwrap().layout.chapters[0]
            .by_day
            .iter()
            .map(|day| day.day - first)
            .collect()
    }

    #[test]
    fn dates_make_no_days_so_the_quiet_days_of_before_are_gone() {

        let (catalog, _, dir, album, tokyo, first) = five_days("quiet-gone");
        catalog.set_day_report(&album, Some(&tokyo), first + 3, "Rain all day.").unwrap();
        assert_eq!(tokyo_days(&catalog, &album, first), [0, 1, 3], "the quiet days 2 and 4 are not on the page");
        assert_eq!(catalog.chapter(&tokyo).unwrap().unwrap().days, Some((first, first + 4)), "nothing stored moved");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn add_days_lists_each_date_added_or_free_and_a_skipped_day_keeps_the_dates() {
        let (catalog, ids, dir, album, tokyo, first) = five_days("add-days");
        catalog.set_day_report(&album, Some(&tokyo), first + 1, "**Tram 28**\n\nThen the castle.").unwrap();
        let places = catalog.place_dates(&album).unwrap();
        let slots: Vec<(i64, bool, Option<i64>, &str)> =
            places[0].dates.iter().map(|slot| (slot.day - first, slot.added, slot.photo, slot.line.as_str())).collect();
        assert_eq!(places[0].days, Some((first, first + 4)));
        assert_eq!((slots[0].0, slots[0].1, slots[0].2.is_some()), (0, true, true), "a day with photographs is added");
        assert_eq!(
            (slots[1].1, slots[1].2, slots[1].3),
            (true, Some(ids[2]), "Tram 28"),
            "an added date: its first photo and first line"
        );
        assert_eq!(
            &slots[2..],
            [(2, false, None, ""), (3, false, None, ""), (4, false, None, "")],
            "a free date carries nothing"
        );

        let wanted =
            |days: &[i64]| -> Vec<(String, i64)> { days.iter().map(|day| (tokyo.clone(), first + day)).collect() };
        let mut ticked = wanted(&[0, 1, 3]);
        ticked.extend(
            catalog.place_dates(&album).unwrap()[1]
                .dates
                .iter()
                .filter(|slot| slot.added)
                .map(|slot| (catalog.chapters(&album).unwrap()[1].key.clone(), slot.day)),
        );
        let changed = catalog.set_added_days(&album, &ticked).unwrap();
        assert_eq!(changed.added, wanted(&[3]));
        assert_eq!(tokyo_days(&catalog, &album, first), [0, 1, 3]);
        assert_eq!(
            catalog.chapter(&tokyo).unwrap().unwrap().days,
            Some((first, first + 4)),
            "the place keeps its dates"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_untick_in_add_days_removes_the_day_and_undo_brings_it_back() {
        let (catalog, ids, dir, album, tokyo, first) = five_days("untick");
        catalog.set_day_report(&album, Some(&tokyo), first + 1, "Tram 28.").unwrap();

        let mut wanted: Vec<(String, i64)> = catalog
            .place_dates(&album)
            .unwrap()
            .iter()
            .flat_map(|place| {
                place.dates.iter().filter(|slot| slot.added).map(|slot| (place.chapter.clone(), slot.day))
            })
            .collect();
        wanted.retain(|(chapter, day)| !(*chapter == tokyo && *day == first + 1));
        wanted.push((tokyo.clone(), first + 4));
        let changed = catalog.set_added_days(&album, &wanted).unwrap();
        assert_eq!((changed.added.len(), changed.removed.len()), (1, 1));
        assert_eq!(tokyo_days(&catalog, &album, first), [0, 4]);
        let page = catalog.album_page(&album, &asked()).unwrap();
        assert_eq!(
            (page.layout.chapters[0].count, page.layout.count),
            (2, 6),
            "its words go, its photo stays in the album"
        );
        assert!(catalog.album_days(&album).unwrap().iter().all(|day| day.text.is_empty()));
        assert_eq!(catalog.chapter(&tokyo).unwrap().unwrap().days, Some((first, first + 4)));

        catalog.undo_added_days(&album, &changed).unwrap();
        assert_eq!(tokyo_days(&catalog, &album, first), [0, 1]);
        assert_eq!(catalog.album_page(&album, &asked()).unwrap().layout.chapters[0].by_day[1].shown, [ids[2]]);
        assert_eq!(catalog.album_days(&album).unwrap()[0].text, "Tram 28.");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_weddings_chapters_are_offered_times_and_a_time_offers_what_was_taken_in_it() {
        let (catalog, ids, dir) = trip("times");
        let album = catalog.create_album("Wedding").unwrap();
        catalog.set_in_album(&album, &ids[..2], true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Wedding).unwrap();
        let page = catalog.album_page(&album, &asked()).unwrap();
        let ready = page.chapters[0].key.clone();
        assert_eq!(
            page.layout.times,
            [(ready.clone(), START, START + 959)],
            "the run of photos before the first pause, at least a pause long"
        );
        catalog.set_chapter_times(&ready, Some((START - 3600, START + 3600))).unwrap();
        let chapter = catalog.chapter(&ready).unwrap().unwrap();
        assert_eq!(
            (chapter.times, chapter.days),
            (Some((START - 3600, START + 3600)), Some((START / DAY, START / DAY)))
        );
        let page = catalog.album_page(&album, &asked()).unwrap();
        let offer = &page.layout.chapters[0].offers[0];
        assert_eq!((offer.why, offer.ids.clone(), offer.first), ("times", ids[..2].to_vec(), START - 3600));
        assert!(page.layout.chapters[0].by_day.is_empty(), "clock times lay out no empty days");
        assert!(!page.layout.times.iter().any(|(key, _, _)| *key == ready), "a chapter with times is offered none");
        catalog.set_chapter_days(&ready, Some((START / DAY, START / DAY + 1))).unwrap();
        assert_eq!(catalog.chapter(&ready).unwrap().unwrap().times, None, "dates take the clock times' place");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_trip_offers_its_places_and_taking_them_makes_the_chapters() {
        let (catalog, ids, dir) = trip("places");
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        assert!(catalog.album_page(&album, &asked()).unwrap().layout.places.is_empty(), "an album offers no places");
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
        let offered: Vec<(String, usize)> = catalog
            .album_page(&album, &asked())
            .unwrap()
            .layout
            .places
            .iter()
            .map(|place| (place.town.name.clone(), place.ids.len()))
            .collect();
        assert_eq!(offered, [("Tokyo".to_string(), 3), ("Kyoto".to_string(), 2)]);
        let made = catalog.take_places(&album).unwrap();
        assert_eq!(made.iter().map(|chapter| chapter.name.as_str()).collect::<Vec<_>>(), ["Tokyo", "Kyoto"]);
        let page = catalog.album_page(&album, &asked()).unwrap();
        assert_eq!(page.layout.chapters.iter().map(|chapter| chapter.count).collect::<Vec<_>>(), [3, 2]);
        assert!(
            page.layout.places.is_empty()
                && page.chapters.iter().all(|chapter| chapter.place.is_some() && chapter.days.is_some())
        );

        assert_eq!((page.layout.loose, page.layout.chapters[0].offers.len()), (1, 0));
        let offer = &page.layout.chapters[1].offers[0];
        assert_eq!((offer.why, offer.ids.clone()), ("days", vec![ids[5]]));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_place_is_offered_what_was_taken_there_outside_the_album_only_when_that_is_read() {
        let (catalog, ids, dir) = trip("outside");
        let album = catalog.create_album("Japan").unwrap();

        catalog.set_in_album(&album, &ids[..1], true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
        catalog.take_places(&album).unwrap();
        let offered = |outside: bool| -> Vec<i64> {
            catalog.album_page(&album, &PageAsked { outside, ..PageAsked::default() }).unwrap().layout.chapters[0]
                .offers
                .iter()
                .flat_map(|offer| offer.ids.clone())
                .collect()
        };
        assert_eq!(offered(true), [ids[1]], "taken there on the chapter's day; the frame of the day after is not");
        assert!(offered(false).is_empty(), "nothing outside the album is read");

        let tokyo = catalog.chapters(&album).unwrap()[0].key.clone();
        assert_eq!(catalog.add_to_chapter(&tokyo, &[ids[0], ids[1]]).unwrap(), [ids[1]]);
        assert_eq!(catalog.album_page(&album, &asked()).unwrap().layout.chapters[0].count, 2);
        catalog.take_from_chapter(&tokyo, &[ids[1]]).unwrap();
        let page = catalog.album_page(&album, &asked()).unwrap();
        assert_eq!((page.layout.chapters[0].count, page.layout.loose, page.layout.count), (1, 1, 2));
        assert!(catalog.add_to_chapter("no-such-chapter", &ids).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wedding_is_offered_the_parts_of_its_day_and_a_chip_offers_nothing() {
        let (catalog, ids, dir) = trip("wedding");
        let album = catalog.create_album("Emma & Noah").unwrap();
        catalog.set_in_album(&album, &ids[..2], true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Wedding).unwrap();
        let page = catalog.album_page(&album, &asked()).unwrap();
        assert_eq!(page.chapters.len(), 6);

        let offer = &page.layout.chapters[0].offers[0];
        assert_eq!((offer.why, offer.ids.clone()), ("pause", ids[..2].to_vec()));
        assert!(page.layout.chapters[1].offers.is_empty());
        catalog.set_flag(ids[0], Flag::Picked).unwrap();
        let picks = catalog.album_page(&album, &PageAsked { picks_only: true, outside: true, min_rating: 0 }).unwrap();
        assert_eq!((picks.photos.len(), picks.layout.count), (1, 1));
        assert!(
            picks.layout.chapters.iter().all(|chapter| chapter.offers.is_empty()),
            "a narrowed page is read, not built"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_photograph_not_read_for_its_place_yet_is_said_and_is_in_no_town() {
        let (catalog, ids, dir) = trip("unread");
        frame(&dir.join("Two"), "NEW.JPG", START + 2 * DAY);
        let two = catalog.libraries().unwrap().into_iter().find(|library| library.path.ends_with("Two")).unwrap();
        catalog.sync_library(&two).unwrap();
        let new = catalog
            .photos(two.id, &Filter::default())
            .unwrap()
            .into_iter()
            .find(|photo| photo.path.ends_with("NEW.JPG"))
            .unwrap()
            .id;
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
        catalog.set_in_album(&album, &[ids[0], new], true).unwrap();
        let page = catalog.album_page(&album, &asked()).unwrap();
        assert_eq!(page.unread, [new]);
        assert!(page.layout.days[1].towns.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore]
    fn reading_a_page_among_fifteen_thousand_photographs() {
        use super::super::AtHome;
        let dir = std::env::temp_dir().join(format!("numa-album-page-{}-many", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let mut ids = Vec::new();
        for folder in ["One", "Two"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            let library = catalog.add_library(&dir.join(folder)).unwrap();
            let rows: Vec<AtHome> = (0..7_500i64)
                .map(|n| AtHome {
                    path: format!("{folder}{n:05}.JPG"),
                    id: format!("{folder}{n}"),
                    size: 1,
                    mtime: START + n * 600,
                    taken: Some(START + n * 600),
                    rating: 0,
                    flag: Flag::None,
                    caption: String::new(),
                    label: Default::default(),
                    info: Default::default(),
                    time: None,
                })
                .collect();
            catalog.add_at_home(library.id, &rows).unwrap();
            let photos = catalog.photos(library.id, &Filter::default()).unwrap();

            let placed: Vec<(i64, f64, f64)> = photos
                .iter()
                .enumerate()
                .filter(|(n, _)| n % 3 != 2)
                .map(|(n, photo)| if n % 3 == 0 { (photo.id, TOKYO.0, TOKYO.1) } else { (photo.id, KYOTO.0, KYOTO.1) })
                .collect();
            catalog.set_positions(&placed).unwrap();
            ids.extend(photos.iter().map(|photo| photo.id));
        }
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids[..300], true).unwrap();
        catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
        catalog.take_places(&album).unwrap();
        for outside in [false, true] {
            let mut times: Vec<u128> = (0..5)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let page = catalog.album_page(&album, &PageAsked { outside, ..PageAsked::default() }).unwrap();
                    assert_eq!(page.layout.count, 300);
                    start.elapsed().as_millis()
                })
                .collect();
            times.sort_unstable();
            println!(
                "album_page among {} photographs, outside {outside}: {} ms (median of 5: {times:?})",
                ids.len(),
                times[2]
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_grid_shows_one_chapter_or_what_is_in_none() {
        let (catalog, ids, dir) = trip("filter");
        let album = catalog.create_album("Japan").unwrap();
        catalog.set_in_album(&album, &ids, true).unwrap();
        let tokyo = catalog.add_chapter(&album, "Tokyo", None, None).unwrap().key;
        let kyoto = catalog.add_chapter(&album, "Kyoto", None, None).unwrap().key;
        catalog.add_to_chapter(&tokyo, &ids[..3]).unwrap();
        catalog.add_to_chapter(&kyoto, &ids[3..5]).unwrap();
        let shown = |chapter: &str| -> Vec<i64> {
            let mut found: Vec<i64> = catalog
                .photos_everywhere(&Filter {
                    album: Some(album.clone()),
                    chapter: Some(chapter.to_string()),
                    ..Filter::default()
                })
                .unwrap()
                .iter()
                .map(|photo| photo.id)
                .collect();
            found.sort_by_key(|id| ids.iter().position(|have| have == id));
            found
        };
        assert_eq!(shown(&tokyo), ids[..3], "across both libraries");
        assert_eq!(shown(&kyoto), ids[3..5]);
        assert_eq!(shown(NO_CHAPTER), ids[5..]);
        assert!(shown("x' OR 1=1 --").is_empty() && shown("another-album's").is_empty());

        catalog.remove_chapter(&kyoto).unwrap();
        assert_eq!(shown(NO_CHAPTER), ids[3..]);

        let everything = catalog.photos_everywhere(&Filter { chapter: Some(tokyo), ..Filter::default() }).unwrap();
        assert_eq!(everything.len(), 6);
        let _ = std::fs::remove_dir_all(dir);
    }
}
