use super::*;

pub(super) fn build_histogram_hud(state: &App) -> gtk::Box {

    let hud = gtk::Box::new(gtk::Orientation::Vertical, 0);
    hud.set_halign(gtk::Align::End);
    hud.set_valign(gtk::Align::Start);
    hud.set_margin_top(14);
    hud.set_margin_end(14);
    let graph = build_histogram(state);

    graph.add_css_class("photo-card");
    hud.append(&graph);
    state.editor_page.actions.add_action(&gio::PropertyAction::new("histogram", &graph, "visible"));
    let follow = glib::clone!(
        #[weak]
        hud,
        move |stack: &gtk::Stack| hud
            .set_visible(matches!(stack.visible_child_name().as_deref(), Some("light" | "colour")))
    );
    follow(&state.panel.stack);
    state.panel.stack.connect_visible_child_name_notify(follow);
    hud
}

pub(super) fn build_histogram(state: &App) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);

    let area = state.info.histogram_area.clone();
    area.add_css_class("histogram");

    let histogram = state.info.histogram.clone();
    let (scope, kind) = (state.info.scope.clone(), state.info.scope_kind.clone());
    area.set_draw_func(move |area, context, width, height| match (kind.get(), scope.borrow().as_ref()) {
        (render::scope::Kind::Histogram, _) | (_, None) => {
            draw_histogram(context, width as f64, height as f64, histogram.borrow().as_ref())
        }
        (_, Some(scope)) => draw_scope(area, context, width as f64, height as f64, scope),
    });

    let stacked = gtk::Overlay::new();
    stacked.set_child(Some(&area));
    for (button, tooltip, class, side) in [
        (&state.info.shadow_clip, "Show clipped shadows", "clip-shadow", gtk::Align::Start),
        (&state.info.highlight_clip, "Show clipped highlights", "clip-highlight", gtk::Align::End),
    ] {
        button.set_tooltip_text(Some(tooltip));
        button.add_css_class("clip-light");
        button.add_css_class(class);
        button.set_has_frame(false);
        button.set_halign(side);
        button.set_valign(gtk::Align::Start);
        button.set_margin_start(4);
        button.set_margin_end(4);
        button.set_margin_top(4);
        button.connect_toggled(glib::clone!(
            #[strong]
            state,
            move |_| request_render(&state)
        ));
        stacked.add_overlay(button);
    }

    install_scope_menu(state, &area, &stacked);
    column.append(&stacked);
    column
}

const SCOPE_SETTING: &str = "scope";

fn install_scope_menu(state: &App, area: &gtk::DrawingArea, stacked: &gtk::Overlay) {
    let saved =
        state.catalog.setting(SCOPE_SETTING).map(|name| render::scope::Kind::from_name(&name)).unwrap_or_default();
    state.info.scope_kind.set(saved);
    size_for(area, saved);

    let action = gio::SimpleAction::new_stateful("kind", Some(glib::VariantTy::STRING), &saved.name().to_variant());
    action.connect_activate(glib::clone!(
        #[strong]
        state,
        move |action, name| {
            let Some(name) = name.and_then(|name| name.str()) else { return };
            let kind = render::scope::Kind::from_name(name);
            action.set_state(&kind.name().to_variant());
            state.info.scope_kind.set(kind);
            size_for(&state.info.histogram_area, kind);
            let _ = state.catalog.set_setting(SCOPE_SETTING, kind.name());
            state.info.histogram_area.queue_draw();
            request_render(&state);
        }
    ));
    let group = gio::SimpleActionGroup::new();
    group.add_action(&action);

    stacked.insert_action_group("scope", Some(&group));

    let menu = gio::Menu::new();
    for kind in render::scope::Kind::ALL {
        menu.append(Some(kind.name()), Some(&format!("scope.kind::{}", kind.name())));
    }
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_parent(area);
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    click.connect_pressed(glib::clone!(
        #[weak]
        popover,
        move |_, _, x, y| {
            popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
        }
    ));
    area.add_controller(click);

    let chevron = gtk::MenuButton::new();
    chevron.set_icon_name("pan-down-symbolic");
    chevron.set_menu_model(Some(&menu));
    chevron.set_tooltip_text(Some("Histogram, Waveform or Parade"));
    chevron.add_css_class("flat");
    chevron.add_css_class("circular");
    chevron.add_css_class("scope-chevron");

    chevron.set_halign(gtk::Align::End);
    chevron.set_valign(gtk::Align::Start);
    chevron.set_margin_top(1);
    chevron.set_margin_end(22);
    chevron.set_opacity(0.0);
    stacked.add_overlay(&chevron);
    let hover = gtk::EventControllerMotion::new();
    hover.connect_enter(glib::clone!(
        #[weak]
        chevron,
        move |_, _, _| chevron.set_opacity(1.0)
    ));
    hover.connect_leave(glib::clone!(
        #[weak]
        chevron,
        move |_| {
            if !chevron.is_active() {
                chevron.set_opacity(0.0);
            }
        }
    ));
    stacked.add_controller(hover);
}

fn size_for(area: &gtk::DrawingArea, kind: render::scope::Kind) {
    let (width, height) = match kind {
        render::scope::Kind::Histogram => (192, 60),
        _ => (260, 93),
    };
    area.set_content_width(width);
    area.set_content_height(height);
}

fn draw_scope(
    area: &gtk::DrawingArea,
    context: &gtk::cairo::Context,
    width: f64,
    height: f64,
    scope: &render::scope::Scope,
) {

    let stride = scope.width as i32 * 4;
    let mut data = Vec::with_capacity(scope.rgba.len());
    for pixel in scope.rgba.chunks_exact(4) {
        data.extend_from_slice(&u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]).to_ne_bytes());
    }
    let Ok(surface) = gtk::cairo::ImageSurface::create_for_data(
        data,
        gtk::cairo::Format::Rgb24,
        scope.width as i32,
        scope.height as i32,
        stride,
    ) else {
        return;
    };
    let _ = context.save();
    context.scale(width / scope.width as f64, height / scope.height as f64);
    let _ = context.set_source_surface(&surface, 0.0, 0.0);
    context.source().set_filter(gtk::cairo::Filter::Good);
    let _ = context.paint();
    let _ = context.restore();

    context.set_source_color(&area.color().with_alpha(0.55));
    context.set_font_size(9.0);
    for (label, y) in [("100", 9.0), ("50", height / 2.0 + 3.0), ("0", height - 2.0)] {
        context.move_to(3.0, y);
        let _ = context.show_text(label);
    }
}

pub(super) fn draw_histogram(
    context: &gtk::cairo::Context,
    width: f64,
    height: f64,
    histogram: Option<&render::histogram::Histogram>,
) {
    let Some(histogram) = histogram else { return };

    let scale = histogram.scale() as f64;
    let step = width / (render::histogram::BINS - 1) as f64;

    let at = |count: f64| height - (count / scale).min(1.0) * (height - 1.0);
    let channel = |index: usize, bin: usize| histogram.channels[index][bin] as f64;

    let light: Vec<f64> = (0..render::histogram::BINS)
        .map(|bin| 0.2126 * channel(0, bin) + 0.7152 * channel(1, bin) + 0.0722 * channel(2, bin))
        .collect();

    context.move_to(0.0, height);
    for (bin, count) in light.iter().enumerate() {
        context.line_to(bin as f64 * step, at(*count));
    }
    context.line_to(width, height);
    context.close_path();
    context.set_source_rgba(1.0, 1.0, 1.0, 0.14);
    let _ = context.fill();

    let apart = height / 20.0;
    context.set_line_width(1.0);
    for (index, colour) in [(0, (0.92, 0.36, 0.32)), (1, (0.36, 0.82, 0.45)), (2, (0.38, 0.56, 0.96))] {
        context.set_source_rgba(colour.0, colour.1, colour.2, 0.85);
        for bin in 1..render::histogram::BINS {
            let (from, to) = (at(channel(index, bin - 1)), at(channel(index, bin)));
            if (to - at(light[bin])).abs() > apart || (from - at(light[bin - 1])).abs() > apart {
                context.move_to((bin - 1) as f64 * step, from);
                context.line_to(bin as f64 * step, to);
            }
        }
        let _ = context.stroke();
    }

    context.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    context.set_line_width(1.5);
    for (bin, count) in light.iter().enumerate() {
        context.line_to(bin as f64 * step, at(*count));
    }
    let _ = context.stroke();
}

pub(super) fn build_info(state: &App) -> gtk::Box {
    let column = state.info.page.clone();
    column.set_orientation(gtk::Orientation::Vertical);
    column.set_spacing(16);
    column.set_margin_top(8);

    let label = &state.info.render_info;
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.add_css_class("body");
    label.set_selectable(true);
    label.add_css_class("profile-note");

    fold_title(&state.info.rendering, "Rendering");
    state.info.rendering.set_child(Some(label));

    let everything = &state.info.everything;
    fold_title(everything, "All EXIF");
    let rows = &state.info.everything_rows;
    rows.add_css_class("boxed-list");
    rows.set_selection_mode(gtk::SelectionMode::None);
    rows.set_margin_top(8);
    let none = gtk::Label::new(Some("No More EXIF"));
    empty_line(&none);
    none.set_margin_top(12);
    none.set_margin_bottom(12);
    none.set_margin_start(12);
    rows.set_placeholder(Some(&none));
    everything.set_child(Some(rows));
    everything.set_expanded(state.catalog.setting(EVERYTHING_SETTING).as_deref() == Some("open"));
    everything.connect_expanded_notify(glib::clone!(
        #[strong]
        state,
        move |everything| {
            let _ =
                state.catalog.set_setting(EVERYTHING_SETTING, if everything.is_expanded() { "open" } else { "shut" });
            fill_everything(&state);
        }
    ));
    column
}

fn fold_title(fold: &gtk::Expander, title: &str) {
    let label = section_header(title);
    fold.set_margin_top(label.margin_top());
    label.set_margin_top(0);
    label.set_margin_bottom(0);
    label.set_margin_start(4);
    fold.set_label_widget(Some(&label));
}

const EVERYTHING_SETTING: &str = "info-all-exif";

fn fill_everything(state: &App) {
    let rows = &state.info.everything_rows;
    rows.remove_all();
    if !state.info.everything.is_expanded() {
        return;
    }
    let open = state.open.borrow();
    let Some(Source::Photo { path, .. }) = open.as_ref().map(|photo| &photo.source) else { return };
    for (name, value) in numa::io::exif::all(path) {
        rows.append(&fact_row(&name, &value));
    }
}

pub(super) fn label_group(group: &adw::PreferencesGroup, title: &str) {
    group.set_title(&title.to_uppercase());
}

pub(super) fn fact_row(title: &str, value: &str) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    row.set_title(title);
    row.set_title_lines(1);

    let answer = gtk::Label::new(Some(value));
    answer.set_xalign(1.0);
    answer.add_css_class("dim-label");
    answer.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    answer.set_max_width_chars(22);
    answer.set_tooltip_text(Some(value));
    row.add_suffix(&answer);
    row
}

pub(super) fn people_group(state: &App, photo: &OpenPhoto) -> Option<adw::PreferencesGroup> {
    let Source::Photo { id, .. } = photo.source else { return None };
    if photo.people.is_empty() {
        return None;
    }
    let named = state.catalog.named_faces().unwrap_or_else(|err| {
        log::warn!("could not read the named faces: {err}");
        Vec::new()
    });
    let elsewhere: Vec<(String, [f32; cull::people::LENGTH])> =
        named.iter().map(|(_, name, embedding)| (name.clone(), *embedding)).collect();

    let group = adw::PreferencesGroup::new();
    label_group(&group, "People");
    for seen in &photo.people {

        let here = named
            .iter()
            .filter(|(photo_id, _, _)| *photo_id == id)
            .map(|(_, name, embedding)| (name, cull::people::likeness(embedding, &seen.embedding)))
            .filter(|(_, alike)| *alike >= 0.8)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(name, _)| name.clone());
        let guess = cull::people::recognise(&seen.embedding, &elsewhere);

        let row = adw::EntryRow::new();
        match (&here, guess) {
            (Some(name), _) => {
                row.set_title("Named");
                row.set_text(name);
            }
            (None, Some((name, _))) => {
                row.set_title("Looks like — Enter to confirm");
                row.set_text(name);
            }
            (None, None) => row.set_title("Who is this?"),
        }
        row.set_show_apply_button(true);

        let picture = gtk::Image::from_paintable(Some(&texture_from(&seen.portrait)));
        picture.set_pixel_size(40);
        picture.set_valign(gtk::Align::Center);
        picture.add_css_class("face-portrait");
        row.add_prefix(&picture);

        let embedding = seen.embedding;
        let name = move |state: &App, row: &adw::EntryRow| {
            let text = row.text().to_string();
            if let Err(err) = state.catalog.name_face(id, &embedding, &text) {
                log::warn!("could not name a face: {err}");
                state.toast("The name could not be saved");
                return;
            }

            let state = state.clone();
            glib::idle_add_local_once(move || {
                refresh_info(&state);
                refresh_face_names(&state);
            });
        };
        row.connect_apply(glib::clone!(
            #[strong]
            state,
            move |row| name(&state, row)
        ));

        row.connect_entry_activated(glib::clone!(
            #[strong]
            state,
            move |row| name(&state, row)
        ));
        group.add(&row);
    }

    let on_canvas = adw::SwitchRow::new();
    on_canvas.set_title("Show the names on the photograph");
    on_canvas.set_active(state.overlays.show_face_names.get());
    on_canvas.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |row| show_face_names(&state, row.is_active())
    ));
    group.add(&on_canvas);

    Some(group)
}

pub(super) fn refresh_info(state: &App) {
    while let Some(child) = state.info.page.first_child() {
        state.info.page.remove(&child);
    }

    {
        let open = state.open.borrow();
        let Some(photo) = open.as_ref() else { return };
        append_photo_groups(state, photo);
    }
    state.info.page.append(&state.info.everything);
    fill_everything(state);
    state.info.page.append(&state.info.rendering);
    refresh_render_info(state);
}

fn append_photo_groups(state: &App, photo: &OpenPhoto) {

    if let Source::Photo { id, .. } = &photo.source {
        state.info.page.append(&caption_group(state, *id));

        state.info.page.append(&info_fields::info_group(state, *id));
    }

    if let Some(people) = people_group(state, photo) {
        state.info.page.append(&people);
    }

    let mut body: Vec<(&str, String)> = Vec::new();
    let mut shot: Vec<(&str, String)> = Vec::new();

    let clock = match &photo.source {
        Source::Photo { id, .. } => state.catalog.clock_of(*id),
        Source::Bracket { .. } => None,
    };
    if let Some(summary) = &photo.summary {
        if let Some(camera) = &summary.camera {
            body.push(("Body", camera.clone()));
        }
        if let Some(lens) = &summary.lens {
            body.push(("Lens", lens.clone()));
        }
        if let Some(mode) = &summary.film_mode {

            body.push(("Film mode", mode.clone()));
        }

        if let Some(focal) = summary.focal_length {
            shot.push(("Focal length", format!("{focal:.0} mm")));
        }
        if let Some(aperture) = summary.aperture {
            shot.push(("Aperture", format!("f/{aperture:.1}")));
        }
        if let Some(shutter) = summary.shutter_text() {
            shot.push(("Shutter", shutter));
        }
        if let Some(iso) = summary.iso {
            shot.push(("ISO", iso.to_string()));
        }
        match summary.exposure_bias {
            Some(bias) if bias != 0.0 => shot.push(("Compensation", format!("{bias:+.1} EV"))),
            _ => {}
        }
        match clock.as_ref().and_then(|clock| Some((clock.taken?, clock.own, clock))) {

            Some((taken, own, clock)) if clock.adjusted => {
                let zone = clock.zone.as_deref().map(|zone| format!(" UTC{zone}")).unwrap_or_default();
                shot.push(("Taken", format!("{}{zone}", numa::io::clocks::when(taken))));
                match (own, &summary.taken) {
                    (Some(own), _) if own != taken => shot.push(("File's time", numa::io::clocks::when(own))),
                    (None, Some(file)) => shot.push(("File's time", file.clone())),
                    _ => {}
                }
            }
            Some((taken, Some(own), _)) => {
                shot.push(("Taken", numa::io::clocks::when(taken)));
                if taken != own {
                    shot.push(("Camera's clock", numa::io::clocks::when(own)));
                }
            }
            _ => {
                if let Some(taken) = &summary.taken {
                    shot.push(("Taken", taken.clone()));
                }
            }
        }
    }

    if body.is_empty() && shot.is_empty() {
        let empty = super::kit::empty_page(numa::io::pages::Page::NoCameraData, |_| {});
        empty.set_vexpand(false);
        empty.add_css_class("compact");
        state.info.page.append(&empty);
    }
    for (title, facts) in [("Camera", body), ("Exposure", shot)] {
        if facts.is_empty() {
            continue;
        }
        let group = adw::PreferencesGroup::new();
        label_group(&group, title);
        for (name, value) in facts {
            group.add(&fact_row(name, &value));
        }
        state.info.page.append(&group);
    }

    if clock.is_some_and(|clock| clock.slate.is_some()) {
        let slate = adw::PreferencesGroup::new();
        label_group(&slate, "Clock Photo");
        slate.set_description(Some(
            "A photo of Numa's clock: it says how far this camera's clock was off. It is left out of bursts, best of burst and suggested stars.",
        ));
        state.info.page.append(&slate);
    }

    if let Some(summary) = &photo.summary {
        let frame = adw::PreferencesGroup::new();
        label_group(&frame, "Frame");
        frame.add(&fact_row("Size", &format!("{} × {}", summary.sensor.0, summary.sensor.1)));
        frame.add(&fact_row("Resolution", &format!("{:.1} MP", summary.megapixels())));
        if let Some(bytes) = summary.file_size {
            frame.add(&fact_row("File", &format!("{:.0} MB", bytes as f64 / 1_048_576.0)));
        }
        state.info.page.append(&frame);
    }
    if let Source::Photo { path, .. } = &photo.source {
        if let Some(group) = place_group(state, path) {
            state.info.page.append(&group);
        }
    }
}

fn place_group(state: &App, path: &Path) -> Option<adw::PreferencesGroup> {
    use libshumate::prelude::*;
    let spot = spots::now(path)?;
    let (latitude, longitude) = (f64::from(spot.at.0), f64::from(spot.at.1));
    let group = adw::PreferencesGroup::new();
    label_group(&group, "Place");
    let said = match spot.town {
        Some(town) => format!("{}, {}", town.name, town.country),
        None => format!("{latitude:.4}, {longitude:.4}"),
    };
    group.add(&fact_row("Taken in", &said));
    if !numa::io::map::ready(&map_view::file()) {
        return Some(group);
    }
    let Some((frame, map, dot)) = mini_map(state) else { return Some(group) };
    if let Some(parent) = frame.parent() {
        frame.unparent();
        parent.queue_resize();
    }
    map.center_on(latitude, longitude);
    map_view::settle(&map);
    dot.set_location(latitude, longitude);
    AT.set((latitude, longitude));
    let credit = gtk::Label::new(Some("\u{a9} OpenStreetMap"));
    credit.set_xalign(0.0);
    credit.add_css_class("caption");
    credit.add_css_class("dim-label");
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.set_margin_top(8);
    column.append(&frame);
    column.append(&credit);
    group.add(&column);
    Some(group)
}

thread_local! {

    static MINI: RefCell<Option<(gtk::Overlay, libshumate::Map, libshumate::Marker)>> = const { RefCell::new(None) };

    static AT: Cell<(f64, f64)> = const { Cell::new((0.0, 0.0)) };
}

fn mini_map(state: &App) -> Option<(gtk::Overlay, libshumate::Map, libshumate::Marker)> {
    if let Some(made) = MINI.with(|mini| mini.borrow().clone()) {
        return Some(made);
    }
    use libshumate::prelude::*;
    let (map, markers) = map_view::new_map()?;
    map.set_can_target(false);
    map.set_size_request(-1, MINI_HEIGHT);
    map.viewport()?.set_zoom_level(13.0);
    map.add_css_class("mini-map");
    map.set_overflow(gtk::Overflow::Hidden);
    let here = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    here.add_css_class("map-here");
    let dot = libshumate::Marker::new();
    dot.set_child(Some(&here));
    markers.add_marker(&dot);
    let frame = gtk::Overlay::new();
    frame.set_child(Some(&map));
    frame.set_tooltip_text(Some("Show on Map"));
    frame.set_cursor_from_name(Some("pointer"));
    let click = gtk::GestureClick::new();
    click.connect_released(glib::clone!(
        #[strong]
        state,
        move |_, _, _, _| {
            let (latitude, longitude) = AT.get();
            close_editor(&state);
            places_page::show_at(&state, latitude, longitude);
        }
    ));
    frame.add_controller(click);
    let made = (frame, map, dot);
    MINI.with(|mini| mini.replace(Some(made.clone())));
    Some(made)
}

const MINI_HEIGHT: i32 = 160;

pub(super) fn refresh_render_info(state: &App) {
    let open = state.open.borrow();
    let Some(photo) = open.as_ref() else { return };

    let mut lines: Vec<String> = Vec::new();
    let (width, height) = (photo.full_size.0, photo.full_size.1);
    lines.push(match &photo.full_working {
        Some(full) => match &photo.full_working_key {
            Some((_, FullHeld::Parts(parts))) => format!(
                "Loaded: {} × {} full, {} part{} of it",
                full.width,
                full.height,
                parts.len(),
                if parts.len() == 1 { "" } else { "s" }
            ),
            _ => format!("Loaded: {} × {} full", full.width, full.height),
        },
        None => format!("Loaded: {} × {} proxy of {width} × {height}", photo.proxy.width, photo.proxy.height),
    });

    let zoom = state.zooming.level.get();
    if zoom != FIT_ZOOM {
        let (shown_width, shown_height) = displayed_size(state).unwrap_or(photo.full_size);
        let canvas = ((shown_width as f64 * zoom) as u32, (shown_height as f64 * zoom) as u32);

        let over = canvas.0.max(canvas.1) > 16384 && state.render.tile.get().is_none();
        lines.push(format!(
            "Canvas: {} × {}{}",
            canvas.0,
            canvas.1,
            if over { "  (past the GPU's limit)" } else { "" }
        ));
    }

    let (rendered_width, rendered_height) = state.render.rendered_size.get();
    if rendered_width > 0 {
        let from = if state.render.rendered_from_full.get() { "full" } else { "proxy" };
        let tiled = if state.render.tile.get().is_some() { ", tile" } else { "" };
        lines.push(format!("Rendered: {rendered_width} × {rendered_height} ({from}{tiled})"));
    }

    lines.extend(numa::infer::gpu_report());

    let key = colour_key(&photo.document);
    if zoom > proxy_runs_out_at(photo) && !state.render.rendered_from_full.get() {
        let key_is_stale = photo.full_working.is_some()
            && photo.full_working_key.as_ref().is_some_and(|(held_key, _)| *held_key != key);
        lines.push(match (state.render.loading_full.get(), state.render.failed_key.borrow().as_ref() == Some(&key)) {
            (true, _) => "Waiting: the original is being decoded".to_string(),
            (_, true) => "Soft: the original could not be decoded".to_string(),
            _ if key_is_stale => "Soft: the colour changed since the original was decoded".to_string(),
            _ => "Soft: the original is not loaded".to_string(),
        });
    }
    drop(open);

    let text = lines.join("\n");
    if state.info.render_info.text() != text {
        state.info.render_info.set_text(&text);
    }
}

#[derive(Clone)]
pub(super) struct State {

    pub(super) page: gtk::Box,

    pub(super) render_info: gtk::Label,

    pub(super) rendering: gtk::Expander,

    pub(super) everything: gtk::Expander,
    pub(super) everything_rows: gtk::ListBox,
    pub(super) histogram_area: gtk::DrawingArea,
    pub(super) histogram: Rc<RefCell<Option<render::histogram::Histogram>>>,

    pub(super) scope: Rc<RefCell<Option<render::scope::Scope>>>,
    pub(super) scope_kind: Rc<Cell<render::scope::Kind>>,
    pub(super) shadow_clip: gtk::ToggleButton,
    pub(super) highlight_clip: gtk::ToggleButton,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            page: gtk::Box::new(gtk::Orientation::Vertical, 18),
            render_info: gtk::Label::new(None),
            rendering: gtk::Expander::new(None),
            everything: gtk::Expander::new(None),
            everything_rows: gtk::ListBox::new(),
            histogram_area: gtk::DrawingArea::new(),
            histogram: Rc::new(RefCell::new(None)),
            scope: Rc::new(RefCell::new(None)),
            scope_kind: Rc::new(Cell::new(render::scope::Kind::Histogram)),
            shadow_clip: gtk::ToggleButton::new(),
            highlight_clip: gtk::ToggleButton::new(),
        }
    }
}
