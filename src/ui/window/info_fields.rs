use super::*;

const KEYWORDS_HINT: &str = "Comma between keywords, | between levels";

pub(super) fn info_group(state: &App, id: i64) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_description(Some(KEYWORDS_HINT));
    let info = state.catalog.info(id).unwrap_or_default();
    let row = |title: &str, text: &str| {
        let row = adw::EntryRow::new();
        row.set_title(title);
        row.set_text(text);
        row.set_show_apply_button(true);
        group.add(&row);
        row
    };
    let rows = [
        row("Title", &info.title),
        row("Keywords", &info.keywords.join(", ")),
        row("Copyright", &info.copyright),
        row("Location", &info.location),
    ];
    rows[1].set_tooltip_text(Some(KEYWORDS_HINT));

    let kept = Rc::new(RefCell::new(info));
    let keep = {
        let (state, rows, kept) = (state.clone(), rows.clone(), kept.clone());
        move || {
            let typed = Info {
                title: rows[0].text().to_string(),
                keywords: numa::io::catalog::keywords_from(&rows[1].text()),
                copyright: rows[2].text().to_string(),
                location: rows[3].text().to_string(),
            }
            .tidy();
            if *kept.borrow() == typed {
                return;
            }
            match state.catalog.set_info(id, &typed) {
                Ok(()) => {
                    rows[1].set_text(&typed.keywords.join(", "));
                    kept.replace(typed);
                    let state = state.clone();
                    glib::idle_add_local_once(move || home_sync::edited(&state, numa::io::catalog::library_of(id)));
                }
                Err(err) => state.toast(&format!("The info was not kept: {err}")),
            }
        }
    };
    let keep = Rc::new(keep);
    for row in &rows {
        row.connect_apply(glib::clone!(
            #[strong]
            keep,
            move |_| keep()
        ));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[strong]
            keep,
            move |_| keep()
        ));
        row.add_controller(focus);
        row.connect_unrealize(glib::clone!(
            #[strong]
            keep,
            move |_| keep()
        ));
    }
    group
}
