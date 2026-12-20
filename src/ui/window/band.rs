use super::*;

#[derive(Clone)]
pub(super) struct State {
    strip: gtk::Box,

    pub(super) slot: gtk::Box,

    position: gtk::Label,

    shots: Rc<Cell<usize>>,

    place: Rc<RefCell<Vec<usize>>>,

    pub(super) choosing: choosing::State,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            strip: gtk::Box::new(gtk::Orientation::Vertical, 4),
            slot: gtk::Box::new(gtk::Orientation::Vertical, 0),
            position: gtk::Label::new(None),
            shots: Rc::default(),
            place: Rc::default(),
            choosing: choosing::State::new(),
        }
    }
}

pub(super) fn build(state: &App) -> gtk::Box {
    let band = &state.loupe.band;
    let strip = band.strip.clone();
    strip.add_css_class("loupe-band");
    strip.add_css_class("numa-content");

    let caption = build_caption(state);
    band.position.add_css_class("loupe-caption");
    band.position.add_css_class("numeric");
    caption.insert_child_after(&band.position, Some(&state.loupe.caption));
    let start = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    start.append(&choosing::build_steps(state));
    start.append(&choosing::build_place(state));
    start.append(&loupe_group::build_pages(state));
    start.append(&caption);
    let end = gtk::Box::new(gtk::Orientation::Horizontal, 8);

    end.append(&loupe_group::build_button(state));
    end.append(&build_loupe_bar(state));
    end.append(&choosing::build_primary(state));
    let line = gtk::CenterBox::new();
    line.add_css_class("loupe-line");
    line.set_start_widget(Some(&start));
    line.set_center_widget(Some(&build_loupe_rating(state)));
    line.set_end_widget(Some(&end));
    strip.append(&line);

    strip.append(&band.slot);
    cullbar::keep_focus(strip.upcast_ref());
    strip
}

fn clock(photo: &Photo) -> i64 {
    photo.taken.unwrap_or_else(|| {
        let offset = glib::DateTime::from_unix_local(photo.mtime).map_or(0, |time| time.utc_offset().as_seconds());
        photo.mtime + offset
    })
}

pub(super) fn rebuild(state: &App) {
    let band = &state.loupe.band;
    let (shots, place) = {
        let lazy = state.grid.lazy.borrow();
        let cards = state.grid.cards.borrow();
        let photos: Vec<Option<&Photo>> = lazy.iter().map(|card| cards.get(&card.id)).collect();

        let few: std::collections::HashSet<usize> = state.loupe.few.borrow().selection.iter().copied().collect();
        let shown = |at: &usize| few.is_empty() || few.contains(at);
        let index: HashMap<i64, usize> =
            lazy.iter().enumerate().filter(|(at, _)| shown(at)).map(|(at, card)| (card.id, at)).collect();
        let twins = numa::io::analysis::twins(
            photos.iter().flatten().map(|photo| (photo.id, photo.path.as_path(), photo.taken)),
            raw::is_raw,
        );

        let raw_of = |photo: Option<&Photo>| {
            photo.and_then(|photo| twins.get(&photo.id)).and_then(|raw| index.get(raw)).copied()
        };

        let mut order: Vec<(i64, bool, usize)> = photos
            .iter()
            .enumerate()
            .filter(|(at, _)| shown(at))
            .map(|(at, photo)| (photo.map_or(0, clock), raw_of(*photo).is_some(), at))
            .collect();
        order.sort_unstable();
        let mut shots = 0;
        let mut place = vec![0; lazy.len()];
        for (_, _, card) in order {
            if let Some(raw) = raw_of(photos[card]) {
                let shot = place[raw];
                place[card] = shot;
                continue;
            }
            place[card] = shots;
            shots += 1;
        }
        (shots, place)
    };
    band.shots.set(shots);
    *band.place.borrow_mut() = place;
}

pub(super) fn current(state: &App) -> Option<usize> {
    let at = state.loupe.at.get()?;
    state.loupe.band.place.borrow().get(at).copied()
}

pub(super) fn shot_count(state: &App) -> usize {
    state.loupe.band.shots.get()
}

pub(super) fn show_line(state: &App, shown: bool) {
    state.loupe.band.strip.set_visible(shown);
}

pub(super) fn refresh(state: &App) {
    let total = shot_count(state);
    let here = current(state).map_or(0, |shot| shot + 1);
    state.loupe.band.position.set_text(&format!(
        "Frame {} of {}",
        places::grouped(here as i64),
        places::grouped(total as i64)
    ));

    state.loupe.band.position.set_visible(!choosing::running(state));
}
