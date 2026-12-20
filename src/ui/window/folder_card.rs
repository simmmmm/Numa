use super::*;
use numa::io::folder_card::{self as core, Card};

pub(super) const TILE: f32 = 168.0;

const GAP: i32 = 2;

pub(super) const NAME_CHARS: i32 = 18;
pub(super) const FACTS_CHARS: i32 = 20;

thread_local! {

    static PICTURES: RefCell<HashMap<PathBuf, gtk::gdk::Texture>> = RefCell::new(HashMap::new());

    static REFRESHING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn kept(library: i64) -> Option<Card> {
    core::kept(&core::dir(), library)
}

fn show_picture(picture: &gtk::Picture, library: i64, shot: &core::Shot) {
    let path = core::picture(&core::dir(), library, shot);
    if let Some(known) = PICTURES.with(|pictures| pictures.borrow().get(&path).cloned()) {
        picture.set_paintable(Some(&known));
        return;
    }
    let picture = picture.downgrade();
    glib::spawn_future_local(async move {
        let read = path.clone();
        let Ok(Some(square)) = gio::spawn_blocking(move || {
            let whole = image::open(&read).ok()?;
            let side = whole.width().min(whole.height());
            let edge = (TILE * 2.0) as u32;
            let square = whole.crop_imm((whole.width() - side) / 2, (whole.height() - side) / 2, side, side);
            Some(square.resize_exact(edge, edge, image::imageops::FilterType::Triangle).to_rgb8())
        })
        .await
        else {
            return;
        };
        let made = render_loop::texture_from(&square);
        PICTURES.with(|pictures| pictures.borrow_mut().insert(path, made.clone()));
        if let Some(picture) = picture.upgrade() {
            picture.set_paintable(Some(&made));
        }
    });
}

fn cells(count: usize) -> &'static [(i32, i32, i32, i32)] {
    match count {
        1 => &[(0, 0, 2, 2)],
        2 => &[(0, 0, 1, 2), (1, 0, 1, 2)],
        3 => &[(0, 0, 1, 2), (1, 0, 1, 1), (1, 1, 1, 1)],
        _ => &[(0, 0, 1, 1), (1, 0, 1, 1), (0, 1, 1, 1), (1, 1, 1, 1)],
    }
}

pub(super) fn mosaic_of(covers: &[(std::path::PathBuf, i64, Option<String>)], side: f32) -> gtk::Overlay {
    let pictures: Vec<gtk::Picture> = covers
        .iter()
        .take(places::FAN_SIZE)
        .map(|cover| {
            let picture = gtk::Picture::new();
            picture.set_paintable(places::texture(cover, (side * 2.0) as u32).as_ref());
            picture
        })
        .collect();
    let made = mosaic(&pictures, side);
    if pictures.is_empty() {
        made.add_css_class("folder-mosaic-empty");
    }
    made
}

pub(super) fn mosaic(pictures: &[gtk::Picture], side: f32) -> gtk::Overlay {
    let grid = gtk::Grid::new();
    grid.set_row_spacing(GAP as u32);
    grid.set_column_spacing(GAP as u32);
    grid.set_row_homogeneous(true);
    grid.set_column_homogeneous(true);
    for (picture, &(column, row, width, height)) in pictures.iter().zip(cells(pictures.len())) {
        picture.set_content_fit(gtk::ContentFit::Cover);
        grid.attach(picture, column, row, width, height);
    }
    let square = gtk::Box::new(gtk::Orientation::Vertical, 0);
    square.set_size_request(side as i32, side as i32);
    let sized = gtk::Overlay::new();
    sized.add_css_class("folder-mosaic");
    sized.set_overflow(gtk::Overflow::Hidden);
    sized.set_child(Some(&square));
    sized.add_overlay(&grid);
    sized.set_clip_overlay(&grid, true);
    sized
}

pub(super) fn build(state: &App, library: &Library, card: Option<Card>, year: Option<i64>) -> (gtk::Box, gtk::Overlay) {
    let card = card.unwrap_or_default();
    let pictures: Vec<gtk::Picture> = card
        .mosaic
        .iter()
        .map(|shot| {
            let picture = gtk::Picture::new();
            show_picture(&picture, library.id, shot);
            picture
        })
        .collect();
    let sized = mosaic(&pictures, TILE);
    let photo = gtk::Overlay::new();
    photo.set_halign(gtk::Align::Center);
    photo.set_child(Some(&sized));

    let name_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    name_row.set_halign(gtk::Align::Center);
    if home_sync::is_home(state, library.id) {
        let house = gtk::Image::from_icon_name("go-home-symbolic");
        house.set_tooltip_text(Some(home::NUMA_HOME));
        name_row.append(&house);
    }
    let name = gtk::Label::new(Some(&library.label()));
    name.add_css_class("heading");
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_max_width_chars(NAME_CHARS);
    name_row.append(&name);

    let facts = gtk::Label::new(Some(&card.facts(year).replacen(" \u{b7} ", "\n", 1)));
    facts.add_css_class("caption");
    facts.add_css_class("dim-label");
    facts.add_css_class("numeric");

    facts.set_wrap(true);
    facts.set_justify(gtk::Justification::Center);
    facts.set_max_width_chars(FACTS_CHARS);

    let inside = gtk::Box::new(gtk::Orientation::Vertical, 4);
    inside.set_size_request(TILE as i32, -1);
    inside.append(&photo);
    inside.append(&name_row);
    inside.append(&facts);

    (inside, photo)
}

pub(super) fn not_connected(photo: &gtk::Overlay) {
    let pill = gtk::Label::new(Some("Not connected"));
    pill.add_css_class("photo-pill");
    pill.set_halign(gtk::Align::End);
    pill.set_valign(gtk::Align::Start);
    pill.set_margin_end(24);
    pill.set_margin_top(8);
    photo.add_overlay(&pill);
}

pub(super) fn refresh(state: &App, libraries: Vec<Library>) {
    if REFRESHING.with(|refreshing| refreshing.replace(true)) {
        return;
    }
    let state = state.clone();
    glib::spawn_future_local(async move {
        let changed = gio::spawn_blocking(move || {
            let Ok(catalog) = numa::io::catalog::Catalog::open_default() else { return false };
            let root = core::dir();
            let mut changed = false;
            for library in libraries.iter().filter(|library| library.path.exists()) {

                let Ok((card, made)) = core::read_shown(&catalog, library.id, &Default::default(), &root) else {
                    continue;
                };
                if core::kept(&root, library.id).as_ref() != Some(&card) || made > 0 {
                    let _ = core::keep(&root, library.id, &card);
                    changed = true;
                }
            }
            changed
        })
        .await
        .unwrap_or(false);
        if changed {
            PICTURES.with(|pictures| pictures.borrow_mut().clear());
            match state.stack.visible_child_name().as_deref() {
                Some("libraries") => folders::show_folders(&state),
                Some("today") => today::show(&state),
                _ => {}
            }
        }
        REFRESHING.with(|refreshing| refreshing.set(false));
    });
}
