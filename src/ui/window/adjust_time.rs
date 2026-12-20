use super::*;
use numa::io::catalog::library_of;

fn zones() -> Vec<String> {
    let mut minutes: Vec<i64> = (-24..=28).map(|half| half * 30).collect();
    minutes.extend([5 * 60 + 45, 8 * 60 + 45, 12 * 60 + 45]);
    minutes.sort_unstable();
    minutes
        .into_iter()
        .map(|at| format!("{}{:02}:{:02}", if at < 0 { '-' } else { '+' }, at.abs() / 60, at.abs() % 60))
        .collect()
}

fn shown(seconds: i64) -> String {
    glib::DateTime::from_unix_utc(seconds)
        .and_then(|at| at.format("%b %-d, %Y %H:%M"))
        .map_or_else(|_| String::new(), |text| text.to_string())
}

pub(super) fn install(state: &App, window: &adw::ApplicationWindow) {
    let action = gio::SimpleAction::new("photo-time", None);
    action.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| {

            let ids = match state.stack.visible_child_name().as_deref() == Some("editor") {
                true => state.open.borrow().as_ref().and_then(|photo| match &photo.source {
                    Source::Photo { id, .. } => Some(vec![*id]),
                    Source::Bracket { .. } => None,
                }),
                false => Some(selected_ids(&state)),
            };
            match ids.filter(|ids| !ids.is_empty()) {
                Some(ids) => ask(&state, &window, ids),
                None => state.toast("A merged image has no place in the catalog yet"),
            }
        }
    ));
    window.add_action(&action);
}

enum Asked {
    Set(i64),
    Shift(i64),
    Reset,
}

fn ask(state: &App, window: &adw::ApplicationWindow, ids: Vec<i64>) {
    let Some(first) = state.catalog.clock_of(ids[0]) else { return };
    let first_taken = first.taken.or_else(|| state.catalog.file_of(ids[0]).map(|(_, mtime)| mtime)).unwrap_or_default();
    let adjusted = state.catalog.times_of(&ids).unwrap_or_default().iter().any(Option::is_some);

    let chips = kit::chip_row();
    chips.set_halign(gtk::Align::Center);
    let set = gtk::ToggleButton::with_label("Set");
    let shift = gtk::ToggleButton::with_label("Shift");
    shift.set_group(Some(&set));
    chips.append(&set);
    chips.append(&shift);

    let (set_column, when) = album_dates::when("Date and Time", first_taken);
    let amounts = gtk::Box::new(gtk::Orientation::Vertical, 8);
    amounts.append(&kit::section_header("Shift by"));
    let amount = |name: &str, most: f64| {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let spin = gtk::SpinButton::with_range(-most, most, 1.0);
        spin.set_numeric(true);
        spin.update_property(&[gtk::accessible::Property::Label(name)]);
        let label = gtk::Label::new(Some(name));
        label.set_xalign(0.0);
        label.set_hexpand(true);
        row.append(&label);
        row.append(&spin);
        amounts.append(&row);
        spin
    };
    let (days, hours, minutes) = (amount("Days", 3650.0), amount("Hours", 23.0), amount("Minutes", 59.0));
    let hint = gtk::Label::new(Some("Negative moves them earlier."));
    hint.add_css_class("dim-label");
    hint.add_css_class("caption");
    hint.set_xalign(0.0);
    amounts.append(&hint);

    let zones = zones();
    let mut names = vec!["Keep Each Photo's".to_string(), "None".to_string()];
    names.extend(zones.iter().map(|zone| format!("UTC{zone}")));
    let zone = gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
    zone.update_property(&[gtk::accessible::Property::Label("Time Zone")]);
    if let Some(at) = first.zone.as_ref().and_then(|own| zones.iter().position(|zone| zone == own)) {
        zone.set_selected(at as u32 + 2);
    }
    let zone_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let zone_label = gtk::Label::new(Some("Time Zone"));
    zone_label.set_xalign(0.0);
    zone_label.set_hexpand(true);
    zone_row.append(&zone_label);
    zone_row.append(&zone);

    let preview = gtk::Label::new(None);
    preview.add_css_class("dim-label");
    preview.set_wrap(true);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.append(&chips);
    body.append(&set_column);
    body.append(&amounts);
    body.append(&zone_row);
    body.append(&preview);

    let when = Rc::new(when);
    let asked: Rc<dyn Fn() -> Asked> = {
        let (set, when, days, hours, minutes) =
            (set.clone(), when.clone(), days.clone(), hours.clone(), minutes.clone());
        Rc::new(move || match set.is_active() {
            true => Asked::Set(when.at(false)),
            false => {
                Asked::Shift(days.value() as i64 * 86_400 + hours.value() as i64 * 3_600 + minutes.value() as i64 * 60)
            }
        })
    };

    let count = ids.len();
    let say: Rc<dyn Fn()> = {
        let (asked, preview, set, set_column, amounts) =
            (asked.clone(), preview.clone(), set.clone(), set_column.clone(), amounts.clone());
        Rc::new(move || {
            set_column.set_visible(set.is_active());
            amounts.set_visible(!set.is_active());
            let to = match asked() {
                Asked::Set(at) => at,
                Asked::Shift(by) => first_taken + by,
                Asked::Reset => first_taken,
            };
            let more = if count > 1 { format!(" \u{b7} {count} photos") } else { String::new() };
            preview.set_text(&format!("{} \u{2192} {}{more}", shown(first_taken), shown(to)));
        })
    };
    let again = say.clone();
    set.connect_toggled(move |_| again());
    for spin in [&days, &hours, &minutes, &when.hour, &when.minute] {
        let again = say.clone();
        spin.connect_value_changed(move |_| again());
    }
    let again = say.clone();
    when.calendar.connect_day_selected(move |_| again());
    set.set_active(true);
    say();

    let heading =
        if count == 1 { "Adjust Date and Time".to_string() } else { format!("Adjust Date and Time of {count} Photos") };
    let dialog =
        adw::AlertDialog::new(Some(&heading), Some("Kept in the catalogue. The original file is not changed."));
    dialog.set_extra_child(Some(&body));
    dialog.add_response("cancel", "Cancel");
    if adjusted {
        dialog.add_response("reset", "Reset to the File's Time");
    }
    dialog.add_response("adjust", "Adjust");
    dialog.set_default_response(Some("adjust"));
    dialog.set_close_response("cancel");
    let state = state.clone();
    dialog.connect_response(None, move |_, response| {
        let wanted = match response {
            "adjust" => asked(),
            "reset" => Asked::Reset,
            _ => return,
        };

        let zone = match zone.selected() {
            0 => None,
            1 => Some(String::new()),
            at => zones.get(at as usize - 2).cloned(),
        };
        adjust(&state, &ids, wanted, zone.as_deref());
    });
    dialog.present(Some(window));
}

fn adjust(state: &App, ids: &[i64], asked: Asked, zone: Option<&str>) {
    let before = match state.catalog.times_of(ids) {
        Ok(before) => before,
        Err(err) => return state.toast(&err),
    };
    let (done, said) = match asked {
        Asked::Set(at) => (state.catalog.set_time(ids, at, zone), "Date and time set"),
        Asked::Shift(by) => (state.catalog.shift_time(ids, by, zone), "Date and time shifted"),
        Asked::Reset => (state.catalog.reset_time(ids), "Back to the file's time"),
    };
    if let Err(err) = done {
        return state.toast(&err);
    }
    moved(state, ids);
    let said = if ids.len() > 1 { format!("{said} for {} photos", ids.len()) } else { said.to_string() };
    let toast = adw::Toast::new(&glib::markup_escape_text(&said));
    toast.set_button_label(Some("Undo"));
    let ids = ids.to_vec();
    toast.connect_button_clicked(glib::clone!(
        #[strong]
        state,
        move |_| match state.catalog.put_times(&ids, &before) {
            Ok(()) => moved(&state, &ids),
            Err(err) => state.toast(&err),
        }
    ));
    state.toasts.add_toast(toast);
}

fn moved(state: &App, ids: &[i64]) {
    reload_grid(state);
    refresh_info(state);
    let libraries: std::collections::BTreeSet<i64> = ids.iter().map(|&id| library_of(id)).collect();
    for library in libraries {
        if let Err(err) = numa::io::analysis::regroup_bursts(&state.catalog, library) {
            log::warn!("could not group the bursts again after a time was set: {err}");
        }
        home_sync::edited(state, library);
    }
}
