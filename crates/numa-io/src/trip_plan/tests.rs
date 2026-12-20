use super::*;
use crate::catalog::ChapterPlace;

const DAY: i64 = 20_760;

fn at(day: i64, hours: i64) -> i64 {
    (DAY + day) * 86_400 + hours * 3_600
}

fn town(name: &str, latitude: f64, longitude: f64) -> Town {
    Town { name: name.into(), region: String::new(), country: String::new(), latitude, longitude }
}

const TOKYO: (f64, f64) = (35.6895, 139.6917);
const KYOTO: (f64, f64) = (35.0211, 135.7538);
const OSAKA: (f64, f64) = (34.6937, 135.5023);

fn shot(id: i64, taken: i64) -> Shot {
    Shot { id, taken, town: None, captioned: false, picked: false, rank: Some(Default::default()) }
}

fn shot_in(id: i64, taken: i64, name: &str, (latitude, longitude): (f64, f64)) -> Shot {
    Shot { town: Some(town(name, latitude, longitude)), ..shot(id, taken) }
}

fn names(proposal: &Proposal) -> Vec<&str> {
    proposal.chapters.iter().map(|chapter| chapter.name.as_str()).collect()
}

#[test]
fn dates_are_named_as_the_page_names_them() {
    assert_eq!(days_named(DAY, DAY, false), "Tuesday 3 November");
    assert_eq!(days_named(DAY, DAY + 2, false), "3–5 November");
    assert_eq!(days_named(DAY + 27, DAY + 29, false), "30 November – 2 December");
    assert_eq!(days_named(DAY, DAY + 2, true), "3–5 November 2026");
    assert_eq!(days_named(DAY, DAY, true), "3 November 2026");
    assert_eq!(days_named(DAY + 57, DAY + 60, true), "30 December 2026 – 2 January 2027");
}

#[test]
fn a_trip_is_its_places_in_order_and_a_photograph_without_a_position_goes_to_the_place_of_its_day() {
    let mut shots = vec![
        shot_in(1, at(0, 9), "Tokyo", TOKYO),
        shot_in(2, at(0, 12), "Tokyo", TOKYO),
        shot(3, at(0, 18)),
        shot_in(4, at(2, 10), "Kyoto", KYOTO),
        shot(5, at(2, 11)),
        shot_in(6, at(3, 10), "Osaka", OSAKA),
        shot_in(7, at(3, 14), "Osaka", OSAKA),
    ];
    shots.reverse();
    let proposal = propose(&shots);
    assert!(proposal.placed);
    assert_eq!(names(&proposal), ["Tokyo", "Kyoto", "Osaka"]);
    assert_eq!(proposal.chapters[0].ids, [1, 2, 3], "in time order, the phone's frame of that evening with them");
    assert_eq!(proposal.chapters[1].ids, [4, 5]);
    assert_eq!((proposal.chapters[0].first_day, proposal.chapters[0].last_day), (DAY, DAY));
    assert_eq!(proposal.chapters[2].place.as_ref().map(|town| town.name.as_str()), Some("Osaka"));
    assert_eq!(proposal.count, 7);
    assert_eq!(proposal.name, "Tokyo, Kyoto & Osaka", "two or three towns: their names");
}

#[test]
fn a_town_come_back_to_is_a_second_chapter_with_its_own_days() {
    let shots = vec![
        shot_in(1, at(0, 10), "Tokyo", TOKYO),
        shot_in(2, at(2, 10), "Kyoto", KYOTO),
        shot_in(3, at(2, 12), "Kyoto", KYOTO),
        shot(4, at(2, 20)),
        shot_in(5, at(4, 10), "Tokyo", TOKYO),
        shot(6, at(3, 9)),
        shot_in(7, at(4, 13), "Tokyo", TOKYO),
    ];
    let proposal = propose(&shots);
    assert_eq!(
        names(&proposal),
        ["Tokyo", "Kyoto", "Tokyo"],
        "Tokyo, Kyoto, Tokyo again: three chapters in trip order"
    );
    assert_eq!(proposal.chapters[0].ids, [1]);
    assert_eq!(proposal.chapters[1].ids, [2, 3, 4, 6], "Kyoto's evening and the day after it are Kyoto's");
    assert_eq!(proposal.chapters[2].ids, [5, 7]);
    assert_eq!((proposal.chapters[2].first_day, proposal.chapters[2].last_day), (DAY + 4, DAY + 4));
    assert_eq!(proposal.name, "Tokyo & Kyoto", "a town come back to is named once");
}

#[test]
fn a_town_left_for_an_afternoon_and_back_the_same_day_is_one_visit() {
    let shots = vec![
        shot_in(1, at(0, 9), "Tokyo", TOKYO),
        shot_in(2, at(0, 14), "Kyoto", KYOTO),
        shot_in(3, at(0, 20), "Tokyo", TOKYO),
        shot_in(4, at(1, 9), "Tokyo", TOKYO),
    ];
    assert_eq!(names(&propose(&shots)), ["Tokyo", "Kyoto"]);
}

#[test]
fn without_gps_the_chapters_are_the_days_between_empty_ones_named_by_date() {
    let shots = vec![shot(1, at(0, 9)), shot(2, at(1, 9)), shot(3, at(1, 22)), shot(4, at(3, 9)), shot(5, at(10, 9))];
    let proposal = propose(&shots);
    assert!(!proposal.placed);
    assert_eq!(names(&proposal), ["3–4 November", "Friday 6 November", "Friday 13 November"]);
    assert_eq!(proposal.chapters[0].ids, [1, 2, 3]);
    assert!(proposal.chapters.iter().all(|chapter| chapter.place.is_none()));
    assert_eq!(proposal.name, "3–13 November 2026");
    assert_eq!(propose(&[]).chapters.len(), 0);
    assert_eq!(propose(&[]).name, "New Trip");
}

#[test]
fn what_no_place_has_a_day_for_becomes_a_chapter_of_its_dates_beside_the_places() {
    let shots = vec![shot(1, at(0, 9)), shot_in(2, at(3, 9), "Kyoto", KYOTO), shot(3, at(3, 12))];
    let proposal = propose(&shots);
    assert_eq!(names(&proposal), ["Tuesday 3 November", "Kyoto"]);
    assert_eq!(proposal.chapters[1].ids, [2, 3]);
    assert_eq!(proposal.name, "Kyoto");
}

#[test]
fn the_day_of_arriving_or_leaving_goes_with_the_place_beside_it() {

    let shots = vec![
        shot(1, at(0, 20)),
        shot_in(2, at(1, 9), "Kyoto", KYOTO),
        shot(3, at(2, 8)),
        shot_in(4, at(3, 9), "Osaka", OSAKA),
        shot(5, at(4, 8)),
        shot(6, at(9, 8)),
    ];
    let proposal = propose(&shots);
    assert_eq!(names(&proposal), ["Kyoto", "Osaka", "Thursday 12 November"]);
    assert_eq!(proposal.chapters[0].ids, [1, 2, 3], "the day between two places goes with the earlier");
    assert_eq!(proposal.chapters[1].ids, [4, 5]);
    assert_eq!((proposal.chapters[0].first_day, proposal.chapters[0].last_day), (DAY, DAY + 2), "its days hold them");
}

#[test]
fn a_chapter_shows_its_picks_first() {
    let mut shots: Vec<Shot> = (1..=20).map(|id| shot_in(id, at(0, 0) + id * 60, "Kyoto", KYOTO)).collect();
    shots[17].picked = true;
    let shown = &propose(&shots).chapters[0].shown;
    assert_eq!(shown.len(), SHOWN);
    assert!(shown.contains(&18), "the pick is among the twelve");
}

#[test]
fn many_towns_make_a_trip_named_after_its_country() {
    let shots = vec![
        shot_in(1, at(0, 9), "Tokyo", TOKYO),
        shot_in(2, at(1, 9), "Kyoto", KYOTO),
        shot_in(3, at(2, 9), "Osaka", OSAKA),
        shot_in(4, at(3, 9), "Nara", (34.6851, 135.8048)),
    ];
    assert_eq!(propose(&shots).name, "Japan");
}

fn chapter(place: Option<(f64, f64)>, days: Option<(i64, i64)>) -> AlbumChapter {
    AlbumChapter {
        key: "c".into(),
        album: "a".into(),
        name: "Kyoto".into(),
        words: String::new(),
        place: place.map(|(latitude, longitude)| ChapterPlace { name: "Kyoto".into(), latitude, longitude }),
        days,
        times: None,
    }
}

#[test]
fn a_chapter_is_given_what_was_taken_there_or_on_its_days_the_nearest_first() {
    let pool = [
        shot_in(1, at(1, 9), "Osaka", OSAKA),
        shot(2, at(1, 8)),
        shot_in(3, at(1, 10), "Kyoto", KYOTO),
        shot_in(4, at(5, 10), "Kyoto", KYOTO),
        shot_in(5, at(30, 10), "Kyoto", KYOTO),
        shot_in(7, at(9, 10), "Kyoto", KYOTO),
        shot_in(6, at(4, 10), "Tokyo", TOKYO),
    ];
    let pool: Vec<&Shot> = pool.iter().collect();
    let album = Some((at(0, 9), at(5, 9)));

    assert_eq!(candidates(Some(&chapter(Some(KYOTO), Some((DAY + 1, DAY + 1)))), None, &pool, album), [3, 4, 1, 2]);

    assert_eq!(candidates(Some(&chapter(Some(KYOTO), None)), None, &pool, album), [3, 4, 7]);

    assert_eq!(candidates(Some(&chapter(None, Some((DAY + 1, DAY + 1)))), None, &pool, album), [2, 1, 3]);

    assert_eq!(candidates(Some(&chapter(Some(KYOTO), Some((DAY, DAY + 9)))), Some(DAY + 4), &pool, album), [6]);

    assert_eq!(candidates(None, Some(DAY + 1), &pool, album), [2, 1, 3]);

    assert_eq!(candidates(Some(&chapter(None, None)), None, &pool, album), [2, 1, 3, 6, 4]);
    assert!(candidates(Some(&chapter(None, None)), None, &pool, None).is_empty());
}

#[test]
fn a_day_with_nothing_of_its_own_is_offered_the_whole_album_nearest_first() {
    let album = [shot(1, at(0, 9)), shot(2, at(6, 9)), shot(3, at(4, 9)), shot(4, at(3, 9)), shot(5, at(3, 10))];
    let here = |id: i64| id == 5;
    assert_eq!(
        nearest_first(day_of(at(3, 0)), &album, here),
        [4, 3, 1, 2],
        "3 days off is nearer than 4; 5 is there already"
    );
}
