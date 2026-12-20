use super::*;

use numa::io::words::{self as seen, Index, THINGS};

const WANTED: &str = "words-wanted";

#[derive(Clone)]
pub(super) struct State {

    query: Rc<RefCell<Option<(String, Option<Vec<f32>>)>>>,

    who: Rc<RefCell<Option<std::collections::HashSet<i64>>>>,

    thing: Rc<Cell<Option<usize>>>,

    indexes: Rc<RefCell<HashMap<i64, Index>>>,

    things: Rc<RefCell<Option<Rc<Vec<Vec<f32>>>>>>,

    reading: Rc<RefCell<Option<i64>>>,
    checked: Rc<RefCell<std::collections::HashSet<i64>>>,

    stopped: Rc<Cell<bool>>,

    asked: Rc<Cell<bool>>,

    making: Rc<Cell<bool>>,

    pub(super) bar: gtk::Revealer,
    pub(super) entry: gtk::SearchEntry,

    pub(super) suggestions: tokens::Suggestions,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            query: Rc::default(),
            who: Rc::default(),
            thing: Rc::default(),
            indexes: Rc::default(),
            things: Rc::default(),
            reading: Rc::default(),
            checked: Rc::default(),
            stopped: Rc::default(),
            asked: Rc::default(),
            making: Rc::default(),
            bar: gtk::Revealer::new(),
            entry: gtk::SearchEntry::new(),
            suggestions: tokens::Suggestions::new(),
        }
    }
}

pub(super) fn build_search_bar(state: &App) -> gtk::Revealer {
    let words = &state.libraries.words;
    let entry = &words.entry;
    entry.set_placeholder_text(Some("Search by names or words"));
    entry.set_hexpand(true);
    entry.set_width_chars(30);
    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(380);
    clamp.set_child(Some(entry));
    words.bar.set_child(Some(&clamp));

    words.bar.set_transition_type(gtk::RevealerTransitionType::SlideLeft);
    words.bar.set_transition_duration(150);
    words.bar.set_reveal_child(false);

    entry.connect_stop_search(glib::clone!(
        #[strong]
        state,
        move |entry| {
            if entry.text().is_empty() {
                state.libraries.words.bar.set_reveal_child(false);
            } else {
                entry.set_text("");
            }
        }
    ));

    tokens::install(state, entry);
    entry.connect_search_changed(glib::clone!(
        #[strong]
        state,
        move |entry| {
            let text = entry.text();
            let text = text.trim();
            if text.is_empty() {
                tokens::hide(&state);
                stop_words(&state);
            } else if query_text(&state).as_deref() != Some(text) {
                tokens::show(&state, text);
            }
        }
    ));
    entry.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_| {
            tokens::hide(&state);
            search_now(&state);
        }
    ));

    words.bar.connect_reveal_child_notify(glib::clone!(
        #[strong]
        state,
        move |bar| {
            if bar.reveals_child() {
                state.libraries.words.entry.grab_focus();
            } else {
                tokens::hide(&state);
                stop_words(&state);
            }
        }
    ));
    words.bar.clone()
}

fn query_text(state: &App) -> Option<String> {
    state.libraries.words.query.borrow().as_ref().map(|(text, _)| text.clone())
}

pub(super) fn search_now(state: &App) {
    let text = state.libraries.words.entry.text();
    search(state, text.trim());
}

pub(super) fn install_search_action(state: &App, window: &adw::ApplicationWindow) {
    let action = gio::SimpleAction::new("search-words", None);
    action.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| {
            if state.stack.visible_child_name().as_deref() != Some("library") || state.grid.welcome.is_visible() {
                return;
            }
            let words = &state.libraries.words;

            if words.bar.reveals_child() {
                words.entry.select_region(0, -1);
            }
            words.bar.set_reveal_child(true);
            words.entry.grab_focus();
        }
    ));
    window.add_action(&action);
    if let Some(app) = window.application() {
        app.set_accels_for_action("win.search-words", &["<primary>f"]);
    }
    tokens::close_on_clicks(state, window);
}

pub(super) fn search_button(state: &App) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::new();
    button.set_icon_name("system-search-symbolic");
    button.set_tooltip_text(Some("Search by names or words (Ctrl+F)"));
    button.bind_property("active", &state.libraries.words.bar, "reveal-child").bidirectional().sync_create().build();
    button
}

fn search(state: &App, text: &str) {
    let words = &state.libraries.words;
    if text.is_empty() {
        stop_words(state);
        return;
    }

    let (who, rest) = people_in(state, text);
    if !rest.is_empty() && !seen::installed() {
        offer(state);
        return;
    }
    words.stopped.set(false);
    words.who.replace(who);
    if rest.is_empty() {

        words.query.replace(Some((text.to_string(), Some(Vec::new()))));
        reload_grid(state);
        return;
    }
    state.catalog.remember(WANTED, &true);
    words.query.replace(Some((text.to_string(), None)));
    let (state, text) = (state.clone(), text.to_string());
    glib::spawn_future_local(async move {
        let asked = rest;
        let numbers = gio::spawn_blocking(move || seen::embed_text(&asked)).await;
        let numbers = match numbers {
            Ok(Ok(numbers)) => numbers,
            Ok(Err(err)) => {
                log::warn!("search by words: {err}");
                state.toast("Search by words could not start its model");
                return;
            }
            Err(_) => return,
        };

        {
            let mut query = state.libraries.words.query.borrow_mut();
            match query.as_mut() {
                Some((now, kept)) if *now == text => *kept = Some(numbers),
                _ => return,
            }
        }
        reload_grid(&state);
    });
}

pub(super) fn forget_query(state: &App) {
    let words = &state.libraries.words;
    words.query.take();
    words.who.take();
    if !words.entry.text().is_empty() {
        words.entry.set_text("");
    }
    words.bar.set_reveal_child(false);
}

fn stop_words(state: &App) {
    state.libraries.words.who.take();
    if state.libraries.words.query.take().is_some() {
        reload_grid(state);
    }
}

pub(super) fn forget_thing(state: &App) {
    state.libraries.words.thing.set(None);
}

pub(super) fn chips(state: &App) -> (Option<String>, Option<&'static str>) {
    let words = &state.libraries.words;
    let query = words.query.borrow().as_ref().filter(|(_, numbers)| numbers.is_some()).map(|(text, _)| text.clone());
    (query, words.thing.get().map(|at| THINGS[at]))
}

fn offer(state: &App) {
    let words = &state.libraries.words;
    if words.asked.replace(true) {
        state.toast("Search by words needs its download — Preferences has it under Models");
        return;
    }
    downloads::ask_for(
        state,
        seen::MODEL,
        "Search by Words?",
        "Numa looks at your photographs on this computer to find what is in them, in English or Dutch. \
         Nothing is sent anywhere. It needs a download once, then reads each folder in the background.",
        |state| {

            state.catalog.remember(WANTED, &true);
            keep_reading(state);
            let text = state.libraries.words.entry.text();
            search(state, text.trim());
        },
    );
}

pub(super) fn still_reading(state: &App) -> bool {
    let words = &state.libraries.words;

    let model = words
        .query
        .borrow()
        .as_ref()
        .is_some_and(|(_, numbers)| numbers.as_ref().is_none_or(|numbers| !numbers.is_empty()));
    let narrowing = model || words.thing.get().is_some();
    narrowing && words.reading.borrow().is_some()
}

fn shown(state: &App) -> Vec<Library> {
    match state.libraries.filter.borrow().spans_libraries() {
        true => state.libraries.all.borrow().clone(),
        false => state.libraries.current.borrow().iter().cloned().collect(),
    }
}

fn index_of<'a>(state: &App, indexes: &'a mut HashMap<i64, Index>, library: i64) -> Option<&'a mut Index> {
    if let std::collections::hash_map::Entry::Vacant(e) = indexes.entry(library) {
        let root = state.libraries.all.borrow().iter().find(|known| known.id == library)?.path.clone();
        e.insert(Index::open(&root));
    }
    indexes.get_mut(&library)
}

pub(super) fn ranked(state: &App) -> bool {
    state
        .libraries
        .words
        .query
        .borrow()
        .as_ref()
        .is_some_and(|(_, numbers)| numbers.as_ref().is_some_and(|numbers| !numbers.is_empty()))
}

pub(super) fn narrow(state: &App, photos: &mut Vec<Photo>) {
    let words = &state.libraries.words;
    let query = words.query.borrow().as_ref().and_then(|(_, numbers)| numbers.clone());
    let thing = words.thing.get();
    let things = words.things.borrow().clone();
    if query.is_none() && thing.is_none() {
        return;
    }
    let mut indexes = words.indexes.borrow_mut();
    let libraries: std::collections::HashSet<i64> =
        photos.iter().map(|photo| numa::io::catalog::library_of(photo.id)).collect();
    for library in libraries {
        let Some(index) = index_of(state, &mut indexes, library) else { continue };
        if let (Some(_), Some(things)) = (thing, &things) {
            index.see(things);
        }
    }
    let numbers_of =
        |photo: &Photo| indexes.get(&numa::io::catalog::library_of(photo.id))?.get(&photo.path, photo.mtime);
    if let Some(thing) = thing {
        let has = |photo: &Photo| {
            let index = indexes.get(&numa::io::catalog::library_of(photo.id));
            index.and_then(|index| index.saw(&photo.path, photo.mtime)).is_some_and(|seen| seen.contains(&thing))
        };
        photos.retain(has);
    }
    if let (Some(_), Some(who)) = (&query, words.who.borrow().as_ref()) {
        photos.retain(|photo| who.contains(&photo.id));
    }
    if let Some(query) = query.filter(|numbers| !numbers.is_empty()) {
        let scored: Vec<(Photo, f32)> = std::mem::take(photos)
            .into_iter()
            .filter_map(|photo| {
                let score = seen::cosine(numbers_of(&photo)?, &query);
                Some((photo, score))
            })
            .collect();
        *photos = seen::ranked(scored).into_iter().map(|(photo, _)| photo).collect();
    }
}

fn people_in(state: &App, text: &str) -> (Option<std::collections::HashSet<i64>>, String) {
    seen::people_in(&state.catalog, &shown(state), text)
}

pub(super) fn keep_reading(state: &App) {
    let words = &state.libraries.words;
    if words.stopped.get()
        || !seen::installed()
        || numa::core::power::frugal()
        || !state.catalog.recall::<bool>(WANTED).unwrap_or(false)
    {
        return;
    }

    if words.reading.borrow().is_some() {
        return;
    }
    let checked = words.checked.borrow().clone();
    let Some(library) = shown(state)
        .into_iter()
        .find(|library| !checked.contains(&library.id) && !state.catalog.is_offline(library.id))
    else {
        return;
    };
    let Ok(photos) = state.catalog.photos(library.id, &Filter::default()) else { return };
    let pending: Vec<(PathBuf, i64)> = {
        let mut indexes = words.indexes.borrow_mut();
        let Some(index) = index_of(state, &mut indexes, library.id) else { return };
        photos
            .into_iter()
            .filter(|photo| index.get(&photo.path, photo.mtime).is_none())
            .map(|photo| (photo.path, photo.mtime))
            .collect()
    };
    if pending.is_empty() {
        words.checked.borrow_mut().insert(library.id);
        keep_reading(state);
        return;
    }
    let cancel = Cancel::default();
    words.reading.replace(Some(library.id));
    glib::spawn_future_local(read_library(state.clone(), library, pending, cancel));
}

pub(super) fn read_imported(state: &App, libraries: &[i64]) {
    if !seen::installed() {
        return;
    }
    let words = &state.libraries.words;
    state.catalog.remember(WANTED, &true);
    words.stopped.set(false);
    words.checked.borrow_mut().retain(|id| !libraries.contains(id));
    keep_reading(state);
}

pub(super) fn searching(state: &App) -> bool {
    let words = &state.libraries.words;
    words.query.borrow().as_ref().is_some_and(|(_, numbers)| numbers.is_some()) || words.thing.get().is_some()
}

async fn read_library(state: App, library: Library, pending: Vec<(PathBuf, i64)>, cancel: Cancel) {

    const CHUNK: usize = 32;
    let total = pending.len();

    let mut progress = None;
    let mut done = 0;
    let mut failed = None;
    for chunk in pending.chunks(CHUNK) {
        let moved = !shown(&state).iter().any(|now| now.id == library.id);
        if cancel.stopped() || moved || numa::core::power::frugal() {
            break;
        }
        let work = chunk.to_vec();
        let read = gio::spawn_blocking(move || numa::core::power::quietly(|| seen::read_photos(work))).await;
        match read {
            Ok(Ok(read)) => {
                let mut indexes = state.libraries.words.indexes.borrow_mut();
                if let Some(Err(err)) = index_of(&state, &mut indexes, library.id).map(|index| index.add(read)) {
                    failed = Some(err.to_string());
                    break;
                }
            }
            Ok(Err(err)) => {
                failed = Some(err);
                break;
            }
            Err(_) => break,
        }
        done += chunk.len();
        if progress.is_none() && total >= 2 * CHUNK && searching(&state) {
            progress = Some(progress_toast(&state, &cancel));
        }
        if let Some((_, text, bar)) = &progress {
            let fraction = done as f64 / total as f64;
            text.set_text(&format!(
                "Reading {} for search by words — {} of {} · {:.0} %",
                library.label(),
                places::grouped(done as i64),
                places::grouped(total as i64),
                fraction * 100.0
            ));
            bar.set_fraction(fraction);
        }
    }
    if let Some((toast, _, _)) = progress {
        toast.dismiss();
    }
    let words = &state.libraries.words;
    words.reading.replace(None);

    words.stopped.set(cancel.stopped());
    if let Some(err) = failed {
        log::warn!("reading {} for words: {err}", library.path.display());
    } else if done == total {
        words.checked.borrow_mut().insert(library.id);
    }
    if searching(&state) && done > 0 {
        reload_grid(&state);
    }

    keep_reading(&state);
}

pub(super) fn seen_in(state: &App, photos: &[Photo], ready: impl Fn() + 'static) -> Option<HashMap<i64, Vec<usize>>> {
    if !seen::installed() {
        return None;
    }
    let words = &state.libraries.words;
    let Some(things) = words.things.borrow().clone() else {
        make_things(state, ready);
        return None;
    };
    let mut indexes = words.indexes.borrow_mut();
    let libraries: std::collections::HashSet<i64> =
        photos.iter().map(|photo| numa::io::catalog::library_of(photo.id)).collect();
    for library in libraries {
        if let Some(index) = index_of(state, &mut indexes, library) {
            index.see(&things);
        }
    }
    let saw: HashMap<i64, Vec<usize>> = photos
        .iter()
        .filter_map(|photo| {
            Some((
                photo.id,
                indexes.get(&numa::io::catalog::library_of(photo.id))?.saw(&photo.path, photo.mtime)?.to_vec(),
            ))
        })
        .collect();
    (!saw.is_empty()).then_some(saw)
}

pub(super) fn thing(state: &App) -> Option<usize> {
    state.libraries.words.thing.get()
}

pub(super) fn set_thing(state: &App, thing: Option<usize>) {
    state.libraries.words.thing.set(thing);
}

pub(super) fn narrow_but_thing(state: &App, photos: &mut Vec<Photo>) {
    let thing = state.libraries.words.thing.take();
    narrow(state, photos);
    state.libraries.words.thing.set(thing);
}

fn make_things(state: &App, ready: impl Fn() + 'static) {
    if state.libraries.words.making.replace(true) {
        return;
    }
    let state = state.clone();
    glib::spawn_future_local(async move {
        let made = gio::spawn_blocking(seen::things).await;
        state.libraries.words.making.set(false);
        match made {
            Ok(Ok(things)) => {
                state.libraries.words.things.replace(Some(Rc::new(things)));
                ready();
            }
            Ok(Err(err)) => log::warn!("things numa saw: {err}"),
            Err(_) => {}
        }
    });
}
