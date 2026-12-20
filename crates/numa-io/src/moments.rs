use std::collections::{HashMap, HashSet};

use crate::catalog::{Flag, Photo};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {

    pub photos: usize,
    pub moments: usize,

    pub unusable: usize,

    pub first_undecided: Option<usize>,

    pub picks: usize,
}

fn twins(photos: &[Photo]) -> HashSet<i64> {
    crate::analysis::twins(photos.iter().map(|photo| (photo.id, photo.path.as_path(), photo.taken)), crate::raw::is_raw)
        .into_keys()
        .collect()
}

fn burst_of(photo: &Photo, sizes: &HashMap<(i64, i64), usize>) -> Option<(i64, i64)> {
    let key = (crate::catalog::library_of(photo.id), photo.burst?);
    (sizes.get(&key).copied().unwrap_or(0) > 1).then_some(key)
}

fn sizes(photos: &[Photo], twins: &HashSet<i64>) -> HashMap<(i64, i64), usize> {
    let mut sizes = HashMap::new();
    for photo in photos.iter().filter(|photo| !twins.contains(&photo.id)) {
        if let Some(burst) = photo.burst {
            *sizes.entry((crate::catalog::library_of(photo.id), burst)).or_insert(0) += 1;
        }
    }
    sizes
}

pub fn only_moments(photos: Vec<Photo>) -> Vec<Photo> {
    let twins = twins(&photos);
    let sizes = sizes(&photos, &twins);
    let mut pick: HashMap<(i64, i64), i64> = HashMap::new();

    for best in [true, false] {
        for photo in photos.iter().filter(|photo| !twins.contains(&photo.id) && (photo.best_of_burst || !best)) {
            if let Some(burst) = burst_of(photo, &sizes) {
                pick.entry(burst).or_insert(photo.id);
            }
        }
    }
    photos
        .into_iter()
        .filter(|photo| !twins.contains(&photo.id))
        .filter(|photo| burst_of(photo, &sizes).is_none_or(|burst| pick.get(&burst) == Some(&photo.id)))
        .collect()
}

pub fn summary(photos: &[Photo], kept: &HashSet<i64>) -> Summary {
    let twins = twins(photos);
    let sizes = sizes(photos, &twins);
    let scale = crate::tidy::scale(photos);
    let frames: Vec<&Photo> = photos.iter().filter(|photo| !twins.contains(&photo.id)).collect();

    let count = frames.len();
    let picks = frames.iter().filter(|photo| photo.flag == Flag::Picked).count();
    let (unusable, usable): (Vec<&Photo>, Vec<&Photo>) =
        frames.into_iter().partition(|photo| unusable(photo, &scale, kept));

    let mut moments = 0;
    let mut last = None;

    let mut decided = true;
    let mut first_undecided = None;
    for photo in usable {
        let burst = burst_of(photo, &sizes);
        if burst.is_none() || burst != last {
            if !decided && first_undecided.is_none() {
                first_undecided = Some(moments - 1);
            }
            moments += 1;
            decided = false;
        }
        decided |= photo.flag != Flag::None;
        last = burst;
    }
    if !decided && first_undecided.is_none() {
        first_undecided = Some(moments - 1);
    }
    Summary { photos: count, moments, unusable: unusable.len(), first_undecided, picks }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {

    Analyse,

    Choose,

    GoOn,

    Done,
}

pub fn step(summary: &Summary, measured: bool, started: bool) -> Step {
    match (measured, started) {
        (false, _) if summary.photos > 0 => Step::Analyse,
        (false, _) => Step::Done,
        _ if summary.moments == 0 => Step::Done,
        (true, false) => Step::Choose,
        (true, true) if summary.first_undecided.is_some() => Step::GoOn,
        (true, true) => Step::Done,
    }
}

pub fn unusable(photo: &Photo, scale: &numa_cull::Scale, kept: &HashSet<i64>) -> bool {
    !kept.contains(&photo.id) && crate::tidy::unusable(photo, scale).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Label;
    use std::path::PathBuf;

    fn shot(id: i64, name: &str, burst: Option<i64>, best: bool) -> Photo {
        Photo {
            id,
            path: PathBuf::from(format!("/lib/{name}")),
            mtime: 0,
            taken: Some(id),
            rating: 0,
            flag: Flag::None,
            label: Label::None,
            sharpness: Some(0.5),
            blown: None,
            best_of_burst: best,
            burst,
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
    fn a_burst_is_one_moment_with_numas_pick_on_top() {
        let photos = vec![
            shot(1, "a.raf", None, false),
            shot(2, "b.raf", Some(7), false),
            shot(3, "c.raf", Some(7), true),
            shot(4, "d.raf", Some(7), true),
            shot(5, "e.raf", Some(8), false),
        ];
        let kept: Vec<i64> = only_moments(photos.clone()).iter().map(|photo| photo.id).collect();

        assert_eq!(kept, vec![1, 3, 5]);
        assert_eq!(
            summary(&photos, &HashSet::new()),
            Summary { photos: 5, moments: 3, unusable: 0, first_undecided: Some(0), picks: 0 }
        );
    }

    #[test]
    fn a_raws_twin_is_not_a_moment_of_its_own() {
        let mut jpeg = shot(2, "a.jpg", None, false);
        jpeg.taken = Some(1);
        let photos = vec![shot(1, "a.raf", None, false), jpeg];
        assert_eq!(only_moments(photos.clone()).len(), 1);
        assert_eq!(summary(&photos, &HashSet::new()).photos, 1);
    }

    #[test]
    fn a_burst_whose_pick_was_filtered_out_keeps_its_first() {
        let photos = vec![shot(2, "b.raf", Some(7), false), shot(3, "c.raf", Some(7), false)];
        let kept: Vec<i64> = only_moments(photos).iter().map(|photo| photo.id).collect();
        assert_eq!(kept, vec![2]);
    }

    #[test]
    fn a_frame_kept_from_the_unusable_is_a_moment_again() {
        let mut dark = shot(2, "b.raf", None, false);
        dark.brightness = Some(0.0);
        dark.contrast = Some(0.0);
        let photos = vec![shot(1, "a.raf", None, false), dark];
        let none = HashSet::new();
        let scale = crate::tidy::scale(&photos);
        assert!(unusable(&photos[1], &scale, &none), "the test frame must be unusable");
        assert_eq!(
            summary(&photos, &none),
            Summary { photos: 2, moments: 1, unusable: 1, first_undecided: Some(0), picks: 0 }
        );
        assert_eq!(
            summary(&photos, &HashSet::from([2])),
            Summary { photos: 2, moments: 2, unusable: 0, first_undecided: Some(0), picks: 0 }
        );
    }

    #[test]
    fn choose_goes_on_at_the_first_moment_nothing_was_decided_in() {
        let mut photos = vec![
            shot(1, "a.raf", None, false),
            shot(2, "b.raf", Some(7), false),
            shot(3, "c.raf", Some(7), true),
            shot(4, "d.raf", None, false),
        ];
        photos[0].flag = Flag::Rejected;
        photos[2].flag = Flag::Picked;
        let said = summary(&photos, &HashSet::new());
        assert_eq!((said.first_undecided, said.picks), (Some(2), 1));
        assert_eq!(step(&said, true, false), Step::Choose);
        assert_eq!(step(&said, true, true), Step::GoOn);
        assert_eq!(step(&said, false, false), Step::Analyse);
        photos[3].flag = Flag::Picked;
        let done = summary(&photos, &HashSet::new());
        assert_eq!(done.first_undecided, None);
        assert_eq!(step(&done, true, true), Step::Done);
    }
}
