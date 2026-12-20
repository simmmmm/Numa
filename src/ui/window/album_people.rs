use super::album_share::{at_home, call};
use super::*;

const LEVELS: [(&str, &str); 3] = [("Not Shared", ""), ("May Look", "view"), ("May Add", "add")];

pub(super) fn sheet(state: &App, window: &adw::ApplicationWindow, album: &str) {
    let Some(home) = at_home(state, album) else {
        state.toast("Numa Home has this album after its next round.");
        return;
    };
    let (state, window) = (state.clone(), window.clone());
    glib::spawn_future_local(async move {
        let path = format!("albums/{home}/people");
        let (status, said) = call(&state, "GET", path.clone(), None).await;
        if status != 200 {
            let why = said["error"].as_str().unwrap_or("Numa Home cannot be reached.").to_string();
            state.toast(&why);
            return;
        }
        let candidates: Vec<String> =
            said["candidates"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_string)).collect();
        let given = |name: &str| {
            said["people"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["account"].as_str().is_some_and(|account| account.eq_ignore_ascii_case(name)))
                .and_then(|row| row["level"].as_str())
                .unwrap_or("")
                .to_string()
        };
        let dialog = adw::AlertDialog::new(
            Some("Share Album"),
            Some(match candidates.is_empty() {
                true => "There is no one else in the house to share with.",
                false => "People you choose see this album, and the photographs of yours and theirs that are in it. May look only looks. May add also puts their own photographs in and writes the days of a trip. Sent Home stays private except for the photographs in this album.",
            }),
        );
        let group = adw::PreferencesGroup::new();
        let rows: Vec<(String, adw::ComboRow)> = candidates
            .iter()
            .map(|name| {
                let row = adw::ComboRow::new();
                row.set_title(name);
                row.set_model(Some(&gtk::StringList::new(&LEVELS.map(|(said, _)| said))));
                let now = given(name);
                row.set_selected(LEVELS.iter().position(|(_, level)| *level == now).unwrap_or(0) as u32);
                group.add(&row);
                (name.clone(), row)
            })
            .collect();
        if !rows.is_empty() {
            dialog.set_extra_child(Some(&group));
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("share", "Share");
            dialog.set_default_response(Some("share"));
        } else {
            dialog.add_response("cancel", "Done");
        }
        dialog.set_close_response("cancel");
        let state = state.clone();
        dialog.connect_response(Some("share"), move |_, _| {
            let people: serde_json::Map<String, serde_json::Value> = rows
                .iter()
                .filter_map(|(name, row)| {
                    let level = LEVELS.get(row.selected() as usize)?.1;
                    (!level.is_empty()).then(|| (name.clone(), serde_json::json!(level)))
                })
                .collect();
            let (state, path) = (state.clone(), path.clone());
            glib::spawn_future_local(async move {
                let body = serde_json::json!({ "people": people });
                match call(&state, "PUT", path, Some(body)).await {
                    (200, _) => state.toast("Album shared"),
                    (_, said) => state.toast(said["error"].as_str().unwrap_or("Numa Home cannot be reached.")),
                }
            });
        });
        dialog.present(Some(&window));
    });
}
