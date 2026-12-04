use super::*;
use numa::io::catalog::SidecarReport;
use numa::io::sidecar::Sidecar;

pub(super) const WHAT: &str = "Stars, labels, keywords and edits from the .xmp files beside the raws";

fn answered_key(library: i64) -> String {
    format!("lightroom-edits-answered-{library}")
}

thread_local! {

    static OFFER: gtk::Revealer = gtk::Revealer::new();
    static COUNTED: RefCell<HashMap<i64, usize>> = RefCell::new(HashMap::new());
}

pub(super) fn install_sidecar_action(state: &App, window: &adw::ApplicationWindow) {
    let read = gio::SimpleAction::new("read-lightroom", None);
    read.connect_activate(glib::clone!(
        #[strong] state,
        move |_, _| confirm(&state)
    ));
    window.add_action(&read);
}

pub(super) fn library_here(state: &App) -> Option<Library> {
    let library = state.libraries.current.borrow().clone()?;
    let alone = !state.libraries.filter.borrow().spans_libraries();
    (alone && !state.catalog.is_offline(library.id) && !home_sync::is_home(state, library.id)).then_some(library)
}

async fn read_library(state: &App, library: i64) -> Vec<(i64, PathBuf, Sidecar)> {
    let photos = state.catalog.photos(library, &Filter::default()).unwrap_or_default();
    let ids: Vec<i64> = photos.iter().map(|photo| photo.id).collect();
    let paths = state.catalog.raw_paths(&ids);
    gio::spawn_blocking(move || paths.into_iter().filter_map(|(id, path)| Some((id, path.clone(), numa::io::sidecar::read(&path)?))).collect())
        .await
        .unwrap_or_default()
}

fn photos(n: usize) -> String {
    if n == 1 { "1 photo".to_string() } else { format!("{n} photos") }
}

pub(super) fn offer(state: &App) {
    OFFER.with(|row| row.set_reveal_child(false));
    let Some(library) = library_here(state) else { return };
    if state.catalog.recall::<bool>(&answered_key(library.id)).unwrap_or(false) {
        return;
    }
    if let Some(waiting) = COUNTED.with(|counted| counted.borrow().get(&library.id).copied()) {
        show_offer(state, library.id, waiting);
        return;
    }

    COUNTED.with(|counted| counted.borrow_mut().insert(library.id, 0));
    let state = state.clone();
    glib::spawn_future_local(async move {
        let read = read_library(&state, library.id).await;
        let waiting = state.catalog.sidecars_waiting(&read).unwrap_or(0);
        COUNTED.with(|counted| counted.borrow_mut().insert(library.id, waiting));
        if state.libraries.current.borrow().as_ref().map(|open| open.id) == Some(library.id) {
            show_offer(&state, library.id, waiting);
        }
    });
}

pub(super) fn walked(state: &App, library: i64) {
    COUNTED.with(|counted| counted.borrow_mut().remove(&library));
    offer(state);
}

fn show_offer(state: &App, library: i64, waiting: usize) {
    if waiting == 0 {
        return;
    }
    OFFER.with(|row| {
        row.set_child(Some(&offer_row(state, library, waiting)));
        row.set_reveal_child(true);
    });
}

pub(super) fn offer_place(state: &App) -> gtk::Revealer {
    OFFER.with(|row| {
        row.set_transition_type(gtk::RevealerTransitionType::SlideDown);
        row.set_transition_duration(200);

        state.loupe.reveal.bind_property("reveal-child", row, "visible").invert_boolean().sync_create().build();
        row.clone()
    })
}

fn offer_row(state: &App, library: i64, waiting: usize) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("clock-offer");
    let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
    words.set_hexpand(true);
    words.set_valign(gtk::Align::Center);
    let heading = gtk::Label::new(Some(&format!("{} {} Lightroom edits", photos(waiting), if waiting == 1 { "has" } else { "have" })));
    heading.add_css_class("heading");
    heading.set_xalign(0.0);
    let line = gtk::Label::new(Some(&format!("{WHAT}. Nothing set in Numa is replaced.")));
    line.add_css_class("dim-label");
    line.set_xalign(0.0);
    line.set_wrap(true);
    words.append(&heading);
    words.append(&line);
    row.append(&words);
    let read = gtk::Button::with_label("Read Them");
    read.set_valign(gtk::Align::Center);
    read.set_tooltip_text(Some(WHAT));
    let close = gtk::Button::from_icon_name("window-close-symbolic");
    close.add_css_class("flat");
    close.add_css_class("circular");
    close.set_valign(gtk::Align::Center);
    close.set_tooltip_text(Some("Not Now"));
    close.update_property(&[gtk::accessible::Property::Label("Not Now")]);
    let answer = Rc::new(glib::clone!(
        #[strong] state,
        move |reading: bool| {
            state.catalog.remember(&answered_key(library), &true);
            OFFER.with(|row| row.set_reveal_child(false));
            if reading {
                read_now(&state, library);
            }
        }
    ));
    let yes = answer.clone();
    read.connect_clicked(move |_| yes(true));
    close.connect_clicked(move |_| answer(false));
    row.append(&read);
    row.append(&close);
    row
}

fn confirm(state: &App) {
    let Some(library) = library_here(state) else {
        let current = state.libraries.current.borrow().clone();
        match current.filter(|library| state.catalog.is_offline(library.id)) {
            Some(library) => state.toast(&format!("{} is not connected — reading Lightroom edits waits until it is back", library.label())),
            None => state.toast("Open a library on this computer first"),
        }
        return;
    };
    let alert = adw::AlertDialog::new(
        Some("Read Lightroom Edits?"),
        Some(&format!(
            "{WHAT}, for every photo in {}. Nothing set in Numa is replaced: a photo edited here keeps its edit, and Lightroom's is kept beside it as a snapshot.",
            library.label()
        )),
    );
    alert.add_response("cancel", "Cancel");
    alert.add_response("read", "Read");
    alert.set_default_response(Some("read"));
    alert.set_close_response("cancel");
    let reader = state.clone();
    alert.connect_response(Some("read"), move |_, _| {
        reader.catalog.remember(&answered_key(library.id), &true);
        OFFER.with(|row| row.set_reveal_child(false));
        read_now(&reader, library.id);
    });
    alert.present(Some(&state.stack));
}

fn read_now(state: &App, library: i64) {
    let state = state.clone();
    glib::spawn_future_local(async move {
        let read = read_library(&state, library).await;
        match state.catalog.take_sidecars(&read) {
            Ok(report) if !report.any() => state.toast("No new Lightroom edits"),
            Ok(report) => {
                reload_grid(&state);
                tell_sidecars(&state, &report);
            }
            Err(err) => state.toast(&format!("The Lightroom edits could not be read: {err}")),
        }
    });
}

pub(super) fn tell_sidecars(state: &App, report: &SidecarReport) {
    if !report.any() {
        return;
    }
    let mut said = Vec::new();
    if report.edits > 0 {
        said.push(format!("Edits read for {}", photos(report.edits)));
    }
    if report.aside > 0 {
        said.push(format!("{} kept their edit, Lightroom's is a snapshot", photos(report.aside)));
    }
    if report.stars > 0 {
        said.push(format!("Stars read for {}", photos(report.stars)));
    }
    if report.labels > 0 {
        said.push(format!("Labels read for {}", photos(report.labels)));
    }
    if report.info > 0 {
        said.push(format!("Keywords and info read for {}", photos(report.info)));
    }
    let said = said.join(" · ");
    if report.ignored.is_empty() {
        state.toast(&said);
        return;
    }
    let body = format!(
        "Edits from another raw developer come close rather than exactly: the sliders mean \
         slightly different things in each application.\n\nNot carried over:\n{}",
        report.ignored.iter().map(|(what, n)| format!("• {what} — in {}", photos(*n))).collect::<Vec<_>>().join("\n")
    );
    let alert = adw::AlertDialog::new(Some(&said), Some(&body));
    alert.add_response("ok", "OK");
    alert.present(Some(&state.stack));
}
