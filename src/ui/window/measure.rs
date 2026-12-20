use super::*;

pub(super) fn report_panel(state: &App) {

    if let Ok(folder) = std::env::var("NUMA_IMPORT") {
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(2500),
            glib::clone!(
                #[strong]
                state,
                move || {
                    if let Some(window) = state.stack.root().and_downcast::<adw::ApplicationWindow>() {
                        import_dialog(&state, &window, Some(PathBuf::from(folder)));
                    }
                }
            ),
        );
    }

    if let Ok(count) = std::env::var("NUMA_COMPARE") {
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(3000),
            glib::clone!(
                #[strong]
                state,
                move || {
                    let chosen = state
                        .grid
                        .lazy
                        .borrow()
                        .iter()
                        .take(count.parse().unwrap_or(2))
                        .map(|thumb| (thumb.id, thumb.path.clone(), thumb.mtime))
                        .collect();
                    compare_these(&state, chosen);
                }
            ),
        );
    }

    if let Ok(wanted) = std::env::var("NUMA_TAB") {
        glib::timeout_add_local(
            std::time::Duration::from_millis(2500),
            glib::clone!(
                #[strong]
                state,
                move || {

                    if std::env::var_os("NUMA_OPEN").is_some() && state.open.borrow().is_none() {
                        return glib::ControlFlow::Continue;
                    }

                    super::startup::ensure_editor_page(&state);

                    if let Ok(index) = std::env::var("NUMA_MASK") {
                        if let Ok(index) = index.parse::<usize>() {
                            select_mask(&state, Some(index));
                        }
                    }

                    match std::env::var("NUMA_REFERENCE").as_deref() {
                        Ok("camera") => state.reference.camera_button.set_active(true),
                        Ok("frame") => state.reference.button.set_active(true),
                        _ => (),
                    }

                    if let Ok(steps) = std::env::var("NUMA_STEP") {
                        for _ in 0..steps.parse::<usize>().unwrap_or(0) {
                            step_photo(&state, true);
                        }
                    }

                    if std::env::var("NUMA_DRAFT").is_ok() {
                        state.render.drafting.set(true);
                        render_current(&state);
                    }
                    if let Ok(times) = std::env::var("NUMA_ZOOM") {
                        let (x, y) = (state.canvas.width() as f64 / 2.0, state.canvas.height() as f64 / 2.0);
                        for _ in 0..times.parse::<usize>().unwrap_or(0) {
                            toggle_one_to_one(&state, x, y);
                        }
                    }
                    measure_cost(&state);
                    if let Ok(name) = std::env::var("NUMA_PRESET") {
                        preview_preset(&state, Kind::Presets, &name);
                    }
                    if let Some((name, _, _, _)) = PANEL_TABS.iter().find(|tab| tab.0 == wanted) {
                        show_panel_tab(&state, name);
                        if let Some((_, tab)) = state.panel.tabs.borrow().iter().find(|(at, _)| at == name) {
                            tab.set_active(true);
                        }
                    }
                    for (name, _, _, _) in PANEL_TABS {
                        let Some(page) = state.panel.stack.child_by_name(name) else { continue };

                        let column = page
                            .downcast_ref::<gtk::ScrolledWindow>()
                            .and_then(|scroller| scroller.child())
                            .and_then(|viewport| viewport.downcast::<gtk::Viewport>().ok())
                            .and_then(|viewport| viewport.child())
                            .unwrap_or(page);
                        let (_, natural, _, _) = column.measure(gtk::Orientation::Vertical, PANEL_WIDTH - RAIL_WIDTH);
                        println!("PAGE {name} {natural}");
                    }
                    let wrong = check_rows();
                    println!("ROWS {} checked, {} wrong", ROWS.with(|r| r.borrow().len()), wrong.len());
                    for row in &wrong {
                        println!("  ROW {row}");
                    }

                    glib::timeout_add_local_once(
                        std::time::Duration::from_millis(250),
                        glib::clone!(
                            #[strong]
                            state,
                            move || report_room(&state)
                        ),
                    );

                    if std::env::var("NUMA_AUDIT").is_ok() {
                        run_audit(&state);
                    }
                    glib::ControlFlow::Break
                }
            ),
        );
    }
}

fn measure_cost(state: &App) {
    if let Ok(ticks) = std::env::var("NUMA_DRAG") {
        measure_drag(state, ticks.parse::<usize>().unwrap_or(60));
    }
    if let Ok(seconds) = std::env::var("NUMA_IDLE") {
        measure_idle(state, seconds.parse::<u64>().unwrap_or(10));
    }
}

fn measure_drag(state: &App, ticks: usize) {

    let state = state.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
        let soft = needs_full_resolution(&state, state.zooming.level.get()) && !state.render.rendered_from_full.get();
        if soft
            || state.render.loading_full.get()
            || state.render.coming.borrow().is_some()
            || state.render.in_flight.get()
        {
            return glib::ControlFlow::Continue;
        }
        drag(&state, ticks);
        glib::ControlFlow::Break
    });
}

fn drag(state: &App, ticks: usize) {
    let gaps = Rc::new(RefCell::new(Vec::with_capacity(ticks)));
    let last = Cell::new(std::time::Instant::now());
    let cost = DragCost::begin(state);
    glib::timeout_add_local(
        std::time::Duration::from_millis(16),
        glib::clone!(
            #[strong]
            state,
            move || {
                let mut gaps = gaps.borrow_mut();
                gaps.push(last.replace(std::time::Instant::now()).elapsed().as_secs_f64() * 1000.0);

                match std::env::var("NUMA_DRAG_WHAT").as_deref() {
                    Ok("temperature") => {
                        state.sliders.balance.temperature.set_value(5000.0 + (gaps.len() % 20) as f64 * 50.0)
                    }
                    _ => state.sliders.tone.exposure.set_value((gaps.len() % 20) as f64 * 0.1 - 1.0),
                }
                if gaps.len() < ticks {
                    return glib::ControlFlow::Continue;
                }
                gaps.sort_by(f64::total_cmp);
                println!(
                    "DRAG {ticks} ticks, 16 ms apart: median {:.1} ms, worst {:.1} ms",
                    gaps[ticks / 2],
                    gaps[ticks - 1]
                );
                cost.report(&state);
                glib::timeout_add_local_once(std::time::Duration::from_millis(500), || std::process::exit(0));
                glib::ControlFlow::Break
            }
        ),
    );
}

fn measure_idle(state: &App, seconds: u64) {
    let state = state.clone();
    glib::timeout_add_local_once(std::time::Duration::from_secs(2), move || {
        let paints = Rc::new(Cell::new(0u32));
        let counter = paints.clone();
        if let Some(clock) = state.canvas.frame_clock() {
            clock.connect_paint(move |_| counter.set(counter.get() + 1));
        }
        let (at, spent) = (std::time::Instant::now(), raw::cpu_ms());
        glib::timeout_add_local_once(std::time::Duration::from_secs(seconds), move || {
            let (wall, cpu) = (at.elapsed().as_secs_f64(), (raw::cpu_ms() - spent) as f64 / 1000.0);
            println!(
                "IDLE {wall:.1} s: {} paints, {cpu:.3} CPU-s ({:.2} % of a core)",
                paints.get(),
                cpu / wall * 100.0
            );
            std::process::exit(0);
        });
    });
}

struct DragCost {
    at: std::time::Instant,
    epoch: f64,
    cpu: f64,
    planned: u64,
    presented: u64,
    on_card: u64,
    paints: Rc<Cell<u32>>,
}

impl DragCost {
    fn begin(state: &App) -> Self {
        let paints = Rc::new(Cell::new(0u32));
        if let Some(clock) = state.canvas.frame_clock() {
            let counter = paints.clone();
            clock.connect_after_paint(move |_| counter.set(counter.get() + 1));
        }
        Self {
            at: std::time::Instant::now(),
            epoch: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |at| at.as_secs_f64()),
            cpu: process_cpu(),
            planned: state.render.planned.get(),
            presented: state.render.presented.get(),
            on_card: card_render::renders_on_card(),
            paints,
        }
    }

    fn report(&self, state: &App) {
        let wall = self.at.elapsed().as_secs_f64();
        let cpu = process_cpu() - self.cpu;
        println!(
            "DRAGCOST start {:.3} end {:.3} wall {wall:.2} s cpu {cpu:.2} s ({:.1} cores); {} paints, {} renders planned, {} put up, {} on the card",
            self.epoch,
            self.epoch + wall,
            cpu / wall,
            self.paints.get(),
            state.render.planned.get() - self.planned,
            state.render.presented.get() - self.presented,
            card_render::renders_on_card() - self.on_card,
        );
    }
}

fn process_cpu() -> f64 {
    let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };

    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut at) };
    at.tv_sec as f64 + at.tv_nsec as f64 * 1e-9
}

fn report_room(state: &App) {
    println!("ROOM {} (the stack's own height, which is what a page has to fit in)", state.panel.stack.height());

    for (what, widget) in [
        ("panel", state.panel.stack.clone().upcast::<gtk::Widget>()),
        ("rail", state.panel.tab_strip.clone().upcast()),
        ("editor", state.stack.clone().upcast()),
        ("filmstrip", state.filmstrip.scroller.clone().upcast()),
        ("canvas", state.canvas.clone().upcast()),

        (
            "bar",
            state
                .stack
                .child_by_name("editor")
                .and_then(|page| page.first_child())
                .unwrap_or_else(|| state.canvas.clone().upcast()),
        ),
    ] {
        let (minimum, natural, _, _) = widget.measure(gtk::Orientation::Horizontal, -1);
        println!("WIDE {what} {minimum} min, {natural} natural");
    }
}

pub(super) fn open_requested(state: &App) {
    let open_at = std::env::var("NUMA_OPEN").ok().and_then(|at| match at.split_once(':') {
        Some((library, photo)) => Some((library.parse::<i64>().ok()? << 32) | photo.parse::<i64>().ok()?),
        None => at.parse::<i64>().ok(),
    });
    let Some(id) = open_at else { return };

    let delay = std::env::var("NUMA_OPEN_DELAY").ok().and_then(|ms| ms.parse().ok()).unwrap_or(100);
    let asked = Cell::new(false);
    glib::timeout_add_local(
        std::time::Duration::from_millis(delay),
        glib::clone!(
            #[strong]
            state,
            move || {
                if !state.grid.cards.borrow().contains_key(&id) {

                    let library = state.libraries.all.borrow().iter().find(|library| library.id == id >> 32).cloned();
                    if let Some(library) = library.filter(|_| !asked.get()) {
                        asked.set(true);
                        show_place(&state, Place::Library(library));
                    }
                    return glib::ControlFlow::Continue;
                }
                open_photo(&state, id);
                glib::ControlFlow::Break
            }
        ),
    );
}
