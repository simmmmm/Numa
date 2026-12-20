use super::*;
use numa::io::pages::{self, EXPERIMENT_PROOFS, EXPERIMENT_TRIPS};

pub(super) fn recall(state: &App) {
    pages::show_trips(state.catalog.recall::<bool>(EXPERIMENT_TRIPS).unwrap_or(false));
    pages::show_proofs(state.catalog.recall::<bool>(EXPERIMENT_PROOFS).unwrap_or(false));
}

pub(super) fn turn_trips_on(state: &App, on: bool) {
    state.catalog.remember(EXPERIMENT_TRIPS, &on);
    pages::show_trips(on);
    shown_again(state);
}

pub(super) fn turn_proofs_on(state: &App, on: bool) {
    state.catalog.remember(EXPERIMENT_PROOFS, &on);
    pages::show_proofs(on);
    shown_again(state);
}

fn shown_again(state: &App) {
    sidebar::fill(state);
    if state.stack.visible_child_name().as_deref() == Some("today") {
        today::show(state);
    } else {
        picker::show_place(state, picker::current_place(state));

        reload_grid(state);
    }

    sidebar::mark(state);
}
