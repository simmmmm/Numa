use super::*;

pub(super) fn fill_albums_menu(state: &App, albums: &[(String, String)]) {
    let menu = &state.libraries.albums_menu;
    menu.remove_all();
    let add = gio::Menu::new();
    let existing = gio::Menu::new();
    for (key, name) in albums {
        let item = gio::MenuItem::new(Some(name), None);
        item.set_action_and_target_value(Some("win.photo-album-add"), Some(&key.to_variant()));
        existing.append_item(&item);
    }
    add.append_section(None, &existing);
    add.append(Some("New Album…"), Some("win.photo-album-new"));

    let trip = gio::Menu::new();
    trip.append(Some("Make a Trip from These…"), Some("win.photo-make-trip"));
    add.append_section(None, &trip);
    menu.append_submenu(Some("Add to Album"), &add);
    if state.libraries.filter.borrow().album.is_some() {
        menu.append(Some("Remove from Album"), Some("win.photo-album-remove"));
    }
}

pub(super) fn install_album_actions(state: &App, window: &adw::ApplicationWindow) {
    let add = gio::SimpleAction::new("photo-album-add", Some(&String::static_variant_type()));
    add.connect_activate(glib::clone!(
        #[strong] state,
        move |_, key| {
            let Some(key) = key.and_then(|key| key.get::<String>()) else { return };
            add_selection_to_album(&state, &key);
        }
    ));
    window.add_action(&add);

    let new = gio::SimpleAction::new("photo-album-new", None);
    new.connect_activate(glib::clone!(
        #[strong] state,
        #[weak] window,
        move |_, _| {
            if selected_ids(&state).is_empty() {
                state.toast("Select a photo first");
                return;
            }
            let entry = gtk::Entry::new();
            entry.set_placeholder_text(Some("Name"));
            entry.set_activates_default(true);
            let ask = adw::AlertDialog::new(Some("New Album"), None);
            ask.set_extra_child(Some(&entry));
            ask.add_response("cancel", "Cancel");
            ask.add_response("create", "Create");
            ask.set_default_response(Some("create"));
            ask.set_close_response("cancel");
            let (state, name) = (state.clone(), entry.clone());
            ask.connect_response(None, move |_, response| {
                if response != "create" {
                    return;
                }
                match state.catalog.create_album(&name.text()) {
                    Ok(key) => {
                        refresh_places(&state);
                        add_selection_to_album(&state, &key);
                    }
                    Err(err) => state.toast(&err.to_string()),
                }
            });
            ask.present(Some(&window));

            entry.grab_focus();
        }
    ));
    window.add_action(&new);

    let trip = gio::SimpleAction::new("photo-make-trip", None);
    trip.connect_activate(glib::clone!(
        #[strong] state,
        move |_, _| match state.catalog.photos_with_ids(&selected_ids(&state)) {
            Ok(photos) => trip_make::ask(&state, photos),
            Err(err) => state.toast(&err),
        }
    ));
    window.add_action(&trip);

    let remove = gio::SimpleAction::new("photo-album-remove", None);
    remove.connect_activate(glib::clone!(
        #[strong] state,
        move |_, _| {
            let Some(key) = state.libraries.filter.borrow().album.clone() else { return };
            match state.catalog.set_in_album(&key, &selected_ids(&state), false) {
                Ok(()) => reload_grid(&state),
                Err(err) => state.toast(&format!("Could not remove from the album: {err}")),
            }
        }
    ));
    window.add_action(&remove);

    let name_first = gio::SimpleAction::new("new-album", None);
    name_first.connect_activate(glib::clone!(
        #[strong] state,
        #[weak] window,
        move |_, _| new_album(&state, &window)
    ));
    window.add_action(&name_first);

    let manage = gio::SimpleAction::new("albums", None);
    manage.connect_activate(glib::clone!(
        #[strong] state,
        #[weak] window,
        move |_, _| albums_dialog(&state, &window)
    ));
    window.add_action(&manage);
}

pub(super) fn new_album(state: &App, window: &adw::ApplicationWindow) {
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("Name of the album"));
    entry.set_activates_default(true);
    let ask = adw::AlertDialog::new(Some("New Album"), None);
    ask.set_extra_child(Some(&entry));
    ask.add_response("cancel", "Cancel");
    ask.add_response("create", "Create");
    ask.set_default_response(Some("create"));
    ask.set_close_response("cancel");
    ask.set_response_enabled("create", false);
    entry.connect_changed(glib::clone!(
        #[weak] ask,
        move |entry| ask.set_response_enabled("create", !entry.text().trim().is_empty())
    ));
    let (state, typed) = (state.clone(), entry.clone());
    ask.connect_response(None, move |_, response| {
        let name = typed.text().trim().to_string();
        if response != "create" || name.is_empty() {
            return;
        }
        match state.catalog.create_album(&name) {
            Ok(key) => {
                refresh_places(&state);
                show_place(&state, Place::Album(key));
                album_round::after_a_round(&state);
            }
            Err(err) => state.toast(&String::from(err)),
        }
    });
    ask.present(Some(window));
    entry.grab_focus();
}

pub(super) fn add_selection_to_album(state: &App, key: &str) {
    let ids = selected_ids(state);
    if ids.is_empty() {
        state.toast("Select a photo first");
        return;
    }
    let name = state.catalog.albums().unwrap_or_default().into_iter().find(|(have, _)| have == key);
    match state.catalog.set_in_album(key, &ids, true) {
        Ok(()) => {
            state.toast(&format!("Added {} to {}", ids.len(), name.map(|(_, name)| name).unwrap_or_default()));

            sidebar::fill(state);
        }
        Err(err) => state.toast(&format!("Could not add to the album: {err}")),
    }
}

pub(super) fn albums_dialog(state: &App, window: &adw::ApplicationWindow) {
    let dialog = adw::Dialog::new();
    dialog.set_title("Albums");
    dialog.set_content_width(460);
    dialog.set_content_height(420);

    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    group.set_description(Some(
        "An album can hold photographs from any library. Deleting one leaves the \
         photographs where they are.",
    ));
    let albums = state.catalog.albums().unwrap_or_else(|err| {
        state.toast(&format!("Could not read the albums: {err}"));
        Vec::new()
    });
    if albums.is_empty() {
        let empty = adw::ActionRow::new();
        empty.set_title("No Albums Yet");
        empty.set_subtitle("Select photographs, right-click, and choose Add to Album.");
        group.add(&empty);
    }

    for (key, name) in albums {
        let row = adw::EntryRow::new();
        row.set_text(&name);

        let read = places::row(state, &Place::Album(key.clone()));

        set_row_title(&row, &places::photos(read.count as usize));
        let fan = places::fan(places::TILE);
        places::show_covers(&fan, &read.covers, places::TILE);
        row.add_prefix(&fan);
        row.set_show_apply_button(true);
        row.connect_apply(glib::clone!(
            #[strong] state,
            #[strong] key,
            move |row| match state.catalog.rename_album(&key, &row.text()) {
                Ok(()) => refresh_places(&state),
                Err(err) => state.toast(&err.to_string()),
            }
        ));

        let delete = gtk::Button::from_icon_name("user-trash-symbolic");
        delete.set_tooltip_text(Some("Delete album"));
        delete.set_valign(gtk::Align::Center);
        delete.add_css_class("flat");
        delete.connect_clicked(glib::clone!(
            #[strong] state,
            #[weak] dialog,
            #[weak] window,
            move |_| {

                let name = state.catalog.albums().ok()
                    .and_then(|albums| albums.into_iter().find(|(k, _)| *k == key).map(|(_, name)| name))
                    .unwrap_or_else(|| name.clone());
                let confirm = adw::AlertDialog::new(
                    Some(&format!("Delete the album {name}?")),
                    Some("Its photographs stay in their libraries."),
                );
                confirm.add_response("cancel", "Cancel");
                confirm.add_response("delete", "Delete Album");
                confirm.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
                confirm.set_default_response(Some("cancel"));
                confirm.set_close_response("cancel");
                let (state, key, dialog, parent) = (state.clone(), key.clone(), dialog.clone(), window.clone());
                confirm.connect_response(None, move |_, response| {
                    if response != "delete" {
                        return;
                    }
                    match state.catalog.delete_album(&key) {
                        Ok(()) => {

                            reload_grid(&state);
                            dialog.close();
                            albums_dialog(&state, &parent);
                        }
                        Err(err) => state.toast(&format!("Could not delete the album: {err}")),
                    }
                });
                confirm.present(Some(&window));
            }
        ));
        row.add_suffix(&delete);
        group.add(&row);
    }
    page.add(&group);

    let bar = adw::ToolbarView::new();
    bar.add_top_bar(&adw::HeaderBar::new());
    bar.set_content(Some(&page));
    dialog.set_child(Some(&bar));
    dialog.present(Some(window));
}
