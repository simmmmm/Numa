use super::*;

#[derive(Clone)]
enum Target {
    Page(&'static str),
    Place(Place),
    NewAlbum,
    AddFolder,
    Import,

    Fold(PathBuf),

    Sub(Library, PathBuf),
}

const FOLDS: &str = "side-open";

const PEEK_AFTER: std::time::Duration = std::time::Duration::from_millis(350);
const PEEK_TILE: f32 = 100.0;

thread_local! {

    static PEEKING: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
}

enum Look {

    Tint(usize, bool),

    House,

    Face,

    Dot,

    Route,
}

#[derive(Clone)]
pub(super) struct State {
    pub(super) split: adw::OverlaySplitView,

    pub(super) toggle: gtk::ToggleButton,
    list: gtk::ListBox,
    rows: Rc<RefCell<Vec<(gtk::ListBoxRow, Target)>>>,
    pending: Rc<Cell<bool>>,

    peek: gtk::Popover,
}

impl State {
    pub(super) fn new() -> Self {
        let list = gtk::ListBox::new();
        list.add_css_class("navigation-sidebar");
        let toggle = gtk::ToggleButton::new();
        toggle.set_icon_name("sidebar-show-symbolic");
        toggle.set_tooltip_text(Some("Places"));
        toggle.set_visible(false);
        let peek = gtk::Popover::new();
        peek.set_autohide(false);
        peek.set_can_target(false);
        peek.set_position(gtk::PositionType::Right);
        peek.add_css_class("side-peek");
        Self { split: adw::OverlaySplitView::new(), toggle, list, rows: Rc::default(), pending: Rc::default(), peek }
    }
}

fn foot(state: &App, window: &adw::ApplicationWindow) -> gtk::ListBox {
    let foot = gtk::ListBox::new();
    foot.add_css_class("navigation-sidebar");
    foot.add_css_class("side-foot");
    foot.set_selection_mode(gtk::SelectionMode::None);
    let targets = [
        ("edit-clear-all-symbolic", "Tidy Up", Target::Page("tidy")),
        ("camera-photo-symbolic", "Import…", Target::Import),
        ("folder-new-symbolic", "Add Folder…", Target::AddFolder),
    ];
    for (symbol, label, _) in &targets {
        foot.append(&place_row(symbol, label));
    }
    foot.connect_row_activated(glib::clone!(
        #[strong] state,
        #[weak] window,
        move |_, row| {
            if let Some((_, _, target)) = targets.get(row.index() as usize) {
                go(&state, &window, target.clone());
            }
        }
    ));
    foot
}

pub(super) fn build(state: &App, window: &adw::ApplicationWindow, content: &impl IsA<gtk::Widget>) -> adw::OverlaySplitView {
    let side = &state.libraries.side;
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.set_vexpand(true);
    scroller.set_child(Some(&side.list));

    side.peek.set_parent(&scroller);

    scroller.vadjustment().connect_value_changed(glib::clone!(
        #[strong] state,
        move |_| unpeek(&state)
    ));
    window.connect_is_active_notify(glib::clone!(
        #[strong] state,
        move |window| {
            if !window.is_active() {
                unpeek(&state);
            }
        }
    ));
    let bar = adw::HeaderBar::new();
    bar.pack_start(&mark_title());
    bar.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let view = adw::ToolbarView::new();

    view.add_css_class("floating-side");
    view.add_top_bar(&bar);
    view.set_content(Some(&scroller));
    view.add_bottom_bar(&foot(state, window));
    side.split.set_sidebar(Some(&view));
    side.split.set_content(Some(content));
    side.split.set_max_sidebar_width(260.0);
    side.list.connect_row_activated(glib::clone!(
        #[strong] state,
        #[weak] window,
        move |_, row| go_row(&state, &window, row)
    ));

    let breakpoint = adw::Breakpoint::new(narrower_than(0));
    breakpoint.add_setter(&side.split, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(&side.split, "show-sidebar", Some(&false.to_value()));
    window.add_breakpoint(breakpoint.clone());
    let fit = Rc::new(glib::clone!(
        #[weak] window,
        #[weak(rename_to = split)] side.split,
        #[strong(rename_to = content)] content.clone().upcast::<gtk::Widget>(),
        move || fit(&window, &split, &content, &breakpoint)
    ));
    glib::idle_add_local_once(glib::clone!(
        #[strong] fit,
        move || fit()
    ));
    state.stack.connect_visible_child_name_notify(move |_| {
        let fit = fit.clone();
        glib::idle_add_local_once(move || fit());
    });
    side.split.bind_property("show-sidebar", &side.toggle, "active").bidirectional().sync_create().build();
    side.split.connect_collapsed_notify(glib::clone!(
        #[strong] state,
        move |_| follow(&state)
    ));
    state.stack.connect_visible_child_name_notify(glib::clone!(
        #[strong] state,
        move |_| {
            follow(&state);
            mark(&state);
        }
    ));
    state.loupe.reveal.connect_reveal_child_notify(glib::clone!(
        #[strong] state,
        move |_| follow(&state)
    ));
    side.split.clone()
}

fn fit(window: &adw::ApplicationWindow, split: &adw::OverlaySplitView, content: &gtk::Widget, breakpoint: &adw::Breakpoint) {
    let (least, ..) = content.measure(gtk::Orientation::Horizontal, -1);
    let (wide, high) = window.size_request();
    if least <= wide {
        return;
    }
    let (tall, ..) = content.measure(gtk::Orientation::Vertical, -1);
    window.set_size_request(least, tall.max(high));
    breakpoint.set_condition(Some(&narrower_than(least + split.min_sidebar_width().ceil() as i32)));
}

fn narrower_than(width: i32) -> adw::BreakpointCondition {
    adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, width as f64, adw::LengthUnit::Px)
}

fn follow(state: &App) {

    unpeek(state);
    let side = &state.libraries.side;
    side.toggle.set_visible(side.split.is_collapsed() && !away(state));
    if away(state) {
        side.split.set_show_sidebar(false);
    } else if !side.split.is_collapsed() && !side.split.shows_sidebar() {

        let state = state.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(PAGE_FADE.into()), move || {
            let side = &state.libraries.side;
            if !away(&state) && !side.split.is_collapsed() {
                side.split.set_show_sidebar(true);
            }
        });
    }
}

fn away(state: &App) -> bool {
    state.stack.visible_child_name().as_deref() == Some("editor") || state.loupe.reveal.reveals_child()
}

fn mark_title() -> gtk::Box {

    let mark = gtk::Image::from_paintable(mark_texture().as_ref());
    mark.set_pixel_size(32);
    adw::StyleManager::default().connect_dark_notify(glib::clone!(
        #[weak] mark,
        move |_| mark.set_paintable(mark_texture().as_ref())
    ));

    let name = gtk::Label::new(Some("Numa"));
    name.add_css_class("heading");
    let child = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    child.set_margin_start(8);
    child.append(&mark);
    child.append(&name);
    child
}

pub(super) const START_ON_PHOTOS: &str = "start-on-photos";

pub(super) fn starts_on_photos(state: &App) -> bool {
    state.catalog.recall::<bool>(START_ON_PHOTOS).unwrap_or(false)
}

pub(super) fn fill(state: &App) {
    if state.libraries.side.pending.replace(true) {
        return;
    }
    let state = state.clone();
    glib::idle_add_local_once(move || {
        state.libraries.side.pending.set(false);
        fill_now(&state);
        library_page::show_head(&state);
    });
}

fn fill_now(state: &App) {
    let side = &state.libraries.side;
    unpeek(state);
    side.list.remove_all();
    let open = folds(state);
    let places = state.libraries.places.borrow().clone();
    let mut rows = Vec::new();
    let mut add = |row: gtk::ListBoxRow, target: Target| {
        side.list.append(&row);
        rows.push((row, target));
    };
    add(place_row("weather-clear-symbolic", "Today"), Target::Page("today"));
    add(place_row("image-x-generic-symbolic", "Photos"), Target::Place(Place::Everywhere));
    let at_home = places.iter().any(|place| matches!(place, Place::Library(library) if home_sync::is_linked(state, library.id)));
    for (label, page, key) in [
        ("Libraries", "libraries", "library"),
        (home::NUMA_HOME, "home", "home"),
        ("People", "people", "person"),
        ("Albums", "albums", "album"),
    ] {
        if key == "person" && people::hidden(state) {
            continue;
        }
        let is_open = open.iter().any(|one| one == key);

        let foldable = key != "home" || at_home;
        add(group_row(state, label, key, is_open && foldable, foldable), Target::Page(page));
        if !is_open || !foldable {
            continue;
        }
        let kinds = if key == "album" { state.catalog.album_kinds().unwrap_or_default() } else { HashMap::new() };
        let tints = tints(state);
        let libraries: Vec<Library> =
            places.iter().filter_map(|place| if let Place::Library(library) = place { Some(library.clone()) } else { None }).collect();
        let folded = if key == "library" { rule_groups(state, &libraries) } else { HashMap::new() };
        let mut shown_roots: Vec<PathBuf> = Vec::new();
        for place in &places {
            let mut nested = false;
            if let (Place::Library(library), Some(root)) = (place, folded.get(&library_id(place))) {
                let fold_key = format!("fold:{}", root.display());
                let open_here = open.contains(&fold_key);
                if !shown_roots.contains(root) {
                    shown_roots.push(root.clone());
                    let members: Vec<&Library> = libraries.iter().filter(|one| folded.get(&one.id) == Some(root)).collect();
                    let count: i64 = members.iter().map(|one| places::row(state, &Place::Library((*one).clone())).count).sum();
                    let tint = tints.get(&library.id).copied().unwrap_or(0);
                    add(rule_row(root, tint, count, open_here), Target::Fold(root.clone()));
                }
                if !open_here {
                    continue;
                }
                nested = true;
            }
            let look = match (place, key) {
                (Place::Library(library), "home") if home_sync::is_linked(state, library.id) => Look::House,
                (Place::Library(library), "library") if !home_sync::home_only(state, library.id) => {
                    Look::Tint(tints.get(&library.id).copied().unwrap_or(0), home_sync::is_linked(state, library.id))
                }
                (Place::Person(_), "person") => Look::Face,
                (Place::Album(album), "album") if kinds.get(album) == Some(&numa::io::catalog::AlbumKind::Trip) => Look::Route,
                (Place::Album(_), "album") => Look::Dot,
                _ => continue,
            };
            let row = entry_row(state, place, look);
            if nested {

                if let Some(line) = row.child() {
                    line.set_margin_start(line.margin_start() + 16);
                }
            }
            peek_on(state, &row, place, key == "home");
            if let Place::Album(album) = place {
                album_menu(state, &row, album);
            }
            let inside = match (place, key) {
                (Place::Library(library), "library") => subfolders(state, &row, library, &open, nested),
                _ => Vec::new(),
            };
            add(row, Target::Place(place.clone()));
            for (row, target) in inside {
                add(row, target);
            }
        }
        if key == "album" {
            add(new_album_row(), Target::NewAlbum);
        }
    }

    add(counted_row("mark-location-symbolic", "Places", places_page::count()), Target::Page("places"));

    *side.rows.borrow_mut() = rows;
    mark(state);
}

const ENTRY_INDENT: i32 = 28;

pub(super) const TINTS: usize = 8;

pub(super) fn tints(state: &App) -> HashMap<i64, usize> {
    let libraries: Vec<Library> = state
        .libraries
        .places
        .borrow()
        .iter()
        .filter_map(|place| match place {
            Place::Library(library) if !home_sync::home_only(state, library.id) => Some(library.clone()),
            _ => None,
        })
        .collect();
    let folded = rule_groups(state, &libraries);
    let mut tints = HashMap::new();
    let mut given: HashMap<PathBuf, usize> = HashMap::new();
    let mut next = 0;
    for library in &libraries {

        let tint = match folded.get(&library.id) {
            Some(root) => *given.entry(root.clone()).or_insert_with(|| {
                next += 1;
                next - 1
            }),
            None => {
                next += 1;
                next - 1
            }
        };
        tints.insert(library.id, tint % TINTS);
    }
    tints
}

fn rule_groups(state: &App, libraries: &[Library]) -> HashMap<i64, PathBuf> {
    let mut groups = HashMap::new();
    for root in folder_offers::roots(state) {
        let under: Vec<i64> =
            libraries.iter().filter(|library| library.path != root && library.path.starts_with(&root)).map(|library| library.id).collect();
        if under.len() >= 2 {
            groups.extend(under.into_iter().map(|id| (id, root.clone())));
        }
    }
    groups
}

fn folds(state: &App) -> Vec<String> {
    state.catalog.recall::<Vec<String>>(FOLDS).unwrap_or_default()
}

fn place_row(symbol: &str, label: &str) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&named(symbol, label)));
    row
}

fn named(symbol: &str, label: &str) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.append(&gtk::Image::from_icon_name(symbol));
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    line.append(&name);
    line
}

fn counted_row(symbol: &str, label: &str, count: Option<usize>) -> gtk::ListBoxRow {
    let line = named(symbol, label);
    if let Some(count) = count {
        let count = gtk::Label::new(Some(&places::grouped(count as i64)));
        count.add_css_class("caption");
        count.add_css_class("dim-label");
        count.add_css_class("numeric");
        line.append(&count);
    }
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    row
}

fn library_id(place: &Place) -> i64 {
    match place {
        Place::Library(library) => library.id,
        _ => -1,
    }
}

fn rule_row(root: &Path, tint: usize, count: i64, open: bool) -> gtk::ListBoxRow {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);

    line.set_margin_start(ENTRY_INDENT);
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("library-tint");
    dot.add_css_class(&format!("tint-{tint}"));
    dot.set_valign(gtk::Align::Center);
    line.append(&dot);
    let name = gtk::Label::new(Some(&root.file_name().map_or_else(|| root.display().to_string(), |name| name.to_string_lossy().into_owned())));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    whole_on_hover(&name);
    line.append(&name);
    let total = gtk::Label::new(Some(&places::grouped(count)));
    total.add_css_class("caption");
    total.add_css_class("dim-label");
    total.add_css_class("numeric");
    line.append(&total);
    let fold = gtk::Image::from_icon_name(if open { "pan-down-symbolic" } else { "pan-end-symbolic" });
    fold.add_css_class("dim-label");
    line.append(&fold);
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    row.set_tooltip_text(Some(&root.display().to_string()));
    row
}

fn subfolders(state: &App, row: &gtk::ListBoxRow, library: &Library, open: &[String], nested: bool) -> Vec<(gtk::ListBoxRow, Target)> {
    let mut folders: std::collections::BTreeSet<PathBuf> = Default::default();
    for path in state.catalog.paths(library.id).unwrap_or_default() {
        let Ok(inside) = path.strip_prefix(&library.path) else { continue };
        folders.extend(inside.ancestors().skip(1).filter(|folder| !folder.as_os_str().is_empty()).map(Path::to_path_buf));
    }
    if folders.is_empty() {
        return Vec::new();
    }
    let key = format!("sub:{}", library.id);
    let is_open = open.contains(&key);
    let fold = gtk::Button::from_icon_name(if is_open { "pan-down-symbolic" } else { "pan-end-symbolic" });
    fold.add_css_class("flat");
    fold.add_css_class("circular");
    fold.add_css_class("side-fold");
    fold.set_valign(gtk::Align::Center);
    fold.set_tooltip_text(Some("Its folders"));
    fold.connect_clicked(glib::clone!(
        #[strong] state,
        move |_| {
            let mut open = folds(&state);
            match open.iter().position(|one| *one == key) {
                Some(at) => {
                    open.remove(at);
                }
                None => open.push(key.clone()),
            }
            state.catalog.remember(FOLDS, &open);
            fill_now(&state);
        }
    ));
    if let Some(line) = row.child().and_downcast::<gtk::Box>() {
        line.append(&fold);
    }
    if !is_open {
        return Vec::new();
    }
    let base = ENTRY_INDENT + if nested { 32 } else { 16 };
    folders
        .into_iter()
        .map(|folder| {
            let depth = folder.components().count() as i32 - 1;
            let line = named("folder-symbolic", &folder.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()));
            line.set_margin_start(base + depth * 16);
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&line));
            (row, Target::Sub(library.clone(), folder))
        })
        .collect()
}

fn group_row(state: &App, label: &str, key: &'static str, open: bool, foldable: bool) -> gtk::ListBoxRow {
    let symbol = match key {
        "library" => "folder-symbolic",
        "home" => "go-home-symbolic",
        "person" => "system-users-symbolic",
        _ => "view-grid-symbolic",
    };
    let line = named(symbol, label);
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    if !foldable {
        return row;
    }
    let fold = gtk::Button::from_icon_name(if open { "pan-down-symbolic" } else { "pan-end-symbolic" });
    fold.add_css_class("flat");
    fold.add_css_class("circular");
    fold.add_css_class("side-fold");
    fold.set_valign(gtk::Align::Center);
    fold.set_tooltip_text(Some(&match key {
        "home" => "Every library at Numa Home".to_string(),
        _ => format!("Every one of {}", label.to_lowercase()),
    }));
    fold.connect_clicked(glib::clone!(
        #[strong] state,
        move |_| {
            let mut open = folds(&state);
            match open.iter().position(|one| one == key) {
                Some(at) => {
                    open.remove(at);
                }
                None => open.push(key.to_string()),
            }
            state.catalog.remember(FOLDS, &open);
            fill_now(&state);
        }
    ));
    line.append(&fold);
    row
}

fn entry_row(state: &App, place: &Place, look: Look) -> gtk::ListBoxRow {
    let read = places::row(state, place);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);

    line.set_margin_start(ENTRY_INDENT);
    match look {
        Look::Tint(..) | Look::Dot => {
            let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            dot.add_css_class("library-tint");
            if let Look::Tint(tint, _) = look {
                dot.add_css_class(&format!("tint-{tint}"));
            }
            dot.set_valign(gtk::Align::Center);
            line.append(&dot);
        }
        Look::Route => {
            let route = gtk::Image::from_icon_name("numa-route-symbolic");
            route.set_pixel_size(14);
            route.add_css_class("side-route");
            route.update_property(&[gtk::accessible::Property::Label("A trip")]);
            line.append(&route);
        }
        Look::House => {
            let house = gtk::Image::from_icon_name("go-home-symbolic");
            house.set_pixel_size(12);
            house.add_css_class("dim-label");
            house.set_tooltip_text(Some(home::NUMA_HOME));
            line.append(&house);
        }
        Look::Face => {
            let face = gtk::Image::new();
            face.set_pixel_size(16);

            face.set_valign(gtk::Align::Center);
            face.set_halign(gtk::Align::Center);
            face.add_css_class("side-face");
            face.set_overflow(gtk::Overflow::Hidden);
            face.set_paintable(read.covers.first().and_then(|cover| places::texture(cover, 32)).as_ref());
            line.append(&face);
        }
    }
    let name = gtk::Label::new(Some(&places::name_of(state, place)));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    whole_on_hover(&name);
    let count = gtk::Label::new(Some(&places::grouped(read.count)));
    count.add_css_class("caption");
    count.add_css_class("dim-label");
    count.add_css_class("numeric");
    line.append(&name);
    if matches!(look, Look::Tint(_, true)) {
        let house = gtk::Image::from_icon_name("go-home-symbolic");
        house.set_pixel_size(12);
        house.add_css_class("dim-label");
        house.set_tooltip_text(Some(home::NUMA_HOME));
        line.append(&house);
    }
    line.append(&count);

    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    row
}

fn album_menu(state: &App, row: &gtk::ListBoxRow, album: &str) {
    let album = album.to_string();
    right_click(row, glib::clone!(
        #[strong] state,
        #[weak] row,
        move |x, y| {
            let kind = state.catalog.album_kind(&album).unwrap_or(numa::io::catalog::AlbumKind::Album);
            let photos = places::row(&state, &Place::Album(album.clone())).count.max(0) as usize;
            let chapters = state.catalog.chapters(&album).map_or(0, |chapters| chapters.len());
            let model = gio::Menu::new();
            album_chapter::fill_menu(&model, kind, (photos, chapters), Some(&album));
            let popover = gtk::PopoverMenu::from_model(Some(&model));
            popover.set_parent(&row);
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

fn new_album_row() -> gtk::ListBoxRow {
    let plus = gtk::Image::from_icon_name("list-add-symbolic");
    plus.set_pixel_size(12);
    let name = gtk::Label::new(Some("New Album…"));
    name.set_xalign(0.0);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);

    line.set_margin_start(ENTRY_INDENT);
    line.append(&plus);
    line.append(&name);
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    row
}

fn key_of(target: &Target) -> String {
    match target {
        Target::Page(page) => format!("page:{page}"),
        Target::Place(place) => places::key(place),
        Target::Fold(root) => format!("fold:{}", root.display()),
        Target::Sub(library, folder) => format!("sub:{}:{}", library.id, folder.display()),
        Target::NewAlbum | Target::AddFolder | Target::Import => String::new(),
    }
}

pub(super) fn mark(state: &App) {
    let side = &state.libraries.side;
    let (wanted, owner) = match state.stack.visible_child_name().as_deref() {
        Some("library") => {
            let place = current_place(state);
            let owner = match place {
                Place::Everywhere => "page:photos",
                Place::Library(ref library) if home_sync::home_only(state, library.id) => "page:home",
                Place::Library(_) => "page:libraries",
                Place::Album(_) => "page:albums",
                Place::Person(_) => "page:people",
            };
            (places::key(&place), owner.to_string())
        }
        Some("editor") | None => return,
        Some(page) => (format!("page:{page}"), String::new()),
    };
    let rows = side.rows.borrow();
    let row = rows
        .iter()
        .find(|(_, target)| key_of(target) == wanted)
        .or_else(|| rows.iter().find(|(_, target)| key_of(target) == owner))
        .map(|(row, _)| row);
    side.list.select_row(row);
}

fn peek_on(state: &App, row: &gtk::ListBoxRow, place: &Place, home: bool) {
    let motion = gtk::EventControllerMotion::new();
    motion.connect_enter(glib::clone!(
        #[strong] state,
        #[weak] row,
        #[strong] place,
        move |motion, _, _| {
            unpeek(&state);

            let later = glib::timeout_add_local_once(PEEK_AFTER, glib::clone!(
                #[strong] state,
                #[strong] row,
                #[strong] motion,
                #[strong] place,
                move || {
                    PEEKING.take();

                    if motion.contains_pointer() && row.is_mapped() && state.libraries.side.split.shows_sidebar() {
                        peek(&state, &row, &place, home);
                    }
                }
            ));
            PEEKING.replace(Some(later));
        }
    ));
    motion.connect_leave(glib::clone!(
        #[strong] state,
        move |_| unpeek(&state)
    ));
    row.add_controller(motion);
}

fn unpeek(state: &App) {
    if let Some(later) = PEEKING.take() {
        later.remove();
    }
    state.libraries.side.peek.popdown();
}

fn peek(state: &App, row: &gtk::ListBoxRow, place: &Place, home: bool) {
    let side = &state.libraries.side;
    let Some(bounds) = side.peek.parent().and_then(|parent| row.compute_bounds(&parent)) else { return };
    let read = places::row(state, place);
    let fan = places::fan(PEEK_TILE);
    places::show_covers(&fan, &read.covers, PEEK_TILE);
    fan.set_halign(gtk::Align::Center);
    let name = gtk::Label::new(Some(&places::name_of(state, place)));
    name.add_css_class("heading");
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_max_width_chars(22);
    let said = match place {
        Place::Library(library) if home => home_page_caption(state, library, &read.subtitle),
        _ => read.subtitle.clone(),
    };
    let caption = gtk::Label::new(Some(&said));
    caption.add_css_class("caption");
    caption.add_css_class("dim-label");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
    card.append(&fan);
    card.append(&name);
    card.append(&caption);
    side.peek.set_child(Some(&card));
    let at = gtk::gdk::Rectangle::new(bounds.x() as i32, bounds.y() as i32, bounds.width() as i32, bounds.height() as i32);
    side.peek.set_pointing_to(Some(&at));
    side.peek.popup();
}

fn go_row(state: &App, window: &adw::ApplicationWindow, row: &gtk::ListBoxRow) {
    let Some(target) = state.libraries.side.rows.borrow().iter().find(|(one, _)| one == row).map(|(_, target)| target.clone()) else {
        return;
    };
    go(state, window, target);
}

fn go(state: &App, window: &adw::ApplicationWindow, target: Target) {
    unpeek(state);
    match target {
        Target::Page("today") => today::show(state),
        Target::Page("libraries") => show_folders(state),
        Target::Page("home") => show_home(state),
        Target::Page("albums") => show_albums(state),
        Target::Page("people") => show_people(state),
        Target::Page("tidy") => tidy::show(state),
        Target::Page("places") => places_page::show(state),
        Target::Page(_) => {}
        Target::Place(place) => show_place(state, place),
        Target::Sub(library, folder) => {
            show_place(state, Place::Library(library));
            state.libraries.folder.replace(Some(folder));
            reload_grid(state);
        }
        Target::Fold(root) => {
            let key = format!("fold:{}", root.display());
            let mut open = folds(state);
            match open.iter().position(|one| *one == key) {
                Some(at) => {
                    open.remove(at);
                }
                None => open.push(key),
            }
            state.catalog.remember(FOLDS, &open);
            fill_now(state);
            return;
        }
        Target::NewAlbum => {
            mark(state);
            new_album(state, window);
        }
        Target::AddFolder => {
            mark(state);
            add_library_dialog(state, window);
        }
        Target::Import => {
            mark(state);
            import_dialog(state, window, None);
        }
    }
    let side = &state.libraries.side;
    if side.split.is_collapsed() {
        side.split.set_show_sidebar(false);
    }
}
