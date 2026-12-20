use super::home::{account, curl, Running};
use super::*;
use numa::io::catalog::AlbumKind;
use numa::io::home::album_sync::Call;
use numa::io::home::sync;

const ENDS: [(&str, u32); 4] = [("7 days", 7), ("30 days", 30), ("90 days", 90), ("A year", 365)];

pub(super) fn sheet(state: &App, window: &adw::ApplicationWindow, album: &str) {
    let trip = state.catalog.album_kind_shown(album).ok() == Some(AlbumKind::Trip);
    let proofs_on = numa::io::pages::proofs_shown();

    let home = account(state).signed_in();
    let name = state
        .catalog
        .albums()
        .ok()
        .and_then(|all| all.into_iter().find(|(key, _)| key == album).map(|(_, name)| name))
        .unwrap_or_default();
    let dialog = adw::AlertDialog::new(Some(&format!("Share “{name}”")), None);
    let ways = adw::PreferencesGroup::new();
    let way = |title: &str, subtitle: &str, run: fn(&App, &adw::ApplicationWindow, &str)| {
        let row = adw::ActionRow::new();
        row.set_title(title);
        row.set_subtitle(subtitle);
        row.set_activatable(true);
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let (state, window, album, dialog) = (state.clone(), window.clone(), album.to_string(), dialog.downgrade());
        row.connect_activated(move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
            run(&state, &window, &album);
        });
        ways.add(&row);
    };
    if trip && home {
        way("As a Story", "A link to the trip as a page to read: its route, days and words.", ask);
    }
    if trip {
        way("As a Card", "One picture of the trip’s best photos, its dates and its route.", album_card::of_trip);
    }

    if home {
        way(
            "With People",
            "Who in the house may look at it, or add to it and write its days.",
            super::album_people::sheet,
        );
    }
    if home && proofs_on {
        way("As Proofs", "A link for a client to choose from, watermarked, no downloads.", proofs);
    }
    way("Send the Photos", "The photographs themselves, exported to a folder to pass on.", export_album::ask);
    let links = adw::PreferencesGroup::new();
    links.set_title("Open Links");
    links.set_visible(false);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 16);
    content.append(&ways);
    content.append(&links);
    dialog.set_extra_child(Some(&content));
    dialog.add_response("done", "Done");
    dialog.set_close_response("done");
    if home {
        fill_links(state, album, trip, &links);
    }
    dialog.present(Some(window));
}

struct Open {
    id: i64,
    trip: bool,
    made: i64,
    expires: i64,
    password: bool,
}

fn day(seconds: i64) -> String {
    glib::DateTime::from_unix_local(seconds)
        .and_then(|date| date.format("%-d %b"))
        .map(|text| text.to_string())
        .unwrap_or_default()
}

fn fill_links(state: &App, album: &str, trip: bool, into: &adw::PreferencesGroup) {
    let Some(home) = at_home(state, album) else { return };
    let (state, into) = (state.clone(), into.downgrade());
    glib::spawn_future_local(async move {
        let mut open: Vec<Open> = Vec::new();
        let read = |said: &serde_json::Value, trip: bool| Open {
            id: said["id"].as_i64().unwrap_or(0),
            trip,
            made: said["made"].as_i64().unwrap_or(0),
            expires: said["expires"].as_i64().unwrap_or(0),
            password: said["password"].as_bool() == Some(true),
        };
        if trip {
            if let (200, serde_json::Value::Array(listed)) =
                call(&state, "GET", format!("albums/{home}/links"), None).await
            {
                open.extend(listed.iter().map(|said| read(said, true)));
            }
        }

        let shares = match numa::io::pages::proofs_shown() {
            true => call(&state, "GET", "shares".into(), None).await,
            false => (0, serde_json::Value::Null),
        };
        if let (200, serde_json::Value::Array(listed)) = shares {
            open.extend(
                listed
                    .iter()
                    .filter(|said| {
                        said["album"].as_str() == Some(home.as_str()) && said["open"].as_bool() == Some(true)
                    })
                    .map(|said| read(said, false)),
            );
        }
        open.sort_by_key(|link| -link.made);
        let Some(into) = into.upgrade() else { return };
        into.set_visible(!open.is_empty());
        for link in open {
            into.add(&link_row(&state, &home, &link, &into));
        }
    });
}

fn link_row(state: &App, home: &str, link: &Open, group: &adw::PreferencesGroup) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    row.set_title(if link.trip { "As a Story" } else { "As Proofs" });
    row.set_subtitle(&format!(
        "Made {} · ends {}{}",
        day(link.made),
        day(link.expires),
        if link.password { " · password" } else { "" }
    ));
    let copy_path =
        if link.trip { format!("albums/{home}/links/{}/copy", link.id) } else { format!("shares/{}/copy", link.id) };
    let id = link.id;
    let button = |label: &str| {
        let button = gtk::Button::with_label(label);
        button.set_valign(gtk::Align::Center);
        button.add_css_class("flat");
        row.add_suffix(&button);
        button
    };
    button("Copy").connect_clicked(glib::clone!(
        #[strong]
        state,
        move |button| {
            let (state, path, button) = (state.clone(), copy_path.clone(), button.clone());
            glib::spawn_future_local(async move {
                let (status, said) = call(&state, "POST", path, None).await;
                match (status, said["link"].as_str()) {
                    (200, Some(link)) => {
                        let base = said["base"]
                            .as_str()
                            .map_or_else(|| numa::io::home::base(&account(&state).address), str::to_string);
                        button.clipboard().set_text(&format!("{base}{link}"));
                        state.toast(if said["outside"].as_bool() == Some(false) {
                            "Link copied. It opens only at home."
                        } else {
                            "Link copied"
                        });
                    }
                    (0, _) => state.toast("Numa Home did not answer."),
                    _ => state.toast(said["error"].as_str().unwrap_or("Numa Home did not copy the link.")),
                }
            });
        }
    ));
    button("Password…").connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        row,
        move |button| password(&state, button, id, &row)
    ));
    button("End").connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        row,
        #[weak]
        group,
        move |button| end(&state, button, id, &row, &group)
    ));
    row
}

fn password(state: &App, button: &gtk::Button, id: i64, row: &adw::ActionRow) {
    let entry = adw::PasswordEntryRow::new();
    entry.set_title("Password");
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.append(&entry);
    let dialog = adw::AlertDialog::new(Some("Password for the Link"), Some("Asked once in each browser. A new one closes every browser that gave the old one. Leave it empty to take it off."));
    dialog.set_extra_child(Some(&list));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("set", "Done");
    dialog.set_default_response(Some("set"));
    dialog.set_close_response("cancel");
    let (state, row) = (state.clone(), row.downgrade());
    dialog.connect_response(None, move |_, response| {
        if response != "set" {
            return;
        }
        let given = Some(entry.text().to_string()).filter(|text| !text.is_empty());
        let (state, row) = (state.clone(), row.clone());
        glib::spawn_future_local(async move {
            let set = given.is_some();
            match call(&state, "PUT", format!("shares/{id}/password"), Some(serde_json::json!({ "password": given })))
                .await
            {
                (204, _) => {
                    if let Some(row) = row.upgrade() {
                        let subtitle = row.subtitle().map(|text| text.replace(" · password", "")).unwrap_or_default();
                        row.set_subtitle(&if set { format!("{subtitle} · password") } else { subtitle });
                    }
                    state.toast(if set { "Password set" } else { "Password taken off" });
                }
                (0, _) => state.toast("Numa Home did not answer."),
                (_, said) => state.toast(said["error"].as_str().unwrap_or("Numa Home did not change the password.")),
            }
        });
    });
    dialog.present(Some(button));
}

fn end(state: &App, button: &gtk::Button, id: i64, row: &adw::ActionRow, group: &adw::PreferencesGroup) {
    let dialog = adw::AlertDialog::new(
        Some("End This Link?"),
        Some("Every address of this link stops working. This cannot be undone."),
    );
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("end", "End");
    dialog.set_response_appearance("end", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");
    let (state, row, group) = (state.clone(), row.downgrade(), group.downgrade());
    dialog.connect_response(None, move |_, response| {
        if response != "end" {
            return;
        }
        let (state, row, group) = (state.clone(), row.clone(), group.clone());
        glib::spawn_future_local(async move {
            match call(&state, "POST", format!("shares/{id}/revoke"), None).await {
                (204, _) => {
                    if let (Some(row), Some(group)) = (row.upgrade(), group.upgrade()) {
                        group.remove(&row);
                    }
                    state.toast("Link ended");
                }
                (0, _) => state.toast("Numa Home did not answer."),
                (_, said) => state.toast(said["error"].as_str().unwrap_or("Numa Home did not end the link.")),
            }
        });
    });
    dialog.present(Some(button));
}

fn proofs(state: &App, window: &adw::ApplicationWindow, album: &str) {
    let name = state
        .catalog
        .albums()
        .ok()
        .and_then(|all| all.into_iter().find(|(key, _)| key == album).map(|(_, name)| name))
        .unwrap_or_default();
    let title = adw::EntryRow::new();
    title.set_title("Title");
    title.set_text(&name);
    let watermark = adw::EntryRow::new();
    watermark.set_title("Watermark");
    watermark.set_text(&format!("© {}", account(state).name));
    let ends = adw::ComboRow::new();
    ends.set_title("Ends");
    ends.set_model(Some(&gtk::StringList::new(&ENDS.map(|(label, _)| label))));
    ends.set_selected(1);
    let group = adw::PreferencesGroup::new();
    group.add(&title);
    group.add(&watermark);
    group.add(&ends);
    let dialog = adw::AlertDialog::new(
        Some("Share as Proofs"),
        Some("A link for a client to choose from. They see previews of 2048 px at most, watermarked and marked with this link; no originals, no downloads, no names or places. The link keeps the photographs it is made with."),
    );
    dialog.set_extra_child(Some(&group));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("make", "Copy Link");
    dialog.set_default_response(Some("make"));
    dialog.set_close_response("cancel");
    let (state, parent, window, album) = (state.clone(), window.clone(), window.clone(), album.to_string());
    dialog.connect_response(None, move |_, response| {
        if response != "make" {
            return;
        }
        let days = ENDS[(ends.selected() as usize).min(ENDS.len() - 1)].1;
        let (state, window, album) = (state.clone(), window.clone(), album.clone());
        let (title, watermark) = (title.text().to_string(), watermark.text().to_string());
        glib::spawn_future_local(async move {
            if at_home(&state, &album).is_none() {
                album_round::now(&state).await;
            }
            let Some(home) = at_home(&state, &album) else {
                return state.toast("This album is not at Numa Home yet. Sign in to Numa Home, and it goes with the next sync.");
            };
            let body = serde_json::json!({ "album": home, "title": title, "watermark": watermark, "days": days });
            let (status, said) = call(&state, "POST", "shares".into(), Some(body)).await;
            match (status, said["link"].as_str()) {
                (200, Some(link)) => {
                    let base = said["base"].as_str().map_or_else(|| numa::io::home::base(&account(&state).address), str::to_string);
                    made(&state, &window, &format!("{base}{link}"), said["outside"].as_bool() != Some(false), "Send it to your client. Numa Home shows it only now; Copy on Share… makes another address, End stops them all.");
                }
                (0, _) => state.toast("Numa Home did not answer."),
                _ => state.toast(said["error"].as_str().unwrap_or("Numa Home did not make the link.")),
            }
        });
    });
    dialog.present(Some(&parent));
}

pub(super) fn ask(state: &App, window: &adw::ApplicationWindow, album: &str) {
    let group = adw::PreferencesGroup::new();
    let route = adw::SwitchRow::new();
    route.set_title("Shows the Route and the Places");
    route.set_subtitle("Off: no map, no route and no positions. A chapter keeps the name you gave it.");
    route.set_active(true);
    let positions = adw::SwitchRow::new();
    positions.set_title("Shows Where Each Photo Was Taken");
    positions.set_subtitle("Each day’s photos as a track on the map. Off: only the places of the chapters.");
    route.bind_property("active", &positions, "sensitive").sync_create().build();
    let password = adw::PasswordEntryRow::new();
    password.set_title("Password (optional)");
    let ends = adw::ComboRow::new();
    ends.set_title("Ends");
    ends.set_model(Some(&gtk::StringList::new(&ENDS.map(|(label, _)| label))));
    ends.set_selected(1);
    group.add(&route);
    group.add(&positions);
    group.add(&password);
    group.add(&ends);
    let dialog = adw::AlertDialog::new(Some("A Link to the Trip"), Some("Anyone with the link reads the trip: its route, its chapters and the photographs in them. Nothing else at Numa Home."));
    dialog.set_extra_child(Some(&group));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("make", "Copy Link");
    dialog.set_default_response(Some("make"));
    dialog.set_close_response("cancel");
    let (state, parent, window, album) = (state.clone(), window.clone(), window.clone(), album.to_string());
    dialog.connect_response(None, move |_, response| {
        if response != "make" {
            return;
        }
        let days = ENDS[(ends.selected() as usize).min(ENDS.len() - 1)].1;
        let password = Some(password.text().to_string()).filter(|text| !text.is_empty());
        let body = serde_json::json!({ "route": route.is_active(), "positions": route.is_active() && positions.is_active(), "password": password, "days": days });
        let (state, window, album) = (state.clone(), window.clone(), album.clone());
        glib::spawn_future_local(async move {

            if at_home(&state, &album).is_none() {
                album_round::now(&state).await;
            }
            let Some(home) = at_home(&state, &album) else {
                return state.toast("This trip is not at Numa Home yet. Sign in to Numa Home, and it goes with the next sync.");
            };
            let (status, said) = call(&state, "POST", format!("albums/{home}/links"), Some(body)).await;
            let account = account(&state);
            match (status, said["link"].as_str()) {
                (200, Some(link)) => {

                    let base = said["base"].as_str().map_or_else(|| numa::io::home::base(&account.address), str::to_string);
                    made(&state, &window, &format!("{base}{link}"), said["outside"].as_bool() != Some(false), "Send it to whoever should read the trip. Numa Home shows it only now; Copy on Share… makes another address, End stops them all.");
                }
                (0, _) => state.toast("Numa Home did not answer."),
                _ => state.toast(said["error"].as_str().unwrap_or("Numa Home did not make the link.")),
            }
        });
    });
    dialog.present(Some(&parent));
}

pub(super) fn at_home(state: &App, album: &str) -> Option<String> {
    state
        .catalog
        .albums_at_home()
        .ok()
        .and_then(|paired| paired.into_iter().find(|(key, ..)| key == album).map(|(_, id, ..)| id))
}

pub(super) async fn call(
    state: &App,
    method: &'static str,
    path: String,
    body: Option<serde_json::Value>,
) -> (u16, serde_json::Value) {
    let call = Call { method, path, body: body.map(|body| body.to_string()), ..Call::default() };
    let account = account(state);
    let running: Running = Rc::default();
    let (status, said) =
        sync::status_and_body(&curl(sync::album_call(&account.address, &call), account.header(), &running).await);
    (status, serde_json::from_str(&said).unwrap_or_default())
}

pub(super) fn publish_state(state: &App, album: &str, into: &gtk::Box) {
    if !account(state).signed_in() {
        return;
    }
    let Some(home) = at_home(state, album) else { return };
    let (state, album, into) = (state.clone(), album.to_string(), into.downgrade());
    glib::spawn_future_local(async move {
        let (status, said) = call(&state, "GET", format!("albums/{home}/publish"), None).await;
        let Some(into) = into.upgrade() else { return };
        if status != 200 || said["draft"].as_bool() != Some(true) {
            return;
        }
        let note = gtk::Label::new(Some("Changes not published"));
        note.add_css_class("caption");
        note.add_css_class("dim-label");
        let publish = gtk::Button::with_label("Publish…");
        publish.add_css_class("pill");
        publish.connect_clicked(glib::clone!(
            #[weak]
            note,
            move |button| ask_publish(&state, button, &note, &album, &said)
        ));
        into.prepend(&publish);
        into.prepend(&note);
    });
}

fn changes_of(said: &serde_json::Value) -> String {
    let count = |key: &str| said[key].as_u64().unwrap_or(0);
    let parts: Vec<String> = [
        ("added", "photos added"),
        ("removed", "taken out"),
        ("words", "texts written or changed"),
        ("chapters_added", "chapters added"),
        ("chapters_removed", "chapters taken out"),
    ]
    .iter()
    .filter(|(key, _)| count(key) > 0)
    .map(|(key, what)| format!("{} {what}", count(key)))
    .collect();
    let changes = if parts.is_empty() { "the layout changed".to_string() } else { parts.join(", ") };
    format!("Since it was published: {changes}. Everyone with a link then reads the trip as it is now.")
}

fn ask_publish(state: &App, button: &gtk::Button, note: &gtk::Label, album: &str, said: &serde_json::Value) {
    let dialog = adw::AlertDialog::new(Some("Publish the Changes?"), Some(&changes_of(said)));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("publish", "Publish");
    dialog.set_default_response(Some("publish"));
    dialog.set_close_response("cancel");
    let parent = button.clone();
    let (state, button, note, album) = (state.clone(), button.clone(), note.clone(), album.to_string());
    dialog.connect_response(None, move |_, response| {
        if response != "publish" {
            return;
        }
        let (state, button, note, album) = (state.clone(), button.clone(), note.clone(), album.clone());
        glib::spawn_future_local(async move {

            album_round::now(&state).await;
            let Some(home) = at_home(&state, &album) else { return };
            match call(&state, "POST", format!("albums/{home}/publish"), None).await {
                (200, _) => {
                    button.set_visible(false);
                    note.set_visible(false);
                    state.toast("Published");
                }
                (0, _) => state.toast("Numa Home did not answer."),
                (_, said) => state.toast(said["error"].as_str().unwrap_or("Numa Home did not publish the trip.")),
            }
        });
    });
    dialog.present(Some(&parent));
}

fn made(state: &App, window: &adw::ApplicationWindow, link: &str, outside: bool, said: &str) {
    window.clipboard().set_text(link);
    let field = gtk::Entry::new();
    field.set_text(link);
    field.set_editable(false);
    let mut body = said.to_string();
    if !outside {
        body.push_str("\n\nThis link opens only at home: Numa Home is closed to the outside. Settings › Reachable at Numa Home opens share links.");
    }
    let dialog = adw::AlertDialog::new(Some("Link Made"), Some(&body));
    dialog.set_extra_child(Some(&field));
    dialog.add_response("done", "Done");
    dialog.set_default_response(Some("done"));
    dialog.set_close_response("done");
    dialog.present(Some(window));
    state.toast("Link copied");
}
