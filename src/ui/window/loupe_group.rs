use super::*;

const MOST: usize = 12;

const GAP: i32 = 12;

const DEEPEST: f64 = 8.0;

struct Frame {
    at: usize,

    n: usize,
    frame: gtk::Overlay,
    view: compare::view::View,
    mark: gtk::Label,
    note: gtk::Label,
}

#[derive(Clone)]
pub(super) struct State {
    grid: gtk::Grid,
    frames: Rc<RefCell<Vec<Frame>>>,

    shown: Rc<RefCell<Option<(Vec<usize>, usize)>>>,

    comparing: Rc<Cell<Option<usize>>>,

    zoom: Rc<Cell<f64>>,
    centre: Rc<Cell<(f64, f64)>>,

    button: gtk::ToggleButton,

    pill: gtk::Label,

    pub(super) plain: Rc<Cell<bool>>,

    pages: gtk::Label,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            grid: gtk::Grid::new(),
            frames: Rc::default(),
            shown: Rc::default(),
            comparing: Rc::new(Cell::new(None)),
            zoom: Rc::new(Cell::new(1.0)),
            centre: Rc::new(Cell::new((0.5, 0.5))),
            button: gtk::ToggleButton::new(),
            pill: gtk::Label::new(None),
            plain: Rc::new(Cell::new(false)),
            pages: gtk::Label::new(None),
        }
    }
}

pub(super) fn build(state: &App) -> gtk::Grid {
    let grid = state.loupe.group.grid.clone();
    grid.add_css_class("loupe-group");
    grid.set_row_spacing(GAP as u32);
    grid.set_column_spacing(GAP as u32);
    grid.set_row_homogeneous(true);
    grid.set_column_homogeneous(true);
    grid.set_margin_start(16);
    grid.set_margin_end(16);
    grid.set_margin_top(16);
    grid.set_margin_bottom(16);
    grid.set_visible(false);

    let swipe = gtk::GestureSwipe::new();
    swipe.set_touch_only(true);
    swipe.connect_swipe(glib::clone!(
        #[strong]
        state,
        move |_, x, y| {
            if x.abs() > y.abs() && x.abs() > 300.0 {
                page(&state, x < 0.0);
            }
        }
    ));
    grid.add_controller(swipe);
    grid
}

pub(super) fn build_pill(state: &App) -> gtk::Label {
    let pill = state.loupe.group.pill.clone();
    pill.add_css_class("photo-pill");
    pill.set_halign(gtk::Align::Start);
    pill.set_valign(gtk::Align::Start);
    pill.set_margin_start(16);
    pill.set_margin_top(16);
    pill.set_visible(false);
    pill
}

fn members(state: &App, at: usize) -> Option<Vec<usize>> {
    let all = series(state, at)?;
    let here = all.iter().position(|index| *index == at)?;
    let start = here / MOST * MOST;
    Some(all[start..(start + MOST).min(all.len())].to_vec())
}

fn series(state: &App, at: usize) -> Option<Vec<usize>> {
    if state.loupe.group.plain.get() {
        return None;
    }

    let few = state.loupe.few.borrow();
    let mut chosen = if few.side_by_side { few.selection.clone() } else { Vec::new() };
    drop(few);
    chosen.sort_unstable();
    if chosen.len() >= 2 {
        return chosen.contains(&at).then_some(chosen);
    }

    let all: Vec<usize> = burst_run(state, at).filter(|index| in_reach(state, *index)).collect();
    (all.len() >= 2).then_some(all)
}

fn page_words(here: usize, total: usize) -> Option<String> {
    if total <= MOST {
        return None;
    }
    let start = here / MOST * MOST;
    Some(format!("Frames {}\u{2013}{} of {}", start + 1, (start + MOST).min(total), total))
}

pub(super) fn page(state: &App, forward: bool) -> bool {
    let Some(at) = state.loupe.at.get() else { return false };
    let Some(all) = series(state, at).filter(|all| all.len() > MOST && comparing(state)) else { return false };
    let Some(here) = all.iter().position(|index| *index == at) else { return false };
    let to = match forward {
        true => (here + MOST).min(all.len() - 1),
        false => here.saturating_sub(MOST),
    };
    if to / MOST != here / MOST {
        go_to(state, all[to]);
    }
    true
}

pub(super) fn build_pages(state: &App) -> gtk::Label {
    let pages = state.loupe.group.pages.clone();
    pages.add_css_class("loupe-caption");
    pages.add_css_class("numeric");
    pages.set_tooltip_text(Some("Previous and next page: Page Up and Page Down"));
    pages.set_visible(false);
    pages
}

pub(super) fn active(state: &App) -> bool {
    state.loupe.group.shown.borrow().is_some()
}

pub(super) fn wanted(state: &App) -> Vec<usize> {
    state.loupe.group.shown.borrow().as_ref().map_or_else(Vec::new, |(members, _)| members.clone())
}

pub(super) fn build_button(state: &App) -> gtk::ToggleButton {
    let button = state.loupe.group.button.clone();
    button.set_label("Compare");
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some("Compare the burst\u{2019}s frames side by side (C)"));
    button.set_visible(false);
    button.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |button| {
            if button.is_active() != comparing(&state) {
                toggle(&state);
            }
        }
    ));
    button
}

pub(super) fn comparing(state: &App) -> bool {
    state.loupe.group.comparing.get().is_some()
}

pub(super) fn toggle(state: &App) -> bool {
    let Some(at) = state.loupe.at.get() else { return false };
    let group = &state.loupe.group;
    if comparing(state) {
        group.comparing.set(None);
    } else {
        let Some(first) = series(state, at).and_then(|all| all.first().copied()) else { return false };
        group.comparing.set(Some(first));
        group.zoom.set(1.0);
        group.centre.set((0.5, 0.5));
    }

    show_loupe(state, at);
    true
}

pub(super) fn toggle_zoom(state: &App) {
    let group = &state.loupe.group;
    group.zoom.set(if group.zoom.get() > 1.0 { 1.0 } else { 3.0 });
    if group.zoom.get() == 1.0 {
        group.centre.set((0.5, 0.5));
    }
    show_view(state);
}

pub(super) fn reset(state: &App) {
    state.loupe.group.comparing.set(None);
    state.loupe.group.button.set_visible(false);
    state.loupe.group.shown.replace(None);
    state.loupe.group.grid.set_visible(false);
    state.loupe.group.pill.set_visible(false);
    state.loupe.group.pages.set_visible(false);
}

pub(super) fn refresh(state: &App) {
    let Some(at) = state.loupe.at.get() else { return };
    let group = &state.loupe.group;

    let all = series(state, at);
    if group.comparing.get().is_some_and(|first| all.as_ref().and_then(|all| all.first()) != Some(&first)) {
        group.comparing.set(None);
    }
    group.button.set_visible(all.is_some() && !choosing::at_end(state));
    group.button.set_active(comparing(state));
    match members(state, at).filter(|_| comparing(state)) {
        Some(members) => {
            let columns = columns(state, members.len(), aspect_of(state, members[0]));
            let fresh = group.shown.borrow().as_ref() != Some(&(members.clone(), columns));
            if fresh {
                lay_out(state, &members, columns);
                group.shown.replace(Some((members, columns)));
                paint(state);
            }
        }
        None => {
            group.shown.replace(None);
        }
    }
    let active = active(state);
    let words = series(state, at)
        .filter(|_| active)
        .and_then(|all| page_words(all.iter().position(|index| *index == at)?, all.len()));
    group.pages.set_visible(words.is_some());
    group.pages.set_text(words.as_deref().unwrap_or_default());
    group.grid.set_visible(active);
    if let Some(photo) = state.loupe.stage.child() {
        photo.set_visible(!active);
    }
    for side in [&state.loupe.previous, &state.loupe.next] {
        side.set_visible(!active && state.loupe.neighbours.get());
    }
    let common = mark(state);
    say(state, at, common);
    state.loupe.stage.queue_allocate();
}

fn aspect_of(state: &App, at: usize) -> f64 {
    let id = id_at(state, at);
    id.and_then(|id| state.grid.cards.borrow().get(&id).and_then(|photo| photo.aspect))
        .map_or(1.5, |aspect| aspect as f64)
}

fn columns(state: &App, count: usize, aspect: f64) -> usize {
    let (width, height) = (state.loupe.stage.width() as f64 - 32.0, state.loupe.stage.height() as f64 - 32.0);
    if width <= 0.0 || height <= 0.0 {
        return (count as f64).sqrt().ceil() as usize;
    }
    let gap = GAP as f64;
    let area = |columns: usize| {
        let rows = count.div_ceil(columns);
        let cell_w = (width - gap * (columns - 1) as f64) / columns as f64;
        let cell_h = (height - gap * (rows - 1) as f64) / rows as f64;
        let w = cell_w.min(cell_h * aspect);
        w * w / aspect
    };
    (1..=count).max_by(|a, b| area(*a).total_cmp(&area(*b))).unwrap_or(1)
}

fn lay_out(state: &App, members: &[usize], columns: usize) {
    let group = &state.loupe.group;
    while let Some(child) = group.grid.first_child() {
        group.grid.remove(&child);
    }
    let aspect = aspect_of(state, members[0]) as f32;

    let offset =
        series(state, members[0]).and_then(|all| all.iter().position(|index| *index == members[0])).unwrap_or(0);
    let mut frames = Vec::new();
    for (n, &at) in members.iter().enumerate() {
        let view = compare::view::View::default();
        view.set_view(group.zoom.get(), group.centre.get());
        let picture = gtk::Picture::for_paintable(&view);
        picture.set_content_fit(gtk::ContentFit::Fill);
        picture.set_can_shrink(true);
        let frame = gtk::Overlay::new();
        frame.set_child(Some(&picture));
        frame.set_overflow(gtk::Overflow::Hidden);
        let note = gtk::Label::new(None);
        let mark = gtk::Label::new(None);
        for (label, valign) in [(&note, gtk::Align::Start), (&mark, gtk::Align::End)] {
            label.add_css_class("card-badge");
            label.set_halign(gtk::Align::Start);
            label.set_valign(valign);
            label.set_can_target(false);
            frame.add_overlay(label);
        }

        let click = gtk::GestureClick::new();
        click.connect_pressed(glib::clone!(
            #[strong]
            state,
            move |_, presses, _, _| {
                if state.loupe.at.get() != Some(at) {
                    go_to(&state, at);
                }
                if presses == 2 && comparing(&state) {
                    toggle(&state);
                }
            }
        ));
        frame.add_controller(click);
        link_zoom(state, &picture, &view);
        let shaped = gtk::AspectFrame::new(0.5, 0.5, aspect, false);
        shaped.set_child(Some(&frame));
        shaped.set_hexpand(true);
        shaped.set_vexpand(true);
        group.grid.attach(&shaped, (n % columns) as i32, (n / columns) as i32, 1, 1);
        frames.push(Frame { at, n: offset + n + 1, frame, view, mark, note });
    }
    group.frames.replace(frames);
}

fn mark(state: &App) -> Option<String> {
    let at = state.loupe.at.get();
    let scale = state.libraries.scale.get();
    let cards = state.grid.cards.borrow();
    let frames = state.loupe.group.frames.borrow();
    let first_word = |at: usize| {
        id_at(state, at)
            .and_then(|id| cards.get(&id))
            .and_then(|photo| numa::io::notes::issues(photo, &scale).into_iter().next())
            .map(|issue| sentence(issue.split(" \u{b7} ").next().unwrap_or_default()))
    };
    let words: Vec<Option<String>> = frames.iter().map(|frame| first_word(frame.at)).collect();
    let common = words
        .first()
        .cloned()
        .flatten()
        .filter(|word| words.iter().all(|other| other.as_deref() == Some(word.as_str())));
    for (frame, word) in frames.iter().zip(words) {
        match Some(frame.at) == at {
            true => frame.frame.add_css_class("current"),
            false => frame.frame.remove_css_class("current"),
        }
        let Some(photo) = id_at(state, frame.at).and_then(|id| cards.get(&id)) else { continue };
        match photo.flag == Flag::Rejected {
            true => frame.frame.add_css_class("rejected"),
            false => frame.frame.remove_css_class("rejected"),
        }
        let mut marks = vec![frame.n.to_string()];
        match photo.flag {
            Flag::Picked => marks.push("\u{2691}".to_string()),
            Flag::Rejected => marks.push("\u{2715}".to_string()),
            Flag::None => {}
        }
        if photo.rating > 0 {
            marks.push(format!("\u{2605}{}", photo.rating));
        }
        frame.mark.set_text(&marks.join("\u{2002}"));

        let word = word.filter(|_| common.is_none());
        let word = word.or_else(|| {
            photo
                .best_of_burst
                .then(|| if photo.face_sharpness.is_some() { "Sharpest face" } else { "Sharpest" }.to_string())
        });
        frame.note.set_visible(word.is_some());
        frame.note.set_text(word.as_deref().unwrap_or_default());
    }
    common
}

fn say(state: &App, at: usize, common: Option<String>) {
    let pill = &state.loupe.group.pill;
    if active(state) {
        let count = state.loupe.group.frames.borrow().len();
        state.loupe.group.grid.set_margin_top(if common.is_some() { 56 } else { 16 });
        pill.set_visible(common.is_some());
        if let Some(word) = common {
            pill.set_text(&format!("{word} \u{b7} all {count}"));
            pill.set_tooltip_text(Some("Numa saw this in every frame of the burst"));
        }
        return;
    }
    let scale = state.libraries.scale.get();
    let mut said: Vec<String> = {
        let cards = state.grid.cards.borrow();
        id_at(state, at)
            .and_then(|id| cards.get(&id))
            .map(|photo| numa::io::notes::issues(photo, &scale))
            .unwrap_or_default()
    };
    said.extend(echo_note(state, at));
    let Some(first) = said.first() else {
        pill.set_visible(false);
        return;
    };
    let more = match said.len() {
        1 => String::new(),
        n => format!("  +{}", n - 1),
    };
    pill.set_text(&format!("{}{more}", sentence(first)));
    pill.set_tooltip_text(Some(&said.iter().map(|line| sentence(line)).collect::<Vec<_>>().join("\n")));
    pill.set_visible(true);
}

fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |first| first.to_uppercase().chain(chars).collect())
}

pub(super) fn paint(state: &App) {
    let textures = state.loupe.textures.borrow();
    for frame in state.loupe.group.frames.borrow().iter() {
        let texture = id_at(state, frame.at).and_then(|id| textures.get(&id).cloned());
        if frame.view.texture() != texture {
            frame.view.set_texture(texture);
        }
    }
}

fn show_view(state: &App) {
    let group = &state.loupe.group;
    for frame in group.frames.borrow().iter() {
        frame.view.set_view(group.zoom.get(), group.centre.get());
    }
}

fn link_zoom(state: &App, picture: &gtk::Picture, view: &compare::view::View) {
    let pane = |picture: &gtk::Picture| (picture.width() as f64, picture.height() as f64);
    let pointer: Rc<Cell<(f64, f64)>> = Rc::new(Cell::new((0.0, 0.0)));
    let follow = gtk::EventControllerMotion::new();
    follow.connect_motion(glib::clone!(
        #[strong]
        pointer,
        move |_, x, y| pointer.set((x, y))
    ));
    picture.add_controller(follow);
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.connect_scroll(glib::clone!(
        #[strong]
        state,
        #[weak]
        picture,
        #[weak]
        view,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, _, dy| {
            let Some(size) = view.size() else { return glib::Propagation::Stop };
            let group = &state.loupe.group;
            let zoom = (group.zoom.get() * ZOOM_PER_NOTCH.powf(-dy)).clamp(1.0, DEEPEST);
            let before = compare::span(size, pane(&picture), group.zoom.get());
            let after = compare::span(size, pane(&picture), zoom);
            let centre = compare::centre_about(group.centre.get(), pane(&picture), before, after, pointer.get());
            group.zoom.set(zoom);
            group.centre.set(compare::kept_centre(centre, pane(&picture), after));
            show_view(&state);
            glib::Propagation::Stop
        }
    ));
    picture.add_controller(wheel);
    let drag = gtk::GestureDrag::new();
    let from: Rc<Cell<(f64, f64)>> = Rc::new(Cell::new((0.5, 0.5)));
    drag.connect_drag_begin(glib::clone!(
        #[strong]
        state,
        #[strong]
        from,
        move |_, _, _| from.set(state.loupe.group.centre.get())
    ));
    drag.connect_drag_update(glib::clone!(
        #[strong]
        state,
        #[weak]
        picture,
        #[weak]
        view,
        move |_, dx, dy| {
            let group = &state.loupe.group;
            let Some(size) = view.size().filter(|_| group.zoom.get() > 1.0) else { return };
            let span = compare::span(size, pane(&picture), group.zoom.get());
            let (x, y) = from.get();
            group.centre.set(compare::kept_centre((x - dx / span.0, y - dy / span.1), pane(&picture), span));
            show_view(&state);
        }
    ));
    picture.add_controller(drag);
}

#[cfg(test)]
mod tests {
    use super::{page_words, sentence};

    #[test]
    fn a_long_burst_says_which_page() {
        assert_eq!(page_words(0, 12), None);
        assert_eq!(page_words(18, 38).as_deref(), Some("Frames 13\u{2013}24 of 38"));
        assert_eq!(page_words(37, 38).as_deref(), Some("Frames 37\u{2013}38 of 38"));
    }

    #[test]
    fn a_note_starts_a_sentence() {
        assert_eq!(sentence("soft · slow shutter"), "Soft · slow shutter");
        assert_eq!(sentence("eyes closed?"), "Eyes closed?");
        assert_eq!(sentence(""), "");
    }
}
