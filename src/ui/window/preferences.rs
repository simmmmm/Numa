use super::*;

pub(super) fn preferences_dialog(state: &App, window: &adw::ApplicationWindow) {
    preferences_dialog_at(state, window, None);
}

pub(super) fn preferences_dialog_at(state: &App, window: &adw::ApplicationWindow, tab: Option<&str>) -> adw::Dialog {
    let toasts = adw::ToastOverlay::new();
    let folder_row = |title: &str, dir: PathBuf| folder_row(window, title, dir);
    let models = page_of("Models", "application-x-addon-symbolic", &downloads::models_group(&toasts, &folder_row));
    models.add(&people_group(state));

    models.add(&downloads::gpu_group(state, &toasts));
    let pages = [
        general_page(state, &toasts),
        home_page(state, &toasts),
        models,
        profiles_page(state, &toasts, &folder_row),
        storage_page(state, &folder_row),
        shortcuts_page(window),
        experiments_page(state, &toasts),
    ];
    let content = gtk::Stack::new();
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    let mut names = Vec::new();
    for page in &pages {
        let title = page.title().to_string();
        let name = page
            .name()
            .filter(|name| !name.is_empty() && name.as_str() != "AdwPreferencesPage")
            .map_or(title.to_lowercase(), |name| name.to_string());
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.append(&gtk::Image::from_icon_name(&page.icon_name().unwrap_or_default()));
        line.append(&gtk::Label::new(Some(&title)));
        list.append(&line);
        content.add_named(page, Some(&name));
        names.push((name, title));
    }
    let found = adw::PreferencesPage::new();
    content.add_named(&found, Some("found"));

    let split = adw::NavigationSplitView::new();
    let side = adw::ToolbarView::new();
    let side_bar = adw::HeaderBar::new();
    side_bar.set_show_end_title_buttons(false);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search preferences"));
    search.set_hexpand(true);
    side_bar.set_title_widget(Some(&search));
    side.add_top_bar(&side_bar);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroll.set_child(Some(&list));
    side.set_content(Some(&scroll));
    split.set_sidebar(Some(&adw::NavigationPage::new(&side, "Preferences")));
    let main = adw::ToolbarView::new();
    let title = adw::WindowTitle::new("", "");
    let main_bar = adw::HeaderBar::new();
    main_bar.set_title_widget(Some(&title));
    main.add_top_bar(&main_bar);
    main.set_content(Some(&content));
    let main_page = adw::NavigationPage::new(&main, "Preferences");
    split.set_content(Some(&main_page));
    toasts.set_child(Some(&split));

    let dialog = adw::Dialog::new();
    dialog.set_title("Preferences");
    dialog.set_content_width(900);
    dialog.set_content_height(680);
    dialog.set_child(Some(&toasts));
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 600sp").expect("a breakpoint"));
    narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
    dialog.add_breakpoint(narrow);

    let names = Rc::new(names);
    let show: Rc<dyn Fn(usize)> = Rc::new(glib::clone!(
        #[weak]
        content,
        #[weak]
        title,
        #[weak]
        main_page,
        #[weak]
        split,
        #[strong]
        names,
        move |at: usize| {
            let (name, said) = &names[at];
            content.set_visible_child_name(name);
            title.set_title(said);
            main_page.set_title(said);
            split.set_show_content(true);
        }
    ));
    list.connect_row_activated(glib::clone!(
        #[weak]
        search,
        #[strong]
        show,
        move |_, row| {
            search.set_text("");
            show(row.index() as usize);
        }
    ));
    let at = tab.and_then(|tab| names.iter().position(|(name, _)| name == tab)).unwrap_or(0);
    list.select_row(list.row_at_index(at as i32).as_ref());
    show(at);
    split.set_show_content(tab.is_some());

    follow_search(&search, &content, &list, &title, &split, show.clone(), names.clone());

    search.connect_stop_search(glib::clone!(
        #[weak]
        dialog,
        move |search| match search.text().is_empty() {
            true => {
                dialog.close();
            }
            false => search.set_text(""),
        }
    ));
    dialog.present(Some(window));
    dialog
}

fn follow_search(
    search: &gtk::SearchEntry,
    content: &gtk::Stack,
    list: &gtk::ListBox,
    title: &adw::WindowTitle,
    split: &adw::NavigationSplitView,
    show: Rc<dyn Fn(usize)>,
    names: Rc<Vec<(String, String)>>,
) {
    search.connect_search_changed(glib::clone!(
        #[weak]
        content,
        #[weak]
        list,
        #[weak]
        title,
        #[weak]
        split,
        #[strong]
        show,
        #[strong]
        names,
        move |search| {
            let words = search.text().trim().to_lowercase();
            if words.is_empty() {
                show(list.selected_row().map_or(0, |row| row.index()) as usize);
                return;
            }
            let fresh = adw::PreferencesPage::new();
            let group = adw::PreferencesGroup::new();
            fresh.add(&group);
            let mut hits = 0;
            for (at, (name, said)) in names.iter().enumerate() {
                let Some(page) = content.child_by_name(name) else { continue };
                for row in rows_in(&page) {
                    let text = row.title().to_lowercase();
                    if text.is_empty() || !(text.contains(&words) || said.to_lowercase().contains(&words)) {
                        continue;
                    }
                    let hit = adw::ActionRow::new();
                    hit.set_title(&row.title());
                    hit.set_use_markup(row.uses_markup());
                    hit.set_subtitle(said);
                    if let Some(keys) = shortcut_in(row.upcast_ref()) {
                        let label = gtk::ShortcutLabel::new(&keys.accelerator().unwrap_or_default());
                        label.set_valign(gtk::Align::Center);
                        hit.add_suffix(&label);
                    } else {
                        hit.set_activatable(true);
                        hit.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                        hit.connect_activated(glib::clone!(
                            #[weak]
                            list,
                            #[weak]
                            search,
                            #[weak]
                            row,
                            #[strong]
                            show,
                            move |_| {
                                search.set_text("");
                                list.select_row(list.row_at_index(at as i32).as_ref());
                                show(at);
                                row.grab_focus();
                            }
                        ));
                    }
                    group.add(&hit);
                    hits += 1;
                }
            }
            if let Some(old) = content.child_by_name("found") {
                content.remove(&old);
            }
            content.add_named(&fresh, Some("found"));
            title.set_title("Search Results");
            if hits == 0 {

                group.set_description(Some("Nothing in Preferences matches."));
            }
            content.set_visible_child_name("found");
            split.set_show_content(true);
        }
    ));
}

fn rows_in(widget: &gtk::Widget) -> Vec<adw::PreferencesRow> {
    let mut rows = Vec::new();
    if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>() {
        rows.push(row.clone());
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        rows.extend(rows_in(&widget));
        child = widget.next_sibling();
    }
    rows
}

fn shortcut_in(widget: &gtk::Widget) -> Option<gtk::ShortcutLabel> {
    if let Some(label) = widget.downcast_ref::<gtk::ShortcutLabel>() {
        return Some(label.clone());
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        if let Some(found) = shortcut_in(&widget) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

fn folder_row(window: &adw::ApplicationWindow, title: &str, dir: PathBuf) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    row.set_title(title);
    set_row_subtitle(&row, &dir.display().to_string());
    row.set_subtitle_selectable(true);
    let open = gtk::Button::from_icon_name("folder-open-symbolic");
    open.set_tooltip_text(Some("Open in the file manager"));
    open.set_valign(gtk::Align::Center);
    open.add_css_class("flat");
    open.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            if let Err(err) = std::fs::create_dir_all(&dir) {
                log::warn!("could not create {}: {err}", dir.display());
            }
            gtk::FileLauncher::new(Some(&gio::File::for_path(&dir))).launch(
                Some(&window),
                None::<&gio::Cancellable>,
                |result| {
                    if let Err(err) = result {
                        log::warn!("could not open the folder: {err}");
                    }
                },
            );
        }
    ));
    row.add_suffix(&open);
    row
}

fn general_page(state: &App, dialog: &adw::ToastOverlay) -> adw::PreferencesPage {
    use numa::io::pages::{self, Client};
    shared_page(state, dialog, ("General", "general", "emblem-system-symbolic"), pages::general(Client::Linux))
}

fn experiments_page(state: &App, dialog: &adw::ToastOverlay) -> adw::PreferencesPage {
    use numa::io::pages::{self, Client};
    shared_page(
        state,
        dialog,
        ("Experiments", "experiments", "applications-science-symbolic"),
        pages::experiment_settings(Client::Linux),
    )
}

fn shared_page(
    state: &App,
    dialog: &adw::ToastOverlay,
    (title, name, icon): (&str, &str, &str),
    groups: Vec<(&'static numa::io::pages::Group, Vec<&'static numa::io::pages::Row>)>,
) -> adw::PreferencesPage {
    use numa::io::pages;
    let page = adw::PreferencesPage::new();
    page.set_title(title);
    page.set_name(Some(name));
    page.set_icon_name(Some(icon));

    for (group, rows) in groups {
        let built: Vec<gtk::Widget> = rows.iter().filter_map(|row| general_row(state, dialog, row)).collect();
        if built.is_empty() {
            continue;
        }
        let widget = adw::PreferencesGroup::new();
        widget.set_title(group.title);
        widget.set_description(group.note);
        if rows.iter().any(|row| row.setting == pages::Setting::TakenWith) {
            widget.set_widget_name(today::WHOSE);
        }
        built.iter().for_each(|row| widget.add(row));
        page.add(&widget);
    }
    page
}

fn general_row(state: &App, dialog: &adw::ToastOverlay, row: &numa::io::pages::Row) -> Option<gtk::Widget> {
    use numa::io::pages::Setting;
    let (title, text) = (row.title, row.text.unwrap_or_default());
    Some(match row.setting {

        Setting::Display => {
            let display = adw::ActionRow::new();
            display.set_title(title);
            display.set_subtitle(&crate::ui::display::described());
            display.set_subtitle_selectable(true);
            display.upcast()
        }
        Setting::CameraProfile => automatic_profile_row(state, title, text).upcast(),
        Setting::StartOnPhotos => {
            let start = adw::SwitchRow::new();
            start.set_title(title);
            start.set_subtitle(text);
            start.set_active(sidebar::starts_on_photos(state));
            start.connect_active_notify(glib::clone!(
                #[strong]
                state,
                move |row| state.catalog.remember(sidebar::START_ON_PHOTOS, &row.is_active())
            ));
            start.upcast()
        }
        Setting::OpenWithNuma => opening_row(dialog, title, text),
        Setting::TakenWith => today::taken_with_row(state, title).upcast(),
        Setting::IAm => today::i_am_row(state, title, text).upcast(),
        Setting::CheckCopiesAgain => import_done::recheck_row(state, title, text).upcast(),

        Setting::ApplicationsMenu => {
            let path = appimage()?;
            let row = adw::SwitchRow::new();
            row.set_title(title);
            set_row_subtitle(&row, &path.display().to_string());
            row.set_active(menu_entry_target().is_some());
            row.connect_active_notify(glib::clone!(
                #[weak]
                dialog,
                move |row| {
                    if row.is_active() {
                        if let Err(err) = write_menu_entry(&path) {
                            dialog.add_toast(adw::Toast::new(&format!("Could not add the menu entry: {err}")));
                            row.set_active(false);
                        }
                    } else {
                        remove_menu_entry();
                    }
                }
            ));
            row.upcast()
        }

        Setting::CheckForUpdates => {
            if !checks_itself() {
                return None;
            }
            let check = adw::SwitchRow::new();
            check.set_title(title);
            check.set_subtitle(text);
            check.set_active(state.catalog.setting(UPDATE_CHECK).as_deref() == Some("yes"));
            check.connect_active_notify(glib::clone!(
                #[strong]
                state,
                move |row| {
                    let _ = state.catalog.set_setting(UPDATE_CHECK, if row.is_active() { "yes" } else { "no" });
                }
            ));
            check.upcast()
        }
        Setting::Tethering => {
            if !numa::tether::installed() {
                return None;
            }
            let row = adw::SwitchRow::new();
            row.set_title(title);
            row.set_subtitle(text);
            row.set_active(numa::tether::available());
            row.connect_active_notify(glib::clone!(
                #[strong]
                state,
                move |row| super::tethering::turn_on(&state, row.is_active())
            ));
            row.upcast()
        }
        Setting::HdrExport => {
            let row = adw::SwitchRow::new();
            row.set_title(title);
            row.set_subtitle(text);
            row.set_active(super::export_ui::hdr_on());
            row.connect_active_notify(glib::clone!(
                #[strong]
                state,
                move |row| super::export_ui::turn_hdr_on(&state, row.is_active())
            ));
            row.upcast()
        }
        Setting::Trips | Setting::Proofs => {
            let trips = row.setting == Setting::Trips;
            let row = adw::SwitchRow::new();
            row.set_title(title);
            row.set_subtitle(text);
            row.set_active(if trips { numa::io::pages::trips_shown() } else { numa::io::pages::proofs_shown() });
            row.connect_active_notify(glib::clone!(
                #[strong]
                state,
                move |row| match trips {
                    true => super::experiments::turn_trips_on(&state, row.is_active()),
                    false => super::experiments::turn_proofs_on(&state, row.is_active()),
                }
            ));
            row.upcast()
        }

        Setting::UsageCounts => return None,
    })
}

fn page_of(title: &str, icon: &str, group: &adw::PreferencesGroup) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    page.set_title(title);
    page.set_icon_name(Some(icon));
    page.add(group);
    page
}

fn people_group(state: &App) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title("People");
    let show = adw::SwitchRow::new();
    show.set_title("Show People");
    show.set_subtitle("In the side list");
    show.set_active(!people::hidden(state));
    show.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |row| people::set_hidden(&state, !row.is_active())
    ));
    group.add(&show);
    group
}

fn home_page(state: &App, dialog: &adw::ToastOverlay) -> adw::PreferencesPage {
    let page = page_of(home::NUMA_HOME, "go-home-symbolic", &home::preferences_group(state, dialog));
    page.set_name(Some("home"));
    page.add(&photos_group(state));
    page
}

fn profiles_page(
    state: &App,
    dialog: &adw::ToastOverlay,
    folder_row: &dyn Fn(&str, PathBuf) -> adw::ActionRow,
) -> adw::PreferencesPage {
    let profiles = downloads::profiles_group(dialog, folder_row);

    profiles.add(&own_profile::row(state, dialog));
    page_of("Profiles", "camera-photo-symbolic", &profiles)
}

fn storage_page(state: &App, folder_row: &dyn Fn(&str, PathBuf) -> adw::ActionRow) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    page.set_title("Storage");
    page.set_icon_name(Some("drive-harddisk-symbolic"));
    page.add(&previews_group(state));

    let storage = adw::PreferencesGroup::new();
    storage.set_title("Numa's Files");
    storage.set_description(Some(
        "Ratings, edits and names are kept in a hidden .numa folder inside each folder, \
         so they travel with the photographs. These are Numa's own files on this computer.",
    ));
    let rows = [
        ("Settings and list of folders", numa::core::paths::data_dir()),
        ("Models", numa::core::paths::models_dir()),
        ("Presets", numa::io::presets::dir()),
        ("LUTs", numa::core::paths::luts_dir()),
        ("Thumbnails", numa::io::thumbs::cache_dir()),
        ("Masks the models made", numa::io::mask_store::dir()),
    ];

    let own_rows: Vec<PathBuf> = rows.iter().map(|(_, dir)| dir.clone()).collect();
    for (title, dir) in rows {
        let row = folder_row(title, dir.clone());
        let others = own_rows.iter().filter(|other| **other != dir).cloned().collect();
        show_size(&row, dir.clone(), others);
        if dir == numa::io::thumbs::cache_dir() || dir == numa::io::mask_store::dir() {
            row.add_suffix(&clear_button(&row, dir));
        }
        storage.add(&row);
    }
    page.add(&storage);

    let uninstall = adw::PreferencesGroup::new();
    uninstall.set_title("Removing Numa");
    let how = if sandboxed() { "Uninstall Numa in Software" } else { "Delete the AppImage" };
    uninstall.set_description(Some(&format!(
        "{how}, and the folders above. Each folder's .numa folder keeps its edits; \
         the photographs are never touched."
    )));
    page.add(&uninstall);
    page
}

fn photos_group(state: &App) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title("Photographs from Numa Home");
    group.set_description(Some(
        "Only a folder synced on this device, or one whose months were brought, keeps its originals here. \
         The others are read from Numa Home. Folders already here stay where they are.",
    ));
    let row = adw::ActionRow::new();
    row.set_title("Folder");
    let show = |row: &adw::ActionRow, path: Option<PathBuf>| match path {
        Some(path) => set_row_subtitle(row, &path.display().to_string()),
        None => set_row_subtitle(row, "Asked the first time"),
    };
    show(&row, home_sync::photos_root(state));
    let choose = gtk::Button::with_label("Choose…");
    choose.set_valign(gtk::Align::Center);
    choose.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        row,
        move |button| {
            let Some(window) = button.root().and_downcast::<gtk::Window>() else { return };
            let picker = gtk::FileDialog::new();
            picker.set_title("Where should photographs from Numa Home be kept?");
            glib::spawn_future_local(glib::clone!(
                #[strong]
                state,
                #[weak]
                row,
                async move {
                    let Ok(file) = picker.select_folder_future(Some(&window)).await else { return };
                    let Some(path) = file.path() else { return };
                    home_sync::set_photos_root(&state, &path);
                    set_row_subtitle(&row, &path.display().to_string());
                }
            ));
        }
    ));
    row.add_suffix(&choose);
    group.add(&row);
    group
}

const PREVIEW_STOPS: [u64; 7] = [0, 512 << 20, 1 << 30, 2 << 30, 5 << 30, 10 << 30, 20 << 30];
const PREVIEW_BUDGET: &str = "preview-budget";

pub(super) fn start_preview_budget(catalog: &Catalog) {
    if let Some(bytes) = catalog.setting(PREVIEW_BUDGET).and_then(|bytes| bytes.parse().ok()) {
        numa::io::previews::set_budget(bytes);
    }
}

fn previews_group(state: &App) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title("Previews");
    group.set_description(Some(
        "A photograph opened before opens from its developed preview instead of being developed again. \
         They are kept in each folder's own .numa folder, on the drive with the photographs.",
    ));
    let row = adw::ActionRow::new();
    row.set_title("Room in each folder");
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, (PREVIEW_STOPS.len() - 1) as f64, 1.0);
    scale.set_round_digits(0);
    scale.set_draw_value(true);
    scale.set_value_pos(gtk::PositionType::Left);
    scale.set_format_value_func(|_, at| match PREVIEW_STOPS[at.round() as usize] {
        0 => "Off".to_string(),
        bytes => format!("{} GB", bytes as f64 / (1u64 << 30) as f64),
    });
    for at in 0..PREVIEW_STOPS.len() {
        scale.add_mark(at as f64, gtk::PositionType::Bottom, None);
    }
    scale.set_width_request(240);
    scale.set_valign(gtk::Align::Center);
    let now = numa::io::previews::budget();
    let at = PREVIEW_STOPS.iter().position(|stop| *stop >= now).unwrap_or(PREVIEW_STOPS.len() - 1);
    scale.set_value(at as f64);
    row.add_suffix(&scale);
    show_previews(state, &row);

    scale.connect_value_changed(glib::clone!(
        #[strong]
        state,
        #[weak]
        row,
        move |scale| {

            let at = scale.value().round();
            if scale.value() != at {
                scale.set_value(at);
                return;
            }
            let bytes = PREVIEW_STOPS[at as usize];
            if bytes == numa::io::previews::budget() {
                return;
            }
            numa::io::previews::set_budget(bytes);
            let _ = state.catalog.set_setting(PREVIEW_BUDGET, &bytes.to_string());

            let libraries: Vec<PathBuf> =
                state.libraries.all.borrow().iter().map(|library| library.path.clone()).collect();
            glib::spawn_future_local(glib::clone!(
                #[strong]
                state,
                #[weak]
                row,
                async move {
                    let _ = gio::spawn_blocking(move || {
                        for library in libraries {
                            numa::io::previews::trim(
                                &library.join(numa::io::catalog::LIBRARY_DIR).join("previews"),
                                bytes,
                            );
                        }
                    })
                    .await;
                    show_previews(&state, &row);
                }
            ));
        }
    ));
    group.add(&row);
    group
}

fn show_previews(state: &App, row: &adw::ActionRow) {
    let Some(library) = state.libraries.current.borrow().as_ref().map(|library| library.path.clone()) else {
        row.set_subtitle("Per folder · no folder is open");
        return;
    };
    let dir = library.join(numa::io::catalog::LIBRARY_DIR).join("previews");
    glib::spawn_future_local(glib::clone!(
        #[weak]
        row,
        async move {
            let Ok((bytes, count)) = gio::spawn_blocking(move || numa::io::previews::usage(&dir)).await else { return };
            row.set_subtitle(&match count {
                0 if numa::io::previews::budget() == 0 => "Per folder · off, so none are kept".to_string(),
                0 => "Per folder · none kept in this one yet".to_string(),
                1 => format!("Per folder · {} used here · one photo", glib::format_size(bytes)),
                _ => format!("Per folder · {} used here · {count} photos", glib::format_size(bytes)),
            });
        }
    ));
}

fn opening_row(dialog: &adw::ToastOverlay, title: &str, text: &str) -> gtk::Widget {
    if sandboxed() {
        let row = adw::ActionRow::new();
        row.set_title(title);
        row.set_subtitle("In the file manager, right-click a photo, choose Open With, pick Numa and switch on Always use for this file type.");
        return row.upcast();
    }
    let default = adw::SwitchRow::new();
    default.set_title(title);
    default.set_subtitle(text);
    default.set_active(opens_photographs());
    default.connect_active_notify(glib::clone!(
        #[weak]
        dialog,
        move |row| {

            if row.is_active() == opens_photographs() {
                return;
            }
            if let Err(err) = set_opens_photographs(row.is_active()) {
                dialog.add_toast(adw::Toast::new(&err));
                row.set_active(!row.is_active());
            }
        }
    ));
    default.upcast()
}

const AUTOMATIC_PROFILE: &str = "automatic-camera-profile";
const AUTOMATIC_CHOICES: [(dcp::Automatic, &str, &str); 3] = numa::io::pages::CAMERA_PROFILES;

pub(super) fn start_automatic_profile(catalog: &Catalog) {
    let saved = catalog.setting(AUTOMATIC_PROFILE);
    if let Some((choice, ..)) = AUTOMATIC_CHOICES.iter().find(|(_, name, _)| Some(*name) == saved.as_deref()) {
        dcp::set_automatic(*choice);
    }
}

fn automatic_profile_row(state: &App, title: &str, text: &str) -> adw::ComboRow {
    let row = adw::ComboRow::new();
    row.set_title(title);

    row.set_subtitle(text);
    row.set_model(Some(&gtk::StringList::new(&AUTOMATIC_CHOICES.map(|(_, _, label)| label))));
    let now = AUTOMATIC_CHOICES.iter().position(|(choice, ..)| *choice == dcp::automatic());
    row.set_selected(now.unwrap_or(0) as u32);
    row.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        move |row| {
            let Some((choice, name, _)) = AUTOMATIC_CHOICES.get(row.selected() as usize) else { return };
            if *choice == dcp::automatic() {
                return;
            }
            dcp::set_automatic(*choice);
            let _ = state.catalog.set_setting(AUTOMATIC_PROFILE, name);

            prefetch::forget(&state);
            let on_automatic =
                state.open.borrow().as_ref().is_some_and(|photo| photo.document.colour_profile.is_none());
            if let Some(id) = open_id(&state).filter(|_| on_automatic) {
                open_photo(&state, id);
            }
            reload_grid(&state);
        }
    ));
    row
}

fn show_size(row: &adw::ActionRow, dir: PathBuf, others: Vec<PathBuf>) {
    let shown = dir.display().to_string();
    glib::spawn_future_local(glib::clone!(
        #[weak]
        row,
        async move {
            let Ok(bytes) = gio::spawn_blocking(move || folder_size(&dir, &others)).await else { return };
            row.set_subtitle(&format!("{shown} · {}", glib::format_size(bytes)));
        }
    ));
}

fn clear_button(row: &adw::ActionRow, dir: PathBuf) -> gtk::Button {
    let clear = gtk::Button::with_label("Clear");
    clear.set_valign(gtk::Align::Center);
    clear.set_tooltip_text(Some("Delete these; they are made again when needed"));
    clear.connect_clicked(glib::clone!(
        #[weak]
        row,
        move |button| {
            button.set_sensitive(false);
            let dir = dir.clone();
            glib::spawn_future_local(glib::clone!(
                #[weak]
                row,
                #[weak]
                button,
                async move {
                    let target = dir.clone();
                    let _ = gio::spawn_blocking(move || {
                        for entry in std::fs::read_dir(&target).into_iter().flatten().flatten() {
                            let _ = std::fs::remove_file(entry.path());
                        }
                    })
                    .await;
                    show_size(&row, dir, Vec::new());
                    button.set_sensitive(true);
                }
            ));
        }
    ));
    clear
}

pub(super) fn folder_size(dir: &std::path::Path, skip: &[PathBuf]) -> u64 {
    let mut total = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => {
                    if !skip.contains(&entry.path()) {
                        pending.push(entry.path());
                    }
                }
                Ok(meta) => total += meta.len(),
                Err(_) => {}
            }
        }
    }
    total
}

fn shortcuts_page(window: &adw::ApplicationWindow) -> adw::PreferencesPage {
    let menus = MENUS.with_borrow(|menus| menus.clone());

    let mut topics: Vec<(&str, &str, Vec<(String, String)>)> = vec![
        (
            "General",
            "preferences-system-symbolic",
            written(&[
                ("Main menu", "F10"),
                ("Show or hide the side list", "F9"),
                ("Close the window", "Ctrl+W"),
                ("Quit", "Ctrl+Q"),
            ]),
        ),
        (
            "Folder",
            "folder-pictures-symbolic",
            written(&[
                ("Look at one photograph, and put it away again", "Space"),
                ("Select all", "Ctrl+A"),
                ("Clear the selection and stop choosing", "Escape / Ctrl+Shift+A"),
                ("Rescan the folder", "F5"),
                ("Search the folder by what is in the photographs", "Ctrl+F"),
                ("Rate the selection 0–5 stars", "0–5"),
                ("Give the selection a colour label, again to clear", "6–9"),
                ("Flag the selection picked, again to clear", "P"),
                ("Flag the selection rejected, again to clear", "X"),
                ("Clear the selection's flag", "U"),
                ("Paste copied edits onto the selection", "Ctrl+V"),
                ("Copy the chosen photo, or the album tile's, at the size kept", "Ctrl+Shift+C"),
                ("Move the selection to the trash, after asking", "Delete"),
            ]),
        ),
        (
            "Loupe",
            "view-fullscreen-symbolic",
            written(&[
                ("Previous / next photograph in the loupe", "Left / Right"),
                ("Tidy Up: keep the photo in the loupe, or let it go", "Enter"),
                ("Open the photograph in the loupe in the editor", "Enter"),
                ("Pick in the loupe and go on to the next", "Up"),
                ("Reject in the loupe and go on to the next", "Down"),
                ("Take back the last mark given in the loupe", "Backspace"),
                ("Previous / next moment, on Numa\u{2019}s pick", "Ctrl+Left / Ctrl+Right"),
                ("Choosing moments: pick the ringed frame and go on to the next moment", "Up / P"),
                ("Reject the rest of the burst and go on to the next", "Shift+Down"),
                ("The neighbours beside the photograph in the loupe, on or off", "F"),
                ("Compare a burst\u{2019}s frames side by side in the loupe, and back", "C"),
                ("Previous / next page of frames in Compare", "Page Up / Page Down"),
                ("1:1 in the loupe, and back", "Z"),
                ("Compare the selection side by side", "C"),
            ]),
        ),
        (
            "Editor",
            "document-edit-symbolic",
            written(&[
                ("Previous photo in the filmstrip", "Left / Page Up"),
                ("Next photo in the filmstrip", "Right / Page Down"),
                ("Rate the open photo 0–5 stars", "0–5"),
                ("Give the open photo a colour label, again to clear", "6–9"),
                ("Flag the open photo picked, again to clear", "P"),
                ("Flag the open photo rejected, again to clear", "X"),
                ("Clear the open photo's flag", "U"),
                ("Hold to compare against the as-shot original", "Space"),
                ("Auto: level the photograph and set its light", "A"),
                ("Hold to compare against the photograph before Auto, while its card is up", "Shift+Space"),
                ("Show what the camera recorded", "I"),
                ("Guides: none, thirds, grid", "G"),
                ("Tone curve: drag to shape, right-click a point to remove it", "Drag / Right-click"),
                ("Panel tabs, in order", "Alt+1 – Alt+9"),
                ("Copy this photograph's edits", "Ctrl+C"),
                ("Copy the edited photo at the size kept", "Ctrl+Shift+C"),
                ("Paste edits onto this photograph", "Ctrl+V"),
                ("Leave the mask, and then the photograph", "Esc"),
                ("Undo", "Ctrl+Z"),
                ("Redo", "Ctrl+Shift+Z"),
            ]),
        ),
    ];

    let app = window.application();
    let mut seen = std::collections::HashSet::new();
    for (place, menu) in &menus {
        let topic = match place {
            place if place.contains("editor") => 3,
            place if place.contains("library") => 1,
            _ => 0,
        };
        let mut found = Vec::new();
        menu_rows(menu, app.as_ref(), &mut seen, &mut found);
        topics[topic].2.splice(0..0, found);
    }

    let page = adw::PreferencesPage::new();
    page.set_title("Keyboard Shortcuts");
    page.set_name(Some("shortcuts"));
    page.set_icon_name(Some("input-keyboard-symbolic"));
    for (name, _, rows) in &topics {
        let group = adw::PreferencesGroup::new();
        group.set_title(name);
        for (title, keys) in rows {
            let row = adw::ActionRow::new();
            row.set_title(&glib::markup_escape_text(title));
            if !keys.is_empty() {
                let label = gtk::ShortcutLabel::new(keys);
                label.set_valign(gtk::Align::Center);
                row.add_suffix(&label);
            }
            group.add(&row);
        }
        page.add(&group);
    }
    page
}

thread_local! {

    static MENUS: std::cell::RefCell<Vec<(&'static str, gio::MenuModel)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn keep_menus(menus: Vec<(&'static str, gio::MenuModel)>) {
    MENUS.set(menus);
}

fn written(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(title, keys)| match accelerator(keys) {
            Some(accel) => (title.to_string(), accel),
            None => (format!("{title} ({keys})"), String::new()),
        })
        .collect()
}

fn accelerator(keys: &str) -> Option<String> {
    let one = |key: &str| -> Option<String> {
        let mut out = String::new();
        let parts: Vec<&str> = key.split('+').map(str::trim).collect();
        let (last, mods) = parts.split_last()?;
        for m in mods {
            out.push_str(match *m {
                "Ctrl" => "<ctrl>",
                "Shift" => "<shift>",
                "Alt" => "<alt>",
                _ => return None,
            });
        }
        out.push_str(match *last {
            "Space" => "space",
            "Enter" => "Return",
            "Esc" | "Escape" => "Escape",
            "Backspace" => "BackSpace",
            "Page Up" => "Page_Up",
            "Page Down" => "Page_Down",
            "," => "comma",
            "?" => "question",
            "/" => "slash",
            key if key.chars().count() == 1 => {
                return gtk::accelerator_parse(format!("{out}{}", key.to_lowercase()))
                    .map(|_| format!("{out}{}", key.to_lowercase()))
            }
            key => key,
        });
        gtk::accelerator_parse(out.as_str()).map(|_| out)
    };
    let mut all = Vec::new();
    for alternative in keys.split(" / ") {
        let alternative = alternative.trim();
        if alternative.is_empty() {
            return None;
        }
        match alternative.split_once('–') {
            Some((from, to)) => all.push(format!("{}...{}", one(from.trim())?, one(to.trim())?)),
            None => all.push(one(alternative)?),
        }
    }
    (!all.is_empty()).then(|| all.join(" "))
}

fn menu_rows(
    menu: &gio::MenuModel,
    app: Option<&gtk::Application>,
    seen: &mut std::collections::HashSet<String>,
    rows: &mut Vec<(String, String)>,
) {
    let text = |at, name| {
        menu.item_attribute_value(at, name, Some(glib::VariantTy::STRING)).and_then(|value| value.get::<String>())
    };
    for at in 0..menu.n_items() {
        if let Some(section) = menu.item_link(at, gio::MENU_LINK_SECTION) {
            menu_rows(&section, app, seen, rows);
            continue;
        }
        let Some(label) = text(at, gio::MENU_ATTRIBUTE_LABEL) else { continue };
        let detailed = match text(at, gio::MENU_ATTRIBUTE_ACTION) {
            Some(action) => gio::Action::print_detailed_name(
                &action,
                menu.item_attribute_value(at, gio::MENU_ATTRIBUTE_TARGET, None).as_ref(),
            )
            .to_string(),
            None => String::new(),
        };
        let accels = match (text(at, "accel"), app) {
            (Some(accel), _) => vec![accel],
            (None, Some(app)) if !detailed.is_empty() => {
                app.accels_for_action(&detailed).iter().map(|accel| accel.to_string()).collect()
            }
            _ => Vec::new(),
        };
        let keys: Vec<String> =
            accels.into_iter().filter(|accel| gtk::accelerator_parse(accel.as_str()).is_some()).collect();
        if keys.is_empty() || !seen.insert(format!("{label}\n{detailed}")) {
            continue;
        }
        rows.push((label.trim_end_matches('…').trim_end_matches("...").to_string(), keys.join(" ")));
    }
}

#[cfg(test)]
mod keys {
    #[test]
    fn written_keys_become_accelerators() {
        if adw::init().is_err() {
            eprintln!("no display: written_keys_become_accelerators skipped");
            return;
        }
        assert_eq!(super::accelerator("Ctrl+Shift+Z").as_deref(), Some("<ctrl><shift>z"));
        assert_eq!(super::accelerator("Left / Right").as_deref(), Some("Left Right"));
        assert_eq!(super::accelerator("0–5").as_deref(), Some("0...5"));
        assert_eq!(super::accelerator("Alt+1 – Alt+9").as_deref(), Some("<alt>1...<alt>9"));
        assert_eq!(super::accelerator("Drag / Right-click"), None);
    }
}
