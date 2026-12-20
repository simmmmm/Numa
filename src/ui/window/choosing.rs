use super::*;
use numa::io::moments;

pub(super) struct Run {
    saved: (Filter, Option<PathBuf>),

    skip: std::collections::HashSet<usize>,
    unusable: Vec<i64>,

    starts: Vec<usize>,
    library: i64,
    ended: bool,
}

#[derive(Clone)]
pub(super) struct State {
    pub(super) run: Rc<RefCell<Option<Run>>>,

    holding: Rc<Cell<bool>>,

    back: gtk::Button,
    on: gtk::Button,

    place: gtk::Box,
    counted: gtk::Label,
    progress: gtk::LevelBar,
    pub(super) primary: gtk::Button,
    card: gtk::Box,
    card_title: gtk::Label,
    card_line: gtk::Label,
    unusable_row: adw::ActionRow,
    show: gtk::Button,

    pub(super) board: gtk::ScrolledWindow,

    export: gtk::Button,
    home: gtk::Button,
    copies: adw::ActionRow,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            run: Rc::default(),
            holding: Rc::default(),
            back: gtk::Button::from_icon_name("go-previous-symbolic"),
            on: gtk::Button::from_icon_name("go-next-symbolic"),
            place: gtk::Box::new(gtk::Orientation::Vertical, 4),
            counted: gtk::Label::new(None),
            progress: gtk::LevelBar::new(),
            primary: gtk::Button::new(),
            card: gtk::Box::new(gtk::Orientation::Vertical, 24),
            card_title: gtk::Label::new(None),
            card_line: gtk::Label::new(None),
            unusable_row: adw::ActionRow::new(),
            show: gtk::Button::new(),
            board: gtk::ScrolledWindow::new(),
            export: gtk::Button::new(),
            home: gtk::Button::with_label(home::SEND_HOME),
            copies: adw::ActionRow::new(),
        }
    }
}

fn this(state: &App) -> &State {
    &state.loupe.band.choosing
}

pub(super) fn running(state: &App) -> bool {
    this(state).run.borrow().is_some()
}

pub(super) fn at_end(state: &App) -> bool {
    this(state).run.borrow().as_ref().is_some_and(|run| run.ended)
}

pub(super) fn holds_filter(state: &App) -> bool {
    this(state).holding.get()
}

pub(super) fn loupe_on(state: &App, id: i64) -> bool {
    let moments = state.libraries.filter.borrow().moments && !state.libraries.filter.borrow().spans_libraries();
    if !moments || state.loupe.at.get().is_some() || state.libraries.current.borrow().is_none() {
        return false;
    }
    start_from(state, Some(id));
    state.loupe.at.get().is_some()
}

pub(super) fn skips(state: &App, index: usize) -> bool {
    this(state).run.borrow().as_ref().is_some_and(|run| run.skip.contains(&index))
}

fn kept(state: &App, library: &Library, photos: &[Photo]) -> std::collections::HashSet<i64> {
    use numa::io::tidy::Ledger;
    let settled = state.catalog.settled();
    photos.iter().filter(|photo| numa::io::tidy::kept(library, photo, &settled)).map(|photo| photo.id).collect()
}

pub(super) fn kept_ids(state: &App, library: i64, photos: &[Photo]) -> std::collections::HashSet<i64> {
    match state.libraries.all.borrow().iter().find(|one| one.id == library) {
        Some(library) => kept(state, library, photos),
        None => Default::default(),
    }
}

pub(super) fn arrive_as_moments(state: &App, library: i64) {
    let key = format!("filter/library/{library}");
    let kept = state.catalog.recall::<Filter>(&key).unwrap_or_default();
    state.catalog.remember(&key, &Filter { moments: true, ..kept });
    if state.libraries.shown.borrow().as_deref() == Some(key.as_str()) {
        state.libraries.filter.borrow_mut().moments = true;
    }
}

pub(super) fn start(state: &App) {
    begin(state, None, false);
}

pub(super) fn start_over(state: &App) {
    begin(state, None, true);
}

pub(super) fn start_from(state: &App, from: Option<i64>) {
    begin(state, from, false);
}

fn begin(state: &App, from: Option<i64>, over: bool) {
    let Some(library) = state.libraries.current.borrow().clone() else { return };
    if state.loupe.at.get().is_some() {
        return;
    }
    let saved = (state.libraries.filter.borrow().clone(), state.libraries.folder.borrow().clone());
    this(state).holding.set(true);
    *state.libraries.filter.borrow_mut() = Filter { sort: Sort::Captured, ..Filter::default() };
    state.libraries.folder.replace(None);
    reload_grid(state);

    let (skip, unusable, frames) = {
        let lazy = state.grid.lazy.borrow();
        let cards = state.grid.cards.borrow();
        let photos: Vec<&Photo> = lazy.iter().filter_map(|card| cards.get(&card.id)).collect();
        let scale = state.libraries.scale.get();
        let owned: Vec<Photo> = photos.iter().map(|photo| (*photo).clone()).collect();
        let kept = kept(state, &library, &owned);
        let twins = numa::io::analysis::twins(
            photos.iter().map(|photo| (photo.id, photo.path.as_path(), photo.taken)),
            raw::is_raw,
        );
        let mut skip = std::collections::HashSet::new();
        let mut unusable = Vec::new();
        for (at, photo) in photos.iter().enumerate() {
            if twins.contains_key(&photo.id) {
                skip.insert(at);
            } else if moments::unusable(photo, &scale, &kept) {
                skip.insert(at);
                unusable.push(photo.id);
            }
        }
        (skip, unusable, photos.len())
    };

    let mut starts = Vec::new();
    let mut last = None;
    for at in (0..frames).filter(|at| !skip.contains(at)) {
        let burst = burst_at(state, at);
        if burst.is_none() || burst != last {
            starts.push(at);
        }
        last = burst;
    }
    let from = from.and_then(|id| state.grid.lazy.borrow().iter().position(|card| card.id == id));

    let undecided = {
        let cards = state.grid.cards.borrow();
        starts.iter().copied().find(|start| {
            burst_run(state, *start)
                .filter(|at| !skip.contains(at))
                .all(|at| id_at(state, at).and_then(|id| cards.get(&id)).is_none_or(|photo| photo.flag == Flag::None))
        })
    };
    let undecided = undecided.filter(|_| !over);
    let Some(first) = from
        .and_then(|at| starts.iter().copied().take_while(|start| *start <= at).last())
        .or(undecided)
        .or(starts.first().copied())
    else {
        restore(state, saved, None);
        state.toast("Nothing to choose from here");
        return;
    };
    head_strip::started(state, library.id);
    this(state).run.replace(Some(Run { saved, skip, unusable, starts, library: library.id, ended: false }));
    this(state).card.set_visible(false);
    go_to(state, pick_of(state, first));
}

fn pick_of(state: &App, at: usize) -> usize {
    let skip = this(state).run.borrow().as_ref().map(|run| run.skip.clone()).unwrap_or_default();
    pick_in(state, &skip, at)
}

fn pick_in(state: &App, skip: &std::collections::HashSet<usize>, at: usize) -> usize {
    let cards = state.grid.cards.borrow();
    burst_run(state, at)
        .filter(|index| !skip.contains(index))
        .find(|index| id_at(state, *index).and_then(|id| cards.get(&id)).is_some_and(|photo| photo.best_of_burst))
        .unwrap_or(at)
}

fn moment_of(state: &App, at: usize) -> Option<(usize, usize)> {
    let run = this(state).run.borrow();
    let starts = &run.as_ref()?.starts;
    let n = starts.partition_point(|start| *start <= at);
    Some((n.max(1), starts.len()))
}

pub(super) fn next_moment(state: &App) {
    let Some(at) = state.loupe.at.get() else { return };
    let next = {
        let run = this(state).run.borrow();
        let Some(run) = run.as_ref() else { return };
        run.starts
            .iter()
            .copied()
            .find(|start| *start > at && burst_run(state, *start).start > burst_run(state, at).start)
    };
    match next {
        Some(start) => go_to(state, pick_of(state, start)),
        None => end(state),
    }
}

pub(super) fn previous_moment(state: &App) {
    let Some(at) = state.loupe.at.get() else { return };
    if at_end(state) {
        back_from_end(state);
        return;
    }
    let previous = {
        let run = this(state).run.borrow();
        let Some(run) = run.as_ref() else { return };
        let here = burst_run(state, at).start;
        run.starts.iter().copied().rev().find(|start| burst_run(state, *start).start < here)
    };
    if let Some(start) = previous {
        go_to(state, pick_of(state, start));
    }
}

fn primary_words(state: &App, at: usize) -> &'static str {
    let in_burst = burst_run(state, at).filter(|index| !skips(state, *index)).count() > 1;
    let on_pick = id_at(state, at)
        .and_then(|id| state.grid.cards.borrow().get(&id).map(|photo| photo.best_of_burst))
        .unwrap_or(false);
    match in_burst && on_pick {
        true => "Keep Numa\u{2019}s Pick",
        false => "Pick and Go On",
    }
}

pub(super) fn refresh(state: &App) {
    let choosing = this(state);
    let place = state.loupe.at.get().and_then(|at| moment_of(state, at).map(|n| (at, n)));
    let (back, on) = match place.is_some() {
        true => ("Previous moment (Ctrl+Left)", "Next moment (Ctrl+Right)"),
        false => ("Previous photograph (Left)", "Next photograph (Right)"),
    };
    choosing.back.set_tooltip_text(Some(back));
    choosing.on.set_tooltip_text(Some(on));
    choosing.place.set_visible(place.is_some());
    choosing.primary.set_visible(place.is_some() && !at_end(state));
    let Some((at, (n, total))) = place else { return };
    choosing.counted.set_text(&format!("Moment {} of {}", places::grouped(n as i64), places::grouped(total as i64)));
    choosing.progress.set_value(n as f64 / total.max(1) as f64);
    choosing.primary.set_label(primary_words(state, at));
}

pub(super) fn build_steps(state: &App) -> gtk::Box {
    let choosing = this(state);
    let steps = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    steps.add_css_class("loupe-bar");
    for (button, forward) in [(&choosing.back, false), (&choosing.on, true)] {
        button.add_css_class("flat");
        button.set_valign(gtk::Align::Center);
        button.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| match (running(&state), forward) {
                (true, true) => next_moment(&state),
                (true, false) => previous_moment(&state),
                (false, _) => step_loupe(&state, forward),
            }
        ));
        steps.append(button);
    }
    steps
}

pub(super) fn build_place(state: &App) -> gtk::Box {
    let choosing = this(state);
    choosing.counted.add_css_class("numeric");
    choosing.counted.set_xalign(0.0);
    choosing.progress.add_css_class("moment-progress");
    choosing.progress.set_valign(gtk::Align::Center);
    choosing.place.set_valign(gtk::Align::Center);
    choosing.place.add_css_class("moment-place");
    choosing.place.append(&choosing.counted);
    choosing.place.append(&choosing.progress);
    choosing.place.set_visible(false);
    choosing.place.clone()
}

pub(super) fn build_primary(state: &App) -> gtk::Button {
    let primary = this(state).primary.clone();
    kit::primary(&primary);
    primary.set_valign(gtk::Align::Center);
    primary.set_tooltip_text(Some("Pick the ringed frame and go on to the next moment (Up or P)"));
    primary.set_visible(false);
    primary.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| pick_and_go_on(&state)
    ));
    primary
}

fn pick_and_go_on(state: &App) {
    if loupe_rating(state).1 != Flag::Picked {
        apply_to_selection(state, Action::Flag(Flag::Picked));
    }
    next_moment(state);
}

pub(super) fn build_card(state: &App) -> gtk::Box {
    let choosing = this(state);
    let card = choosing.card.clone();
    card.add_css_class("set-card");
    card.set_halign(gtk::Align::Fill);
    card.set_valign(gtk::Align::Fill);
    card.set_visible(false);

    let inner = gtk::Box::new(gtk::Orientation::Vertical, 24);
    inner.set_halign(gtk::Align::Center);
    inner.set_valign(gtk::Align::Center);
    inner.add_css_class("set-card-inner");
    let label = gtk::Label::new(Some("THE SET"));
    label.add_css_class("section-header");
    label.set_xalign(0.0);
    choosing.card_title.add_css_class("title-1");
    choosing.card_title.add_css_class("numeric");
    choosing.card_title.set_xalign(0.0);
    choosing.card_line.add_css_class("numeric");
    choosing.card_line.add_css_class("dim-label");
    choosing.card_line.set_xalign(0.0);
    choosing.card_line.set_wrap(true);
    let words = gtk::Box::new(gtk::Orientation::Vertical, 8);
    words.append(&label);
    words.append(&choosing.card_title);
    words.append(&choosing.card_line);
    inner.append(&words);

    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let row = &choosing.unusable_row;
    row.set_subtitle("Nearly black or white, blown out or out of focus, as Numa measured them");
    let look = gtk::Button::with_label("Look");
    let trash = gtk::Button::with_label("Move to Trash\u{2026}");
    for button in [&look, &trash] {
        button.set_valign(gtk::Align::Center);
        row.add_suffix(button);
    }
    look.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| look_at_board(&state)
    ));
    trash.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| trash_unusable(&state)
    ));
    list.append(row);
    list.append(&build_copies(state));
    let rest = adw::ActionRow::new();
    rest.set_title("The rest stays in the folder, as passed");
    rest.set_subtitle("Nothing is deleted");
    list.append(&rest);
    inner.append(&list);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    buttons.set_halign(gtk::Align::End);
    let back = gtk::Button::with_label("Back to the Grid");
    back.set_tooltip_text(Some("Back to the grid as it was (Escape)"));
    back.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| close_loupe(&state)
    ));
    kit::primary(&choosing.show);
    choosing.show.set_tooltip_text(Some("The picks of this shoot, as a filter (Enter)"));
    choosing.show.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| show_picks(&state)
    ));
    buttons.append(&back);
    buttons.append(&build_home(state));
    buttons.append(&build_export(state));
    buttons.append(&choosing.show);
    inner.append(&buttons);
    card.append(&inner);
    card
}

fn build_copies(state: &App) -> adw::ActionRow {
    let copies = this(state).copies.clone();
    copies.set_title("Exact copies");
    let tidy = gtk::Button::with_label("Tidy Up");
    tidy.set_valign(gtk::Align::Center);
    copies.add_suffix(&tidy);
    tidy.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            let library = this(&state).run.borrow().as_ref().map(|run| run.library);
            close_loupe(&state);
            if let Some(library) = library {
                tidy::show_library(&state, library);
            }
        }
    ));
    copies
}

fn count_copies(state: &App, library: i64) {
    let copies = this(state).copies.clone();
    copies.set_visible(false);
    let state = state.clone();
    glib::spawn_future_local(async move {
        let (count, pending) = tidy::exact_copies(&state, library).await;
        match (count, pending) {
            (0, 0) => return,
            (0, _) => {
                copies.set_title("Exact copies");
                copies.set_subtitle("Tidy Up compares files of the same size to find them");
            }
            (n, _) => {
                copies.set_title(&match n {
                    1 => "1 exact copy".to_string(),
                    n => format!("{} exact copies", places::grouped(n as i64)),
                });
                copies.set_subtitle("Of frames already in your folders");
            }
        }
        copies.set_visible(true);
    });
}

fn picks(state: &App) -> Vec<(i64, PathBuf)> {
    let cards = state.grid.cards.borrow();
    let mut picks: Vec<&Photo> = cards.values().filter(|photo| photo.flag == Flag::Picked).collect();
    picks.sort_by_key(|photo| photo.taken.unwrap_or(photo.mtime));
    picks.into_iter().map(|photo| (photo.id, photo.path.clone())).collect()
}

fn build_export(state: &App) -> gtk::Button {
    let export = this(state).export.clone();
    export.set_tooltip_text(Some("The picks of this shoot, out as files"));
    export.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |button| {
            let jobs = export_ui::photo_jobs(&state, picks(&state));
            export_ui::export_dialog(&state, button, jobs);
        }
    ));
    export
}

fn build_home(state: &App) -> gtk::Button {
    let send = this(state).home.clone();
    send.set_tooltip_text(Some(&format!("The picks of this shoot to {}", home::NUMA_HOME)));
    send.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            let jobs = export_ui::photo_jobs(&state, picks(&state));
            let settings = state.export.settings.borrow().clone();
            home::send(&state, jobs, home::How::Jpeg, settings);
        }
    ));
    send
}

fn end(state: &App) {
    let Some((photos, picked, taken, changed, empty, unusable)) = ({
        let run = this(state).run.borrow();
        run.as_ref().map(|run| {
            let cards = state.grid.cards.borrow();
            let photo = |at: usize| id_at(state, at).and_then(|id| cards.get(&id).cloned());
            let (mut taken, mut changed, mut empty) = (0, 0, 0);
            for &start in &run.starts {

                let numa = pick_in(state, &run.skip, start);
                let picked = |at: &usize| photo(*at).is_some_and(|p| p.flag == Flag::Picked);
                match (picked(&numa), burst_run(state, start).filter(|at| !run.skip.contains(at)).any(|at| picked(&at)))
                {
                    (true, _) => taken += 1,
                    (false, true) => changed += 1,
                    _ => empty += 1,
                }
            }
            let frames = state.grid.lazy.borrow().len() - run.skip.len() + run.unusable.len();
            let picked = cards.values().filter(|photo| photo.flag == Flag::Picked).count();
            (frames, picked, taken, changed, empty, run.unusable.len())
        })
    }) else {
        return;
    };
    if let Some(run) = this(state).run.borrow_mut().as_mut() {
        run.ended = true;
    }
    let choosing = this(state);
    choosing.card_title.set_text(&format!(
        "{} picked from {}",
        places::grouped(picked as i64),
        places::grouped(photos as i64)
    ));
    choosing.card_line.set_text(&format!(
        "Numa\u{2019}s pick taken on {} \u{b7} changed on {} \u{b7} nothing kept from {}",
        places::grouped(taken as i64),
        places::grouped(changed as i64),
        places::grouped(empty as i64)
    ));
    choosing.unusable_row.set_title(&format!("{} unusable", places::grouped(unusable as i64)));
    choosing.unusable_row.set_visible(unusable > 0);
    choosing.show.set_label(&format!("Show the {}", places::grouped(picked as i64)));
    choosing.export.set_label(&format!("Export {}\u{2026}", places::grouped(picked as i64)));
    choosing.export.set_visible(picked > 0);
    choosing.home.set_visible(picked > 0 && home::account(state).signed_in());
    if let Some(library) = choosing.run.borrow().as_ref().map(|run| run.library) {
        count_copies(state, library);
    }
    choosing.show.set_sensitive(picked > 0);
    choosing.card.set_visible(true);
    band::show_line(state, false);
    refresh(state);
    choosing.show.grab_focus();
}

fn back_from_end(state: &App) {
    if let Some(run) = this(state).run.borrow_mut().as_mut() {
        run.ended = false;
    }
    this(state).card.set_visible(false);
    band::show_line(state, true);
    refresh_loupe_bar(state);
}

pub(super) fn end_key(state: &App, key: gtk::gdk::Key) -> glib::Propagation {
    use gtk::gdk::Key;
    if unusable::shown(state) {
        if key != Key::Escape {
            return glib::Propagation::Proceed;
        }
        back_to_card(state);
        return glib::Propagation::Stop;
    }
    match key {
        Key::Return | Key::KP_Enter => show_picks(state),
        Key::Escape | Key::space => close_loupe(state),
        Key::Left | Key::BackSpace => back_from_end(state),
        Key::Tab | Key::ISO_Left_Tab => return glib::Propagation::Proceed,
        _ => {}
    }
    glib::Propagation::Stop
}

fn look_at_board(state: &App) {
    let Some((ids, library)) = this(state).run.borrow().as_ref().map(|run| (run.unusable.clone(), run.library)) else {
        return;
    };
    let settled: tidy::Settled = Rc::new(|state: &App| {

        if let Some(run) = this(state).run.borrow_mut().as_mut() {
            run.unusable.clear();
        }
        this(state).unusable_row.set_visible(false);
        back_to_card(state);
    });
    this(state).card.set_visible(false);
    unusable::show(state, &ids, library, Rc::new(back_to_card), settled);
}

fn back_to_card(state: &App) {
    unusable::hide(state);
    this(state).card.set_visible(true);
    this(state).show.grab_focus();
}

fn show_picks(state: &App) {
    let Some(run) = this(state).run.take() else { return };
    restore(state, run.saved, Some(Flag::Picked));
    close_loupe(state);
}

fn trash_unusable(state: &App) {
    let Some(run) = this(state).run.take() else { return };
    close_loupe(state);
    let (indices, first) = {
        let lazy = state.grid.lazy.borrow();
        let indices: Vec<usize> =
            lazy.iter().enumerate().filter(|(_, card)| run.unusable.contains(&card.id)).map(|(at, _)| at).collect();
        let first = indices.first().copied();
        (indices, first)
    };
    let Some(first) = first else { return };
    state.grid.wall.select_these(&indices, first);

    let _ = state.stack.activate_action("win.photo-delete", None);
    restore(state, run.saved, None);
}

fn restore(state: &App, (filter, folder): (Filter, Option<PathBuf>), flag: Option<Flag>) {
    this(state).holding.set(false);
    let mut filter = filter;
    if let Some(flag) = flag {
        filter.flag = Some(flag);
        filter.moments = false;
    }
    *state.libraries.filter.borrow_mut() = filter;
    state.libraries.folder.replace(folder);
    state.grid.stale.set(true);
    if state.loupe.at.get().is_none() {
        reload_grid(state);
    }
}

pub(super) fn leave(state: &App) {
    this(state).card.set_visible(false);
    unusable::hide(state);
    band::show_line(state, true);
    if let Some(run) = this(state).run.take() {
        restore(state, run.saved, None);
    }
    refresh(state);
}
