use super::*;
use numa::io::tidy::{self as shared, Card, Ledger};

const FRAME: i32 = 200;

thread_local! {

    static FILLED: Cell<u64> = const { Cell::new(0) };

    static OPEN: Cell<(Option<i64>, Option<&'static str>)> = const { Cell::new((None, None)) };

    static COMPARING: Cell<bool> = const { Cell::new(false) };

    static LOOKING: Cell<bool> = const { Cell::new(false) };

    static SCROLLED: Cell<Option<f64>> = const { Cell::new(None) };

    static FRAMES: RefCell<Vec<Shown>> = const { RefCell::new(Vec::new()) };

    static SETS: RefCell<Vec<glib::WeakRef<gtk::Box>>> = const { RefCell::new(Vec::new()) };

    static LOOKED: Cell<Option<usize>> = const { Cell::new(None) };

    static POINTER: Cell<Option<(f64, f64)>> = const { Cell::new(None) };

    static TICK: RefCell<Option<gtk::Button>> = const { RefCell::new(None) };
}

struct Shown {
    frame: glib::WeakRef<gtk::Box>,
    pick: glib::WeakRef<gtk::ToggleButton>,
    set: usize,
    at: usize,
    id: i64,
}

fn scroller(state: &App) -> Option<gtk::ScrolledWindow> {
    state.libraries.tidy.ancestor(gtk::ScrolledWindow::static_type()).and_downcast()
}

fn look_closer(state: &App, set: usize, at: usize) {
    let ids: Vec<i64> =
        FRAMES.with_borrow(|frames| frames.iter().filter(|frame| frame.set == set).map(|frame| frame.id).collect());
    if ids.is_empty() {
        return;
    }
    LOOKED.set(Some(set));
    SCROLLED.set(scroller(state).map(|scrolled| scrolled.vadjustment().value()));

    state.loupe.group.plain.set(true);
    today::open_these(state, &ids, at);
    let opened = state.loupe.at.get().is_some();
    LOOKING.set(opened);
    state.loupe.group.plain.set(opened);
    if !opened {
        LOOKED.set(None);
    }
    paint_tick(state);
}

pub(super) fn is_looking() -> bool {
    LOOKING.get()
}

pub(super) fn back_from_loupe(state: &App, to_grid: bool, looked_at: Option<i64>) {
    let set = LOOKED.take();
    if let Some(tick) = TICK.with_borrow(Clone::clone) {
        tick.set_visible(false);
    }
    if !LOOKING.replace(false) || !to_grid {
        SCROLLED.set(None);
        return;
    }
    state.stack.set_visible_child_name("tidy");
    let pick = FRAMES.with_borrow(|frames| {
        frames
            .iter()
            .find(|frame| Some(frame.set) == set && Some(frame.id) == looked_at)
            .and_then(|frame| frame.pick.upgrade())
    });
    let value = SCROLLED.take();
    let state = state.clone();

    glib::idle_add_local_once(move || {
        if let (Some(value), Some(scrolled)) = (value, scroller(&state)) {
            scrolled.vadjustment().set_value(value);
        }
        if let Some(pick) = pick {
            pick.grab_focus();
        }
    });
}

fn opens_at(
    focused: Option<(usize, usize)>,
    pointed: Option<(usize, Option<usize>)>,
    sets: usize,
) -> Option<(usize, usize)> {
    focused.or(pointed.map(|(set, at)| (set, at.unwrap_or(0)))).or((sets > 0).then_some((0, 0)))
}

fn frame_of(widget: &gtk::Widget) -> Option<(usize, usize)> {
    let mut at = Some(widget.clone());
    while let Some(widget) = at {
        let found = FRAMES.with_borrow(|frames| {
            frames
                .iter()
                .find(|frame| frame.frame.upgrade().is_some_and(|box_| box_.upcast_ref::<gtk::Widget>() == &widget))
                .map(|frame| (frame.set, frame.at))
        });
        if found.is_some() {
            return found;
        }
        at = widget.parent();
    }
    None
}

fn set_of(widget: &gtk::Widget) -> Option<usize> {
    let mut at = Some(widget.clone());
    while let Some(widget) = at {
        let found = SETS.with_borrow(|sets| {
            sets.iter().position(|set| set.upgrade().is_some_and(|box_| box_.upcast_ref::<gtk::Widget>() == &widget))
        });
        if found.is_some() {
            return found;
        }
        at = widget.parent();
    }
    None
}

pub(super) fn space_key(state: &App) -> gtk::EventControllerKey {
    let follow = gtk::EventControllerMotion::new();
    follow.connect_motion(|_, x, y| POINTER.set(Some((x, y))));
    follow.connect_leave(|_| POINTER.set(None));
    state.libraries.tidy.add_controller(follow);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        state,
        move |controller, key, _, modifiers| {
            use gtk::gdk::ModifierType as M;
            if key != gtk::gdk::Key::space
                || modifiers.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SHIFT_MASK | M::SUPER_MASK)
                || state.loupe.at.get().is_some()
                || state.stack.visible_child_name().as_deref() != Some("tidy")
            {
                return glib::Propagation::Proceed;
            }
            let focus = controller.widget().and_then(|window| window.root()).and_then(|root| root.focus());
            let focused = focus.as_ref().and_then(frame_of);
            let busy = focus.as_ref().is_some_and(|focus| {
                focus.is::<gtk::Editable>()
                    || focus.is::<gtk::Text>()
                    || focus.is::<gtk::Button>()
                    || focus.is::<gtk::CheckButton>()
                    || focus.is::<gtk::DropDown>()
            });
            if focused.is_none() && busy {
                return glib::Propagation::Proceed;
            }
            let column = &state.libraries.tidy;
            let under = POINTER.get().and_then(|(x, y)| column.pick(x, y, gtk::PickFlags::DEFAULT));
            let pointed = under.as_ref().and_then(|widget| {
                set_of(widget).map(|set| (set, frame_of(widget).filter(|(of, _)| *of == set).map(|(_, at)| at)))
            });
            let sets = SETS.with_borrow(Vec::len);
            match opens_at(focused, pointed, sets) {
                Some((set, at)) => {
                    look_closer(&state, set, at);
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            }
        }
    ));
    keys
}

pub(super) fn loupe_tick(state: &App) -> gtk::Button {
    let tick = gtk::Button::from_icon_name("object-select-symbolic");
    tick.add_css_class("osd");
    tick.add_css_class("circular");
    tick.add_css_class("loupe-tick");
    tick.set_halign(gtk::Align::End);
    tick.set_valign(gtk::Align::Start);
    tick.set_margin_top(16);
    tick.set_margin_end(16);
    tick.set_focus_on_click(false);
    tick.set_tooltip_text(Some("Keep this one (Return)"));
    tick.set_visible(false);
    tick.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| toggle_in_loupe(&state)
    ));
    TICK.set(Some(tick.clone()));
    tick
}

fn in_loupe(state: &App) -> Option<gtk::ToggleButton> {
    let set = LOOKED.get().filter(|_| LOOKING.get())?;
    let id = state.loupe.at.get().and_then(|at| id_at(state, at))?;
    FRAMES.with_borrow(|frames| {
        frames.iter().find(|frame| frame.set == set && frame.id == id).and_then(|frame| frame.pick.upgrade())
    })
}

pub(super) fn paint_tick(state: &App) {
    let Some(tick) = TICK.with_borrow(Clone::clone) else { return };
    let pick = in_loupe(state);
    tick.set_visible(pick.is_some());
    match pick.is_some_and(|pick| pick.is_active()) {
        true => tick.add_css_class("kept"),
        false => tick.remove_css_class("kept"),
    }
}

pub(super) fn toggle_in_loupe(state: &App) {
    if let Some(pick) = in_loupe(state) {
        pick.set_active(!pick.is_active());
    }
    paint_tick(state);
}

struct Found {
    cards: Vec<Card>,

    twins: HashMap<i64, Vec<(i64, PathBuf)>>,

    pending: usize,
}

fn look(state: &App, compare: bool) -> impl std::future::Future<Output = Option<Found>> {
    let libraries: Vec<Library> = state
        .libraries
        .all
        .borrow()
        .iter()
        .filter(|library| {
            !home_sync::is_home(state, library.id) && !state.catalog.is_offline(library.id) && library.path.is_dir()
        })
        .cloned()
        .collect();
    let (shelf, twins) = shelf(&state.catalog, libraries);
    let (settled, known) = (state.catalog.settled(), state.catalog.hashes());
    let state = state.clone();
    async move {
        let found = gio::spawn_blocking(move || shared::find(&shelf, &settled, known, compare)).await.ok()?;
        for (path, mtime, size, hash) in &found.made {
            state.catalog.note_hash(path, *mtime, *size, hash);
        }
        Some(Found { cards: found.cards, twins, pending: found.pending })
    }
}

fn shelf(catalog: &Catalog, libraries: Vec<Library>) -> (shared::Shelved, HashMap<i64, Vec<(i64, PathBuf)>>) {
    let newest = Filter { reversed: true, ..Filter::default() };
    let mut shelf = shared::Shelved::default();
    for library in libraries {
        let every = catalog.photos(library.id, &newest).unwrap_or_default();
        shelf.put(library, every);
    }
    let twins = shelf
        .twins
        .iter()
        .map(|(raw, own)| (*raw, own.iter().map(|photo| (photo.id, photo.path.clone())).collect()))
        .collect();
    (shelf, twins)
}

pub(super) async fn waiting(state: &App) -> usize {
    look(state, false).await.map_or(0, |found| found.cards.len())
}

pub(super) async fn exact_copies(state: &App, library: i64) -> (usize, usize) {
    let Some(found) = look(state, false).await else { return (0, 0) };
    let count = found
        .cards
        .iter()
        .filter(|card| card.kind == "copies")
        .flat_map(|card| {
            card.photos
                .iter()
                .filter(|photo| numa::io::catalog::library_of(photo.id) == library && !card.keep.contains(&photo.id))
        })
        .count();
    (count, found.pending)
}

pub(super) fn show(state: &App) {
    OPEN.set((None, None));
    fill(state);
    state.stack.set_visible_child_name("tidy");
}

pub(super) fn show_library(state: &App, library: i64) {
    show_kind_of(state, library, None);
}

pub(super) fn show_kind(state: &App, library: i64, kind: &'static str) {
    show_kind_of(state, library, Some(kind));
}

fn show_kind_of(state: &App, library: i64, kind: Option<&'static str>) {
    OPEN.set((Some(library), kind));
    fill(state);
    state.stack.set_visible_child_name("tidy");
}

fn fill(state: &App) {
    let column = &state.libraries.tidy;
    clear(column);
    FRAMES.with_borrow_mut(Vec::clear);
    SETS.with_borrow_mut(Vec::clear);
    let filled = FILLED.get() + 1;
    FILLED.set(filled);
    let (library, _) = OPEN.get();
    let library = library.and_then(|id| state.libraries.all.borrow().iter().find(|one| one.id == id).cloned());
    column.append(&match &library {
        Some(library) => library_head(state, library),
        None => head(),
    });
    let waiting = gtk::Label::new(Some("Looking…"));
    waiting.set_xalign(0.0);
    waiting.add_css_class("dim-label");
    column.append(&waiting);
    let state = state.clone();
    glib::spawn_future_local(async move {
        let found = look(&state, false).await;
        if FILLED.get() != filled {
            return;
        }
        column_remove(&state, &waiting);
        let Some(found) = found else { return };
        let column = state.libraries.tidy.clone();
        if found.pending > 0 {
            let line = gtk::Label::new(Some(&format!(
                "Comparing {} files of the same size byte for byte; exact copies among them show here when that is done.",
                places::grouped(found.pending as i64)
            )));
            line.set_xalign(0.0);
            line.set_wrap(true);
            line.add_css_class("body");
            line.add_css_class("caption");
            line.add_css_class("dim-label");
            column.append(&line);
            compare(&state);
        }
        match library {
            Some(library) => library_sets(&state, &column, &library, found),
            None => libraries(&state, &column, &found),
        }
        if let Some(value) = SCROLLED.take() {

            glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || {
                if let Some(scrolled) = scroller(&state) {
                    scrolled.vadjustment().set_value(value);
                }
            });
        }
    });
}

fn column_remove(state: &App, widget: &impl IsA<gtk::Widget>) {
    if widget.parent().as_ref() == Some(state.libraries.tidy.upcast_ref()) {
        state.libraries.tidy.remove(widget);
    }
}

fn compare(state: &App) {
    if COMPARING.replace(true) {
        return;
    }
    let state = state.clone();
    glib::spawn_future_local(async move {
        look(&state, true).await;
        COMPARING.set(false);
        if state.stack.visible_child_name().as_deref() == Some("tidy") {
            fill(&state);
        }
    });
}

const ABOUT: &str = "Photographs you may not need, in small sets. Nothing goes without your choice, and what goes waits in your desktop's trash, where it can be put back.";

fn head() -> gtk::Box {
    let head = gtk::Box::new(gtk::Orientation::Vertical, 4);
    head.append(&body(ABOUT));
    head.set_margin_bottom(12);
    head
}

fn body(text: &str) -> gtk::Label {
    let line = gtk::Label::new(Some(text));
    line.set_xalign(0.0);
    line.set_wrap(true);
    line.add_css_class("body");
    line.set_max_width_chars(90);
    line
}

fn library_head(state: &App, library: &Library) -> gtk::Box {
    let back = gtk::Button::from_icon_name("go-previous-symbolic");
    back.add_css_class("flat");
    back.add_css_class("circular");
    back.set_valign(gtk::Align::Center);
    back.set_tooltip_text(Some("Tidy Up"));
    back.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| show(&state)
    ));
    let title = gtk::Label::new(Some(&library.label()));
    title.set_xalign(0.0);
    title.add_css_class("title-2");
    let caption = gtk::Label::new(Some("Tidy Up"));
    caption.set_xalign(0.0);
    caption.add_css_class("caption");
    caption.add_css_class("dim-label");
    let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
    titles.append(&title);
    titles.append(&caption);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.append(&back);
    line.append(&titles);
    let head = gtk::Box::new(gtk::Orientation::Vertical, 12);
    head.append(&line);
    head.append(&body(ABOUT));
    head.set_margin_bottom(12);
    head
}

fn nothing(page: numa::io::pages::Page) -> adw::StatusPage {
    super::kit::empty_page(page, |_| {})
}

fn libraries(state: &App, column: &gtk::Box, found: &Found) {
    let waits = shared::per_library(found.cards.iter().map(|card| card.photos.iter().map(|photo| photo.id).collect()));
    if waits.is_empty() {
        column.append(&nothing(numa::io::pages::Page::TidyUp));
        return;
    }
    let shots: HashMap<i64, &Photo> =
        found.cards.iter().flat_map(|card| card.photos.iter()).map(|photo| (photo.id, photo)).collect();
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_homogeneous(true);
    flow.set_column_spacing(12);
    flow.set_row_spacing(12);
    flow.set_max_children_per_line(12);
    for place in state.libraries.places.borrow().iter() {
        let Place::Library(library) = place else { continue };
        let Some(waiting) = waits.get(&library.id) else { continue };
        let covers: Vec<(PathBuf, i64, Option<String>)> = waiting
            .covers
            .iter()
            .filter_map(|id| shots.get(id))
            .map(|photo| (photo.path.clone(), photo.mtime, state.catalog.edits_json(photo.id).ok().flatten()))
            .collect();
        let stack = today::folder(&library.label(), &format!("{} to tidy", places::photos(waiting.photos)), &covers);
        let id = library.id;
        stack.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| show_library(&state, id)
        ));
        flow.append(&stack);
    }
    column.append(&flow);
}

fn library_sets(state: &App, column: &gtk::Box, library: &Library, found: Found) {
    let (_, kind) = OPEN.get();
    let twins = Rc::new(found.twins);
    let cards: Vec<Card> = found
        .cards
        .into_iter()
        .filter(|card| card.photos.iter().any(|photo| numa::io::catalog::library_of(photo.id) == library.id))
        .collect();
    let chips = chip_row();
    chips.set_margin_bottom(12);
    let mut first: Option<gtk::ToggleButton> = None;
    let counts: Vec<(Option<&'static str>, String, usize)> = std::iter::once((None, "All".to_string(), cards.len()))
        .chain(shared::KINDS.iter().filter(|(key, ..)| *key != "who").map(|(key, title, _)| {
            (Some(*key), title.to_string(), cards.iter().filter(|card| card.kind == *key).count())
        }))
        .filter(|(key, _, count)| key.is_none() || *count > 0 || kind == *key)
        .collect();
    for (key, title, count) in counts {
        let chip = gtk::ToggleButton::with_label(&format!("{title}  {}", places::grouped(count as i64)));
        chip.set_active(kind == key);
        chip.set_focus_on_click(false);
        match &first {
            Some(first) => chip.set_group(Some(first)),
            None => first = Some(chip.clone()),
        }
        chip.connect_toggled(glib::clone!(
            #[strong]
            state,
            move |chip| {
                if chip.is_active() && OPEN.get().1 != key {
                    OPEN.set((OPEN.get().0, key));
                    fill(&state);
                }
            }
        ));
        chips.append(&chip);
    }
    column.append(&chips);
    let shown: Vec<Card> = cards.into_iter().filter(|card| kind.is_none_or(|kind| card.kind == kind)).collect();
    if shown.is_empty() {
        column.append(&nothing(match kind {
            Some(_) => numa::io::pages::Page::TidyUpKind,
            None => numa::io::pages::Page::TidyUpHere,
        }));
        return;
    }
    let sets = gtk::Box::new(gtk::Orientation::Vertical, 32);
    for card in shown {
        sets.append(&set(state, Rc::new(card), twins.clone(), None));
    }
    column.append(&sets);
}

fn going_words(card: &Card, keep: &std::collections::BTreeSet<i64>) -> Option<String> {
    let all = card.photos.len();
    let going = all - keep.len();
    let suggested = keep.len() == card.keep.len() && card.keep.iter().all(|id| keep.contains(id));
    match going {
        0 => None,
        1 if going == all => Some("Move to Trash".to_string()),
        _ if going == all => Some(format!("Move {going} to Trash")),
        _ if suggested && !card.keep.is_empty() => Some("Keep Best".to_string()),
        _ => Some(format!("Keep {}, Move {going} to Trash", keep.len())),
    }
}

pub(super) type Settled = Rc<dyn Fn(&App)>;

pub(super) fn set(
    state: &App,
    card: Rc<Card>,
    twins: Rc<HashMap<i64, Vec<(i64, PathBuf)>>>,
    settled: Option<Settled>,
) -> gtk::Box {
    let (_, title, _) = shared::KINDS.iter().find(|(key, ..)| *key == card.kind).copied().unwrap_or(("", "", ""));
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 8);

    if settled.is_none() {
        let label = section_header(&format!("{title} \u{b7} {}", card.photos.len()));
        label.set_margin_top(0);
        box_.append(&label);
        box_.append(&body(&card.why));
    }
    let keep = Rc::new(RefCell::new(card.keep.iter().copied().collect::<std::collections::BTreeSet<i64>>()));
    let frames = gtk::FlowBox::new();
    frames.add_css_class("tidy-frames");
    frames.set_selection_mode(gtk::SelectionMode::None);
    frames.set_column_spacing(8);
    frames.set_row_spacing(8);
    frames.set_max_children_per_line(12);
    let go = primary_button("");
    let all = gtk::Button::with_label("Keep All");
    let said = gtk::Label::new(None);
    said.add_css_class("dim-label");
    said.set_wrap(true);
    said.add_css_class("body");
    said.set_max_width_chars(50);
    let paint = Rc::new(glib::clone!(
        #[strong]
        card,
        #[strong]
        keep,
        #[weak]
        go,
        move || {
            let words = going_words(&card, &keep.borrow());
            go.set_visible(words.is_some());
            go.set_label(&words.unwrap_or_default());
        }
    ));

    let number = settled.is_none().then(|| {
        SETS.with_borrow_mut(|sets| {
            sets.push(box_.downgrade());
            sets.len() - 1
        })
    });
    for (at, photo) in card.photos.iter().enumerate() {
        frames.append(&frame(state, &card, photo, (at, card.photos.len()), number, &keep, &paint));
    }
    box_.append(&frames);
    let foot = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    foot.append(&go);
    foot.append(&all);
    foot.append(&said);
    box_.append(&foot);
    paint();
    go.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        card,
        #[strong]
        keep,
        #[strong]
        twins,
        #[strong]
        settled,
        #[weak]
        box_,
        #[weak]
        said,
        move |_| {
            let keep: Vec<i64> = keep.borrow().iter().copied().collect();
            act(&state, &card, &keep, &twins, (&box_, &settled), &said);
        }
    ));
    all.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        card,
        #[strong]
        twins,
        #[strong]
        settled,
        #[weak]
        box_,
        #[weak]
        said,
        move |_| {
            let keep: Vec<i64> = card.photos.iter().map(|photo| photo.id).collect();
            act(&state, &card, &keep, &twins, (&box_, &settled), &said);
        }
    ));
    box_
}

fn frame(
    state: &App,
    card: &Card,
    photo: &Photo,
    (at, of): (usize, usize),
    set: Option<usize>,
    keep: &Rc<RefCell<std::collections::BTreeSet<i64>>>,
    paint: &Rc<impl Fn() + 'static>,
) -> gtk::Box {
    let width = (FRAME as f32 * photo.aspect.unwrap_or(1.5).clamp(0.5, 2.5)) as i32;
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    let edits = state.catalog.edits_json(photo.id).ok().flatten();
    let (wanted, shown) = (picture.downgrade(), picture.downgrade());
    crate::ui::thumbnail::load_thumbnail_while(
        &photo.path,
        photo.mtime,
        GRID_THUMB_EDGE,
        edits,
        None,
        move || wanted.upgrade().is_some(),
        move |texture| {
            if let Some(picture) = shown.upgrade() {
                picture.set_paintable(Some(&texture));
            }
        },
    );

    let size = gtk::Box::new(gtk::Orientation::Vertical, 0);
    size.set_size_request(width, FRAME);
    let over = gtk::Overlay::new();
    over.set_child(Some(&size));
    over.add_overlay(&picture);
    let tick = gtk::Image::from_icon_name("object-select-symbolic");
    tick.add_css_class("chosen-tick");
    tick.set_halign(gtk::Align::Start);
    tick.set_valign(gtk::Align::Start);
    over.add_overlay(&tick);
    if card.keep.first() == Some(&photo.id) {
        let best = gtk::Label::new(Some("Numa's Pick"));
        best.add_css_class("tidy-best");
        best.set_halign(gtk::Align::Start);
        best.set_valign(gtk::Align::End);
        over.add_overlay(&best);
    }
    let pick = gtk::ToggleButton::new();
    pick.add_css_class("tidy-frame");
    pick.set_child(Some(&over));
    let kept = keep.borrow().contains(&photo.id);
    pick.set_active(kept);
    tick.set_visible(kept);
    pick.set_tooltip_text(Some(&format!("Keep this one, {} of {}", at + 1, of)));
    let id = photo.id;
    pick.connect_toggled(glib::clone!(
        #[strong]
        keep,
        #[strong]
        paint,
        #[weak]
        tick,
        move |pick| {
            match pick.is_active() {
                true => keep.borrow_mut().insert(id),
                false => keep.borrow_mut().remove(&id),
            };
            tick.set_visible(pick.is_active());
            paint();
        }
    ));

    let look = gtk::Button::from_icon_name("view-fullscreen-symbolic");
    look.add_css_class("osd");
    look.add_css_class("circular");
    look.set_halign(gtk::Align::End);
    look.set_valign(gtk::Align::Start);
    look.set_margin_top(8);
    look.set_margin_end(8);
    look.set_tooltip_text(Some("Look Closer"));
    look.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            if let Some(set) = set {
                look_closer(&state, set, at);
            }
        }
    ));
    let lifted = gtk::Overlay::new();
    lifted.set_child(Some(&pick));
    if set.is_some() {
        lifted.add_overlay(&look);
    }
    let mut notes = card.notes.get(&photo.id).cloned().unwrap_or_default();
    if let (Some(stars), "bursts") = (photo.suggested, card.kind) {
        notes.push(format!("~{stars:.1} stars"));
    }
    let caption = gtk::Label::new(Some(&notes.join(" \u{b7} ")));
    caption.set_visible(!notes.is_empty());
    caption.set_xalign(0.0);

    caption.set_ellipsize(gtk::pango::EllipsizeMode::End);
    caption.set_max_width_chars(1);
    caption.set_tooltip_text(Some(&notes.join("\n")));
    caption.add_css_class("caption");
    let file = gtk::Label::new(photo.path.file_name().map(|name| name.to_string_lossy().into_owned()).as_deref());
    file.set_xalign(0.0);
    file.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    file.add_css_class("caption");
    file.add_css_class("dim-label");
    file.set_tooltip_text(Some(&photo.path.to_string_lossy()));
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 4);
    frame.set_size_request(width, -1);
    frame.append(&lifted);
    frame.append(&caption);
    frame.append(&file);
    if let Some(set) = set {
        FRAMES.with_borrow_mut(|frames| {
            frames.push(Shown { frame: frame.downgrade(), pick: pick.downgrade(), set, at, id: photo.id })
        });
    }
    frame
}

fn act(
    state: &App,
    card: &Card,
    keep: &[i64],
    twins: &HashMap<i64, Vec<(i64, PathBuf)>>,
    (set, settled): (&gtk::Box, &Option<Settled>),
    said: &gtk::Label,
) {
    let going = shared::going(card, keep);
    let settle = shared::settle_for(card, keep, |id| {
        state.libraries.all.borrow().iter().find(|library| library.id == id).cloned()
    });
    let doomed = doomed(card, &going, twins);
    if doomed.is_empty() {
        state.catalog.settle(&settle);
        state.toast("Kept; not asked again");
        drop_set(state, set, settled);
        return;
    }
    if refused_offline(state, doomed.iter().map(|(id, _)| *id), "moving to the trash") {
        return;
    }
    let (state, set, said, count, settled, card) =
        (state.clone(), set.clone(), said.clone(), going.len(), settled.clone(), card.clone());
    glib::spawn_future_local(async move {
        let paths: Vec<PathBuf> = doomed.iter().map(|(_, path)| path.clone()).collect();
        let Ok(results) = busy(&state, "Moving them to the trash…", move || {
            paths
                .iter()
                .map(|path| gio::File::for_path(path).trash(gio::Cancellable::NONE).map_err(|err| err.to_string()))
                .collect::<Vec<_>>()
        })
        .await
        else {
            return;
        };
        let (gone, failed) = trashed(&state.catalog, &card, &doomed, results, &settle);

        home_sync::note_trashed(&state, &gone);
        state.grid.stale.set(true);
        if let [first, ..] = failed.as_slice() {
            failed.iter().for_each(|failure| log::warn!("{failure}"));
            said.set_text(&format!("Could not move to the trash — {first}"));
            return;
        }
        state.toast(&format!("Moved {} to Trash", places::photos(count)));
        drop_set(&state, &set, &settled);
    });
}

fn doomed(card: &Card, going: &[i64], twins: &HashMap<i64, Vec<(i64, PathBuf)>>) -> Vec<(i64, PathBuf)> {
    let mut doomed: Vec<(i64, PathBuf)> = card
        .photos
        .iter()
        .filter(|photo| going.contains(&photo.id))
        .map(|photo| (photo.id, photo.path.clone()))
        .collect();
    doomed.extend(going.iter().filter_map(|id| twins.get(id)).flatten().cloned());
    doomed
}

fn trashed(
    catalog: &Catalog,
    card: &Card,
    doomed: &[(i64, PathBuf)],
    results: Vec<Result<(), String>>,
    settle: &[String],
) -> (Vec<(i64, PathBuf)>, Vec<String>) {
    let (mut gone, mut failed) = (Vec::new(), Vec::new());
    for ((id, path), result) in doomed.iter().zip(results) {
        match result {
            Ok(()) => gone.push((*id, path.clone())),
            Err(err) => failed.push(format!("{}: {err}", path.display())),
        }
    }
    shared::keep_albums(catalog, card, &gone.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    for (id, path) in &gone {
        if let Err(err) = catalog.remove_photo(*id) {
            log::warn!("{}: {err}", path.display());
        }
    }
    if failed.is_empty() {
        catalog.settle(settle);
    }
    (gone, failed)
}

fn drop_set(state: &App, set: &gtk::Box, settled: &Option<Settled>) {
    if let Some(settled) = settled {
        settled(state);
        return;
    }
    let Some(sets) = set.parent().and_downcast::<gtk::Box>() else { return };
    sets.remove(set);
    if sets.first_child().is_none() {
        fill(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(photos: usize, keep: &[i64]) -> Card {
        let photo = |id: i64| Photo {
            id,
            path: PathBuf::from(format!("/p/{id}.raf")),
            mtime: 0,
            taken: None,
            rating: 0,
            flag: Flag::None,
            label: Label::None,
            sharpness: None,
            blown: None,
            best_of_burst: false,
            burst: None,
            echo: None,
            exposure: None,
            focal35: None,
            raw_clipped: None,
            raw_dark: None,
            eyes_closed: None,
            faces: None,
            face_sharpness: None,
            brightness: None,
            contrast: None,
            suggested: None,
            edited: false,
            aspect: None,
        };
        Card {
            key: String::new(),
            kind: "bursts",
            photos: (1..=photos as i64).map(photo).collect(),
            keep: keep.to_vec(),
            why: String::new(),
            settle: Vec::new(),
            notes: HashMap::new(),
        }
    }

    #[test]
    fn the_going_button_says_what_numa_home_says() {
        let run = card(4, &[2]);
        let kept = |ids: &[i64]| ids.iter().copied().collect::<std::collections::BTreeSet<i64>>();
        assert_eq!(going_words(&run, &kept(&[2])).as_deref(), Some("Keep Best"));
        assert_eq!(going_words(&run, &kept(&[2, 3])).as_deref(), Some("Keep 2, Move 2 to Trash"));
        assert_eq!(going_words(&run, &kept(&[])).as_deref(), Some("Move 4 to Trash"));
        assert_eq!(going_words(&run, &kept(&[1, 2, 3, 4])), None, "all kept: only Keep All");
        let unusable = card(1, &[]);
        assert_eq!(going_words(&unusable, &kept(&[])).as_deref(), Some("Move to Trash"));
    }

    #[test]
    fn space_opens_the_focus_then_the_pointer_then_the_first() {
        assert_eq!(opens_at(Some((2, 3)), Some((1, Some(1))), 4), Some((2, 3)), "the focus ring first");
        assert_eq!(opens_at(None, Some((1, Some(2))), 4), Some((1, 2)), "then the frame under the pointer");
        assert_eq!(opens_at(None, Some((1, None)), 4), Some((1, 0)), "a set under the pointer: its first");
        assert_eq!(opens_at(None, None, 4), Some((0, 0)), "else the first set's first");
        assert_eq!(opens_at(None, None, 0), None, "no set, nothing");
    }

    #[test]
    fn tidy_up_trashes_exactly_what_goes_and_the_trash_puts_it_back() {
        use numa::io::tidy::fixture;

        let dir = std::env::current_exe().unwrap().with_file_name(format!("tidy-linux-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (home, run) = (dir.join("home"), dir.join("run"));
        for folder in [&home, &run] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_DATA_HOME", home.join(".local/share"));
        std::env::set_var("XDG_RUNTIME_DIR", &run);
        std::env::set_var("GIO_USE_VFS", "local");
        assert!(glib::user_data_dir().starts_with(&dir), "the trash must be the test's own, not the desktop's");
        let root = dir.join("Library");
        fixture::plant(&root);
        let catalog = Catalog::open(&dir.join("home.db")).unwrap();
        let library = catalog.add_library(&root).unwrap();
        catalog.sync_library(&library).unwrap();
        fixture::analyse_and_mark(&catalog, library.id, &root);
        let before = fixture::files(&root);

        let look = || {
            let (shelf, twins) = shelf(&catalog, vec![library.clone()]);
            let found = shared::find(&shelf, &catalog.settled(), catalog.hashes(), true);
            for (path, mtime, size, hash) in &found.made {
                catalog.note_hash(path, *mtime, *size, hash);
            }
            assert_eq!(found.pending, 0);
            (found.cards, twins)
        };
        let (cards, twins) = look();
        let mut problems = Vec::new();
        for card in &cards {
            let keep = fixture::choose(card);
            let going = shared::going(card, &keep);
            let settle = shared::settle_for(card, &keep, |id| (id == library.id).then(|| library.clone()));
            let doomed = doomed(card, &going, &twins);
            let results = doomed
                .iter()
                .map(|(_, path)| gio::File::for_path(path).trash(gio::Cancellable::NONE).map_err(|err| err.to_string()))
                .collect();
            problems.extend(trashed(&catalog, card, &doomed, results, &settle).1);
        }
        assert!(problems.is_empty(), "{problems:#?}");

        let left: std::collections::BTreeSet<String> =
            before.iter().filter(|place| !fixture::GOING.contains(&place.as_str())).cloned().collect();
        assert_eq!(fixture::files(&root), left, "exactly what goes is gone");
        let rows: std::collections::BTreeSet<String> = catalog
            .photos(library.id, &Filter::default())
            .unwrap()
            .iter()
            .map(|photo| photo.path.strip_prefix(&root).unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(rows, left, "and out of the catalog");
        assert_eq!(
            fixture::album(&catalog, library.id, &root),
            fixture::ALBUM_AFTER,
            "the album keeps its photographs"
        );
        assert!(look().0.is_empty(), "a second look finds nothing new");

        let trash = home.join(".local/share/Trash");
        let mut back = 0;
        for info in std::fs::read_dir(trash.join("info")).unwrap().flatten() {
            let text = std::fs::read_to_string(info.path()).unwrap();
            let line = text.lines().find_map(|line| line.strip_prefix("Path=")).unwrap();
            let to = std::path::PathBuf::from(glib::Uri::unescape_string(line, None::<&str>).unwrap().as_str());
            let name = info.path().file_stem().unwrap().to_owned();
            std::fs::rename(trash.join("files").join(name), &to).unwrap();
            back += 1;
        }
        assert_eq!(back, fixture::GOING.len());
        assert_eq!(fixture::files(&root), before, "the trash puts every file back");
        catalog.sync_library(&library).unwrap();
        assert_eq!(
            catalog.photos(library.id, &Filter::default()).unwrap().len(),
            before.len(),
            "and the catalog has them again"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
