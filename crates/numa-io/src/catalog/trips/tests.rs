use super::super::Library;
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

fn library(tag: &str, read: bool) -> (Catalog, Library, HashMap<String, i64>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("numa-trips-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let frames = [
        ("T1.JPG", START),
        ("T2.JPG", START + 600),
        ("T3.JPG", START + DAY),
        ("K1.JPG", START + 7 * DAY),
        ("K2.JPG", START + 7 * DAY + 300),
        ("N1.JPG", START + 7 * DAY + 900),
        ("L1.JPG", START + 17 * DAY),
    ];
    for (name, at) in frames {
        frame(&dir.join("Trip"), name, at);
    }
    let catalog = Catalog::open(&dir.join("home.db")).unwrap();
    let library = catalog.add_library(&dir.join("Trip")).unwrap();
    catalog.sync_library(&library).unwrap();
    let photos = catalog.photos(library.id, &Filter::default()).unwrap();
    let ids: HashMap<String, i64> =
        photos.iter().map(|photo| (photo.path.file_name().unwrap().to_string_lossy().to_string(), photo.id)).collect();
    if read {
        let position = |name: &str| match &name[..1] {
            "T" => Some(TOKYO),
            "K" => Some(KYOTO),
            _ => None,
        };
        let kept: Vec<(i64, i64, Option<(f64, f64)>)> = photos
            .iter()
            .map(|photo| (photo.id, photo.mtime, position(&photo.path.file_name().unwrap().to_string_lossy())))
            .collect();
        catalog.keep_where(&kept).unwrap();
    }
    (catalog, library, ids, dir)
}

fn chapter_names(catalog: &Catalog, album: &str) -> Vec<String> {
    catalog.chapters(album).unwrap().into_iter().map(|chapter| chapter.name).collect()
}

#[test]
fn a_library_proposes_its_places_once_its_positions_are_read_and_make_trip_makes_them() {
    let (unread, library_unread, _, dir_unread) = library("unread", false);
    let proposing = unread.propose_trip(&unread.photos(library_unread.id, &Filter::default()).unwrap()).unwrap();
    assert_eq!(proposing.unread.len(), 7, "nothing is read yet: the client reads them before it proposes");
    assert!(!proposing.proposal.placed);
    let _ = std::fs::remove_dir_all(dir_unread);

    let (catalog, library, ids2, dir2) = library("make", true);
    let photos = catalog.photos(library.id, &Filter::default()).unwrap();
    let proposing = catalog.propose_trip(&photos).unwrap();
    assert!(proposing.unread.is_empty() && proposing.proposal.placed);
    let proposal = proposing.proposal;
    let names: Vec<&str> = proposal.chapters.iter().map(|chapter| chapter.name.as_str()).collect();
    assert_eq!(names, ["Tokyo", "Kyoto", "Tuesday 21 April"]);
    assert_eq!(
        proposal.chapters[1].ids,
        [ids2["K1.JPG"], ids2["K2.JPG"], ids2["N1.JPG"]],
        "the frame without a position goes with Kyoto's day"
    );
    assert_eq!(proposal.name, "Tokyo & Kyoto");

    let mut renamed = proposal.clone();
    renamed.chapters[2].name = "Home Again".into();
    let key = catalog.make_trip("", &renamed).unwrap();
    assert_eq!(catalog.album_kind(&key).unwrap(), AlbumKind::Trip);
    assert_eq!(
        catalog.albums().unwrap().into_iter().find(|(have, _)| *have == key).unwrap().1,
        "Tokyo & Kyoto",
        "no name typed: the proposal's"
    );
    assert_eq!(chapter_names(&catalog, &key), ["Tokyo", "Kyoto", "Home Again"]);
    let page = catalog.album_page(&key, &PageAsked::default()).unwrap();
    assert_eq!(page.layout.count, 7);
    assert_eq!(page.layout.loose, 0, "every photograph is in a chapter");
    assert_eq!(page.layout.chapters.iter().map(|chapter| chapter.count).collect::<Vec<_>>(), [3, 3, 1]);
    assert!(page.layout.places.is_empty(), "a trip made by the proposal offers no place again");
    let tokyo = &page.chapters[0];
    assert_eq!(tokyo.days, Some((START / DAY, START / DAY + 1)));
    assert!(tokyo.place.as_ref().is_some_and(|place| place.name == "Tokyo"));

    let other = catalog.create_album("By Hand").unwrap();
    catalog.set_in_album(&other, &photos.iter().map(|photo| photo.id).collect::<Vec<_>>(), true).unwrap();
    catalog.set_album_kind(&other, AlbumKind::Trip).unwrap();
    let taken = catalog.take_places(&other).unwrap();
    let made: Vec<(String, Option<(i64, i64)>)> = page
        .chapters
        .iter()
        .filter(|chapter| chapter.place.is_some())
        .map(|chapter| (chapter.name.clone(), chapter.days))
        .collect();
    assert_eq!(taken.iter().map(|chapter| (chapter.name.clone(), chapter.days)).collect::<Vec<_>>(), made);

    let tokyo = page.chapters[0].key.clone();
    let later = ids2["L1.JPG"];
    catalog.take_from_chapter(&page.chapters[2].key, &[later]).unwrap();
    catalog.add_to_chapter(&tokyo, &[later]).unwrap();
    let widened = catalog.album_page(&key, &PageAsked::default()).unwrap();
    assert_eq!(
        widened.chapters[0].days,
        Some((START / DAY, (START + 17 * DAY) / DAY)),
        "The Route shows the day it was added from"
    );
    assert_eq!(catalog.chapter(&tokyo).unwrap().unwrap().days, Some((START / DAY, START / DAY + 1)), "nothing is kept");
    catalog.take_from_chapter(&tokyo, &[later]).unwrap();
    assert_eq!(
        catalog.album_page(&key, &PageAsked::default()).unwrap().chapters[0].days,
        Some((START / DAY, START / DAY + 1))
    );

    let again = catalog.make_trip("Tokyo & Kyoto", &proposal).unwrap();
    assert_eq!(catalog.albums().unwrap().into_iter().find(|(have, _)| *have == again).unwrap().1, "Tokyo & Kyoto 2");
    catalog.delete_album(&again).unwrap();
    assert_eq!(catalog.photos(library.id, &Filter::default()).unwrap().len(), 7, "the photographs stay");
    assert_eq!(chapter_names(&catalog, &key).len(), 3, "the first trip keeps its chapters");
    let _ = std::fs::remove_dir_all(dir2);
}

#[test]
fn a_chapter_is_given_the_photographs_of_its_place_and_days_and_a_loose_day_what_is_outside() {
    let (catalog, _, ids, dir) = library("candidates", true);
    let album = catalog.create_album("Kyoto").unwrap();
    catalog.set_in_album(&album, &[ids["K1.JPG"]], true).unwrap();
    catalog.set_album_kind(&album, AlbumKind::Trip).unwrap();
    catalog.take_places(&album).unwrap();
    let kyoto = catalog.chapters(&album).unwrap().remove(0);
    let given = |chapter: Option<&str>, day: Option<i64>| -> Vec<i64> {
        catalog.candidates_for(&album, chapter, day).unwrap().photos.iter().map(|photo| photo.id).collect()
    };
    assert_eq!(
        given(Some(&kyoto.key), None),
        [ids["K2.JPG"], ids["N1.JPG"]],
        "Kyoto first, then the frame of its day with no position; not what is in the chapter"
    );
    assert_eq!(
        given(None, Some(START / DAY + 7)),
        [ids["K2.JPG"], ids["N1.JPG"]],
        "a day in no chapter: what is outside the album"
    );
    assert_eq!(
        given(Some(&kyoto.key), Some(START / DAY)),
        [ids["T1.JPG"], ids["T2.JPG"]],
        "a day asked is that day's photographs, wherever they were taken"
    );
    assert!(catalog.candidates_for(&album, Some("no-such-chapter"), None).is_err());
    let _ = std::fs::remove_dir_all(dir);
}
