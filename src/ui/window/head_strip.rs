use super::*;
use numa::io::moments::{self, Step};

fn started_key(library: i64) -> String {
    format!("moments-started/{library}")
}

fn closed_key(library: i64) -> String {
    format!("head-strip-closed/{library}")
}

struct Strip {
    bar: gtk::Box,
    words: gtk::Label,
    unusable: gtk::LinkButton,
    aim: gtk::Box,

    aim_field: gtk::Entry,
    analyse: gtk::Button,
    go: gtk::Button,
    stacks: gtk::ToggleButton,

    library: Cell<Option<i64>>,
    wanted: Cell<bool>,
    photos: Cell<usize>,

    chosen: Cell<bool>,

    filling: Cell<bool>,
    actions: RefCell<Vec<gio::SimpleAction>>,
}

thread_local! {
    static STRIP: Strip = Strip {
        bar: gtk::Box::new(gtk::Orientation::Horizontal, 12),
        words: gtk::Label::new(None),
        unusable: gtk::LinkButton::with_label("", ""),
        aim: gtk::Box::new(gtk::Orientation::Horizontal, 8),
        aim_field: gtk::Entry::new(),
        analyse: gtk::Button::with_label("Analyse"),
        go: gtk::Button::new(),
        stacks: gtk::ToggleButton::with_label("Stacks"),
        library: Cell::new(None),
        wanted: Cell::new(false),
        photos: Cell::new(0),
        chosen: Cell::new(false),
        filling: Cell::new(false),
        actions: RefCell::new(Vec::new()),
    };
}

pub(super) fn build(state: &App, window: &adw::ApplicationWindow) -> gtk::Box {
    STRIP.with(|strip| {
        let bar = &strip.bar;

        bar.add_css_class("clock-offer");
        bar.add_css_class("head-strip");
        bar.set_visible(false);
        strip.words.add_css_class("numeric");
        strip.words.set_xalign(0.0);
        strip.words.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        line.append(&strip.words);
        line.append(&strip.unusable);
        bar.append(&line);
        strip.unusable.add_css_class("numeric");
        strip.unusable.set_tooltip_text(Some("The frames Numa found unusable, to keep or move to the trash"));
        strip.unusable.connect_activate_link(glib::clone!(
            #[strong]
            state,
            move |_| {
                if let Some(library) = STRIP.with(|strip| strip.library.get()) {
                    tidy::show_kind(&state, library, "unusable");
                }
                glib::Propagation::Stop
            }
        ));
        let room = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        room.set_hexpand(true);
        bar.append(&room);
        build_aim(state, strip);
        bar.append(&strip.aim);

        strip.analyse.set_tooltip_text(Some("Analyse sharpness, blown highlights, bursts and faces"));
        strip.analyse.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |button| analyse_library(&state, button)
        ));

        state.libraries.analyse_button.replace(Some(strip.analyse.clone()));
        strip.go.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| {

                if STRIP.with(|strip| strip.aim.is_visible())
                    && STRIP
                        .with(|strip| strip.library.get())
                        .is_some_and(|library| state.catalog.cull_target(library).is_none())
                {
                    save_aim(&state);
                }
                choosing::start(&state)
            }
        ));
        for button in [&strip.analyse, &strip.go] {
            button.set_valign(gtk::Align::Center);
            bar.append(button);
        }
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.add_css_class("circular");
        close.set_valign(gtk::Align::Center);
        close.set_tooltip_text(Some("Hide until new photographs come in"));
        close.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| put_away(&state)
        ));
        bar.append(&close);

        state.grid.wall.connect_selection_changed(|wall| {
            STRIP.with(|strip| {
                strip.chosen.set(wall.chosen() > 0);
                whiten(strip);
            })
        });
        build_stacks(state, strip);
        install(state, window, strip);
        state.grid.welcome.connect_visible_notify(glib::clone!(
            #[strong]
            state,
            move |_| follow(&state)
        ));
        cullbar::keep_focus(bar.upcast_ref());
        bar.clone()
    })
}

fn build_aim(state: &App, strip: &Strip) {
    let field = &strip.aim_field;
    field.set_width_chars(4);
    field.set_max_width_chars(4);
    field.set_max_length(4);
    EditableExt::set_alignment(field, 0.5);
    field.set_input_purpose(gtk::InputPurpose::Digits);
    field.set_valign(gtk::Align::Center);
    field.set_tooltip_text(Some("Empty or 0: no aim"));
    strip.aim.append(&gtk::Label::new(Some("Aim for about")));
    strip.aim.append(field);
    strip.aim.append(&gtk::Label::new(Some("picks")));
    field.connect_changed(glib::clone!(
        #[strong]
        state,
        move |_| {
            if STRIP.with(|strip| !strip.filling.get()) {
                save_aim(&state);
            }
        }
    ));
}

fn save_aim(state: &App) {
    let Some((library, typed)) =
        STRIP.with(|strip| strip.library.get().map(|library| (library, strip.aim_field.text())))
    else {
        return;
    };
    let target = typed.trim().parse::<u32>().unwrap_or(0);
    if let Err(err) = state.catalog.set_cull_target(library, (target > 0).then_some(target)) {
        state.toast(&format!("Could not save: {err}"));
    }
}

fn default_aim(moments: usize) -> u32 {
    let rough = moments as f64 * 0.03;
    let step = if rough < 100.0 { 5.0 } else { 10.0 };
    ((rough / step).round() * step).max(10.0) as u32
}

fn build_stacks(state: &App, strip: &Strip) {
    let stacks = &strip.stacks;
    stacks.set_focus_on_click(false);
    stacks.set_tooltip_text(Some("A burst as one stack, Numa\u{2019}s pick on top"));
    stacks.set_visible(false);
    stacks.connect_toggled(glib::clone!(
        #[strong]
        state,
        move |stacks| {
            if state.applying.get() || state.libraries.filter.borrow().moments == stacks.is_active() {
                return;
            }
            state.libraries.filter.borrow_mut().moments = stacks.is_active();
            reload_grid(&state);
        }
    ));
}

pub(super) fn stacks() -> gtk::Box {
    let row = chip_row();
    STRIP.with(|strip| row.append(&strip.stacks));
    row
}

pub(super) fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for (label, action) in [
        ("Analyse", "win.analyse"),
        ("Analyse Again", "win.analyse-again"),
        ("Choose Moments", "win.choose-moments"),
        ("Choose Moments Again", "win.choose-moments-again"),
    ] {
        let item = gio::MenuItem::new(Some(label), Some(action));
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        menu.append_item(&item);
    }
    menu
}

fn install(state: &App, window: &adw::ApplicationWindow, strip: &Strip) {
    let mut actions = Vec::new();
    for name in ["analyse", "analyse-again", "choose-moments", "choose-moments-again"] {
        let action = gio::SimpleAction::new(name, None);
        action.set_enabled(false);
        action.connect_activate(glib::clone!(
            #[strong]
            state,
            move |_, _| match name {
                "choose-moments" => choosing::start(&state),
                "choose-moments-again" => choosing::start_over(&state),

                _ => STRIP.with(|strip| {
                    if strip.analyse.is_sensitive() {
                        analyse_library(&state, &strip.analyse);
                    }
                }),
            }
        ));
        window.add_action(&action);
        actions.push(action);
    }
    strip.actions.replace(actions);
}

pub(super) fn show(state: &App, library: Option<&Library>) {
    let photos = library.and_then(|library| {
        let filter = Filter { sort: Sort::Captured, ..Filter::default() };
        state.catalog.photos(library.id, &filter).ok().map(|photos| (library.id, photos))
    });
    STRIP.with(|strip| {
        let Some((library, photos)) = photos else {
            strip.library.set(None);
            strip.wanted.set(false);
            strip.stacks.set_visible(false);
            enable(strip, false, false, 0);
            follow(state);
            return;
        };
        let measured = photos.iter().any(|photo| photo.sharpness.is_some());
        let kept = choosing::kept_ids(state, library, &photos);
        let summary = moments::summary(&photos, &kept);
        let started = state.catalog.setting(&started_key(library)).is_some();
        let step = moments::step(&summary, measured, started);
        let closed = state.catalog.setting(&closed_key(library)).and_then(|count| count.parse::<usize>().ok());
        strip.library.set(Some(library));
        strip.photos.set(summary.photos);
        strip.wanted.set(step != Step::Done && closed.is_none_or(|count| summary.photos > count));
        say(strip, &summary, step);
        strip.filling.set(true);
        let aim = state.catalog.cull_target(library).unwrap_or_else(|| default_aim(summary.moments));
        strip.aim_field.set_text(&aim.to_string());
        strip.filling.set(false);
        let applying = state.applying.replace(true);
        strip.stacks.set_active(state.libraries.filter.borrow().moments);
        state.applying.set(applying);
        strip.stacks.set_visible(measured);
        enable(strip, measured, started, summary.moments);
        whiten(strip);
        follow(state);
    });
}

fn say(strip: &Strip, summary: &moments::Summary, step: Step) {
    let n = |count: usize| places::grouped(count as i64);
    let (words, unusable) = match step {
        Step::Analyse => (
            format!("{} {}, not analysed yet", n(summary.photos), if summary.photos == 1 { "photo" } else { "photos" }),
            None,
        ),
        Step::Choose => {
            let moments = format!("{} {}", n(summary.moments), if summary.moments == 1 { "moment" } else { "moments" });
            match summary.unusable {
                0 => (moments, None),
                count => (format!("{moments} \u{b7} "), Some(format!("{} unusable", n(count)))),
            }
        }
        Step::GoOn => (
            format!(
                "Moment {} of {} \u{b7} {} {}",
                n(summary.first_undecided.unwrap_or(0) + 1),
                n(summary.moments),
                n(summary.picks),
                if summary.picks == 1 { "pick" } else { "picks" }
            ),
            None,
        ),
        Step::Done => (String::new(), None),
    };
    strip.words.set_label(&words);
    strip.unusable.set_visible(unusable.is_some());
    strip.unusable.set_label(&unusable.unwrap_or_default());
    strip.aim.set_visible(step == Step::Choose);

    strip.analyse.set_visible(step == Step::Analyse || !strip.analyse.is_sensitive());
    strip.go.set_visible(matches!(step, Step::Choose | Step::GoOn));
    match step {
        Step::GoOn => {
            strip.go.set_label("Go On");
            strip.go.set_tooltip_text(Some("Go on at the first moment not yet chosen"));
        }
        _ => {
            strip.go.set_label("Choose Moments");
            strip.go.set_tooltip_text(Some("Go through the shoot moment by moment in the loupe"));
        }
    }
}

fn enable(strip: &Strip, measured: bool, started: bool, moments: usize) {
    let library = strip.library.get().is_some();
    let on = [
        library && !measured,
        library && measured,
        library && measured && moments > 0 && !started,
        library && measured && moments > 0 && started,
    ];
    for (action, on) in strip.actions.borrow().iter().zip(on) {
        action.set_enabled(on);
    }
}

fn whiten(strip: &Strip) {
    for button in [&strip.analyse, &strip.go] {
        match strip.chosen.get() {
            true => {
                button.remove_css_class("numa-primary");
                button.remove_css_class("opaque");
            }
            false => kit::primary(button),
        }
    }
}

pub(super) fn follow(state: &App) {
    let shown = STRIP.with(|strip| strip.wanted.get())
        && !state.loupe.reveal.reveals_child()
        && !state.compare.reveal.reveals_child()
        && !live_showing()
        && !state.grid.welcome.is_visible();
    STRIP.with(|strip| strip.bar.set_visible(shown));
}

fn put_away(state: &App) {
    let (library, photos) = STRIP.with(|strip| {
        strip.wanted.set(false);
        strip.bar.set_visible(false);
        (strip.library.get(), strip.photos.get())
    });
    let Some(library) = library else { return };
    if let Err(err) = state.catalog.set_setting(&closed_key(library), &photos.to_string()) {
        log::warn!("could not remember the strip closed: {err}");
    }
}

pub(super) fn started(state: &App, library: i64) {
    if let Err(err) = state.catalog.set_setting(&started_key(library), "1") {
        log::warn!("could not remember the run: {err}");
    }
}
