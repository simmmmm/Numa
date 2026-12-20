use super::*;

thread_local! {
    static LIVE: Pane = Pane::new();
}

struct Pane {

    outer: gtk::Stack,
    split: gtk::Paned,
    root: gtk::Overlay,
    full: gtk::Button,

    on: Cell<bool>,
    reviewing: Cell<bool>,
    stack: gtk::Stack,
    picture: gtk::Picture,
    none: gtk::Label,
    shutter: gtk::Button,
    histogram: gtk::DrawingArea,
    settings: gtk::Box,

    shown: std::rc::Rc<std::cell::RefCell<Vec<numa::tether::Setting>>>,

    actions: gio::SimpleActionGroup,
    counts: std::rc::Rc<std::cell::RefCell<Option<render::histogram::Histogram>>>,
}

impl Pane {
    fn new() -> Pane {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);

        let waiting = gtk::Box::new(gtk::Orientation::Vertical, 12);
        waiting.set_valign(gtk::Align::Center);
        let words = "Waiting for the camera's picture…";
        let turning = spinner(words);
        turning.set_size_request(32, 32);
        waiting.append(&turning);
        let said = gtk::Label::new(Some(words));
        said.add_css_class("dim-label");
        waiting.append(&said);

        let none = gtk::Label::new(Some(
            "No Live View — this camera does not send its picture over the cable. The shutter still works.",
        ));
        none.add_css_class("dim-label");
        none.set_wrap(true);
        none.set_justify(gtk::Justification::Center);
        none.set_valign(gtk::Align::Center);
        none.set_margin_start(24);
        none.set_margin_end(24);
        let stack = gtk::Stack::new();
        stack.add_named(&waiting, Some("waiting"));
        stack.add_named(&picture, Some("picture"));
        stack.add_named(&none, Some("none"));

        let live = gtk::Label::new(Some("Live"));
        live.add_css_class("photo-pill");
        live.set_halign(gtk::Align::Start);
        live.set_valign(gtk::Align::Start);
        live.set_margin_top(12);
        live.set_margin_start(12);

        let shutter = gtk::Button::from_icon_name("camera-photo-symbolic");
        shutter.set_tooltip_text(Some("Take Photo (F12)"));
        shutter.update_property(&[gtk::accessible::Property::Label("Take Photo")]);
        shutter.add_css_class("circular");
        shutter.add_css_class("live-shutter");
        primary(&shutter);
        shutter.set_halign(gtk::Align::Center);
        shutter.set_valign(gtk::Align::End);
        shutter.set_margin_bottom(16);
        shutter.connect_clicked(|_| shoot());

        let counts = std::rc::Rc::new(std::cell::RefCell::new(None));
        let histogram = gtk::DrawingArea::new();
        histogram.set_content_width(200);
        histogram.set_content_height(72);
        histogram.add_css_class("photo-card");
        histogram.set_halign(gtk::Align::End);
        histogram.set_valign(gtk::Align::Start);
        histogram.set_margin_top(12);
        histogram.set_margin_end(12);
        histogram.set_visible(false);
        histogram.set_draw_func(glib::clone!(
            #[strong]
            counts,
            move |_, context, width, height| {
                draw_histogram(context, width as f64, height as f64, counts.borrow().as_ref());
            }
        ));

        let settings = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        settings.add_css_class("photo-pill");
        settings.add_css_class("numeric");
        settings.set_halign(gtk::Align::Start);
        settings.set_valign(gtk::Align::End);
        settings.set_margin_start(12);
        settings.set_margin_bottom(24);
        settings.set_visible(false);
        let actions = gio::SimpleActionGroup::new();
        settings.insert_action_group("camera", Some(&actions));

        let full = gtk::Button::from_icon_name("view-fullscreen-symbolic");
        full.set_tooltip_text(Some("Full Screen"));
        full.add_css_class("circular");
        full.add_css_class("osd");
        full.set_halign(gtk::Align::End);
        full.set_valign(gtk::Align::End);
        full.set_margin_end(12);
        full.set_margin_bottom(24);
        full.connect_clicked(|_| set_full(!FULL.with(|full| full.borrow().is_some())));

        let root = gtk::Overlay::new();
        root.add_css_class("live-pane");
        root.set_child(Some(&stack));
        root.add_overlay(&live);
        root.add_overlay(&shutter);
        root.add_overlay(&histogram);
        root.add_overlay(&settings);
        root.add_overlay(&full);
        root.set_hexpand(true);

        root.connect_map(|_| set_live(true));
        root.connect_unmap(|_| {
            set_live(false);
            set_full(false);
        });
        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.set_start_child(Some(&root));
        split.set_shrink_start_child(false);
        split.set_shrink_end_child(false);
        split.set_resize_end_child(false);
        let outer = gtk::Stack::new();
        outer.set_vexpand(true);
        let shown = Default::default();
        Pane {
            outer,
            split,
            root,
            full,
            on: Cell::new(false),
            reviewing: Cell::new(false),
            stack,
            picture,
            none,
            shutter,
            histogram,
            settings,
            shown,
            actions,
            counts,
        }
    }
}

pub(super) fn beside_live_view(state: &App, over: &gtk::Overlay) -> gtk::Stack {
    LIVE.with(|live| {
        live.split.set_end_child(Some(&shot_tile(state)));
        live.outer.add_named(over, Some("photos"));
        live.outer.add_named(&live.split, Some("live"));
        live.outer.set_visible_child_name("photos");

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(|_, key, _, _| {
            if key != gtk::gdk::Key::Escape || FULL.with(|full| full.borrow().is_none()) {
                return glib::Propagation::Proceed;
            }
            set_full(false);
            glib::Propagation::Stop
        });
        live.outer.add_controller(keys);
        live.outer.clone()
    })
}

pub(super) fn show_live_view(on: bool) {
    LIVE.with(|live| {
        if on && !live.on.get() {
            live.stack.set_visible_child_name("waiting");
            live.histogram.set_visible(false);
            let width = live.outer.width();
            if width > 0 {
                live.split.set_position(width * 4 / 5);
            }
        }
        live.on.set(on);
        live.reviewing.set(false);
        show_page(live);
    });
}

pub(super) fn live_showing() -> bool {
    LIVE.with(|live| live.on.get() && !live.reviewing.get())
}

fn show_page(live: &Pane) {
    let page = if live.on.get() && !live.reviewing.get() { "live" } else { "photos" };
    live.outer.set_visible_child_name(page);
}

pub(super) fn review(state: &App, id: i64) {
    match show_in_loupe(state, id) {
        true => loupe_opened(),
        false => state.toast("This photo is not in the folder's filter"),
    }
}

pub(super) fn loupe_opened() {
    LIVE.with(|live| {
        if live.on.get() && !live.reviewing.get() {
            live.reviewing.set(true);
            show_page(live);
        }
    });
}

pub(super) fn loupe_closed(state: &App) {
    if !LIVE.with(|live| live.reviewing.get()) {
        return;
    }
    let state = state.clone();
    glib::idle_add_local_once(move || {
        if state.loupe.at.get().is_none() {
            LIVE.with(|live| live.reviewing.set(false));
            LIVE.with(show_page);
        }
    });
}

thread_local! {

    static FULL: RefCell<Option<(Vec<gtk::Widget>, bool)>> = const { RefCell::new(None) };
}

fn set_full(on: bool) {
    let (root, full) = LIVE.with(|live| (live.root.clone(), live.full.clone()));
    let Some(window) = root.root().and_downcast::<gtk::Window>() else { return };
    let split = root.ancestor(adw::OverlaySplitView::static_type()).and_downcast::<adw::OverlaySplitView>();
    let bars = root.ancestor(adw::ToolbarView::static_type()).and_downcast::<adw::ToolbarView>();
    if on {
        if FULL.with(|full| full.borrow().is_some()) || !root.is_mapped() {
            return;
        }

        let mut hidden = Vec::new();
        let mut at: gtk::Widget = root.clone().upcast();
        while let Some(parent) =
            at.parent().filter(|parent| Some(parent.clone()) != bars.clone().map(|bars| bars.upcast()))
        {
            let mut child = parent.first_child();
            while let Some(sibling) = child {
                if sibling != at && sibling.is_visible() && !parent.is::<gtk::Stack>() && !parent.is::<gtk::Overlay>() {
                    sibling.set_visible(false);
                    hidden.push(sibling.clone());
                }
                child = sibling.next_sibling();
            }
            at = parent;
        }
        let side = split.as_ref().is_some_and(|split| split.shows_sidebar());
        if let Some(split) = &split {
            split.set_show_sidebar(false);
        }
        if let Some(bars) = &bars {
            bars.set_reveal_top_bars(false);
        }
        window.fullscreen();
        full.set_icon_name("view-restore-symbolic");
        full.set_tooltip_text(Some("Leave Full Screen (Esc)"));
        full.grab_focus();
        FULL.with(|full| *full.borrow_mut() = Some((hidden, side)));
    } else {
        let Some((hidden, side)) = FULL.with(|full| full.borrow_mut().take()) else { return };
        for widget in hidden {
            widget.set_visible(true);
        }
        if let Some(split) = &split {
            split.set_show_sidebar(side);
        }
        if let Some(bars) = &bars {
            bars.set_reveal_top_bars(true);
        }
        window.unfullscreen();
        full.set_icon_name("view-fullscreen-symbolic");
        full.set_tooltip_text(Some("Full Screen"));
    }
}

pub(super) fn show_live_frame(frame: Vec<u8>) {
    LIVE.with(|live| match marked(&frame) {
        Ok((texture, counts)) => {
            *live.counts.borrow_mut() = Some(counts);
            live.histogram.set_visible(true);
            live.histogram.queue_draw();
            live.picture.set_paintable(Some(&texture));

            live.stack.set_visible_child_name("picture");
        }
        Err(err) => log::debug!("live view: a frame that does not decode: {err}"),
    });
}

pub(super) fn no_live_view(camera: Option<&str>) {
    LIVE.with(|live| {
        if let Some(camera) = camera {
            live.none.set_label(&format!(
                "No Live View — {camera} does not send its picture over the cable. The shutter still works."
            ));
        }
        live.stack.set_visible_child_name("none");
        live.histogram.set_visible(false);
    });
}

pub(super) fn show_shutter(on: bool) {
    LIVE.with(|live| live.shutter.set_visible(on));
}

pub(super) fn shutter_ready() {
    LIVE.with(|live| live.shutter.set_sensitive(true));
}

pub(super) fn shoot() {
    let shutter = LIVE.with(|live| live.shutter.clone());
    if !shutter.is_sensitive() || !with_session(|session| session.shoot()) {
        return;
    }
    shutter.set_sensitive(false);
    glib::timeout_add_seconds_local_once(8, shutter_ready);
}

fn marked(frame: &[u8]) -> Result<(gtk::gdk::Texture, render::histogram::Histogram), image::ImageError> {
    let mut image = image::load_from_memory_with_format(frame, image::ImageFormat::Jpeg)?.into_rgb8();
    let (width, height) = image.dimensions();
    let lit = |y: u32| (0..width).step_by(8).any(|x| image.get_pixel(x, y).0.iter().any(|&v| v > 16));
    let top = (0..height).find(|&y| lit(y)).unwrap_or(0);
    let bottom = (top..height).rev().find(|&y| lit(y)).map_or(height, |y| y + 1);
    if top > 0 || bottom < height {
        image = image::imageops::crop_imm(&image, 0, top, width, bottom - top).to_image();
    }
    let counts = render::histogram::of(&image);
    render::histogram::mark_clipping(
        &mut image,
        render::histogram::ClippingOverlay { shadows: true, highlights: true },
    );
    let (width, height) = image.dimensions();
    let texture = gtk::gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        gtk::gdk::MemoryFormat::R8g8b8,
        &glib::Bytes::from_owned(image.into_raw()),
        width as usize * 3,
    )
    .upcast();
    Ok((texture, counts))
}

pub(super) fn show_camera_settings(settings: Vec<numa::tether::Setting>) {
    LIVE.with(|live| {
        let same_menus = {
            let shown = live.shown.borrow();
            shown.len() == settings.len()
                && shown.iter().zip(&settings).all(|(was, now)| was.key == now.key && was.choices == now.choices)
        };
        if same_menus {

            let mut child = live.settings.first_child();
            for setting in &settings {
                let Some(at) = child else { break };
                set_setting_words(&at, &setting.shown);
                if let Some(action) = live.actions.lookup_action(&setting.key).and_downcast::<gio::SimpleAction>() {
                    action.set_state(&setting.value.to_variant());
                }
                child = at.next_sibling().and_then(|dot| dot.next_sibling());
            }
        } else {
            while let Some(child) = live.settings.first_child() {
                live.settings.remove(&child);
            }
            for name in live.actions.list_actions() {
                live.actions.remove_action(&name);
            }
            for (at, setting) in settings.iter().enumerate() {
                if at > 0 {
                    let dot = gtk::Label::new(Some("·"));
                    dot.set_margin_start(4);
                    dot.set_margin_end(4);
                    live.settings.append(&dot);
                }
                add_setting(&live.settings, setting, &live.actions);
            }
        }
        *live.shown.borrow_mut() = settings;
        live.settings.set_visible(live.settings.first_child().is_some());
    });
}

fn add_setting(pill: &gtk::Box, setting: &numa::tether::Setting, actions: &gio::SimpleActionGroup) {
    if setting.choices.is_empty() {
        pill.append(&gtk::Label::new(Some(&setting.shown)));
        return;
    }
    let key = setting.key.clone();
    let action = gio::SimpleAction::new_stateful(&key, Some(glib::VariantTy::STRING), &setting.value.to_variant());
    let button = gtk::MenuButton::new();
    action.connect_change_state(glib::clone!(
        #[weak]
        button,
        move |action, value| {
            let Some(value) = value.and_then(|value| value.get::<String>()) else { return };
            if action.state().and_then(|state| state.get::<String>()).as_deref() == Some(&value) {
                return;
            }
            action.set_state(&value.to_variant());

            if let Some(words) = numa::tether::setting_shown(&key, &value, false) {
                button.set_label(&words);
            }
            with_session(|session| session.set(&key, &value));
        }
    ));
    actions.add_action(&action);
    let menu = gio::Menu::new();
    for (value, shown) in &setting.choices {
        menu.append_item(&gio::MenuItem::new(Some(shown), Some(&format!("camera.{}::{value}", setting.key))));
    }
    button.set_label(&setting.shown);
    button.add_css_class("flat");
    button.set_always_show_arrow(false);
    button.set_tooltip_text(Some(&setting_name(&setting.key)));
    pill.append(&button);
    button.set_menu_model(Some(&menu));
}

fn set_setting_words(widget: &gtk::Widget, words: &str) {
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        label.set_label(words);
    } else if let Some(button) = widget.downcast_ref::<gtk::MenuButton>() {
        button.set_label(words);
    }
}

fn setting_name(key: &str) -> String {
    match key {
        "shutterspeed" => "Shutter Speed",
        "f-number" | "aperture" => "Aperture",
        "iso" => "ISO",
        "exposurecompensation" => "Exposure Compensation",
        "whitebalance" => "White Balance",
        "picturestyle" => "Picture Style",
        "filmsimulation" => "Film Simulation",
        "focusmode" => "Focus Mode",
        _ => "",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_cut_and_highlights_marked() {
        let mut image = image::RgbImage::from_pixel(16, 12, image::Rgb([0, 0, 0]));
        for y in 2..10 {
            for x in 0..16 {
                image.put_pixel(x, y, image::Rgb([120, 120, 120]));
            }
        }
        image.put_pixel(3, 5, image::Rgb([255, 200, 200]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100).encode_image(&image).unwrap();
        let (texture, counts) = marked(&jpeg).unwrap();
        assert!(counts.total > 0);
        assert_eq!((texture.width(), texture.height()), (16, 8));
    }
}
