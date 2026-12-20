use super::*;
use numa::io::album_page::{DateSlot, PlaceDates};
use std::collections::HashSet;

const TILE: (i32, i32) = (148, 70);

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{} {}", places::grouped(count as i64), if count == 1 { one } else { many })
}

fn summary(ticked: &HashSet<(String, i64)>, places: &[PlaceDates]) -> String {
    let all: usize = places.iter().map(|place| place.dates.len()).sum();
    format!(
        "{} · {}",
        plural(ticked.len(), "day written", "days written"),
        plural(all.saturating_sub(ticked.len()), "date free", "dates free")
    )
}

fn span(place: &PlaceDates) -> String {
    match place.days {
        Some((first, last)) if first == last => album_words::short_day(first),
        Some((first, last)) => album_words::days_span(first, last, false),
        None => "No dates yet".to_string(),
    }
}

pub(super) fn ask(state: &App, window: &adw::ApplicationWindow, album: &str) {
    let places = match state.catalog.place_dates(album) {
        Ok(places) => places,
        Err(err) => return state.toast(&err),
    };
    let photos: HashMap<i64, Photo> = state
        .catalog
        .photos_everywhere(&Filter { album: Some(album.to_string()), ..Filter::default() })
        .unwrap_or_default()
        .into_iter()
        .map(|photo| (photo.id, photo))
        .collect();
    let ticked: Rc<RefCell<HashSet<(String, i64)>>> = Rc::new(RefCell::new(
        places
            .iter()
            .flat_map(|place| {
                place.dates.iter().filter(|slot| slot.added).map(|slot| (place.chapter.clone(), slot.day))
            })
            .collect(),
    ));
    let places = Rc::new(places);

    let dialog = adw::Dialog::new();
    dialog.set_title("Days of the Trip");
    dialog.set_content_width(1000);
    dialog.set_content_height(800);
    let done = kit::primary_button("Done");

    let intro =
        gtk::Label::new(Some("Click a date to write about it. Your places and their dates set which dates are here."));
    intro.set_wrap(true);
    intro.set_xalign(0.0);
    intro.add_css_class("dim-label");
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.set_margin_top(4);
    column.set_margin_bottom(16);
    column.set_margin_start(32);
    column.set_margin_end(32);
    column.append(&intro);

    let count = gtk::Label::new(Some(&summary(&ticked.borrow(), &places)));
    count.set_xalign(0.0);
    count.add_css_class("dim-label");
    count.add_css_class("numeric");

    for place in places.iter() {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let name = gtk::Label::new(Some(&place.name));
        name.add_css_class("heading");
        let when = gtk::Label::new(Some(&span(place)));
        when.add_css_class("dim-label");
        when.add_css_class("numeric");
        head.append(&name);
        head.append(&when);
        column.append(&head);
        if place.dates.is_empty() {

            let set = gtk::Button::with_label("Set Dates…");
            set.set_halign(gtk::Align::Start);
            let (state, key, dialog, ticked, places) =
                (state.clone(), place.chapter.clone(), dialog.clone(), ticked.clone(), places.clone());
            let album = album.to_string();
            set.connect_clicked(move |_| {
                apply(&state, &album, &ticked.borrow(), &places);
                dialog.close();
                album_dates::ask_range(&state, &key, false);
            });
            column.append(&set);
            continue;
        }
        let tiles = gtk::FlowBox::new();
        tiles.set_selection_mode(gtk::SelectionMode::None);
        tiles.set_homogeneous(true);
        tiles.set_column_spacing(8);
        tiles.set_row_spacing(8);
        tiles.set_max_children_per_line(6);
        tiles.set_halign(gtk::Align::Start);
        for slot in &place.dates {
            let (ticked_, count_, places_) = (ticked.clone(), count.downgrade(), places.clone());
            tiles.append(&tile(
                state,
                slot,
                slot.photo.and_then(|id| photos.get(&id)),
                (place.chapter.clone(), slot.day),
                ticked.clone(),
                move || {
                    if let Some(count) = count_.upgrade() {
                        count.set_text(&summary(&ticked_.borrow(), &places_));
                    }
                },
            ));
        }
        column.append(&tiles);
    }

    let add_place = gtk::Button::new();
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    inner.append(&gtk::Image::from_icon_name("list-add-symbolic"));
    inner.append(&gtk::Label::new(Some("Add a Place…")));
    add_place.set_child(Some(&inner));
    add_place.set_halign(gtk::Align::Start);
    add_place.add_css_class("add-days-place-button");
    {
        let (state, album, dialog, ticked, places) =
            (state.clone(), album.to_string(), dialog.clone(), ticked.clone(), places.clone());
        add_place.connect_clicked(move |_| {
            apply(&state, &album, &ticked.borrow(), &places);
            dialog.close();
            focus_place_field(&state);
        });
    }
    column.append(&add_place);

    let scroll =
        gtk::ScrolledWindow::builder().child(&column).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    let foot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    foot.set_margin_start(32);
    foot.set_margin_end(32);
    foot.set_margin_top(12);
    foot.set_margin_bottom(16);
    foot.append(&count);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&kit::dialog_header(&dialog, &done));
    view.set_content(Some(&scroll));
    view.add_bottom_bar(&foot);
    dialog.set_child(Some(&view));
    {
        let (state, album, dialog) = (state.clone(), album.to_string(), dialog.downgrade());
        done.connect_clicked(move |_| {
            apply(&state, &album, &ticked.borrow(), &places);
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
    }
    dialog.present(Some(window));
}

fn tile(
    state: &App,
    slot: &DateSlot,
    photo: Option<&Photo>,
    key: (String, i64),
    ticked: Rc<RefCell<HashSet<(String, i64)>>>,
    toggled: impl Fn() + 'static,
) -> gtk::Button {
    let frame = gtk::Overlay::new();
    frame.set_size_request(TILE.0, TILE.1);
    frame.add_css_class("add-days-tile");
    frame.set_overflow(gtk::Overflow::Hidden);

    let face: gtk::Widget = match (photo, slot.line.is_empty()) {
        (Some(photo), _) => {
            let picture = gtk::Picture::new();
            picture.set_content_fit(gtk::ContentFit::Cover);
            let shown = picture.downgrade();
            thumbnail::load_thumbnail_while(
                &photo.path,
                photo.mtime,
                320,
                state.catalog.edits_json(photo.id).ok().flatten(),
                None,
                move || shown.upgrade().is_some(),
                {
                    let shown = picture.downgrade();
                    move |texture| {
                        if let Some(picture) = shown.upgrade() {
                            picture.set_paintable(Some(&texture));
                        }
                    }
                },
            );
            picture.upcast()
        }
        (None, false) => {
            let line = gtk::Label::new(Some(&slot.line));
            line.set_wrap(true);
            line.set_lines(2);
            line.set_max_width_chars(1);
            line.set_ellipsize(gtk::pango::EllipsizeMode::End);
            line.set_xalign(0.0);
            line.set_valign(gtk::Align::Start);
            line.add_css_class("add-days-line");
            line.upcast()
        }
        (None, true) => gtk::Image::from_icon_name("list-add-symbolic").upcast(),
    };
    frame.set_child(Some(&face));
    let check = gtk::Image::from_icon_name("object-select-symbolic");
    check.add_css_class("add-days-check");
    check.set_halign(gtk::Align::End);
    check.set_valign(gtk::Align::Start);
    frame.add_overlay(&check);
    let date = gtk::Label::new(Some(&album_words::short_day(slot.day)));
    date.set_xalign(0.0);
    date.add_css_class("add-days-date");
    let tile = gtk::Box::new(gtk::Orientation::Vertical, 4);

    let high = adw::Clamp::builder()
        .orientation(gtk::Orientation::Vertical)
        .maximum_size(TILE.1)
        .tightening_threshold(TILE.1)
        .child(&frame)
        .build();
    tile.append(&adw::Clamp::builder().maximum_size(TILE.0).tightening_threshold(TILE.0).child(&high).build());
    tile.append(&date);
    let button = gtk::Button::new();
    button.set_child(Some(&tile));
    button.add_css_class("flat");
    button.add_css_class("add-days-button");
    let words = numa::io::album_export::day_name(slot.day);
    let show = {
        let (button, check, ticked, key, words) =
            (button.downgrade(), check.downgrade(), ticked.clone(), key.clone(), words.clone());
        move || {
            let on = ticked.borrow().contains(&key);
            if let (Some(button), Some(check)) = (button.upgrade(), check.upgrade()) {
                check.set_visible(on);
                if on {
                    button.add_css_class("added")
                } else {
                    button.remove_css_class("added")
                }
                button.set_tooltip_text(Some(if on { "Skip this day" } else { "Add this day" }));
                button.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{words}, {}",
                    if on { "added" } else { "free" }
                ))]);
            }
        }
    };
    show();
    let ticked_ = ticked.clone();
    button.connect_clicked(move |_| {
        {
            let mut ticked = ticked_.borrow_mut();
            if !ticked.remove(&key) {
                ticked.insert(key.clone());
            }
        }
        show();
        toggled();
    });
    button
}

fn apply(state: &App, album: &str, ticked: &HashSet<(String, i64)>, places: &[PlaceDates]) {
    let was: HashSet<(String, i64)> = places
        .iter()
        .flat_map(|place| place.dates.iter().filter(|slot| slot.added).map(|slot| (place.chapter.clone(), slot.day)))
        .collect();
    if *ticked == was {
        return;
    }
    let wanted: Vec<(String, i64)> = ticked.iter().cloned().collect();
    let changed = match state.catalog.set_added_days(album, &wanted) {
        Ok(changed) => changed,
        Err(err) => return state.toast(&err),
    };
    let moved: Vec<i64> = changed.removed.iter().flat_map(|removed| removed.photos.clone()).collect();
    album_chapter::changed(state, &moved);
    let words = match (changed.added.len(), changed.removed.len()) {
        (added, 0) => format!("{} added", plural(added, "day", "days")),
        (0, removed) => format!("{} removed", plural(removed, "day", "days")),
        (added, removed) => {
            format!("{} added · {} removed", plural(added, "day", "days"), places::grouped(removed as i64))
        }
    };
    let toast = adw::Toast::new(&glib::markup_escape_text(&words));
    toast.set_button_label(Some("Undo"));
    let (state_, album) = (state.clone(), album.to_string());
    toast.connect_button_clicked(move |_| {
        if let Err(err) = state_.catalog.undo_added_days(&album, &changed) {
            state_.toast(&err);
        }
        album_chapter::changed(&state_, &[]);
    });
    state.toasts.add_toast(toast);
}

fn focus_place_field(state: &App) {
    let root = state.libraries.album.root.clone();
    glib::idle_add_local_once(move || {
        let mut next = root.first_child();
        let mut stack = Vec::new();
        while let Some(widget) = next {
            if widget.has_css_class("album-add") {
                widget.grab_focus();
                return;
            }
            stack.extend(widget.next_sibling());
            next = widget.first_child().or_else(|| stack.pop());
        }
    });
}
