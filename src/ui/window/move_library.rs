use super::*;
use numa::io::home::{moved, sync};

fn their_library(state: &App) -> Option<i64> {
    let ids = selected_ids(state);
    let library = numa::io::catalog::library_of(*ids.first()?);
    (ids.iter().all(|id| numa::io::catalog::library_of(*id) == library)
        && home_sync::is_home(state, library)
        && home::account(state).signed_in())
    .then_some(library)
}

pub(super) fn offered(state: &App) -> bool {
    their_library(state).is_some()
}

pub(super) fn install(state: &App, window: &adw::ApplicationWindow) {
    let action = gio::SimpleAction::new("photo-move-library", None);
    action.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| ask(&state, &window)
    ));
    window.add_action(&action);
}

fn ask(state: &App, window: &adw::ApplicationWindow) {
    let Some(library) = their_library(state) else { return };
    let Some(link) = home_sync::linked(state, library) else { return };
    let photos = selected_ids(state);
    let ids = match moved::home_ids(&state.catalog, library, &link, &photos) {
        Ok(Some(ids)) => ids,
        Ok(None) => return state.toast(&format!("Some of these are not at {} yet", home::NUMA_HOME)),
        Err(err) => return state.toast(&err),
    };
    let (state, window) = (state.clone(), window.clone());
    glib::spawn_future_local(async move {
        let account = home::account(&state);
        let out = home::curl(sync::list_libraries(&account.address), account.header(), &home::Running::default()).await;
        let others: Vec<sync::Library> = match sync::libraries(&out) {
            Ok(all) => all.into_iter().filter(|it| it.id != link.library).collect(),
            Err(failure) => return state.toast(&home::said(failure, &account)),
        };
        if others.is_empty() {
            return state.toast(&format!("{} has no other folder yet", home::NUMA_HOME));
        }
        let names: Vec<&str> = others.iter().map(|it| it.name.as_str()).collect();
        let to = gtk::DropDown::from_strings(&names);
        let n = photos.len();
        let dialog = adw::AlertDialog::new(
            Some(&match n {
                1 => "Move 1 Photograph to Another Folder".to_string(),
                n => format!("Move {} Photographs to Another Folder", places::grouped(n as i64)),
            }),
            Some(&format!("At {}, with their stars, edits and albums.", home::NUMA_HOME)),
        );
        dialog.set_extra_child(Some(&to));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("move", "Move");
        dialog.set_default_response(Some("move"));
        dialog.set_close_response("cancel");
        let chosen = dialog.choose_future(Some(&window)).await;
        let Some(into) = others.get(to.selected() as usize).filter(|_| chosen == "move") else { return };

        let _held = home_sync::hold_rounds().await;
        let out = home::curl(
            sync::move_photos(&account.address, &ids, &into.id),
            account.header(),
            &home::Running::default(),
        )
        .await;
        match sync::moved(&out) {
            Ok(count) => {
                let Some(mut link) = home_sync::linked(&state, library) else { return };
                if let Err(err) = moved::moved_away(&state.catalog, library, &mut link, &photos) {
                    log::warn!("Move to Library: {err}");
                }
                home_sync::keep(&state, library, &link);
                reload_grid(&state);
                state.toast(&format!("Moved {} to {}", home_sync::photographs(count as usize), into.name));
            }
            Err(failure) => state.toast(&home::said(failure, &account)),
        }
    });
}
