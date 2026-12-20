use super::album_round::{self, TripSaid};
use super::*;
use numa::io::catalog::{Filter, Photo};
use numa::io::trip_today::TripToday;

const COVER: i32 = 300;
const ACROSS: usize = 6;

thread_local! {

    static SHOWN: RefCell<Option<String>> = const { RefCell::new(None) };

    static TYPED: Cell<u64> = const { Cell::new(0) };

    static SAID: RefCell<glib::WeakRef<gtk::Label>> = RefCell::default();
}

fn today() -> i64 {
    glib::DateTime::now_local().map_or(0, |now| (now.to_unix() + now.utc_offset().as_seconds()).div_euclid(86_400))
}

pub(super) fn part(state: &App) -> Option<gtk::Box> {
    let day = today();
    let trip = state.catalog.trip_today(day).ok().flatten();
    SHOWN.replace(trip.as_ref().map(|trip| trip.album.clone()));
    let trip = trip?;
    let photos: HashMap<i64, Photo> = state
        .catalog
        .photos_everywhere(&Filter { album: Some(trip.album.clone()), ..Filter::default() })
        .unwrap_or_default()
        .into_iter()
        .map(|photo| (photo.id, photo))
        .collect();
    let part = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    part.set_homogeneous(true);
    part.set_margin_top(24);
    part.add_css_class("trip-today");
    let cover = cover(state, &trip, &photos);
    cover.set_valign(gtk::Align::Start);
    part.append(&cover);
    let said = gtk::Label::new(None);
    part.append(&the_day(state, &trip, &photos, day, &said));
    SAID.with_borrow(|now| now.set(Some(&said)));
    round(state, &trip.album, &said);
    Some(part)
}

pub(super) fn to_front(state: &App) {
    let album = SHOWN.with_borrow(Clone::clone);
    let state = state.clone();
    glib::spawn_future_local(async move {
        if let Some(album) = album {
            let said = SAID.with_borrow(glib::WeakRef::upgrade);
            match said {
                Some(said) => round_now(&state, &album, &said).await,
                None => drop(album_round::trip_now(&state, &album).await),
            }
        }
        album_round::now(&state).await;
    });
}

fn round(state: &App, album: &str, said: &gtk::Label) {
    let (state, album, said) = (state.clone(), album.to_string(), said.clone());
    glib::spawn_future_local(async move { round_now(&state, &album, &said).await });
}

async fn round_now(state: &App, album: &str, said: &gtk::Label) {
    let words = |state: &App, album: &str| state.catalog.album_days(album).unwrap_or_default();
    let before = words(state, album);
    let said = said.downgrade();
    {
        let now = album_round::trip_now(state, album).await;
        let Some(said) = said.upgrade() else { return };
        tell(state, &said, now);

        let field = said.prev_sibling();
        if words(state, album) != before && field.is_some_and(|field| field.focus_child().is_none()) {
            let old = said.ancestor(gtk::Box::static_type()).and_then(|day| day.ancestor(gtk::Box::static_type()));
            if let (Some(old), Some(new)) = (old.filter(|old| old.has_css_class("trip-today")), part(state)) {
                new.set_margin_start(old.margin_start());
                new.set_margin_end(old.margin_end());
                new.set_margin_bottom(old.margin_bottom());
                if let Some(column) = old.parent().and_downcast::<gtk::Box>() {
                    column.insert_child_after(&new, Some(&old));
                    column.remove(&old);
                }
            }
        }
    }
}

fn tell(state: &App, said: &gtk::Label, now: TripSaid) {
    let host = home::account(state).address.trim_start_matches("https://").trim_start_matches("http://").to_string();
    let text = match now {
        TripSaid::Kept => "Kept".to_string(),
        TripSaid::AtHome => format!("Kept \u{b7} at {}", home::NUMA_HOME),
        TripSaid::Unreached => {
            format!("Kept on this computer \u{b7} {} at {host} cannot be reached.", home::NUMA_HOME)
        }
    };
    said.set_text(&text);

    let unrouted = now == TripSaid::Unreached && !album_round::reached_from_away(state);
    if let Some(line) = said.next_sibling() {
        line.set_visible(unrouted);
    }
}

fn cover(state: &App, trip: &TripToday, photos: &HashMap<i64, Photo>) -> gtk::Button {
    let over = gtk::Overlay::new();
    over.set_size_request(-1, COVER);
    over.set_overflow(gtk::Overflow::Hidden);
    over.add_css_class("trip-today-cover");

    let newest = trip.photos.iter().rev().find_map(|photo| photos.get(&photo.id));
    match newest.filter(|_| trip.places.1 == 0) {
        Some(photo) => {
            let picture = gtk::Picture::new();
            picture.set_content_fit(gtk::ContentFit::Cover);
            picture.set_can_shrink(true);
            let (wanted, shown) = (picture.downgrade(), picture.clone());
            thumbnail::load_thumbnail_while(
                &photo.path,
                photo.mtime,
                pipeline::thumb_edge(state),
                state.catalog.edits_json(photo.id).ok().flatten(),
                None,
                move || wanted.upgrade().is_some(),
                move |texture| shown.set_paintable(Some(&texture)),
            );
            over.set_child(Some(&picture));
        }
        None => over.set_child(Some(&route(state, &trip.album))),
    }
    let scrim = gtk::Box::new(gtk::Orientation::Vertical, 8);
    scrim.add_css_class("trip-today-scrim");
    scrim.set_valign(gtk::Align::End);
    let line = |text: &str, class: &str| {
        let label = gtk::Label::new(Some(text));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.add_css_class(class);
        label
    };
    let mut first = vec![format!("Day {} of {}", trip.day, trip.of)];
    if let Some(here) = &trip.here {
        first.extend([here.clone(), "Here Now".to_string()]);
    }
    scrim.append(&line(&first.join(" \u{b7} "), "caption"));
    scrim.append(&line(&trip.name, "title-2"));
    let mut figures = Vec::new();
    if trip.places.1 > 0 {
        figures.push(format!("Places {} of {}", trip.places.0, trip.places.1));
    }
    if trip.km > 0 {
        figures.push(format!("{} km", numa::io::folder_card::grouped(trip.km)));
    }
    figures.push(places::photos(trip.count));
    if let Some((place, first)) = &trip.next {
        figures.push(format!("Next: {place}, {}", short_day(*first)));
    }
    scrim.append(&line(&figures.join(" \u{b7} "), "caption"));
    over.add_overlay(&scrim);
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("trip-today-open");
    button.set_child(Some(&over));
    button.set_tooltip_text(Some("Open the trip at today"));
    let (state, album, chapter, day) = (state.clone(), trip.album.clone(), trip.chapter.clone(), today());
    button.connect_clicked(move |_| {
        picker::show_place(&state, Place::Album(album.clone()));

        let (state, chapter) = (state.clone(), chapter.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            super::album_days::scroll_to(&state, chapter.as_deref(), day);
        });
    });
    button
}

fn route(state: &App, album: &str) -> gtk::DrawingArea {
    let today = today();
    let stops: Vec<(f64, f64, bool)> = state
        .catalog
        .chapters(album)
        .unwrap_or_default()
        .iter()
        .filter_map(|chapter| {
            let place = chapter.place.as_ref()?;
            let here = chapter.days.is_some_and(|(first, last)| first <= today && today <= last);
            Some((place.latitude, place.longitude, here))
        })
        .collect();
    let area = gtk::DrawingArea::new();
    area.set_hexpand(true);
    area.add_css_class("trip-today-route");
    area.set_draw_func(move |area, cr, width, height| {
        if stops.is_empty() {
            return;
        }
        let lat = |at: usize| stops[at].0;
        let lon = |at: usize| stops[at].1;
        let (south, north) = stops.iter().fold((f64::MAX, f64::MIN), |(lo, hi), stop| (lo.min(stop.0), hi.max(stop.0)));
        let (west, east) = stops.iter().fold((f64::MAX, f64::MIN), |(lo, hi), stop| (lo.min(stop.1), hi.max(stop.1)));

        let (left, top, right, bottom) = (40.0, 28.0, f64::from(width) - 40.0, f64::from(height) - 120.0);
        let scale = ((right - left) / (east - west).max(1e-6)).min((bottom - top) / (north - south).max(1e-6));
        let (mid_x, mid_y) = ((left + right) / 2.0, (top + bottom) / 2.0);
        let xy = |at: usize| {
            (mid_x + (lon(at) - (west + east) / 2.0) * scale, mid_y - (lat(at) - (south + north) / 2.0) * scale)
        };
        let here = stops.iter().position(|stop| stop.2).unwrap_or(stops.len());
        let ink = area.color();
        let (r, g, b) = (f64::from(ink.red()), f64::from(ink.green()), f64::from(ink.blue()));
        cr.set_line_width(2.0);
        for at in 1..stops.len() {
            let ((x1, y1), (x2, y2)) = (xy(at - 1), xy(at));
            let ahead = at > here;
            cr.set_source_rgba(r, g, b, if ahead { 0.45 } else { 1.0 });
            cr.set_dash(if ahead { &[2.0, 6.0] } else { &[] }, 0.0);
            cr.move_to(x1, y1);
            cr.line_to(x2, y2);
            let _ = cr.stroke();
        }
        cr.set_dash(&[], 0.0);
        for at in 0..stops.len() {
            let (x, y) = xy(at);
            cr.set_source_rgba(r, g, b, if at == here { 1.0 } else { 0.55 });
            cr.arc(x, y, if at == here { 7.0 } else { 4.0 }, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        }
    });
    area
}

fn the_day(state: &App, trip: &TripToday, photos: &HashMap<i64, Photo>, day: i64, said: &gtk::Label) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let label = gtk::Label::new(Some(&format!("TODAY \u{b7} {}", places::photos(trip.photos.len()).to_uppercase())));
    label.add_css_class("section-header");
    label.set_xalign(0.0);
    label.set_hexpand(true);
    head.append(&label);
    let me = home::account(state).name;
    let whose = |photo: &numa::io::trip_today::TodayPhoto| photo.whose.clone().unwrap_or_else(|| me.clone());
    let mut by: Vec<(String, usize)> = Vec::new();
    for photo in &trip.photos {
        let who = whose(photo);
        match by.iter_mut().find(|(have, _)| *have == who) {
            Some((_, n)) => *n += 1,
            None => by.push((who, 1)),
        }
    }
    if by.len() > 1 {
        let all = by.iter().map(|(who, n)| format!("{who} {n}")).collect::<Vec<_>>().join(" \u{b7} ");
        let caption = gtk::Label::new(Some(&all));
        caption.add_css_class("caption");
        caption.add_css_class("dim-label");
        head.append(&caption);
    }
    column.append(&head);
    if trip.photos.is_empty() {
        let none = gtk::Label::new(Some("No photos yet today."));
        none.add_css_class("dim-label");
        none.set_xalign(0.0);
        column.append(&none);
    } else {
        let grid = gtk::Grid::new();
        grid.set_column_homogeneous(true);
        grid.set_column_spacing(4);
        grid.set_row_spacing(4);
        let ids: Vec<i64> = trip.photos.iter().filter(|photo| photo.id > 0).map(|photo| photo.id).collect();
        for (at, photo) in trip.photos.iter().enumerate() {
            let tile = match photos.get(&photo.id) {
                Some(held) => album_page::tile(state, &trip.album, trip.chapter.as_deref().unwrap_or(""), held, Some(84)),
                None => album_page::home_tile(state, &trip.album, -photo.id),
            };
            if let Some(over) = tile.child().and_downcast::<gtk::Overlay>() {
                let who = whose(photo);
                let initial = gtk::Label::new(Some(&who.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()));
                initial.add_css_class("trip-today-who");
                initial.set_halign(gtk::Align::End);
                initial.set_valign(gtk::Align::End);
                initial.set_can_target(false);
                over.add_overlay(&initial);
                tile.set_tooltip_text(Some(&format!("Taken by {who}")));
            }
            if photo.id > 0 {
                let (state, ids, at) = (state.clone(), ids.clone(), ids.iter().position(|id| *id == photo.id).unwrap_or(0));
                tile.connect_clicked(move |_| today::open_these(&state, &ids, at));
            }
            grid.attach(&tile, (at % ACROSS) as i32, (at / ACROSS) as i32, 1, 1);
        }
        column.append(&grid);
    }
    let weekday = numa::io::album_export::day_name(day).split(' ').next().unwrap_or_default().to_string();
    let write = gtk::Label::new(Some(&format!("WRITE ABOUT {}", weekday.to_uppercase())));
    write.add_css_class("section-header");
    write.set_xalign(0.0);
    write.set_margin_top(8);
    column.append(&write);
    let (album, chapter) = (trip.album.clone(), trip.chapter.clone());
    let keep = {
        let (album, chapter, said) = (album.clone(), chapter.clone(), said.downgrade());

        let base = std::cell::RefCell::new(trip.report.clone());
        Box::new(move |state: &App, words: &str| {
            let stored = state
                .catalog
                .album_days(&album)
                .ok()
                .and_then(|days| days.into_iter().find(|have| have.day == day && have.chapter == chapter))
                .map(|have| have.text)
                .unwrap_or_default();
            let merged = match stored == *base.borrow() {
                true => words.to_string(),
                false => numa::io::paragraphs::merge(Some(&base.borrow()), words, &stored),
            };
            base.replace(words.to_string());
            let kept = state.catalog.set_day_report(&album, chapter.as_deref(), day, &merged);

            if let Some(said) = said.upgrade() {
                said.set_text("Kept");
            }

            let typed = TYPED.get() + 1;
            TYPED.set(typed);
            let (state, album, said) = (state.clone(), album.clone(), said.clone());
            glib::timeout_add_seconds_local_once(5, move || {
                if TYPED.get() == typed {
                    if let Some(said) = said.upgrade() {
                        round(&state, &album, &said);
                    }
                }
            });
            kept
        })
    };
    let left = {
        let (said, album) = (said.downgrade(), album.clone());
        Box::new(move |state: &App, _: &str, changed: bool| {
            if let (true, Some(said)) = (changed, said.upgrade()) {
                TYPED.set(TYPED.get() + 1);
                round(state, &album, &said);
            }
        })
    };
    let prompt = format!("Write about {weekday}");
    let field = text_field::field(state, &trip.report, &prompt, &format!("Report of {}", numa::io::album_export::day_name(day)), text_field::Kept { keep, left });
    field.add_css_class("trip-today-words");
    column.append(&field);
    said.add_css_class("caption");
    said.add_css_class("dim-label");
    said.set_xalign(0.0);
    said.set_text("Kept");
    column.append(said);

    let unrouted = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let words = gtk::Label::new(Some(&format!("{} cannot be reached from outside the house.", home::NUMA_HOME)));
    words.set_xalign(0.0);
    words.set_hexpand(true);
    words.set_wrap(true);
    let set_up = gtk::Button::with_label("Set Up…");
    set_up.add_css_class("flat");
    set_up.set_tooltip_text(Some("Only an admin can set this up."));
    let address = home::account(state).address;
    set_up.connect_clicked(move |button| {
        let at = format!("{}/#/reach", address.trim_end_matches('/'));
        gtk::UriLauncher::new(&at).launch(button.root().and_downcast_ref::<gtk::Window>(), gio::Cancellable::NONE, |_| {});
    });
    unrouted.append(&words);
    unrouted.append(&set_up);
    unrouted.set_visible(false);
    column.append(&unrouted);
    column
}

fn short_day(day: i64) -> String {
    glib::DateTime::from_unix_utc(day * 86_400 + 43_200)
        .and_then(|date| date.format("%a %-d %b"))
        .map(String::from)
        .unwrap_or_default()
}
