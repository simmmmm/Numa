use super::*;
use numa::io::album_page::DayLayout;
use numa::io::catalog::{AlbumChapter, AlbumKind, AlbumPage};

const DAY: i64 = 86_400;

pub(super) fn undo_toast(state: &App, words: &str, undo: impl Fn(&App) -> Result<(), String> + 'static) {
    let toast = adw::Toast::new(&glib::markup_escape_text(words));
    toast.set_button_label(Some("Undo"));
    let state_ = state.clone();
    toast.connect_button_clicked(move |_| {
        if let Err(err) = undo(&state_) {
            state_.toast(&err);
        }
        album_chapter::changed(&state_, &[]);
    });
    state.toasts.add_toast(toast);
}

pub(super) fn move_to(state: &App, key: &str, to: usize) {
    let Some(chapter) = state.catalog.chapter(key).ok().flatten() else { return };
    let from = state
        .catalog
        .chapters(&chapter.album)
        .unwrap_or_default()
        .iter()
        .position(|have| have.key == key)
        .unwrap_or_default();
    if from == to {
        return;
    }
    if let Err(err) = state.catalog.move_chapter(key, to) {
        return state.toast(&err);
    }
    album_chapter::changed(state, &[]);
    let key = key.to_string();
    undo_toast(state, &format!("{} moved", chapter.name), move |state| state.catalog.move_chapter(&key, from));
}

const DRAGGED: &str = "numa-chapter:";

pub(super) fn drag_chapter(key: &str, on: &impl IsA<gtk::Widget>) {
    let source = gtk::DragSource::new();
    source.set_actions(gtk::gdk::DragAction::MOVE);
    let dragged = format!("{DRAGGED}{key}");
    source.connect_prepare(move |_, _, _| Some(gtk::gdk::ContentProvider::for_value(&dragged.to_value())));
    source.connect_drag_begin(|source, _| {
        if let Some(widget) = source.widget() {
            source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&widget))), 16, 16);
        }
    });
    on.add_controller(source);
}

pub(super) fn drop_chapter(state: &App, at: usize, on: &impl IsA<gtk::Widget>) {
    let target = gtk::DropTarget::new(String::static_type(), gtk::gdk::DragAction::MOVE);
    let shown = on.as_ref().downgrade();
    target.connect_enter(move |_, _, _| {
        if let Some(widget) = shown.upgrade() {
            widget.add_css_class("album-drop");
        }
        gtk::gdk::DragAction::MOVE
    });
    let shown = on.as_ref().downgrade();
    target.connect_leave(move |_| {
        if let Some(widget) = shown.upgrade() {
            widget.remove_css_class("album-drop");
        }
    });
    let (state, shown) = (state.clone(), on.as_ref().downgrade());
    target.connect_drop(move |_, value, _, _| {
        if let Some(widget) = shown.upgrade() {
            widget.remove_css_class("album-drop");
        }
        let Some(key) = value.get::<String>().ok().and_then(|said| said.strip_prefix(DRAGGED).map(str::to_string))
        else {
            return false;
        };

        let state = state.clone();
        glib::idle_add_local_once(move || move_to(&state, &key, at));
        true
    });
    on.add_controller(target);
}

pub(super) fn range_button(state: &App, page: &AlbumPage, chapter: &AlbumChapter) -> Option<gtk::Button> {
    let words = album_words::range(chapter)?;
    let button = gtk::Button::with_label(&words);
    button.add_css_class("flat");
    button.add_css_class("album-range");
    button.add_css_class("numeric");
    button.set_halign(gtk::Align::Start);
    button.set_tooltip_text(Some("Set Dates…"));
    let (state, key, wedding) = (state.clone(), chapter.key.clone(), page.kind == AlbumKind::Wedding);
    button.connect_clicked(move |_| ask_range(&state, &key, wedding));
    Some(button)
}

pub(super) struct When {
    pub(super) calendar: gtk::Calendar,
    pub(super) hour: gtk::SpinButton,
    pub(super) minute: gtk::SpinButton,
    clock: gtk::Box,
}

pub(super) fn when(heading: &str, at: i64) -> (gtk::Box, When) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    column.append(&kit::section_header(heading));
    let calendar = gtk::Calendar::new();
    if let Ok(date) = glib::DateTime::from_unix_utc(at.div_euclid(DAY) * DAY) {
        calendar.select_day(&date);
    }
    column.append(&calendar);
    let spin = |most: f64, now: i64, name: &str| {
        let spin = gtk::SpinButton::with_range(0.0, most, 1.0);
        spin.set_value(now as f64);
        spin.set_numeric(true);
        spin.set_wrap(true);
        spin.connect_output(|spin| {
            spin.set_text(&format!("{:02}", spin.value() as i64));
            glib::Propagation::Stop
        });
        spin.update_property(&[gtk::accessible::Property::Label(name)]);
        spin
    };
    let seconds = at.rem_euclid(DAY);
    let hour = spin(23.0, seconds / 3_600, &format!("{heading}, hour"));
    let minute = spin(59.0, seconds % 3_600 / 60, &format!("{heading}, minute"));
    let clock = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    clock.append(&hour);
    clock.append(&gtk::Label::new(Some(":")));
    clock.append(&minute);
    column.append(&clock);
    (column, When { calendar, hour, minute, clock })
}

impl When {
    fn day(&self) -> i64 {
        day_of(&self.calendar.date())
    }

    pub(super) fn at(&self, end: bool) -> i64 {
        self.day() * DAY + self.hour.value() as i64 * 3_600 + self.minute.value() as i64 * 60 + if end { 59 } else { 0 }
    }
}

pub(super) fn ask_range(state: &App, key: &str, wedding: bool) {
    let Some(chapter) = state.catalog.chapter(key).ok().flatten() else { return };

    let near = || state.catalog.picker_day(&chapter.album, key).ok().flatten().map(|day| day * DAY + 11 * 3_600);
    let today = || glib::DateTime::now_local().map_or(0, |now| now.to_unix() + now.utc_offset().as_seconds());
    let (from_at, to_at) = match (chapter.times, chapter.days) {
        (Some((starts, ends)), _) => (starts, ends),
        (None, Some((first, last))) => (first * DAY + 11 * 3_600, last * DAY + 14 * 3_600),
        (None, None) => {
            let at = near().unwrap_or_else(today);
            (at, at + 3 * 3_600)
        }
    };
    let chips = kit::chip_row();
    chips.set_halign(gtk::Align::Center);
    let dates = gtk::ToggleButton::with_label("Dates");
    let timed = gtk::ToggleButton::with_label("Dates and Times");
    timed.set_group(Some(&dates));
    chips.append(&dates);
    chips.append(&timed);
    let ((from_column, from), (to_column, to)) = (when("From", from_at), when("To", to_at));
    let columns = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    columns.append(&from_column);
    columns.append(&to_column);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.append(&chips);
    body.append(&columns);

    let to_calendar = to.calendar.clone();
    from.calendar.connect_day_selected(move |from| {
        if day_of(&to_calendar.date()) < day_of(&from.date()) {
            to_calendar.select_day(&from.date());
        }
    });
    let clocks = [from.clock.clone(), to.clock.clone()];
    timed.connect_toggled(move |timed| clocks.iter().for_each(|clock| clock.set_visible(timed.is_active())));
    timed.set_active(true);
    if chapter.times.is_some() || wedding {
        timed.set_active(true)
    } else {
        dates.set_active(true)
    }
    let ask = adw::AlertDialog::new(Some("Set Dates"), Some(&chapter.name));
    ask.set_extra_child(Some(&body));
    ask.add_response("cancel", "Cancel");
    if chapter.days.is_some() {
        ask.add_response("clear", "Clear Dates");
    }
    ask.add_response("set", "Set");
    ask.set_default_response(Some("set"));
    ask.set_close_response("cancel");
    let page_root = state.libraries.album.root.clone();
    let (state, key, name, old) = (state.clone(), key.to_string(), chapter.name.clone(), (chapter.days, chapter.times));
    ask.connect_response(None, move |_, response| {
        let (words, done) = match response {
            "clear" => (format!("Dates cleared for {name}"), state.catalog.set_chapter_days(&key, None)),
            "set" if timed.is_active() && to.at(true) < from.at(false) => return state.toast("To comes before From."),
            "set" if timed.is_active() => (
                format!("Times set for {name}"),
                state.catalog.set_chapter_times(&key, Some((from.at(false), to.at(true)))),
            ),
            "set" if to.day() < from.day() => return state.toast("To comes before From."),
            "set" => {
                (format!("Dates set for {name}"), state.catalog.set_chapter_days(&key, Some((from.day(), to.day()))))
            }
            _ => return,
        };
        if let Err(err) = done {
            return state.toast(&err);
        }
        album_chapter::changed(&state, &[]);
        let key = key.clone();
        undo_toast(&state, &words, move |state| state.catalog.set_chapter_span(&key, old.0, old.1));
    });
    ask.present(Some(&page_root));
}

pub(super) fn times_offer(state: &App, page: &AlbumPage) -> Option<gtk::Box> {
    if page.layout.times.is_empty() {
        return None;
    }
    let n = page.layout.times.len();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("album-offer");
    let said = gtk::Label::new(Some(&if n == 1 {
        "Times for 1 chapter".to_string()
    } else {
        format!("Times for {n} chapters")
    }));
    said.add_css_class("heading");
    said.add_css_class("numeric");
    said.set_xalign(0.0);
    let reason = gtk::Label::new(Some("From the pauses between photos"));
    reason.add_css_class("caption");
    reason.add_css_class("dim-label");
    reason.set_xalign(0.0);
    let words = gtk::Box::new(gtk::Orientation::Vertical, 0);
    words.set_hexpand(true);
    words.set_valign(gtk::Align::Center);
    words.append(&said);
    words.append(&reason);
    row.append(&words);
    let chips = kit::chip_row();
    chips.set_valign(gtk::Align::Center);
    let set = gtk::Button::with_label("Set Times");
    let (state, times) = (state.clone(), page.layout.times.clone());
    set.connect_clicked(move |_| {
        if let Err(err) =
            times.iter().try_for_each(|(key, first, last)| state.catalog.set_chapter_times(key, Some((*first, *last))))
        {
            return state.toast(&err);
        }
        album_chapter::changed(&state, &[]);
        let keys: Vec<String> = times.iter().map(|(key, _, _)| key.clone()).collect();
        let words = if keys.len() == 1 {
            "Times set for 1 chapter".to_string()
        } else {
            format!("Times set for {} chapters", keys.len())
        };
        undo_toast(&state, &words, move |state| {
            keys.iter().try_for_each(|key| state.catalog.set_chapter_days(key, None))
        });
    });
    chips.append(&set);
    row.append(&chips);
    Some(row)
}

pub(super) fn day_name(state: &App, album: &str, chapter: Option<&str>, day: &DayLayout) -> gtk::Widget {
    let words = numa::io::album_export::day_name(day.day);
    if day.count > 0 {
        let name = gtk::Label::new(Some(&words));
        name.add_css_class("album-day-name");
        return name.upcast();
    }
    let button = gtk::Button::with_label(&words);
    button.add_css_class("flat");
    button.add_css_class("album-day-name");
    button.add_css_class("album-day-date");
    button.set_tooltip_text(Some("Change Date…"));
    let (state, album, chapter, number) = (state.clone(), album.to_string(), chapter.map(str::to_string), day.day);
    button.connect_clicked(move |_| ask_date(&state, &album, chapter.as_deref(), number));
    button.upcast()
}

pub(super) fn day_menu(album: &str, chapter: Option<&str>, day: &DayLayout, trip: bool) -> Option<gtk::MenuButton> {
    let target = format!("{album}|{}|{}", chapter.unwrap_or_default(), day.day);
    let menu = gio::Menu::new();
    let items = [

        ("Share as Card…", "album.share-day-card", trip && day.count > 0),
        ("Change Date…", "album.change-day-date", day.count == 0),
        ("Remove Day", "album.remove-day", day.removable),

        ("Reset to Time Order", "album.reset-day-order", day.ordered),
    ];
    for (label, action, _) in items.iter().filter(|(_, _, shown)| *shown) {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some(action), Some(&target.to_variant()));
        menu.append_item(&item);
    }
    if menu.n_items() == 0 {
        return None;
    }
    let button = gtk::MenuButton::new();
    button.set_icon_name("view-more-symbolic");
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    let more = format!("More for {}", numa::io::album_export::day_name(day.day));
    button.set_tooltip_text(Some(&more));
    button.update_property(&[gtk::accessible::Property::Label(&more)]);
    button.set_menu_model(Some(&menu));
    Some(button)
}

fn named(target: &str) -> Option<(String, Option<String>, i64)> {
    let mut parts = target.splitn(3, '|');
    let (album, chapter, day) = (parts.next()?, parts.next()?, parts.next()?.parse().ok()?);
    Some((album.to_string(), Some(chapter.to_string()).filter(|key| !key.is_empty()), day))
}

pub(super) fn actions(state: &App, group: &gio::SimpleActionGroup) {

    album_cover::actions(state, group);
    let day_action = |name: &str, run: fn(&App, &str, Option<&str>, i64)| {
        let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
        let state = state.clone();
        action.connect_activate(move |_, target| {
            if let Some((album, chapter, day)) =
                target.and_then(|target| target.get::<String>()).as_deref().and_then(named)
            {
                run(&state, &album, chapter.as_deref(), day);
            }
        });
        group.add_action(&action);
    };
    day_action("change-day-date", ask_date);
    day_action("remove-day", remove_day);
    day_action("reset-day-order", day_order::reset);
    day_action("add-day", |state, album, chapter, _| add_day(state, album, chapter));
}

pub(super) fn add_day(state: &App, album: &str, chapter: Option<&str>) {
    let day = match state.catalog.add_next_day(album, chapter) {
        Ok(day) => day,
        Err(err) => return state.toast(&err),
    };
    let key = chapter.map(str::to_string);
    state.libraries.album.focus_day.replace(Some((key.clone(), day)));
    album_chapter::changed(state, &[]);
    let album = album.to_string();
    undo_toast(state, &format!("{} added", numa::io::album_export::day_name(day)), move |state| {
        state.catalog.take_day(&album, key.as_deref(), day).map(|_| ())
    });
}

fn remove_day(state: &App, album: &str, chapter: Option<&str>, day: i64) {
    state.libraries.album.focus_day.replace(None);
    let removed = match state.catalog.take_day(album, chapter, day) {
        Ok(removed) => removed,
        Err(err) => return state.toast(&err),
    };
    album_chapter::changed(state, &removed.photos);
    let mut words = format!("{} removed", numa::io::album_export::day_name(day));
    match removed.photos.len() {
        0 => {}
        1 => words.push_str(" · 1 photo back in the album"),
        n => words.push_str(&format!(" · {} photos back in the album", places::grouped(n as i64))),
    }
    let album = album.to_string();
    undo_toast(state, &words, move |state| state.catalog.put_back_day(&album, &removed));
}

fn ask_date(state: &App, album: &str, chapter: Option<&str>, day: i64) {
    let calendar = gtk::Calendar::new();
    if let Ok(date) = glib::DateTime::from_unix_utc(day * DAY) {
        calendar.select_day(&date);
    }
    let ask = adw::AlertDialog::new(Some("Change Date"), Some(&numa::io::album_export::day_name(day)));
    ask.set_extra_child(Some(&calendar));
    ask.add_response("cancel", "Cancel");
    ask.add_response("change", "Change");
    ask.set_default_response(Some("change"));
    ask.set_close_response("cancel");
    let page_root = state.libraries.album.root.clone();
    let (state, album, chapter) = (state.clone(), album.to_string(), chapter.map(str::to_string));
    ask.connect_response(None, move |_, response| {
        if response != "change" {
            return;
        }
        let to = day_of(&calendar.date());
        match state.catalog.move_day(&album, chapter.as_deref(), day, to) {
            Ok(()) => {

                if state.libraries.album.focus_day.borrow().as_ref() == Some(&(chapter.clone(), day)) {
                    state.libraries.album.focus_day.replace(Some((chapter.clone(), to)));
                }
                album_chapter::changed(&state, &[]);
            }
            Err(err) => state.toast(&err),
        }
    });
    ask.present(Some(&page_root));
}

pub(super) fn day_of(date: &glib::DateTime) -> i64 {
    glib::DateTime::from_utc(date.year(), date.month(), date.day_of_month(), 0, 0, 0.0)
        .map_or(0, |utc| utc.to_unix().div_euclid(DAY))
}
