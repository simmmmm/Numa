use super::*;

const HEIGHT: f32 = 64.0;
const SHORTEST: f32 = 36.0;
const TALLEST: f32 = 200.0;
const HEIGHT_SETTING: &str = "filmstrip-height";

pub(super) fn build_filmstrip(state: &App) {
    let timed = std::time::Instant::now();

    let (lazy, aspects): (Vec<LazyThumb>, Vec<f32>) = {
        let grid = state.grid.lazy.borrow();
        grid.iter()
            .enumerate()
            .map(|(index, card)| {
                let aspect = state.grid.wall.aspect(index).unwrap_or(justified::UNKNOWN_ASPECT).clamp(0.5, 2.5);
                (LazyThumb::new(card.id, card.path.clone(), card.mtime, card.edited, GRID_THUMB_EDGE), aspect)
            })
            .unzip()
    };
    let ids: Vec<String> = lazy.iter().map(|card| card.id.to_string()).collect();
    *state.filmstrip.lazy.borrow_mut() = lazy;
    *state.filmstrip.aspects.borrow_mut() = aspects;
    let model = &state.filmstrip.model;
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    model.splice(0, model.n_items(), &ids);
    show_strip(state, state.masks.toolbar.bin.is_visible());
    if timing() {
        eprintln!("x-data: build_filmstrip {} frames in {:?}", ids.len(), timed.elapsed());
    }
}

pub(super) fn show_strip(state: &App, masked: bool) {
    state.filmstrip.scroller.set_visible(!masked && state.filmstrip.model.n_items() > 1);
}

pub(super) fn install_filmstrip(state: &App) {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(glib::clone!(
        #[strong]
        state,
        move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            item.set_activatable(false);
            item.set_selectable(false);

            item.set_focusable(false);
            item.set_child(Some(&make_frame(&state)));
        }
    ));
    factory.connect_bind(glib::clone!(
        #[strong]
        state,
        move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let (Some(frame), index) = (item.child().and_downcast::<gtk::Button>(), item.position() as usize) else {
                return;
            };
            bind_frame(&state, &frame, index);
            state.filmstrip.live.borrow_mut().insert(index, frame);

            schedule_thumbnails(&state);
        }
    ));
    factory.connect_unbind(glib::clone!(
        #[strong]
        state,
        move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let Some(frame) = item.child().and_downcast::<gtk::Button>() else { return };
            let mut live = state.filmstrip.live.borrow_mut();
            live.retain(|_, bound| *bound != frame);
        }
    ));
    let strip = &state.filmstrip.strip;

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        state,
        move |_, key, _, _| {
            if state.stack.visible_child_name().as_deref() != Some("editor") {
                return glib::Propagation::Proceed;
            }
            match key {
                gtk::gdk::Key::Left | gtk::gdk::Key::Page_Up => step_photo(&state, false),
                gtk::gdk::Key::Right | gtk::gdk::Key::Page_Down => step_photo(&state, true),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    ));
    strip.add_controller(keys);
    strip.set_factory(Some(&factory));
    strip.set_model(Some(&gtk::NoSelection::new(Some(state.filmstrip.model.clone()))));
    strip.set_orientation(gtk::Orientation::Horizontal);
    strip.add_css_class("filmstrip-frames");
}

fn make_frame(state: &App) -> gtk::Button {
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_overflow(gtk::Overflow::Hidden);

    let stacked = gtk::Overlay::new();
    stacked.set_child(Some(&picture));
    let mark = edited_mark();
    mark.set_halign(gtk::Align::End);
    mark.set_valign(gtk::Align::End);
    stacked.add_overlay(&mark);
    let badge = gtk::Label::new(None);
    badge.add_css_class("strip-badge");
    badge.set_halign(gtk::Align::Start);
    badge.set_valign(gtk::Align::End);
    stacked.add_overlay(&badge);

    let hint = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    hint.add_css_class("strip-badge");
    hint.set_halign(gtk::Align::Start);
    hint.set_valign(gtk::Align::End);
    let sign = gtk::Image::from_icon_name("numa-burst-symbolic");
    sign.set_pixel_size(12);
    hint.append(&sign);
    let count = gtk::Label::new(None);
    count.set_ellipsize(gtk::pango::EllipsizeMode::End);
    hint.append(&count);
    stacked.add_overlay(&hint);

    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.append(&stacked);
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("strip-current");
    bar.set_halign(gtk::Align::Center);
    column.append(&bar);

    let frame = gtk::Button::new();

    frame.set_focus_on_click(false);
    frame.set_child(Some(&column));
    frame.add_css_class("filmstrip-frame");
    frame.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |frame| {
            let Ok(id) = frame.widget_name().parse::<i64>() else { return };
            state.filmstrip.clicked.set(true);

            if state.loupe.reveal.reveals_child() && state.stack.visible_child_name().as_deref() == Some("library") {
                let at = state.grid.lazy.borrow().iter().position(|card| card.id == id);

                if let Some(at) = at {
                    go_to(&state, at);
                }
            } else {
                open_photo(&state, id);
            }
        }
    ));
    frame
}

fn bind_frame(state: &App, frame: &gtk::Button, index: usize) {
    let Some(stacked) = frame.child().and_then(|column| column.first_child()).and_downcast::<gtk::Overlay>() else {
        return;
    };
    let Some(picture) = stacked.child().and_downcast::<gtk::Picture>() else { return };
    let Some(mark) = picture.next_sibling() else { return };
    let Some(badge) = mark.next_sibling().and_downcast::<gtk::Label>() else { return };
    let Some(hint) = badge.next_sibling().and_downcast::<gtk::Box>() else { return };
    let lazy = state.filmstrip.lazy.borrow();
    let Some(thumb) = lazy.get(index) else { return };
    let aspect = state.filmstrip.aspects.borrow().get(index).copied().unwrap_or(justified::UNKNOWN_ASPECT);
    let height = state.filmstrip.height.get();
    picture.set_size_request((height * aspect).round() as i32, height as i32);
    picture.set_paintable(thumb.texture.as_ref());

    let cards = state.grid.cards.borrow();
    let marks =
        cards.get(&thumb.id).map_or((0, Flag::None, thumb.edited), |photo| (photo.rating, photo.flag, photo.edited));
    let (rating, flag, edited) = marks;
    mark.set_visible(edited);

    picture.set_opacity(if flag == Flag::Rejected { 0.35 } else { 1.0 });
    badge.set_markup(&signals::markup(&strip_badge_text(rating, flag)));
    badge.set_visible(!badge.text().is_empty());
    match flag == Flag::Rejected {
        true => badge.add_css_class("rejected"),
        false => badge.remove_css_class("rejected"),
    }

    drop(cards);
    group_burst(state, frame, &hint, index);

    frame.set_tooltip_text(thumb.path.file_name().and_then(|name| name.to_str()));
    frame.set_widget_name(&thumb.id.to_string());
    match state.filmstrip.current.get() == Some(thumb.id) {
        true => frame.add_css_class("current"),
        false => frame.remove_css_class("current"),
    }
}

fn burst_at(state: &App, index: usize) -> Option<(i64, i64)> {
    let id = state.filmstrip.lazy.borrow().get(index)?.id;
    let burst = state.grid.cards.borrow().get(&id)?.burst?;
    Some((numa::io::catalog::library_of(id), burst))
}

fn group_burst(state: &App, frame: &gtk::Button, hint: &gtk::Box, index: usize) {
    let burst = burst_at(state, index);
    let same = |other: usize| burst.is_some() && burst_at(state, other) == burst;
    let (left, right) = (index > 0 && same(index - 1), same(index + 1));
    for (class, on) in [("joined-left", left), ("joined-right", right), ("burst", left || right)] {
        match on {
            true => frame.add_css_class(class),
            false => frame.remove_css_class(class),
        }
    }
    hint.set_visible(right && !left);
    if !hint.is_visible() {
        return;
    }
    let run: Vec<usize> = (index..).take_while(|at| *at == index || same(*at)).collect();
    let picked = {
        let lazy = state.filmstrip.lazy.borrow();
        let cards = state.grid.cards.borrow();
        run.iter()
            .filter(|at| {
                lazy.get(**at).and_then(|thumb| cards.get(&thumb.id)).is_some_and(|photo| photo.flag == Flag::Picked)
            })
            .count()
    };
    let Some(count) = hint.last_child().and_downcast::<gtk::Label>() else { return };
    count.set_text(&match picked {
        0 => run.len().to_string(),
        n => format!("{n} of {} picked", run.len()),
    });
    hint.set_tooltip_text(Some(&format!("A burst of {}: pick the frames to keep", run.len())));
}

pub(super) fn rebind_frame(state: &App, index: usize) {
    let frame = state.filmstrip.live.borrow().get(&index).cloned();
    if let Some(frame) = frame {
        bind_frame(state, &frame, index);
    }
}

pub(super) fn rebind_frames(state: &App) {
    let live: Vec<(usize, gtk::Button)> =
        state.filmstrip.live.borrow().iter().map(|(index, frame)| (*index, frame.clone())).collect();
    for (index, frame) in live {
        bind_frame(state, &frame, index);
    }
}

thread_local! {

    static HOME: RefCell<Option<(gtk::Box, Option<gtk::Widget>)>> = const { RefCell::new(None) };
}

pub(super) fn into_loupe(state: &App) {
    startup::ensure_editor_page(state);
    let scroller = &state.filmstrip.scroller;
    let slot = &state.loupe.band.slot;
    if scroller.parent().as_ref() != Some(slot.upcast_ref()) {
        if let Some(home) = scroller.parent().and_downcast::<gtk::Box>() {
            HOME.with(|kept| kept.replace(Some((home.clone(), scroller.prev_sibling()))));
            home.remove(scroller);
        }
        slot.append(scroller);
        build_filmstrip(state);
    }
    if let Some(id) = state.loupe.at.get().and_then(|at| state.grid.lazy.borrow().get(at).map(|card| card.id)) {
        mark_filmstrip(state, id);
    }
}

pub(super) fn back_home(state: &App) {
    let scroller = &state.filmstrip.scroller;
    let Some((home, after)) = HOME.with(|kept| kept.borrow().clone()) else { return };
    if scroller.parent().as_ref() == Some(home.upcast_ref()) {
        return;
    }
    if let Some(parent) = scroller.parent().and_downcast::<gtk::Box>() {
        parent.remove(scroller);
    }
    home.insert_child_after(scroller, after.as_ref());
}

const STRIP_MARGIN: f64 = 12.0;

pub(super) fn mark_filmstrip(state: &App, current: i64) {
    let clicked = state.filmstrip.clicked.replace(false);
    state.filmstrip.current.set(Some(current));
    rebind_frames(state);
    let Some(index) = state.filmstrip.lazy.borrow().iter().position(|card| card.id == current) else { return };
    check_after_step(state, index, clicked);

    let state = state.clone();
    let frames_waited = Cell::new(0);
    state.filmstrip.strip.clone().add_tick_callback(move |strip, _| {

        if state.filmstrip.current.get() != Some(current) {
            return glib::ControlFlow::Break;
        }
        frames_waited.set(frames_waited.get() + 1);
        let frame = state.filmstrip.live.borrow().get(&index).cloned().filter(|frame| frame.width() > 0);
        let Some(frame) = frame else {
            strip.scroll_to(index as u32, gtk::ListScrollFlags::NONE, None);

            return match frames_waited.get() < 30 {
                true => glib::ControlFlow::Continue,
                false => glib::ControlFlow::Break,
            };
        };

        if let Some(earlier) = GLIDE.with(|glide| glide.borrow_mut().take()) {
            earlier.pause();
        }
        let Some(bounds) = frame.compute_bounds(strip) else { return glib::ControlFlow::Break };
        let (x, width, page) =
            (bounds.x() as f64, bounds.width() as f64, state.filmstrip.scroller.hadjustment().page_size());

        let to = match clicked {
            true if x >= 0.0 && x + width <= page => return glib::ControlFlow::Break,
            true if x < 0.0 => STRIP_MARGIN,
            true => page - width - STRIP_MARGIN,
            false => (page - width) / 2.0,
        };
        glide_frame(&state, index, x, to);
        glib::ControlFlow::Break
    });
}

thread_local! {

    static GLIDE: RefCell<Option<adw::TimedAnimation>> = const { RefCell::new(None) };
}

fn glide_frame(state: &App, index: usize, from: f64, to: f64) {
    let strip = state.filmstrip.strip.clone();
    let target = adw::CallbackAnimationTarget::new(glib::clone!(
        #[strong]
        state,
        move |progress| {
            let Some((x, _)) = frame_place(&state, index) else { return };
            let want = from + (to - from) * progress;
            let adjustment = state.filmstrip.scroller.hadjustment();
            let reach = (adjustment.upper() - adjustment.page_size()).max(0.0);
            adjustment.set_value((adjustment.value() + x - want).clamp(0.0, reach));
        }
    ));
    let animation = adw::TimedAnimation::new(&strip, 0.0, 1.0, 200, target);
    animation.set_easing(adw::Easing::EaseOutCubic);
    if let Some(earlier) = GLIDE.with(|glide| glide.replace(Some(animation.clone()))) {
        earlier.pause();
    }
    animation.play();
}

fn strip_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NUMA_STRIP_CHECK").is_some())
}

thread_local! {
    static CHECK: Cell<(u64, f64, i64)> = const { Cell::new((0, 0.0, 0)) };
}

fn check_after_step(state: &App, index: usize, clicked: bool) {
    if !strip_check() {
        return;
    }
    let adjustment = state.filmstrip.scroller.hadjustment();
    let (step, _, _) = CHECK.with(Cell::get);
    let step = step + 1;
    let before = adjustment.value();

    let start = frame_place(state, index).map(|(x, _)| x);
    let now = glib::monotonic_time();
    CHECK.with(|check| check.set((step, before, now)));
    if step == 1 {
        let watched = state.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
            let (_, last, at) = CHECK.with(Cell::get);
            let adjustment = watched.filmstrip.scroller.hadjustment();
            let value = adjustment.value();
            if glib::monotonic_time() - at > 600_000 && (value - last).abs() > 0.5 {
                let current = watched.filmstrip.current.get();
                let index = watched.filmstrip.lazy.borrow().iter().position(|card| Some(card.id) == current);
                let place = index.and_then(|index| frame_place(&watched, index));
                eprintln!("strip-drift from={last:.1} to={value:.1} upper={:.1} place={place:?}", adjustment.upper());
                CHECK.with(|check| check.set((check.get().0, value, check.get().2)));
            }
            glib::ControlFlow::Continue
        });
    }

    let lurch = Rc::new(Cell::new(0.0_f64));
    let last = Cell::new(start);
    let watched = lurch.clone();
    state.filmstrip.strip.add_tick_callback(glib::clone!(
        #[strong]
        state,
        move |_, _| {
            if let Some((x, _)) = frame_place(&state, index) {
                if let Some(was) = last.get() {
                    watched.set(watched.get().max((x - was).abs()));
                }
                last.set(Some(x));
            }
            match glib::monotonic_time() - now < 450_000 {
                true => glib::ControlFlow::Continue,
                false => glib::ControlFlow::Break,
            }
        }
    ));

    let late = state.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
        let page = late.filmstrip.scroller.hadjustment().page_size();
        let place = frame_place(&late, index);
        let inside = place.is_some_and(|(x, w)| x >= -0.5 && x + w <= page + 0.5);
        eprintln!(
            "strip-late step={step} index={index} current={} inside={inside}",
            late.filmstrip.current.get() == late.filmstrip.lazy.borrow().get(index).map(|card| card.id)
        );
    });
    let state = state.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(450), move || {
        let adjustment = state.filmstrip.scroller.hadjustment();
        let after = adjustment.value();
        let page = adjustment.page_size();
        let place = frame_place(&state, index);
        let (x, w) = place.unwrap_or((f64::NAN, f64::NAN));
        let inside = place.is_some_and(|(x, w)| x >= -0.5 && x + w <= page + 0.5);

        let height = state.filmstrip.height.get();
        let aspects = state.filmstrip.aspects.borrow();
        let live: Vec<(usize, gtk::Button)> =
            state.filmstrip.live.borrow().iter().map(|(i, f)| (*i, f.clone())).collect();
        let off: Vec<String> = live
            .iter()
            .filter(|(_, frame)| frame.is_mapped())
            .filter_map(|(i, frame)| {
                let want = (height * aspects.get(*i).copied().unwrap_or(justified::UNKNOWN_ASPECT)).round() as i32;
                let got = frame.width();
                (got != want).then(|| format!("{i}:{got}/{want}"))
            })
            .collect();
        CHECK.with(|check| check.set((check.get().0, after, check.get().2)));
        eprintln!(
            "strip-check step={step} index={index} clicked={clicked} before={before:.1} after={after:.1} moved={:.1} page={page:.1} upper={:.1} x={x:.1} w={w:.1} inside={inside} lurch={:.1} off={}",
            start.map_or(f64::NAN, |start| (x - start).abs()),
            adjustment.upper(),
            lurch.get(),
            off.join(",")
        );
    });
}

fn frame_place(state: &App, index: usize) -> Option<(f64, f64)> {
    let strip = &state.filmstrip.strip;
    let frame = state.filmstrip.live.borrow().get(&index).cloned()?;
    if !frame.is_mapped() {
        return None;
    }
    let bounds = frame.compute_bounds(strip)?;
    Some((bounds.x() as f64, bounds.width() as f64))
}

#[derive(Clone)]
pub(super) struct State {

    pub(super) strip: gtk::ListView,

    pub(super) model: gtk::StringList,
    pub(super) scroller: gtk::ScrolledWindow,
    pub(super) lazy: Rc<RefCell<Vec<LazyThumb>>>,

    pub(super) aspects: Rc<RefCell<Vec<f32>>>,

    pub(super) live: Rc<RefCell<std::collections::BTreeMap<usize, gtk::Button>>>,

    pub(super) current: Rc<Cell<Option<i64>>>,

    pub(super) height: Rc<Cell<f32>>,

    clicked: Rc<Cell<bool>>,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            strip: gtk::ListView::new(None::<gtk::NoSelection>, None::<gtk::ListItemFactory>),
            model: gtk::StringList::new(&[]),
            scroller: gtk::ScrolledWindow::new(),
            lazy: Rc::new(RefCell::new(Vec::new())),
            aspects: Rc::default(),
            live: Rc::default(),
            current: Rc::default(),
            height: Rc::new(Cell::new(HEIGHT)),
            clicked: Rc::default(),
        }
    }
}

pub(super) fn install_strip_resize(state: &App, handle: &gtk::Widget) {
    if let Some(saved) = state.catalog.setting(HEIGHT_SETTING).and_then(|value| value.parse::<f32>().ok()) {
        state.filmstrip.height.set(saved.clamp(SHORTEST, TALLEST));
    }
    handle.set_cursor_from_name(Some("ns-resize"));
    let drag = gtk::GestureDrag::new();

    let start = Rc::new(Cell::new((HEIGHT, 0.0_f32)));
    let window_y = |gesture: &gtk::GestureDrag, y: f64| -> Option<f32> {
        let widget = gesture.widget()?;
        let root = widget.root()?;
        widget.compute_point(&root, &gtk::graphene::Point::new(0.0, y as f32)).map(|point| point.y())
    };
    drag.connect_drag_begin(glib::clone!(
        #[strong]
        state,
        #[strong]
        start,
        move |gesture, _, y| {
            if let Some(at) = window_y(gesture, y) {
                start.set((state.filmstrip.height.get(), at));
            }
        }
    ));
    drag.connect_drag_update(glib::clone!(
        #[strong]
        state,
        #[strong]
        start,
        move |gesture, _, _| {
            let Some((_, y)) = gesture.point(None) else { return };
            let Some(at) = window_y(gesture, y) else { return };
            let (from, began) = start.get();
            let height = (from + began - at).clamp(SHORTEST, TALLEST).round();
            if height == state.filmstrip.height.get() {
                return;
            }
            state.filmstrip.height.set(height);

            let live: Vec<(usize, gtk::Button)> =
                state.filmstrip.live.borrow().iter().map(|(index, frame)| (*index, frame.clone())).collect();
            for (index, frame) in live {
                bind_frame(&state, &frame, index);
            }
        }
    ));
    drag.connect_drag_end(glib::clone!(
        #[strong]
        state,
        move |_, _, _| {
            let _ = state.catalog.set_setting(HEIGHT_SETTING, &state.filmstrip.height.get().to_string());
        }
    ));
    handle.add_controller(drag);
}
