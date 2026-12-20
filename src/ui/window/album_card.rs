use super::*;
use numa::io::catalog::{AlbumPage, PageAsked};
use numa::io::trip_card;

const TILE: i32 = 88;

#[derive(Clone)]
pub(super) struct Of {
    pub album: String,
    pub day: Option<(Option<String>, i64)>,
}

pub(super) fn of_trip(state: &App, window: &adw::ApplicationWindow, album: &str) {
    ask(state, window, Of { album: album.to_string(), day: None });
}

pub(super) fn of_day(state: &App, window: &adw::ApplicationWindow, target: &str) {
    let mut parts = target.splitn(3, '|');
    let (Some(album), Some(chapter), Some(Ok(day))) = (parts.next(), parts.next(), parts.next().map(str::parse::<i64>))
    else {
        return;
    };
    ask(
        state,
        window,
        Of { album: album.to_string(), day: Some((Some(chapter.to_string()).filter(|key| !key.is_empty()), day)) },
    );
}

struct Asked {
    of: trip_card::Of,
    offered: Vec<Photo>,
    name: String,
}

fn read(state: &App, of: &Of) -> Result<Asked, String> {
    let page: AlbumPage = state.catalog.album_page(&of.album, &PageAsked { outside: true, ..PageAsked::default() })?;

    let positions = match of.day {
        Some(_) => state.catalog.where_taken(&page.photos).map(|(found, _)| found).unwrap_or_default(),
        None => HashMap::new(),
    };
    let card = trip_card::of(
        &page.photos,
        &page.chapters,
        &page.layout,
        &positions,
        of.day.as_ref().map(|(chapter, day)| (chapter.as_deref(), *day)),
    );
    let by_id: HashMap<i64, &Photo> = page.photos.iter().map(|photo| (photo.id, photo)).collect();
    let offered = card.offered.iter().filter_map(|id| by_id.get(id).map(|photo| (*photo).clone())).collect();
    Ok(Asked { of: card, offered, name: page.name })
}

pub(super) fn ask(state: &App, window: &adw::ApplicationWindow, of: Of) {
    let asked = match read(state, &of) {
        Ok(asked) if !asked.offered.is_empty() => asked,
        Ok(_) => return state.toast("No photos to put on a card yet."),
        Err(err) => return state.toast(&err),
    };
    let tiles = gtk::FlowBox::new();
    tiles.set_selection_mode(gtk::SelectionMode::None);
    tiles.set_max_children_per_line(6);
    tiles.set_min_children_per_line(4);
    tiles.set_column_spacing(4);
    tiles.set_row_spacing(4);
    tiles.set_homogeneous(true);
    let chosen: Rc<RefCell<Vec<i64>>> =
        Rc::new(RefCell::new(asked.offered.iter().take(asked.of.picked).map(|photo| photo.id).collect()));
    let toggles: Rc<RefCell<Vec<(i64, gtk::ToggleButton)>>> = Rc::default();
    for photo in &asked.offered {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_size_request(TILE, TILE);
        let wanted = picture.downgrade();
        let shown = picture.clone();
        let edits = state.catalog.edits_json(photo.id).ok().flatten();
        thumbnail::load_thumbnail_while(
            &photo.path,
            photo.mtime,
            numa::io::thumbs::LIBRARY_EDGE,
            edits,
            None,
            move || wanted.upgrade().is_some(),
            move |texture| shown.set_paintable(Some(&texture)),
        );
        let toggle = gtk::ToggleButton::new();
        toggle.add_css_class("card-pick");
        toggle.set_child(Some(&picture));
        toggle.set_active(chosen.borrow().contains(&photo.id));
        toggle.set_tooltip_text(Some(
            &photo.path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(),
        ));
        let (chosen, toggles_now, id) = (chosen.clone(), toggles.clone(), photo.id);
        toggle.connect_toggled(move |toggle| {
            {
                let mut chosen = chosen.borrow_mut();
                match toggle.is_active() {
                    true if !chosen.contains(&id) => chosen.push(id),
                    false => chosen.retain(|have| *have != id),
                    _ => {}
                }
            }
            limit(&chosen.borrow(), &toggles_now.borrow());
        });
        toggles.borrow_mut().push((photo.id, toggle.clone()));
        tiles.append(&toggle);
    }
    limit(&chosen.borrow(), &toggles.borrow());
    let group = adw::PreferencesGroup::new();
    let route = adw::SwitchRow::new();
    route.set_title("Shows the Route");
    route.set_subtitle(if of.day.is_some() {
        "Where the day’s photos were taken, joined in time order."
    } else {
        "The trip’s places, joined in their order."
    });
    route.set_active(asked.of.route.len() >= 2);
    route.set_sensitive(asked.of.route.len() >= 2);
    group.add(&route);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 16);
    content.append(&tiles);
    content.append(&group);
    let dialog = adw::AlertDialog::new(
        Some("Share as Card"),
        Some(&format!("One picture of {} to send anywhere: the first photo chosen large, up to four more under it, with the name and the dates.", if of.day.is_some() { "the day" } else { "the trip" })),
    );
    dialog.set_extra_child(Some(&content));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("copy", "Copy");
    dialog.add_response("save", "Save…");
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    let by_id: HashMap<i64, Photo> = asked.offered.iter().map(|photo| (photo.id, photo.clone())).collect();
    let (state, parent, name, dates, path) =
        (state.clone(), window.clone(), asked.name.clone(), asked.of.dates.clone(), asked.of.route.clone());
    dialog.connect_response(None, move |_, response| {
        if response == "cancel" {
            return;
        }

        let mut ids = chosen.borrow().clone();
        if let Some((_, rest)) = ids.split_first_mut() {
            rest.sort_by_key(|id| by_id.get(id).map(|photo| photo.taken.unwrap_or(photo.mtime)));
        }
        let shots: Vec<trip_card::Shot> = ids
            .iter()
            .filter_map(|id| by_id.get(id))
            .map(|photo| trip_card::Shot {
                path: photo.path.clone(),
                mtime: photo.mtime,
                edits: state.catalog.edits_json(photo.id).ok().flatten(),
            })
            .collect();
        let route = if route.is_active() { path.clone() } else { Vec::new() };
        let (state, window, name, dates, response) =
            (state.clone(), parent.clone(), name.clone(), dates.clone(), response.to_string());
        glib::spawn_future_local(async move {
            state.toast("Making the card…");
            let (title, said) = (name.clone(), dates.clone());
            let made = gio::spawn_blocking(move || trip_card::make(&title, &said, &shots, &route))
                .await
                .unwrap_or_else(|_| Err("The card could not be made.".into()));
            match made {
                Ok(png) if response == "copy" => copy(&state, &window, png),
                Ok(png) => save(&state, &window, &name, png).await,
                Err(err) => state.toast(&err),
            }
        });
    });
    dialog.present(Some(window));
}

fn limit(chosen: &[i64], toggles: &[(i64, gtk::ToggleButton)]) {
    let full = chosen.len() >= trip_card::MOST;
    for (id, toggle) in toggles {
        let on = chosen.contains(id);
        toggle.set_sensitive(if on { chosen.len() > 1 } else { !full });
    }
}

fn copy(state: &App, window: &adw::ApplicationWindow, png: Vec<u8>) {
    match gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(png)) {
        Ok(texture) => {
            window.clipboard().set_texture(&texture);
            state.toast("Card copied");
        }
        Err(err) => state.toast(&err.to_string()),
    }
}

async fn save(state: &App, window: &adw::ApplicationWindow, name: &str, png: Vec<u8>) {
    let chooser = gtk::FileDialog::new();
    chooser.set_title("Save the Card");
    chooser.set_initial_name(Some(&format!("{}.png", name.replace('/', "-"))));
    let Ok(file) = chooser.save_future(Some(window)).await else { return };
    let Some(path) = file.path() else { return };
    match std::fs::write(&path, png) {
        Ok(()) => state.toast("Card saved"),
        Err(err) => state.toast(&format!("The card was not saved: {err}")),
    }
}
