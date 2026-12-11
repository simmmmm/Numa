use super::*;
use numa::io::catalogues::{self, Kind, Read};

fn called(kind: Kind) -> &'static str {
    match kind {
        Kind::Lightroom => "Lightroom catalogue",
        Kind::Darktable => "darktable library",
    }
}
const USE_ITS_FOLDERS: &str = "Use Its Folders";
const MENU_ENTRY: &str = "Read Lightroom or darktable…";
const NOT_HERE: &str = "Its folders are not on this computer";

async fn found() -> Vec<Rc<Read>> {
    let (home, config) = (glib::home_dir(), glib::user_config_dir());
    let read = gio::spawn_blocking(move || {
        catalogues::find(&home, &config)
            .into_iter()
            .filter_map(|(kind, path)| {
                let read = match kind {
                    Kind::Lightroom => catalogues::lightroom(&path),
                    Kind::Darktable => catalogues::darktable(&path),
                };
                read.map_err(|error| log::warn!("IO-046: {error}")).ok()
            })
            .filter(|read| read.photo_count() > 0)
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    read.into_iter().map(Rc::new).collect()
}

fn row_line(read: &Read) -> String {
    let names: Vec<String> = read.roots.iter().map(|root| root.file_name().map_or_else(|| root.display().to_string(), |name| name.to_string_lossy().into_owned())).collect();
    let names = match names.len() {
        0..=3 => names.join(", "),
        n => format!("{} and {} more", names[..3].join(", "), n - 3),
    };
    let photos = match read.photo_count() {
        1 => "1 photo".to_string(),
        n => format!("{} photos", places::grouped(n as i64)),
    };
    format!("{names} · {photos}")
}

pub(super) fn rows(state: &App, window: &adw::ApplicationWindow, told: Rc<add_library::Told>) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_visible(false);
    list.set_margin_start(24);
    list.set_margin_end(24);
    let (state, window) = (state.clone(), window.clone());
    glib::spawn_future_local(glib::clone!(
        #[weak] list,
        async move {
            for read in found().await {
                let row = adw::ActionRow::new();
                row.set_title(called(read.kind));

                let read = Rc::new(read.on_this_computer());
                row.set_subtitle(&match read.photo_count() {
                    0 => NOT_HERE.to_string(),
                    _ => row_line(&read),
                });
                let button = gtk::Button::with_label(USE_ITS_FOLDERS);
                button.set_valign(gtk::Align::Center);
                button.set_sensitive(read.photo_count() > 0);
                button.connect_clicked(glib::clone!(
                    #[strong] state,
                    #[strong] window,
                    #[strong] told,
                    move |_| use_folders(&state, &window, read.clone(), Some(told.clone()))
                ));
                row.add_suffix(&button);
                list.append(&row);
                list.set_visible(true);
            }
        }
    ));
    list
}

fn use_folders(state: &App, window: &adw::ApplicationWindow, read: Rc<Read>, told: Option<Rc<add_library::Told>>) {
    let Some(first) = read.roots.first().cloned() else { return };
    let walk = Arc::<numa::io::catalog::Walk>::default();
    if let Some(told) = &told {
        (told.chosen)(&first, walk.clone());
    }
    let (state, window) = (state.clone(), window.clone());
    let asking = state.clone();
    folder_rules::ask_known(&asking, read.roots.clone(), read.folders.clone(), told.clone(), move |answer| {
        let (state, window, read, walk, told, first) = (state.clone(), window.clone(), read.clone(), walk.clone(), told.clone(), first.clone());
        glib::spawn_future_local(async move {
            let Some((rule, folders, left_out)) = answer else {
                if let Some(told) = &told {
                    (told.done)(None);
                }
                return;
            };

            if read.kind == Kind::Lightroom {
                for root in &read.roots {
                    let under: Vec<PathBuf> = folders.iter().filter(|folder| folder.starts_with(root)).cloned().collect();
                    let out: Vec<PathBuf> = left_out.iter().filter(|folder| folder.starts_with(root)).cloned().collect();
                    folder_offers::keep(&state, root, rule, &under, &out);
                }
            }
            let added = add_library::add_libraries(&state, &window, &first, folders, walk, told).await;
            take(&state, &added, &[read]);
        });
    });
}

fn take(state: &App, libraries: &[i64], reads: &[Rc<Read>]) {
    let (mut photos, mut albums, mut gave) = (0, 0, Vec::new());
    for read in reads {
        match state.catalog.take_catalogue(libraries, read) {
            Ok(took) if took.marks.photos + took.flags + took.albums > 0 => {
                photos += took.marks.photos.max(took.flags);
                albums += took.albums;
                gave.push(read.clone());
            }
            Ok(_) => {}
            Err(error) => state.toast(&format!("The {} could not be read: {error}", called(read.kind))),
        }
    }
    if gave.is_empty() {
        state.toast(&format!("No new marks in the {}", names(reads)));
        return;
    }
    reload_grid(state);
    state.toast(&took_line(&names(&gave), photos, albums));
}

fn took_line(from: &str, photos: usize, albums: usize) -> String {
    let photos = match photos {
        0 => None,
        1 => Some("1 photo took its marks".to_string()),
        n => Some(format!("{n} photos took their marks")),
    };
    let albums = match albums {
        0 => None,
        1 => Some("1 album".to_string()),
        n => Some(format!("{n} albums")),
    };
    let what = [photos, albums].into_iter().flatten().collect::<Vec<_>>().join(" and ");
    format!("{what} from the {from}")
}

fn holding(reads: &[Rc<Read>], paths: &[PathBuf]) -> (Vec<Rc<Read>>, usize) {
    let inside = |photo: &&catalogues::Marked| paths.iter().any(|path| photo.path.starts_with(path));
    let held: Vec<Rc<Read>> = reads.iter().filter(|read| read.photos.iter().any(|photo| inside(&photo))).cloned().collect();
    let mut photos: Vec<&Path> = held.iter().flat_map(|read| read.photos.iter().filter(inside).map(|photo| photo.path.as_path())).collect();
    photos.sort_unstable();
    photos.dedup();
    let count = photos.len();
    (held, count)
}

fn names(reads: &[Rc<Read>]) -> String {
    let mut names: Vec<&str> = reads.iter().map(|read| called(read.kind)).collect();
    names.dedup();
    names.join(" and ")
}

pub(super) fn offer(state: &App, libraries: Vec<i64>, quiet: bool) {
    let paths: Vec<PathBuf> =
        state.libraries.all.borrow().iter().filter(|library| libraries.contains(&library.id)).map(|library| library.path.clone()).collect();
    if paths.is_empty() {
        return;
    }
    let state = state.clone();
    glib::spawn_future_local(async move {
        let (held, count) = holding(&found().await, &paths);
        if held.is_empty() {
            if !quiet {
                state.toast("No Lightroom catalogue or darktable library holds these photos");
            }
            return;
        }
        let names = names(&held);
        let alert = adw::AlertDialog::new(Some(&format!("Read the {names}?")), Some(&offer_line(count, &names, held.iter().any(|read| read.kind == Kind::Lightroom))));
        alert.add_response("cancel", "Not Now");
        alert.add_response("read", "Read");
        alert.set_default_response(Some("read"));
        alert.set_close_response("cancel");
        let reader = state.clone();
        alert.connect_response(Some("read"), move |_, _| take(&reader, &libraries, &held));
        after_dialogs(&state, move |stack| alert.present(Some(stack)));
    });
}

fn offer_line(count: usize, names: &str, collections: bool) -> String {
    let are = if count == 1 { "is" } else { "are" };
    let marks = if collections { "stars, flags, colour labels, keywords and collections" } else { "stars, flags, colour labels and keywords" };
    format!(
        "{} of these photos {are} in your {names}. Numa takes their {marks}. Nothing set in Numa is replaced, and Numa changes nothing there.",
        places::grouped(count as i64)
    )
}

fn after_dialogs(state: &App, then: impl FnOnce(&gtk::Stack) + 'static) {
    let window = state.stack.root().and_downcast::<adw::ApplicationWindow>();
    match window.as_ref().and_then(|window| window.visible_dialog()) {
        Some(open) => {
            let (state, then) = (state.clone(), RefCell::new(Some(then)));
            open.connect_closed(move |_| {
                if let Some(then) = then.take() {
                    after_dialogs(&state, then);
                }
            });
        }
        None => then(&state.stack),
    }
}

pub(super) fn install(state: &App, window: &adw::ApplicationWindow) {
    let action = gio::SimpleAction::new("read-catalogue", None);
    action.connect_activate(glib::clone!(
        #[strong] state,
        move |_, _| match sidecars::library_here(&state) {
            Some(library) => offer(&state, vec![library.id], false),
            None => state.toast("Open a library on this computer first"),
        }
    ));
    window.add_action(&action);
}

pub(super) fn menu_entry() -> &'static str {
    MENU_ENTRY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_say_what_and_how_many() {
        let read = Read {
            kind: Kind::Darktable,
            roots: vec!["/m/Trips".into(), "/c/100_CARD".into()],
            folders: Vec::new(),
            photos: Vec::new(),
            albums: Vec::new(),
        };
        assert_eq!(row_line(&read), "Trips, 100_CARD · 0 photos");
        assert_eq!(took_line("Lightroom catalogue", 12, 2), "12 photos took their marks and 2 albums from the Lightroom catalogue");
        assert_eq!(took_line("darktable library", 1, 0), "1 photo took its marks from the darktable library");
        assert!(offer_line(1, "darktable library", false).starts_with("1 of these photos is in your darktable library. Numa takes their stars, flags, colour labels and keywords."));
    }
}
