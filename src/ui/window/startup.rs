use gtk::{glib, prelude::*};

use super::{
    build_editor_page, consider_update_check, downloads, integrate_appimage, offer_crash_report, open_requested,
    reload_libraries, report_panel, request_render, show_place, watch_cards, App, Place,
};

pub(super) fn fill_the_window(state: &App, window: &adw::ApplicationWindow) {

    crate::ui::display::watch(glib::clone!(
        #[strong]
        state,
        move || request_render(&state)
    ));

    if !numa::core::power::frugal() {
        std::thread::spawn(numa::io::lensfun::warm);
    }
    reload_libraries(state);

    let today = !super::sidebar::starts_on_photos(state);
    match today {
        true => state.stack.set_visible_child_name("today"),
        false => show_place(state, Place::Everywhere),
    }
    after_first_frame(
        window,
        glib::clone!(
            #[strong]
            state,
            move || {

                if today && state.stack.visible_child_name().as_deref() == Some("today") {
                    super::today::show(&state);
                }
                glib::idle_add_local_once(move || super::places_page::count_at_start(&state));
            }
        ),
    );

    if !state.grid.welcome.get_visible() {
        state.grid.wall.grab_focus();
    }

    watch_cards(state);

    super::album_round::after_a_round(state);

    super::home_sync::keep_in_step(state);

    super::import_done::recheck_now_and_then(state);
    let first_start = super::wizard::open_if_first_start(state, window);
    downloads::at_startup(state, first_start);

    super::whats_new::consider(state, window, first_start);
    integrate_appimage(state);

    consider_update_check(state, window);

    offer_crash_report(state, window);

    report_panel(state);
    super::feel::drive(state);
    open_requested(state);

    super::start_self_test(state, window);
}

fn after_first_frame(window: &adw::ApplicationWindow, then: impl FnOnce() + 'static) {
    let started = std::time::Instant::now();
    let then = std::cell::Cell::new(Some(then));
    window.add_tick_callback(move |_, clock| {
        let then = std::cell::Cell::new(then.take());
        let painted: std::rc::Rc<std::cell::Cell<Option<glib::SignalHandlerId>>> = Default::default();
        let id = clock.connect_after_paint(glib::clone!(
            #[strong]
            painted,
            move |clock| {
                if let Some(id) = painted.take() {
                    clock.disconnect(id);
                }
                log::info!("first frame: {} ms after the window was filled", started.elapsed().as_millis());
                if super::timing() {
                    super::feel::watch_frames(clock);
                    eprintln!(
                        "FEEL start window {:.1} ms, cpu {:.0} ms",
                        super::since_start_ms(),
                        numa::io::raw::cpu_ms()
                    );
                }
                if let Some(then) = then.take() {
                    glib::idle_add_local_once(then);
                }
            }
        ));
        painted.set(Some(id));
        glib::ControlFlow::Break
    });
}

pub(super) fn show_editor(state: &App) {
    ensure_editor_page(state);

    super::filmstrip::back_home(state);
    state.stack.set_visible_child_name("editor");
}

pub(super) fn ensure_editor_page(state: &App) {
    if state.stack.child_by_name("editor").is_none() {
        state.stack.add_named(&build_editor_page(state), Some("editor"));
    }
}
