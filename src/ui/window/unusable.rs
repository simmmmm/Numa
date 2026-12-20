use super::*;
use numa::io::tidy as shared;

pub(super) fn build(state: &App) -> gtk::ScrolledWindow {
    let board = state.loupe.band.choosing.board.clone();
    board.add_css_class("set-card");
    board.set_hscrollbar_policy(gtk::PolicyType::Never);
    board.set_visible(false);
    board
}

pub(super) fn shown(state: &App) -> bool {
    state.loupe.band.choosing.board.is_visible()
}

pub(super) fn show(state: &App, ids: &[i64], library: i64, back: Rc<dyn Fn(&App)>, settled: tidy::Settled) {
    let Some(library) = state.libraries.all.borrow().iter().find(|one| one.id == library).cloned() else { return };
    let (photos, twins) = {
        let cards = state.grid.cards.borrow();
        let every: Vec<&Photo> = cards.values().collect();
        let paired = numa::io::analysis::twins(
            every.iter().map(|photo| (photo.id, photo.path.as_path(), photo.taken)),
            raw::is_raw,
        );
        let mut twins: HashMap<i64, Vec<(i64, PathBuf)>> = HashMap::new();
        for photo in every.iter().filter(|photo| paired.contains_key(&photo.id)) {
            twins.entry(paired[&photo.id]).or_default().push((photo.id, photo.path.clone()));
        }
        let mut photos: Vec<Photo> = ids.iter().filter_map(|id| cards.get(id).cloned()).collect();
        photos.sort_by_key(|photo| photo.taken.unwrap_or(photo.mtime));
        (photos, twins)
    };
    if photos.is_empty() {
        return;
    }
    let card = card(state, &library, photos);
    let count = card.photos.len();

    let column = gtk::Box::new(gtk::Orientation::Vertical, 16);
    column.add_css_class("set-card-inner");
    column.set_margin_start(32);
    column.set_margin_end(32);
    column.set_margin_top(16);
    column.set_margin_bottom(24);
    let to_set = gtk::Button::new();
    let content = adw::ButtonContent::new();
    content.set_icon_name("go-previous-symbolic");
    content.set_label("The Set");
    to_set.set_child(Some(&content));
    to_set.add_css_class("flat");
    to_set.set_tooltip_text(Some("Back to the set (Escape)"));
    to_set.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        back,
        move |_| back(&state)
    ));
    let title = gtk::Label::new(Some(&format!("{} unusable", places::grouped(count as i64))));
    title.add_css_class("title-2");
    title.add_css_class("numeric");
    title.set_hexpand(true);
    let hint = gtk::Label::new(Some("Press a frame to keep it"));
    hint.add_css_class("dim-label");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    head.append(&to_set);
    head.append(&title);
    head.append(&hint);
    column.append(&head);
    column.append(&tidy::set(state, Rc::new(card), Rc::new(twins), Some(settled)));
    let after = gtk::Label::new(Some("A frame you keep goes back to its moment."));
    after.add_css_class("dim-label");
    after.add_css_class("caption");
    after.set_xalign(0.0);
    column.append(&after);

    let board = &state.loupe.band.choosing.board;
    board.set_child(Some(&column));
    board.set_visible(true);
    to_set.grab_focus();
}

pub(super) fn hide(state: &App) {
    let board = &state.loupe.band.choosing.board;
    board.set_visible(false);
    board.set_child(gtk::Widget::NONE);
}

fn card(state: &App, library: &Library, photos: Vec<Photo>) -> shared::Card {
    let scale = state.libraries.scale.get();
    let notes = photos.iter().map(|photo| (photo.id, shared::unusable(photo, &scale).into_iter().collect())).collect();
    shared::Card {
        key: String::new(),
        kind: "unusable",
        keep: Vec::new(),
        why: String::new(),
        settle: photos.iter().map(|photo| shared::unusable_key(library, photo)).collect(),
        notes,
        photos,
    }
}
