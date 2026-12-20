use super::*;
use numa::io::catalog::{AlbumChapter, Photo};

#[derive(Clone)]
pub(super) struct Into {
    pub album: String,
    pub album_name: String,
    pub chapter: Option<AlbumChapter>,
    pub day: Option<i64>,

    pub why: Option<String>,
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
        if let Some(why) = self.why.as_ref().filter(|why| !why.is_empty()) {
            return why.clone();
        }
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
    let (dialog, body, add) = sheet(state, into);
    let chapter = into.chapter.as_ref().map(|chapter| chapter.key.clone());
    let (state, into) = (state.clone(), into.clone());
    glib::spawn_future_local(async move {
        let asked = (into.album.clone(), chapter.clone(), into.day);
        let found = |asked: (String, Option<String>, Option<i64>)| {
            gio::spawn_blocking(move || {
                let catalog = numa::io::catalog::Catalog::open_default()?;
                catalog.candidates_for(&asked.0, asked.1.as_deref(), asked.2)
            })
        };
        let mut giving = found(asked.clone()).await.unwrap_or_else(|_| Err("The search stopped.".into()));
        if let Ok(given) = &giving {
            if !given.unread.is_empty() {
                let unread = given.unread.clone();
                let read =
                    gio::spawn_blocking(move || numa::io::catalog::read_where(&unread)).await.unwrap_or_default();
                giving = match state.catalog.keep_where(&read) {
                    Ok(()) => found(asked).await.unwrap_or_else(|_| Err("The search stopped.".into())),
                    Err(err) => Err(err),
                };
            }
        }
        match giving {
            Ok(giving) => fill(&state, &into, &dialog, &body, &add, giving.photos),
            Err(err) => {
                dialog.close();
                state.toast(&err);
            }
        }
    });
}

pub(super) fn ask_these(state: &App, into: &Into, ids: Vec<i64>) {
    let (dialog, body, add) = sheet(state, into);
    let (state, into) = (state.clone(), into.clone());
    glib::spawn_future_local(async move {
        let found = gio::spawn_blocking(move || {
            let photos = numa::io::catalog::Catalog::open_default()?.photos_with_ids(&ids)?;
            Ok::<_, String>(numa::io::album_page::best_of_day_first(photos, |photo| photo))
        })
        .await
        .unwrap_or_else(|_| Err("The search stopped.".into()));
        match found {
            Ok(photos) => fill(&state, &into, &dialog, &body, &add, photos),
            Err(err) => {
                dialog.close();
                state.toast(&err);
            }
        }
    });
}

fn sheet(state: &App, into: &Into) -> (adw::Dialog, adw::ToolbarView, gtk::Button) {
    let dialog = adw::Dialog::new();
    dialog.set_title(&format!("Add Photos to {}", into.name()));
    dialog.set_content_width(860);
    dialog.set_content_height(680);
    let add = kit::primary_button("Add");
    add.set_tooltip_text(Some("Add (Enter)"));
    add.set_sensitive(false);
    let header = kit::dialog_header(&dialog, &add);
    let body = adw::ToolbarView::new();
    body.add_top_bar(&header);
    let spinner = busy::spinner("Finding photos");
    spinner.set_size_request(32, 32);
    spinner.set_halign(gtk::Align::Center);
    spinner.set_valign(gtk::Align::Center);
    body.set_content(Some(&spinner));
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
    (dialog, body, add)
}

fn fill(
    state: &App,
    into: &Into,
    dialog: &adw::Dialog,
    body: &adw::ToolbarView,
    add: &gtk::Button,
    photos: Vec<Photo>,
) {
    if photos.is_empty() {

        let empty = super::kit::empty_page(
            if into.day.is_some() {
                numa::io::pages::Page::NothingToAddToDay
            } else {
                numa::io::pages::Page::NothingToAdd
            },
            |_| {},
        );
        empty.add_css_class("compact");
        body.set_content(Some(&empty));
        return;
    }
    let (column, shown) = grid(state, into, photos, add);
    body.set_content(Some(&column));
    let (state, into) = (state.clone(), into.clone());
    add.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            let ids = shown();
            dialog.close();
            put(&state, &into, &ids);
        }
    ));
}

fn grid(state: &App, into: &Into, photos: Vec<Photo>, add: &gtk::Button) -> (gtk::Box, impl Fn() -> Vec<i64>) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.set_margin_top(12);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.set_margin_start(16);
    line.set_margin_end(16);
    let said = gtk::Label::new(Some(&into.reason()));
    said.add_css_class("body");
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

    let chips = kit::chip_row();
    chips.set_margin_start(16);
    chips.set_margin_end(16);
    let names = ["All", "Picks", "★ 3+", "RAW Only"];
    let toggles: Vec<gtk::ToggleButton> = names
        .iter()
        .map(|name| {
            let chip = gtk::ToggleButton::with_label(name);
            chip.set_focus_on_click(false);
            chips.append(&chip);
            chip
        })
        .collect();
    toggles[0].set_active(true);
    column.append(&chips);

    let wall = crate::ui::justified::Justified::default();
    wall.add_css_class("photo-rows");

    wall.set_sizes(state.grid.wall.row_height().min(160.0), 4.0);
    let photos = Rc::new(photos);
    let showing: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new((0..photos.len()).collect()));
    wall.set_factory(
        glib::clone!(
            #[strong]
            state,
            move || badges::make_card(&state)
        ),
        glib::clone!(
            #[strong]
            state,
            #[strong]
            photos,
            #[strong]
            showing,
            move |card, index| {
                let Some(photo) = showing.borrow().get(index).and_then(|at| photos.get(*at)) else { return };
                let Some(picture) = badges::bind_photo(&state, card, photo) else { return };
                let (wanted, name) = (card.downgrade(), photo.id.to_string());
                thumbnail::load_thumbnail_while(
                    &photo.path,
                    photo.mtime,
                    GRID_THUMB_EDGE,
                    state.catalog.edits_json(photo.id).ok().flatten(),
                    None,
                    move || wanted.upgrade().is_some_and(|card| card.widget_name() == name.as_str()),
                    move |texture| picture.set_paintable(Some(&texture)),
                );
            }
        ),
    );

    let day = into.day.is_some() || into.why.is_some();
    let narrow = glib::clone!(
        #[strong]
        photos,
        #[strong]
        showing,
        #[weak]
        wall,
        #[strong]
        toggles,
        move || {
            let on = |at: usize| toggles[at].is_active();
            let keeps = |photo: &Photo| {
                (!on(1) || photo.flag == Flag::Picked)
                    && (!on(2) || photo.rating >= 3)
                    && (!on(3) || numa::io::raw::is_raw(&photo.path))
            };
            *showing.borrow_mut() = (0..photos.len()).filter(|at| keeps(&photos[*at])).collect();
            let aspects = showing.borrow().iter().map(|at| photos[*at].aspect.unwrap_or(1.5)).collect();

            let best = match day {
                true => {
                    showing.borrow().iter().take_while(|at| numa::io::album_page::is_best_of_day(&photos[**at])).count()
                }
                false => 0,
            };
            let count = showing.borrow().len();
            let head = |start: usize, title: &str, n: usize| crate::ui::justified::Section {
                start,
                title: title.to_string(),
                caption: format!("{} {}", places::grouped(n as i64), if n == 1 { "photo" } else { "photos" }),
                menu: None,
                chapter: false,
            };
            let sections = match (best, count - best) {
                (0, _) => Vec::new(),
                (best, 0) => vec![head(0, "Best of the Day", best)],
                (best, rest) => vec![head(0, "Best of the Day", best), head(best, "Everything Else", rest)],
            };
            wall.fill(aspects, sections);
            wall.set_choosing(true);
        }
    );
    let narrow = Rc::new(narrow);
    let applying = Rc::new(Cell::new(false));
    for (at, chip) in toggles.iter().enumerate() {
        let (narrow, toggles, applying) = (narrow.clone(), toggles.clone(), applying.clone());
        chip.connect_toggled(move |chip| {
            if applying.replace(true) {
                return;
            }

            match at {
                0 => toggles[1..].iter().for_each(|other| other.set_active(false)),
                _ => toggles[0].set_active(!toggles[1..].iter().any(|other| other.is_active())),
            }
            if at == 0 && !chip.is_active() {
                chip.set_active(true);
            }
            applying.set(false);
            narrow();
        });
    }
    narrow();

    let counted = glib::clone!(
        #[weak]
        add,
        #[weak]
        all,
        move |wall: &crate::ui::justified::Justified| {
            let n = wall.selected().len();
            add.set_label(&if n == 0 { "Add".to_string() } else { format!("Add {}", places::grouped(n as i64)) });
            add.set_sensitive(n > 0);
            all.set_label(if n > 0 && n == wall.len() { "Select None" } else { "Select All" });
        }
    );
    wall.connect_selection_changed(counted);
    all.connect_clicked(glib::clone!(
        #[weak]
        wall,
        move |_| {
            match wall.len() > 0 && wall.selected().len() == wall.len() {
                true => wall.unselect_all(),
                false => wall.select_all(),
            }
        }
    ));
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
    scroller.add_css_class("numa-content");
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_vexpand(true);
    scroller.set_child(Some(&wall));
    column.append(&scroller);
    let chosen = move || {
        let showing = showing.borrow();
        wall.selected().into_iter().filter_map(|index| showing.get(index).map(|at| photos[*at].id)).collect()
    };
    (column, chosen)
}

pub(super) fn put(state: &App, into: &Into, ids: &[i64]) {
    if ids.is_empty() {
        return;
    }
    match &into.chapter {
        Some(chapter) => album_chapter::take(state, &chapter.key, &chapter.name, ids, into.day),
        None => into_album(state, &into.album, &into.album_name, ids, into.day),
    }
}

fn into_album(state: &App, album: &str, name: &str, ids: &[i64], day: Option<i64>) {
    if let Err(err) = state.catalog.set_in_album(album, ids, true).and_then(|()| match day {
        Some(day) => state.catalog.place_on_day(album, ids, Some(day)).map(drop),
        None => Ok(()),
    }) {
        return state.toast(&err);
    }
    album_chapter::changed(state, ids);
    let toast =
        adw::Toast::new(&glib::markup_escape_text(&format!("{} added to {name}", places::grouped(ids.len() as i64))));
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
        glib::idle_add_local_once(move || album_chapter::take(&state, &key, &name, &[id], None));
        true
    });
    on.add_controller(target);
}
