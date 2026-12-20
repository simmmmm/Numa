use super::*;

fn filter_of_this_place(state: &App, library: &Library) {
    let key = {
        let filter = state.libraries.filter.borrow();
        match (&filter.album, &filter.person) {
            _ if filter.all_libraries => "filter/everywhere".to_string(),
            (Some(album), _) => format!("filter/album/{album}"),
            (_, Some(person)) => format!("filter/person/{}", person.to_lowercase()),
            _ => format!("filter/library/{}", library.id),
        }
    };

    if state.libraries.shown.replace(Some(key.clone())).is_some_and(|shown| shown != key) {
        let kept = state.catalog.recall::<Filter>(&key).unwrap_or_default();
        let mut filter = state.libraries.filter.borrow_mut();
        *filter = Filter {
            sort: filter.sort,
            reversed: filter.reversed,
            all_libraries: filter.all_libraries,
            album: filter.album.take(),
            person: filter.person.take(),
            ..kept
        };
    }

    if choosing::holds_filter(state) {
        return;
    }
    state.catalog.remember(GRID_FILTER, &*state.libraries.filter.borrow());
    state.catalog.remember(&key, &*state.libraries.filter.borrow());
}

pub(super) fn reload_grid(state: &App) {

    close_loupe(state);
    let choice = choice_to_keep(state);

    thumbnail::cancel_pending();

    state.grid.wall.remove_all();
    state.grid.cards.borrow_mut().clear();
    state.grid.lazy.borrow_mut().clear();

    refresh_places(state);
    let Some(library) = state.libraries.current.borrow().clone() else {
        state.grid.empty.set_visible(false);
        state.grid.welcome.set_visible(true);
        return;
    };
    state.grid.welcome.set_visible(false);
    filter_of_this_place(state, &library);

    let offline = state.catalog.is_offline(library.id) && !state.libraries.filter.borrow().spans_libraries();
    state.grid.offline.set_title(&format!(
        "{} is not connected — showing what Numa remembers. Stars and flags given now go in when it is back.",
        library.label()
    ));
    state.grid.offline.set_revealed(offline);

    state.libraries.scale.set(match state.libraries.filter.borrow().spans_libraries() {
        true => cull::Scale::default(),
        false => state.catalog.scale(library.id).unwrap_or_default(),
    });

    let timed = std::time::Instant::now();
    RELOADED.set(Some(timed));
    let filter = state.libraries.filter.borrow().clone();
    let photos = match filter.spans_libraries() {
        true => state.catalog.photos_everywhere(&filter),
        false => state.catalog.photos(library.id, &filter),
    };
    let mut photos = match photos {
        Ok(photos) => photos,
        Err(err) => {
            state.toast(&format!("Could not read the catalog: {err}"));
            return;
        }
    };

    let across_libraries = filter.spans_libraries();
    refresh_folders(state, &library, if across_libraries { &[] } else { &photos });
    if let (Some(folder), false) = (state.libraries.folder.borrow().clone(), across_libraries) {
        let root = library.path.join(folder);
        photos.retain(|photo| photo.path.starts_with(&root));
    }

    filter_menu::narrow(state, &mut photos);
    tokens::recount(state);

    words::keep_reading(state);
    words::narrow(state, &mut photos);
    let nothing = if words::still_reading(state) {
        numa::io::pages::Page::StillReading
    } else {
        numa::io::pages::Page::NoMatches
    };
    super::kit::fill_empty(&state.grid.empty, nothing, |_| {});
    state.grid.empty.set_visible(photos.is_empty());

    let dividers = album_dividers(state, &filter, &mut photos);

    fill_albums_menu(state, &state.catalog.albums().unwrap_or_default());
    *state.grid.order.borrow_mut() = photos.iter().map(|photo| photo.id).collect();

    let edge = grid_edge(state);
    let aspects = aspects_of(state, &photos, edge);
    let aspects_at = timed.elapsed();

    *state.grid.lazy.borrow_mut() = photos
        .iter()
        .map(|photo| LazyThumb::new(photo.id, photo.path.clone(), photo.mtime, photo.edited, edge))
        .collect();
    marks_of(state, &photos);
    let (sections, months) = match dividers.is_empty() {
        true => sections_of(state, &photos, filter.sort),
        false => (dividers, Vec::new()),
    };
    *state.grid.cards.borrow_mut() = photos.into_iter().map(|photo| (photo.id, photo)).collect();
    state.grid.wall.fill(aspects, sections);
    choose_again(state, choice);
    state.grid.scrubber.show(&state.grid.scroller, months, across_libraries.then(|| sidebar::tints(state)));
    if timing() {
        eprintln!(
            "x-data: reload_grid {} cards: query+aspects {aspects_at:?}, cards {:?}",
            state.grid.wall.len(),
            timed.elapsed() - aspects_at
        );
    }

    if let Some(show) = state.libraries.show_filter.borrow().as_ref() {
        show();
    }

    sweep_thumbnails(state);
}

fn marks_of(state: &App, photos: &[numa::io::catalog::Photo]) {

    let with_bursts: std::collections::HashSet<i64> = photos
        .iter()
        .filter(|photo| photo.best_of_burst)
        .map(|photo| numa::io::catalog::library_of(photo.id))
        .collect();
    *state.grid.bursts.borrow_mut() = with_bursts
        .into_iter()
        .flat_map(|library| {
            let sizes = state.catalog.burst_sizes(library).unwrap_or_default();
            sizes.into_iter().map(move |(burst, size)| ((library, burst), size))
        })
        .collect();

    let libraries: std::collections::HashSet<i64> =
        photos.iter().map(|photo| numa::io::catalog::library_of(photo.id)).collect();
    *state.grid.at_home.borrow_mut() =
        libraries.into_iter().flat_map(|library| state.catalog.at_home(library).unwrap_or_default()).collect();
}

fn choice_to_keep(state: &App) -> Option<(Vec<Photo>, bool)> {
    let wall = &state.grid.wall;
    if !wall.choosing() && wall.chosen() < 2 {
        return None;
    }
    let cards = state.grid.cards.borrow();
    Some((selected_ids(state).iter().filter_map(|id| cards.get(id).cloned()).collect(), wall.choosing()))
}

fn choose_again(state: &App, choice: Option<(Vec<Photo>, bool)>) {
    let Some((photos, choosing)) = choice else { return };
    let ids: Vec<i64> = photos.iter().map(|photo| photo.id).collect();

    let (indices, held) = split_choice(&state.grid.order.borrow(), &ids, |id| state.catalog.taken_of(id).is_some());
    let mut cards = state.grid.cards.borrow_mut();
    for photo in photos.into_iter().filter(|photo| held.contains(&photo.id)) {
        cards.entry(photo.id).or_insert(photo);
    }
    drop(cards);
    state.grid.wall.keep_choice(&indices, held, choosing);
}

fn split_choice(order: &[i64], chosen: &[i64], exists: impl Fn(i64) -> bool) -> (Vec<usize>, Vec<i64>) {
    let at: HashMap<i64, usize> = order.iter().enumerate().map(|(index, id)| (*id, index)).collect();
    let mut indices = Vec::new();
    let mut held = Vec::new();
    for &id in chosen {
        match at.get(&id) {
            Some(&index) => indices.push(index),
            None if exists(id) => held.push(id),
            None => {}
        }
    }
    (indices, held)
}

fn photos_said(count: usize) -> String {
    format!("{} {}", places::grouped(count as i64), if count == 1 { "photo" } else { "photos" })
}

fn album_dividers(state: &App, filter: &Filter, photos: &mut Vec<Photo>) -> Vec<justified::Section> {
    let (Some(album), None, Sort::Captured) = (filter.album.as_deref(), filter.chapter.as_deref(), filter.sort) else {
        return Vec::new();
    };
    if photos.is_empty() || words::ranked(state) {
        return Vec::new();
    }
    let ids: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
    let sections = state.catalog.grid_sections(album, &ids).unwrap_or_default();
    if sections.is_empty() {
        return Vec::new();
    }
    let mut by_id: HashMap<i64, Photo> = photos.drain(..).map(|photo| (photo.id, photo)).collect();
    let mut dividers = Vec::new();
    for section in sections {
        let start = photos.len();
        photos.extend(section.ids.iter().filter_map(|id| by_id.remove(id)));
        let title = if section.chapter.is_some() { section.name } else { "In No Chapter".to_string() };
        let menu = section.chapter.map(|key| {
            let menu = gio::Menu::new();
            for (label, action) in [("Rename…", "album.rename-chapter"), ("Remove Chapter…", "album.remove-chapter")]
            {
                let item = gio::MenuItem::new(Some(label), None);
                item.set_action_and_target_value(Some(action), Some(&key.to_variant()));
                menu.append_item(&item);
            }
            menu.upcast()
        });
        dividers.push(justified::Section {
            start,
            title,
            caption: photos_said(photos.len() - start),
            menu,
            chapter: true,
        });
    }
    dividers
}

fn sections_of(state: &App, photos: &[Photo], sort: Sort) -> (Vec<justified::Section>, Vec<scrubber::Month>) {
    if photos.is_empty() || words::ranked(state) {
        return (Vec::new(), Vec::new());
    }
    let section = |start: usize, title: &str, count: usize| justified::Section {
        start,
        title: title.to_string(),
        caption: photos_said(count),
        menu: None,
        chapter: false,
    };
    if sort != Sort::Captured {
        return (vec![section(0, sort_name(sort), photos.len())], Vec::new());
    }
    let mut runs: Vec<(usize, String)> = Vec::new();
    let mut day = None;
    for (at, photo) in photos.iter().enumerate() {
        let when = photo.taken.unwrap_or(photo.mtime);

        if day.replace(when.div_euclid(86_400)) == Some(when.div_euclid(86_400)) {
            continue;
        }
        let month = month_name(when);
        if runs.last().is_none_or(|(_, last)| *last != month) {
            runs.push((at, month));
        }
    }
    let ends = runs.iter().skip(1).map(|(start, _)| *start).chain([photos.len()]).collect::<Vec<_>>();
    let sections = runs.iter().zip(&ends).map(|((start, month), end)| section(*start, month, end - start)).collect();
    let months = runs
        .into_iter()
        .zip(ends)
        .map(|((start, name), end)| {
            let mut libraries: Vec<(i64, usize)> = Vec::new();
            for photo in &photos[start..end] {
                let library = numa::io::catalog::library_of(photo.id);
                match libraries.iter_mut().find(|(id, _)| *id == library) {
                    Some((_, n)) => *n += 1,
                    None => libraries.push((library, 1)),
                }
            }
            libraries.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            scrubber::Month { name, count: end - start, libraries }
        })
        .collect();
    (sections, months)
}

pub(super) const MONTH_NAMES: [&str; 12] = [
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

fn month_name(when: i64) -> String {
    let day = numa::io::import::day(when, 0);
    let mut parts = day.split('-');
    let (year, month) = (parts.next().unwrap_or_default(), parts.next().and_then(|month| month.parse::<usize>().ok()));
    format!("{} {year}", MONTH_NAMES[month.unwrap_or(1).clamp(1, 12) - 1])
}

fn aspects_of(state: &App, photos: &[Photo], edge: u32) -> Vec<f32> {
    let found: Vec<(f32, bool)> = {
        use rayon::prelude::*;
        photos
            .par_iter()
            .map(|photo| match photo.aspect {
                Some(aspect) => (aspect, false),
                None => numa::io::thumbs::cached_size(&photo.path, photo.mtime, edge)
                    .or_else(|| numa::io::thumbs::cached_size(&photo.path, photo.mtime, GRID_THUMB_EDGE))
                    .map_or((justified::UNKNOWN_ASPECT, false), |(width, height)| {
                        (width as f32 / height.max(1) as f32, true)
                    }),
            })
            .collect()
    };
    let learnt: Vec<(i64, f32)> = photos
        .iter()
        .zip(&found)
        .filter(|(_, (_, read))| *read)
        .map(|(photo, (aspect, _))| (photo.id, *aspect))
        .collect();
    if !learnt.is_empty() {
        if let Err(err) = state.catalog.set_aspects(&learnt) {
            log::warn!("could not keep {} photographs' shapes: {err}", learnt.len());
        }
    }
    found.into_iter().map(|(aspect, _)| aspect).collect()
}

thread_local! {

    static RELOADED: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
}

pub(super) fn grid_shown(first: usize, last: usize, count: usize) {
    if let Some(reloaded) = RELOADED.take().filter(|_| timing()) {
        eprintln!(
            "timing: grid shown, cards {first}..={last} of {count}, {:.0} ms after the reload, {:.0} ms after start",
            reloaded.elapsed().as_secs_f64() * 1000.0,
            since_start_ms()
        );
    }
}

#[derive(Clone)]
pub(super) struct State {

    pub(super) wall: Justified,
    pub(super) empty: adw::StatusPage,

    pub(super) welcome: adw::StatusPage,

    pub(super) cards: Rc<RefCell<HashMap<i64, Photo>>>,

    pub(super) order: Rc<RefCell<Vec<i64>>>,

    pub(super) lazy: Rc<RefCell<Vec<LazyThumb>>>,

    pub(super) learnt: Rc<RefCell<Vec<(i64, f32)>>>,

    pub(super) scroller: gtk::ScrolledWindow,

    pub(super) stale: Rc<Cell<bool>>,

    pub(super) thumbnail_generation: Rc<Cell<u64>>,

    pub(super) thumbnail_watch: Rc<Cell<bool>>,

    pub(super) offline: adw::Banner,

    pub(super) bursts: Rc<RefCell<HashMap<(i64, i64), u32>>>,

    pub(super) at_home: Rc<RefCell<HashMap<i64, (String, u64)>>>,

    pub(super) scrubber: scrubber::Scrubber,

    pub(super) header_end: gtk::Box,

    pub(super) card_banner: adw::Banner,

    pub(super) folders_banner: adw::Banner,
    pub(super) extras_banner: adw::Banner,
    pub(super) update_banner: adw::Banner,

    pub(super) clock_offer: gtk::Revealer,
}

impl State {
    pub(super) fn new(empty: adw::StatusPage) -> Self {
        Self {
            wall: Justified::default(),
            empty,

            welcome: super::kit::empty_page(numa::io::pages::Page::NoFolders, |_| {}),
            cards: Rc::new(RefCell::new(HashMap::new())),
            order: Rc::new(RefCell::new(Vec::new())),
            lazy: Rc::new(RefCell::new(Vec::new())),
            learnt: Rc::default(),
            scroller: gtk::ScrolledWindow::new(),
            stale: Rc::new(Cell::new(false)),
            thumbnail_generation: Rc::new(Cell::new(0)),
            thumbnail_watch: Rc::new(Cell::new(false)),
            offline: adw::Banner::new(""),
            bursts: Rc::default(),
            at_home: Rc::default(),
            scrubber: scrubber::Scrubber::new(),
            header_end: gtk::Box::new(gtk::Orientation::Horizontal, 6),
            card_banner: adw::Banner::new(""),
            folders_banner: adw::Banner::new(""),
            extras_banner: adw::Banner::new(""),
            update_banner: adw::Banner::new(""),
            clock_offer: gtk::Revealer::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_month_is_named_by_the_cameras_clock() {
        assert_eq!(super::month_name(0), "January 1970");

        assert_eq!(super::month_name(1_793_489_400), "October 2026");
    }

    #[test]
    fn a_new_filter_keeps_the_choice_by_id() {
        let order = [40, 10, 30];
        let (indices, held) = super::split_choice(&order, &[10, 20, 50], |id| id != 50);
        assert_eq!(indices, vec![1]);
        assert_eq!(held, vec![20]);

        let (indices, held) = super::split_choice(&[10, 20, 30], &[10, 20], |_| true);
        assert_eq!((indices, held), (vec![0, 1], vec![]));
    }
}
