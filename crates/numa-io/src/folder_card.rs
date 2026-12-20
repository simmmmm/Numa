use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::{Catalog, Filter, Flag, Photo, Sort};
use crate::moments;

pub const MOSAIC: usize = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shot {
    pub id: i64,
    pub path: PathBuf,
    pub mtime: i64,
    pub edits: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {

    pub photos: usize,
    pub first: Option<i64>,
    pub last: Option<i64>,

    pub mosaic: Vec<Shot>,
}

pub fn best<'a>(photos: impl IntoIterator<Item = &'a Photo>) -> Option<&'a Photo> {
    let mut best: Option<&Photo> = None;
    for photo in photos.into_iter().filter(|photo| photo.flag != Flag::Rejected) {

        if best.is_none_or(|had| rank(photo) > rank(had)) {
            best = Some(photo);
        }
    }
    best
}

pub fn cover<'a>(photos: impl IntoIterator<Item = &'a Photo>) -> Option<&'a Photo> {
    let photos: Vec<&Photo> = photos.into_iter().filter(|photo| photo.flag != Flag::Rejected).collect();
    let twin_of = crate::analysis::twins(
        photos.iter().map(|photo| (photo.id, photo.path.as_path(), photo.taken)),
        crate::raw::is_raw,
    );
    let mut lifted: std::collections::HashMap<i64, Rank> = std::collections::HashMap::new();
    for photo in &photos {
        let to = twin_of.get(&photo.id).copied().unwrap_or(photo.id);
        let had = lifted.entry(to).or_insert(rank(photo));
        *had = (*had).max(rank(photo));
    }

    let sharp = |photo: &Photo| !photo.path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("hif"));
    let mut best: Option<(&Photo, (bool, Rank))> = None;
    for photo in photos.into_iter().filter(|photo| !twin_of.contains_key(&photo.id)) {
        let key = (sharp(photo), lifted[&photo.id]);

        if best.is_none_or(|(_, had)| key > had) {
            best = Some((photo, key));
        }
    }
    best.map(|(photo, _)| photo)
}

pub type Rank = (bool, u8, bool, i64);

fn rank(photo: &Photo) -> Rank {
    let suggested = photo.suggested.map_or(i64::MIN, |score| (score * 1000.0) as i64);
    (photo.flag == Flag::Picked, photo.rating, photo.best_of_burst, suggested)
}

pub fn rank_of(photo: &Photo) -> Option<Rank> {
    (photo.flag != Flag::Rejected).then(|| rank(photo))
}

fn when(photo: &Photo) -> i64 {
    photo.taken.unwrap_or(photo.mtime)
}

pub fn mosaic(photos: &[Photo]) -> Vec<&Photo> {
    mosaic_shown(photos, |_| true)
}

const TRIES: usize = 16;

pub fn mosaic_shown(photos: &[Photo], mut shows: impl FnMut(&Photo) -> bool) -> Vec<&Photo> {
    let mut sorted: Vec<&Photo> = photos.iter().filter(|photo| photo.flag != Flag::Rejected).collect();
    sorted.sort_by_key(|photo| when(photo));
    let runs = sorted.len().min(MOSAIC);

    let quarters: Vec<Vec<&Photo>> = (0..runs)
        .map(|run| {
            let mut quarter = sorted[run * sorted.len() / runs..(run + 1) * sorted.len() / runs].to_vec();
            quarter.sort_by_key(|photo| std::cmp::Reverse(rank(photo)));
            quarter
        })
        .collect();
    let mut tried: HashSet<i64> = HashSet::new();
    let mut chosen: Vec<&Photo> = Vec::new();
    for run in 0..runs {

        let nearest = (0..2 * runs).filter_map(|step| {
            let offset = (step as isize + 1) / 2 * if step % 2 == 1 { 1 } else { -1 };
            usize::try_from(run as isize + offset).ok().filter(|at| *at < runs)
        });
        let found = nearest.into_iter().find_map(|at| {
            quarters[at]
                .iter()
                .filter(|photo| !chosen.iter().any(|had| had.id == photo.id))
                .take(TRIES)
                .find(|photo| tried.insert(photo.id) && shows(photo))
                .copied()
        });
        chosen.extend(found);
    }
    chosen.sort_by_key(|photo| when(photo));
    chosen
}

pub fn of(photos: &[Photo], kept: &HashSet<i64>) -> Card {
    let shot = |photo: &Photo| Shot { id: photo.id, path: photo.path.clone(), mtime: photo.mtime, edits: None };
    Card {
        photos: moments::summary(photos, kept).photos,
        first: photos.iter().map(when).min(),
        last: photos.iter().map(when).max(),
        mosaic: mosaic(photos).into_iter().map(shot).collect(),
    }
}

pub fn read(catalog: &Catalog, library: i64, kept: &HashSet<i64>) -> Result<Card, String> {
    let filter = Filter { sort: Sort::Captured, ..Filter::default() };
    let photos = catalog.photos(library, &filter)?;
    let mut card = of(&photos, kept);
    for shot in &mut card.mosaic {
        shot.edits = catalog.edits_json(shot.id).ok().flatten();
    }
    Ok(card)
}

pub fn read_shown(catalog: &Catalog, library: i64, kept: &HashSet<i64>, root: &Path) -> Result<(Card, usize), String> {
    let filter = Filter { sort: Sort::Captured, ..Filter::default() };
    let photos = catalog.photos(library, &filter)?;
    let mut made = 0;
    let shot_of = |photo: &Photo| Shot {
        id: photo.id,
        path: photo.path.clone(),
        mtime: photo.mtime,
        edits: catalog.edits_json(photo.id).ok().flatten(),
    };
    let chosen = mosaic_shown(&photos, |photo| match keep_picture(root, library, &shot_of(photo)) {
        Some(new) => {
            made += usize::from(new);
            true
        }
        None => false,
    });
    let mosaic: Vec<Shot> = chosen.into_iter().map(shot_of).collect();
    let card = Card { mosaic, ..of(&photos, kept) };
    keep_pictures(root, library, &card);
    Ok((card, made))
}

impl Card {

    pub fn facts(&self, year: Option<i64>) -> String {
        let photos = match self.photos {
            0 => "No photos".to_string(),
            n => count(n, "photo", "photos"),
        };
        match (self.first, self.last) {
            (Some(first), Some(last)) => format!("{photos} \u{b7} {}", dates(first, last, year)),
            _ => photos,
        }
    }

    pub fn year(&self) -> Option<i64> {
        self.last.map(|last| crate::import::civil(last).0)
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn dates(first: i64, last: i64, year: Option<i64>) -> String {
    let ((y1, m1, d1), (y2, m2, d2)) = (crate::import::civil(first), crate::import::civil(last));
    let date = |y: i64, m: u32, d: u32, with_year: bool| {
        let base = format!("{d} {}", MONTHS[m as usize - 1]);
        if with_year {
            format!("{base} {y}")
        } else {
            base
        }
    };
    let (from_year, to_year) = (y1 != y2 || year != Some(y1), year != Some(y2));
    if (y1, m1, d1) == (y2, m2, d2) {
        return date(y1, m1, d1, to_year);
    }

    let from_year = from_year && y1 != y2;
    format!("{}\u{2009}\u{2013}\u{2009}{}", date(y1, m1, d1, from_year), date(y2, m2, d2, to_year))
}

pub fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{} {many}", grouped(n as i64)),
    }
}

pub fn grouped(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(digit);
    }
    out
}

pub fn dir() -> PathBuf {
    numa_core::paths::data_dir().join("folder-cards")
}

fn file(root: &Path, library: i64) -> PathBuf {
    root.join(format!("{library}.json"))
}

pub fn keep(root: &Path, library: i64, card: &Card) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    let text = serde_json::to_vec(card).map_err(std::io::Error::other)?;
    let path = file(root, library);
    let part = path.with_extension("json.part");
    std::fs::write(&part, text)?;
    std::fs::rename(part, path)
}

pub fn kept(root: &Path, library: i64) -> Option<Card> {
    serde_json::from_slice(&std::fs::read(file(root, library)).ok()?).ok()
}

pub const PICTURE_EDGE: u32 = 640;

pub fn picture(root: &Path, library: i64, shot: &Shot) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (shot.mtime, &shot.edits, &shot.path).hash(&mut hash);
    root.join(library.to_string()).join(format!("{}-{:016x}.jpg", shot.id, hash.finish()))
}

pub fn keep_picture(root: &Path, library: i64, shot: &Shot) -> Option<bool> {
    let path = picture(root, library, shot);
    if path.exists() {
        return Some(false);
    }
    let image = match crate::thumbs::any_cached(&shot.path, shot.mtime, shot.edits.as_deref())
        .and_then(|from| image::open(from).ok())
    {
        Some(image) => image,
        None => image::DynamicImage::ImageRgb8(
            crate::thumbs::load_card(&shot.path, shot.mtime, PICTURE_EDGE, shot.edits.as_deref()).ok()?,
        ),
    };
    let small = crate::thumbs::shrunk(image, PICTURE_EDGE).to_rgb8();
    let part = path.with_extension("part");
    let written = path.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok())
        && small.save_with_format(&part, image::ImageFormat::Jpeg).is_ok()
        && std::fs::rename(&part, &path).is_ok();
    written.then_some(true)
}

pub fn keep_pictures(root: &Path, library: i64, card: &Card) -> usize {
    let wanted: Vec<(PathBuf, &Shot)> = card.mosaic.iter().map(|shot| (picture(root, library, shot), shot)).collect();
    let folder = root.join(library.to_string());
    if let Ok(entries) = std::fs::read_dir(&folder) {
        for entry in entries.flatten() {
            if !wanted.iter().any(|(path, _)| *path == entry.path()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    wanted
        .iter()
        .filter(|(path, shot)| {
            !path.exists() && crate::thumbs::any_cached(&shot.path, shot.mtime, shot.edits.as_deref()).is_some()
        })
        .filter(|(_, shot)| keep_picture(root, library, shot) == Some(true))
        .count()
}

pub fn forget(root: &Path, library: i64) {
    let _ = std::fs::remove_file(file(root, library));
    let _ = std::fs::remove_dir_all(root.join(library.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Label;

    fn shot(id: i64, taken: i64) -> Photo {
        Photo {
            id,
            path: PathBuf::from(format!("/lib/{id}.raf")),
            mtime: 0,
            taken: Some(taken),
            rating: 0,
            flag: Flag::None,
            label: Label::None,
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
        }
    }

    #[test]
    fn a_cover_is_the_raw_of_a_pair_with_its_twins_stars_and_never_a_hif_while_another_is_sharp() {
        let at =
            |id: i64, name: &str, taken: i64| Photo { path: PathBuf::from(format!("/lib/{name}")), ..shot(id, taken) };
        let hif = Photo { rating: 5, ..at(1, "DSCF0001.HIF", 100) };
        let raw = at(2, "DSCF0001.RAF", 100);
        let other = Photo { rating: 3, ..at(3, "DSCF0002.RAF", 200) };
        assert_eq!(cover([&hif, &raw, &other]).map(|photo| photo.id), Some(2), "the RAF, with its HIF's five stars");
        let alone = Photo { rating: 5, ..at(4, "DSCF0003.HIF", 300) };
        assert_eq!(cover([&alone, &other]).map(|photo| photo.id), Some(3), "a sharp one before a HIF of five stars");
        assert_eq!(cover([&alone]).map(|photo| photo.id), Some(4), "a HIF when nothing else can be");
        assert_eq!(cover([&Photo { flag: Flag::Rejected, ..raw.clone() }, &other]).map(|photo| photo.id), Some(3));
    }

    #[test]
    fn a_days_best_come_first_picks_then_five_then_four_each_in_time_and_the_rest_as_they_came() {
        let mut photos = [shot(1, 50), shot(2, 40), shot(3, 30), shot(4, 20), shot(5, 10), shot(6, 0)];
        photos[0].rating = 4;
        photos[1].rating = 5;
        photos[2].flag = Flag::Picked;
        photos[3].rating = 5;
        photos[5] = Photo { flag: Flag::Rejected, rating: 5, ..shot(6, 0) };
        let order: Vec<i64> = crate::album_page::best_of_day_first(photos.iter().collect(), |photo| *photo)
            .iter()
            .map(|photo| photo.id)
            .collect();
        assert_eq!(order, [3, 4, 2, 1, 5, 6]);
        assert_eq!(photos.iter().filter(|photo| crate::album_page::is_best_of_day(photo)).count(), 4);
    }

    #[test]
    fn a_pick_beats_five_stars_and_a_reject_is_never_the_cover() {
        let mut photos = vec![shot(1, 0), shot(2, 10), shot(3, 20), shot(4, 30)];
        photos[0].rating = 5;
        photos[1].flag = Flag::Picked;
        photos[2].flag = Flag::Rejected;
        photos[2].rating = 5;
        assert_eq!(best(&photos).map(|photo| photo.id), Some(2));
        photos[1].flag = Flag::None;
        assert_eq!(best(&photos).map(|photo| photo.id), Some(1), "then the most stars");
        photos[0].rating = 0;
        photos[3].suggested = Some(0.9);
        assert_eq!(best(&photos).map(|photo| photo.id), Some(4), "then Numa's best");
        photos[3].suggested = None;
        assert_eq!(best(&photos).map(|photo| photo.id), Some(1), "then the first");
        let rejected = [Photo { flag: Flag::Rejected, ..shot(9, 0) }];
        assert!(best(&rejected).is_none());
    }

    #[test]
    fn the_mosaic_is_the_best_of_each_quarter_in_time_order() {
        const DAY: i64 = 86_400;
        let mut photos: Vec<Photo> = (0..8).rev().map(|n| shot(n + 1, n * DAY)).collect();
        photos[0].rating = 3;
        photos[5].flag = Flag::Picked;
        let card = of(&photos, &HashSet::new());
        assert_eq!(card.mosaic.iter().map(|shot| shot.id).collect::<Vec<_>>(), vec![1, 3, 5, 8]);
        assert_eq!(card.photos, 8);
        assert_eq!(of(&photos[..2], &HashSet::new()).mosaic.len(), 2);
    }

    #[test]
    fn every_cell_has_a_photo_it_can_show_from_its_quarter_or_the_nearest() {

        const MINUTE: i64 = 60;
        let photos: Vec<Photo> = (0..1154).map(|n| shot(n + 1, n * 8 * MINUTE)).collect();

        let quarter = |id: i64| (((id - 1) * 4 + 3) / 1154) as usize;

        let all = mosaic_shown(&photos, |_| true);
        assert_eq!(all.iter().map(|photo| quarter(photo.id)).collect::<Vec<_>>(), vec![0, 1, 2, 3]);

        let mut rated = photos.clone();
        rated[10].rating = 5;
        rated[11].rating = 4;
        let shown = mosaic_shown(&rated, |photo| photo.id != 11);
        assert_eq!(shown[0].id, 12);

        let shown = mosaic_shown(&photos, |photo| quarter(photo.id) != 1);
        assert_eq!(shown.len(), 4);
        assert!(shown.iter().all(|photo| quarter(photo.id) != 1));

        assert_eq!(mosaic_shown(&photos[..12], |photo| photo.id == 7).len(), 1);

        let mut rejects = photos.clone();
        rejects.iter_mut().take(300).for_each(|photo| photo.flag = Flag::Rejected);
        let shown = mosaic_shown(&rejects, |_| true);
        assert_eq!(shown.len(), 4);
        assert!(shown.iter().all(|photo| photo.id > 300));
    }

    #[test]
    fn dates_say_the_year_only_outside_the_group() {
        let (first, last) = (1_711_584_000, 1_713_052_800);
        assert_eq!(dates(first, last, Some(2024)), "28 Mar\u{2009}\u{2013}\u{2009}14 Apr");
        assert_eq!(dates(first, last, None), "28 Mar\u{2009}\u{2013}\u{2009}14 Apr 2024");
        assert_eq!(dates(first, first, Some(2024)), "28 Mar");
    }

    #[test]
    fn a_folder_only_at_home_has_its_count_and_mosaic_from_homes_thumbnails() {
        use crate::catalog::AtHome;
        numa_core::paths::use_test_cache(
            std::env::temp_dir().join(format!("numa-thumbs-test-cache-{}", std::process::id())),
        );
        let dir = std::env::temp_dir().join(format!("numa-folder-card-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("Japan");
        std::fs::create_dir_all(&folder).unwrap();
        let catalog = Catalog::open(&dir.join("numa.db")).unwrap();
        let library = catalog.add_library(&folder).unwrap();
        let start = 1_785_600_000;
        let rows: Vec<AtHome> = (0..8i64)
            .map(|n| AtHome {
                path: format!("DSCF{n:04}.JPG"),
                id: n.to_string(),
                size: 1,
                mtime: start + n * 3600,
                taken: Some(start + n * 3600),
                rating: 0,
                flag: Flag::None,
                caption: String::new(),
                label: Default::default(),
                info: Default::default(),
                time: None,
            })
            .collect();
        catalog.add_at_home(library.id, &rows).unwrap();
        for row in &rows {
            let thumb = crate::catalog::home_thumb(&folder, &row.id);
            std::fs::create_dir_all(thumb.parent().unwrap()).unwrap();
            image::RgbImage::new(64, 48).save_with_format(&thumb, image::ImageFormat::Jpeg).unwrap();
        }
        let root = dir.join("cards");
        let (card, made) = read_shown(&catalog, library.id, &HashSet::new(), &root).unwrap();
        assert_eq!(card.photos, 8);
        assert_eq!((card.first, card.last), (Some(start), Some(start + 7 * 3600)));
        assert_eq!(card.mosaic.len(), MOSAIC, "Home's thumbnails stand in for the originals");
        assert_eq!(made, MOSAIC);
        assert!(card.mosaic.iter().all(|shot| picture(&root, library.id, shot).exists()));
        drop(catalog);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_card_is_kept_and_read_back() {
        let root = std::env::temp_dir().join(format!("numa-folder-cards-{}", std::process::id()));
        let card = of(&[shot(1, 0)], &HashSet::new());
        keep(&root, 7, &card).unwrap();
        assert_eq!(kept(&root, 7), Some(card));
        assert_eq!(kept(&root, 8), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
