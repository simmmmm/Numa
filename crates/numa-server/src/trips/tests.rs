use super::*;
use crate::album_sync::tests::{device, home_doc, json_of, key_of, round, sent};
use crate::share::tests::http::{account, fixture};
use numa_io::catalog::{AlbumKind, Filter};

fn proposal_of(body: Value) -> Value {
    let sam = &fixture().sam;
    for _ in 0..50 {
        let (status, said) = json_of("POST", "/api/v1/trips/proposal", sam, body.clone());
        assert_eq!(status, 200, "{said}");
        if said["looking"] == json!(false) {
            return said;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("the positions were never read");
}

#[test]
fn a_trip_is_proposed_made_from_the_same_photographs_and_undone() {
    let fixture = fixture();
    let sam = &fixture.sam;
    let said = proposal_of(json!({ "ids": fixture.ids }));
    assert_eq!((said["placed"].clone(), said["count"].clone()), (json!(false), json!(3)), "{said}");
    let chapters = said["chapters"].as_array().unwrap();
    assert_eq!(chapters.len(), 1, "taken the same day: one chapter of days");
    assert!(chapters[0]["place"].is_null() && chapters[0]["shown"].as_array().unwrap().len() == 3);
    assert_eq!(chapters[0]["count"], 3);

    let (status, made) = json_of(
        "POST",
        "/api/v1/trips",
        sam,
        json!({ "ids": fixture.ids, "name": "Trip Ten Weekend", "names": ["The Garden"] }),
    );
    assert_eq!(status, 200, "{made}");
    let key = made["album"].as_str().unwrap().to_string();
    let (_, page) = json_of("GET", &format!("/api/v1/albums/{key}/page"), sam, Value::Null);
    assert_eq!(
        (page["name"].as_str(), page["kind"].as_str(), page["count"].as_i64()),
        (Some("Trip Ten Weekend"), Some("trip"), Some(3))
    );
    assert_eq!(page["chapters"][0]["name"], "The Garden", "the name typed over the proposal's");
    assert_eq!((page["chapters"][0]["count"].as_i64(), page["loose"].as_i64()), (Some(3), Some(0)));

    let chapter = page["chapters"][0]["key"].as_str().unwrap();
    let (status, given) =
        json_of("GET", &format!("/api/v1/albums/{key}/candidates?chapter={chapter}"), sam, Value::Null);
    assert_eq!(status, 200, "{given}");
    assert!(
        given["photos"].as_array().unwrap().iter().all(|photo| !fixture.ids.contains(&photo["id"].as_i64().unwrap())),
        "what is in the chapter is not given again"
    );
    assert_eq!(json_of("GET", &format!("/api/v1/albums/{key}/candidates?chapter=nothing"), sam, Value::Null).0, 404);

    let outside: Vec<i64> =
        given["photos"].as_array().unwrap().iter().map(|photo| photo["id"].as_i64().unwrap()).collect();
    let asked: Vec<String> = outside.iter().chain(&fixture.ids).map(i64::to_string).collect();
    let (status, these) = json_of(
        "GET",
        &format!("/api/v1/albums/{key}/candidates?chapter={chapter}&ids={}", asked.join(",")),
        sam,
        Value::Null,
    );
    assert_eq!(status, 200, "{these}");
    let mut got: Vec<i64> =
        these["photos"].as_array().unwrap().iter().map(|photo| photo["id"].as_i64().unwrap()).collect();
    let mut want = outside.clone();
    got.sort_unstable();
    want.sort_unstable();
    assert_eq!(got, want);

    assert_eq!(json_of("DELETE", &format!("/api/v1/albums/{key}"), sam, Value::Null).0, 200);
    assert_eq!(json_of("GET", &format!("/api/v1/albums/{key}/page"), sam, Value::Null).0, 404);
}

#[test]
fn a_trip_is_made_only_of_what_the_account_may_change() {
    let fixture = fixture();
    let looker = account("Trip Ten Looker", Level::View);
    assert_ne!(json_of("POST", "/api/v1/trips/proposal", &looker, json!({ "ids": fixture.ids })).0, 200);
    assert_ne!(json_of("POST", "/api/v1/trips", &looker, json!({ "ids": fixture.ids })).0, 200);
    assert_eq!(json_of("POST", "/api/v1/trips/proposal", &fixture.sam, json!({ "ids": [] })).0, 400);
}

#[test]
fn a_trip_made_at_home_or_on_a_device_travels_with_its_chapters() {
    let fixture = fixture();
    let sam = &fixture.sam;
    let (_, made) = json_of("POST", "/api/v1/trips", sam, json!({ "ids": &fixture.ids[..2], "name": "Trip Ten Home" }));
    let home = made["album"].as_str().unwrap().to_string();
    let (b, b_ids) = device("trip-ten-b");
    assert!(round(&b, sam).came >= 1);
    assert_eq!(key_of(&b, "Trip Ten Home"), Some(home.clone()));
    assert_eq!(b.album_kind(&home).unwrap(), AlbumKind::Trip);
    let chapters = b.chapters(&home).unwrap();
    assert_eq!(chapters.len(), 1);
    assert!(chapters[0].days.is_some(), "its days travel with it");
    assert_eq!(b.chapter_of(&home).unwrap().get(&b_ids[1]), Some(&chapters[0].key));

    let (a, a_ids) = device("trip-ten-a");
    let photos = a.photos_everywhere(&Filter::default()).unwrap();
    assert_eq!(photos.len(), 2);
    let proposal = a.propose_trip(&photos).unwrap().proposal;
    let mine = a.make_trip("Trip Ten Device", &proposal).unwrap();
    assert!(sent(&a, sam));
    let doc = home_doc(sam, &mine);
    assert_eq!((doc["name"].as_str(), doc["kind"].as_str()), (Some("Trip Ten Device"), Some("trip")), "{doc}");
    let mut ids: Vec<String> = fixture.ids[..2].iter().map(|id| id.to_string()).collect();
    ids.sort();
    assert_eq!(doc["chapters"][0]["photos"], json!(ids), "a set: in the order of its words");
    let _ = a_ids;
}
