use super::*;
use numa::io::catalog::{AlbumKind, AlbumPage, PageAsked, Photo};

const TILE: i32 = 148;

const WIDE: (f64, f64) = (1.25, 16.0 / 9.0);

const COLUMN: i32 = 880;
const SIDE: i32 = 320;
const GAP: i32 = 32;

const COVER: i32 = 280;
const COVER_MOST: i32 = 640;
const COVER_EDGE: u32 = 2048;

const INSET: i32 = 1;

const RAIL: i32 = 40;

pub(super) type AskedDay = (Option<String>, i64);

#[derive(Clone)]
pub(super) struct State {
    pub(super) root: gtk::ScrolledWindow,

    head: gtk::Box,

    pub(super) name: Rc<RefCell<String>>,
    pub(super) column: gtk::Box,
    pub(super) side: gtk::Box,
    pub(super) key: Rc<RefCell<Option<String>>>,

    turn: Rc<Cell<u32>>,

    looking: Rc<Cell<Option<f64>>>,

    title: Rc<RefCell<glib::WeakRef<gtk::Label>>>,

    pub(super) contents: Rc<Cell<(usize, usize)>>,

    pub(super) focus_day: Rc<RefCell<Option<AskedDay>>>,

    pub(super) focus_words: Rc<RefCell<Option<String>>>,
}

impl State {
    pub(super) fn new() -> Self {
        State {
            root: gtk::ScrolledWindow::new(),
            head: gtk::Box::new(gtk::Orientation::Vertical, 0),
            name: Rc::default(),
            column: gtk::Box::new(gtk::Orientation::Vertical, 24),
            side: gtk::Box::new(gtk::Orientation::Vertical, 16),
            key: Rc::default(),
            turn: Rc::default(),
            looking: Rc::default(),
            title: Rc::default(),
            contents: Rc::default(),
            focus_day: Rc::default(),
            focus_words: Rc::default(),
        }
    }
}

pub(super) fn build(state: &App) -> gtk::ScrolledWindow {
    let page = &state.libraries.album;
    let body = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
    page.column.set_hexpand(true);
    page.column.set_size_request(SIDE, -1);
    page.side.set_size_request(SIDE, -1);
    page.side.set_valign(gtk::Align::Start);
    body.append(&page.column);
    body.append(&page.side);
    let all = gtk::Box::new(gtk::Orientation::Vertical, 24);
    all.append(&page.head);
    all.append(&body);
    all.set_margin_top(24);
    all.set_margin_bottom(32);
    all.set_margin_start(24);
    all.set_margin_end(24);
    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(COLUMN + SIDE + GAP);
    clamp.set_child(Some(&all));
    page.root.set_hscrollbar_policy(gtk::PolicyType::Never);
    page.root.set_vexpand(true);
    page.root.set_child(Some(&clamp));
    let (side, column, head) = (page.side.clone(), page.column.clone(), page.head.clone());
    page.root.vadjustment().connect_value_changed(move |scrolled| follow(&side, &column, &head, scrolled));
    text_field::leave_on_press_outside(&page.root);
    page.root.clone()
}

fn follow(side: &gtk::Box, column: &gtk::Box, head: &gtk::Box, scrolled: &gtk::Adjustment) {

    let top = f64::from(head.height() + 48);
    let room = f64::from((column.height() - side.height()).max(0));
    let at = (scrolled.value() - top + 12.0).clamp(0.0, room) as i32;
    if side.margin_top() != at {
        side.set_margin_top(at);
    }
    let line = scrolled.value() - top + scrolled.page_size() * 0.4;
    let reading = classed(column, "album-chapter-row", 3)
        .into_iter()
        .filter(|row| {
            row.compute_point(column, &gtk::graphene::Point::zero()).is_some_and(|point| f64::from(point.y()) <= line)
        })
        .last()
        .map(|row| row.widget_name());
    album_trip::reading(reading.as_deref());
    for stop in classed(side, "album-stop", 3) {
        if Some(stop.widget_name()) == reading {
            stop.add_css_class("lit");
        } else {
            stop.remove_css_class("lit");
        }
    }
}

fn classed(root: &impl IsA<gtk::Widget>, class: &str, depth: u8) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut child = root.as_ref().first_child();
    while let Some(widget) = child {
        if widget.has_css_class(class) {
            found.push(widget.clone());
        } else if depth > 1 {
            found.extend(classed(&widget, class, depth - 1));
        }
        child = widget.next_sibling();
    }
    found
}

fn today() -> i64 {
    glib::DateTime::now_local().map_or(0, |now| (now.to_unix() + now.utc_offset().as_seconds()).div_euclid(86_400))
}

fn fill_head(state: &App, page: &AlbumPage, today: i64) {
    let head = &state.libraries.album.head;
    folders::clear(head);
    state.libraries.album.name.replace(page.name.clone());
    let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
    words.set_hexpand(true);
    words.append(&kit::section_header(&album_words::over_name(page)));
    let title = gtk::Label::new(Some(&page.name));
    title.add_css_class("album-name");
    title.set_xalign(0.0);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    state.libraries.album.title.replace(title.downgrade());
    words.append(&title);
    let figures = gtk::Box::new(gtk::Orientation::Horizontal, 32);
    figures.set_margin_top(12);
    for figure in album_words::figures(page, today) {
        let one = gtk::Box::new(gtk::Orientation::Vertical, 0);
        one.append(&kit::section_header(figure.label));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let value = gtk::Label::new(Some(&figure.value));
        value.add_css_class("album-figure");
        value.add_css_class("numeric");
        line.append(&value);
        if !figure.of.is_empty() {
            let of = gtk::Label::new(Some(&figure.of));
            of.add_css_class("album-of");
            of.add_css_class("numeric");
            of.set_valign(gtk::Align::Baseline);
            line.append(&of);
        }
        one.append(&line);
        figures.append(&one);
    }

    if figures.first_child().is_some() {
        words.append(&figures);
    }

    if page.kind == AlbumKind::Trip && page.chapters.len() > 1 {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        bar.set_homogeneous(true);
        bar.set_margin_top(12);
        bar.set_halign(gtk::Align::Start);
        bar.set_size_request((page.chapters.len() as i32 * 88).min(520), -1);
        for laid in &page.layout.chapters {
            let part = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            part.add_css_class("album-part");
            if laid.count > 0 {
                part.add_css_class("been");
            }
            bar.append(&part);
        }
        let filled = page.layout.chapters.iter().filter(|laid| laid.count > 0).count();
        let what = if page.chapters.iter().any(|chapter| chapter.place.is_some()) { "places" } else { "chapters" };
        bar.update_property(&[gtk::accessible::Property::Label(&format!(
            "{filled} of {} {what}",
            page.chapters.len()
        ))]);
        words.append(&bar);
    }

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_valign(gtk::Align::Start);
    actions.set_visible(page.kind == AlbumKind::Trip);
    let share = gtk::Button::with_label("Share…");
    share.add_css_class("numa-primary");
    share.set_action_name(Some("album.share"));
    actions.append(&share);
    if page.kind == AlbumKind::Trip {
        album_share::publish_state(state, &page.key, &actions);
    }

    let by_id: HashMap<i64, &Photo> = page.photos.iter().map(|photo| (photo.id, photo)).collect();
    let shown: Vec<&Photo> = page
        .layout
        .chapters
        .iter()
        .flat_map(|laid| &laid.shown)
        .chain(page.layout.days.iter().flat_map(|day| &day.shown))
        .filter_map(|id| by_id.get(id).copied())
        .collect();
    let cover = numa::io::album_page::cover(shown.iter().copied());
    let Some(cover) = cover else {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.append(&words);
        row.append(&actions);
        head.append(&row);
        return;
    };
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.update_property(&[gtk::accessible::Property::Label(&format!("Cover of {}", page.name))]);

    let edits = state.catalog.edits_json(cover.id).ok().flatten();
    let developed = numa::io::thumbs::developed(&cover.path, edits.clone());
    let window = state.stack.root().map_or(0, |root| root.width()).max(0) as u32;
    let wide = numa::io::thumbs::cover_edge(window * head.scale_factor().clamp(1, 2) as u32);
    let shown_at = std::rc::Rc::new(std::cell::Cell::new(0));
    for (level, edge, edits) in
        [(1, numa::io::thumbs::LIBRARY_EDGE, edits.clone()), (2, COVER_EDGE, edits), (3, wide, developed)]
    {
        let (wanted, shown, shown_at) = (picture.downgrade(), picture.clone(), shown_at.clone());
        thumbnail::load_thumbnail_while(
            &cover.path,
            cover.mtime,
            edge,
            edits,
            None,
            move || wanted.upgrade().is_some(),
            move |texture| {
                if level > shown_at.get() {
                    shown_at.set(level);
                    shown.set_paintable(Some(&texture));
                }
            },
        );
    }

    let inset = gtk::Box::new(gtk::Orientation::Vertical, 0);
    inset.add_css_class("album-cover-picture");
    inset.set_overflow(gtk::Overflow::Hidden);
    inset.set_margin_top(INSET);
    inset.set_margin_bottom(INSET);
    inset.set_margin_start(INSET);
    inset.set_margin_end(INSET);
    inset.append(&picture);
    let over = gtk::Overlay::new();
    over.add_css_class("album-cover");
    over.set_overflow(gtk::Overflow::Hidden);
    over.set_child(Some(&inset));
    let scrim = gtk::Box::new(gtk::Orientation::Vertical, 0);
    scrim.add_css_class("album-scrim");
    scrim.set_can_target(false);
    over.add_overlay(&scrim);
    words.add_css_class("hero-words");

    let say = gtk::Box::new(gtk::Orientation::Vertical, 0);
    say.add_css_class("album-say");
    say.set_valign(gtk::Align::End);
    say.append(&words);
    over.add_overlay(&say);
    actions.set_halign(gtk::Align::End);
    actions.set_margin_top(12);
    actions.set_margin_end(12);
    over.add_overlay(&actions);
    head.append(&tall(&over));
}

fn tall(cover: &impl IsA<gtk::Widget>) -> Shaped {
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    let tall = Shaped::new(cover);
    tall.set_aspect(16.0 / 9.0);
    tall.imp().bounds.set((COVER, COVER_MOST));
    tall
}

pub(super) fn follow_name(state: &App, bar: &adw::WindowTitle) {
    let say = {
        let (page, stack, bar) = (state.libraries.album.clone(), state.stack.clone(), bar.downgrade());
        move || {
            let Some(bar) = bar.upgrade() else { return };
            if stack.visible_child_name().as_deref() != Some("album") {
                return;
            }

            let gone = page
                .title
                .borrow()
                .upgrade()
                .zip(page.root.child())
                .and_then(|(title, viewport)| title.compute_bounds(&viewport))
                .is_some_and(|bounds| bounds.height() > 0.0 && bounds.y() + bounds.height() <= 0.0);
            let name = if gone { page.name.borrow().clone() } else { String::new() };
            bar.set_title(&name);
        }
    };

    let later = move || glib::idle_add_local_once(say.clone());
    let again = later.clone();
    state.libraries.album.root.vadjustment().connect_value_changed(move |_| {
        let _ = again();
    });
    state.stack.connect_visible_child_name_notify(move |_| {
        let _ = later();
    });
}

pub(super) fn has_page(state: &App, key: &str) -> bool {
    state.catalog.album_page(key, &PageAsked::default()).is_ok_and(|page| !page.grid)
}

pub(super) fn show(state: &App, key: &str) {
    let page = &state.libraries.album;
    if page.key.replace(Some(key.to_string())).as_deref() != Some(key) {
        page.root.vadjustment().set_value(0.0);
    }
    refill(state);
    state.stack.set_visible_child_name("album");
}

pub(super) fn refill(state: &App) {
    let Some(key) = state.libraries.album.key.borrow().clone() else { return };
    let turn = state.libraries.album.turn.get().wrapping_add(1);
    state.libraries.album.turn.set(turn);
    let read = |outside: bool| state.catalog.album_page(&key, &PageAsked { outside, ..PageAsked::default() });
    match read(false) {
        Ok(page) => {
            let places = page.chapters.iter().any(|chapter| chapter.place.is_some());
            paint(state, &page);
            if places {
                let state = state.clone();
                glib::idle_add_local_once(move || {
                    if state.libraries.album.turn.get() == turn {
                        if let Ok(page) = read_outside(&state) {
                            paint(&state, &page);
                        }
                    }
                });
            }
            read_positions(state, &page);
        }
        Err(err) => state.toast(&err),
    }
}

fn read_outside(state: &App) -> Result<AlbumPage, String> {
    let key = state.libraries.album.key.borrow().clone().ok_or("no album")?;
    state.catalog.album_page(&key, &PageAsked { outside: true, ..PageAsked::default() })
}

fn read_positions(state: &App, page: &AlbumPage) {
    if page.unread.is_empty() {
        return;
    }
    let unread: std::collections::HashSet<i64> = page.unread.iter().copied().collect();
    let batch: Vec<Photo> = page.photos.iter().filter(|photo| unread.contains(&photo.id)).cloned().collect();
    if batch.is_empty() {
        return;
    }
    let (state, turn) = (state.clone(), state.libraries.album.turn.get());
    glib::spawn_future_local(async move {
        let read = gio::spawn_blocking(move || numa::io::catalog::read_where(&batch)).await.unwrap_or_default();
        if state.catalog.keep_where(&read).is_ok() && state.libraries.album.turn.get() == turn {
            refill(&state);
        }
    });
}

fn paint(state: &App, page: &AlbumPage) {
    let view = &state.libraries.album;

    let along = view.root.vadjustment();
    let at = along.value();
    if at > 0.0 {
        glib::idle_add_local_once(move || along.set_value(at));
    }
    let today = today();
    fill_head(state, page, today);
    folders::clear(&view.column);
    folders::clear(&view.side);
    view.contents.set((page.layout.count, page.chapters.len()));
    let photos: HashMap<i64, &Photo> = page.photos.iter().map(|photo| (photo.id, photo)).collect();
    let trip = page.kind == AlbumKind::Trip;

    let away = match trip {
        true => numa::io::home::album_sync::at_home_undated(&state.catalog, &page.key),
        false => numa::io::home::album_sync::at_home(&state.catalog, &page.key),
    };
    let starting = page.layout.count == 0 && page.chapters.is_empty() && page.layout.days.is_empty() && away.is_empty();
    if !starting {
        view.column.append(&album_text(state, page));
    }
    if trip && !page.layout.places.is_empty() {
        view.column.append(&album_trip::places_offered(state, page));
    }

    if let Some(offer) = album_dates::times_offer(state, page) {
        view.column.append(&offer);
    }
    if !page.chapters.is_empty() {
        let here = if trip { album_words::here_now(page, today) } else { None };
        let line = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let last = page.chapters.len() - 1;
        for (at, (chapter, laid)) in page.chapters.iter().zip(&page.layout.chapters).enumerate() {
            let ahead = trip && laid.count == 0 && chapter.place.is_some();
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.set_widget_name(&chapter.key);
            row.add_css_class("album-chapter-row");
            row.append(&rail(Some(at + 1), ahead, here == Some(at), at == 0));
            let block = album_chapter::block(state, page, chapter, laid, &photos, ahead, here == Some(at));
            block.set_hexpand(true);
            block.set_margin_bottom(if at == last { 0 } else { 16 });
            row.append(&block);
            line.append(&row);
            if at < last {
                let next_ahead =
                    trip && page.layout.chapters[at + 1].count == 0 && page.chapters[at + 1].place.is_some();
                let between = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                between.append(&rail(None, next_ahead, false, false));
                match album_words::leg(chapter, &page.chapters[at + 1]).filter(|_| trip) {
                    Some(far) => {
                        let said = gtk::Label::new(Some(&far));
                        said.add_css_class("caption");
                        said.add_css_class("dim-label");
                        said.add_css_class("numeric");
                        said.set_margin_top(8);
                        said.set_margin_bottom(8);
                        between.append(&said);
                    }
                    None => between.set_size_request(-1, 8),
                }
                line.append(&between);
            }
        }
        view.column.append(&line);
    }

    if !starting && (page.chapters.is_empty() || !page.layout.days.is_empty()) {
        view.column.append(&album_days::days(state, page, None, &page.layout.days, &photos, page.chapters.is_empty()));
    }
    if !away.is_empty() {
        view.column.append(&at_home_row(state, &page.key, away.len()));
    }
    if trip && home::account(state).signed_in() && numa::io::home::album_sync::unreached(&state.catalog) {
        view.column.append(&unreached_row(numa::io::home::album_sync::waiting(&state.catalog, &page.key)));
    }
    let hidden = numa::io::home::album_sync::hidden(&state.catalog, &page.key);
    if hidden > 0 {
        view.column.append(&hidden_row(state, &page.key, hidden));
    }
    if starting {
        view.column.append(&album_chapter::start(page));
    } else if trip
        && page.layout.count == 0
        && page.layout.days.is_empty()
        && page.layout.chapters.iter().all(|laid| laid.by_day.is_empty())
        && away.is_empty()
    {

        view.column.append(&album_chapter::no_days());
    }
    if trip {
        album_trip::fill_side(state, page, today);
    } else {

        if !starting {
            view.column.append(&album_chapter::add_field(state, page));
        }
        album_chapter::fill_side(state, page);
    }
    view.side.set_visible(view.side.first_child().is_some());
}

fn at_home_row(state: &App, album: &str, count: usize) -> gtk::ListBox {
    let row = adw::ActionRow::new();
    row.set_title(&format!("{} at {}", places::photos(count), home::NUMA_HOME));
    row.set_subtitle("Of a folder this computer does not sync.");
    let open = gtk::Button::with_label(&format!("Open at {}", home::NUMA_HOME));
    open.set_valign(gtk::Align::Center);
    row.add_suffix(&open);
    let (state, album) = (state.clone(), album.to_string());
    open.connect_clicked(move |button| open_at_home(&state, &album, button));
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.append(&row);
    list
}

fn unreached_row(waiting: usize) -> gtk::ListBox {
    let row = adw::ActionRow::new();
    match waiting {
        0 => {
            row.set_title(&format!("{} cannot be reached", home::NUMA_HOME));
            row.set_subtitle("Photos and words wait here until it can.");
        }
        n => {
            let wait = if n == 1 { "waits" } else { "wait" };
            row.set_title(&format!("{} {wait} to go home", places::photos(n)));
            row.set_subtitle(&format!("{} cannot be reached.", home::NUMA_HOME));
        }
    }
    let set_up = gtk::Button::with_label("Set Up…");
    set_up.set_valign(gtk::Align::Center);
    set_up.set_action_name(Some("win.preferences-home"));
    row.add_suffix(&set_up);
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.append(&row);
    list
}

fn hidden_row(state: &App, album: &str, count: usize) -> gtk::ListBox {
    let row = adw::ActionRow::new();
    row.set_title(&format!("{} blurred for this album's people", places::photos(count)));
    row.set_subtitle("Yours, added by someone who may only look at them.");
    let show = gtk::Button::with_label("Show to This Album's Viewers");
    show.set_valign(gtk::Align::Center);
    row.add_suffix(&show);
    let (state, album) = (state.clone(), album.to_string());
    show.connect_clicked(move |button| {
        button.set_sensitive(false);
        album_round::show(&state, &album);
    });
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.append(&row);
    list
}

fn rail(number: Option<usize>, ahead: bool, here: bool, first: bool) -> gtk::Overlay {
    let over = gtk::Overlay::new();
    over.set_size_request(RAIL, -1);
    let line = gtk::Box::new(gtk::Orientation::Vertical, 0);
    line.add_css_class("album-rail");
    if ahead {
        line.add_css_class("ahead");
    }
    line.set_halign(gtk::Align::Center);
    line.set_vexpand(true);

    line.set_margin_top(if first { 12 } else { 0 });
    over.set_child(Some(&line));
    if let Some(number) = number {
        over.add_overlay(&mark(number, ahead, here));
    }
    over
}

pub(super) fn mark(number: usize, ahead: bool, here: bool) -> gtk::Label {
    let mark = gtk::Label::new(Some(&number.to_string()));
    mark.add_css_class("album-mark");
    mark.add_css_class("numeric");
    if ahead {
        mark.add_css_class("ahead");
    }
    if here {
        mark.add_css_class("here");
    }
    mark.set_halign(gtk::Align::Center);
    mark.set_valign(gtk::Align::Start);
    mark
}

fn album_text(state: &App, page: &AlbumPage) -> gtk::Box {
    let album = page.key.clone();
    let keep = Box::new(move |state: &App, words: &str| state.catalog.set_album_text(&album, words));
    let left = Box::new(|state: &App, _: &str, changed: bool| {
        if changed {
            album_round::after_a_round(state);
        }
    });
    let prompt = if page.kind == AlbumKind::Trip { "Write about the trip" } else { "Write about it" };
    text_field::field(state, &page.text, prompt, "The album's text", text_field::Kept { keep, left })
}

fn more_tile(state: &App, album: &str, chapter: &str, day: i64, rest: usize) -> gtk::Button {
    let count = gtk::Label::new(Some(&format!("+{}", places::grouped(rest as i64))));
    count.add_css_class("heading");
    count.add_css_class("numeric");
    let said = gtk::Label::new(Some("Show All"));
    said.add_css_class("caption");
    let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
    words.set_valign(gtk::Align::Center);
    words.append(&count);
    words.append(&said);
    let button = gtk::Button::new();
    button.add_css_class("album-more");
    button.set_size_request(-1, TILE);
    button.set_child(Some(&words));
    let (state, album, chapter) = (state.clone(), album.to_string(), chapter.to_string());
    button.connect_clicked(move |_| open_grid(&state, &album, &chapter, Some(day), None));
    button
}

pub(super) fn open_grid(state: &App, album: &str, chapter: &str, day: Option<i64>, at: Option<i64>) {
    let scrolled = Some(state.libraries.album.root.vadjustment().value());
    {
        let mut filter = state.libraries.filter.borrow_mut();
        filter.album = Some(album.to_string());
        filter.chapter = Some(chapter.to_string());
        filter.all_libraries = false;
        filter.person = None;
    }

    let date = day.map(|day| numa::io::import::day(day * 86_400, 0));
    state.libraries.narrow.replace(filter_menu::Narrow { date, ..Default::default() });
    reload_grid(state);
    library_page::show_head(state);
    state.stack.set_visible_child_name("library");
    sidebar::mark(state);
    if let Some(id) = at {
        let state = state.clone();
        glib::idle_add_local_once(move || {

            state.loupe.group.plain.set(true);
            let shown = loupe::show_in_loupe(&state, id);
            state.loupe.group.plain.set(shown);
            state.libraries.album.looking.set(scrolled.filter(|_| shown));
        });
    }
}

pub(super) fn back_from_loupe(state: &App, to_grid: bool) {
    let Some(scrolled) = state.libraries.album.looking.take() else { return };
    let ours = {
        let filter = state.libraries.filter.borrow();
        filter.chapter.is_some() && filter.album == *state.libraries.album.key.borrow()
    };
    if !to_grid || !ours {
        return;
    }
    state.stack.set_visible_child_name("album");
    state.libraries.album.root.vadjustment().set_value(scrolled);
}

fn open_at_home(state: &App, album: &str, button: &gtk::Button) {
    let Some(key) = album_share::at_home(state, album) else { return };
    let base = numa::io::home::base(&home::account(state).address);
    let window = button.root().and_downcast::<gtk::Window>();
    gtk::UriLauncher::new(&format!("{base}/#/?album={}", glib::Uri::escape_string(&key, None, false))).launch(
        window.as_ref(),
        gio::Cancellable::NONE,
        |_| {},
    );
}

pub(super) fn is_looking(state: &App) -> bool {
    state.libraries.album.looking.get().is_some()
}

pub(super) fn tiles(
    state: &App,
    page: &AlbumPage,
    shown: &[i64],
    photos: &HashMap<i64, &Photo>,
    chapter: &str,
    day: i64,
    cover: Option<i64>,
    count: usize,
) -> gtk::Box {
    let all = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let mut row: Option<gtk::FlowBox> = None;
    let flow_of = |row: &mut Option<gtk::FlowBox>| {
        row.get_or_insert_with(|| {
            let flow = gtk::FlowBox::new();
            flow.set_selection_mode(gtk::SelectionMode::None);

            flow.set_homogeneous(true);
            flow.set_min_children_per_line(3);
            flow.set_max_children_per_line(4);
            flow.set_row_spacing(4);
            flow.set_column_spacing(4);
            all.append(&flow);
            flow
        })
        .clone()
    };
    for id in shown {

        if *id < 0 {
            flow_of(&mut row).insert(&home_tile(state, &page.key, -id), -1);
            continue;
        }
        let Some(photo) = photos.get(id).copied() else { continue };
        let made = |height| {
            let made = tile(state, &page.key, chapter, photo, height);
            let id = photo.id;
            album_cover::offer(&made, &page.key, day, cover, move || Some(id));
            made
        };
        match page.captions.get(&photo.id) {
            Some(caption) => {
                row = None;
                all.append(&made(None));
                let words = gtk::Label::new(Some(caption));
                words.add_css_class("album-caption");
                words.set_wrap(true);
                words.set_xalign(0.0);
                words.set_selectable(true);
                all.append(&words);
            }
            None => flow_of(&mut row).insert(&made(Some(TILE)), -1),
        }
    }

    if count > shown.len() {
        let more = more_tile(state, &page.key, chapter, day, count - shown.len());
        match row {
            Some(flow) => flow.insert(&more, -1),
            None => {
                more.set_halign(gtk::Align::Start);
                more.set_size_request(TILE * 3 / 2, TILE);
                all.append(&more);
            }
        }
    }
    all
}

pub(super) fn home_tile(state: &App, album: &str, id: i64) -> gtk::Button {
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.set_size_request(-1, TILE);
    let over = gtk::Overlay::new();
    over.set_child(Some(&picture));
    over.set_overflow(gtk::Overflow::Hidden);
    over.add_css_class("album-tile");
    let root = glib::user_cache_dir().join("numa").join("album-at-home");
    let file = numa::io::catalog::home_thumb(&root, &id.to_string());
    let (wanted, fetching) = (picture.downgrade(), state.clone());
    glib::spawn_future_local(async move {
        if !file.exists() {
            let running: home::Running = Rc::default();
            let account = home::account(&fetching);
            let _ = home_fetch::thumbnails(&account, &root, vec![id.to_string()], &running, |_, _| {}).await;
        }
        if let (Some(picture), Ok(texture)) = (wanted.upgrade(), gtk::gdk::Texture::from_filename(&file)) {
            picture.set_paintable(Some(&texture));
        }
    });
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("album-photo");
    button.set_child(Some(&over));
    button.set_tooltip_text(Some(&format!("At {}", home::NUMA_HOME)));
    let (state, album) = (state.clone(), album.to_string());
    button.connect_clicked(move |button| open_at_home(&state, &album, button));
    button
}

pub(super) fn tile(state: &App, album: &str, chapter: &str, photo: &Photo, height: Option<i32>) -> gtk::Button {
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    if let Some(height) = height {
        picture.set_size_request(-1, height);
    }
    let over = gtk::Overlay::new();
    over.set_child(Some(&picture));
    over.set_overflow(gtk::Overflow::Hidden);
    over.add_css_class("album-tile");
    let (badge, _) = badges::card_badge(photo.rating, photo.flag, None, false);
    if !badge.is_empty() {
        let mark = gtk::Label::new(Some(&badge));
        mark.add_css_class("card-badge");
        mark.set_halign(gtk::Align::Start);
        mark.set_valign(gtk::Align::End);
        mark.set_can_target(false);
        over.add_overlay(&mark);
    }
    let wanted = picture.downgrade();
    let shown = picture.clone();
    thumbnail::load_thumbnail_while(
        &photo.path,
        photo.mtime,
        GRID_THUMB_EDGE,
        state.catalog.edits_json(photo.id).ok().flatten(),
        None,
        move || wanted.upgrade().is_some(),
        move |texture| shown.set_paintable(Some(&texture)),
    );
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("album-photo");
    match height {
        Some(_) => button.set_child(Some(&over)),

        None => {
            let wide = Shaped::new(&over);
            let (shaped, wanted) = (wide.clone(), picture.clone());
            wanted.connect_paintable_notify(move |picture| {
                if let Some(paintable) = picture.paintable() {
                    shaped.set_aspect(paintable.intrinsic_aspect_ratio().clamp(WIDE.0, WIDE.1));
                }
            });
            button.set_child(Some(&wide));
        }
    }
    button.set_tooltip_text(photo.path.file_name().and_then(|name| name.to_str()));

    button.set_widget_name(&photo.id.to_string());

    let dragged = photo.id;
    button.add_controller(add_photos::drag_source(move || Some(dragged)));

    let keys = gtk::EventControllerKey::new();
    let (copying, id_of_tile, path) = (state.clone(), photo.id, photo.path.clone());
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let both = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
        if !modifiers.contains(both) || !matches!(key.to_unicode(), Some('c' | 'C')) {
            return glib::Propagation::Proceed;
        }
        exporting::copy_photo(&copying, photo_jobs(&copying, [(id_of_tile, path.clone())]).pop());
        glib::Propagation::Stop
    });
    button.add_controller(keys);
    let (state, album, chapter, id) = (state.clone(), album.to_string(), chapter.to_string(), photo.id);
    button.connect_clicked(move |_| open_grid(&state, &album, &chapter, None, Some(id)));
    button
}

glib::wrapper! {

    pub struct Shaped(ObjectSubclass<shaped::Imp>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Shaped {
    fn new(child: &impl IsA<gtk::Widget>) -> Self {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        let shaped: Self = glib::Object::new();
        shaped.imp().aspect.set(1.5);
        shaped.imp().bounds.set((0, i32::MAX));
        child.set_parent(&shaped);
        shaped
    }

    fn set_aspect(&self, aspect: f64) {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        if aspect.is_finite() && aspect > 0.0 && aspect != self.imp().aspect.get() {
            self.imp().aspect.set(aspect);
            self.queue_resize();
        }
    }
}

mod shaped {
    use super::*;
    use gtk::subclass::prelude::*;

    #[derive(Default)]
    pub struct Imp {
        pub(super) aspect: Cell<f64>,

        pub(super) bounds: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Imp {
        const NAME: &'static str = "NumaShaped";
        type Type = super::Shaped;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Imp {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Imp {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Vertical => {
                    let (least, most) = self.bounds.get();
                    let high = ((f64::from(for_size.max(0)) / self.aspect.get()).round() as i32).clamp(least, most);
                    (high, high, -1, -1)
                }
                _ => self.obj().first_child().map_or((0, 0, -1, -1), |child| child.measure(orientation, -1)),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.obj().first_child() {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}
