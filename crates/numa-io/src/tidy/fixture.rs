use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use numa_core::document::{Basic, Document};

use crate::catalog::{Catalog, Filter, Flag, Photo};
use crate::tidy::Card;

const START: u64 = 1_750_000_000;

const ORIGINALS: [(&str, u64); 3] = [("IMG_2096.jpg", 0), ("IMG_4898.jpg", 600), ("IMG_9547.jpg", 1200)];

pub const COPIES: [&str; 2] = ["Copies/IMG_2096 copy.jpg", "Copies/Older/IMG_2096.jpg"];

pub const STARRED: &str = "Copies/IMG_4898 (1).jpg";

pub const RUN: [&str; 4] = ["Run/R_0001.jpg", "Run/R_0002.jpg", "Run/R_0003.jpg", "Run/R_0004.jpg"];

pub const KEPT_RUN: [&str; 3] = ["Run/K_0001.jpg", "Run/K_0002.jpg", "Run/K_0003.jpg"];

pub const BLACK: &str = "Unusable/black.jpg";
pub const BLOWN: &str = "Unusable/blown.jpg";

pub const BLACK_EDITED: &str = "Unusable/black, edited.jpg";

pub const ALBUM: &str = "Tidy";

pub const ALBUM_AFTER: [&str; 2] = [ORIGINALS[0].0, RUN[2]];

pub const GOING: [&str; 7] = [COPIES[0], COPIES[1], "IMG_4898.jpg", RUN[1], RUN[3], BLACK, BLOWN];

pub const CARED: [&str; 3] = [STARRED, RUN[2], BLACK_EDITED];

pub fn choose(card: &Card) -> Vec<i64> {
    match (card.kind, card.photos.len()) {
        ("bursts", 4) => card.keep[..1].to_vec(),
        ("bursts", _) => card.photos.iter().map(|photo| photo.id).collect(),
        _ => card.keep.clone(),
    }
}

fn picture(seed: u32, grain: u8, blur: f32, nudge: u8) -> image::RgbImage {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(nudge as u32);
    let mut noise = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let (fx, fy) = (1.0 + (seed % 5) as f32, 1.0 + (seed % 3) as f32);

    #[allow(clippy::approx_constant)]
    let image = image::RgbImage::from_fn(1200, 800, |x, y| {
        let (u, v) = (x as f32 / 1200.0, y as f32 / 800.0);
        let base = 0.5 + 0.35 * (u * fx * 6.28 + seed as f32).sin() * (v * fy * 6.28).cos();
        let grain = (noise() % (grain as u32 + 1)) as f32 - grain as f32 / 2.0;
        let level = |shift: f32| (base * 220.0 + shift + grain + nudge as f32).clamp(0.0, 255.0) as u8;
        image::Rgb([level(0.0), level(10.0), level(-10.0)])
    });
    match blur > 0.0 {
        true => image::imageops::blur(&image, blur),
        false => image,
    }
}

fn put(root: &Path, path: &str, image: &image::RgbImage, at: u64) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
    image.save(&path).expect("the picture");
    taken(&path, at);
}

fn taken(path: &Path, at: u64) {
    let file = std::fs::File::options().write(true).open(path).expect("the file");
    file.set_modified(UNIX_EPOCH + Duration::from_secs(START + at)).expect("its time");
}

pub fn plant(root: &Path) {
    let demo = std::env::var_os("NUMA_TIDY_DEMO").map(PathBuf::from).filter(|demo| demo.is_dir());
    for (at, (name, when)) in ORIGINALS.iter().enumerate() {
        match &demo {
            Some(demo) => {
                std::fs::create_dir_all(root).expect("the library");
                std::fs::copy(demo.join(name), root.join(name)).expect("a demo photograph");
                taken(&root.join(name), *when);
            }
            None => put(root, name, &picture(100 + at as u32, 40, 0.0, 0), *when),
        }
    }
    for (copy, of) in COPIES.iter().map(|copy| (*copy, ORIGINALS[0])).chain([(STARRED, ORIGINALS[1])]) {
        let path = root.join(copy);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        std::fs::copy(root.join(of.0), &path).expect("a copy");
        taken(&path, of.1);
    }
    for (at, (name, (grain, blur))) in RUN.iter().zip([(60, 0.0), (10, 3.0), (30, 0.6), (30, 0.6)]).enumerate() {
        put(root, name, &picture(7, grain, blur, at as u8), 3000 + at as u64);
    }
    for (at, name) in KEPT_RUN.iter().enumerate() {
        put(root, name, &picture(11, 40, 0.0, at as u8), 4000 + at as u64);
    }
    put(root, BLACK, &image::RgbImage::from_pixel(1200, 800, image::Rgb([6, 6, 6])), 5000);
    let mut blown = picture(13, 40, 0.0, 0);
    for (x, _, pixel) in blown.enumerate_pixels_mut() {
        if x < 720 {
            *pixel = image::Rgb([255, 255, 255]);
        }
    }
    put(root, BLOWN, &blown, 5600);
    put(root, BLACK_EDITED, &image::RgbImage::from_pixel(1000, 700, image::Rgb([9, 9, 9])), 6200);
}

pub fn files(root: &Path) -> std::collections::BTreeSet<String> {
    let mut found = std::collections::BTreeSet::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("the folder").flatten() {
            let path = entry.path();
            match path.is_dir() {
                true if entry.file_name() != crate::catalog::LIBRARY_DIR => folders.push(path),
                true => {}
                false => {
                    found.insert(path.strip_prefix(root).expect("inside").to_string_lossy().into_owned());
                }
            }
        }
    }
    found
}

pub fn at<'a>(photos: &'a [Photo], root: &Path, place: &str) -> &'a Photo {
    photos
        .iter()
        .find(|photo| photo.path == root.join(place))
        .unwrap_or_else(|| panic!("{place} is not in the catalog"))
}

pub fn analyse_and_mark(catalog: &Catalog, library: i64, root: &Path) {
    analyse(catalog, library);
    mark(catalog, library, root);
}

pub fn analyse(catalog: &Catalog, library: i64) {
    let pending = catalog.unanalysed(library, numa_cull::VERSION).expect("the photographs to measure");
    let measured: Vec<_> = pending
        .iter()
        .map(|photo| {
            let (frame, faces, face, embeddings) = crate::analysis::measure_photo(&photo.path).expect("measured");
            (photo.id, frame, faces, face, embeddings)
        })
        .collect();
    catalog.save_analysis_batch(numa_cull::VERSION, &measured).expect("the measures kept");
    crate::analysis::regroup_bursts(catalog, library).expect("the runs");
}

pub fn mark(catalog: &Catalog, library: i64, root: &Path) {
    let photos = catalog.photos(library, &Filter::default()).expect("the photographs");
    catalog.set_rating(at(&photos, root, STARRED).id, 3).expect("stars");
    catalog.set_flag(at(&photos, root, RUN[2]).id, Flag::Picked).expect("a Pick");
    let edited = at(&photos, root, BLACK_EDITED);
    let mut document = Document::new(edited.path.to_string_lossy().into_owned());
    document.set_basic(Basic::with(|basic| basic.tone.exposure = 1.0));
    catalog.save_edits(edited.id, &document).expect("edits");
    let album = catalog.create_album(ALBUM).expect("the album");
    catalog
        .set_in_album(&album, &[at(&photos, root, COPIES[1]).id, at(&photos, root, RUN[2]).id], true)
        .expect("in the album");
}

pub fn album(catalog: &Catalog, library: i64, root: &Path) -> Vec<String> {
    let photos = catalog.photos(library, &Filter::default()).expect("the photographs");
    let ids: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
    let albums = catalog.albums_of(&ids).expect("the albums");
    let mut inside: Vec<String> = photos
        .iter()
        .filter(|photo| albums.get(&photo.id).is_some_and(|names| names.iter().any(|name| name == ALBUM)))
        .map(|photo| photo.path.strip_prefix(root).expect("inside").to_string_lossy().into_owned())
        .collect();
    inside.sort();
    inside
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};

    use super::*;
    use crate::catalog::Library;
    use crate::tidy::{self, Known, Ledger, Shelf};

    struct Shelved<'a>(&'a Catalog, Library);

    impl Shelf for Shelved<'_> {
        fn library(&self, id: i64) -> Option<Library> {
            (id == self.1.id).then(|| self.1.clone())
        }
        fn photos(&self, library: &Library) -> Vec<Photo> {
            self.0.photos(library.id, &Filter { reversed: true, ..Filter::default() }).unwrap_or_default()
        }
        fn scale(&self, library: &Library) -> numa_cull::Scale {
            tidy::scale(&self.photos(library))
        }
    }

    #[test]
    fn the_planted_library_is_shown_as_its_sets() {
        let dir = std::env::temp_dir().join(format!("numa-tidy-sets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("Library");
        plant(&root);
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        analyse_and_mark(&catalog, library.id, &root);

        let shelf = Shelved(&catalog, library.clone());
        let photos = shelf.photos(&library);
        let mut known = Known::new();
        let (groups, pending) = tidy::copies(photos.clone(), &mut known, |photo, _| tidy::hash_file(photo));
        assert_eq!(pending, 0);
        let copies: Vec<Vec<Photo>> =
            groups.iter().map(|ids| photos.iter().filter(|photo| ids.contains(&photo.id)).cloned().collect()).collect();
        let cards = tidy::cards(&shelf, std::slice::from_ref(&library), &copies, &catalog.settled(), None, None);

        let place = |photo: &Photo| photo.path.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
        let shown: Vec<(&str, Vec<String>, String)> = cards
            .iter()
            .map(|card| {
                (
                    card.kind,
                    card.photos.iter().map(place).collect(),
                    format!("{} {:?}", card.why, card.notes.values().collect::<Vec<_>>()),
                )
            })
            .collect();
        let going: BTreeSet<String> = cards
            .iter()
            .flat_map(|card| tidy::going(card, &choose(card)))
            .map(|id| place(photos.iter().find(|photo| photo.id == id).unwrap()))
            .collect();
        assert_eq!(going, GOING.iter().map(|place| place.to_string()).collect(), "the cards: {shown:#?}");
        let mut each: Vec<i64> = cards.iter().flat_map(|card| card.photos.iter().map(|photo| photo.id)).collect();
        let all = each.len();
        each.sort_unstable();
        each.dedup();
        assert_eq!(each.len(), all, "a photograph on two cards: {shown:#?}");
        let cared: HashSet<String> = CARED.iter().map(|place| place.to_string()).collect();
        assert!(going.iter().all(|place| !cared.contains(place)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
