use super::*;

pub(super) fn describe_new_library(state: &App, window: &adw::ApplicationWindow, library: i64, count: usize) {
    let paths = sample(state, library);
    let (state, window) = (state.clone(), window.clone());
    glib::spawn_future_local(async move {
        let found = gio::spawn_blocking(move || numa::io::catalog::cameras_in(&paths)).await;
        let Ok(numa::io::catalog::Cameras { cameras, unread, sampled }) = found else { return };

        let mut lines = Vec::new();
        for (profiled, answer) in [
            (true, "camera profile found"),
            (false, "no camera profile; colour comes from the matrix in the file, which is fine"),
        ] {
            let names: Vec<&str> =
                cameras.iter().filter(|(_, (_, has))| *has == profiled).map(|(name, _)| name.as_str()).collect();
            if !names.is_empty() {
                lines.push(format!("• {} — {answer}", names.join(", ")));
            }
        }
        if unread > 0 {
            lines.push(format!("• {unread} RAW file(s) whose details could not be read"));
        }
        let cameras_text = if lines.is_empty() {
            "No RAW files in the first photographs looked at.".to_string()
        } else {
            format!("Cameras, from {sampled} of the {count} photographs:\n{}", lines.join("\n"))
        };
        let body = format!(
            "{cameras_text}\n\nAnalyse measures sharpness, blown highlights, bursts and faces. \
             Suggested ratings, “best of burst” and People depend on it. It runs while you \
             browse and can be stopped; for {count} photographs expect some minutes."
        );
        let alert = adw::AlertDialog::new(Some("What Numa found"), Some(&body));
        alert.add_response("later", "Later");
        alert.add_response("analyse", "Analyse Now");
        alert.set_default_response(Some("analyse"));
        let state = state.clone();
        alert.connect_response(None, move |_, response| {
            if response == "analyse" {
                if let Some(button) = state.libraries.analyse_button.borrow().as_ref() {
                    button.emit_clicked();
                }
            }
        });
        alert.present(Some(&window));
    });
}

pub(super) fn sample(state: &App, library: i64) -> Vec<PathBuf> {

    let photos = state.catalog.photos(library, &Filter::default()).unwrap_or_default();
    photos.into_iter().map(|photo| photo.path).take(numa::io::catalog::CAMERA_SAMPLE).collect()
}

pub(super) fn refresh_folders(state: &App, library: &Library, photos: &[Photo]) {
    let mut folders: std::collections::BTreeSet<PathBuf> = Default::default();
    for photo in photos {
        let Ok(relative) = photo.path.strip_prefix(&library.path) else { continue };
        let mut parent = relative.parent();
        while let Some(folder) = parent.filter(|folder| !folder.as_os_str().is_empty()) {
            folders.insert(folder.to_path_buf());
            parent = folder.parent();
        }
    }
    let folders: Vec<PathBuf> = folders.into_iter().collect();
    if state.libraries.folder.borrow().as_ref().is_some_and(|chosen| !folders.contains(chosen)) {
        state.libraries.folder.replace(None);
    }
    *state.libraries.folders.borrow_mut() = folders;
}

const SCAN_AT_MOST: std::time::Duration = std::time::Duration::from_secs(15);

pub(super) fn rescan_in_background(state: &App, changed: bool) {
    follow_drive(state);
    let Some(library) = state.libraries.current.borrow().clone() else { return };

    if tethering_into(library.id) {
        return;
    }

    if folder_is_missing(&library.path) {
        return;
    }
    let walked = state
        .libraries
        .walked
        .borrow()
        .as_ref()
        .filter(|(id, _)| *id == library.id)
        .map(|(_, folders)| folders.clone());
    let now = std::time::Instant::now();
    if !changed
        && walked.is_some()
        && state.libraries.scanned.get().is_some_and(|last| now.duration_since(last) < SCAN_AT_MOST)
    {
        return;
    }

    if state.libraries.scanning.get() {
        rescan_soon(state);
        return;
    }
    state.libraries.scanning.set(true);
    state.libraries.scanned.set(Some(now));
    let state = state.clone();
    glib::spawn_future_local(async move {
        if let (false, Some(folders)) = (changed, walked) {
            if matches!(gio::spawn_blocking(move || numa::io::catalog::moved(&folders)).await, Ok(false)) {
                state.libraries.scanning.set(false);
                return;
            }
        }
        let known = state.catalog.known_files(&library).unwrap_or_default();
        let root = library.path.clone();
        let found =
            gio::spawn_blocking(move || (first_walk(numa::io::catalog::scan(&root, &known), &known), far(&root))).await;
        state.libraries.scanning.set(false);
        let Ok((found, far)) = found else { return };

        if state.libraries.current.borrow().as_ref().map(|open| open.id) != Some(library.id) {
            return;
        }
        watch(&state, library.id, &found.folders, far);
        let changes = match state.catalog.apply_scan(&library, &found) {
            Ok(changes) => changes,
            Err(err) => {
                log::warn!("rescan of {}: {err}", library.path.display());
                return;
            }
        };
        if !changes.any() {
            return;
        }
        if changes.added > 0 {
            sidecars::walked(&state, library.id);
        }
        tell_sidecars(&state, &changes.sidecars);
        if state.stack.visible_child_name().as_deref() != Some("library") {
            state.grid.stale.set(true);
            return;
        }
        let adjustment = state.grid.scroller.vadjustment();
        let was = adjustment.value();
        reload_grid(&state);
        glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || adjustment.set_value(was));
        if changes.added > 0 {
            state.toast(&match changes.added {
                1 => "1 new photo".to_string(),
                n => format!("{n} new photos"),
            });
        }
    });
}

pub(super) fn far(root: &Path) -> bool {
    let remote = gio::File::for_path(root)
        .query_filesystem_info("filesystem::remote", gio::Cancellable::NONE)
        .map_or(true, |info| info.boolean("filesystem::remote"));
    remote || root.starts_with("/run/media") || root.starts_with("/media")
}

fn watch(state: &App, library: i64, folders: &[(PathBuf, Option<std::time::SystemTime>)], far: bool) {
    *state.libraries.walked.borrow_mut() = Some((library, folders.to_vec()));
    let mut watching = state.libraries.watching.borrow_mut();
    let wanted = if far { 0 } else { folders.len() };
    let same = watching.0 == library
        && watching.1.len() == wanted
        && watching.1.iter().zip(folders).all(|((watched, _), (folder, _))| watched == folder);
    if same {
        return;
    }

    watching.1.clear();
    watching.0 = library;
    if far {
        return;
    }
    for (folder, _) in folders {
        let Ok(monitor) =
            gio::File::for_path(folder).monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        else {
            continue;
        };
        monitor.connect_changed(glib::clone!(
            #[strong]
            state,
            move |_, file, _, event| {
                use gio::FileMonitorEvent as Event;

                let hidden = file.basename().is_some_and(|name| name.to_string_lossy().starts_with('.'));
                let what = matches!(
                    event,
                    Event::Created
                        | Event::Deleted
                        | Event::MovedIn
                        | Event::MovedOut
                        | Event::Renamed
                        | Event::ChangesDoneHint
                );
                if what && !hidden {
                    rescan_soon(&state);
                }
            }
        ));
        watching.1.push((folder.clone(), monitor));
    }
}

fn rescan_soon(state: &App) {
    if state.libraries.pending.replace(true) {
        return;
    }
    let state = state.clone();
    glib::timeout_add_local(std::time::Duration::from_secs(3), move || {
        if state.libraries.scanning.get() {
            return glib::ControlFlow::Continue;
        }
        state.libraries.pending.set(false);
        rescan_in_background(&state, true);
        glib::ControlFlow::Break
    });
}

pub(super) fn sync_in_background(state: &App, libraries: Vec<Library>, done: impl FnOnce(&App, usize) + 'static) {
    let state = state.clone();
    glib::spawn_future_local(async move {
        let mut added = 0;
        for library in libraries {
            let known = state.catalog.known_files(&library).unwrap_or_default();
            let root = library.path.clone();
            let Ok(found) =
                gio::spawn_blocking(move || first_walk(numa::io::catalog::scan(&root, &known), &known)).await
            else {
                continue;
            };
            match state.catalog.apply_scan(&library, &found) {
                Ok(changes) => {
                    added += changes.added;
                    tell_sidecars(&state, &changes.sidecars);
                }
                Err(err) => log::warn!("rescan of {}: {err}", library.path.display()),
            }
        }
        done(&state, added);
    });
}

fn first_walk(mut found: numa::io::catalog::Scan, known: &numa::io::catalog::Known) -> numa::io::catalog::Scan {
    found.offer_sidecars_on_first_walk(known);
    found
}

pub(super) async fn sync_library_beside(state: &App, library: &Library, label: &str) -> Result<usize, String> {
    sync_library_counted(state, library, label, Default::default()).await
}

pub(super) async fn sync_library_counted(
    state: &App,
    library: &Library,
    label: &str,
    walk: Arc<numa::io::catalog::Walk>,
) -> Result<usize, String> {
    let known = state.catalog.known_files(library).unwrap_or_default();
    let root = library.path.clone();
    let _shown = activity::walking(&library.label(), walk.clone());
    let found = busy(state, label, move || first_walk(numa::io::catalog::scan_counted(&root, &known, &walk), &known))
        .await
        .map_err(|_| "the folder could not be read".to_string())?;
    let changes = state.catalog.apply_scan(library, &found)?;
    tell_sidecars(state, &changes.sidecars);
    Ok(changes.added)
}

pub(super) fn refused_offline(state: &App, ids: impl IntoIterator<Item = i64>, what: &str) -> bool {
    let Some(away) = ids.into_iter().map(numa::io::catalog::library_of).find(|id| state.catalog.is_offline(*id)) else {
        return false;
    };
    let name = state.libraries.all.borrow().iter().find(|library| library.id == away).map(Library::label);
    state.toast(&format!("{} is not connected — {what} waits until it is back", name.unwrap_or_default()));
    true
}

pub(super) fn follow_drive(state: &App) {
    let Some(library) = state.libraries.current.borrow().clone() else { return };
    let back = say_if_back(state, &library);
    let spans = state.libraries.filter.borrow().spans_libraries();
    if back || (!spans && state.grid.offline.is_revealed() != state.catalog.is_offline(library.id)) {
        reload_grid(state);
    }
}

fn say_if_back(state: &App, library: &Library) -> bool {
    let Some(marks) = state.catalog.reconnect(library.id) else { return false };
    let name = library.label();
    state.toast(&match marks {
        0 => format!("{name} is back"),
        1 => format!("{name} is back — 1 mark from while it was away is in"),
        n => format!("{name} is back — {n} marks from while it was away are in"),
    });
    true
}

pub(super) fn folder_is_missing(path: &Path) -> bool {
    thread_local! {
        static SAID: RefCell<std::collections::HashSet<PathBuf>> =
            RefCell::new(std::collections::HashSet::new());
    }
    if path.is_dir() {
        SAID.with(|said| said.borrow_mut().remove(path));
        return false;
    }
    if SAID.with(|said| said.borrow_mut().insert(path.to_path_buf())) {
        log::warn!("{} is not there — is the drive connected?", path.display());
    }
    true
}

pub(super) fn set_row_title(row: &impl IsA<adw::PreferencesRow>, text: &str) {
    let row = row.as_ref();
    row.set_use_markup(false);
    row.set_title(text);
}

pub(super) fn set_row_subtitle(row: &impl IsA<adw::ActionRow>, text: &str) {
    row.as_ref().set_subtitle(&glib::markup_escape_text(text));
}

pub(super) fn reload_libraries(state: &App) {
    let libraries = state.catalog.libraries().unwrap_or_default();

    let previous = state
        .libraries
        .current
        .borrow()
        .as_ref()
        .map(|library| library.id)
        .or_else(|| state.catalog.setting(LAST_LIBRARY)?.parse().ok());

    *state.libraries.all.borrow_mut() = libraries;

    match previous {
        Some(id) => select_library(state, id),
        None => select_library_index(state, 0),
    }
}

pub(super) fn remember_library(state: &App, library: Option<&Library>) {
    let Some(library) = library else { return };
    if let Err(err) = state.catalog.set_setting(LAST_LIBRARY, &library.id.to_string()) {
        log::warn!("could not remember the library: {err}");
    }
}

pub(super) fn select_library(state: &App, id: i64) {
    let index = state.libraries.all.borrow().iter().position(|library| library.id == id);
    select_library_index(state, index.unwrap_or(0) as u32);
}

pub(super) fn select_library_index(state: &App, index: u32) {
    let selected = state.libraries.all.borrow().get(index as usize).cloned();
    remember_library(state, selected.as_ref());

    if let Some(leaving) =
        state.libraries.current.borrow().as_ref().filter(|leaving| selected.as_ref().map(|s| s.id) != Some(leaving.id))
    {

        flush_decisions(state);
        state.catalog.keep_for_offline(leaving.id);
    }
    if let Some(library) = &selected {
        say_if_back(state, library);
    }

    if state.libraries.current.borrow().as_ref().map(|library| library.id)
        != selected.as_ref().map(|library| library.id)
    {
        state.libraries.folder.replace(None);
        state.libraries.narrow.replace(Default::default());
    }
    *state.libraries.current.borrow_mut() = selected;

    reload_grid(state);
    offer_clocks(state);
    sidecars::offer(state);

    rescan_in_background(state, false);

    home_sync::opened(state);
}

pub(super) fn copy_into_library(state: &App, library: Library, dropped: Vec<PathBuf>) {
    if folder_is_missing(&library.path) {
        state.toast(&format!("{} is not connected — copying in waits until it is back", library.label()));
        return;
    }

    let known = state.catalog.known_files(&library).unwrap_or_default();
    let state = state.clone();
    glib::spawn_future_local(async move {
        let folder = library.path.clone();
        let Ok((copied, found)) = busy(&state, "Copying into the folder…", move || {
            let copied = numa::io::catalog::copy_into(&dropped, &folder);
            (copied, numa::io::catalog::scan(&folder, &known))
        })
        .await
        else {
            state.toast("Copying failed — see the log for which file");
            return;
        };

        if let Err(err) = state.catalog.apply_scan(&library, &found) {
            state.toast(&format!("Copied, but the folder could not be rescanned: {err}"));
            return;
        }

        if state.libraries.current.borrow().as_ref().map(|open| open.id) == Some(library.id) {
            reload_grid(&state);
        }

        let mut said = match copied.photos {
            0 => "No photographs copied".to_string(),
            1 => "Copied 1 photograph".to_string(),
            n => format!("Copied {n} photographs"),
        };
        if !copied.existing.is_empty() {
            said.push_str(&format!(" · {} already there, left as they were", copied.existing.len()));
        }
        if !copied.failed.is_empty() {
            said.push_str(&format!(" · {} could not be copied", copied.failed.len()));
        }
        state.toast(&said);
    });
}

#[derive(Clone)]
pub(super) struct State {
    pub(super) current: Rc<RefCell<Option<Library>>>,
    pub(super) all: Rc<RefCell<Vec<Library>>>,
    pub(super) filter: Rc<RefCell<Filter>>,

    pub(super) shown: Rc<RefCell<Option<String>>>,
    pub(super) show_filter: Rc<RefCell<Option<Box<dyn Fn()>>>>,

    pub(super) places: Rc<RefCell<Vec<Place>>>,

    pub(super) side: sidebar::State,

    pub(super) folder: Rc<RefCell<Option<PathBuf>>>,
    pub(super) folders: Rc<RefCell<Vec<PathBuf>>>,

    pub(super) narrow: Rc<RefCell<filter_menu::Narrow>>,

    pub(super) scanning: Rc<Cell<bool>>,

    pub(super) scanned: Rc<Cell<Option<std::time::Instant>>>,

    pub(super) walked: Rc<RefCell<Option<(i64, Vec<(PathBuf, Option<std::time::SystemTime>)>)>>>,
    pub(super) watching: Rc<RefCell<(i64, Vec<(PathBuf, gio::FileMonitor)>)>>,
    pub(super) pending: Rc<Cell<bool>>,

    pub(super) albums_menu: gio::Menu,

    pub(super) scale: Rc<Cell<cull::Scale>>,

    pub(super) analyse_button: Rc<RefCell<Option<gtk::Button>>>,

    pub(super) shelves: gtk::Box,
    pub(super) albums: gtk::Box,
    pub(super) people: gtk::Box,

    pub(super) home: gtk::Box,
    pub(super) today: gtk::Box,

    pub(super) tidy: gtk::Box,

    pub(super) bar: library_bar::Bar,

    pub(super) head: library_page::Head,

    pub(super) head_slot: gtk::Box,

    pub(super) album: album_page::State,

    pub(super) words: words::State,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            current: Rc::new(RefCell::new(None)),
            all: Rc::new(RefCell::new(Vec::new())),
            filter: Rc::new(RefCell::new(Filter::default())),
            shown: Rc::default(),
            show_filter: Rc::default(),
            places: Rc::new(RefCell::new(Vec::new())),
            shelves: gtk::Box::new(gtk::Orientation::Vertical, 0),
            albums: gtk::Box::new(gtk::Orientation::Vertical, 0),
            people: gtk::Box::new(gtk::Orientation::Vertical, 0),
            home: gtk::Box::new(gtk::Orientation::Vertical, 0),
            today: gtk::Box::new(gtk::Orientation::Vertical, 0),
            tidy: gtk::Box::new(gtk::Orientation::Vertical, 0),
            head: library_page::Head::new(),
            head_slot: gtk::Box::new(gtk::Orientation::Horizontal, 0),
            bar: library_bar::Bar::new(),
            album: album_page::State::new(),
            words: words::State::new(),
            side: sidebar::State::new(),
            folder: Rc::default(),
            narrow: Rc::default(),
            folders: Rc::default(),
            scanning: Rc::new(Cell::new(false)),
            scanned: Rc::default(),
            walked: Rc::default(),
            watching: Rc::default(),
            pending: Rc::default(),
            albums_menu: gio::Menu::new(),
            scale: Rc::new(Cell::new(cull::Scale::default())),
            analyse_button: Rc::default(),
        }
    }
}
