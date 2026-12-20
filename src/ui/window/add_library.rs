use super::*;

pub(super) fn add_library_dialog(state: &App, window: &adw::ApplicationWindow) {
    add_library_then(state, window, None);
}

pub(super) struct Told {

    pub(super) chosen: Box<dyn Fn(&Path, Arc<numa::io::catalog::Walk>)>,

    pub(super) done: Box<dyn Fn(Option<Vec<(i64, usize)>>)>,

    pub(super) page: Rc<dyn Fn(Option<&gtk::Widget>)>,
}

pub(super) fn add_library_then(state: &App, window: &adw::ApplicationWindow, told: Option<Rc<Told>>) {
    let dialog = gtk::FileDialog::new();
    dialog.set_title("Add Folder to Numa");

    let beside = state
        .libraries
        .current
        .borrow()
        .as_ref()
        .and_then(|library| library.path.parent().map(Path::to_path_buf))
        .filter(|path| path.is_dir());
    if let Some(path) = beside {
        dialog.set_initial_folder(Some(&gio::File::for_path(path)));
    }

    let state = state.clone();
    let window = window.clone();
    glib::spawn_future_local(async move {
        let Ok(file) = dialog.select_folder_future(Some(&window)).await else { return };
        let Some(path) = file.path() else { return };

        let read = Arc::<numa::io::catalog::Walk>::default();
        if let Some(told) = &told {
            (told.chosen)(&path, read.clone());
        }

        let chosen = path.clone();
        let asking = state.clone();
        folder_rules::ask(&asking, &path, read.clone(), told.clone(), move |folders| {
            let (state, window, chosen, read, told) =
                (state.clone(), window.clone(), chosen.clone(), read.clone(), told.clone());
            glib::spawn_future_local(async move {
                match folders {
                    Some((rule, folders, left_out)) => {
                        folder_offers::keep(&state, &chosen, rule, &folders, &left_out);
                        let added = add_libraries(&state, &window, &chosen, folders, read, told).await;

                        from_apps::offer(&state, added);
                    }
                    None => {
                        if let Some(told) = &told {
                            (told.done)(None);
                        }
                    }
                }
            });
        });
    });
}

pub(super) async fn add_libraries(
    state: &App,
    window: &adw::ApplicationWindow,
    chosen: &Path,
    folders: Vec<PathBuf>,
    read: Arc<numa::io::catalog::Walk>,
    told: Option<Rc<Told>>,
) -> Vec<i64> {

    let walk = if read.read.load(std::sync::atomic::Ordering::Relaxed) == 0 { read } else { Default::default() };
    let mut added: Vec<(Library, usize)> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for folder in &folders {
        let done = match state.catalog.add_library(folder) {
            Ok(library) => sync_library_counted(state, &library, "Reading the folder…", walk.clone())
                .await
                .map(|count| (library, count)),
            Err(err) => Err(err),
        };
        match done {
            Ok(done) => added.push(done),
            Err(err) => failed.push(if folders.len() > 1 { format!("{}: {err}", folder.display()) } else { err }),
        }
    }

    if !added.is_empty() {

        state.libraries.filter.borrow_mut().in_one_library();
        reload_libraries(state);
        select_library(state, added[0].0.id);

        if state.stack.visible_child_name().as_deref() == Some("today") {
            super::today::show(state);
        }
        let photos: usize = added.iter().map(|(_, count)| count).sum();
        state.toast(&match (added.len(), photos) {
            (1, 0) => format!("No photos found in {}", added[0].0.path.display()),
            (1, n) => format!("Added {n} photo(s) from {}", added[0].0.path.display()),
            (libraries, _) => format!("Added {libraries} folders from {}", chosen.display()),
        });
    } else if failed.is_empty() {
        state.toast(&format!("No photos found in {}", chosen.display()));
    }
    if let Some(told) = &told {
        (told.done)((!added.is_empty()).then(|| added.iter().map(|(library, count)| (library.id, *count)).collect()));
    } else if let [(library, count)] = added.as_slice() {
        if *count > 0 {
            describe_new_library(state, window, library.id, *count);
        }
    }

    if !failed.is_empty() {
        let alert = adw::AlertDialog::new(Some("Could Not Add This Folder"), Some(&failed.join("\n")));
        alert.add_response("ok", "OK");
        alert.present(Some(window));
    }
    added.iter().map(|(library, _)| library.id).collect()
}

pub(super) fn remember_recent(path: &Path) {
    let uri = gio::File::for_path(path).uri();
    gtk::RecentManager::default().add_item(&uri);
}

pub(super) fn open_path(state: &App, window: &adw::ApplicationWindow, path: PathBuf) {
    let path = path.canonicalize().unwrap_or(path);
    if !raw::is_supported(&path) {
        state.toast("Numa cannot open that kind of file");
        return;
    }
    let libraries = state.catalog.libraries().unwrap_or_default();

    let holder = libraries
        .iter()
        .filter_map(|library| {
            let root = library.path.canonicalize().unwrap_or_else(|_| library.path.clone());
            Some((library.clone(), library.path.join(path.strip_prefix(&root).ok()?)))
        })
        .max_by_key(|(library, _)| library.path.components().count());

    let show = |state: &App, library: Library, path: PathBuf| {
        let state = state.clone();
        glib::spawn_future_local(async move {

            if let Err(err) = sync_library_beside(&state, &library, "Reading the folder…").await {
                state.toast(&format!("Could not read the folder: {err}"));
                return;
            }
            show_opened(&state, library, &path, false);
        });
    };

    if let Some((library, path)) = holder {
        show(state, library, path);
        return;
    }

    let Some(folder) = path.parent().map(Path::to_path_buf) else { return };
    let alert = adw::AlertDialog::new(
        Some("Add this folder to Numa?"),
        Some(&format!(
            "Edits are kept in a folder Numa knows, so a photograph is opened as part of one. \
             “{}” is not one yet.",
            folder.display()
        )),
    );
    alert.add_response("cancel", "Cancel");
    alert.add_response("add", "Add and Open");
    let state = state.clone();
    alert.connect_response(None, move |_, response| {
        if response != "add" {
            return;
        }
        match state.catalog.add_library(&folder) {
            Ok(library) => show(&state, library, path.clone()),
            Err(err) => state.toast(&format!("Could not add the folder: {err}")),
        }
    });
    alert.present(Some(window));
}

pub(super) fn show_opened(state: &App, library: Library, path: &Path, editor: bool) {
    state.libraries.filter.borrow_mut().in_one_library();
    reload_libraries(state);
    select_library(state, library.id);
    let find = || state.grid.cards.borrow().iter().find(|(_, photo)| photo.path == path).map(|(id, _)| *id);

    let id = find().or_else(|| {
        let (sort, reversed) = {
            let filter = state.libraries.filter.borrow();
            (filter.sort, filter.reversed)
        };
        state.libraries.filter.replace(Filter { sort, reversed, ..Filter::default() });
        reload_grid(state);
        find()
    });
    match id {
        Some(id) => {
            remember_recent(path);

            if editor || !show_in_loupe(state, id) {
                open_photo(state, id);
            }
        }
        None => state.toast("The photograph is not in the folder"),
    }
}
