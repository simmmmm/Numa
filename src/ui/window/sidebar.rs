use super::*;

#[derive(Clone)]
enum Target {
    Page(&'static str),
    Place(Place),

    Section(&'static str),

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

    Tint(usize),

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

enum Foot {
    Go(Target),
    Action(&'static str),

    Menu(gtk::PopoverMenu),
}

fn foot(state: &App, window: &adw::ApplicationWindow) -> gtk::ListBox {
    let foot = gtk::ListBox::new();
    foot.add_css_class("navigation-sidebar");
    foot.add_css_class("side-foot");
    foot.set_selection_mode(gtk::SelectionMode::None);

    let ways = gio::Menu::new();

    ways.append(Some("From a Card or Camera…"), Some("win.import-photos"));
    ways.append(Some("From a Folder…"), Some("win.add-folder"));
    ways.append(Some("From Lightroom or darktable…"), Some("win.use-catalogue"));
    let ways = gtk::PopoverMenu::from_model(Some(&ways));
    ways.set_has_arrow(false);
    let mut targets = vec![
        ("edit-clear-all-symbolic", "Tidy Up", Foot::Go(Target::Page("tidy"))),
        ("camera-photo-symbolic", "Import…", Foot::Menu(ways)),
    ];
    if numa::tether::installed() {
        targets.push(("camera-video-symbolic", "Shoot Tethered…", Foot::Action("win.tether")));
    }
    for (symbol, label, way) in &targets {
        let row = place_row(symbol, label);

        if matches!(way, Foot::Action("win.tether")) {
            row.set_visible(numa::tether::available());
            TETHER_ROW.with(|cell| cell.replace(Some(row.clone())));
        }
        if let Foot::Menu(menu) = way {
            menu.set_parent(&row);
        }
        foot.append(&row);
    }
    foot.connect_row_activated(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, row| match targets.get(row.index() as usize) {
            Some((_, _, Foot::Go(target))) => go(&state, target.clone()),
            Some((_, _, Foot::Action(name))) => {
                let _ = WidgetExt::activate_action(&window, name, None);
            }
            Some((_, _, Foot::Menu(menu))) => menu.popup(),
            None => {}
        }
    ));
    foot
}

pub(super) fn build(
    state: &App,
    window: &adw::ApplicationWindow,
    content: &impl IsA<gtk::Widget>,
) -> adw::OverlaySplitView {
    let side = &state.libraries.side;
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.set_vexpand(true);
    scroller.set_child(Some(&side.list));

    side.peek.set_parent(&scroller);

    scroller.vadjustment().connect_value_changed(glib::clone!(
        #[strong]
        state,
        move |_| unpeek(&state)
    ));
    window.connect_is_active_notify(glib::clone!(
        #[strong]
        state,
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

    view.add_css_class("glass-side");
    view.add_top_bar(&bar);
    view.set_content(Some(&scroller));
    view.add_bottom_bar(&foot(state, window));
    side.split.set_sidebar(Some(&Glass::new(&view, content.as_ref())));
    side.split.set_content(Some(content));
    side.split.set_max_sidebar_width(260.0);
    side.list.connect_row_activated(glib::clone!(
        #[strong]
        state,
        move |_, row| go_row(&state, row)
    ));

    let breakpoint = adw::Breakpoint::new(narrower_than(0));
    breakpoint.add_setter(&side.split, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(&side.split, "show-sidebar", Some(&false.to_value()));
    window.add_breakpoint(breakpoint.clone());
    let fit = Rc::new(glib::clone!(
        #[weak]
        window,
        #[weak(rename_to = split)]
        side.split,
        #[strong(rename_to = content)]
        content.clone().upcast::<gtk::Widget>(),
        move || fit(&window, &split, &content, &breakpoint)
    ));
    glib::idle_add_local_once(glib::clone!(
        #[strong]
        fit,
        move || fit()
    ));
    state.stack.connect_visible_child_name_notify(move |_| {
        let fit = fit.clone();
        glib::idle_add_local_once(move || fit());
    });
    side.split.bind_property("show-sidebar", &side.toggle, "active").bidirectional().sync_create().build();
    side.split.connect_collapsed_notify(glib::clone!(
        #[strong]
        state,
        move |_| follow(&state)
    ));
    state.stack.connect_visible_child_name_notify(glib::clone!(
        #[strong]
        state,
        move |_| {
            follow(&state);
            mark(&state);
        }
    ));
    state.loupe.reveal.connect_reveal_child_notify(glib::clone!(
        #[strong]
        state,
        move |_| follow(&state)
    ));

    window.add_action(&gio::PropertyAction::new("side-list", &side.split, "show-sidebar"));
    if let Some(app) = window.application() {
        app.set_accels_for_action("win.side-list", &["F9"]);
    }
    side.split.clone()
}

fn fit(
    window: &adw::ApplicationWindow,
    split: &adw::OverlaySplitView,
    content: &gtk::Widget,
    breakpoint: &adw::Breakpoint,
) {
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
    adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        width as f64,
        adw::LengthUnit::Px,
    )
}

fn follow(state: &App) {

    unpeek(state);
    let side = &state.libraries.side;
    side.toggle.set_visible(side.split.is_collapsed() && !away(state));

    let show = !away(state) && !side.split.is_collapsed();
    let change = if away(state) { side.split.shows_sidebar() } else { show && !side.split.shows_sidebar() };
    if change {

        let settings = gtk::Settings::default();
        let animate = settings.as_ref().is_some_and(|settings| settings.is_gtk_enable_animations());
        if let Some(settings) = &settings {
            settings.set_gtk_enable_animations(false);
        }
        side.split.set_show_sidebar(show);
        if let (Some(settings), true) = (settings, animate) {
            glib::idle_add_local_once(move || settings.set_gtk_enable_animations(true));
        }
    }
}

fn away(state: &App) -> bool {
    state.stack.visible_child_name().as_deref() == Some("editor") || state.loupe.reveal.reveals_child()
}

fn mark_title() -> gtk::Box {

    let mark = gtk::Image::from_paintable(mark_texture().as_ref());
    mark.set_pixel_size(32);
    adw::StyleManager::default().connect_dark_notify(glib::clone!(
        #[weak]
        mark,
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
    add(place_row("go-home-symbolic", home::NUMA_HOME), Target::Page("home"));
    if !people::hidden(state) {
        add(place_row("system-users-symbolic", "People"), Target::Page("people"));
    }

    add(counted_row("mark-location-symbolic", "Places", places_page::count()), Target::Page("places"));
    for (label, page, key) in [("Folders", "libraries", "library"), ("Albums", "albums", "album")] {
        let is_open = open.iter().any(|one| one == key);
        add(section_row(state, label, key, is_open), Target::Section(key));
        if !is_open {
            continue;
        }

        let (symbol, all, count) = if key == "library" {
            let count = places
                .iter()
                .filter(|place| matches!(place, Place::Library(library) if !home_sync::home_only(state, library.id)))
                .count();
            ("folder-symbolic", "All Folders", count)
        } else {
            ("view-grid-symbolic", "All Albums", places.iter().filter(|place| matches!(place, Place::Album(_))).count())
        };
        add(counted_row(symbol, all, Some(count)), Target::Page(page));
        let kinds = if key == "album" { state.catalog.album_kinds_shown().unwrap_or_default() } else { HashMap::new() };
        let tints = tints(state);
        let libraries: Vec<Library> = places
            .iter()
            .filter_map(|place| if let Place::Library(library) = place { Some(library.clone()) } else { None })
            .collect();
        let folded = if key == "library" { rule_groups(state, &libraries) } else { HashMap::new() };
        let mut shown_roots: Vec<PathBuf> = Vec::new();
        for place in &places {
            let mut nested = false;
            if let (Place::Library(library), Some(root)) = (place, folded.get(&library_id(place))) {
                let fold_key = format!("fold:{}", root.display());
                let open_here = open.contains(&fold_key);
                if !shown_roots.contains(root) {
                    shown_roots.push(root.clone());
                    let members: Vec<&Library> =
                        libraries.iter().filter(|one| folded.get(&one.id) == Some(root)).collect();
                    let count: i64 =
                        members.iter().map(|one| places::row(state, &Place::Library((*one).clone())).count).sum();
                    let tint = tints.get(&library.id).copied().unwrap_or(0);
                    add(rule_row(root, tint, count, open_here), Target::Fold(root.clone()));
                }
                if !open_here {
                    continue;
                }
                nested = true;
            }
            let look = match (place, key) {
                (Place::Library(library), "library") if !home_sync::home_only(state, library.id) => {
                    Look::Tint(tints.get(&library.id).copied().unwrap_or(0))
                }
                (Place::Album(album), "album") if kinds.get(album) == Some(&numa::io::catalog::AlbumKind::Trip) => {
                    Look::Route
                }
                (Place::Album(_), "album") => Look::Dot,
                _ => continue,
            };
            let row = entry_row(state, place, look);
            if nested {

                if let Some(line) = row.child() {
                    line.set_margin_start(line.margin_start() + 16);
                }
            }
            peek_on(state, &row, place);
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
    }

    *side.rows.borrow_mut() = rows;
    mark(state);
}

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

    for place in state.libraries.places.borrow().iter() {
        if let Place::Library(library) = place {
            if home_sync::home_only(state, library.id) {
                tints.insert(library.id, next % TINTS);
                next += 1;
            }
        }
    }
    tints
}

fn rule_groups(state: &App, libraries: &[Library]) -> HashMap<i64, PathBuf> {
    let mut groups = HashMap::new();
    for root in folder_offers::roots(state) {
        let under: Vec<i64> = libraries
            .iter()
            .filter(|library| library.path != root && library.path.starts_with(&root))
            .map(|library| library.id)
            .collect();
        if under.len() >= 2 {
            groups.extend(under.into_iter().map(|id| (id, root.clone())));
        }
    }
    groups
}

fn folds(state: &App) -> Vec<String> {
    state.catalog.recall::<Vec<String>>(FOLDS).unwrap_or_else(|| vec!["library".into(), "album".into()])
}

fn toggled(open: &mut Vec<String>, key: &str) {
    match open.iter().position(|one| one == key) {
        Some(at) => {
            open.remove(at);
        }
        None => open.push(key.to_string()),
    }
}

fn toggle_fold(state: &App, key: &str) {
    let mut open = folds(state);
    toggled(&mut open, key);
    state.catalog.remember(FOLDS, &open);
    fill_now(state);

    let side = &state.libraries.side;
    let row = side
        .rows
        .borrow()
        .iter()
        .find(|(_, target)| [format!("section:{key}"), key.to_string()].contains(&key_of(target)))
        .map(|(row, _)| row.clone());
    if let Some(row) = row {
        row.grab_focus();
    }
    mark(state);
}

thread_local! {
    static TETHER_ROW: std::cell::RefCell<Option<gtk::ListBoxRow>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn show_tethering(on: bool) {
    TETHER_ROW.with(|cell| {
        if let Some(row) = cell.borrow().as_ref() {
            row.set_visible(on);
        }
    });
}

fn place_row(symbol: &str, label: &str) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&named(symbol, label)));
    row
}

const MARK: i32 = 16;
const MARK_GAP: i32 = 16;
const CHILD_STEP: i32 = 8;

fn slot(mark: &impl IsA<gtk::Widget>) -> gtk::Box {
    let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    slot.set_size_request(MARK, -1);

    slot.set_hexpand(false);
    mark.as_ref().set_halign(gtk::Align::Center);
    mark.as_ref().set_hexpand(true);
    slot.append(mark);
    slot
}

fn child_line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, MARK_GAP + CHILD_STEP)
}

fn named(symbol: &str, label: &str) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, MARK_GAP);
    line.append(&slot(&gtk::Image::from_icon_name(symbol)));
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
    let line = child_line();
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("library-tint");
    dot.add_css_class(&format!("tint-{tint}"));
    dot.set_valign(gtk::Align::Center);
    line.append(&slot(&dot));
    let name = gtk::Label::new(Some(
        &root.file_name().map_or_else(|| root.display().to_string(), |name| name.to_string_lossy().into_owned()),
    ));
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
    let row = gtk::ListBoxRow::new();
    fold_at_hand(&row, &line, &fold);
    row.set_child(Some(&line));
    row.set_tooltip_text(Some(&root.display().to_string()));
    row
}

fn fold_at_hand(row: &gtk::ListBoxRow, line: &gtk::Box, fold: &impl IsA<gtk::Widget>) {
    let reveal = gtk::Revealer::new();
    reveal.set_transition_type(gtk::RevealerTransitionType::SlideLeft);
    reveal.set_transition_duration(150);
    fold.as_ref().set_margin_start(8);
    reveal.set_child(Some(fold));
    let end = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    if let Some(count) = line.last_child() {
        line.remove(&count);
        end.append(&count);
    }
    end.append(&reveal);
    line.append(&end);
    let (near, focused) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
    let show = Rc::new(glib::clone!(
        #[weak]
        reveal,
        #[strong]
        near,
        #[strong]
        focused,
        move || reveal.set_reveal_child(near.get() || focused.get())
    ));
    let motion = gtk::EventControllerMotion::new();
    let at = glib::clone!(
        #[weak]
        row,
        #[strong]
        near,
        #[strong]
        show,
        move |_: &gtk::EventControllerMotion, x: f64, _: f64| {
            near.set(x >= f64::from(row.width()) - 56.0);
            show();
        }
    );
    motion.connect_enter(at.clone());
    motion.connect_motion(at);
    motion.connect_leave(glib::clone!(
        #[strong]
        near,
        #[strong]
        show,
        move |_| {
            near.set(false);
            show();
        }
    ));
    row.add_controller(motion);
    let focus = gtk::EventControllerFocus::new();
    focus.connect_enter(glib::clone!(
        #[strong]
        focused,
        #[strong]
        show,
        move |_| {
            focused.set(true);
            show();
        }
    ));
    focus.connect_leave(move |_| {
        focused.set(false);
        show();
    });
    row.add_controller(focus);
}

fn subfolders(
    state: &App,
    row: &gtk::ListBoxRow,
    library: &Library,
    open: &[String],
    nested: bool,
) -> Vec<(gtk::ListBoxRow, Target)> {
    let mut folders: std::collections::BTreeSet<PathBuf> = Default::default();
    for path in state.catalog.paths(library.id).unwrap_or_default() {
        let Ok(inside) = path.strip_prefix(&library.path) else { continue };
        folders
            .extend(inside.ancestors().skip(1).filter(|folder| !folder.as_os_str().is_empty()).map(Path::to_path_buf));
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
        #[strong]
        state,
        move |_| toggle_fold(&state, &key)
    ));
    if let Some(line) = row.child().and_downcast::<gtk::Box>() {
        fold_at_hand(row, &line, &fold);
    }
    if !is_open {
        return Vec::new();
    }
    let base = if nested { 32 } else { 16 };
    folders
        .into_iter()
        .map(|folder| {
            let depth = folder.components().count() as i32 - 1;
            let line = named(
                "folder-symbolic",
                &folder.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            );
            line.set_margin_start(base + depth * 16);
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&line));
            (row, Target::Sub(library.clone(), folder))
        })
        .collect()
}

fn section_row(state: &App, label: &str, key: &'static str, open: bool) -> gtk::ListBoxRow {

    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);

    line.set_margin_start(MARK + MARK_GAP);
    let name = gtk::Label::new(Some(label));
    name.add_css_class("caption-heading");
    name.add_css_class("dim-label");
    name.set_xalign(0.0);
    name.set_hexpand(true);
    line.append(&name);

    let fold = gtk::Button::from_icon_name(if open { "pan-down-symbolic" } else { "pan-end-symbolic" });
    fold.add_css_class("flat");
    fold.add_css_class("circular");
    fold.add_css_class("side-fold");
    fold.set_valign(gtk::Align::Center);
    fold.set_tooltip_text(Some(&format!("Every one of {}", label.to_lowercase())));
    fold.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| toggle_fold(&state, key)
    ));
    line.append(&fold);
    let row = gtk::ListBoxRow::new();
    row.set_selectable(false);
    row.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
    row.add_css_class("side-section");
    row.set_child(Some(&line));
    row
}

fn entry_row(state: &App, place: &Place, look: Look) -> gtk::ListBoxRow {
    let read = places::row(state, place);
    let line = child_line();
    match look {
        Look::Tint(..) | Look::Dot => {
            let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            dot.add_css_class("library-tint");
            if let Look::Tint(tint) = look {
                dot.add_css_class(&format!("tint-{tint}"));
            }
            dot.set_valign(gtk::Align::Center);
            line.append(&slot(&dot));
        }
        Look::Route => {
            let route = gtk::Image::from_icon_name("numa-route-symbolic");
            route.set_pixel_size(14);
            route.add_css_class("side-route");
            route.update_property(&[gtk::accessible::Property::Label("A trip")]);
            line.append(&slot(&route));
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
    line.append(&count);

    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    row
}

fn album_menu(state: &App, row: &gtk::ListBoxRow, album: &str) {
    let album = album.to_string();
    right_click(
        row,
        glib::clone!(
            #[strong]
            state,
            #[weak]
            row,
            move |x, y| {
                let kind = state.catalog.album_kind_shown(&album).unwrap_or(numa::io::catalog::AlbumKind::Album);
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
        ),
    );
}

fn key_of(target: &Target) -> String {
    match target {
        Target::Page(page) => format!("page:{page}"),
        Target::Place(place) => places::key(place),
        Target::Section(key) => format!("section:{key}"),
        Target::Fold(root) => format!("fold:{}", root.display()),
        Target::Sub(library, folder) => format!("sub:{}:{}", library.id, folder.display()),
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

fn peek_on(state: &App, row: &gtk::ListBoxRow, place: &Place) {
    let motion = gtk::EventControllerMotion::new();
    motion.connect_enter(glib::clone!(
        #[strong]
        state,
        #[weak]
        row,
        #[strong]
        place,
        move |motion, _, _| {
            unpeek(&state);

            let later = glib::timeout_add_local_once(
                PEEK_AFTER,
                glib::clone!(
                    #[strong]
                    state,
                    #[strong]
                    row,
                    #[strong]
                    motion,
                    #[strong]
                    place,
                    move || {
                        PEEKING.take();

                        if motion.contains_pointer() && row.is_mapped() && state.libraries.side.split.shows_sidebar() {
                            peek(&state, &row, &place);
                        }
                    }
                ),
            );
            PEEKING.replace(Some(later));
        }
    ));
    motion.connect_leave(glib::clone!(
        #[strong]
        state,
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

fn peek(state: &App, row: &gtk::ListBoxRow, place: &Place) {
    let side = &state.libraries.side;
    let Some(bounds) = side.peek.parent().and_then(|parent| row.compute_bounds(&parent)) else { return };
    let read = places::row(state, place);

    let fan: gtk::Widget = match place {
        Place::Album(_) => {
            let fan = places::fan(PEEK_TILE);
            places::show_covers(&fan, &read.covers, PEEK_TILE);
            fan.upcast()
        }
        _ => folder_card::mosaic_of(&read.covers, PEEK_TILE).upcast(),
    };
    fan.set_halign(gtk::Align::Center);
    let name = gtk::Label::new(Some(&places::name_of(state, place)));
    name.add_css_class("heading");
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_max_width_chars(22);
    let caption = gtk::Label::new(Some(&read.subtitle));
    caption.add_css_class("caption");
    caption.add_css_class("dim-label");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
    card.append(&fan);
    card.append(&name);
    card.append(&caption);
    side.peek.set_child(Some(&card));
    let at =
        gtk::gdk::Rectangle::new(bounds.x() as i32, bounds.y() as i32, bounds.width() as i32, bounds.height() as i32);
    side.peek.set_pointing_to(Some(&at));
    side.peek.popup();
}

fn go_row(state: &App, row: &gtk::ListBoxRow) {
    let Some(target) =
        state.libraries.side.rows.borrow().iter().find(|(one, _)| one == row).map(|(_, target)| target.clone())
    else {
        return;
    };
    go(state, target);
}

fn go(state: &App, target: Target) {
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
        Target::Place(place) => show_place_from_side(state, place),
        Target::Sub(library, folder) => {
            show_place_from_side(state, Place::Library(library));
            state.libraries.folder.replace(Some(folder));
            reload_grid(state);
        }
        Target::Section(key) => {
            toggle_fold(state, key);
            return;
        }
        Target::Fold(root) => {
            toggle_fold(state, &format!("fold:{}", root.display()));
            return;
        }
    }
    let side = &state.libraries.side;
    if side.split.is_collapsed() {
        side.split.set_show_sidebar(false);
    }
}

#[cfg(test)]
mod tests {
    use super::toggled;

    #[test]
    fn a_fold_opens_and_folds_again() {
        let mut open = vec!["library".to_string(), "album".to_string()];
        toggled(&mut open, "library");
        assert_eq!(open, ["album"]);
        toggled(&mut open, "library");
        assert_eq!(open, ["album", "library"]);
    }
}

glib::wrapper! {

    pub struct Glass(ObjectSubclass<glass::Imp>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Glass {
    fn new(child: &impl IsA<gtk::Widget>, behind: &gtk::Widget) -> Self {
        let glass: Self = glib::Object::new();
        glass.show_under(behind);
        child.as_ref().set_parent(&glass);
        glass
    }

    pub(super) fn show_under(&self, widget: &impl IsA<gtk::Widget>) {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        let paint = gtk::WidgetPaintable::new(Some(widget));
        paint.connect_invalidate_contents(glib::clone!(
            #[weak(rename_to = glass)]
            self,
            move |_| glass.queue_draw()
        ));
        let mut behind = self.imp().behind.borrow_mut();
        behind.retain(|(widget, paint)| {
            let kept = widget.upgrade().is_some_and(|widget| widget.root().is_some());
            if !kept {
                paint.set_widget(None::<&gtk::Widget>);
            }
            kept
        });
        behind.push((widget.as_ref().downgrade(), paint));
        drop(behind);
        self.queue_draw();
    }
}

mod glass {
    use super::*;
    use gtk::subclass::prelude::*;

    const BLUR: f64 = 24.0;

    const SATURATION: f32 = 1.8;

    const LENS: f32 = 14.0;
    const MAGNIFY: f32 = 1.12;

    const GRAIN: i32 = 96;
    const GRAIN_ALPHA: u8 = 10;

    pub(super) struct Layers {
        pub(super) saturate: bool,
        pub(super) lens: bool,
        pub(super) grain: bool,
        pub(super) rim: bool,
    }

    pub(super) fn layers() -> Layers {
        let asked = std::env::var("NUMA_GLASS").ok().filter(|_| super::super::render_loop::timing());
        let has = |name: &str| asked.as_deref().is_none_or(|asked| asked.split(',').any(|one| one == name));
        Layers { saturate: has("saturate"), lens: has("lens"), grain: has("grain"), rim: has("rim") }
    }

    fn grain() -> gtk::gdk::Texture {
        thread_local! {
            static TILE: gtk::gdk::Texture = {
                let mut seed = 0x9e37_79b9_u32;
                let bytes: Vec<u8> = (0..GRAIN * GRAIN)
                    .flat_map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        let grey = (seed >> 24) as u8;

                        let value = (u32::from(grey) * u32::from(GRAIN_ALPHA) / 255) as u8;
                        [value, value, value, GRAIN_ALPHA]
                    })
                    .collect();
                gtk::gdk::MemoryTexture::new(GRAIN, GRAIN, gtk::gdk::MemoryFormat::R8g8b8a8Premultiplied, &glib::Bytes::from_owned(bytes), (GRAIN * 4) as usize).upcast()
            };
        }
        TILE.with(Clone::clone)
    }

    fn saturation() -> (gtk::graphene::Matrix, gtk::graphene::Vec4) {
        let luma = [0.2126_f32, 0.7152, 0.0722];
        let mut m = [0.0_f32; 16];
        for from in 0..3 {
            for to in 0..3 {
                m[from * 4 + to] = (1.0 - SATURATION) * luma[from] + if from == to { SATURATION } else { 0.0 };
            }
        }
        m[15] = 1.0;
        (gtk::graphene::Matrix::from_float(m), gtk::graphene::Vec4::zero())
    }

    impl Imp {

        fn behind(&self, snapshot: &gtk::Snapshot, blur: f64, saturate: bool, lens: Option<f32>) {
            let obj = self.obj();
            if saturate {
                let (matrix, offset) = saturation();
                snapshot.push_color_matrix(&matrix, &offset);
            }
            snapshot.push_blur(blur);
            if let Some(edge) = lens {
                snapshot.save();
                snapshot.translate(&gtk::graphene::Point::new(edge, 0.0));
                snapshot.scale(MAGNIFY, MAGNIFY);
                snapshot.translate(&gtk::graphene::Point::new(-edge, 0.0));
            }
            for (widget, paint) in self.behind.borrow().iter() {
                let Some(widget) = widget.upgrade().filter(|widget| widget.is_drawable()) else { continue };
                let Some(at) = widget.compute_point(&*obj, &gtk::graphene::Point::new(0.0, 0.0)) else { continue };
                snapshot.save();
                snapshot.translate(&at);
                paint.snapshot(snapshot, f64::from(widget.width()), f64::from(widget.height()));
                snapshot.restore();
            }
            if lens.is_some() {
                snapshot.restore();
            }
            snapshot.pop();
            if saturate {
                snapshot.pop();
            }
        }
    }

    #[derive(Default)]
    pub struct Imp {
        pub(super) behind: RefCell<Vec<(glib::WeakRef<gtk::Widget>, gtk::WidgetPaintable)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Imp {
        const NAME: &'static str = "NumaGlass";
        type Type = super::Glass;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_layout_manager_type::<gtk::BinLayout>();

            class.set_css_name("numa-glass");
        }
    }

    impl ObjectImpl for Imp {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Imp {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            let all = gtk::graphene::Rect::new(0.0, 0.0, w, h);
            let on = layers();

            let rim = super::super::scrubber::colour(&*obj, "glass_rim");
            let shade = super::super::scrubber::colour(&*obj, "glass_shade");
            let (mut clear, mut solid) = (rim, rim);
            clear.set_alpha(0.0);
            solid.set_alpha(0.9);
            snapshot.push_clip(&all);
            self.behind(snapshot, BLUR, on.saturate, None);

            if on.lens && w > LENS {
                let strip = gtk::graphene::Rect::new(w - LENS, 0.0, LENS, h);
                snapshot.push_clip(&strip);
                snapshot.push_mask(gtk::gsk::MaskMode::Alpha);
                snapshot.append_linear_gradient(
                    &strip,
                    &gtk::graphene::Point::new(w - LENS, 0.0),
                    &gtk::graphene::Point::new(w, 0.0),
                    &[gtk::gsk::ColorStop::new(0.0, clear), gtk::gsk::ColorStop::new(1.0, solid)],
                );
                snapshot.pop();
                self.behind(snapshot, BLUR / 3.0, on.saturate, Some(w));
                snapshot.pop();
                snapshot.pop();
            }
            snapshot.pop();

            if on.grain {
                snapshot.push_repeat(&all, None);
                snapshot.append_texture(&grain(), &gtk::graphene::Rect::new(0.0, 0.0, GRAIN as f32, GRAIN as f32));
                snapshot.pop();
            }
            if let Some(child) = obj.first_child() {
                obj.snapshot_child(&child, snapshot);
            }

            if on.rim {
                let mut side = rim;
                side.set_alpha(rim.alpha() * 0.85);
                snapshot.append_linear_gradient(
                    &gtk::graphene::Rect::new(w - 1.0, 0.0, 1.0, h),
                    &gtk::graphene::Point::new(0.0, 0.0),
                    &gtk::graphene::Point::new(0.0, h * 0.45),
                    &[gtk::gsk::ColorStop::new(0.0, side), gtk::gsk::ColorStop::new(1.0, clear)],
                );
                snapshot.append_inset_shadow(
                    &gtk::gsk::RoundedRect::from_rect(all, 0.0),
                    &shade,
                    0.0,
                    -10.0,
                    0.0,
                    18.0,
                );
            }
        }
    }
}
