use super::*;
use numa::io::home::same;

const TILE: f32 = 132.0;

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

    let here: Vec<Library> = libraries.iter().filter(|library| !home_sync::home_only(state, library.id)).cloned().collect();
    let (mut loose, mut grouped) = shelve_libraries(&here);
    places::in_order(state, &mut loose);
    places::shelves_in_order(state, &mut grouped);

    if libraries.is_empty() {
        show_no_libraries(state, column);
        state.stack.set_visible_child_name("libraries");
        return;
    }
    page_margins(column);

    same_photos::banners(state, column, true);
    let row = commands(&[("Add Folder…", "win.add-folder")]);
    row.append(&library_bar::select_toggle(state));
    column.append(&row);
    let first: Vec<Place> = loose.into_iter().map(|library| Place::Library(library.clone())).collect();
    if !first.is_empty() {
        column.append(&shelf(state, None, &first, false));
    }
    for (parent, libraries) in grouped {
        let places: Vec<Place> = libraries.into_iter().map(|library| Place::Library(library.clone())).collect();
        column.append(&shelf(state, Some(&parent), &places, false));
    }
    state.stack.set_visible_child_name("libraries");
}

pub(super) fn show_home(state: &App) {
    let column = &state.libraries.home;
    clear(column);
    let mut at_home: Vec<&Library> = Vec::new();
    let libraries = state.libraries.all.borrow().clone();
    at_home.extend(libraries.iter().filter(|library| home_sync::is_linked(state, library.id)));
    places::in_order(state, &mut at_home);
    if !home::account(state).signed_in() {
        column.append(&home_invite());
    }
    same_photos::banners(state, column, false);
    if at_home.is_empty() && home::account(state).signed_in() {
        let empty = adw::StatusPage::new();
        empty.set_title("No Libraries at Numa Home Yet");
        empty.set_description(Some("A library kept at Numa Home is here: sync one from the Libraries page."));
        column.append(&empty);
    } else if !at_home.is_empty() {
        let places: Vec<Place> = at_home.into_iter().map(|library| Place::Library(library.clone())).collect();
        column.append(&shelf(state, None, &places, true));
    }
    state.stack.set_visible_child_name("home");
}

pub(super) fn show_albums(state: &App) {
    let column = &state.libraries.albums;
    clear(column);
    let albums: Vec<Place> = state.catalog.albums().unwrap_or_default().into_iter().map(|(key, _)| Place::Album(key)).collect();
    match albums.is_empty() {
        true => {
            let empty = adw::StatusPage::new();
            empty.set_title("No Albums Yet");
            empty.set_description(Some("Give one a name; its photographs go in from Photos or a library."));
            let new = primary_button("New Album…");
            new.add_css_class("pill");
            new.set_halign(gtk::Align::Center);
            new.set_action_name(Some("win.new-album"));
            empty.set_child(Some(&new));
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

fn home_invite() -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    card.add_css_class("card");
    card.add_css_class("home-invite");
    card.set_margin_bottom(24);
    card.set_halign(gtk::Align::Start);

    let stack = gtk::Overlay::new();
    stack.set_child(Some(&places::fan(64.0)));
    let house = gtk::Image::from_icon_name("go-home-symbolic");
    house.add_css_class("home-badge");
    house.set_halign(gtk::Align::End);
    house.set_valign(gtk::Align::End);
    stack.add_overlay(&house);
    card.append(&stack);

    let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
    words.set_valign(gtk::Align::Center);
    words.set_hexpand(true);
    let label = section_header(home::NUMA_HOME);
    label.set_margin_top(0);
    words.append(&label);
    let title = gtk::Label::new(Some("Keep them at home"));
    title.set_xalign(0.0);
    title.add_css_class("heading");
    words.append(&title);
    let line = gtk::Label::new(Some("Every photograph in the house on your own NAS. Nothing goes to the cloud."));
    line.set_xalign(0.0);
    line.set_wrap(true);
    line.add_css_class("dim-label");
    words.append(&line);
    card.append(&words);

    let set_up = primary_button("Set Up…");
    set_up.set_valign(gtk::Align::Center);
    set_up.connect_clicked(|button| {
        let _ = button.activate_action("win.preferences", None);
    });
    card.append(&set_up);
    card
}

pub(super) fn libraries_crumb(state: &App) -> gtk::Button {
    let crumb = gtk::Button::with_label("Libraries");
    crumb.add_css_class("flat");
    crumb.add_css_class("crumb-quiet");
    crumb.set_tooltip_text(Some("All libraries, as folders"));
    crumb.set_valign(gtk::Align::Center);
    crumb.connect_clicked(glib::clone!(
        #[strong] state,
        move |_| {

            if state.stack.visible_child_name().as_deref() == Some("editor") {
                close_editor(&state);
            }
            show_folders(&state);
        }
    ));
    crumb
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

    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_homogeneous(true);
    flow.set_column_spacing(12);
    flow.set_row_spacing(12);
    flow.set_min_children_per_line(1);
    flow.set_max_children_per_line(12);
    for folder in folders {
        flow.append(folder);
    }
    shelf.append(&flow);
    shelf
}

pub(super) fn dry_run(libraries: &[(PathBuf, usize)], left_out: &Rc<RefCell<Vec<PathBuf>>>, changed: &Rc<dyn Fn()>) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let made: Vec<Library> = libraries.iter().map(|(path, _)| Library { id: 0, path: path.clone(), name: None }).collect();
    let count = |library: &Library| libraries.iter().find(|(path, _)| *path == library.path).map_or(0, |(_, count)| *count);
    let card = |library: &&Library| -> gtk::Widget {
        let inside = card(&[], &library.label(), &places::subtitle(count(library) as i64, None, None), SMALL_TILE);
        let tick = gtk::CheckButton::new();
        tick.set_active(!left_out.borrow().contains(&library.path));
        tick.set_halign(gtk::Align::Start);
        tick.set_valign(gtk::Align::Start);
        tick.set_tooltip_text(Some("Add this library"));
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
    let fan = places::fan(tile);
    places::show_covers(&fan, covers, tile);
    let stack = gtk::Overlay::new();
    stack.set_halign(gtk::Align::Center);
    stack.set_child(Some(&fan));
    let title = gtk::Label::new(Some(name));
    title.add_css_class("heading");
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_max_width_chars(22);
    let under = gtk::Label::new(Some(caption));
    under.add_css_class("caption");
    under.add_css_class("dim-label");
    under.set_wrap(true);
    under.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    under.set_justify(gtk::Justification::Center);
    under.set_max_width_chars(30);
    let inside = gtk::Box::new(gtk::Orientation::Vertical, 6);
    inside.set_margin_top(12);
    inside.set_margin_bottom(12);
    inside.append(&stack);
    inside.append(&title);
    inside.append(&under);
    inside
}

fn two_lines(caption: &str) -> String {
    const LINE: usize = 32;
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

fn folder_caption(state: &App, place: &Place, subtitle: &str, at_home: bool, on_home_page: bool, said: Option<&str>) -> String {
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
    let inside = card(&read.covers, &places::name_of(state, place), &caption, TILE);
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
    button.set_child(Some(&inside));
    button.set_tooltip_text(match place {

        Place::Library(library) if !home_sync::is_cache_only(library) => Some(library.path.to_string_lossy().into_owned()),
        _ => None,
    }.as_deref());
    if let Place::Library(library) = place {
        library_menu(state, &button, library.clone(), at_home, on_home_page);

        if !on_home_page {
            library_bar::choosable(library, &stack, &button);
        }
    }
    let place = place.clone();
    button.connect_clicked(glib::clone!(
        #[strong] state,
        move |_| {
            if matches!(&place, Place::Library(library) if !on_home_page && library_bar::chose(&state, library.id)) {
                return;
            }
            show_place(&state, place.clone())
        }
    ));
    button
}

fn library_menu(state: &App, button: &gtk::Button, library: Library, at_home: bool, on_home_page: bool) {
    right_click(button, glib::clone!(
        #[strong] state,
        #[weak] button,
        move |x, y| {
            let model = gio::Menu::new();
            let actions = gio::SimpleActionGroup::new();
            let popover = gtk::PopoverMenu::from_model(Some(&model));
            if let Some(label) = home_pair::label(home_pair::commands(&state, &library)) {
                model.append(Some(label), Some("library.sync"));
                let sync = gio::SimpleAction::new("sync", None);
                sync.connect_activate(glib::clone!(
                    #[strong] state,
                    #[strong] library,
                    #[weak] popover,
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
                        #[strong] state,
                        #[strong] library,
                        #[weak] button,
                        move |_, _| {
                            let Some(window) = button.root().and_downcast::<adw::ApplicationWindow>() else { return };
                            let count = state.catalog.photo_count(library.id).ok();
                            let again = glib::clone!(
                                #[strong] state,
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
    ));
}
