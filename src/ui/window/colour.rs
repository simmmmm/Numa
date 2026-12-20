use numa::core::panel::{light_source, LightSource, LIGHT_SOURCES};

use super::*;

#[derive(Clone)]
pub(super) struct State {

    pub(super) profile_picker: gtk::DropDown,

    pub(super) tone_camera: gtk::ToggleButton,
    pub(super) tone_agx: gtk::ToggleButton,

    pub(super) picking_band: Rc<Cell<bool>>,
    pub(super) band_pipette: gtk::ToggleButton,

    pub(super) white_pipette: gtk::ToggleButton,
    pub(super) picking_white: Rc<Cell<bool>>,

    pub(super) mixer_swatches: Rc<RefCell<Vec<gtk::ToggleButton>>>,

    pub(super) picking_point: Rc<Cell<bool>>,
    pub(super) point_pipette: gtk::ToggleButton,
    pub(super) point_swatches: gtk::Box,
    pub(super) point_selected: Rc<Cell<usize>>,
    pub(super) point_sliders: Vec<gtk::Scale>,
    pub(super) point_controls: gtk::Box,
    pub(super) point_show: gtk::Switch,

    pub(super) point_none: gtk::Label,

    pub(super) profile_note: gtk::Label,
    pub(super) mixer_sliders: Vec<gtk::Scale>,
    pub(super) mixer_band: Rc<Cell<usize>>,

    pub(super) mixer_header: gtk::Label,

    pub(super) monochrome: gtk::Switch,

    pub(super) mask_temperature: gtk::Scale,
    pub(super) mask_tint: gtk::Scale,

    pub(super) mask_hue: gtk::Scale,
    pub(super) mask_colour_strength: gtk::Scale,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            profile_picker: gtk::DropDown::from_strings(&[]),
            tone_camera: gtk::ToggleButton::with_label("Camera"),
            tone_agx: gtk::ToggleButton::with_label("AgX"),
            picking_band: Rc::new(Cell::new(false)),
            band_pipette: gtk::ToggleButton::new(),
            white_pipette: gtk::ToggleButton::new(),
            picking_white: Rc::new(Cell::new(false)),
            mixer_swatches: Rc::new(RefCell::new(Vec::new())),
            picking_point: Rc::new(Cell::new(false)),
            point_pipette: gtk::ToggleButton::new(),
            point_swatches: gtk::Box::new(gtk::Orientation::Horizontal, 6),
            point_selected: Rc::new(Cell::new(0)),
            point_sliders: [(-100.0, 100.0), (-100.0, 100.0), (-100.0, 100.0), (0.0, 100.0)]
                .into_iter()
                .map(|(low, high)| gtk::Scale::with_range(gtk::Orientation::Horizontal, low, high, 1.0))
                .collect(),
            point_controls: gtk::Box::new(gtk::Orientation::Vertical, 0),
            point_show: gtk::Switch::new(),
            point_none: gtk::Label::new(None),
            profile_note: gtk::Label::new(None),
            mixer_sliders: (0..3)
                .map(|_| gtk::Scale::with_range(gtk::Orientation::Horizontal, -100.0, 100.0, 1.0))
                .collect(),
            mixer_band: Rc::new(Cell::new(0)),
            mixer_header: section_header("Mixer"),
            monochrome: gtk::Switch::new(),

            mask_temperature: gtk::Scale::with_range(gtk::Orientation::Horizontal, -2000.0, 2000.0, 10.0),
            mask_hue: gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 360.0, 1.0),
            mask_colour_strength: gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0),
            mask_tint: gtk::Scale::with_range(
                gtk::Orientation::Horizontal,
                -color::MAX_TINT as f64,
                color::MAX_TINT as f64,
                1.0,
            ),
        }
    }
}

pub(super) fn build_mixer(state: &App) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);

    let colours = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    colours.add_css_class("mixer-bands");
    colours.set_homogeneous(true);
    colours.set_hexpand(true);
    colours.set_margin_top(10);
    colours.set_margin_bottom(10);
    let mut first: Option<gtk::ToggleButton> = None;
    for (band, (name, _)) in BANDS.iter().enumerate() {
        let swatch = gtk::ToggleButton::new();

        swatch.set_halign(gtk::Align::Center);
        swatch.set_valign(gtk::Align::Center);
        swatch.set_tooltip_text(Some(name));
        swatch.add_css_class(&format!("band-{band}"));
        match &first {
            None => {
                swatch.set_active(true);
                first = Some(swatch.clone());
            }
            Some(first) => swatch.set_group(Some(first)),
        }
        swatch.connect_toggled(glib::clone!(
            #[strong]
            state,
            move |swatch| {
                if !swatch.is_active() || state.applying.get() {
                    return;
                }
                state.colour.mixer_band.set(band);

                tint_mixer(&state);
                write_mixer(&state);
            }
        ));
        state.colour.mixer_swatches.borrow_mut().push(swatch.clone());
        colours.append(&swatch);
    }

    colours.set_valign(gtk::Align::Center);
    column.append(&colours);

    for (channel, name) in ["Hue", "Saturation", "Luminance"].into_iter().enumerate() {
        let scale = &state.colour.mixer_sliders[channel];
        scale.add_css_class("mixer-track");
        scale.add_css_class(match channel {
            0 => "track-hue",
            1 => "track-saturation",
            _ => "track-luminance",
        });
        scale.connect_value_changed(glib::clone!(
            #[strong]
            state,
            move |_| {
                if !state.applying.get() {
                    read_mixer(&state);
                }
            }
        ));
        column.append(&slider_row(state, name, scale, Readout::Signed(0)));
    }

    tint_mixer(state);
    column
}

fn build_monochrome(state: &App) -> gtk::Box {
    let switch = state.colour.monochrome.clone();
    let row = named_row("Black & white", &switch);
    switch.update_property(&[gtk::accessible::Property::Label("Black & white")]);
    row.set_tooltip_text(Some("The mixer sets how light each colour's grey is"));
    switch.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |switch| {
            if state.applying.get() {
                return;
            }
            {
                let mut open = state.open.borrow_mut();
                let Some(photo) = open.as_mut() else { return };
                let mixer = Mixer { monochrome: switch.is_active(), ..mixer_in(&state, &photo.document) };
                set_mixer_in(&state, &mut photo.document, mixer);
                photo.view = None;
            }
            write_mixer(&state);
            request_render(&state);
            schedule_history_push(&state);
        }
    ));
    row
}

pub(super) fn build_point_colours(state: &App) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);

    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&section_header("Point colour"));
    let pipette = state.colour.point_pipette.clone();
    pipette.set_icon_name("color-select-symbolic");
    pipette.set_tooltip_text(Some("Pick a Colour from the Photograph"));
    pipette.update_property(&[gtk::accessible::Property::Label("Pick a Colour from the Photograph")]);
    pipette.add_css_class("flat");
    pipette.add_css_class("label-action");
    pipette.set_valign(gtk::Align::Center);
    line.append(&pipette);
    column.append(&line);
    let none = state.colour.point_none.clone();
    none.set_label("Pick a colour to change only that colour.");
    none.set_xalign(0.0);
    none.set_wrap(true);
    none.add_css_class("body");
    none.add_css_class("note");
    column.append(&none);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    pipette.connect_toggled(glib::clone!(
        #[strong]
        state,
        move |button| {
            if state.applying.get() {
                return;
            }
            state.colour.picking_point.set(button.is_active());
            if button.is_active() {
                disarm_pipettes(&state, "point");
                state.toast("Click the photograph to pick a colour");
            }
            arm_band_pipette(&state);
        }
    ));
    state.colour.point_swatches.set_valign(gtk::Align::Center);
    state.colour.point_swatches.set_hexpand(true);
    row.append(&state.colour.point_swatches);

    let controls = state.colour.point_controls.clone();
    controls.add_css_class("point-section");
    let names = [
        ("Hue", Readout::Signed(0)),
        ("Saturation", Readout::Signed(0)),
        ("Luminance", Readout::Signed(0)),
        ("Range", Readout::Middle),
    ];
    for (index, (name, readout)) in names.into_iter().enumerate() {
        let scale = &state.colour.point_sliders[index];

        if index == 0 {
            scale.add_css_class("mixer-track");
            scale.add_css_class("point-hue");
        }
        scale.connect_value_changed(glib::clone!(
            #[strong]
            state,
            move |_| {
                if !state.applying.get() {
                    read_point_colours(&state);
                }
            }
        ));
        controls.append(&slider_row(state, name, scale, readout));
    }

    let show = state.colour.point_show.clone();
    show.update_property(&[gtk::accessible::Property::Label("Show Affected Area")]);
    show.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |_| request_render(&state)
    ));
    let shown = named_row("Show Affected Area", &show);
    shown.set_tooltip_text(Some("Grey out everything this colour does not reach"));

    let remove = gtk::Button::from_icon_name("user-trash-symbolic");
    remove.add_css_class("flat");
    remove.add_css_class("panel-accessory");
    remove.set_valign(gtk::Align::Center);
    remove.set_tooltip_text(Some("Delete This Colour"));
    remove.update_property(&[gtk::accessible::Property::Label("Delete This Colour")]);
    remove.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            {
                let mut open = state.open.borrow_mut();
                let Some(photo) = open.as_mut() else { return };
                let mut points = points_in(&state, &photo.document);
                let selected = state.colour.point_selected.get();
                if selected < points.points.len() {
                    points.points.remove(selected);
                }
                state.colour.point_selected.set(selected.saturating_sub(1));
                set_points_in(&state, &mut photo.document, points);
            }
            write_point_colours(&state);
            request_render(&state);
            schedule_history_push(&state);
        }
    ));
    row.append(&remove);
    controls.prepend(&row);
    controls.append(&shown);
    column.append(&controls);

    write_point_colours(state);
    column
}

pub(super) fn build_colour(
    state: &App,
    all: &[(&'static str, &gtk::Scale, Readout); SLIDER_COUNT],
    global_only: &dyn Fn(&gtk::Widget),
    mask_only: &dyn Fn(&gtk::Widget),
) -> gtk::Box {
    let colour = page_column();

    let balance_header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    balance_header.append(&section_header("White balance"));
    balance_header.append(&balance_source(state, all[0].1, all[1].1));
    let room = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    room.set_hexpand(true);
    balance_header.append(&room);
    let white = white_pipette(state);
    white.set_valign(gtk::Align::Center);
    balance_header.append(&white);
    global_only(balance_header.as_ref());
    colour.append(&balance_header);
    for (name, scale, readout) in &all[..2] {

        let row = slider_row(state, name, scale, *readout);
        global_only(row.as_ref());
        colour.append(&row);
    }

    let mask_header = section_header("White balance");
    mask_only(mask_header.as_ref());
    colour.append(&mask_header);
    for (name, scale, readout, tooltip) in [
        (
            "Temperature",
            &state.colour.mask_temperature,
            Readout::OffsetKelvin,
            "Warmer or cooler than the rest of the photograph",
        ),
        (
            "Tint",
            &state.colour.mask_tint,
            Readout::Signed(0),
            "Greener or more magenta than the rest of the photograph",
        ),
    ] {
        let row = slider_row(state, name, scale, readout);
        row.set_tooltip_text(Some(tooltip));

        set_neutral(scale, 0.0);
        mask_only(row.as_ref());
        colour.append(&row);
    }

    colour.append(&section_header("Colour"));
    state.colour.mask_hue.add_css_class("hue-slider");
    for (name, scale, readout) in [
        ("Hue", &state.colour.mask_hue, Readout::Degrees),
        ("Strength", &state.colour.mask_colour_strength, Readout::Positive(0)),
    ] {
        let row = slider_row(state, name, scale, readout);
        set_neutral(scale, 0.0);
        mask_only(row.as_ref());
        colour.append(&row);
    }

    let monochrome = build_monochrome(state);
    colour.append(&monochrome);
    for (name, scale, readout) in &all[9..11] {
        colour.append(&slider_row(state, name, scale, *readout));
    }

    let mixer_header = state.colour.mixer_header.clone();
    let mixer = build_mixer(state);
    let point = build_point_colours(state);
    colour.append(&mixer_header);
    colour.append(&mixer);
    colour.append(&point);

    let camera = gtk::Box::new(gtk::Orientation::Vertical, 0);
    camera.append(&section_header("Camera"));
    camera.append(&build_profile_picker(state));
    camera.append(&build_tone_mapping(state));
    camera.append(&super::camera_look::build(state));
    global_only(camera.as_ref());
    colour.append(&camera);
    colour
}

thread_local! {

    static SOURCE: RefCell<Option<(gtk::MenuButton, gio::SimpleAction)>> = const { RefCell::new(None) };
}

fn balance_source(state: &App, temperature: &gtk::Scale, tint: &gtk::Scale) -> gtk::MenuButton {
    let action = gio::SimpleAction::new_stateful("source", Some(glib::VariantTy::STRING), &"custom".to_variant());
    action.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        temperature,
        #[weak]
        tint,
        move |_, chosen| {
            let Some(chosen) = chosen.and_then(|chosen| chosen.str()) else { return };
            let to = match chosen {
                "as-shot" => state
                    .open
                    .borrow()
                    .as_ref()
                    .map(|photo| (photo.as_shot.temperature as f64, -photo.as_shot.tint as f64)),
                name => LIGHT_SOURCES
                    .iter()
                    .find(|(preset, _, _)| *preset == name)
                    .map(|(_, kelvin, shift)| (*kelvin as f64, *shift as f64)),
            };
            if let Some((kelvin, shift)) = to {
                temperature.set_value(kelvin);
                tint.set_value(shift);
            }
        }
    ));
    let group = gio::SimpleActionGroup::new();
    group.add_action(&action);
    let menu = gtk::MenuButton::new();
    menu.insert_action_group("wb", Some(&group));
    menu.set_label("As Shot");
    menu.set_always_show_arrow(true);
    menu.add_css_class("flat");
    menu.add_css_class("label-action");
    menu.add_css_class("balance-source");
    menu.set_valign(gtk::Align::Center);
    menu.set_tooltip_text(Some("Light source"));
    for scale in [&temperature, &tint] {
        scale.connect_value_changed(glib::clone!(
            #[strong]
            state,
            move |_| refresh_balance(&state)
        ));
    }
    SOURCE.with(|source| *source.borrow_mut() = Some((menu.clone(), action)));
    menu
}

pub(super) fn refresh_balance(state: &App) {
    let open = state.open.borrow();
    let raw = open.as_ref().is_some_and(|photo| photo.proxy.profile.is_some());

    let shot = open.as_ref().map(|photo| (photo.as_shot.temperature, -photo.as_shot.tint));
    drop(open);
    state.colour.white_pipette.set_visible(raw);
    let (kelvin, shift) = (state.sliders.balance.temperature.value(), state.sliders.balance.tint.value());
    let (state_name, label) = match light_source(kelvin as f32, shift as f32, shot, raw) {
        LightSource::AsShot => ("as-shot", "As Shot"),
        LightSource::Preset(name) => (name, name),
        LightSource::Custom => ("custom", "Custom"),
    };
    SOURCE.with(|source| {
        let Some((menu, action)) = source.borrow().clone() else { return };
        let model = gio::Menu::new();
        let first = gio::Menu::new();
        first.append(Some("As Shot"), Some("wb.source::as-shot"));
        model.append_section(None, &first);
        if raw {
            let six = gio::Menu::new();
            for (name, _, _) in LIGHT_SOURCES {
                six.append(Some(name), Some(&format!("wb.source::{name}")));
            }
            model.append_section(None, &six);
        }
        menu.set_menu_model(Some(&model));
        action.set_state(&state_name.to_variant());
        menu.set_label(label);
        menu.update_property(&[gtk::accessible::Property::Label(&format!("Light Source, {label}"))]);
    });
}

fn white_pipette(state: &App) -> gtk::ToggleButton {
    let white = state.colour.white_pipette.clone();
    white.set_icon_name("color-select-symbolic");
    white.add_css_class("flat");
    white.add_css_class("band-pipette");
    white.set_tooltip_text(Some("Pick a neutral: click something in the photograph that should be grey or white"));
    white.connect_toggled(glib::clone!(
        #[strong]
        state,
        move |button| {
            if state.applying.get() {
                return;
            }
            state.colour.picking_white.set(button.is_active());
            if button.is_active() {
                disarm_pipettes(&state, "white");
            }
            arm_band_pipette(&state);
        }
    ));
    white
}

pub(super) fn build_profile_picker(state: &App) -> gtk::Box {
    state.colour.profile_picker.set_hexpand(true);
    narrow_dropdown(&state.colour.profile_picker);
    state.colour.profile_picker.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        move |picker| {
            if state.applying.get() {
                return;
            }
            let Some(chosen) = profile_choices(&state).get(picker.selected() as usize).cloned() else {
                return;
            };

            let automatic = {
                let mut open = state.open.borrow_mut();
                let Some(photo) = open.as_mut() else { return };
                if photo.document.colour_profile == chosen {
                    return;
                }
                photo.document.colour_profile = chosen.clone();

                photo.inputs = render_inputs(&photo.document);
                photo.working = Arc::new(render::to_working_space(&photo.document, &*photo.proxy, &photo.inputs));
                photo.full_working = None;
                photo.full_working_key = None;

                photo.draft = None;
                photo.view = None;
                photo.proxy.rendering.as_ref().map(|profile| profile.name.clone())
            };

            write_profile_note(&state, chosen, automatic, true);
            request_render(&state);
            schedule_history_push(&state);
        }
    ));

    let profile = gtk::Box::new(gtk::Orientation::Vertical, 0);
    profile.append(&named_row("Profile", &state.colour.profile_picker));
    let note = state.colour.profile_note.clone();
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("body");
    note.add_css_class("note");
    profile.append(&note);
    profile
}

pub(super) fn build_tone_mapping(state: &App) -> gtk::Box {
    let chips = chip_row();
    let (camera, agx) = (&state.colour.tone_camera, &state.colour.tone_agx);
    camera.set_tooltip_text(Some("The curve the cameras themselves draw, read off their own JPEGs"));
    agx.set_tooltip_text(Some(
        "AgX: bright colours roll off to white as on film, so lamps, neon and sunsets keep their hue",
    ));
    agx.set_group(Some(camera));
    camera.set_active(true);

    agx.connect_toggled(glib::clone!(
        #[strong]
        state,
        move |agx| {
            if state.applying.get() {
                return;
            }
            let mapping = match agx.is_active() {
                true => numa::core::tone::ToneMapping::Agx,
                false => numa::core::tone::ToneMapping::Camera,
            };
            {
                let mut open = state.open.borrow_mut();
                let Some(photo) = open.as_mut().filter(|photo| photo.document.tone_mapping != mapping) else { return };
                photo.document.tone_mapping = mapping;
            }
            request_render(&state);
            schedule_history_push(&state);
        }
    ));
    chips.append(camera);
    chips.append(agx);
    named_row("Tone mapping", &chips)
}

fn profile_choices(state: &App) -> Vec<Option<String>> {
    let mut choices = vec![None, Some(render::NO_COLOUR_PROFILE.to_string())];
    choices.extend(camera_profiles(state).into_iter().map(|(name, _)| Some(name)));
    choices
}

fn source_label(source: dcp::Source) -> &'static str {
    match source {
        dcp::Source::Numa => "Numa",
        dcp::Source::RawTherapee => "RawTherapee",
        dcp::Source::Yours => "yours",
    }
}

fn camera_profiles(state: &App) -> Vec<(String, dcp::Source)> {
    let open = state.open.borrow();
    let Some(summary) = open.as_ref().and_then(|photo| photo.summary.as_ref()) else {
        return Vec::new();
    };
    dcp::names_for_camera(&summary.make, &summary.model)
}

pub(super) fn refresh_profile_picker(state: &App) {

    refresh_balance(state);
    let (chosen, automatic, mapping, finished) = {
        let open = state.open.borrow();
        let Some(photo) = open.as_ref() else { return };
        (
            photo.document.colour_profile.clone(),
            photo.proxy.rendering.as_ref().map(|profile| profile.name.clone()),
            photo.document.tone_mapping,
            photo.proxy.display_referred,
        )
    };

    let profiles = camera_profiles(state);
    let mut labels = vec![
        match &automatic {

            Some(name) => format!("Automatic · {name}"),
            None => "Automatic · Camera matrix".to_string(),
        },
        "Camera matrix only".to_string(),
    ];
    labels.extend(profiles.iter().map(|(name, source)| format!("{name} · {}", source_label(*source))));
    let model = gtk::StringList::new(&labels.iter().map(String::as_str).collect::<Vec<_>>());

    state.applying.set(true);
    state.colour.profile_picker.set_model(Some(&model));
    let index = profile_choices(state).iter().position(|choice| *choice == chosen);
    state.colour.profile_picker.set_selected(index.unwrap_or(0) as u32);
    match mapping {
        numa::core::tone::ToneMapping::Agx => state.colour.tone_agx.set_active(true),
        numa::core::tone::ToneMapping::Camera => state.colour.tone_camera.set_active(true),
    }
    state.applying.set(false);

    if let Some(row) = state.colour.tone_agx.parent() {
        row.set_sensitive(!finished);
        row.set_tooltip_text(finished.then_some("A finished picture keeps its own tone curve"));
    }

    write_profile_note(state, chosen, automatic, index.is_some());
}

fn write_profile_note(state: &App, chosen: Option<String>, automatic: Option<String>, listed: bool) {
    let profiles = camera_profiles(state);
    let source_of = |name: &str| profiles.iter().find(|(n, _)| n == name).map(|(_, source)| *source);
    let showing = chosen.filter(|_| listed).or(automatic);
    let from = match showing.as_deref() {
        None => "From the colour matrix in the raw file.".to_string(),
        Some(name) if name == render::NO_COLOUR_PROFILE => "From the colour matrix in the raw file.".to_string(),
        Some(name) => match source_of(name) {
            Some(dcp::Source::Numa) => "Numa's own profile, fitted from public-domain raws.".to_string(),
            Some(dcp::Source::RawTherapee) => "A RawTherapee profile (GPL-3.0).".to_string(),
            Some(dcp::Source::Yours) | None => "One of your own profiles.".to_string(),
        },
    };

    let more = dcp::profiles_dir().map(|dir| format!("\nMore: .dcp files in {}", dir.display())).unwrap_or_default();
    state.colour.profile_picker.set_tooltip_text(Some(&format!("{from}{more}")));
    let short =
        from.replace("Numa's own profile, fitted from public-domain raws.", "Numa's profile, from public-domain raws.");
    state.colour.profile_note.set_label(&short);
}
