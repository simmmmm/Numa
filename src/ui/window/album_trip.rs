use super::*;
use libshumate::prelude::*;
use numa::io::catalog::{AlbumPage, ChapterPlace};

const MAP: i32 = 360;

const AROUND: f64 = 32.0;
const DOT: f64 = 4.0;

const MARK: f64 = 9.0;

const LINE: f64 = 2.4;
const LINE_AHEAD: f64 = 2.2;
const DASH: [f64; 2] = [1.0, 6.0];

const UNDER: f64 = 4.0;

const PRINT: f32 = 32.0;

const PEEK: i32 = 8;

const APART: f64 = 4.0;
const CREDIT: f64 = 22.0;

const FOUND: usize = 8;

pub(super) fn places_offered(state: &App, page: &AlbumPage) -> gtk::Box {
    let block = gtk::Box::new(gtk::Orientation::Vertical, 8);
    block.append(&kit::section_header("Where these were taken"));
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("album-plain");
    list.add_css_class("album-towns");
    for offered in &page.layout.places {
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(&offered.town.name));
        row.set_subtitle(&album_words::place_line(offered.first_day, offered.last_day, offered.ids.len()));

        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("album-town-dot");
        dot.set_valign(gtk::Align::Center);
        row.add_prefix(&dot);
        list.append(&row);
    }
    block.append(&list);
    let n = page.layout.places.len();
    let said =
        gtk::Label::new(Some(&if n == 1 { "1 place offered".to_string() } else { format!("{n} places offered") }));
    said.add_css_class("heading");
    said.set_xalign(0.0);
    let why = gtk::Label::new(Some("Each becomes a chapter with its photographs"));
    why.add_css_class("caption");
    why.add_css_class("dim-label");
    why.set_xalign(0.0);
    let words = gtk::Box::new(gtk::Orientation::Vertical, 0);
    words.set_hexpand(true);
    words.append(&said);
    words.append(&why);
    let chips = kit::chip_row();
    chips.set_valign(gtk::Align::Center);
    let add = gtk::Button::with_label(&format!("Add {n}"));
    let (state, key) = (state.clone(), page.key.clone());
    add.connect_clicked(move |_| match state.catalog.take_places(&key) {
        Ok(made) => {
            state.toast(&if made.len() == 1 {
                "1 place added".to_string()
            } else {
                format!("{} places added", made.len())
            });
            let ids: Vec<i64> = state
                .catalog
                .album_page(&key, &numa::io::catalog::PageAsked::default())
                .map(|page| page.photos.iter().map(|photo| photo.id).collect())
                .unwrap_or_default();
            album_chapter::changed(&state, &ids);
        }
        Err(err) => state.toast(&err),
    });
    chips.append(&add);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&words);
    row.append(&chips);
    block.append(&row);
    block
}

pub(super) fn fill_side(state: &App, page: &AlbumPage, today: i64) {
    let side = &state.libraries.album.side;
    ROUTE.with_borrow_mut(|held| *held = None);
    let here = album_words::here_now(page, today);
    let photos: HashMap<i64, &numa::io::catalog::Photo> = page.photos.iter().map(|photo| (photo.id, photo)).collect();

    let covers = |shown: &[i64]| -> Vec<(PathBuf, i64, Option<String>)> {
        shown
            .iter()
            .filter_map(|id| photos.get(id))
            .take(3)
            .map(|photo| (photo.path.clone(), photo.mtime, state.catalog.edits_json(photo.id).ok().flatten()))
            .collect()
    };
    let stops: Vec<Stop> = page
        .chapters
        .iter()
        .zip(&page.layout.chapters)
        .enumerate()
        .filter_map(|(at, (chapter, laid))| {
            chapter.place.as_ref().map(|place| Stop {
                name: chapter.name.clone(),
                at: (place.latitude, place.longitude),
                count: laid.count,
                number: Some(at + 1),
                here: here == Some(at),
                key: chapter.key.clone(),
                covers: covers(&laid.shown),
            })
        })
        .chain(page.layout.places.iter().map(|offered| Stop {
            name: offered.town.name.clone(),
            at: (offered.town.latitude, offered.town.longitude),
            count: 0,
            number: None,
            here: false,
            key: String::new(),
            covers: Vec::new(),
        }))
        .collect();
    let route = page.chapters.iter().filter(|chapter| chapter.place.is_some()).count();
    if !stops.is_empty() {
        side.append(&route_map(state, &page.key, stops, route, shots(state, page)));
    }
    if !page.chapters.is_empty() {
        side.append(&kit::section_header("The route"));
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list.add_css_class("album-stops");
        for (at, (chapter, laid)) in page.chapters.iter().zip(&page.layout.chapters).enumerate() {
            if at > 0 {
                list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            let ahead = laid.count == 0 && chapter.place.is_some();
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.append(&album_page::mark(at + 1, ahead, false));
            let name = gtk::Label::new(Some(&chapter.name));
            if !ahead {
                name.add_css_class("heading");
            }
            name.set_xalign(0.0);
            name.set_hexpand(true);
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            row.append(&name);
            let said = gtk::Label::new(Some(&album_words::route_line(chapter, laid, here == Some(at))));
            said.add_css_class("caption");

            if here != Some(at) {
                said.add_css_class("dim-label");
            }
            said.add_css_class("numeric");
            row.append(&said);
            let button = gtk::Button::new();
            button.add_css_class("flat");
            button.add_css_class("album-stop");
            button.set_widget_name(&chapter.key);
            if here == Some(at) {
                button.add_css_class("here");
            }
            button.set_child(Some(&row));
            album_dates::drag_chapter(&chapter.key, &button);
            album_dates::drop_chapter(state, at, &button);
            let (chosen, key) = (state.clone(), chapter.key.clone());
            button.connect_clicked(move |_| album_chapter::scroll_to(&chosen, &key));
            list.append(&button);

            if laid.by_day.len() > 1 {
                for day in &laid.by_day {
                    list.append(&day_row(state, Some(&chapter.key), day));
                }
            }
        }

        if !page.layout.days.is_empty() {
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        for day in &page.layout.days {
            list.append(&day_row(state, None, day));
        }
        side.append(&list);
    }
    side.append(&place_field(state, &page.key));
}

fn day_row(state: &App, chapter: Option<&str>, day: &numa::io::album_page::DayLayout) -> gtk::Button {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let date = gtk::Label::new(Some(&album_words::short_day(day.day)));
    date.add_css_class("numeric");
    row.append(&date);
    let words = gtk::Label::new(Some(&album_words::first_line(&day.report)));
    words.add_css_class("caption");
    words.add_css_class("dim-label");
    words.set_xalign(0.0);
    words.set_hexpand(true);
    words.set_ellipsize(gtk::pango::EllipsizeMode::End);
    row.append(&words);
    let count = gtk::Label::new(Some(&places::grouped(day.count as i64)));
    count.add_css_class("caption");
    count.add_css_class("dim-label");
    count.add_css_class("numeric");
    count.set_visible(day.count > 0);
    row.append(&count);
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("album-stop-day");
    button.set_child(Some(&row));
    let (state, chapter, number) = (state.clone(), chapter.map(str::to_string), day.day);
    button.connect_clicked(move |_| album_days::scroll_to(&state, chapter.as_deref(), number));
    button
}

fn shots(state: &App, page: &AlbumPage) -> Vec<Shot> {
    let mut chapter_of: HashMap<i64, &str> = HashMap::new();
    for (chapter, laid) in page.chapters.iter().zip(&page.layout.chapters) {
        for id in laid.shown.iter().chain(laid.by_day.iter().flat_map(|day| &day.shown)) {
            chapter_of.entry(*id).or_insert(&chapter.key);
        }
    }
    for id in page.layout.days.iter().flat_map(|day| &day.shown) {
        chapter_of.entry(*id).or_insert(numa::io::catalog::NO_CHAPTER);
    }
    let photos: Vec<numa::io::catalog::Photo> =
        page.photos.iter().filter(|photo| chapter_of.contains_key(&photo.id)).cloned().collect();
    let Ok((found, _unread)) = state.catalog.where_taken(&photos) else { return Vec::new() };
    photos
        .iter()
        .filter_map(|photo| {
            let &at = found.get(&photo.id)?;
            Some(Shot {
                id: photo.id,
                chapter: chapter_of[&photo.id].to_string(),
                at,
                path: photo.path.clone(),
                mtime: photo.mtime,
            })
        })
        .collect()
}

#[derive(Clone)]
struct Shot {
    id: i64,
    chapter: String,
    at: (f64, f64),
    path: PathBuf,
    mtime: i64,
}

struct Stop {
    name: String,
    at: (f64, f64),
    count: usize,
    number: Option<usize>,
    here: bool,

    key: String,

    covers: Vec<(PathBuf, i64, Option<String>)>,
}

impl Stop {

    fn stacked(&self) -> bool {
        self.number.is_some() && !self.covers.is_empty()
    }
}

fn stack_pin(state: &App, stop: &Stop) -> gtk::Button {
    let fan = places::fan(PRINT);
    places::show_covers(&fan, &stop.covers, PRINT);
    fan.set_margin_start(PEEK);
    fan.set_margin_top(PEEK);
    let over = gtk::Overlay::new();
    over.set_child(Some(&fan));
    let mark = album_page::mark(stop.number.unwrap_or_default(), false, stop.here);
    mark.set_halign(gtk::Align::Start);
    over.add_overlay(&mark);

    let count = gtk::Label::new(Some(&places::grouped(stop.count as i64)));
    count.add_css_class("map-count");
    count.add_css_class("numeric");
    count.set_halign(gtk::Align::End);
    count.set_valign(gtk::Align::Start);
    count.set_margin_top(PEEK);
    over.add_overlay(&count);
    let pin = gtk::Button::new();
    pin.add_css_class("flat");
    pin.add_css_class("map-pin");
    pin.set_child(Some(&over));
    pin.set_tooltip_text(Some(&format!("{}, {}", stop.name, places::photos(stop.count))));
    let (state, key) = (state.clone(), stop.key.clone());
    pin.connect_clicked(move |_| album_chapter::scroll_to(&state, &key));
    pin
}

fn name_at(mark: (f64, f64), half: (f64, f64), size: (f64, f64), room: (f64, f64), taken: &[[f64; 4]]) -> (f64, f64) {
    clear_of(mark, half, size, room, taken).unwrap_or((mark.0 - size.0 / 2.0, mark.1 + half.1 + UNDER))
}

fn clear_of(
    mark: (f64, f64),
    half: (f64, f64),
    size: (f64, f64),
    room: (f64, f64),
    taken: &[[f64; 4]],
) -> Option<(f64, f64)> {
    let (x, y) = mark;
    let (wide, high) = size;
    let (across, down) = (half.0 + UNDER, half.1 + UNDER);
    let (right, left, below, above) = (x + across, x - across - wide, y + down, y - down - high);
    let tries = [
        (x - wide / 2.0, below),
        (x - wide / 2.0, above),
        (right, y - high / 2.0),
        (left, y - high / 2.0),
        (right, below),
        (left, below),
        (right, above),
        (left, above),
    ];
    let fits = |at: &(f64, f64)| {
        at.0 >= 0.0
            && at.1 >= 0.0
            && at.0 + wide <= room.0
            && at.1 + high <= room.1
            && !taken
                .iter()
                .any(|other| at.0 < other[2] && other[0] < at.0 + wide && at.1 < other[3] && other[1] < at.1 + high)
    };
    tries.into_iter().find(fits)
}

fn hidden_names(name: &str) -> Vec<String> {
    let head = name.split('-').next().unwrap_or(name).trim();
    let mut names = Vec::new();
    for one in [name, head] {
        let plain = numa::io::words::folded(one);
        let mut letters = plain.chars();
        let capital = letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default();
        for each in [one.to_string(), capital] {
            if !each.is_empty() && !names.contains(&each) {
                names.push(each);
            }
        }
    }
    names
}

fn stack_corners(stacks: &[((f64, f64), (f64, f64))], room: (f64, f64)) -> Vec<(f64, f64)> {
    let mut placed: Vec<[f64; 4]> = Vec::new();
    stacks
        .iter()
        .map(|&((x, y), (wide, high))| {
            let centred = (x - wide / 2.0, y - high / 2.0);
            let covers = |at: (f64, f64)| {
                placed
                    .iter()
                    .any(|other| at.0 < other[2] && other[0] < at.0 + wide && at.1 < other[3] && other[1] < at.1 + high)
            };

            let (left, top) = match covers(centred) {
                false => centred,
                true => Some(name_at((x, y), (DOT, DOT), (wide, high), room, &placed))
                    .filter(|at| !covers(*at))
                    .unwrap_or_else(|| name_at((x, y), (wide / 2.0, high / 2.0), (wide, high), room, &placed)),
            };
            placed.push([left - APART, top - APART, left + wide + APART, top + high + APART]);
            (left, top)
        })
        .collect()
}

fn mercator(latitude: f64, longitude: f64) -> (f64, f64) {
    let y = (std::f64::consts::FRAC_PI_4 + latitude.clamp(-85.0, 85.0).to_radians() / 2.0).tan().ln();
    (longitude.to_radians(), -y)
}

fn route_map(state: &App, album: &str, stops: Vec<Stop>, route: usize, shots: Vec<Shot>) -> gtk::Frame {
    let area = gtk::DrawingArea::new();
    area.set_content_height(MAP);
    area.set_hexpand(true);
    area.add_css_class("album-route");
    area.update_property(&[gtk::accessible::Property::Label("Map of the trip: where it has been and where it goes")]);

    let map = match numa::io::map::ready(&map_view::file()) {
        true => map_view::new_map_hiding(stops.iter().flat_map(|stop| hidden_names(&stop.name)).collect()),
        false => None,
    };
    let lats = || stops.iter().map(|stop| stop.at.0);
    let lons = || stops.iter().map(|stop| stop.at.1);
    let bounds = [
        lons().fold(f64::MAX, f64::min),
        lats().fold(f64::MAX, f64::min),
        lons().fold(f64::MIN, f64::max),
        lats().fold(f64::MIN, f64::max),
    ];
    let (map, photo_layer) = (map.as_ref().map(|(map, _)| map.clone()), map.map(|(_, layer)| layer));
    let under = map.clone();
    let over = gtk::Overlay::new();

    let stacks: Vec<(usize, gtk::Button, (f64, f64))> = stops
        .iter()
        .enumerate()
        .filter(|(_, stop)| stop.stacked())
        .map(|(at, stop)| {
            let pin = stack_pin(state, stop);
            let size = (
                f64::from(pin.measure(gtk::Orientation::Horizontal, -1).1),
                f64::from(pin.measure(gtk::Orientation::Vertical, -1).1),
            );
            (at, pin, size)
        })
        .collect();
    let placed: Rc<RefCell<Vec<(f64, f64)>>> = Rc::default();
    let pins: Vec<gtk::Button> = stacks.iter().map(|(_, pin, _)| pin.clone()).collect();
    let places: HashMap<String, (f64, f64)> =
        stops.iter().filter(|stop| stop.number.is_some()).map(|stop| (stop.key.clone(), stop.at)).collect();
    {
        let (pins, placed) =
            (stacks.iter().map(|(_, pin, size)| (pin.clone(), *size)).collect::<Vec<_>>(), placed.clone());
        over.connect_get_child_position(move |_, child| {
            let at = pins.iter().position(|(pin, _)| pin.upcast_ref::<gtk::Widget>() == child)?;
            let (left, top) = *placed.borrow().get(at)?;
            let (wide, high) = pins[at].1;
            Some(gtk::gdk::Rectangle::new(left as i32, top as i32, wide as i32, high as i32))
        });
    }
    area.set_draw_func(move |area, cr, width, height| {
        let (width, height) = (f64::from(width), f64::from(height));
        let own = |at: (f64, f64)| -> (f64, f64) {
            let ((west, north), (east, south)) = (mercator(bounds[3], bounds[0]), mercator(bounds[1], bounds[2]));
            let scale = ((width - 2.0 * AROUND) / (east - west).max(1e-9))
                .min((height - 2.0 * AROUND) / (south - north).max(1e-9));
            let (x, y) = mercator(at.0, at.1);
            (width / 2.0 + (x - (west + east) / 2.0) * scale, height / 2.0 + (y - (north + south) / 2.0) * scale)
        };
        let point =
            |at: (f64, f64)| under.as_ref().and_then(|map| map_view::pixel(map, at.0, at.1)).unwrap_or_else(|| own(at));
        let ink = area.color();
        let mut small = area.pango_context().font_description().unwrap_or_default();
        small.set_size(9 * gtk::pango::SCALE);
        small.set_weight(gtk::pango::Weight::Bold);
        let quiet = gtk::gdk::RGBA::new(ink.red(), ink.green(), ink.blue(), ink.alpha() / 2.0);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        for pair in stops[..route].windows(2) {
            let done = pair[0].count > 0 && pair[1].count > 0;
            cr.set_line_width(if done { LINE } else { LINE_AHEAD });
            cr.set_source_color(if done { &ink } else { &quiet });
            cr.set_dash(if done { &[] } else { &DASH }, 0.0);
            let (from, to) = (point(pair[0].at), point(pair[1].at));
            cr.move_to(from.0, from.1);
            cr.line_to(to.0, to.1);
            let _ = cr.stroke();
        }
        cr.set_dash(&[], 0.0);

        cr.set_line_width(2.0);

        let at: Vec<(f64, f64)> = stops.iter().map(|stop| point(stop.at)).collect();
        let mut taken: Vec<[f64; 4]> = at.iter().map(|(x, y)| [x - MARK, y - MARK, x + MARK, y + MARK]).collect();

        let corners = stack_corners(
            &stacks.iter().map(|(stop, _, size)| (at[*stop], *size)).collect::<Vec<_>>(),
            (width, height),
        );
        for ((stop, _, (wide, high)), (left, top)) in stacks.iter().zip(&corners) {
            taken[*stop] = [*left, *top, left + wide, top + high];
        }
        if *placed.borrow() != corners {
            placed.replace(corners.clone());

            if let Some(over) = area.parent() {
                glib::idle_add_local_once(move || over.queue_allocate());
            }
        }
        for (stop, (x, y)) in stops.iter().zip(&at) {

            cr.new_path();
            let been = stop.count > 0;
            cr.set_source_color(if been { &ink } else { &quiet });

            let mark = !stop.stacked();
            if mark && stop.here {

                cr.arc(*x, *y, MARK + 4.0, 0.0, std::f64::consts::TAU);
                let _ = cr.stroke();
            }
            if mark {
                cr.arc(*x, *y, if stop.number.is_some() { MARK } else { DOT }, 0.0, std::f64::consts::TAU);
                let _ = if been { cr.fill() } else { cr.stroke() };
            } else {

                cr.arc(*x, *y, DOT, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
            if let Some(number) = stop.number.filter(|_| mark) {
                let figure = area.create_pango_layout(Some(&number.to_string()));
                figure.set_font_description(Some(&small));
                let (wide, high) = figure.pixel_size();
                cr.move_to(x - f64::from(wide) / 2.0, y - f64::from(high) / 2.0);

                if been {
                    cr.set_operator(gtk::cairo::Operator::DestOut);
                }
                pangocairo::functions::show_layout(cr, &figure);
                cr.set_operator(gtk::cairo::Operator::Over);
            }

            let said = if been && mark {
                format!("{} · {}", stop.name, places::grouped(stop.count as i64))
            } else {
                stop.name.clone()
            };
            let layout = area.create_pango_layout(Some(&said));
            let (wide, high) = layout.pixel_size();
            let (wide, high) = (f64::from(wide), f64::from(high));
            let (centre, half) = stacks
                .iter()
                .zip(&corners)
                .find(|((one, ..), _)| std::ptr::eq(&stops[*one], stop))
                .map_or(((*x, *y), (MARK, MARK)), |((_, _, (w, h)), (left, top))| {
                    ((left + w / 2.0, top + h / 2.0), (w / 2.0, h / 2.0))
                });

            let room = (width, if under.is_some() { height - CREDIT } else { height });

            let Some((left, top)) = clear_of(centre, half, (wide, high), room, &taken) else { continue };
            taken.push([left, top, left + wide, top + high]);
            cr.set_source_color(if been { &ink } else { &quiet });
            cr.move_to(left, top);
            pangocairo::functions::show_layout(cr, &layout);
        }
    });
    map_under(&over, map.as_ref(), &area);
    for pin in &pins {
        over.add_overlay(pin);
    }

    if let (Some(map), Some(layer)) = (&map, photo_layer) {
        over.add_overlay(&map_view::credit());
        moving(state, album, &over, map, &area, layer, bounds, places, shots, pins);
    }
    let frame = gtk::Frame::new(None);
    frame.add_css_class("album-map");
    frame.set_child(Some(&over));
    frame
}

fn map_under(over: &gtk::Overlay, map: Option<&libshumate::Map>, area: &gtk::DrawingArea) {
    match map {
        Some(map) => {
            map.set_size_request(-1, MAP);
            over.set_child(Some(map));
            area.set_can_target(false);
            over.add_overlay(area);
            if let Some(viewport) = map.viewport() {
                for moved in ["zoom-level", "latitude", "longitude"] {
                    let drawn = area.clone();
                    viewport.connect_notify_local(Some(moved), move |_, _| drawn.queue_draw());
                }
            }
        }
        None => over.set_child(Some(area)),
    }
}

#[allow(clippy::too_many_arguments)]
fn moving(
    state: &App,
    album: &str,
    over: &gtk::Overlay,
    map: &libshumate::Map,
    area: &gtk::DrawingArea,
    layer: libshumate::MarkerLayer,
    bounds: [f64; 4],
    places: HashMap<String, (f64, f64)>,
    shots: Vec<Shot>,
    pins: Vec<gtk::Button>,
) {
    let follow = gtk::Button::with_label("Follow");
    follow.add_css_class("osd");
    follow.add_css_class("pill");
    follow.set_halign(gtk::Align::Start);
    follow.set_valign(gtk::Align::Start);
    follow.set_margin_start(8);
    follow.set_margin_top(8);
    follow.set_visible(false);
    over.add_overlay(&follow);
    let route = Rc::new(Route {
        map: map.clone(),
        places,
        bounds,
        following: Cell::new(true),
        follow: follow.clone(),
        current: RefCell::default(),
    });
    ROUTE.with_borrow_mut(|held| *held = Some(route.clone()));
    follow.connect_clicked(glib::clone!(
        #[weak]
        route,
        move |_| {
            route.following.set(true);
            route.follow.set_visible(false);
            route.go(true);
        }
    ));

    area.connect_resize(glib::clone!(
        #[weak]
        route,
        move |drawn, _, _| {

            let drawn = drawn.clone();
            glib::idle_add_local_once(move || {
                if route.following.get() {
                    route.go(false);
                }
                drawn.queue_draw();
            });
        }
    ));

    let drag = gtk::GestureDrag::new();
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    drag.connect_drag_update(glib::clone!(
        #[weak]
        route,
        move |_, x, y| if x.hypot(y) > 8.0 {
            route.by_hand()
        }
    ));
    map.add_controller(drag);
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    wheel.connect_scroll(glib::clone!(
        #[weak]
        route,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, _, _| {
            route.by_hand();
            glib::Propagation::Proceed
        }
    ));
    map.add_controller(wheel);
    let zoom = gtk::Box::new(gtk::Orientation::Vertical, 0);
    zoom.add_css_class("linked");
    zoom.set_halign(gtk::Align::End);
    zoom.set_valign(gtk::Align::Start);
    zoom.set_margin_end(8);
    zoom.set_margin_top(8);
    for (icon, tip, inward) in [("zoom-in-symbolic", "Zoom In", true), ("zoom-out-symbolic", "Zoom Out", false)] {
        let button = gtk::Button::from_icon_name(icon);
        button.add_css_class("osd");
        button.set_tooltip_text(Some(tip));
        button.connect_clicked(glib::clone!(
            #[weak]
            route,
            move |_| {
                route.by_hand();
                if inward {
                    route.map.zoom_in()
                } else {
                    route.map.zoom_out()
                }
            }
        ));
        zoom.append(&button);
    }
    over.add_overlay(&zoom);

    let Some(viewport) = map.viewport() else { return };
    let (state, album, pending) = (state.clone(), album.to_string(), Rc::new(Cell::new(false)));
    let shots = Rc::new(shots);
    let redo = glib::clone!(
        #[weak]
        map,
        #[weak]
        route,
        move || {
            layer.remove_all();
            let near = map.viewport().is_some_and(|viewport| viewport.zoom_level() >= 9.0);
            for pin in &pins {
                pin.set_visible(!near);
            }
            if !near {
                return;
            }

            let mut cells: HashMap<(i64, i64), Vec<&Shot>> = HashMap::new();
            for shot in shots.iter() {
                let Some((x, y)) = map_view::pixel(&map, shot.at.0, shot.at.1) else { continue };
                cells.entry(((x / 64.0).floor() as i64, (y / 64.0).floor() as i64)).or_default().push(shot);
            }
            for list in cells.values() {
                let n = list.len() as f64;
                let (latitude, longitude) = (
                    list.iter().map(|shot| shot.at.0).sum::<f64>() / n,
                    list.iter().map(|shot| shot.at.1).sum::<f64>() / n,
                );
                let fan = places::fan(PRINT);
                let covers: Vec<_> = list
                    .iter()
                    .take(3)
                    .map(|shot| (shot.path.clone(), shot.mtime, state.catalog.edits_json(shot.id).ok().flatten()))
                    .collect();
                places::show_covers(&fan, &covers, PRINT);
                let stack = gtk::Overlay::new();
                stack.set_child(Some(&fan));
                if list.len() > 1 {
                    let count = gtk::Label::new(Some(&places::grouped(list.len() as i64)));
                    count.add_css_class("map-count");
                    count.add_css_class("numeric");
                    count.set_halign(gtk::Align::End);
                    count.set_valign(gtk::Align::Start);
                    stack.add_overlay(&count);
                }
                let pin = gtk::Button::new();
                pin.add_css_class("flat");
                pin.add_css_class("map-pin");
                pin.set_child(Some(&stack));
                pin.set_tooltip_text(Some(&places::photos(list.len())));
                let (state, album, first) = (state.clone(), album.clone(), (list[0].chapter.clone(), list[0].id));
                let (lats, lons): (Vec<f64>, Vec<f64>) = list.iter().map(|shot| shot.at).unzip();
                let alone = list.len() == 1;
                pin.connect_clicked(glib::clone!(
                    #[weak]
                    route,
                    move |_| {
                        let zoom = route.map.viewport().map_or(0.0, |viewport| viewport.zoom_level());
                        if alone || zoom >= 15.5 {
                            return album_page::open_grid(&state, &album, &first.0, None, Some(first.1));
                        }
                        route.by_hand();
                        let fold =
                            |list: &[f64], pick: fn(f64, f64) -> f64, from: f64| list.iter().copied().fold(from, pick);
                        let area = [
                            fold(&lons, f64::min, f64::MAX),
                            fold(&lats, f64::min, f64::MAX),
                            fold(&lons, f64::max, f64::MIN),
                            fold(&lats, f64::max, f64::MIN),
                        ];
                        map_view::fit(&route.map, area, 80.0, (zoom + 3.0).min(16.0));
                    }
                ));
                let marker = libshumate::Marker::new();
                marker.set_location(latitude, longitude);
                marker.set_child(Some(&pin));
                layer.add_marker(&marker);
            }
        }
    );
    let redo = Rc::new(redo);
    for moved in ["zoom-level", "latitude", "longitude"] {
        let (redo, pending) = (redo.clone(), pending.clone());
        viewport.connect_notify_local(Some(moved), move |_, _| {
            if pending.replace(true) {
                return;
            }
            let (redo, pending) = (redo.clone(), pending.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
                pending.set(false);
                redo();
            });
        });
    }
}

struct Route {
    map: libshumate::Map,

    places: HashMap<String, (f64, f64)>,
    bounds: [f64; 4],
    following: Cell<bool>,
    follow: gtk::Button,
    current: RefCell<Option<String>>,
}

thread_local! {
    static ROUTE: RefCell<Option<Rc<Route>>> = const { RefCell::new(None) };
}

impl Route {

    fn go(&self, slow: bool) {
        match self.current.borrow().as_ref().and_then(|key| self.places.get(key)) {
            Some(&(latitude, longitude)) => {
                let zoom = self.map.viewport().map_or(10.0, |viewport| viewport.zoom_level().max(10.0));
                self.map.go_to_full_with_duration(latitude, longitude, zoom, if slow { 900 } else { 0 });
            }
            None => map_view::fit(&self.map, self.bounds, AROUND, 9.0),
        }
    }

    fn by_hand(&self) {
        if self.following.replace(false) {
            self.follow.set_visible(true);
        }
    }
}

pub(super) fn reading(key: Option<&str>) {
    let Some(route) = ROUTE.with_borrow(Clone::clone) else { return };
    if route.current.borrow().as_deref() == key {
        return;
    }
    route.current.replace(key.map(str::to_string));
    if route.following.get() {
        route.go(true);
    }
}

fn place_field(state: &App, album: &str) -> gtk::Box {
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("Add a Place…"));
    entry.set_primary_icon_name(Some("list-add-symbolic"));
    entry.set_max_length(numa::io::catalog::CHAPTER_NAME_LIMIT as i32);
    entry.add_css_class("album-add");
    let found = gtk::ListBox::new();
    found.set_selection_mode(gtk::SelectionMode::None);
    found.add_css_class("boxed-list");
    found.set_visible(false);
    let add = {
        let (state, album) = (state.clone(), album.to_string());
        Rc::new(move |name: &str, place: Option<ChapterPlace>| {
            match state.catalog.add_chapter(&album, name, place, None) {
                Ok(_) => album_chapter::changed(&state, &[]),
                Err(err) => state.toast(&err),
            }
        })
    };
    let place_of = |town: &numa::io::places::Place| ChapterPlace {
        name: town.name.clone(),
        latitude: numa::io::album_page::short(town.latitude),
        longitude: numa::io::album_page::short(town.longitude),
    };
    entry.connect_changed(glib::clone!(
        #[weak]
        found,
        #[strong]
        add,
        move |entry| {
            while let Some(row) = found.first_child() {
                found.remove(&row);
            }
            let towns = numa::io::places::find(&entry.text(), FOUND);
            found.set_visible(!towns.is_empty());
            for town in towns {
                let row = adw::ActionRow::new();
                row.set_title(&glib::markup_escape_text(&town.name));
                let within: Vec<&str> = [town.region.as_str(), town.country.as_str()]
                    .into_iter()
                    .filter(|part| !part.is_empty() && *part != town.name)
                    .collect();
                row.set_subtitle(&glib::markup_escape_text(&within.join(", ")));
                row.set_activatable(true);
                let (add, place) = (add.clone(), place_of(town));
                row.connect_activated(move |_| add(&place.name.clone(), Some(place.clone())));
                found.append(&row);
            }
        }
    ));
    entry.connect_activate(move |entry| {
        let name = entry.text().trim().to_string();
        if name.is_empty() {
            return;
        }
        let same = numa::io::places::find(&name, FOUND)
            .into_iter()
            .find(|town| town.name.eq_ignore_ascii_case(&name))
            .map(place_of);
        add(&name, same);
    });
    let field = gtk::Box::new(gtk::Orientation::Vertical, 8);
    field.append(&entry);
    field.append(&found);
    field
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_hides_the_maps_own_names_for_it() {
        assert_eq!(hidden_names("Nara-shi"), ["Nara-shi", "Nara"]);
        assert_eq!(hidden_names("Ōsaka"), ["Ōsaka", "Osaka"]);
        assert_eq!(hidden_names("Haarlem-Noord"), ["Haarlem-Noord", "Haarlem-noord", "Haarlem"]);
    }

    #[test]
    fn a_name_without_a_clear_spot_is_left_out() {
        let room = (400.0, 300.0);

        let sides = [
            [80.0, 113.0, 112.0, 129.0],
            [80.0, 71.0, 112.0, 87.0],
            [113.0, 92.0, 153.0, 108.0],
            [47.0, 92.0, 87.0, 108.0],
        ];
        assert_eq!(clear_of((100.0, 100.0), (MARK, MARK), (40.0, 16.0), room, &sides), Some((113.0, 113.0)));
        let all = [[0.0, 0.0, 400.0, 300.0]];
        assert_eq!(clear_of((100.0, 100.0), (MARK, MARK), (40.0, 16.0), room, &all), None);
    }

    #[test]
    fn a_name_stands_clear_of_what_is_placed() {
        let room = (320.0, 360.0);

        assert_eq!(name_at((100.0, 100.0), (MARK, MARK), (40.0, 16.0), room, &[]), (80.0, 100.0 + MARK + UNDER));

        let under = [70.0, 105.0, 130.0, 130.0];
        assert_eq!(
            name_at((100.0, 100.0), (MARK, MARK), (40.0, 16.0), room, &[under]),
            (80.0, 100.0 - MARK - UNDER - 16.0)
        );

        assert_eq!(name_at((100.0, 350.0), (MARK, MARK), (40.0, 16.0), room, &[]).1, 350.0 - MARK - UNDER - 16.0);
    }

    #[test]
    fn a_stack_moves_off_an_earlier_one() {
        let size = (56.0, 52.0);
        let corners =
            stack_corners(&[((100.0, 100.0), size), ((106.0, 104.0), size), ((250.0, 300.0), size)], (320.0, 360.0));

        assert_eq!(corners[0], (72.0, 74.0));
        assert_eq!(corners[2], (222.0, 274.0));

        let (left, top) = corners[1];
        assert!(top >= 74.0 + 52.0 || top + 52.0 <= 74.0 || left >= 72.0 + 56.0 || left + 56.0 <= 72.0, "{left},{top}");
    }
}
