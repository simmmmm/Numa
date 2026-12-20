use super::*;
use std::time::{Duration, Instant};

struct Waiting {
    what: &'static str,
    at: Instant,
    cpu: f32,

    planned: u64,
    sharp: bool,
    first: bool,
}

thread_local! {
    static WAITING: RefCell<Vec<Waiting>> = const { RefCell::new(Vec::new()) };

    static LOUPE: Cell<Option<(Instant, f32, bool)>> = const { Cell::new(None) };
}

pub(super) fn before(fix: &str) -> bool {
    static ASKED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    ASKED
        .get_or_init(|| std::env::var("NUMA_FEEL_BEFORE").ok().filter(|_| timing()))
        .as_deref()
        .is_some_and(|asked| asked == "1" || asked == fix)
}

fn thread_ms() -> f64 {
    let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };

    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut at) };
    at.tv_sec as f64 * 1000.0 + at.tv_nsec as f64 * 1e-6
}

fn say(what: &str, stage: &str, at: Instant, cpu: f32) {
    eprintln!("FEEL {what} {stage} {:.1} ms, cpu {:.0} ms", at.elapsed().as_secs_f64() * 1000.0, raw::cpu_ms() - cpu);
}

fn once_painted(widget: &impl IsA<gtk::Widget>, then: impl FnOnce() + 'static) {
    let Some(clock) = widget.as_ref().frame_clock() else { return };
    let id = Rc::new(Cell::new(None::<glib::SignalHandlerId>));
    let (handle, then) = (id.clone(), Cell::new(Some(then)));
    id.set(Some(clock.connect_after_paint(move |clock| {
        if let Some(id) = handle.take() {
            clock.disconnect(id);
        }
        if let Some(then) = then.take() {
            then();
        }
    })));
}

pub(super) fn input(state: &App, what: &'static str, sharp: bool) {
    if !timing() {
        return;
    }
    let planned = state.render.planned.get();
    WAITING.with_borrow_mut(|waiting| {
        waiting.push(Waiting { what, at: Instant::now(), cpu: raw::cpu_ms(), planned, sharp, first: false });
    });
}

pub(super) fn presented(state: &App, serial: u64, drafting: bool) {
    if !timing() || WAITING.with_borrow(Vec::is_empty) {
        return;
    }
    once_painted(&state.canvas, move || {
        WAITING.with_borrow_mut(|waiting| {
            waiting.retain_mut(|one| {
                if one.planned >= serial {
                    return true;
                }
                if !one.first {
                    one.first = true;
                    say(one.what, "first", one.at, one.cpu);
                }
                if one.sharp && !drafting {
                    say(one.what, "sharp", one.at, one.cpu);
                }
                one.sharp && drafting
            });
        });
    });
}

pub(super) fn ui(widget: &impl IsA<gtk::Widget>, what: &'static str) {
    if !timing() {
        return;
    }
    let (at, cpu) = (Instant::now(), raw::cpu_ms());
    once_painted(widget, move || say(what, "ui", at, cpu));
}

pub(super) fn loupe_asked() {
    if timing() {
        LOUPE.set(Some((Instant::now(), raw::cpu_ms(), false)));
    }
}

pub(super) fn loupe_has(picture: &gtk::Picture, edge: i32) {
    let Some((at, cpu, said)) = LOUPE.get().filter(|_| timing()) else { return };
    let sharp = edge > GRID_THUMB_EDGE as i32;
    eprintln!("timing: the loupe's picture is {edge} pixels");
    LOUPE.set((!sharp).then_some((at, cpu, true)));
    once_painted(picture, move || {
        if !said {
            say("loupe", "first", at, cpu);
        }
        if sharp {
            say("loupe", "sharp", at, cpu);
        }
    });
}

pub(super) fn watch_frames(clock: &gtk::gdk::FrameClock) {
    let laps = Rc::new(RefCell::new(Vec::<(&'static str, Instant)>::new()));
    let lap = |what: &'static str| {
        let laps = laps.clone();
        move |_: &gtk::gdk::FrameClock| laps.borrow_mut().push((what, Instant::now()))
    };
    let busy = Rc::new(Cell::new(0.0));
    clock.connect_before_paint(glib::clone!(
        #[strong]
        busy,
        move |_| busy.set(thread_ms())
    ));
    clock.connect_before_paint(lap("before-paint"));
    clock.connect_update(lap("update"));
    clock.connect_layout(lap("layout"));
    clock.connect_paint(lap("paint"));
    clock.connect_after_paint(move |_| {
        let (laps, now) = (laps.take(), Instant::now());
        let Some(&(_, began)) = laps.first() else { return };
        if now - began < Duration::from_millis(12) {
            return;
        }
        let parts: Vec<String> = laps
            .windows(2)
            .map(|lap| format!("{} {:.1}", lap[1].0, (lap[1].1 - lap[0].1).as_secs_f64() * 1000.0))
            .collect();
        eprintln!(
            "timing: frame {:.1} ms, {:.1} of it this thread at work: {}",
            (now - began).as_secs_f64() * 1000.0,
            thread_ms() - busy.get(),
            parts.join(", ")
        );
    });
}

type Act = (Option<&'static str>, Box<dyn Fn(&App)>);

pub(super) fn drive(state: &App) {
    let Ok(scenario) = std::env::var("NUMA_FEEL") else { return };
    let (name, count) =
        scenario.split_once(':').map_or((scenario.as_str(), 5), |(name, n)| (name, n.parse().unwrap_or(5)));
    let both_ways = |there: fn(&App), back: fn(&App)| -> Vec<Act> {
        let acts = |act: fn(&App)| (0..count).map(move |_| (None, Box::new(act) as Box<dyn Fn(&App)>));
        acts(there).chain(acts(back)).collect()
    };
    let turns = |on: (&'static str, fn(&App)), off: (&'static str, fn(&App))| -> Vec<Act> {
        (0..count * 2)
            .map(|turn| if turn % 2 == 0 { on } else { off })
            .map(|(what, act)| (Some(what), Box::new(act) as Box<dyn Fn(&App)>))
            .collect()
    };
    if name == "glass" {
        let state = state.clone();
        glib::timeout_add_local_once(Duration::from_secs(count as u64), move || glass(&state));
        return;
    }
    let (in_editor, mut acts): (bool, Vec<Act>) = match name {
        "step" => (true, both_ways(|state| step_photo(state, true), |state| step_photo(state, false))),
        "loupe" => {
            let mut acts: Vec<Act> = vec![(None, Box::new(|state| show_loupe(state, 0)))];
            acts.extend(both_ways(|state| step_loupe(state, true), |state| step_loupe(state, false)));
            (false, acts)
        }
        "mask" => {
            let mut acts: Vec<Act> = vec![(Some("mask-add"), Box::new(|state| add_mask_now(state, MaskKind::Radial)))];
            acts.extend(turns(
                ("mask-off", |state| select_mask_now(state, None)),
                ("mask-on", |state| select_mask_now(state, Some(0))),
            ));
            (true, acts)
        }
        "crop" => (
            true,
            turns(
                ("crop-on", |state| show_panel_tab(state, "crop")),
                ("crop-off", |state| show_panel_tab(state, "light")),
            ),
        ),
        "drag" => (true, vec![(None, Box::new(move |state| drag(state, count)))]),

        "spot" | "clone" | "remove" => {
            let (tool, what) = match name {
                "spot" => (RetouchTool::Heal, "spot-heal"),
                "clone" => (RetouchTool::Clone, "spot-clone"),
                _ => (RetouchTool::Remove, "spot-remove"),
            };
            let acts = (0..count).map(|at| {
                let act = move |state: &App| {
                    state.retouch.tool.set(Some(tool));
                    place_spot(state, 0.15 + 0.07 * at as f32, 0.3 + 0.04 * at as f32);
                };
                (Some(what), Box::new(act) as Box<dyn Fn(&App)>)
            });

            let tab: Act = (None, Box::new(|state| show_panel_tab(state, "retouch")));
            (true, std::iter::once(tab).chain(acts).collect())
        }
        "scroll" => {

            let step = if scenario.contains(':') { count as f64 } else { 80.0 };
            (
                false,
                (0..3)
                    .map(|pass| (None, Box::new(move |state: &App| scroll(state, pass, step)) as Box<dyn Fn(&App)>))
                    .collect(),
            )
        }
        _ => (false, Vec::new()),
    };
    acts.reverse();

    let rest = std::env::var("NUMA_FEEL_QUIET").ok().and_then(|ms| ms.parse::<u32>().ok()).unwrap_or(400) / 100;
    let (quiet, waited) = (Cell::new(0u32), Cell::new(0u32));
    let state = state.clone();
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let ready = match in_editor {
            true => state.open.borrow().is_some(),
            false => state.grid.wall.visible().is_some() && state.grid.wall.is_mapped(),
        };
        let busy = state.render.in_flight.get()
            || state.render.coming.borrow().is_some()
            || state.render.loading_full.get()
            || thumbnail::progress().is_some()
            || SCROLLING.get()
            || LOUPE.get().is_some()
            || !WAITING.with_borrow(Vec::is_empty);
        waited.set(waited.get() + 1);
        quiet.set(if ready && !busy { quiet.get() + 1 } else { 0 });
        if !ready || (quiet.get() < rest && waited.get() < rest + 50) || SCROLLING.get() {
            return glib::ControlFlow::Continue;
        }
        quiet.set(0);
        waited.set(0);
        WAITING.with_borrow_mut(Vec::clear);
        LOUPE.set(None);
        let Some((what, act)) = acts.pop() else {
            eprintln!("FEEL done");
            std::process::exit(0);
        };
        if let Some(what) = what {
            input(&state, what, true);
            ui(&state.stack, what);
        }
        act(&state);
        glib::ControlFlow::Continue
    });
}

thread_local! {

    static SCROLLING: Cell<bool> = const { Cell::new(false) };
}

fn drag(state: &App, ticks: usize) {
    let Some(clock) = state.canvas.frame_clock() else { return };
    SCROLLING.set(true);
    clock.begin_updating();
    let (done, id) = (Cell::new(0usize), Rc::new(Cell::new(None::<glib::SignalHandlerId>)));
    let (handle, state) = (id.clone(), state.clone());
    id.set(Some(clock.connect_flush_events(move |clock| {
        done.set(done.get() + 1);
        input(&state, "tick", false);
        state.sliders.tone.exposure.set_value((done.get() % 20) as f64 * 0.1 - 1.0);
        if done.get() < ticks {

            clock.request_phase(gtk::gdk::FrameClockPhase::FLUSH_EVENTS);
            return;
        }
        clock.end_updating();
        if let Some(id) = handle.take() {
            clock.disconnect(id);
        }
        SCROLLING.set(false);
    })));
    clock.request_phase(gtk::gdk::FrameClockPhase::FLUSH_EVENTS);
}

fn scroll(state: &App, pass: u32, step: f64) {
    let Some(clock) = state.grid.scroller.frame_clock() else { return };
    let adjustment = state.grid.scroller.vadjustment();
    let what = ["scroll-down", "scroll-up", "scroll-down-again"][pass as usize % 3];
    let down = pass.is_multiple_of(2);
    let (gaps, work) = (RefCell::new(Vec::<f64>::new()), Rc::new(RefCell::new(Vec::<f64>::new())));
    let busy = Rc::new(RefCell::new(Vec::<f64>::new()));
    let began = Rc::new(Cell::new(None::<(Instant, f64)>));
    let before = clock.connect_before_paint(glib::clone!(
        #[strong]
        began,
        move |_| began.set(Some((Instant::now(), thread_ms())))
    ));
    let after = clock.connect_after_paint(glib::clone!(
        #[strong]
        work,
        #[strong]
        busy,
        move |_| {
            let Some((began, cpu)) = began.take() else { return };
            work.borrow_mut().push(began.elapsed().as_secs_f64() * 1000.0);
            busy.borrow_mut().push(thread_ms() - cpu);
        }
    ));
    let (previous, cpu, handlers) = (Cell::new(None::<i64>), raw::cpu_ms(), Cell::new(Some((before, after))));
    SCROLLING.set(true);
    state.grid.scroller.add_tick_callback(move |_, clock| {
        let now = clock.frame_time();
        gaps.borrow_mut().extend(previous.replace(Some(now)).map(|previous| (now - previous) as f64 / 1000.0));
        let end = (adjustment.upper() - adjustment.page_size()).max(0.0);
        let to = (adjustment.value() + if down { step } else { -step }).clamp(0.0, end);
        adjustment.set_value(to);
        if gaps.borrow().len() < 300 && to > 0.0 && to < end {
            return glib::ControlFlow::Continue;
        }
        if let Some((before, after)) = handlers.take() {
            clock.disconnect(before);
            clock.disconnect(after);
        }
        let list = |values: &[f64]| values.iter().map(|value| format!("{value:.1}")).collect::<Vec<_>>().join(" ");
        eprintln!("FEELS {what} gap {}", list(&gaps.borrow()));
        eprintln!("FEELS {what} work {}", list(&work.borrow()));
        eprintln!("FEELS {what} busy {}", list(&busy.borrow()));
        eprintln!("FEEL {what} cpu {:.0} ms, cpu {:.0} ms", raw::cpu_ms() - cpu, raw::cpu_ms() - cpu);
        SCROLLING.set(false);
        glib::ControlFlow::Break
    });
}

fn glass(state: &App) {
    let Some(glass) = state.libraries.side.split.sidebar() else { return };
    let Some(clock) = glass.frame_clock() else { return };
    let (work, began) = (Rc::new(RefCell::new(Vec::<f64>::new())), Rc::new(Cell::new(None::<Instant>)));
    clock.connect_before_paint(glib::clone!(
        #[strong]
        began,
        move |_| began.set(Some(Instant::now()))
    ));
    clock.connect_after_paint(glib::clone!(
        #[strong]
        work,
        move |_| {
            if let Some(began) = began.take() {
                work.borrow_mut().push(began.elapsed().as_secs_f64() * 1000.0);
            }
        }
    ));

    let page = state.libraries.today.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>();
    let (gaps, last) = (RefCell::new(Vec::<f64>::new()), Cell::new(None::<i64>));
    glass.add_tick_callback(move |glass, clock| {
        let now = clock.frame_time();
        gaps.borrow_mut().extend(last.replace(Some(now)).map(|last| (now - last) as f64 / 1000.0));
        if let Some(page) = &page {
            let at = page.vadjustment();
            at.set_value(if at.value() > 0.0 { 0.0 } else { 2.0 });
        }
        glass.queue_draw();
        let mut done = work.borrow().clone();
        if done.len() < 300 {
            return glib::ControlFlow::Continue;
        }
        done.sort_by(f64::total_cmp);
        let mut gaps = gaps.borrow().clone();
        gaps.sort_by(f64::total_cmp);
        eprintln!(
            "FEELS glass work median {:.1} ms, p95 {:.1} ms, max {:.1} ms; gap median {:.1} ms, p95 {:.1} ms",
            done[done.len() / 2],
            done[done.len() * 19 / 20],
            done[done.len() - 1],
            gaps[gaps.len() / 2],
            gaps[gaps.len() * 19 / 20]
        );
        std::process::exit(0);
    });
}
