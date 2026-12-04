use super::*;
use numa::io::catalog::{AlbumChapter, Photo};

const PRINT: i32 = 120;

#[derive(Clone)]
pub(super) struct Into {
    pub album: String,
    pub album_name: String,
    pub chapter: Option<AlbumChapter>,
    pub day: Option<i64>,
}

impl Into {
    fn name(&self) -> String {
        match (&self.chapter, self.day) {
            (_, Some(day)) => numa::io::album_export::day_name(day),
            (Some(chapter), None) => chapter.name.clone(),
            (None, None) => self.album_name.clone(),
        }
    }

    fn reason(&self) -> String {
        match (&self.chapter, self.day) {
            (_, Some(_)) => "Taken that day".to_string(),
            (Some(chapter), None) => match (&chapter.place, chapter.days) {
                (Some(place), _) => format!("Taken in {} or on its days, the nearest first", place.name),
                (None, Some(_)) => "Taken on these days".to_string(),
                (None, None) => "Taken during the trip".to_string(),
            },
            (None, None) => "Taken during the trip".to_string(),
        }
    }
}

pub(super) fn button(state: &App, into: Into) -> gtk::Button {
    let button = gtk::Button::new();
    if into.day.is_some() {
        button.set_icon_name("list-add-symbolic");
        button.set_tooltip_text(Some("Add Photos…"));
    } else {
        let content = adw::ButtonContent::new();
        content.set_icon_name("list-add-symbolic");
        content.set_label("Add Photos…");
        button.set_child(Some(&content));
    }
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.update_property(&[gtk::accessible::Property::Label(&format!("Add Photos to {}", into.name()))]);
    let state = state.clone();
    button.connect_clicked(move |_| ask(&state, &into));
    button
}

pub(super) fn ask(state: &App, into: &Into) {
    let chapter = into.chapter.as_ref().map(|chapter| chapter.key.clone());
    let giving = match state.catalog.candidates_for(&into.album, chapter.as_deref(), into.day) {
        Ok(giving) => giving,
        Err(err) => return state.toast(&err),
    };
    if giving.unread.is_empty() {
        return show(state, into, giving.photos);
    }
    state.toast("Reading where these were taken…");
    let (state, into) = (state.clone(), into.clone());
    glib::spawn_future_local(async move {
        let unread = giving.unread;
        let read = gio::spawn_blocking(move || numa::io::catalog::read_where(&unread)).await.unwrap_or_default();
        let again = state.catalog.keep_where(&read).and_then(|()| state.catalog.candidates_for(&into.album, chapter.as_deref(), into.day));
        match again {
            Ok(giving) => show(&state, &into, giving.photos),
            Err(err) => state.toast(&err),
        }
    });
}

fn show(state: &App, into: &Into, photos: Vec<Photo>) {
    let dialog = adw::Dialog::new();
    dialog.set_title(&format!("Add Photos to {}", into.name()));
    dialog.set_content_width(720);
    dialog.set_content_height(640);
    let add = kit::primary_button("Add");
    add.set_tooltip_text(Some("Add (Enter)"));
    add.set_sensitive(false);
    let header = kit::dialog_header(&dialog, &add);
    let body = adw::ToolbarView::new();
    body.add_top_bar(&header);
    let ticked: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(vec![false; photos.len()]));
    let photos = Rc::new(photos);
    if photos.is_empty() {
        let empty = adw::StatusPage::new();
        empty.add_css_class("compact");
        empty.set_icon_name(Some("image-x-generic-symbolic"));
        empty.set_title("Nothing Else from These Days");
        empty.set_description(Some("Photographs from other days come in with Add to Album."));
        body.set_content(Some(&empty));
    } else {
        body.set_content(Some(&grid(state, into, &photos, &ticked, &add)));
    }
    dialog.set_child(Some(&body));
    dialog.set_default_widget(Some(&add));

    let enter = gtk::EventControllerKey::new();
    enter.set_propagation_phase(gtk::PropagationPhase::Capture);
    let adding = add.downgrade();
    enter.connect_key_pressed(move |_, key, _, _| {
        let Some(add) = adding.upgrade() else { return glib::Propagation::Proceed };
        if matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter) && add.is_sensitive() {
            add.emit_clicked();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    dialog.add_controller(enter);
    dialog.present(Some(&state.stack));
    let (state, into) = (state.clone(), into.clone());
    add.connect_clicked(glib::clone!(
        #[weak] dialog,
        move |_| {
            let ids: Vec<i64> = photos.iter().zip(ticked.borrow().iter()).filter(|(_, on)| **on).map(|(photo, _)| photo.id).collect();
            dialog.close();
            put(&state, &into, &ids);
        }
    ));
}

fn grid(state: &App, into: &Into, photos: &Rc<Vec<Photo>>, ticked: &Rc<RefCell<Vec<bool>>>, add: &gtk::Button) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.set_margin_top(12);
    column.set_margin_start(16);
    column.set_margin_end(16);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let said = gtk::Label::new(Some(&into.reason()));
    said.add_css_class("caption");
    said.add_css_class("dim-label");
    said.set_xalign(0.0);
    said.set_hexpand(true);
    said.set_wrap(true);
    line.append(&said);
    let all = gtk::Button::with_label("Select All");
    all.add_css_class("flat");
    all.set_tooltip_text(Some("Select All (Ctrl+A)"));
    line.append(&all);
    column.append(&line);
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_homogeneous(true);
    flow.set_min_children_per_line(3);
    flow.set_max_children_per_line(8);
    flow.set_row_spacing(4);
    flow.set_column_spacing(4);
    flow.set_valign(gtk::Align::Start);

    let toggles: Rc<Vec<gtk::ToggleButton>> = Rc::new(photos.iter().map(|photo| print(state, photo)).collect());
    let shift = Rc::new(Cell::new(false));
    let last: Rc<Cell<Option<usize>>> = Rc::default();
    let counted = {
        let (ticked, add, all) = (ticked.clone(), add.clone(), all.clone());
        move || {
            let n = ticked.borrow().iter().filter(|on| **on).count();
            add.set_label(&if n == 0 { "Add".to_string() } else { format!("Add {}", places::grouped(n as i64)) });
            add.set_sensitive(n > 0);
            all.set_label(if n == ticked.borrow().len() { "Select None" } else { "Select All" });
        }
    };
    let counted = Rc::new(counted);
    for (at, toggle) in toggles.iter().enumerate() {
        let press = gtk::GestureClick::new();
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        let held = shift.clone();
        press.connect_pressed(move |gesture, _, _, _| held.set(gesture.current_event_state().contains(gtk::gdk::ModifierType::SHIFT_MASK)));
        toggle.add_controller(press);
        let (ticked, toggles_weak, shift, last, counted) = (ticked.clone(), Rc::downgrade(&toggles), shift.clone(), last.clone(), counted.clone());
        toggle.connect_toggled(move |toggle| {
            let on = toggle.is_active();
            if ticked.borrow()[at] == on {
                return;
            }
            ticked.borrow_mut()[at] = on;

            if let (true, Some(from), Some(toggles)) = (shift.replace(false), last.get(), toggles_weak.upgrade()) {
                for other in from.min(at)..=from.max(at) {
                    ticked.borrow_mut()[other] = on;
                    toggles[other].set_active(on);
                }
            }
            last.set(Some(at));
            counted();
        });
        flow.append(toggle);
    }
    let (toggles_all, ticked_all) = (toggles.clone(), ticked.clone());
    all.connect_clicked(move |_| {
        let on = !ticked_all.borrow().iter().all(|on| *on);
        for toggle in toggles_all.iter() {
            toggle.set_active(on);
        }
    });
    let keys = gtk::EventControllerKey::new();
    let every = all.clone();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if modifiers.contains(gtk::gdk::ModifierType::CONTROL_MASK) && matches!(key.to_unicode(), Some('a' | 'A')) {
            every.emit_clicked();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    column.add_controller(keys);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_vexpand(true);
    scroller.set_child(Some(&flow));
    column.append(&scroller);
    column
}

fn print(state: &App, photo: &Photo) -> gtk::ToggleButton {
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.set_size_request(PRINT, PRINT);
    let over = gtk::Overlay::new();
    over.set_child(Some(&picture));
    over.set_overflow(gtk::Overflow::Hidden);
    over.add_css_class("album-tile");
    let tick = gtk::Image::from_icon_name("object-select-symbolic");
    tick.add_css_class("add-photos-tick");
    tick.set_halign(gtk::Align::End);
    tick.set_valign(gtk::Align::Start);
    tick.set_can_target(false);
    over.add_overlay(&tick);
    let (wanted, shown) = (picture.downgrade(), picture.clone());
    thumbnail::load_thumbnail_while(&photo.path, photo.mtime, GRID_THUMB_EDGE, state.catalog.edits_json(photo.id).ok().flatten(), None, move || wanted.upgrade().is_some(), move |texture| shown.set_paintable(Some(&texture)));
    let toggle = gtk::ToggleButton::new();
    toggle.add_css_class("flat");
    toggle.add_css_class("add-photos-print");
    toggle.set_child(Some(&over));
    let name = photo.path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
    let when = numa::io::album_export::day_name(photo.taken.unwrap_or(photo.mtime).div_euclid(86_400));
    toggle.set_tooltip_text(Some(&name));
    toggle.update_property(&[gtk::accessible::Property::Label(&format!("{name}, {when}"))]);
    toggle
}

pub(super) fn put(state: &App, into: &Into, ids: &[i64]) {
    if ids.is_empty() {
        return;
    }
    match &into.chapter {
        Some(chapter) => album_chapter::take(state, &chapter.key, &chapter.name, ids),
        None => into_album(state, &into.album, &into.album_name, ids),
    }
}

fn into_album(state: &App, album: &str, name: &str, ids: &[i64]) {
    if let Err(err) = state.catalog.set_in_album(album, ids, true) {
        return state.toast(&err);
    }
    album_chapter::changed(state, ids);
    let toast = adw::Toast::new(&glib::markup_escape_text(&format!("{} added to {name}", places::grouped(ids.len() as i64))));
    toast.set_button_label(Some("Undo"));
    let (undoing, album, ids) = (state.clone(), album.to_string(), ids.to_vec());
    toast.connect_button_clicked(move |_| {
        if let Err(err) = undoing.catalog.set_in_album(&album, &ids, false) {
            undoing.toast(&err);
        }
        album_chapter::changed(&undoing, &ids);
    });
    state.toasts.add_toast(toast);
}

pub(super) fn drag_source(id: impl Fn() -> Option<i64> + 'static) -> gtk::DragSource {
    let source = gtk::DragSource::new();
    source.set_actions(gtk::gdk::DragAction::COPY);
    source.connect_prepare(move |_, _, _| id().map(|id| gtk::gdk::ContentProvider::for_value(&id.to_value())));

    source.connect_drag_begin(|source, _| {
        if let Some(tile) = source.widget() {
            let picture = gtk::WidgetPaintable::new(Some(&tile));
            source.set_icon(Some(&picture), tile.width() / 2, tile.height() / 2);
        }
    });
    source
}

pub(super) fn drop_target(state: &App, chapter: &AlbumChapter, on: &impl IsA<gtk::Widget>) {
    let target = gtk::DropTarget::new(i64::static_type(), gtk::gdk::DragAction::COPY);
    let shown = on.as_ref().downgrade();
    target.connect_enter(move |_, _, _| {
        if let Some(widget) = shown.upgrade() {
            widget.add_css_class("album-drop");
        }
        gtk::gdk::DragAction::COPY
    });
    let shown = on.as_ref().downgrade();
    target.connect_leave(move |_| {
        if let Some(widget) = shown.upgrade() {
            widget.remove_css_class("album-drop");
        }
    });
    let (state, key, name, shown) = (state.clone(), chapter.key.clone(), chapter.name.clone(), on.as_ref().downgrade());
    target.connect_drop(move |_, value, _, _| {
        if let Some(widget) = shown.upgrade() {
            widget.remove_css_class("album-drop");
        }
        let Ok(id) = value.get::<i64>() else { return false };

        let (state, key, name) = (state.clone(), key.clone(), name.clone());
        glib::idle_add_local_once(move || album_chapter::take(&state, &key, &name, &[id]));
        true
    });
    on.add_controller(target);
}
