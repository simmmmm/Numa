use super::*;

fn file_drop(state: &App) -> gtk::DropTarget {
    let drop = gtk::DropTarget::new(gtk::gdk::FileList::static_type(), gtk::gdk::DragAction::COPY);
    drop.connect_drop(glib::clone!(
        #[strong]
        state,
        move |_, value, _, _| {
            let Ok(files) = value.get::<gtk::gdk::FileList>() else { return false };
            let dropped: Vec<PathBuf> = files.files().iter().filter_map(|file| file.path()).collect();
            let Some(library) = state.libraries.current.borrow().clone() else { return false };
            if dropped.is_empty() {
                return false;
            }

            if state.libraries.filter.borrow().spans_libraries() {
                state.toast("Pick a folder to copy these into");
                return false;
            }
            copy_into_library(&state, library, dropped);
            true
        }
    ));
    drop
}

fn with_live_view(state: &App, page: &gtk::Box, over: &gtk::Overlay, cover: impl Fn() + 'static) {
    let beside = beside_live_view(state, over);
    beside.connect_visible_child_name_notify(move |_| cover());
    state.grid.welcome.bind_property("visible", &beside, "visible").invert_boolean().sync_create().build();
    page.append(&beside);
}

pub(super) fn build_library_page(state: &App, window: &adw::ApplicationWindow) -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);

    words::build_search_bar(state);
    words::install_search_action(state, window);
    install_place_back(state, window);
    let head = head_in_bar(state, window);
    let bar = build_filter_bar(state, window);

    state.grid.welcome.bind_property("visible", &bar, "visible").invert_boolean().sync_create().build();
    page.append(&bar);

    page.append(&head_strip::build(state, window));

    let offer = &state.grid.extras_banner;
    offer.bind_property("revealed", &state.grid.update_banner, "visible").invert_boolean().sync_create().build();

    let cover = Rc::new(glib::clone!(
        #[strong]
        state,
        #[weak]
        bar,
        #[weak]
        head,
        move || {

            let choosing = state.loupe.reveal.reveals_child() || state.compare.reveal.reveals_child() || live_showing();
            bar.set_reveal_child(!choosing);
            head.set_visible(!choosing && !state.grid.welcome.is_visible());
            head_strip::follow(&state);

            state.grid.header_end.set_visible(!choosing && !state.grid.welcome.is_visible());
        }
    ));
    let again = cover.clone();
    state.loupe.reveal.connect_reveal_child_notify(move |_| again());
    let live_cover = cover.clone();
    state.compare.reveal.connect_reveal_child_notify(move |_| cover());
    page.append(&state.grid.offline);

    state.grid.offline.set_button_label(Some("Find Folder\u{2026}"));
    state.grid.offline.connect_button_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            let Some(library) = state.libraries.current.borrow().clone() else { return };
            let Some(window) = state.stack.root().and_downcast::<adw::ApplicationWindow>() else { return };
            find_library_folder(&state, &window, &library, || {});
        }
    ));

    state.grid.clock_offer.set_transition_type(gtk::RevealerTransitionType::SlideDown);
    state.grid.clock_offer.set_transition_duration(200);
    page.append(&state.grid.clock_offer);

    page.append(&sidecars::offer_place(state));

    state.grid.empty.set_vexpand(true);
    page.append(&state.grid.empty);

    let welcome = state.grid.welcome.clone();
    welcome.set_vexpand(true);
    welcome.set_visible(false);
    no_libraries_yet(state, &welcome);
    page.append(&welcome);

    let scroller = build_grid_scroller(state);

    page.add_controller(file_drop(state));

    let over = gtk::Overlay::new();

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.append(&scroller);
    row.append(&state.grid.scrubber.area);
    over.set_child(Some(&row));
    over.add_overlay(&state.grid.scrubber.pill);
    scrubber::install(state);
    over.add_overlay(&build_loupe(state));

    over.add_overlay(&build_compare(state));
    nothing_under_covers(state, &row);

    let bar = cullbar::build(state);
    bar.add_css_class("floating-bar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    bar.set_margin_bottom(16);
    over.add_overlay(&bar);
    compare::clear_of(state, &bar);

    state.grid.welcome.bind_property("visible", &over, "visible").invert_boolean().sync_create().build();

    with_live_view(state, &page, &over, move || live_cover());

    let loupe_keys = gtk::EventControllerKey::new();
    loupe_keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    loupe_keys.connect_key_pressed(glib::clone!(
        #[strong]
        state,
        move |_, key, _, modifiers| loupe_key(&state, key, modifiers)
    ));
    window.add_controller(loupe_keys);

    let compare_keys = gtk::EventControllerKey::new();
    compare_keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    compare_keys.connect_key_pressed(glib::clone!(
        #[strong]
        state,
        move |_, key, _, _| compare_key(&state, key)
    ));
    window.add_controller(compare_keys);

    state.grid.wall.connect_card_activated(glib::clone!(
        #[strong]
        state,
        move |_, index| {
            if let Some(id) = id_at(&state, index) {
                open_photo(&state, id);
            }
        }
    ));
    install_photo_menu(state, window);

    page
}

fn nothing_under_covers(state: &App, row: &gtk::Box) {
    let covers = [state.loupe.reveal.clone(), state.compare.reveal.clone()];
    for reveal in &covers {
        let update = glib::clone!(
            #[weak]
            row,
            #[strong]
            covers,
            move |_: &gtk::Revealer| {
                let covered = covers.iter().any(|reveal| reveal.reveals_child() && reveal.is_child_revealed());
                row.set_opacity(if covered { 0.0 } else { 1.0 });
            }
        );
        reveal.connect_child_revealed_notify(update.clone());
        reveal.connect_reveal_child_notify(update);
    }
}

#[derive(Clone)]
pub(super) struct Head {
    pub(super) back: gtk::Button,
    title: gtk::Label,
    caption: gtk::Label,

    tokens: gtk::Label,

    kinds: gtk::Box,

    plain: gtk::Box,
    other: gtk::Box,
    rename: gtk::Button,
    files: gtk::Button,
    tidy: gtk::Button,

    sync: gtk::Button,
    synced: gtk::MenuButton,

    pencil: gtk::Button,
    edit: gtk::Entry,
    titles_stack: gtk::Stack,
    editing: Rc<Cell<bool>>,

    owner: Rc<Cell<&'static str>>,
}

impl Head {
    pub(super) fn new() -> Self {
        let back = gtk::Button::from_icon_name("go-previous-symbolic");
        back.set_tooltip_text(Some("Back"));
        back.set_visible(false);
        back.add_css_class("flat");
        back.set_valign(gtk::Align::Center);
        let title = gtk::Label::new(None);
        title.set_xalign(0.0);
        title.add_css_class("heading");
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let caption = gtk::Label::new(None);
        caption.set_xalign(0.0);
        caption.add_css_class("caption");
        caption.add_css_class("dim-label");
        caption.add_css_class("numeric");
        let tokens = gtk::Label::new(None);
        tokens.set_xalign(0.0);
        tokens.add_css_class("section-header");
        tokens.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let item = |label: &str| {
            let button = gtk::Button::with_label(label);
            button.add_css_class("flat");
            if let Some(child) = button.child().and_downcast::<gtk::Label>() {
                child.set_xalign(0.0);
            }
            button
        };
        let rename = item("Rename…");
        let files = item("Show in Files");
        let tidy = item("Tidy Up");
        tidy.set_tooltip_text(Some("Copies, runs of the same frame and photographs past use, in this folder"));
        let kinds = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (plain, other) =
            (gtk::Box::new(gtk::Orientation::Vertical, 0), gtk::Box::new(gtk::Orientation::Vertical, 0));
        let sync = gtk::Button::with_label("Sync on This Computer");
        sync.add_css_class("flat");
        sync.add_css_class("head-sync");
        sync.set_valign(gtk::Align::Center);
        sync.set_tooltip_text(Some(
            "Bring every original of this folder to this computer, and keep it in step with Numa Home",
        ));
        let synced = gtk::MenuButton::new();
        synced.add_css_class("flat");
        synced.add_css_class("head-sync");
        synced.set_always_show_arrow(false);
        synced.set_valign(gtk::Align::Center);
        synced
            .set_tooltip_text(Some("Every original of this folder is on this computer too, and changes go both ways"));
        let stopping = gio::Menu::new();
        stopping.append(Some("Stop Syncing…"), Some("win.home-stop-sync"));
        synced.set_menu_model(Some(&stopping));
        let pencil = gtk::Button::from_icon_name("document-edit-symbolic");
        pencil.add_css_class("flat");
        pencil.add_css_class("circular");

        pencil.add_css_class("head-small");
        pencil.set_valign(gtk::Align::Center);
        pencil.set_opacity(0.0);
        pencil.set_tooltip_text(Some("Rename"));
        let edit = gtk::Entry::new();
        edit.add_css_class("heading");
        edit.set_valign(gtk::Align::Center);
        let titles_stack = gtk::Stack::new();
        titles_stack.set_halign(gtk::Align::Start);

        titles_stack.set_vhomogeneous(false);
        let editing = Rc::new(Cell::new(false));
        Self {
            back,
            title,
            caption,
            tokens,
            kinds,
            plain,
            other,
            rename,
            files,
            tidy,
            sync,
            synced,
            pencil,
            edit,
            titles_stack,
            editing,
            owner: Rc::new(Cell::new("libraries")),
        }
    }
}

fn build_head(state: &App, window: &adw::ApplicationWindow) -> gtk::Box {
    let head = &state.libraries.head;

    head.back.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            go_back_to(&state, state.libraries.head.owner.get());
            scroll_back(&state);
        }
    ));

    head.titles_stack.add_named(&head.title, Some("title"));
    head.titles_stack.add_named(&head.edit, Some("edit"));
    head.titles_stack.set_visible_child_name("title");
    let name_line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    name_line.append(&head.titles_stack);
    name_line.append(&head.pencil);
    let hover = gtk::EventControllerMotion::new();
    hover.connect_enter(glib::clone!(
        #[weak(rename_to = pencil)]
        head.pencil,
        move |_, _, _| pencil.set_opacity(1.0)
    ));
    hover.connect_leave(glib::clone!(
        #[weak(rename_to = pencil)]
        head.pencil,
        move |_| pencil.set_opacity(0.0)
    ));
    name_line.add_controller(hover);
    let twice = gtk::GestureClick::new();
    twice.connect_pressed(glib::clone!(
        #[strong]
        state,
        move |_, presses, _, _| {
            if presses == 2 {
                start_rename(&state);
            }
        }
    ));
    head.title.add_controller(twice);
    head.pencil.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| start_rename(&state)
    ));
    head.edit.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_| finish_rename(&state, true)
    ));
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        state,
        move |_, key, _, _| match key {
            gtk::gdk::Key::Escape => {
                finish_rename(&state, false);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    ));
    head.edit.add_controller(keys);
    let leaving = gtk::EventControllerFocus::new();
    leaving.connect_leave(glib::clone!(
        #[strong]
        state,
        move |_| finish_rename(&state, true)
    ));
    head.edit.add_controller(leaving);

    let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
    titles.set_hexpand(true);
    titles.set_valign(gtk::Align::Center);
    titles.append(&name_line);
    head.caption.set_ellipsize(gtk::pango::EllipsizeMode::End);
    head.caption.set_xalign(0.0);
    titles.append(&head.caption);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("place-head");
    row.set_hexpand(true);
    row.append(&titles);
    head.sync.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            if let Place::Library(library) = current_place(&state) {
                home_pair::run(&state, &library);
            }
        }
    ));

    state.grid.header_end.prepend(&head.synced);
    state.grid.header_end.prepend(&head.sync);
    head.tidy.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            if let Place::Library(library) = current_place(&state) {
                tidy::show_library(&state, library.id);
            }
        }
    ));
    head.rename.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| start_rename(&state)
    ));
    head.files.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            if let Place::Library(library) = current_place(&state) {
                gtk::FileLauncher::new(Some(&gio::File::for_path(&library.path))).launch(
                    state.stack.root().and_downcast::<gtk::Window>().as_ref(),
                    None::<&gio::Cancellable>,
                    |result| {
                        if let Err(err) = result {
                            log::warn!("could not open the folder: {err}");
                        }
                    },
                );
            }
        }
    ));
    place_entries(state, window);
    cullbar::keep_focus(row.upcast_ref());
    row
}

fn place_entries(state: &App, window: &adw::ApplicationWindow) {
    let head = &state.libraries.head;
    let entry = |name: &str, shown: &gtk::Widget, press: Box<dyn Fn()>| {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| press());

        let on: fn() -> bool = match name {
            "place-make-trip" => numa::io::pages::trips_shown,
            "place-client-picks" => numa::io::pages::proofs_shown,
            _ => || true,
        };
        shown
            .bind_property("visible", &action, "enabled")
            .transform_to(move |_, visible: bool| Some(visible && on()))
            .sync_create()
            .build();
        window.add_action(&action);
    };
    for (name, button) in [("place-tidy", &head.tidy), ("place-rename", &head.rename), ("place-files", &head.files)] {
        let pressed = button.clone();
        entry(name, button.upcast_ref(), Box::new(move || pressed.emit_clicked()));
    }

    let to = |action: &'static str| {
        let window = window.clone();
        Box::new(move || {
            let _ = WidgetExt::activate_action(&window, action, None);
        }) as Box<dyn Fn()>
    };
    for (name, action) in [
        ("place-add-chapter", "album.add-chapter"),
        ("place-export", "album.export"),
        ("place-client-picks", "album.client-picks"),
    ] {
        entry(name, head.kinds.upcast_ref(), to(action));
    }
    for (name, action) in [("place-make-trip", "album.make-trip"), ("place-make-wedding", "album.make-wedding")] {
        entry(name, head.plain.upcast_ref(), to(action));
    }
    entry("place-make-album", head.other.upcast_ref(), to("album.make-album"));
}

fn start_rename(state: &App) {
    let head = &state.libraries.head;
    let Place::Library(library) = current_place(state) else { return };
    if head.editing.get() || home_sync::is_home(state, library.id) {
        return;
    }
    head.editing.set(true);
    head.edit.set_text(&library.label());
    head.titles_stack.set_visible_child_name("edit");
    head.edit.grab_focus();
    head.edit.select_region(0, -1);
}

fn finish_rename(state: &App, save: bool) {
    let head = &state.libraries.head;
    if !head.editing.replace(false) {
        return;
    }
    head.titles_stack.set_visible_child_name("title");
    let name = head.edit.text().trim().to_string();
    let Place::Library(library) = current_place(state) else { return };
    if save && !name.is_empty() && name != library.label() {
        library_bar::rename_now(state, &library, &name);
    }
}

pub(super) fn install_place_back(state: &App, window: &adw::ApplicationWindow) {
    let follow = glib::clone!(
        #[strong]
        state,
        move || show_back(&state)
    );
    let follow = Rc::new(follow);
    let again = follow.clone();
    state.stack.connect_visible_child_name_notify(move |_| again());
    let again = follow.clone();
    state.loupe.reveal.connect_reveal_child_notify(move |_| again());
    state.compare.reveal.connect_reveal_child_notify(move |_| follow());
    let action = gio::SimpleAction::new("place-back", None);
    action.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| {
            if state.libraries.head.back.is_visible() {
                state.libraries.head.back.emit_clicked();
            }
        }
    ));
    window.add_action(&action);
    if let Some(app) = window.application() {
        app.set_accels_for_action("win.place-back", &["<alt>Left"]);
    }
}

pub(super) fn way_back(state: &App, place: &Place) -> (&'static str, &'static str) {
    match place {
        Place::Everywhere => ("", ""),
        Place::Library(library) if from_home() || home_sync::home_only(state, library.id) => ("home", home::NUMA_HOME),
        Place::Library(_) => ("libraries", "Folders"),
        Place::Album(_) => ("albums", "Albums"),
        Place::Person(_) => ("people", "People"),
    }
}

pub(super) fn go_back_to(state: &App, owner: &str) {
    match owner {
        "albums" => show_albums(state),
        "home" => show_home(state),
        "people" => show_people(state),
        "today" => today::show(state),
        "places" => places_page::show(state),
        _ => show_folders(state),
    }
}

fn show_back(state: &App) {
    let page = state.stack.visible_child_name();
    let covered = state.loupe.reveal.reveals_child() || state.compare.reveal.reveals_child();
    let over = matches!(page.as_deref(), Some("library" | "album"));
    state.libraries.head.back.set_visible(over && !covered && !state.libraries.head.owner.get().is_empty());
}

pub(super) fn show_head(state: &App) {
    let head = &state.libraries.head;
    let place = current_place(state);
    let read = places::row(state, &place);
    head.title.set_label(&places::name_of(state, &place));
    let searched = filter::searched(state);
    let caption = match places::period(read.first, read.last) {
        _ if searched.is_some() => places::photos(state.grid.wall.len()),
        Some(period) => format!("{period} \u{b7} {}", places::photos(read.count as usize)),
        None => places::photos(read.count as usize),
    };

    let library = match (&place, searched.is_some()) {
        (Place::Library(library), false) => Some(library),
        _ => None,
    };
    head_strip::show(state, library);

    let synced = match &place {
        Place::Library(library) if searched.is_none() => {
            home_sync::sync_said(state, library.id).map(|said| (library.id, said))
        }
        _ => None,
    };
    match synced {
        Some((id, said)) => {
            head.caption.set_label(&format!("{caption} \u{b7} {said}"));
            home_sync::follow_caption(id, &head.caption, &format!("{caption} \u{b7} "));
        }
        None => head.caption.set_label(&caption),
    }
    head.tokens.set_visible(searched.is_some());
    head.tokens.set_label(&searched.clone().unwrap_or_default().to_uppercase());
    let owner = opener();
    head.owner.set(owner);
    show_back(state);

    let kinds = matches!(&place, Place::Album(key) if !album_page::has_page(state, key));
    head.kinds.set_visible(kinds);
    let plain = kinds
        && matches!(&place, Place::Album(key) if state.catalog.album_kind_shown(key).is_ok_and(|kind| kind == numa::io::catalog::AlbumKind::Album));
    head.plain.set_visible(plain);
    head.other.set_visible(kinds && !plain);

    head.kinds.notify("visible");
    head.plain.notify("visible");
    let here = matches!(&place, Place::Library(library) if !home_sync::is_home(state, library.id));
    head.tidy.set_visible(here);
    head.rename.set_visible(here);
    head.pencil.set_visible(here);

    head.editing.set(false);
    head.titles_stack.set_visible_child_name("title");

    let home = match &place {
        Place::Library(library) if searched.is_none() && home_sync::is_home(state, library.id) => Some(library),
        _ => None,
    };
    head.sync.set_visible(home.is_some_and(|library| home_pair::commands(state, library).here));
    let synced = home.filter(|library| home_sync::is_synced(state, library.id));
    if let Some(library) = synced {
        home_sync::follow_bar(library.id, &head.synced);
    }
    head.synced.set_visible(synced.is_some());
    let on_disk = matches!(&place, Place::Library(library) if !home_sync::is_home(state, library.id));
    head.files.set_visible(on_disk);

    head.tokens.set_visible(false);
}

pub(super) fn mark_texture() -> Option<gtk::gdk::Texture> {
    let image: &'static [u8] = match adw::StyleManager::default().is_dark() {
        true => include_bytes!("../../../data/branding/mark.png"),
        false => include_bytes!("../../../data/branding/icon-light@2x.png"),
    };
    gtk::gdk::Texture::from_bytes(&glib::Bytes::from_static(image)).ok()
}

fn head_in_bar(state: &App, window: &adw::ApplicationWindow) -> gtk::Box {
    let head = build_head(state, window);
    state.grid.welcome.bind_property("visible", &head, "visible").invert_boolean().sync_create().build();
    state.libraries.head_slot.append(&head);

    let named = adw::WindowTitle::new("Photos", "");
    named.set_halign(gtk::Align::Start);
    state.grid.welcome.bind_property("visible", &named, "visible").sync_create().build();
    state.libraries.head_slot.append(&named);
    head
}

pub(super) fn show_no_libraries(state: &App, column: &gtk::Box) {
    column.set_margin_top(0);
    column.set_margin_bottom(0);
    column.set_margin_start(0);
    column.set_margin_end(0);
    let empty = super::kit::empty_page(numa::io::pages::Page::NoFolders, |_| {});
    no_libraries_yet(state, &empty);
    column.append(&empty);
}

pub(super) fn no_libraries_yet(state: &App, page: &adw::StatusPage) {
    let state = state.clone();
    fill_empty(page, numa::io::pages::Page::NoFolders, move |action| {
        let Some(window) = state.stack.root().and_downcast::<adw::ApplicationWindow>() else { return };
        match action {
            numa::io::pages::Action::ImportFromCard => import_dialog(&state, &window, None),
            _ => add_library_dialog(&state, &window),
        }
    });
}

fn build_grid_scroller(state: &App) -> gtk::ScrolledWindow {

    state.grid.wall.add_css_class("photo-rows");

    state.grid.wall.connect_selection_changed(|wall| {
        if wall.choosing() {
            wall.add_css_class("choosing");
        } else {
            wall.remove_css_class("choosing");
        }
    });

    state.grid.wall.set_factory(
        glib::clone!(
            #[strong]
            state,
            move || make_card(&state)
        ),
        glib::clone!(
            #[strong]
            state,
            move |card, index| bind_card(&state, card, index)
        ),
    );

    let scroller = state.grid.scroller.clone();
    scroller.add_css_class("numa-content");
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);

    scroller.set_child(Some(&state.grid.wall));

    let adjustment = scroller.vadjustment();
    adjustment.connect_value_changed(glib::clone!(
        #[strong]
        state,
        move |_| schedule_thumbnails(&state)
    ));
    adjustment.connect_changed(glib::clone!(
        #[strong]
        state,
        move |_| schedule_thumbnails(&state)
    ));
    scroller.connect_map(glib::clone!(
        #[strong]
        state,
        move |_| schedule_thumbnails(&state)
    ));
    time_scrolling(&scroller, &adjustment, "grid");
    scroller
}

const OFF_UNTIL_USED: [&str; 2] = ["photo-paste", "photo-paste-choose"];

pub(super) fn debug_assert_missing_actions(menu: &gio::Menu, window: &adw::ApplicationWindow) {
    fn walk(model: &gio::MenuModel, into: &mut Vec<String>) {
        for index in 0..model.n_items() {
            if let Some(action) = model
                .item_attribute_value(index, gio::MENU_ATTRIBUTE_ACTION, None)
                .and_then(|value| value.get::<String>())
            {
                into.push(action);
            }
            for link in [gio::MENU_LINK_SECTION, gio::MENU_LINK_SUBMENU] {
                if let Some(child) = model.item_link(index, link) {
                    walk(&child, into);
                }
            }
        }
    }

    let mut named = Vec::new();
    walk(menu.upcast_ref::<gio::MenuModel>(), &mut named);
    for action in named {
        let Some(bare) = action.strip_prefix("win.") else { continue };
        if !window.has_action(bare) {
            log::error!("menu entry points at win.{bare}, which is not a registered action");
        } else if !window.is_action_enabled(bare) && !OFF_UNTIL_USED.contains(&bare) {

            log::error!("menu entry win.{bare} exists but is disabled");
        }
    }
}

pub(super) fn install_photo_menu(state: &App, window: &adw::ApplicationWindow) {
    let menu = photo_menu(state);
    let (edit, rate, flag, delete_photos) = photo_actions(state, window);
    install_canvas_and_mask_actions(state, window);

    let label = gio::SimpleAction::new("photo-label", Some(&String::static_variant_type()));
    label.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, which| {
            let label = Label::from_name(&which.and_then(|value| value.get::<String>()).unwrap_or_default());
            let ids = match state.stack.visible_child_name().as_deref() == Some("editor") {
                true => audit::open_id(&state).into_iter().collect(),
                false => selected_ids(&state),
            };
            let action = match label {
                Label::None => Action::Label(Label::None),
                _ => toggled(&state, &ids, Action::Label(label)),
            };
            rate_here(&state, action);
            refresh_loupe_bar(&state);
        }
    ));
    window.add_action(&label);

    let export = gio::SimpleAction::new("photo-export", None);
    export.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| export_selection(&state, &window)
    ));
    window.add_action(&export);

    let copy = gio::SimpleAction::new("photo-copy", None);
    copy.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| copy_from_selection(&state)
    ));
    window.add_action(&copy);

    for (paste, ask) in state.copy_paste.paste.iter().zip([false, true]) {
        paste.connect_activate(glib::clone!(
            #[strong]
            state,
            #[weak]
            window,
            move |_, _| paste_settings(&state, &window, ask)
        ));
        window.add_action(paste);
    }

    for action in [&edit, &rate, &flag, &delete_photos] {
        window.add_action(action);
    }
    install_preset_actions(state, window);
    install_client_actions(state, window);
    from_apps::install(state, window);
    install_copy_action(state, window);
    adjust_time::install(state, window);
    cullbar::install(state, window);

    debug_assert_missing_actions(&menu, window);

    install_photo_menu_popover(state, menu);
}

pub(super) fn photo_menu_model(state: &App) -> gio::Menu {
    photo_menu(state)
}

fn photo_menu(state: &App) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append(Some("Edit"), Some("win.photo-edit"));

    menu.append_section(None, &menu_marks::section());

    menu.append_section(None, &menu_marks::copy_section());

    let groups = gio::Menu::new();
    groups.append_submenu(Some("Edits"), &cullbar::edits_menu(state));
    groups.append_submenu(Some("Organise"), &cullbar::organise_menu());
    menu.append_section(None, &groups);
    let export = gio::Menu::new();
    export.append(Some("Export…"), Some("win.photo-export"));
    menu.append_section(None, &export);

    let destructive = gio::Menu::new();
    destructive.append(Some("Move to Trash…"), Some("win.photo-delete"));
    menu.append_section(None, &destructive);
    menu
}

fn photo_actions(
    state: &App,
    window: &adw::ApplicationWindow,
) -> (gio::SimpleAction, gio::SimpleAction, gio::SimpleAction, gio::SimpleAction) {

    let edit = gio::SimpleAction::new("photo-edit", None);
    edit.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| {
            let Some(id) = selected_ids(&state).first().copied() else { return };
            open_photo(&state, id);
        }
    ));

    let rate = gio::SimpleAction::new("photo-rate", Some(&i32::static_variant_type()));
    rate.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, stars| {
            let stars = stars.and_then(|value| value.get::<i32>()).unwrap_or(0);
            rate_here(&state, Action::Rate(stars.clamp(0, 5) as u8));
        }
    ));

    let flag = gio::SimpleAction::new("photo-flag", Some(&String::static_variant_type()));
    flag.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, which| {
            let which = which.and_then(|value| value.get::<String>()).unwrap_or_default();
            let flag = match which.as_str() {
                "pick" => Flag::Picked,
                "reject" => Flag::Rejected,
                _ => Flag::None,
            };
            rate_here(&state, Action::Flag(flag));
        }
    ));

    let delete_photos = gio::SimpleAction::new("photo-delete", None);
    delete_photos.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| confirm_delete(&state, &window)
    ));
    (edit, rate, flag, delete_photos)
}

fn install_canvas_and_mask_actions(state: &App, window: &adw::ApplicationWindow) {

    let zoom_action = gio::SimpleAction::new("zoom", Some(&String::static_variant_type()));
    zoom_action.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, level| {
            let target = match level.and_then(|value| value.get::<String>()).as_deref() {
                Some("fit") | None => FIT_ZOOM,
                Some(percent) => match percent.parse::<f64>() {
                    Ok(percent) => percent / 100.0,
                    Err(_) => return,
                },
            };
            set_zoom(&state, target);
        }
    ));
    window.add_action(&zoom_action);

    let add_mask_action = gio::SimpleAction::new("add-mask", Some(&String::static_variant_type()));
    add_mask_action.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, kind| {
            let kind = match kind.and_then(|value| value.get::<String>()).as_deref() {
                Some("radial") => MaskKind::Radial,
                Some("brush") => MaskKind::Brush,
                Some("click") => MaskKind::Click,
                Some("colour-range") => MaskKind::ColourRange,
                Some("luminance-range") => MaskKind::LuminanceRange,
                _ => MaskKind::Linear,
            };
            add_mask(&state, kind);
        }
    ));
    window.add_action(&add_mask_action);

    let pick = gio::SimpleAction::new("pick-mask", Some(&i32::static_variant_type()));
    pick.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, index| {
            let index = index.and_then(|value| value.get::<i32>()).unwrap_or(-1);
            select_mask(&state, usize::try_from(index).ok());
        }
    ));
    window.add_action(&pick);

    let invert = gio::SimpleAction::new("invert-mask", None);
    invert.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| {
            let Some(index) = state.mask_overlay.selected_mask.get() else { return };
            let inverted = mask_at(&state, index).is_some_and(|mask| mask.inverted);
            set_mask_inverted(&state, index, !inverted);
        }
    ));
    window.add_action(&invert);

    for (name, hair) in [("refine-edge", false), ("refine-hair", true)] {
        let look = gio::SimpleAction::new(name, None);
        look.connect_activate(glib::clone!(
            #[strong]
            state,
            move |_, _| {
                let Some(index) = state.mask_overlay.selected_mask.get() else { return };
                match hair {
                    true => trace_hair(&state, index),
                    false => refine_mask_edge(&state, index),
                }
            }
        ));
        window.add_action(&look);
    }

    let duplicate = gio::SimpleAction::new("duplicate-mask", None);
    duplicate.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| {
            let Some(index) = state.mask_overlay.selected_mask.get() else { return };
            duplicate_mask(&state, index);
        }
    ));
    window.add_action(&duplicate);

    let delete_mask = gio::SimpleAction::new("delete-mask", None);
    delete_mask.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| {
            let Some(index) = state.mask_overlay.selected_mask.get() else { return };
            remove_mask(&state, index);
        }
    ));
    window.add_action(&delete_mask);
}

fn install_photo_menu_popover(state: &App, menu: gio::Menu) {

    let rows_popover = gtk::PopoverMenu::from_model(Some(&menu));
    rows_popover.set_parent(&state.grid.wall);
    rows_popover.set_has_arrow(false);
    rows_popover.set_halign(gtk::Align::Start);
    let marks = menu_marks::build(state, &rows_popover);
    menu_marks::copy_row(state, &rows_popover);
    let open_at = Rc::new(glib::clone!(
        #[strong]
        state,
        #[weak]
        rows_popover,
        move |x: f64, y: f64| {

            state.export.copy.set_enabled(state.grid.wall.chosen() == 1);
            marks.paint(&state);

            hush_card_tooltips(&state, true);
            rows_popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            rows_popover.popup();
        }
    ));
    right_click(
        &state.grid.wall,
        glib::clone!(
            #[strong]
            state,
            #[strong]
            open_at,
            move |x, y| {
                let Some(index) = state.grid.wall.index_at_point(x, y) else { return };
                if !state.grid.wall.is_selected(index) {
                    state.grid.wall.select_only(index);
                }
                open_at(x, y);
            }
        ),
    );
    pass_right_clicks(&rows_popover);

    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Menu|<Shift>F10"),
        Some(gtk::CallbackAction::new(glib::clone!(
            #[strong]
            state,
            #[strong]
            open_at,
            move |_, _| {
                let wall = &state.grid.wall;
                let Some(card) = wall.selected().first().and_then(|index| wall.card(*index)) else {
                    return glib::Propagation::Proceed;
                };
                let Some(bounds) = card.compute_bounds(wall) else { return glib::Propagation::Proceed };
                open_at(f64::from(bounds.x() + 12.0), f64::from(bounds.y() + 12.0));
                glib::Propagation::Stop
            }
        ))),
    ));
    state.grid.wall.add_controller(keys);

    let copy = state.export.copy.clone();
    rows_popover.connect_closed(glib::clone!(
        #[strong]
        state,
        move |_| {
            copy.set_enabled(true);
            hush_card_tooltips(&state, false);
        }
    ));
}

fn hush_card_tooltips(state: &App, hush: bool) {
    let mut card = state.grid.wall.first_child();
    while let Some(widget) = card {
        if !widget.is::<gtk::Popover>() {
            widget.set_has_tooltip(!hush);
        }
        card = widget.next_sibling();
    }
}

pub(super) fn selected_ids(state: &App) -> Vec<i64> {
    let lazy = state.grid.lazy.borrow();
    let shown = state.grid.wall.selected().into_iter().filter_map(|index| lazy.get(index).map(|card| card.id));
    shown.chain(state.grid.wall.held()).collect()
}

pub(super) fn confirm_delete(state: &App, window: &adw::ApplicationWindow) {
    let selected = selected_ids(state);
    if selected.is_empty() {
        state.toast("Select a photo first");
        return;
    }
    if refused_offline(state, selected.iter().copied(), "moving to the trash") {
        return;
    }

    let doomed: Vec<(i64, PathBuf)> = {
        let cards = state.grid.cards.borrow();
        selected.iter().filter_map(|id| cards.get(id).map(|photo| (*id, photo.path.clone()))).collect()
    };
    if doomed.is_empty() {
        return;
    }

    let title = match doomed.as_slice() {
        [(_, path)] => format!("Move {} to the trash?", path.file_name().unwrap_or_default().to_string_lossy()),
        many => format!("Move {} photographs to the trash?", many.len()),
    };

    let synced = doomed.iter().any(|(id, _)| home_sync::is_linked(state, numa::io::catalog::library_of(*id)));
    let dialog = adw::AlertDialog::new(
        Some(&title),
        Some(match synced {
            true => {
                "The file goes to your desktop's trash and Numa Home's to its own, where each can be put back. \
                     Put back on either side, it comes back on both, with its edits."
            }
            false => {
                "The file goes to your desktop's trash, where it can be put back. \
                      Its rating, flag and edits are forgotten here and those do not come back."
            }
        }),
    );
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("trash", "Move to Trash");
    dialog.set_response_appearance("trash", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let state = state.clone();
    dialog.connect_response(None, move |dialog, response| {
        dialog.close();
        if response != "trash" {
            return;
        }
        let (state, doomed) = (state.clone(), doomed.clone());
        glib::spawn_future_local(async move {

            let paths: Vec<PathBuf> = doomed.iter().map(|(_, path)| path.clone()).collect();
            let label = match paths.len() {
                1 => "Moving it to the trash…".to_string(),
                many => format!("Moving {many} photographs to the trash…"),
            };
            let Ok(results) = busy(&state, &label, move || {
                paths
                    .iter()
                    .map(|path| gio::File::for_path(path).trash(gio::Cancellable::NONE).map_err(|err| err.to_string()))
                    .collect::<Vec<_>>()
            })
            .await
            else {
                return;
            };

            let mut trashed = 0usize;
            let mut gone = Vec::new();
            let mut failures = Vec::new();

            for ((id, path), result) in doomed.iter().zip(results) {
                match result {
                    Ok(()) => {
                        if let Err(err) = state.catalog.remove_photo(*id) {
                            log::warn!("{}: {err}", path.display());
                        }
                        gone.push((*id, path.clone()));
                        trashed += 1;
                    }
                    Err(err) => failures.push(format!("{}: {err}", path.display())),
                }
            }

            home_sync::note_trashed(&state, &gone);
            reload_grid(&state);
            state.toast(&match failures.as_slice() {
                [] => format!("Moved {trashed} photo(s) to the trash"),
                [only] => format!("Could not delete — {only}"),
                many => format!("Moved {trashed}, could not delete {}", many.len()),
            });
            for failure in &failures {
                log::warn!("{failure}");
            }
        });
    });

    dialog.present(Some(window));
}
