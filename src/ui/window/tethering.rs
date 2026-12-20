use super::*;
use numa::io::import::{self, Place};
use numa::tether::{Destination, Event, Naming, Session, Waiting};

const RAWS_ONLY: &str = "tether-raws-only";

const BACKUP: &str = "tether-backup";

const NAMING: &str = "tether-naming";
const WORD: &str = "tether-word";

const OUTSIDE: &str = "Choose a folder outside the first one: it would hold every photograph twice";

thread_local! {
    static TETHER: RefCell<Option<Tether>> = const { RefCell::new(None) };
    static BANNER: adw::Banner = adw::Banner::new("");
    static GENERATION: Cell<u64> = const { Cell::new(0) };

    static PILL: gtk::MenuButton = gtk::MenuButton::builder()
        .child(&adw::ButtonContent::builder().icon_name("camera-photo-symbolic").build())
        .tooltip_text("Shoot tethered or import")
        .valign(gtk::Align::Center)
        .visible(false)
        .build();

    static FOUND: RefCell<Option<String>> = const { RefCell::new(None) };
    static LOOKING: Cell<bool> = const { Cell::new(false) };
    static AGAIN: Cell<bool> = const { Cell::new(false) };

    static CABLES: RefCell<Vec<gio::FileMonitor>> = const { RefCell::new(Vec::new()) };
}

struct Tether {
    state: App,

    generation: u64,
    session: Session,

    live_gives: bool,

    fires: bool,

    usb2: bool,
    library: Library,
    camera: Option<String>,
    waiting: Option<Waiting>,
    received: usize,

    last: Option<i64>,
    same_edit: bool,

    queue: Vec<PathBuf>,
    taking: bool,

    shots: usize,
}

pub(super) fn last_shot() -> Option<i64> {
    TETHER.with(|tether| tether.borrow().as_ref().and_then(|tether| tether.last))
}

pub(super) fn with_session(ask: impl FnOnce(&Session)) -> bool {
    TETHER.with(|tether| tether.borrow().as_ref().map(|tether| ask(&tether.session)).is_some())
}

pub(super) fn set_live(on: bool) {
    with_session(|session| session.set_live(on));
}

pub(super) fn tethering() -> bool {
    TETHER.with(|tether| tether.borrow().is_some())
}

pub(super) fn tethering_into(library: i64) -> bool {
    TETHER.with(|tether| tether.borrow().as_ref().is_some_and(|tether| tether.library.id == library))
}

pub(super) fn tether_banner() -> adw::Banner {
    BANNER.with(Clone::clone)
}

pub(super) fn camera_pill() -> gtk::MenuButton {
    PILL.with(Clone::clone)
}

pub(super) fn install_tethering(state: &App, window: &adw::ApplicationWindow) {
    let start = gio::SimpleAction::new("tether", None);

    start.set_enabled(false);
    glib::timeout_add_seconds_local_once(
        2,
        glib::clone!(
            #[strong]
            state,
            move || {
                glib::spawn_future_local(async move {
                    let available = gio::spawn_blocking(numa::tether::available).await.unwrap_or(false);
                    enable_actions(&state);
                    if available {
                        watch_cables();
                    }
                });
            }
        ),
    );
    start.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| tether_dialog(&state, &window)
    ));
    window.add_action(&start);
    let import = gio::SimpleAction::new("import-photos", None);
    import.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| import_from_camera(&state, &window)
    ));
    window.add_action(&import);
    camera_pill().set_menu_model(Some(&pill_menu(false)));

    let live = gio::SimpleAction::new_stateful("tether-live", None, &false.to_variant());
    live.set_enabled(false);
    live.connect_change_state(glib::clone!(
        #[strong]
        state,
        move |action, value| {
            let on = value.and_then(|value| value.get::<bool>()).unwrap_or(false);
            action.set_state(&on.to_variant());
            show_live_view(on);

            if on && state.loupe.at.get().is_some() {
                close_loupe(&state);
            }
            show_shot(&state);
        }
    ));
    window.add_action(&live);
    let shoot_action = gio::SimpleAction::new("tether-shoot", None);
    shoot_action.set_enabled(false);
    shoot_action.connect_activate(|_, _| shoot());
    window.add_action(&shoot_action);
    if let Some(app) = window.application() {

        app.set_accels_for_action("win.tether-shoot", &["F12"]);
    }

    let new_shot = gio::SimpleAction::new("tether-new-shot", None);
    new_shot.set_enabled(false);
    new_shot.connect_activate(glib::clone!(
        #[weak]
        window,
        move |_, _| new_shot_dialog(&window)
    ));
    window.add_action(&new_shot);
    if let Some(app) = window.application() {
        app.set_accels_for_action("win.tether-new-shot", &["<primary><shift>t"]);
    }
    let stop = gio::SimpleAction::new("tether-stop", None);
    stop.set_enabled(false);
    stop.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| stop_tethering(&state)
    ));
    window.add_action(&stop);
    let banner = tether_banner();
    banner.set_button_label(Some("Stop"));
    banner.connect_button_clicked(glib::clone!(
        #[strong]
        state,
        move |_| stop_tethering(&state)
    ));
}

pub(super) fn turn_on(state: &App, on: bool) {
    state.catalog.remember(numa::io::pages::EXPERIMENT_TETHERING, &on);
    numa::tether::turn_on(on);
    super::sidebar::show_tethering(numa::tether::available());
    enable_actions(state);
}

pub(super) fn recall(state: &App) {
    numa::tether::turn_on(state.catalog.recall::<bool>(numa::io::pages::EXPERIMENT_TETHERING).unwrap_or(false));
}

fn enable_actions(state: &App) {
    let Some(window) = state.stack.root().and_downcast::<adw::ApplicationWindow>() else { return };
    let running = tethering();
    let live = TETHER.with(|tether| tether.borrow().as_ref().is_some_and(|tether| tether.live_gives));
    let fires = TETHER.with(|tether| tether.borrow().as_ref().is_some_and(|tether| tether.fires));

    show_shutter(fires);
    for (name, enabled) in [
        ("tether", !running && numa::tether::available()),
        ("tether-stop", running),
        ("tether-live", live),
        ("tether-shoot", running && fires),
        ("tether-new-shot", running),
    ] {
        if let Some(action) = window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
            action.set_enabled(enabled);
        }
    }
    light_pill();
}

fn import_from_camera(state: &App, window: &adw::ApplicationWindow) {
    let camera = gio::VolumeMonitor::get().volumes().into_iter().find(|volume| {
        matches!(volume.activation_root().and_then(|root| root.uri_scheme()).as_deref(), Some("gphoto2" | "mtp"))
    });
    let Some(volume) = camera else { return import_dialog(state, window, None) };
    if let Some(mount) = volume.get_mount() {
        return import_dialog(state, window, mount.root().path());
    }
    volume.clone().mount(
        gio::MountMountFlags::NONE,
        None::<&gio::MountOperation>,
        gio::Cancellable::NONE,
        glib::clone!(
            #[strong]
            state,
            #[weak]
            window,
            move |done| {
                if let Err(err) = &done {
                    log::warn!("import: the camera did not mount: {err}");
                }
                import_dialog(&state, &window, volume.get_mount().and_then(|mount| mount.root().path()));
            }
        ),
    );
}

fn watch_cables() {
    look_for_camera();
    let Ok(buses) = std::fs::read_dir("/dev/bus/usb") else { return };
    let watches: Vec<gio::FileMonitor> = buses
        .flatten()
        .filter_map(|bus| {
            gio::File::for_path(bus.path()).monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE).ok()
        })
        .collect();
    for watch in &watches {
        watch.connect_changed(|_, _, _, event| {
            if matches!(event, gio::FileMonitorEvent::Created | gio::FileMonitorEvent::Deleted) {
                look_for_camera();
            }
        });
    }
    CABLES.with(|kept| *kept.borrow_mut() = watches);
}

fn look_for_camera() {
    if LOOKING.with(|looking| looking.replace(true)) {
        AGAIN.with(|again| again.set(true));
        return;
    }
    glib::spawn_future_local(async {
        let found = gio::spawn_blocking(numa::tether::cameras).await.unwrap_or_default();
        FOUND.with(|kept| *kept.borrow_mut() = found.into_iter().next());
        LOOKING.with(|looking| looking.set(false));
        light_pill();
        if AGAIN.with(|again| again.replace(false)) {
            look_for_camera();
        }
    });
}

fn pill_menu(running: bool) -> gio::Menu {
    let offers = gio::Menu::new();
    let items: &[(&str, &str)] = match running {
        false => &[("Shoot Tethered…", "win.tether"), ("Import…", "win.import-photos")],
        true => &[
            ("Live View", "win.tether-live"),
            ("Take Photo", "win.tether-shoot"),
            ("New Shot…", "win.tether-new-shot"),
            ("Stop Tethering", "win.tether-stop"),
        ],
    };
    for (label, action) in items {
        let item = gio::MenuItem::new(Some(label), Some(action));
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        offers.append_item(&item);
    }
    offers
}

fn light_pill() {
    let found = FOUND.with(|found| found.borrow().clone());
    let running = tethering();
    PILL.with(|pill| {

        let tip = if running { "Live view or stop tethering" } else { "Shoot tethered or import" };
        if pill.tooltip_text().as_deref() != Some(tip) {
            pill.set_menu_model(Some(&pill_menu(running)));
            pill.set_tooltip_text(Some(tip));
        }
        if let (Some(name), Some(content)) = (&found, pill.child().and_downcast::<adw::ButtonContent>()) {
            content.set_label(name);
        }
        pill.set_visible(found.is_some());
    });
}

pub(super) fn tether_dialog(state: &App, window: &adw::ApplicationWindow) {
    let dialog = adw::Dialog::new();
    dialog.set_title("Shoot Tethered");
    dialog.set_content_width(480);
    let go = primary_button("Start");
    let view = adw::ToolbarView::new();
    view.add_top_bar(&dialog_header(&dialog, &go));
    let page = adw::PreferencesPage::new();
    view.set_content(Some(&page));
    dialog.set_child(Some(&view));

    let camera_group = adw::PreferencesGroup::new();
    camera_group.set_title("Camera");
    camera_group.set_description(Some(
        "Connect it with its cable and switch it on. A Fujifilm wants USB Tether Shooting in its \
         connection settings, a Sony PC Remote. Each photograph taken comes straight in.",
    ));
    let camera = adw::ActionRow::new();
    let again = gtk::Button::with_label("Look Again");
    again.add_css_class("flat");
    again.set_valign(gtk::Align::Center);
    camera.add_suffix(&again);
    camera_group.add(&camera);
    page.add(&camera_group);
    let look = glib::clone!(
        #[weak]
        camera,
        #[weak]
        again,
        move || {
            camera.set_title("Looking for a camera…");
            again.set_visible(false);
            glib::spawn_future_local(async move {
                let found = gio::spawn_blocking(numa::tether::cameras).await.unwrap_or_default();
                match found.first() {
                    Some(name) => set_row_title(&camera, name),
                    None => camera.set_title("No camera found yet"),
                }
                again.set_visible(found.is_empty());
            });
        }
    );
    again.connect_clicked(glib::clone!(
        #[strong]
        look,
        move |_| look()
    ));
    look();

    let into_group = adw::PreferencesGroup::new();
    into_group.set_title("Into");
    let (into, place) = into_row(state, &dialog);
    into_group.add(&into);
    let (second, backup) = second_copy_row(state, &place, &dialog);
    into_group.add(&second);
    page.add(&into_group);
    let (names, naming, word) = names_group(state, &place.borrow());
    page.add(&names);

    let same_group = adw::PreferencesGroup::new();

    let raws = adw::SwitchRow::new();
    raws.set_title("Only the Raws");
    raws.set_subtitle("A JPEG or HEIF the camera makes beside a raw is left out");
    raws.set_active(state.catalog.setting(RAWS_ONLY).as_deref() != Some("0"));
    same_group.add(&raws);
    page.add(&same_group);

    go.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        place,
        #[weak]
        dialog,
        #[weak]
        raws,
        #[strong]
        backup,
        #[weak]
        naming,
        #[weak]
        word,
        #[weak]
        second,
        move |_| {

            let backup = backup.borrow().clone();
            if backup.as_ref().is_some_and(|backup| numa::tether::overlaps(&place_path(&place.borrow()), backup)) {
                second.set_subtitle(OUTSIDE);
                return;
            }
            dialog.close();
            let _ = state.catalog.set_setting(RAWS_ONLY, if raws.is_active() { "1" } else { "0" });
            let kept = backup.as_ref().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
            let _ = state.catalog.set_setting(BACKUP, &kept);
            let _ = state.catalog.set_setting(NAMING, &naming.selected().to_string());
            let _ = state.catalog.set_setting(WORD, &word.text());
            let place = place.borrow().clone();
            let to = Destination {
                backup,
                naming: Naming::ALL[naming.selected() as usize % Naming::ALL.len()],
                word: word.text().into(),
                ..Destination::default()
            };
            start_tethering(&state, place, false, raws.is_active(), to);
        }
    ));
    dialog.present(Some(window));
}

fn into_row(state: &App, dialog: &adw::Dialog) -> (adw::ActionRow, Rc<RefCell<Place>>) {

    let now = glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
    let today = import::Shoot { first: now, last: now, photos: Vec::new() };
    let place = match import::suggest(&today, &import_spans(state), import_offset()) {

        Place::New(path) => match state.libraries.all.borrow().iter().find(|library| library.path == path) {
            Some(library) => Place::Library(library.clone()),
            None => Place::New(path),
        },
        place => place,
    };
    let place = Rc::new(RefCell::new(place));
    let into = adw::ActionRow::new();
    describe_place(&into, &place.borrow());
    let change = gtk::Button::with_label("Change…");
    change.add_css_class("flat");
    change.set_valign(gtk::Align::Center);
    change.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        place,
        #[weak]
        dialog,
        #[weak]
        into,
        move |_| {
            let chooser = gtk::FileDialog::new();
            chooser.set_title("Shoot into this folder");
            let (state, place) = (state.clone(), place.clone());
            glib::spawn_future_local(async move {
                let window = dialog.root().and_downcast::<gtk::Window>();
                let Some(path) = chooser.select_folder_future(window.as_ref()).await.ok().and_then(|file| file.path())
                else {
                    return;
                };
                let library = state.libraries.all.borrow().iter().find(|library| library.path == path).cloned();
                *place.borrow_mut() = library.map_or(Place::New(path), Place::Library);
                describe_place(&into, &place.borrow());
            });
        }
    ));
    into.add_suffix(&change);
    (into, place)
}

fn second_copy_row(
    state: &App,
    place: &Rc<RefCell<Place>>,
    dialog: &adw::Dialog,
) -> (adw::ActionRow, Rc<RefCell<Option<PathBuf>>>) {

    let backup =
        Rc::new(RefCell::new(state.catalog.setting(BACKUP).filter(|path| !path.is_empty()).map(PathBuf::from)));
    let second = adw::ActionRow::new();
    second.set_title("Second Copy");
    let choose = gtk::Button::with_label("Choose…");
    choose.add_css_class("flat");
    choose.set_valign(gtk::Align::Center);
    let clear = gtk::Button::from_icon_name("edit-clear-symbolic");
    clear.add_css_class("flat");
    clear.set_valign(gtk::Align::Center);
    clear.set_tooltip_text(Some("No Second Copy"));
    second.add_suffix(&clear);
    second.add_suffix(&choose);
    let describe_backup = glib::clone!(
        #[weak]
        second,
        #[weak]
        clear,
        #[strong]
        backup,
        move || {
            match backup.borrow().as_ref() {
                Some(path) => set_row_subtitle(&second, &path.display().to_string()),
                None => second.set_subtitle("None — each photograph is kept once"),
            }
            clear.set_visible(backup.borrow().is_some());
        }
    );
    describe_backup();
    clear.connect_clicked(glib::clone!(
        #[strong]
        backup,
        #[strong]
        describe_backup,
        move |_| {
            backup.borrow_mut().take();
            describe_backup();
        }
    ));
    choose.connect_clicked(glib::clone!(
        #[strong]
        place,
        #[strong]
        backup,
        #[strong]
        describe_backup,
        #[weak]
        dialog,
        #[weak]
        second,
        move |_| {
            let chooser = gtk::FileDialog::new();
            chooser.set_title("Keep a second copy in this folder");
            let (place, backup, describe_backup) = (place.clone(), backup.clone(), describe_backup.clone());
            glib::spawn_future_local(async move {
                let window = dialog.root().and_downcast::<gtk::Window>();
                let Some(path) = chooser.select_folder_future(window.as_ref()).await.ok().and_then(|file| file.path())
                else {
                    return;
                };
                if numa::tether::overlaps(&place_path(&place.borrow()), &path) {
                    second.set_subtitle(OUTSIDE);
                    return;
                }
                *backup.borrow_mut() = Some(path);
                describe_backup();
            });
        }
    ));
    (second, backup)
}

fn names_group(state: &App, place: &Place) -> (adw::PreferencesGroup, adw::ComboRow, adw::EntryRow) {

    let names_group = adw::PreferencesGroup::new();
    let shoot = match place {
        Place::Library(library) => library.label(),
        Place::New(path) => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
    };
    let naming = adw::ComboRow::new();
    naming.set_title("File Names");
    let shown: Vec<String> = Naming::ALL.iter().map(|naming| naming_shown(*naming)).collect();
    naming.set_model(Some(&gtk::StringList::new(&shown.iter().map(String::as_str).collect::<Vec<_>>())));
    let chosen = state.catalog.setting(NAMING).and_then(|at| at.parse::<u32>().ok()).unwrap_or(0);
    naming.set_selected(chosen.min(Naming::ALL.len() as u32 - 1));
    names_group.add(&naming);
    let word = adw::EntryRow::new();
    word.set_title("Client or Product");
    word.set_text(&state.catalog.setting(WORD).unwrap_or_default());
    names_group.add(&word);
    let example = glib::clone!(
        #[weak]
        naming,
        #[weak]
        word,
        move || {
            let chosen = Naming::ALL[naming.selected() as usize % Naming::ALL.len()];
            word.set_visible(chosen.uses_word());
            let to = Destination {
                naming: chosen,
                shoot: shoot.clone(),
                word: word.text().into(),
                ..Destination::default()
            };
            naming.set_subtitle(&to.file_name("DSCF0001.RAF", 1));
        }
    );
    example();
    naming.connect_selected_notify(glib::clone!(
        #[strong]
        example,
        move |_| example()
    ));
    word.connect_changed(move |_| example());
    (names_group, naming, word)
}

fn naming_shown(naming: Naming) -> String {
    match naming {
        Naming::Camera => "The Camera's Own",
        Naming::ShootNumber => "Shoot and Number",
        Naming::WordNumber => "Client and Number",
        Naming::ShootWordNumber => "Shoot, Client and Number",
        Naming::WordCamera => "Client and the Camera's Own",
    }
    .into()
}

fn new_shot_dialog(window: &adw::ApplicationWindow) {
    let shots = TETHER.with(|tether| tether.borrow().as_ref().map(|tether| tether.shots));
    let Some(shots) = shots else { return };
    let dialog = adw::AlertDialog::new(Some("New Shot"), Some("The next photographs go into a folder of their own."));
    let name = gtk::Entry::new();
    name.set_text(&format!("Shot {}", shots + 1));
    name.set_activates_default(true);
    dialog.set_extra_child(Some(&name));
    dialog.add_responses(&[("cancel", "Cancel"), ("start", "Start Shot")]);
    dialog.set_default_response(Some("start"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("start"), move |_, _| {
        let name = name.text();
        if numa::tether::word_shown(&name).is_empty() {
            return;
        }
        let library = TETHER.with(|tether| {
            let mut tether = tether.borrow_mut();
            let tether = tether.as_mut()?;
            tether.session.new_shot(&name);
            tether.shots += 1;
            Some(tether.state.clone())
        });
        if let Some(state) = library {
            state.toast(&format!("New shot: {}", numa::tether::word_shown(&name)));
        }
    });
    dialog.present(Some(window));
}

fn place_path(place: &Place) -> PathBuf {
    match place {
        Place::Library(library) => library.path.clone(),
        Place::New(path) => path.clone(),
    }
}

fn describe_place(row: &adw::ActionRow, place: &Place) {
    match place {
        Place::Library(library) => {
            set_row_title(row, &library.label());
            row.set_subtitle("This folder");
        }
        Place::New(path) => {
            set_row_title(row, &path.file_name().unwrap_or_default().to_string_lossy());
            set_row_subtitle(row, &format!("A new folder in {}", path.parent().unwrap_or(path).display()));
        }
    }
}

fn start_tethering(state: &App, place: Place, same_edit: bool, raws_only: bool, to: Destination) {
    let library = match place {
        Place::Library(library) => library,
        Place::New(path) => match std::fs::create_dir_all(&path)
            .map_err(|err| err.to_string())
            .and_then(|_| state.catalog.add_library(&path))
        {
            Ok(library) => library,
            Err(err) => {
                state.toast(&format!("Could not make {}: {err}", path.display()));
                return;
            }
        },
    };
    state.libraries.filter.borrow_mut().in_one_library();
    reload_libraries(state);
    select_library(state, library.id);
    if state.stack.visible_child_name().as_deref() != Some("editor") {
        state.stack.set_visible_child_name("library");

        let wall = state.grid.wall.clone();
        glib::idle_add_local_once(move || {
            wall.grab_focus();
        });

        let newest = state.grid.order.borrow().iter().copied().max();
        if let Some(newest) = newest {
            show_in_loupe(state, newest);
        }
    }

    let generation = GENERATION.with(|counter| {
        counter.set(counter.get() + 1);
        counter.get()
    });
    let told = move |event: Event| glib::MainContext::default().invoke(move || heard(generation, event));
    let to = Destination { library: library.path.clone(), shoot: library.label(), ..to };
    let Some(session) = numa::tether::start(to, told) else {
        state.toast("Tethering needs camera support that is not installed");
        return;
    };
    session.set_raws_only(raws_only);
    release_camera();
    TETHER.with(|tether| {
        *tether.borrow_mut() = Some(Tether {
            state: state.clone(),
            generation,
            session,
            live_gives: true,
            fires: true,
            usb2: false,
            library,
            camera: None,
            waiting: None,
            received: 0,
            last: None,
            same_edit,
            queue: Vec::new(),
            taking: false,
            shots: 0,
        })
    });
    say();
    BANNER.with(|banner| banner.set_revealed(true));
    enable_actions(state);
}

fn stop_tethering(state: &App) {

    let Some(stopped) = TETHER.with(|tether| tether.borrow_mut().take()) else { return };
    BANNER.with(|banner| banner.set_revealed(false));
    if let Some(live) = state
        .stack
        .root()
        .and_downcast::<adw::ApplicationWindow>()
        .and_then(|window| window.lookup_action("tether-live"))
    {
        live.change_state(&false.to_variant());
    }
    enable_actions(state);

    rescan_in_background(state, true);
    state.toast(&match stopped.received {
        0 => "Tethering stopped".to_string(),
        1 => "Tethering stopped · 1 photo".to_string(),
        count => format!("Tethering stopped · {} photos", places::grouped(count as i64)),
    });
}

fn release_camera() {
    for mount in gio::VolumeMonitor::get().mounts() {
        if mount.root().uri_scheme().as_deref() == Some("gphoto2") {
            mount.unmount_with_operation(
                gio::MountUnmountFlags::NONE,
                None::<&gio::MountOperation>,
                gio::Cancellable::NONE,
                |done| {
                    if let Err(err) = done {
                        log::warn!("tethering: the camera's mount stayed: {err}");
                    }
                },
            );
        }
    }
}

fn heard(generation: u64, event: Event) {
    let Some(state) = TETHER.with(|tether| {
        tether.borrow().as_ref().filter(|tether| tether.generation == generation).map(|tether| tether.state.clone())
    }) else {
        return;
    };
    let with = |change: &mut dyn FnMut(&mut Tether)| TETHER.with(|tether| tether.borrow_mut().as_mut().map(change));
    match event {

        Event::Frame => {
            let frame = TETHER.with(|tether| tether.borrow().as_ref().and_then(|tether| tether.session.frame()));
            if let Some(frame) = frame {
                show_live_frame(frame);
            }
            return;
        }
        Event::Settings(settings) => {
            show_camera_settings(settings);
            return;
        }
        Event::NotSet(asked, why) => {
            state.toast(&format!("The camera did not take {asked}: {why}"));
            return;
        }
        Event::NoShutter => {
            with(&mut |tether| tether.fires = false);
            enable_actions(&state);
            return;
        }
        Event::NoLiveView => {
            let mut camera = None;
            with(&mut |tether| {
                tether.live_gives = false;
                camera = tether.camera.clone();
            });
            no_live_view(camera.as_deref());
            enable_actions(&state);
            return;
        }
        Event::NotTaken(why) => {
            shutter_ready();
            state.toast(&format!("The camera did not take the photo: {why}"));
            return;
        }
        Event::Usb2(_) => {
            with(&mut |tether| tether.usb2 = true);
        }
        Event::Connected(name) => {
            let mut back = false;
            with(&mut |tether| {
                back = tether.waiting == Some(Waiting::Lost);
                tether.camera = Some(name.clone());
                tether.waiting = None;
                tether.live_gives = true;
                tether.fires = true;
                tether.usb2 = false;
            });
            enable_actions(&state);
            if back {
                state.toast(&format!("{name} is back"));
            }
        }
        Event::Waiting(why) => {
            let (mut camera, mut before) = (None, None);
            with(&mut |tether| {
                before = tether.waiting.replace(why);
                camera = tether.camera.clone();
            });
            match why {
                Waiting::Held => release_camera(),

                Waiting::Lost if before == Some(Waiting::NotShooting) => {}

                Waiting::Lost => state.toast(&format!(
                    "{} is not answering — Numa waits for it",
                    camera.as_deref().unwrap_or("The camera")
                )),
                Waiting::NotShooting => state.toast(&format!(
                    "{} is set to read its card — {}",
                    camera.as_deref().unwrap_or("The camera"),
                    switch_to(camera.as_deref())
                )),
                Waiting::NoCamera => {}
            }
        }
        Event::Arrived(path) => {
            shutter_ready();
            let mut start = false;
            with(&mut |tether| {
                tether.received += 1;
                tether.queue.push(path.clone());
                start = !std::mem::replace(&mut tether.taking, true);
            });
            if start {
                take_in(&state);
            }
        }
        Event::Failed(name, why) => {
            shutter_ready();
            state.toast(&format!("{name} could not be fetched from the camera: {why}"));
        }
        Event::NotCopied(name, why) => {
            state.toast(&format!("{name} is in the folder, not in the second copy: {why}"));
            return;
        }
    }
    say();
}

fn switch_to(camera: Option<&str>) -> &'static str {
    match camera.unwrap_or_default() {
        name if name.starts_with("Fujifilm") => "choose USB Tether Shooting in its connection settings",
        name if name.starts_with("Sony") => "choose PC Remote in its USB connection settings",
        _ => "set it to tethering in its connection settings",
    }
}

const USB2_TIP: &str = "USB 2: photos come in slowly. A USB 3 cable is faster, if the camera takes one.";

fn say() {
    let line = TETHER.with(|tether| {
        let tether = tether.borrow();
        let tether = tether.as_ref()?;
        let camera = tether.camera.as_deref().unwrap_or("The camera");
        Some(match (tether.waiting, &tether.camera) {
            (Some(Waiting::Held), _) => format!("{camera} is open in another program — Numa is asking for it"),
            (Some(Waiting::Lost), _) => format!("{camera} is not answering — switched off or unplugged"),
            (Some(Waiting::NotShooting), _) => {
                format!("{camera} is set to read its card — {}", switch_to(tether.camera.as_deref()))
            }
            (Some(Waiting::NoCamera), _) | (None, None) => {
                "Waiting for a camera — connect it with its cable and switch it on".to_string()
            }
            (None, Some(name)) => {
                let name = match tether.usb2 {
                    true => format!("{name} (USB 2 ⚠)"),
                    false => name.clone(),
                };
                match tether.received {
                    0 => format!("Tethered to {name} · into {}", tether.library.label()),
                    1 => format!("Tethered to {name} · 1 photo into {}", tether.library.label()),
                    count => format!(
                        "Tethered to {name} · {} photos into {}",
                        places::grouped(count as i64),
                        tether.library.label()
                    ),
                }
            }
        })
    });
    let usb2 =
        TETHER.with(|tether| tether.borrow().as_ref().is_some_and(|tether| tether.usb2 && tether.waiting.is_none()));
    if let Some(line) = line {
        BANNER.with(|banner| {
            banner.set_title(&glib::markup_escape_text(&line));
            banner.set_tooltip_text(usb2.then_some(USB2_TIP));
        });
    }
}

fn take_in(state: &App) {
    if state.libraries.scanning.get() {
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(250),
            glib::clone!(
                #[strong]
                state,
                move || take_in(&state)
            ),
        );
        return;
    }
    let Some((library, paths)) = TETHER.with(|tether| {
        tether.borrow_mut().as_mut().map(|tether| (tether.library.clone(), std::mem::take(&mut tether.queue)))
    }) else {
        return;
    };
    state.libraries.scanning.set(true);
    let known = state.catalog.known_files(&library).unwrap_or_default();
    let state = state.clone();
    glib::spawn_future_local(async move {
        let root = library.path.clone();
        let found = gio::spawn_blocking(move || numa::io::catalog::scan(&root, &known)).await;
        state.libraries.scanning.set(false);
        match found.map(|found| state.catalog.apply_scan(&library, &found)) {
            Ok(Ok(_)) => {
                show(&state, &library, &paths);
                read_arrivals(&state, &library, &paths);
            }
            Ok(Err(err)) => log::warn!("tethering: {}: {err}", library.path.display()),
            Err(_) => {}
        }
        let more = TETHER.with(|tether| {
            tether.borrow_mut().as_mut().is_some_and(|tether| {
                tether.taking = !tether.queue.is_empty();
                tether.taking
            })
        });
        if more {
            take_in(&state);
        }
    });
}

fn show(state: &App, library: &Library, paths: &[PathBuf]) {
    let Some((last, same_edit)) =
        TETHER.with(|tether| tether.borrow().as_ref().map(|tether| (tether.last, tether.same_edit)))
    else {
        return;
    };
    let photos = state.catalog.photos(library.id, &Filter::default()).unwrap_or_default();
    let new: Vec<&Photo> = paths.iter().filter_map(|path| photos.iter().find(|photo| photo.path == *path)).collect();

    let Some(newest) = new.iter().rev().find(|photo| raw::is_raw(&photo.path)).or(new.last()).map(|photo| photo.id)
    else {
        return;
    };

    let editing = state.stack.visible_child_name().as_deref() == Some("editor");

    let (open, merge) = match state.open.borrow().as_ref().map(|photo| &photo.source) {
        Some(Source::Photo { id, .. }) => (Some(*id), false),
        Some(Source::Bracket { .. }) => (None, true),
        None => (None, false),
    };

    if editing {
        save_open_edits(state);
    }
    if let Some(source) = last.filter(|_| same_edit).and_then(|last| state.catalog.load_edits(last).ok().flatten()) {
        let parts = EditParts { geometry: true, ..EditParts::default() };
        for photo in &new {
            let mut document = Document::new(photo.path.to_string_lossy().to_string());
            document.copy_from(&source, parts);
            if let Err(err) = state.catalog.save_edits(photo.id, &document) {
                log::warn!("tethering: {}: {err}", photo.path.display());
            }
        }
    }
    TETHER.with(|tether| {
        if let Some(tether) = tether.borrow_mut().as_mut() {
            tether.last = Some(newest);
        }
    });

    if state.libraries.current.borrow().as_ref().map(|open| open.id) != Some(library.id) {
        return;
    }

    let follow = |on: Option<i64>| last.is_none() || on.is_none() || on == last;
    let in_loupe = state.loupe.at.get().and_then(|at| id_at(state, at));
    let selected = selected_ids(state);
    let adjustment = state.grid.scroller.vadjustment();
    let was = adjustment.value();

    reload_grid(state);
    let select = |id: i64| {
        let at = state.grid.order.borrow().iter().position(|card| *card == id);
        if let Some(at) = at {
            state.grid.wall.select_only(at);
        }
        at
    };
    if editing {
        build_filmstrip(state);
        match (merge, open) {
            (false, open) if follow(open) => open_photo(state, newest),
            (_, Some(open)) => mark_filmstrip(state, open),
            _ => {}
        }
    } else if let Some(looking) = in_loupe {
        show_in_loupe(state, if follow(Some(looking)) { newest } else { looking });
    } else if last.is_none() && !live_showing() {

        show_in_loupe(state, newest);
    } else if selected.len() <= 1 && follow(selected.first().copied()) {
        if let Some(at) = select(newest) {
            state.grid.wall.reveal(at);
        }
    } else {
        if let [one] = selected[..] {
            select(one);
        }
        glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || adjustment.set_value(was));
    }
    show_shot(state);
}

fn read_arrivals(state: &App, library: &Library, paths: &[PathBuf]) {
    let photos = state.catalog.photos(library.id, &Filter::default()).unwrap_or_default();
    let work: Vec<(i64, PathBuf)> = paths
        .iter()
        .filter_map(|path| photos.iter().find(|photo| photo.path == *path))
        .map(|photo| (photo.id, photo.path.clone()))
        .collect();
    if work.is_empty() {
        return;
    }
    let (state, library) = (state.clone(), library.clone());
    glib::spawn_future_local(async move {
        let measured = gio::spawn_blocking(move || {
            use rayon::prelude::*;
            work.par_iter()
                .filter_map(|(id, path)| {
                    measure_photo(path)
                        .ok()
                        .map(|(frame, faces, face, embeddings)| (*id, frame, faces, face, embeddings))
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        if let Err(err) = state.catalog.save_analysis_batch(cull::VERSION, &measured) {
            log::warn!("tethering: the analysis was not kept: {err}");
            return;
        }
        words::read_imported(&state, &[library.id]);

        let fresh = state.catalog.photos(library.id, &Filter::default()).unwrap_or_default();
        for (id, ..) in &measured {
            let Some(photo) = fresh.iter().find(|photo| photo.id == *id) else { continue };
            state.grid.cards.borrow_mut().insert(*id, photo.clone());
            let at = state.grid.order.borrow().iter().position(|card| card == id);
            if let Some(at) = at {
                state.grid.wall.rebind(at);
            }
        }
        refresh_loupe_bar(&state);
    });
}
