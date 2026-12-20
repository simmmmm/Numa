use super::*;

pub(super) fn build_header(state: &App, window: &adw::ApplicationWindow) -> adw::HeaderBar {
    let header = adw::HeaderBar::new();

    header.add_css_class("flat");

    header.add_css_class("content-bar");

    header.pack_start(&state.libraries.side.toggle);
    header.pack_start(&state.libraries.head.back);
    let start = build_header_start(state);
    header.pack_start(&start);

    let (title, named) = build_header_title(state);
    let album_title = named.clone();
    header.set_show_title(false);
    header.pack_start(&title);

    align_title(state, &title);

    install_header_actions(state, window);
    today::install(state, window);

    let (menu_button, main_menu) = build_header_menu();

    let library_menu = library_menu(&main_menu);
    menu_button.set_menu_model(Some(&library_menu));
    cullbar::back_to_grid(state, &menu_button);

    let today_menu = today_menu(&main_menu);
    let editor_menu = state.editor_page.photo_menu.clone();
    append_main(&editor_menu, &main_menu);
    install_shortcuts(state, window, &main_menu, &library_menu, &editor_menu);
    header.insert_action_group("editor", Some(&state.editor_page.actions));
    pack_menu(&header, &menu_button);
    let end = gtk::Stack::new();

    end.set_transition_type(gtk::StackTransitionType::None);

    end.set_hhomogeneous(false);

    let library_end = gtk::Box::new(gtk::Orientation::Horizontal, 8);

    library_end.append(&camera_pill());
    library_end.append(&state.grid.header_end);

    if let Some(group) = state.export.library_export.borrow().as_ref().and_then(|export| export.parent()) {
        state.grid.header_end.remove(&group);
        library_end.append(&group);
    }
    let search = search_in_bar(state);
    library_end.append(&state.libraries.words.bar);
    library_end.append(&search);
    end.add_named(&library_end, Some("library"));
    end.add_named(&gtk::Box::new(gtk::Orientation::Horizontal, 0), Some("folders"));

    end.add_named(&album_chapter::header_end(state), Some("album"));
    end.add_named(&places_end(), Some("places"));
    end.add_named(&state.editor_page.header_end, Some("editor"));
    header.pack_end(&end);

    let loupe = state.loupe.reveal.clone();
    loupe.connect_reveal_child_notify(glib::clone!(
        #[weak]
        start,
        #[weak(rename_to = stack)]
        state.stack,
        #[weak(rename_to = compare)]
        state.compare.reveal,
        move |loupe| start.set_visible(
            loupe.reveals_child() || compare.reveals_child() || stack.visible_child_name().as_deref() == Some("editor")
        )
    ));
    state.compare.reveal.connect_reveal_child_notify(glib::clone!(
        #[weak]
        start,
        #[weak]
        loupe,
        #[weak(rename_to = stack)]
        state.stack,
        move |compare| start.set_visible(
            loupe.reveals_child() || compare.reveals_child() || stack.visible_child_name().as_deref() == Some("editor")
        )
    ));
    start.set_visible(false);
    let show_editor_menu = editor_menu_shower(state, &menu_button, &editor_menu);
    let comparing = state.compare.reveal.clone();
    state.stack.connect_visible_child_name_notify(move |stack| {
        if let Some(page) = stack.visible_child_name() {

            named.set_title(match page.as_str() {
                "today" => "Today",
                "libraries" => "Folders",
                "home" => home::NUMA_HOME,
                "albums" => "Albums",
                "people" => "People",
                "tidy" => "Tidy Up",
                "places" => "Places",
                _ => "",
            });
            named.set_subtitle(&match page.as_str() {
                "today" => today::day().map(|date| today::said(&date)).unwrap_or_default(),
                _ => String::new(),
            });
            let name = match page.as_str() {
                "library" | "editor" => page.as_str(),
                _ => "folders",
            };
            title.set_visible_child_name(name);
            start.set_visible_child_name(name);

            start.set_visible(
                name == "editor" || (name == "library" && (loupe.reveals_child() || comparing.reveals_child())),
            );
            end.set_visible_child_name(if matches!(page.as_str(), "album" | "places") { page.as_str() } else { name });
            match name {
                "editor" => show_editor_menu(),
                "library" => menu_button.set_menu_model(Some(&library_menu)),
                _ if page == "today" => menu_button.set_menu_model(Some(&today_menu)),
                _ => menu_button.set_menu_model(Some(&main_menu)),
            }
        }
    });

    album_page::follow_name(state, &album_title);

    header
}

fn today_menu(main_menu: &gio::Menu) -> gio::Menu {
    let menu = gio::Menu::new();
    let section = gio::Menu::new();
    section.append(Some("Only My Photographs"), Some("win.today-mine"));
    menu.append_section(Some("Today"), &section);
    append_main(&menu, main_menu);
    menu
}

fn editor_menu_shower(state: &App, menu_button: &gtk::MenuButton, editor_menu: &gio::Menu) -> impl Fn() {
    let popover = gtk::PopoverMenu::from_model(Some(editor_menu));
    let with_row = Cell::new(false);
    let state = state.clone();
    let menu_button = menu_button.clone();
    move || {
        if !with_row.replace(true) {
            menu_marks::copy_row(&state, &popover);
        }
        menu_button.set_popover(Some(&popover));
    }
}

fn install_shortcuts(
    state: &App,
    window: &adw::ApplicationWindow,
    main: &gio::Menu,
    library: &gio::Menu,
    editor: &gio::Menu,
) {
    keep_menus(vec![
        ("☰ Main Menu", main.clone().upcast()),
        ("☰ Main Menu, in the folder", library.clone().upcast()),
        ("☰ Main Menu, in the editor", editor.clone().upcast()),
        ("A photograph's right-click menu, in the folder", photo_menu_model(state).upcast()),
        ("Before ▾, in the editor", beside_menu().upcast()),
    ]);
    let shortcuts = gio::SimpleAction::new("shortcuts", None);
    shortcuts.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| {
            preferences_dialog_at(&state, &window, Some("shortcuts"));
        }
    ));
    window.add_action(&shortcuts);
    if let Some(app) = window.application() {

        app.set_accels_for_action("win.shortcuts", &["<primary>question", "<primary>slash"]);
    }
}

fn pack_menu(header: &adw::HeaderBar, menu_button: &gtk::MenuButton) {
    header.pack_end(menu_button);
    header.pack_end(&activity::button());
}

fn build_header_start(state: &App) -> gtk::Stack {

    let library_actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);

    let back_out = gtk::Button::from_icon_name("go-previous-symbolic");
    back_out.set_valign(gtk::Align::Center);
    back_out.set_visible(false);
    back_out.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| close_loupe(&state)
    ));
    state.loupe.reveal.bind_property("reveal-child", &back_out, "visible").sync_create().build();

    back_out.set_has_tooltip(true);
    back_out.connect_query_tooltip(glib::clone!(
        #[strong]
        state,
        move |_, _, _, _, tip| {
            tip.set_text(Some(if tidy::is_looking() {
                "Back to Tidy Up (Esc)"
            } else if album_page::is_looking(&state) {
                "Back to the album (Esc)"
            } else {
                "Back to the grid (Esc)"
            }));
            true
        }
    ));
    library_actions.prepend(&back_out);

    let back_compare = gtk::Button::from_icon_name("go-previous-symbolic");
    back_compare.set_valign(gtk::Align::Center);
    back_compare.set_tooltip_text(Some(super::compare::COMPARE_KEYS));
    back_compare.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| close_compare(&state)
    ));
    state.compare.reveal.bind_property("reveal-child", &back_compare, "visible").sync_create().build();
    library_actions.prepend(&back_compare);

    let back = gtk::Button::from_icon_name("go-previous-symbolic");
    back.set_tooltip_text(Some("Back to the Grid"));
    back.set_valign(gtk::Align::Center);
    back.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| close_editor(&state)
    ));

    let folder_actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);

    let start = gtk::Stack::new();
    start.set_transition_type(gtk::StackTransitionType::None);
    start.add_named(&library_actions, Some("library"));
    start.add_named(&folder_actions, Some("folders"));

    let editor_start = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    editor_start.append(&back);
    editor_start.append(&state.editor_page.header_start);
    start.add_named(&editor_start, Some("editor"));
    start.set_visible_child_name("library");

    start.set_hhomogeneous(false);
    start
}

fn align_title(state: &App, title: &gtk::Stack) {
    const INSET: i32 = 10;
    let toggle = state.libraries.side.toggle.clone();
    let place = glib::clone!(
        #[weak]
        title,
        #[weak(rename_to = stack)]
        state.stack,
        #[weak]
        toggle,
        move || {
            let editor = stack.visible_child_name().as_deref() == Some("editor");
            title.set_margin_start(if toggle.is_visible() || editor { 0 } else { INSET });
        }
    );
    place();
    state.stack.connect_visible_child_name_notify(glib::clone!(
        #[strong]
        place,
        move |_| place()
    ));
    toggle.connect_visible_notify(move |_| place());
}

fn build_header_title(state: &App) -> (gtk::Stack, adw::WindowTitle) {
    let title = gtk::Stack::new();
    title.set_transition_type(gtk::StackTransitionType::None);
    let named = adw::WindowTitle::new("", "");
    named.set_halign(gtk::Align::Start);

    fn left(widget: &gtk::Widget) {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            label.set_xalign(0.0);
        }
        widget.set_halign(gtk::Align::Start);
        let mut child = widget.first_child();
        while let Some(widget) = child {
            left(&widget);
            child = widget.next_sibling();
        }
    }
    left(named.upcast_ref());

    let search = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    search.set_hexpand(true);
    search.append(&state.libraries.head_slot);

    let loupe_title = gtk::Label::new(Some("Loupe"));
    loupe_title.add_css_class("title");
    loupe_title.set_visible(false);
    search.append(&loupe_title);
    state.loupe.reveal.bind_property("reveal-child", &loupe_title, "visible").sync_create().build();

    let compare_title = gtk::Label::new(None);
    compare_title.add_css_class("title");
    compare_title.set_visible(false);
    search.append(&compare_title);

    let place = glib::clone!(
        #[strong]
        state,
        #[weak]
        compare_title,
        move || {
            let comparing = state.compare.reveal.reveals_child();
            let covered = comparing || state.loupe.reveal.reveals_child();
            compare_title.set_text(&format!("Compare {}", state.compare.count()));
            compare_title.set_visible(comparing);
            state.libraries.head_slot.set_visible(!covered);
            state.libraries.words.bar.set_visible(!covered);
        }
    );
    let place = Rc::new(place);
    let again = place.clone();
    state.loupe.reveal.connect_reveal_child_notify(move |_| again());
    state.compare.reveal.connect_reveal_child_notify(move |_| place());
    title.add_named(&search, Some("library"));
    title.add_named(&named, Some("folders"));
    title.add_named(&build_crumbs(state), Some("editor"));
    title.set_visible_child_name("library");
    (title, named)
}

fn install_header_actions(state: &App, window: &adw::ApplicationWindow) {

    let add = gio::SimpleAction::new("add-folder", None);
    add.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| add_library_dialog(&state, &window)
    ));
    window.add_action(&add);
    let manage = gio::SimpleAction::new("libraries", None);
    manage.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| libraries_dialog(&state, &window)
    ));
    window.add_action(&manage);
    install_album_actions(state, window);

    tracks::install_track_action(state, window);

    let preferences = gio::SimpleAction::new("preferences", None);
    preferences.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| preferences_dialog(&state, &window)
    ));
    window.add_action(&preferences);

    let home_preferences = gio::SimpleAction::new("preferences-home", None);
    home_preferences.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| {
            preferences_dialog_at(&state, &window, Some("home"));
        }
    ));
    window.add_action(&home_preferences);
    if let Some(app) = window.application() {
        app.set_accels_for_action("win.preferences", &["<primary>comma"]);
    }

    let about = gio::SimpleAction::new("about", None);
    about.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| show_about(Some(window.upcast_ref()), Some(&state))
    ));
    window.add_action(&about);
    let feedback = gio::SimpleAction::new("feedback", None);
    feedback.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| feedback_dialog(&state, &window)
    ));
    window.add_action(&feedback);

    let help = gio::SimpleAction::new("help", None);
    help.connect_activate(glib::clone!(
        #[weak]
        window,
        move |_, _| gtk::UriLauncher::new("https://guide.numa.photo").launch(
            Some(&window),
            gio::Cancellable::NONE,
            |_| {}
        )
    ));
    window.add_action(&help);
    if let Some(app) = window.application() {
        app.set_accels_for_action("win.help", &["F1"]);

        app.set_accels_for_action("window.close", &["<primary>w"]);
    }

    let open_file = gio::SimpleAction::new("open-file", None);
    open_file.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| {
            let dialog = gtk::FileDialog::new();
            dialog.set_title("Open a Photograph");
            let (state, parent) = (state.clone(), window.clone());
            dialog.open(Some(&window), gio::Cancellable::NONE, move |chosen| {
                if let Some(path) = chosen.ok().and_then(|file| file.path()) {
                    open_path(&state, &parent, path);
                }
            });
        }
    ));
    window.add_action(&open_file);
    if let Some(app) = window.application() {
        app.set_accels_for_action("win.open-file", &["<primary>o"]);
    }
    let open_path_action = gio::SimpleAction::new("open-path", Some(&String::static_variant_type()));
    open_path_action.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, path| {
            if let Some(path) = path.and_then(|path| path.get::<String>()) {
                open_path(&state, &window, PathBuf::from(path));
            }
        }
    ));
    window.add_action(&open_path_action);
    let open_link = gio::SimpleAction::new("open-link", Some(&String::static_variant_type()));
    open_link.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, uri| {
            if let Some(uri) = uri.and_then(|uri| uri.get::<String>()) {
                home_sync::open_link(&state, &uri);
            }
        }
    ));
    window.add_action(&open_link);
    home_sync::install(state, window);
    install_rescan_action(state, window);
}

fn install_rescan_action(state: &App, window: &adw::ApplicationWindow) {
    let rescan = gio::SimpleAction::new("rescan", None);
    rescan.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| {
            let Some(library) = state.libraries.current.borrow().clone() else {
                state.toast("No folder selected — pick one to rescan");
                return;
            };
            if state.libraries.filter.borrow().spans_libraries() {
                rescan_everywhere(&state);
                return;
            }

            follow_drive(&state);
            if state.catalog.is_offline(library.id) {
                state.toast(&format!("{} is not connected — a rescan waits until it is back", library.label()));
                return;
            }
            sync_in_background(&state, vec![library], |state, added| {
                reload_grid(state);
                state.toast(&format!("Rescanned: {added} new photo(s)"));
            });
        }
    ));
    window.add_action(&rescan);
    if let Some(app) = window.application() {
        app.set_accels_for_action("win.rescan", &["F5"]);
    }
    install_tethering(state, window);

    let people = gio::SimpleAction::new("people", None);
    people.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| show_people(&state)
    ));
    window.add_action(&people);
    install_clock_action(state, window);
}

fn append_main(menu: &gio::Menu, main_menu: &gio::Menu) {
    let mut items = gio::Menu::new();
    for index in 0..main_menu.n_items() {
        match main_menu.item_link(index, gio::MENU_LINK_SECTION) {
            Some(section) => {
                if items.n_items() > 0 {
                    menu.append_section(None, &items);
                    items = gio::Menu::new();
                }
                menu.append_section(None, &section);
            }
            None => items.append_item(&gio::MenuItem::from_model(main_menu, index)),
        }
    }
    if items.n_items() > 0 {
        menu.append_section(None, &items);
    }
}

fn library_menu(main_menu: &gio::Menu) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(None, &head_strip::menu());
    let place = gio::Menu::new();
    for (label, action) in [
        ("Add a Chapter…", "place-add-chapter"),
        ("Make a Trip", "place-make-trip"),
        ("Make a Wedding", "place-make-wedding"),
        ("Make an Album", "place-make-album"),
        ("Export…", "place-export"),
        ("Client's Picks…", "place-client-picks"),
        ("Tidy Up", "place-tidy"),
        ("Rename…", "place-rename"),
        ("Show in Files", "place-files"),
    ] {
        let item = gio::MenuItem::new(Some(label), Some(&format!("win.{action}")));
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        place.append_item(&item);
    }
    menu.append_section(None, &place);
    let library = gio::Menu::new();
    library.append(Some("Rescan Folder"), Some("win.rescan"));

    let sync_now = gio::MenuItem::new(Some("Update Now"), Some("win.home-sync"));
    sync_now.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    library.append_item(&sync_now);

    menu.append_section(None, &library);
    append_main(&menu, main_menu);
    menu
}

fn places_end() -> gtk::MenuButton {
    let places = gtk::MenuButton::new();
    places.set_icon_name("view-more-symbolic");
    places.set_valign(gtk::Align::Center);
    places.set_tooltip_text(Some("Places"));
    let menu = gio::Menu::new();
    menu.append(Some("Add a Track…"), Some("win.places-track"));
    menu.append(Some("Camera Clocks…"), Some("win.places-clocks"));
    places.set_menu_model(Some(&menu));
    places
}

fn build_header_menu() -> (gtk::MenuButton, gio::Menu) {
    let menu = gio::Menu::new();
    menu.append(Some("Open…"), Some("win.open-file"));

    let live = gio::MenuItem::new(Some("Live View"), Some("win.tether-live"));
    live.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    menu.append_item(&live);
    let shot = gio::MenuItem::new(Some("New Shot…"), Some("win.tether-new-shot"));
    shot.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    menu.append_item(&shot);
    let stop = gio::MenuItem::new(Some("Stop Tethering"), Some("win.tether-stop"));
    stop.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    menu.append_item(&stop);

    let feedback = gio::Menu::new();
    feedback.append(Some("Send Feedback…"), Some("win.feedback"));
    menu.append_section(None, &feedback);
    let standard = gio::Menu::new();
    standard.append(Some("Preferences"), Some("win.preferences"));
    standard.append(Some("Keyboard Shortcuts"), Some("win.shortcuts"));
    standard.append(Some("Help"), Some("win.help"));
    standard.append(Some("About Numa"), Some("win.about"));
    menu.append_section(None, &standard);

    let menu_button = gtk::MenuButton::new();
    menu_button.set_menu_model(Some(&menu));
    menu_button.set_icon_name("open-menu-symbolic");

    menu_button.set_tooltip_text(Some("Main Menu"));

    menu_button.set_primary(true);
    (menu_button, menu)
}

pub fn show_app_about(parent: Option<&gtk::Window>) {
    show_about(parent, None);
}

pub(super) fn show_about(parent: Option<&gtk::Window>, state: Option<&App>) {
    let about = adw::AboutDialog::new();
    about.set_application_name("Numa");

    let dark = format!("{}-dark", crate::APP_ID);
    let themed = gtk::gdk::Display::default().map(|display| gtk::IconTheme::for_display(&display));
    let icon = match &themed {
        Some(theme) if adw::StyleManager::default().is_dark() && theme.has_icon(&dark) => &dark,
        _ => crate::APP_ID,
    };
    about.set_application_icon(icon);
    about.set_developers(&["Tijmen"]);
    about.set_version(&crate::version());

    add_legal_sections(&about);

    about.add_link("Third-Party Licences", LICENCES_LINK);
    about.add_link("Model Licences", MODELS_LINK);
    about.add_link("Source Code", "https://github.com/simmmmm/Numa");
    about.connect_activate_link(|about, link| {
        let (title, text) = match link {
            LICENCES_LINK => ("Third-Party Licences", include_str!("../../../data/THIRD_PARTY_LICENSES.txt")),
            MODELS_LINK => ("Model Licences", include_str!("../../../data/MODELS-LICENSES.txt")),
            _ => return false,
        };
        show_text(about, title, text);
        true
    });

    about.set_debug_info(&debug_info(state));
    about.set_debug_info_filename("numa-debug-info.txt");
    about.set_issue_url("https://github.com/simmmmm/Numa/issues/new?template=problem.yml");
    about.set_support_url("https://numa.photo/support");

    about.present(parent);
}

fn feedback_dialog(state: &App, window: &adw::ApplicationWindow) {
    let text = gtk::TextView::new();
    text.set_wrap_mode(gtk::WrapMode::WordChar);
    text.set_top_margin(8);
    text.set_bottom_margin(8);
    text.set_left_margin(8);
    text.set_right_margin(8);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&text)
        .min_content_height(140)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    scroll.add_css_class("card");
    let debug = gtk::CheckButton::with_label("Include Debug Information");
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&scroll);
    content.append(&debug);

    let ask = adw::AlertDialog::new(
        Some("Send Feedback"),
        Some("An idea or a tip. On GitHub others can read and add to it; a mail goes to one person."),
    );
    ask.set_extra_child(Some(&content));
    ask.add_response("cancel", "Cancel");
    ask.add_response("mail", "Send by Mail");
    ask.add_response("github", "Post on GitHub");
    ask.set_close_response("cancel");
    for response in ["mail", "github"] {
        ask.set_response_enabled(response, false);
    }
    text.buffer().connect_changed(glib::clone!(
        #[weak]
        ask,
        move |buffer| {
            let written = !buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).trim().is_empty();
            for response in ["mail", "github"] {
                ask.set_response_enabled(response, written);
            }
        }
    ));
    let (state, parent, typed) = (state.clone(), window.clone(), text.clone());
    ask.connect_response(None, move |_, response| {
        if response == "cancel" {
            return;
        }
        let buffer = typed.buffer();
        let written = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        let debug = debug.is_active().then(|| debug_info(Some(&state)));
        let url = feedback_url(response == "github", written.trim(), debug.as_deref());
        gtk::UriLauncher::new(&url).launch(Some(&parent), gio::Cancellable::NONE, |_| {});
    });
    ask.present(Some(window));
    text.grab_focus();
}

pub(super) fn feedback_url(github: bool, written: &str, debug: Option<&str>) -> String {
    let escape = |text: &str| glib::Uri::escape_string(text, None, false).to_string();
    let version = crate::version();
    if github {
        let title: String = written.lines().next().unwrap_or_default().chars().take(80).collect();
        let mut body = written.to_string();
        if let Some(debug) = debug {
            body.push_str(&format!(
                "\n\n<details><summary>Debug information</summary>\n\n```\n{debug}\n```\n</details>"
            ));
        }
        format!(
            "https://github.com/simmmmm/Numa/discussions/new?category=ideas&title={}&body={}",
            escape(&title),
            escape(&body)
        )
    } else {
        let mut body = written.to_string();
        if let Some(debug) = debug {
            body.push_str(&format!("\n\n—\n{debug}"));
        }
        format!("mailto:support@numa.photo?subject={}&body={}", escape(&format!("Numa {version}")), escape(&body))
    }
}

fn crash_title(hung: bool) -> &'static str {
    if hung {
        "Numa stopped responding"
    } else {
        "Numa closed unexpectedly"
    }
}

pub(super) fn offer_crash_report(state: &App, window: &adw::ApplicationWindow) {
    let Some(report) = crate::crash::last_time() else { return };
    let toast = adw::Toast::new(crash_title(report.hung));
    toast.set_button_label(Some("Send Report…"));
    toast.set_timeout(0);
    let (state, window) = (state.clone(), window.clone());
    toast.connect_button_clicked(glib::clone!(
        #[strong]
        state,
        move |_| crash_dialog(&state, &window, &report)
    ));
    state.toasts.add_toast(toast);
}

fn crash_dialog(state: &App, window: &adw::ApplicationWindow, left: &crate::crash::Left) {
    let (report, hung) = (&left.text, left.hung);

    #[cfg(feature = "gpu")]
    let card = numa::gpu::describe(numa::io::raw::card_frugal());
    #[cfg(not(feature = "gpu"))]
    let card: Option<String> = None;
    let card = format!("\nGraphics card: {}\n", card.unwrap_or_else(|| "none in use".to_string()));
    let report = report.replacen('\n', &card, 1);

    let note = gtk::Label::new(Some(
        "This is everything it left behind; nothing leaves unless you send it. \
         Without a GitHub account, copy it into a mail to support@numa.photo.",
    ));
    note.set_wrap(true);
    note.add_css_class("body");
    note.set_xalign(0.0);
    note.set_margin_start(12);
    note.set_margin_end(12);
    note.set_margin_bottom(6);
    let copy = gtk::Button::with_label("Copy");
    let github = primary_button("Open on GitHub");
    let header = adw::HeaderBar::new();
    header.pack_start(&copy);
    header.pack_end(&github);
    let bar = adw::ToolbarView::new();
    bar.add_top_bar(&header);
    bar.add_top_bar(&note);
    bar.set_content(Some(&text_scroll(&report)));
    let dialog = adw::Dialog::new();
    dialog.set_title(if hung { "Numa Stopped Responding" } else { "Numa Closed Unexpectedly" });
    dialog.set_content_width(720);
    dialog.set_content_height(560);
    dialog.set_child(Some(&bar));

    let (state, parent, text) = (state.clone(), window.clone(), report.clone());
    copy.connect_clicked(move |_| {
        parent.clipboard().set_text(&text);
        state.toasts.add_toast(adw::Toast::new("Report copied"));
    });
    let parent = window.clone();
    github.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            let (url, cut) = crash_url(&report, hung);
            if cut {
                parent.clipboard().set_text(&report);
            }
            gtk::UriLauncher::new(&url).launch(Some(&parent), gio::Cancellable::NONE, |_| {});
            dialog.close();
        }
    ));
    dialog.present(Some(window));
}

pub(super) fn crash_url(report: &str, hung: bool) -> (String, bool) {
    let escape = |text: &str| glib::Uri::escape_string(text, None, false).to_string();
    let cut = report.chars().count() > 2500;
    let debug = match cut {
        true => {
            report.chars().take(2500).collect::<String>() + "\n… cut here: paste the whole report from the clipboard"
        }
        false => report.to_string(),
    };
    let url = format!(
        "https://github.com/simmmmm/Numa/issues/new?template=problem.yml&title={}&debug={}",
        escape(crash_title(hung)),
        escape(&debug)
    );
    (url, cut)
}

const LICENCES_LINK: &str = "numa:third-party-licences";
const MODELS_LINK: &str = "numa:model-licences";

fn show_text(over: &adw::AboutDialog, title: &str, text: &str) {
    let bar = adw::ToolbarView::new();
    bar.add_top_bar(&adw::HeaderBar::new());
    bar.set_content(Some(&text_scroll(text)));
    let dialog = adw::Dialog::new();
    dialog.set_title(title);
    dialog.set_content_width(720);
    dialog.set_content_height(640);
    dialog.set_child(Some(&bar));
    dialog.present(Some(over));
}

fn text_scroll(text: &str) -> gtk::ScrolledWindow {
    let view = gtk::TextView::new();
    view.set_editable(false);
    view.set_monospace(true);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_left_margin(12);
    view.set_right_margin(12);
    view.set_top_margin(12);
    view.set_bottom_margin(12);
    view.buffer().set_text(text);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_child(Some(&view));
    scroll
}

fn add_legal_sections(about: &adw::AboutDialog) {
    about.set_copyright("© 2026 Tijmen");
    about.set_license_type(gtk::License::Gpl30);

    about.add_legal_section(
        "rawler",
        Some("Daniel Vogelbacher, Pedro Côrte-Real and the dnglab contributors"),
        gtk::License::Lgpl21Only,
        None,
    );
    about.add_legal_section(
        "LensFun lens database",
        Some("The LensFun community"),
        gtk::License::Custom,
        Some(
            "Creative Commons Attribution-ShareAlike 3.0. \
             <a href=\"https://creativecommons.org/licenses/by-sa/3.0/\">Read the licence</a>",
        ),
    );

    about.add_legal_section("lenscorrect-ofx (MODELS.md)", Some("Murtaza Tunio"), gtk::License::MitX11, None);
    about.add_legal_section(
        "Source Serif 4",
        Some("Adobe"),
        gtk::License::Custom,
        Some("SIL Open Font License 1.1. <a href=\"https://openfontlicense.org\">Read the licence</a>"),
    );
    about.add_legal_section("ONNX Runtime", Some("Microsoft Corporation"), gtk::License::MitX11, None);
    about.add_legal_section("ort", Some("pyke.io"), gtk::License::MitX11, None);

    about.add_legal_section(
        "option-ext",
        Some("Simon Ochsenreither"),
        gtk::License::Custom,
        Some("Mozilla Public License 2.0; its source is at <a href=\"https://github.com/soc/option-ext\">github.com/soc/option-ext</a>. <a href=\"https://mozilla.org/MPL/2.0/\">Read the licence</a>"),
    );
    about.add_legal_section(
        "webpki-root-certs",
        Some("The rustls project, from Mozilla's root certificates"),
        gtk::License::Custom,
        Some("Community Data License Agreement – Permissive 2.0. <a href=\"https://cdla.dev/permissive-2-0/\">Read the licence</a>"),
    );
    about.add_legal_section(
        "ONNX Runtime WebGPU plugin",
        Some("Microsoft Corporation · downloaded separately, with its third-party notices"),
        gtk::License::MitX11,
        None,
    );

    about.add_legal_section(
        "Camera profiles",
        Some("RawTherapee's DCP profiles, most by Maciej Dworak · downloaded separately"),
        gtk::License::Gpl30,
        None,
    );

    about.add_legal_section(
        "GeoNames places",
        Some("GeoNames"),
        gtk::License::Custom,
        Some("Creative Commons Attribution 4.0. <a href=\"https://creativecommons.org/licenses/by/4.0/\">Read the licence</a>"),
    );

    about.add_legal_section("libshumate", Some("The GNOME Project"), gtk::License::Lgpl21, None);
    about.add_legal_section(
        "OpenStreetMap",
        Some("OpenStreetMap contributors, as Protomaps builds it · downloaded separately"),
        gtk::License::Custom,
        Some("Open Database License (ODbL). <a href=\"https://www.openstreetmap.org/copyright\">Read about it</a>"),
    );

    for (name, description, _) in numa::io::models::MODELS {
        let author =
            numa::io::models::AUTHORS.iter().find(|(model, _)| *model == name).map_or("", |(_, author)| author);
        let (licence, terms) = match numa::io::models::licence(description) {
            "MIT" => (gtk::License::MitX11, None),
            numa::io::models::NONCOMMERCIAL => (
                gtk::License::Custom,
                Some("For non-commercial use only: its weights or their training data do not allow commercial use. See Model Licences."),
            ),
            numa::io::models::RESEARCH_DATA => (
                gtk::License::Apache20,
                Some("Its weights are Apache-2.0. They were trained on face datasets licensed for research only. See Model Licences."),
            ),
            _ => (gtk::License::Apache20, None),
        };
        about.add_legal_section(
            &format!("{name} model"),
            Some(&format!("{author} · downloaded separately")),
            licence,
            terms,
        );
    }
}

pub(super) fn debug_info(state: Option<&App>) -> String {
    let mut lines = vec![
        format!("Numa {}", crate::version()),
        format!("GTK {}.{}.{}", gtk::major_version(), gtk::minor_version(), gtk::micro_version()),
        format!("libadwaita {}.{}.{}", adw::major_version(), adw::minor_version(), adw::micro_version()),
        format!(
            "Renderer: {}",
            std::env::var("GSK_RENDERER").unwrap_or_else(|_| "default (GSK_RENDERER unset)".to_string())
        ),
        format!("AppImage: {}", std::env::var("APPIMAGE").unwrap_or_else(|_| "no".to_string())),
        String::new(),
        "Models:".to_string(),
    ];
    for (name, installed) in [
        ("Found masks (EfficientViT)", numa::render::segment::is_installed()),
        ("Click to select (SlimSAM)", numa::render::sam::is_installed()),
        ("Clean edges (BiRefNet)", numa::render::matte::is_installed()),
        ("Faces (YuNet)", numa::cull::faces::is_installed()),
        ("People (SFace)", numa::cull::people::is_installed()),
        ("Animals (PP-ResNet50)", numa::render::classify::is_installed()),
    ] {
        lines.push(format!("  {name}: {}", if installed { "installed" } else { "not installed" }));
    }

    if let Some(state) = state {
        if state.libraries.current.borrow().is_some() {
            lines.push(String::new());
            lines.push(format!("Library: {} photo(s)", state.grid.cards.borrow().len()));

            let mut cameras: Vec<String> = state
                .grid
                .cards
                .borrow()
                .values()
                .take(40)
                .filter_map(|photo| numa::io::raw::summary(&photo.path)?.camera)
                .collect();
            cameras.sort();
            cameras.dedup();
            lines.push(format!(
                "Cameras (sampled): {}",
                if cameras.is_empty() { "none read".to_string() } else { cameras.join(", ") }
            ));
        }
    }

    lines.push(String::new());
    lines.push("Logs go to the terminal Numa was started from. For more, start it with".to_string());
    lines.push("RUST_LOG=numa=debug and include that output.".to_string());
    lines.join("\n")
}

fn search_in_bar(state: &App) -> gtk::ToggleButton {
    let search = words::search_button(state);

    let shown = glib::clone!(
        #[weak]
        search,
        #[weak(rename_to = loupe)]
        state.loupe.reveal,
        #[weak(rename_to = compare)]
        state.compare.reveal,
        #[weak(rename_to = bar)]
        state.libraries.words.bar,
        #[weak(rename_to = welcome)]
        state.grid.welcome,

        move || search.set_visible(
            !loupe.reveals_child() && !compare.reveals_child() && !bar.reveals_child() && !welcome.get_visible()
        )
    );
    shown();
    let again = shown.clone();
    state.loupe.reveal.connect_reveal_child_notify(move |_| again());
    let again = shown.clone();
    state.compare.reveal.connect_reveal_child_notify(move |_| again());
    let again = shown.clone();
    state.grid.welcome.connect_visible_notify(move |_| again());
    state.libraries.words.bar.connect_reveal_child_notify(move |_| shown());
    search
}
