use super::*;

pub(super) fn shelve_libraries(libraries: &[Library]) -> (Vec<&Library>, Vec<(String, Vec<&Library>)>) {
    let mut runs: Vec<(String, Vec<&Library>)> = Vec::new();
    for library in libraries {
        let parent = library
            .path
            .parent()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        match runs.last_mut() {
            Some((holding, run)) if *holding == parent && !parent.is_empty() => run.push(library),
            _ => runs.push((parent, vec![library])),
        }
    }

    let (grouped, alone): (Vec<_>, Vec<_>) = match runs.len() {
        0 | 1 => (Vec::new(), runs),
        _ => runs.into_iter().partition(|(_, run)| run.len() > 1),
    };
    (alone.into_iter().flat_map(|(_, run)| run).collect(), grouped)
}

#[derive(Clone)]
pub(super) enum Place {

    Everywhere,
    Library(Library),

    Album(String),

    Person(String),
}

pub(super) fn refresh_places(state: &App) {
    let names = state.catalog.names().unwrap_or_else(|err| {
        log::warn!("could not read who has a name: {err}");
        Vec::new()
    });
    let albums = state.catalog.albums().unwrap_or_else(|err| {
        log::warn!("could not read the albums: {err}");
        Vec::new()
    });
    let libraries = state.libraries.all.borrow().clone();
    {
        let mut filter = state.libraries.filter.borrow_mut();
        if filter.person.as_ref().is_some_and(|person| !names.iter().any(|name| name.eq_ignore_ascii_case(person))) {
            filter.person = None;
        }
        if filter.album.as_ref().is_some_and(|album| !albums.iter().any(|(key, _)| key == album)) {
            filter.album = None;
        }
    }
    fill_albums_menu(state, &albums);

    let mut libraries: Vec<&Library> = libraries.iter().collect();
    places::in_order(state, &mut libraries);
    let mut places = vec![Place::Everywhere];
    places.extend(libraries.into_iter().map(|library| Place::Library(library.clone())));
    places.extend(albums.into_iter().map(|(key, _)| Place::Album(key)));
    places.extend(names.into_iter().map(Place::Person));
    *state.libraries.places.borrow_mut() = places;
    sidebar::fill(state);

    if state.stack.visible_child_name().as_deref() == Some("albums") {
        show_albums(state);
    }
}

pub(super) fn current_place(state: &App) -> Place {
    let filter = state.libraries.filter.borrow();
    match (&filter.album, &filter.person) {
        _ if filter.all_libraries => Place::Everywhere,
        (Some(album), _) => Place::Album(album.clone()),
        (_, Some(person)) => Place::Person(person.clone()),
        _ => state.libraries.current.borrow().clone().map_or(Place::Everywhere, Place::Library),
    }
}

pub(super) fn show_place(state: &App, place: Place) {
    let started = std::time::Instant::now();

    let narrowed = state.libraries.filter.borrow_mut().chapter.take().is_some();
    let album = match &place {
        Place::Album(key) => Some(key.clone()),
        _ => None,
    };
    opened_from(state);
    choose_place(state, place);
    if narrowed {

        state.libraries.narrow.replace(Default::default());
        reload_grid(state);
    }

    library_page::show_head(state);

    match album {
        Some(key) if album_page::has_page(state, &key) => album_page::show(state, &key),
        Some(key) => {

            state.libraries.album.key.replace(Some(key));
            state.stack.set_visible_child_name("library");
        }
        None => state.stack.set_visible_child_name("library"),
    }
    sidebar::mark(state);

    log::info!("a place: {} ms on the main thread", started.elapsed().as_millis());
}

thread_local! {

    static ASKED_FROM_HOME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    static FROM_HOME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {

    static ASKED_FROM_SIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    static OPENER: std::cell::Cell<(&'static str, f64)> = const { std::cell::Cell::new(("", 0.0)) };
}

pub(super) fn show_place_from_side(state: &App, place: Place) {
    ASKED_FROM_SIDE.set(true);
    show_place(state, place);
}

fn opened_from(state: &App) {
    let from_side = ASKED_FROM_SIDE.replace(false);
    let page = match state.stack.visible_child_name().as_deref() {
        _ if from_side => "",
        Some("today") => "today",
        Some("libraries") => "libraries",
        Some("home") => "home",
        Some("albums") => "albums",
        Some("people") => "people",
        Some("places") => "places",
        _ => "",
    };
    let scrolled = state
        .stack
        .visible_child()
        .and_then(|child| scroller(&child))
        .map_or(0.0, |scroller| scroller.vadjustment().value());
    OPENER.set((page, scrolled));
}

fn scroller(widget: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    if let Some(scroller) = widget.downcast_ref::<gtk::ScrolledWindow>() {
        return Some(scroller.clone());
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        if let Some(found) = scroller(&widget) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

pub(super) fn opener() -> &'static str {
    OPENER.get().0
}

pub(super) fn scroll_back(state: &App) {
    let (_, scrolled) = OPENER.get();
    let Some(scroller) = state.stack.visible_child().and_then(|child| scroller(&child)) else { return };
    glib::idle_add_local_once(move || scroller.vadjustment().set_value(scrolled));
}

pub(super) fn show_place_from_home(state: &App, place: Place) {
    ASKED_FROM_HOME.set(true);
    show_place(state, place);
}

pub(super) fn from_home() -> bool {
    FROM_HOME.get()
}

pub(super) fn choose_place(state: &App, place: Place) {
    FROM_HOME.set(ASKED_FROM_HOME.replace(false));
    let unchanged = {
        let filter = state.libraries.filter.borrow();
        match &place {
            Place::Everywhere => filter.all_libraries,
            Place::Album(key) => filter.album.as_ref() == Some(key),
            Place::Person(name) => filter.person.as_ref() == Some(name),
            Place::Library(library) => {
                !filter.spans_libraries()
                    && state.libraries.current.borrow().as_ref().is_some_and(|open| open.id == library.id)
            }
        }
    };

    if unchanged && !state.grid.stale.replace(false) {
        return;
    }

    state.libraries.narrow.replace(Default::default());

    state.libraries.filter.borrow_mut().in_one_library();
    let library = matches!(place, Place::Library(_));
    match place {
        Place::Everywhere => state.libraries.filter.borrow_mut().all_libraries = true,
        Place::Album(key) => state.libraries.filter.borrow_mut().album = Some(key),
        Place::Person(name) => state.libraries.filter.borrow_mut().person = Some(name),
        Place::Library(library) => {
            remember_library(state, Some(&library));
            *state.libraries.current.borrow_mut() = Some(library);
        }
    }
    reload_grid(state);

    offer_clocks(state);
    sidecars::offer(state);

    if library {
        home_sync::opened(state);
    }
}

pub(super) fn rescan_everywhere(state: &App) {
    let libraries: Vec<Library> =
        state.libraries.all.borrow().iter().filter(|library| !folder_is_missing(&library.path)).cloned().collect();
    sync_in_background(state, libraries, |state, added| {
        reload_grid(state);
        state.toast(&format!("Rescanned: {added} new photo(s)"));
    });
}
