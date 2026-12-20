use super::*;

pub(super) const ROWS: [&str; 1] = ["marks"];

pub(super) struct MenuMarks {
    pub(super) rows: [gtk::Box; 1],
    stars: Vec<gtk::Button>,
    flags: Vec<(gtk::Button, Flag)>,
    labels: Vec<(gtk::Button, Label)>,
}

pub(super) fn section() -> gio::Menu {
    let section = gio::Menu::new();
    for id in ROWS {
        let item = gio::MenuItem::new(None, None);
        item.set_attribute_value("custom", Some(&id.to_variant()));
        section.append_item(&item);
    }
    section
}

fn row(name: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.add_css_class("bar-rating");
    row.add_css_class("menu-marks");
    row.update_property(&[gtk::accessible::Property::Label(name)]);
    row
}

pub(super) fn build(state: &App, popover: &gtk::PopoverMenu) -> Rc<MenuMarks> {
    let marks_row = row("Rating, flag and colour label");
    let gap = || {
        let line = gtk::Separator::new(gtk::Orientation::Vertical);
        line.set_margin_start(4);
        line.set_margin_end(4);
        line
    };
    let stars_row = &marks_row;
    let stars: Vec<gtk::Button> = (1..=5)
        .map(|n| {
            let tip = if n == 1 { "1 Star (1)".to_string() } else { format!("{n} Stars ({n})") };
            let star = cullbar::glyph("non-starred-symbolic", &tip);
            stars_row.append(&star);
            star
        })
        .collect();
    marks_row.append(&gap());
    let flags_row = &marks_row;
    let flags: Vec<(gtk::Button, Flag)> =
        [("emoji-flags-symbolic", "Pick (P)", Flag::Picked), ("window-close-symbolic", "Reject (X)", Flag::Rejected)]
            .into_iter()
            .map(|(icon, tip, flag)| {
                let flag_button = cullbar::glyph(icon, tip);
                if flag == Flag::Picked {
                    flag_button.add_css_class("flag-pick");
                }
                flags_row.append(&flag_button);
                (flag_button, flag)
            })
            .collect();
    marks_row.append(&gap());
    let labels_row = &marks_row;
    let labels: Vec<(gtk::Button, Label)> = Label::ALL
        .into_iter()
        .map(|label| {
            let dot = cullbar::glyph(
                "media-record-symbolic",
                &format!("{} ({})", label.word(), label.key().unwrap_or_default()),
            );
            dot.add_css_class("label-dot");
            dot.add_css_class(&format!("label-{}", label.name()));
            labels_row.append(&dot);
            (dot, label)
        })
        .collect();

    let marks = Rc::new(MenuMarks { rows: [marks_row.clone()], stars, flags, labels });
    for (index, star) in marks.stars.iter().enumerate() {
        let value = index as i32 + 1;
        star.connect_clicked(glib::clone!(
            #[strong]
            state,
            #[weak]
            popover,
            move |star| {

                let now = common(&state, |photo| photo.rating);
                let stars = if now == Some(value as u8) { 0 } else { value };
                popover.popdown();
                let _ = star.activate_action("win.photo-rate", Some(&stars.to_variant()));
            }
        ));
    }
    for (flag_button, flag) in &marks.flags {
        let flag = *flag;
        flag_button.connect_clicked(glib::clone!(
            #[strong]
            state,
            #[weak]
            popover,
            move |flag_button| {
                let flag = match toggled(&state, &selected_ids(&state), Action::Flag(flag)) {
                    Action::Flag(Flag::Picked) => "pick",
                    Action::Flag(Flag::Rejected) => "reject",
                    _ => "none",
                };
                popover.popdown();
                let _ = flag_button.activate_action("win.photo-flag", Some(&flag.to_variant()));
            }
        ));
    }
    for (dot, label) in &marks.labels {
        let name = label.name();
        dot.connect_clicked(glib::clone!(
            #[weak]
            popover,
            move |dot| {

                popover.popdown();
                let _ = dot.activate_action("win.photo-label", Some(&name.to_variant()));
            }
        ));
    }
    for (row, id) in marks.rows.iter().zip(ROWS) {
        if !popover.add_child(row, id) {
            log::error!("the photo menu has no place {id}");
        }
    }
    marks
}

fn common<T: PartialEq>(state: &App, of: impl Fn(&numa::io::catalog::Photo) -> T) -> Option<T> {
    let cards = state.grid.cards.borrow();
    let mut values = selected_ids(state).into_iter().filter_map(|id| cards.get(&id).map(&of));
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

fn lit(widget: &gtk::Button, on: bool) {
    match on {
        true => widget.add_css_class("rated"),
        false => widget.remove_css_class("rated"),
    }
    widget.update_state(&[gtk::accessible::State::Pressed(if on {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    })]);
}

impl MenuMarks {

    pub(super) fn paint(&self, state: &App) {
        let rating = common(state, |photo| photo.rating).unwrap_or(0);
        for (index, star) in self.stars.iter().enumerate() {
            let on = (index as u8) < rating;
            star.set_icon_name(if on { "starred-symbolic" } else { "non-starred-symbolic" });
            lit(star, on);
        }
        let flag = common(state, |photo| photo.flag);
        for (button, which) in &self.flags {
            lit(button, *which != Flag::None && flag == Some(*which));
        }

        let rejected = flag == Some(Flag::Rejected);
        for (button, which) in &self.flags {
            match rejected && *which == Flag::Rejected {
                true => button.add_css_class("rejected"),
                false => button.remove_css_class("rejected"),
            }
        }
        let label = common(state, |photo| photo.label);
        for (dot, which) in &self.labels {
            let on = label == Some(*which);
            match on {
                true => dot.add_css_class("labelled"),
                false => dot.remove_css_class("labelled"),
            }
            dot.update_state(&[gtk::accessible::State::Pressed(if on {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
        }
    }
}

const COPY_ROW: &str = "copy-split";

pub(super) fn copy_section() -> gio::Menu {
    let section = gio::Menu::new();
    let item = gio::MenuItem::new(None, None);
    item.set_attribute_value("custom", Some(&COPY_ROW.to_variant()));
    section.append_item(&item);
    section
}

pub(super) fn copy_row(state: &App, popover: &gtk::PopoverMenu) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.add_css_class("copy-split");
    let words = gtk::Button::with_label("");
    words.add_css_class("flat");
    words.set_hexpand(true);
    if let Some(label) = words.child().and_downcast::<gtk::Label>() {
        label.set_xalign(0.0);
    }
    let sizes = gtk::MenuButton::new();
    sizes.set_icon_name("go-next-symbolic");
    sizes.add_css_class("flat");
    sizes.set_direction(gtk::ArrowType::Right);
    sizes.set_menu_model(Some(&copy_menu()));
    sizes.set_tooltip_text(Some("Copy Size"));
    sizes.update_property(&[gtk::accessible::Property::Label("Copy Size")]);
    row.append(&words);
    row.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    row.append(&sizes);
    let say = glib::clone!(
        #[strong]
        state,
        #[weak]
        words,
        #[weak]
        row,
        move || {
            words.set_label(&format!("Copy \u{b7} {} px", exporting::copy_edge(&state.catalog)));
            row.set_visible(state.export.copy.is_enabled());
        }
    );
    say();
    let again = say.clone();
    state.export.copy.connect_notify_local(Some("state"), move |_, _| again());
    popover.connect_show(move |_| say());
    words.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        popover,
        move |_| {
            popover.popdown();
            state.export.copy.activate(Some(&exporting::copy_edge(&state.catalog).to_variant()));
        }
    ));

    state.export.copy.connect_activate(glib::clone!(
        #[weak]
        popover,
        move |_, _| popover.popdown()
    ));
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        sizes,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| match key {
            gtk::gdk::Key::Right | gtk::gdk::Key::KP_Right => {
                sizes.popup();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    ));
    words.add_controller(keys);
    if !popover.add_child(&row, COPY_ROW) {
        log::warn!("the menu has no place for its Copy row");
    }
}
