use super::*;

thread_local! {
    static SHOT: Tile = Tile::new();
}

struct Tile {
    root: gtk::Box,
    stack: gtk::Stack,
    review: gtk::Button,
    picture: gtk::Picture,
    name: gtk::Label,
    words: gtk::Label,
    marks: gtk::Box,
    stars: Vec<gtk::Button>,
    pick: gtk::Button,
    reject: gtk::Button,

    id: Cell<Option<i64>>,
}

impl Tile {
    fn new() -> Tile {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);

        let review = gtk::Button::new();
        review.set_child(Some(&picture));
        review.add_css_class("flat");
        review.set_vexpand(true);
        review.set_tooltip_text(Some("Review in the Loupe"));
        review.update_property(&[gtk::accessible::Property::Label("Review in the Loupe")]);

        let name = gtk::Label::new(None);
        name.add_css_class("caption");
        name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        name.set_xalign(0.0);
        let words = gtk::Label::new(None);
        words.add_css_class("caption-heading");
        words.set_xalign(0.0);
        words.set_wrap(true);

        let marks = gtk::Box::new(gtk::Orientation::Vertical, 0);
        marks.add_css_class("bar-rating");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let stars: Vec<gtk::Button> = (1..=5)
            .map(|value: u8| {
                let star = gtk::Button::from_icon_name("non-starred-symbolic");
                star.add_css_class("flat");
                star.set_tooltip_text(Some(&match value {
                    1 => "1 Star".to_string(),
                    n => format!("{n} Stars"),
                }));
                row.append(&star);
                star
            })
            .collect();
        marks.append(&row);
        let flags = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let pick = gtk::Button::from_icon_name("emoji-flags-symbolic");
        pick.set_tooltip_text(Some("Pick"));
        pick.add_css_class("flag-pick");
        let reject = gtk::Button::from_icon_name("window-close-symbolic");
        reject.set_tooltip_text(Some("Reject"));
        for button in [&pick, &reject] {
            button.add_css_class("flat");
            flags.append(button);
        }
        marks.append(&flags);

        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        card.add_css_class("photo-card");
        card.append(&name);
        card.append(&words);
        card.append(&marks);

        let shot = gtk::Box::new(gtk::Orientation::Vertical, 8);
        shot.append(&review);
        shot.append(&card);
        let empty = gtk::Label::new(Some("The last shot shows here"));
        empty.add_css_class("dim-label");
        empty.set_wrap(true);
        empty.set_justify(gtk::Justification::Center);
        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&shot, Some("shot"));

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("live-pane");
        root.add_css_class("live-shot");
        root.append(&stack);
        stack.set_vexpand(true);
        Tile { root, stack, review, picture, name, words, marks, stars, pick, reject, id: Cell::new(None) }
    }
}

pub(super) fn shot_tile(state: &App) -> gtk::Box {
    SHOT.with(|tile| {
        for (at, star) in tile.stars.iter().enumerate() {
            let value = at as u8 + 1;
            star.connect_clicked(glib::clone!(
                #[strong]
                state,
                move |_| mark(&state, Action::Rate(value))
            ));
        }
        for (button, flag) in [(&tile.pick, Flag::Picked), (&tile.reject, Flag::Rejected)] {
            button.connect_clicked(glib::clone!(
                #[strong]
                state,
                move |_| mark(&state, Action::Flag(flag))
            ));
        }
        tile.review.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| {
                if let Some(id) = SHOT.with(|tile| tile.id.get()) {
                    review(&state, id);
                }
            }
        ));
        tile.root.clone()
    })
}

pub(super) fn show_shot(state: &App) {
    let photo = last_shot().and_then(|id| state.grid.cards.borrow().get(&id).cloned());
    SHOT.with(|tile| {
        let Some(photo) = photo else {
            tile.id.set(None);
            tile.picture.set_paintable(None::<&gtk::gdk::Paintable>);
            tile.stack.set_visible_child_name("empty");
            return;
        };
        let id = photo.id;
        tile.stack.set_visible_child_name("shot");
        if tile.id.replace(Some(id)) != Some(id) {
            tile.picture.set_paintable(None::<&gtk::gdk::Paintable>);
            let picture = tile.picture.clone();
            thumbnail::load_thumbnail_first(
                &photo.path,
                photo.mtime,
                GRID_THUMB_EDGE,
                None,
                move || SHOT.with(|tile| tile.id.get() == Some(id)),
                move |texture| picture.set_paintable(Some(&texture)),
            );
        }
        tile.name.set_label(&photo.path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default());
        let words = judged(&photo, &state.libraries.scale.get());
        tile.words.set_visible(!words.is_empty());
        tile.words.set_label(&words);
        for (at, star) in tile.stars.iter().enumerate() {
            let filled = (at as u8) < photo.rating;
            star.set_icon_name(if filled { "starred-symbolic" } else { "non-starred-symbolic" });
            set_class(star, "rated", filled);
        }
        set_class(&tile.pick, "rated", photo.flag == Flag::Picked);
        set_class(&tile.reject, "rejected", photo.flag == Flag::Rejected);
        set_class(&tile.marks, "rejected", photo.flag == Flag::Rejected);
    });
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    match on {
        true => widget.add_css_class(class),
        false => widget.remove_css_class(class),
    }
}

fn mark(state: &App, action: Action) {
    let Some(id) = SHOT.with(|tile| tile.id.get()) else { return };
    let action = toggled(state, &[id], action);
    apply_to_ids(state, &[id], action);
    show_shot(state);
}

fn judged(photo: &Photo, scale: &numa_cull::Scale) -> String {
    if photo.sharpness.is_none() {
        return String::new();
    }
    let soft = numa::io::notes::issues(photo, scale).iter().any(|issue| issue.starts_with("soft"));
    words(soft, photo.raw_clipped.or(photo.blown))
}

fn words(soft: bool, blown: Option<f32>) -> String {
    let mut words = Vec::new();
    if soft {
        words.push("Soft".to_string());
    }

    if let Some(share) = blown.map(|share| (share * 100.0).round()).filter(|share| *share >= 1.0) {
        words.push(format!("{share:.0}% blown"));
    }
    words.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_applies() {
        assert_eq!(words(false, None), "");
        assert_eq!(words(false, Some(0.004)), "");
        assert_eq!(words(true, Some(0.0)), "Soft");
        assert_eq!(words(false, Some(0.021)), "2% blown");
        assert_eq!(words(true, Some(0.15)), "Soft · 15% blown");
    }
}
