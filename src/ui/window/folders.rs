use super::*;
use numa::io::home::same;

const SMALL_TILE: f32 = 56.0;

pub(super) fn build_page(column: &gtk::Box) -> gtk::ScrolledWindow {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.set_vexpand(true);
    page_margins(column);
    scroller.set_child(Some(column));
    scroller
}

pub(super) fn page_margins(column: &gtk::Box) {
    column.set_margin_top(4);
    column.set_margin_bottom(32);
    column.set_margin_start(24);
    column.set_margin_end(24);
}

pub(super) fn clear(column: &gtk::Box) {
    while let Some(child) = column.first_child() {
        column.remove(&child);
    }
}

pub(super) fn show_folders(state: &App) {
    let column = &state.libraries.shelves;
    clear(column);
    library_bar::forget_stacks();
    let libraries = state.libraries.all.borrow().clone();

    let here: Vec<Library> =
        libraries.iter().filter(|library| !home_sync::home_only(state, library.id)).cloned().collect();

    if libraries.is_empty() {
        show_no_libraries(state, column);
        state.stack.set_visible_child_name("libraries");
        return;
    }
    page_margins(column);

    same_photos::banners(state, column, true);
    let row = commands(&[("Add Folder…", "win.add-folder")]);
    row.append(&library_bar::select_toggle(state));
    row.append(&order_menu(state));
    column.append(&row);

    let cards: Vec<(Library, Option<numa::io::folder_card::Card>)> =
        here.iter().map(|library| (library.clone(), folder_card::kept(library.id))).collect();
    let card_of =
        |library: &Library| cards.iter().find(|(one, _)| one.id == library.id).and_then(|(_, card)| card.clone());
    match order(state) {
        Order::Folder => {

            let mut all: Vec<&Library> = here.iter().collect();
            all.sort_by_key(|library| {
                (
                    library.path.parent().map(|parent| parent.to_string_lossy().to_lowercase()),
                    library.label().to_lowercase(),
                )
            });
            for run in all.chunk_by(|one, other| one.path.parent() == other.path.parent()) {
                let parent = run[0]
                    .path
                    .parent()
                    .and_then(|parent| parent.file_name())
                    .map_or_else(|| "/".to_string(), |name| name.to_string_lossy().to_string());
                column.append(&card_shelf(state, Some(&parent), run, &card_of, None));
            }
        }
        Order::Name => {
            let mut all: Vec<&Library> = here.iter().collect();
            all.sort_by_key(|library| library.label().to_lowercase());
            column.append(&card_shelf(state, None, &all, &card_of, None));
        }
        Order::Newest => {

            let mut all: Vec<(Option<i64>, Option<i64>, &Library)> = here
                .iter()
                .map(|library| card_of(library).map_or((None, None, library), |card| (card.last, card.year(), library)))
                .collect();
            all.sort_by_key(|(last, ..)| (last.is_none(), std::cmp::Reverse(*last)));
            for chunk in all.chunk_by(|one, other| one.1 == other.1) {
                let group = chunk[0].1;
                let run: Vec<&Library> = chunk.iter().map(|(.., library)| *library).collect();
                let heading = group.map_or_else(|| "No Date".to_string(), |year| year.to_string());
                column.append(&card_shelf(state, Some(&heading), &run, &card_of, group));
            }
        }
    }
    state.stack.set_visible_child_name("libraries");
    folder_card::refresh(state, here.clone());
}

#[derive(Clone, Copy, PartialEq)]
enum Order {

    Newest,

    Folder,
    Name,
}

const ORDERS: [(Order, &str, &str); 3] =
    [(Order::Newest, "newest", "Newest Taken"), (Order::Folder, "folder", "Folder"), (Order::Name, "name", "Name")];
const ORDER_KEY: &str = "folders-order";

fn order(state: &App) -> Order {
    let kept = state.catalog.setting(ORDER_KEY);
    ORDERS.iter().find(|(_, key, _)| Some(*key) == kept.as_deref()).map_or(Order::Newest, |(order, ..)| *order)
}

fn order_menu(state: &App) -> gtk::DropDown {
    let names: Vec<&str> = ORDERS.iter().map(|(.., name)| *name).collect();
    let menu = gtk::DropDown::from_strings(&names);
    menu.set_tooltip_text(Some("Order of the folders"));
    menu.set_selected(ORDERS.iter().position(|(order, ..)| *order == self::order(state)).unwrap_or(0) as u32);
    menu.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        move |menu| {
            let Some((_, key, _)) = ORDERS.get(menu.selected() as usize) else { return };
            let _ = state.catalog.set_setting(ORDER_KEY, key);
            let state = state.clone();
            glib::idle_add_local_once(move || show_folders(&state));
        }
    ));
    menu
}

fn card_shelf(
    state: &App,
    heading: Option<&str>,
    libraries: &[&Library],
    card_of: &dyn Fn(&Library) -> Option<numa::io::folder_card::Card>,
    year: Option<i64>,
) -> gtk::Box {
    let folders: Vec<gtk::Widget> =
        libraries.iter().map(|library| folder_card_button(state, library, card_of(library), year).upcast()).collect();
    shelf_of(heading, &folders)
}

fn folder_card_button(
    state: &App,
    library: &Library,
    card: Option<numa::io::folder_card::Card>,
    year: Option<i64>,
) -> gtk::Button {
    let (inside, photo) = folder_card::build(state, library, card, year);
    let offline = !library.path.exists();
    if offline {
        folder_card::not_connected(&photo);
        inside.add_css_class("folder-offline");
    }
    if home_sync::sync_said(state, library.id).is_some() {
        let syncing = gtk::Image::from_icon_name("view-refresh-symbolic");
        syncing.add_css_class("home-badge");
        syncing.add_css_class("sync-turning");
        syncing.set_tooltip_text(Some("Syncing"));
        syncing.set_halign(gtk::Align::End);
        syncing.set_valign(gtk::Align::End);
        home_sync::follow_mark(library.id, &syncing);
        photo.add_overlay(&syncing);
    }
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("folder-card");
    button.set_child(Some(&inside));
    if !home_sync::is_cache_only(library) {
        button.set_tooltip_text(Some(&library.path.to_string_lossy()));
    }
    library_menu(state, &button, library.clone(), home_sync::is_home(state, library.id), false);
    library_bar::choosable(library, &photo, &button);
    let library = library.clone();
    button.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |button| {
            if library_bar::chose(&state, library.id) {
                return;
            }
            if !library.path.exists() {
                if let Some(window) = button.root().and_downcast::<adw::ApplicationWindow>() {
                    let again = state.clone();
                    find_library_folder(&state, &window, &library, move || show_folders(&again));
                }
                return;
            }
            show_place(&state, Place::Library(library.clone()))
        }
    ));
    button
}

pub(super) fn show_home(state: &App) {
    let column = &state.libraries.home;
    clear(column);
    let mut at_home: Vec<&Library> = Vec::new();
    let libraries = state.libraries.all.borrow().clone();
    at_home.extend(libraries.iter().filter(|library| home_sync::is_linked(state, library.id)));
    places::in_order(state, &mut at_home);

    if !home::account(state).signed_in() {
        column.append(&home_offer(column));
    }
    same_photos::banners(state, column, false);
    if at_home.is_empty() && home::account(state).signed_in() {
        column.append(&empty_page(numa::io::pages::Page::HomeNoFolders, |_| {}));
    } else if !at_home.is_empty() {
        let places: Vec<Place> = at_home.into_iter().map(|library| Place::Library(library.clone())).collect();
        column.append(&shelf(state, None, &places, true));
    }
    state.stack.set_visible_child_name("home");
}

pub(super) fn show_albums(state: &App) {
    let column = &state.libraries.albums;
    clear(column);
    let albums: Vec<Place> =
        state.catalog.albums().unwrap_or_default().into_iter().map(|(key, _)| Place::Album(key)).collect();
    match albums.is_empty() {
        true => {
            let empty = empty_page(
                numa::io::pages::Page::Albums,
                glib::clone!(
                    #[weak]
                    column,
                    move |_| {
                        let _ = column.activate_action("win.new-album", None);
                    }
                ),
            );
            column.append(&empty);
        }
        false => {
            same_photos::banners(state, column, false);
            column.append(&commands(&[("New Album…", "win.new-album")]));
            column.append(&shelf(state, None, &albums, false));
        }
    }
    state.stack.set_visible_child_name("albums");
}

fn commands(entries: &[(&str, &str)]) -> gtk::Box {
    let row = chip_row();
    row.set_margin_bottom(16);
    for (label, action) in entries {
        let button = gtk::Button::with_label(label);
        button.set_action_name(Some(action));
        row.append(&button);
    }
    row
}

fn home_offer(column: &gtk::Box) -> adw::StatusPage {
    empty_page(
        numa::io::pages::Page::HomeNotSetUp,
        glib::clone!(
            #[weak]
            column,
            move |_| {
                let _ = column.activate_action("win.preferences-home", None);
            }
        ),
    )
}

pub(super) fn shelf(state: &App, heading: Option<&str>, places: &[Place], home: bool) -> gtk::Box {
    let folders: Vec<gtk::Widget> = places.iter().map(|place| folder(state, place, home).upcast()).collect();
    shelf_of(heading, &folders)
}

fn shelf_of(heading: Option<&str>, folders: &[gtk::Widget]) -> gtk::Box {
    let shelf = gtk::Box::new(gtk::Orientation::Vertical, 12);
    shelf.set_margin_bottom(24);

    if let Some(heading) = heading {
        let title = section_header(heading);
        title.set_margin_top(0);
        shelf.append(&title);
    }

    let flow = card_flow();
    for folder in folders {
        flow.append(folder);
    }
    shelf.append(&flow);
    shelf
}

pub(super) fn card_flow() -> gtk::FlowBox {
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_homogeneous(true);
    flow.set_halign(gtk::Align::Start);
    flow.set_column_spacing(0);
    flow.set_row_spacing(12);
    flow.set_min_children_per_line(1);
    flow.set_max_children_per_line(12);
    flow.add_css_class("folder-shelf");
    flow
}

pub(super) fn dry_run(
    libraries: &[(PathBuf, usize)],
    left_out: &Rc<RefCell<Vec<PathBuf>>>,
    changed: &Rc<dyn Fn()>,
) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let made: Vec<Library> =
        libraries.iter().map(|(path, _)| Library { id: 0, path: path.clone(), name: None }).collect();
    let count =
        |library: &Library| libraries.iter().find(|(path, _)| *path == library.path).map_or(0, |(_, count)| *count);
    let card = |library: &&Library| -> gtk::Widget {
        let inside = card(&[], &library.label(), &places::subtitle(count(library) as i64, None, None), SMALL_TILE);
        let tick = gtk::CheckButton::new();
        tick.set_active(!left_out.borrow().contains(&library.path));
        tick.set_halign(gtk::Align::Start);
        tick.set_valign(gtk::Align::Start);
        tick.set_tooltip_text(Some("Add this folder"));
        let (path, left_out, changed) = (library.path.clone(), left_out.clone(), changed.clone());
        tick.connect_toggled(move |tick| {
            left_out.borrow_mut().retain(|one| *one != path);
            if !tick.is_active() {
                left_out.borrow_mut().push(path.clone());
            }
            changed();
        });
        if let Some(stack) = inside.first_child().and_downcast::<gtk::Overlay>() {
            stack.add_overlay(&tick);
        }
        inside.upcast()
    };
    let (loose, grouped) = shelve_libraries(&made);
    if !loose.is_empty() {
        column.append(&shelf_of(None, &loose.iter().map(card).collect::<Vec<_>>()));
    }
    for (parent, run) in grouped {
        column.append(&shelf_of(Some(&parent), &run.iter().map(card).collect::<Vec<_>>()));
    }
    column.set_margin_top(12);
    column.set_margin_start(12);
    column.set_margin_end(12);
    column
}

fn card(covers: &[(PathBuf, i64, Option<String>)], name: &str, caption: &str, tile: f32) -> gtk::Box {
    let pictures: Vec<gtk::Picture> = covers
        .iter()
        .take(places::FAN_SIZE)
        .map(|cover| {
            let picture = gtk::Picture::new();
            picture.set_paintable(places::texture(cover, (tile * 2.0) as u32).as_ref());
            picture
        })
        .collect();
    let mosaic = folder_card::mosaic(&pictures, tile);
    if pictures.is_empty() {
        mosaic.add_css_class("folder-mosaic-empty");
    }
    let stack = gtk::Overlay::new();
    stack.set_halign(gtk::Align::Center);
    stack.set_child(Some(&mosaic));
    let title = gtk::Label::new(Some(name));
    title.add_css_class("heading");
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_max_width_chars(folder_card::NAME_CHARS);
    let under = gtk::Label::new(Some(caption));
    under.add_css_class("caption");
    under.add_css_class("dim-label");
    under.add_css_class("numeric");
    under.set_wrap(true);
    under.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    under.set_justify(gtk::Justification::Center);
    under.set_max_width_chars(folder_card::FACTS_CHARS);
    let inside = gtk::Box::new(gtk::Orientation::Vertical, 4);
    inside.set_size_request(tile.max(folder_card::TILE) as i32, -1);
    inside.append(&stack);
    inside.append(&title);
    inside.append(&under);
    inside
}

fn two_lines(caption: &str) -> String {
    const LINE: usize = folder_card::FACTS_CHARS as usize;
    match caption.rsplit_once(" \u{b7} ") {
        Some((facts, last)) if caption.chars().count() > LINE => format!("{facts}\n{last}"),
        _ => caption.to_string(),
    }
}

pub(super) fn home_page_caption(state: &App, library: &Library, subtitle: &str) -> String {
    let here = same::Origin::Here.words();
    let facts = [format!("{} \u{b7} ", home::NUMA_HOME), format!("{here} \u{b7} ")]
        .iter()
        .find_map(|prefix| subtitle.strip_prefix(prefix.as_str()))
        .unwrap_or(subtitle);
    match home_sync::home_only(state, library.id) {
        true => facts.to_string(),
        false => format!("{ON_THIS_COMPUTER} \u{b7} {facts}"),
    }
}

pub(super) const ON_THIS_COMPUTER: &str = "On This Computer";

fn folder_caption(
    state: &App,
    place: &Place,
    subtitle: &str,
    at_home: bool,
    on_home_page: bool,
    said: Option<&str>,
) -> String {
    let prefix = format!("{} \u{b7} ", home::NUMA_HOME);
    let mut caption = subtitle.strip_prefix(prefix.as_str()).filter(|_| at_home).unwrap_or(subtitle).to_string();
    if let (true, Place::Library(library)) = (on_home_page, place) {
        caption = home_page_caption(state, library, subtitle);
    }
    match said {
        Some(said) => format!("{caption}\n{said}"),
        None => two_lines(&caption),
    }
}

fn folder(state: &App, place: &Place, on_home_page: bool) -> gtk::Button {
    let read = places::row(state, place);

    let library_id = match place {
        Place::Library(library) => Some(library.id),
        _ => None,
    };
    let at_home = library_id.is_some_and(|id| home_sync::is_home(state, id));
    let linked = library_id.is_some_and(|id| home_sync::way_of(state, id).is_some());
    let said = library_id.and_then(|id| home_sync::sync_said(state, id));
    let caption = folder_caption(state, place, &read.subtitle, at_home, on_home_page, said.as_deref());
    let inside = card(&read.covers, &places::name_of(state, place), &caption, folder_card::TILE);
    let stack = inside.first_child().and_downcast::<gtk::Overlay>().expect("a card starts with its stack");
    let under = inside.last_child().and_downcast::<gtk::Label>().expect("a card ends with its caption");
    if linked {

        let marks = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        marks.set_halign(gtk::Align::End);
        marks.set_valign(gtk::Align::End);
        if said.is_some() {

            let syncing = gtk::Image::from_icon_name("view-refresh-symbolic");
            syncing.add_css_class("home-badge");
            syncing.add_css_class("sync-turning");
            syncing.set_tooltip_text(Some("Syncing"));
            home_sync::follow_mark(library_id.unwrap_or_default(), &syncing);
            marks.append(&syncing);
        }
        if !on_home_page {
            let house = gtk::Image::from_icon_name("go-home-symbolic");
            house.add_css_class("home-badge");
            house.set_tooltip_text(Some(home::NUMA_HOME));
            marks.append(&house);
        }
        stack.add_overlay(&marks);
    }
    if let (Some(id), Some(_)) = (library_id, &said) {
        home_sync::follow_caption(id, &under, &format!("{}\n", caption.split('\n').next().unwrap_or_default()));
    }

    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("folder-card");
    button.set_child(Some(&inside));
    button.set_tooltip_text(
        match place {

            Place::Library(library) if !home_sync::is_cache_only(library) => {
                Some(library.path.to_string_lossy().into_owned())
            }
            _ => None,
        }
        .as_deref(),
    );
    if let Place::Library(library) = place {
        library_menu(state, &button, library.clone(), at_home, on_home_page);

        if !on_home_page {
            library_bar::choosable(library, &stack, &button);
        }
    }
    let place = place.clone();
    button.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            if matches!(&place, Place::Library(library) if !on_home_page && library_bar::chose(&state, library.id)) {
                return;
            }
            match on_home_page {
                true => show_place_from_home(&state, place.clone()),
                false => show_place(&state, place.clone()),
            }
        }
    ));
    button
}

fn library_menu(state: &App, button: &gtk::Button, library: Library, at_home: bool, on_home_page: bool) {
    right_click(
        button,
        glib::clone!(
            #[strong]
            state,
            #[weak]
            button,
            move |x, y| {
                let model = gio::Menu::new();
                let actions = gio::SimpleActionGroup::new();
                let popover = gtk::PopoverMenu::from_model(Some(&model));

                if !library.path.exists() && !home_sync::is_cache_only(&library) {
                    model.append(Some("Find Folder\u{2026}"), Some("library.find"));
                    let find = gio::SimpleAction::new("find", None);
                    find.connect_activate(glib::clone!(
                        #[strong]
                        state,
                        #[strong]
                        library,
                        #[weak]
                        button,
                        move |_, _| {
                            let Some(window) = button.root().and_downcast::<adw::ApplicationWindow>() else { return };
                            let again = state.clone();
                            find_library_folder(&state, &window, &library, move || show_folders(&again));
                        }
                    ));
                    actions.add_action(&find);
                }
                if let Some(label) = home_pair::label(home_pair::commands(&state, &library)) {
                    model.append(Some(label), Some("library.sync"));
                    let sync = gio::SimpleAction::new("sync", None);
                    sync.connect_activate(glib::clone!(
                        #[strong]
                        state,
                        #[strong]
                        library,
                        #[weak]
                        popover,
                        move |_, _| {

                            popover.popdown();
                            let (state, library) = (state.clone(), library.clone());
                            glib::idle_add_local_once(move || home_pair::run(&state, &library));
                        }
                    ));
                    actions.add_action(&sync);
                }
                match at_home {
                    true => {}
                    false => {
                        model.append(Some("Remove from Numa…"), Some("library.remove"));
                        let remove = gio::SimpleAction::new("remove", None);
                        remove.connect_activate(glib::clone!(
                            #[strong]
                            state,
                            #[strong]
                            library,
                            #[weak]
                            button,
                            move |_, _| {
                                let Some(window) = button.root().and_downcast::<adw::ApplicationWindow>() else {
                                    return;
                                };
                                let count = state.catalog.photo_count(library.id).ok();
                                let again = glib::clone!(
                                    #[strong]
                                    state,
                                    move || match on_home_page {
                                        true => show_home(&state),
                                        false => show_folders(&state),
                                    }
                                );
                                confirm_remove_library(&state, &window, library.clone(), count, again);
                            }
                        ));
                        actions.add_action(&remove);
                    }
                }
                button.insert_action_group("library", Some(&actions));
                popover.set_parent(&button);
                popover.set_has_arrow(false);
                popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.connect_closed(|popover| {
                    let popover = popover.clone();
                    glib::idle_add_local_once(move || popover.unparent());
                });
                pass_right_clicks(&popover);
                popover.popup();
            }
        ),
    );
}
