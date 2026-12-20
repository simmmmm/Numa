use super::*;
use numa::io::catalog::rules::{self, FolderRule, Kept};

const KEPT: &str = "folder-rules";

thread_local! {
    static LOOKING: Cell<bool> = const { Cell::new(false) };

    static FOUND: RefCell<Vec<(PathBuf, Vec<PathBuf>)>> = const { RefCell::new(Vec::new()) };

    static MONITORS: RefCell<Vec<gio::FileMonitor>> = const { RefCell::new(Vec::new()) };

    static TURN: Cell<u64> = const { Cell::new(0) };
}

fn kept(state: &App) -> Vec<Kept> {
    state.catalog.recall(KEPT).unwrap_or_default()
}

pub(super) fn roots(state: &App) -> Vec<PathBuf> {
    kept(state).into_iter().map(|kept| kept.root).collect()
}

pub(super) fn keep(state: &App, root: &Path, rule: FolderRule, folders: &[PathBuf], left_out: &[PathBuf]) {
    let mut all = kept(state);
    all.retain(|kept| kept.root != root);
    if rule != FolderRule::One {
        all.push(Kept { root: root.to_path_buf(), rule, added: folders.to_vec(), excluded: left_out.to_vec() });
    }
    state.catalog.remember(KEPT, &all);

    look(state);
}

pub(super) fn install(state: &App) {
    let banner = &state.grid.folders_banner;
    banner.set_use_markup(false);
    banner.set_button_label(Some("Add…"));
    banner.connect_button_clicked(glib::clone!(
        #[strong]
        state,
        move |_| offer(&state)
    ));
}

pub(super) fn look(state: &App) {
    let all = kept(state);
    if all.is_empty() || LOOKING.replace(true) {
        return;
    }
    let libraries: Vec<PathBuf> =
        state.catalog.libraries().unwrap_or_default().into_iter().map(|library| library.path).collect();
    let state = state.clone();
    glib::spawn_future_local(async move {
        let mut found = Vec::new();
        for kept in all.iter().filter(|kept| kept.root.is_dir()) {
            let root = kept.root.clone();
            let folders =
                gio::spawn_blocking(move || numa::io::catalog::photo_folders(&root)).await.unwrap_or_default();
            let new: Vec<PathBuf> =
                kept.new_folders(&folders, &libraries).into_iter().map(|(folder, _)| folder).collect();
            if !new.is_empty() {
                found.push((kept.root.clone(), new));
            }
        }
        FOUND.set(found);
        show(&state);
        watch(&state, &all);
        LOOKING.set(false);
    });
}

fn show(state: &App) {
    let banner = &state.grid.folders_banner;
    let line = FOUND.with_borrow(|found| banner_line(found));
    banner.set_revealed(line.is_some());
    if let Some(line) = line {

        banner.set_use_markup(false);
        banner.set_title(&line);
    }
}

fn banner_line(found: &[(PathBuf, Vec<PathBuf>)]) -> Option<String> {
    let total: usize = found.iter().map(|(_, new)| new.len()).sum();
    let (root, _) = found.first()?;
    let folders = if total == 1 { "1 new folder".to_string() } else { format!("{total} new folders") };
    let place = name_of(root);
    Some(match found.len() {
        1 => format!("{folders} in {place}"),
        2 => format!("{folders} in {place} and 1 other place"),
        n => format!("{folders} in {place} and {} other places", n - 1),
    })
}

fn name_of(folder: &Path) -> String {
    folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn offer(state: &App) {
    let found = FOUND.with_borrow(|found| found.clone());
    let all: Vec<PathBuf> = found.iter().flat_map(|(_, new)| new.clone()).collect();
    if all.is_empty() {
        return;
    }
    let names: Vec<String> = all.iter().map(|folder| name_of(folder)).collect();
    let listed = match names.len() {
        0..=8 => names.join(", "),
        n => format!("{} and {} more", names[..8].join(", "), n - 8),
    };
    let heading =
        if all.len() == 1 { "Add 1 New Folder?".to_string() } else { format!("Add {} New Folders?", all.len()) };
    let ask = adw::AlertDialog::new(
        Some(&heading),
        Some(&format!(
            "{listed}\n\n{} the rule you chose for {}.",
            if all.len() == 1 { "It fits" } else { "They fit" },
            name_of(&found[0].0)
        )),
    );
    ask.add_response("cancel", "Cancel");
    ask.add_response("no", "Not These");
    ask.add_response("add", if all.len() == 1 { "Add Folder" } else { "Add Folders" });
    ask.set_default_response(Some("add"));
    ask.set_close_response("cancel");
    let stack = state.stack.clone();
    let state = state.clone();
    ask.connect_response(None, move |_, response| {
        if response == "cancel" {
            return;
        }
        let mut kept = kept(&state);
        for (root, new) in &found {
            let Some(rule) = kept.iter_mut().find(|kept| &kept.root == root) else { continue };
            match response {
                "add" => rule.added.extend(new.iter().cloned()),
                _ => rule.excluded.extend(new.iter().cloned()),
            }
        }
        state.catalog.remember(KEPT, &kept);
        FOUND.set(Vec::new());
        show(&state);
        if response != "add" {
            return;
        }
        let Some(window) = state.stack.root().and_downcast::<adw::ApplicationWindow>() else { return };
        let (state, found) = (state.clone(), found.clone());
        glib::spawn_future_local(async move {
            for (root, new) in found {
                add_library::add_libraries(&state, &window, &root, new, Default::default(), None).await;
            }
        });
    });
    ask.present(Some(&stack));
}

fn watch(state: &App, all: &[Kept]) {
    let mut monitors = Vec::new();
    for kept in all.iter().filter(|kept| kept.root.is_dir() && !libraries::far(&kept.root)) {
        for folder in std::iter::once(kept.root.clone()).chain(rules::top_folders(&kept.root)) {
            let Ok(monitor) = gio::File::for_path(&folder)
                .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            else {
                continue;
            };
            monitor.connect_changed(glib::clone!(
                #[strong]
                state,
                move |_, _, _, event| {
                    if !matches!(
                        event,
                        gio::FileMonitorEvent::Created
                            | gio::FileMonitorEvent::MovedIn
                            | gio::FileMonitorEvent::Renamed
                    ) {
                        return;
                    }
                    let turn = TURN.get() + 1;
                    TURN.set(turn);

                    glib::timeout_add_local_once(
                        std::time::Duration::from_secs(3),
                        glib::clone!(
                            #[strong]
                            state,
                            move || {
                                if TURN.get() == turn {
                                    look(&state);
                                }
                            }
                        ),
                    );
                }
            ));
            monitors.push(monitor);
        }
    }
    MONITORS.set(monitors);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_banner_names_how_many_and_where() {
        let trips = PathBuf::from("/p/Trips");
        assert_eq!(banner_line(&[]), None);
        assert_eq!(banner_line(&[(trips.clone(), vec![trips.join("Oslo")])]).as_deref(), Some("1 new folder in Trips"));
        let two = vec![trips.join("Oslo"), trips.join("Rome")];
        assert_eq!(banner_line(&[(trips.clone(), two.clone())]).as_deref(), Some("2 new folders in Trips"));
        let scans = PathBuf::from("/p/Scans");
        assert_eq!(
            banner_line(&[(trips, two), (scans.clone(), vec![scans.join("1998")])]).as_deref(),
            Some("3 new folders in Trips and 1 other place")
        );
    }
}
