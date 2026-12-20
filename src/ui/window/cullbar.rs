use super::*;

pub(super) fn glyph(icon: &str, tip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(tip));
    button.update_property(&[gtk::accessible::Property::Label(tip)]);
    button
}

fn hairline() -> gtk::Separator {
    let line = gtk::Separator::new(gtk::Orientation::Vertical);
    line.set_margin_start(6);
    line.set_margin_end(6);
    line
}

fn stars() -> gtk::Box {
    let stars = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    stars.add_css_class("bar-rating");
    stars.update_property(&[gtk::accessible::Property::Label("Rating")]);
    let paint = |stars: &gtk::Box, filled: i32| {
        let mut child = stars.first_child();
        let mut at = 1;
        while let Some(star) = child.and_downcast::<gtk::Button>() {
            star.set_icon_name(if at <= filled { "starred-symbolic" } else { "non-starred-symbolic" });
            match at <= filled {
                true => star.add_css_class("rated"),
                false => star.remove_css_class("rated"),
            }
            at += 1;
            child = star.next_sibling();
        }
    };
    for value in 1..=5i32 {
        let star = glyph(
            "non-starred-symbolic",
            &match value {
                1 => "1 Star (1)".to_string(),
                n => format!("{n} Stars ({n})"),
            },
        );
        star.set_action_name(Some("win.photo-rate"));
        star.set_action_target_value(Some(&value.to_variant()));
        let hover = gtk::EventControllerMotion::new();
        hover.connect_enter(glib::clone!(
            #[weak]
            stars,
            move |_, _, _| paint(&stars, value)
        ));
        star.add_controller(hover);
        stars.append(&star);
    }
    let leave = gtk::EventControllerMotion::new();
    leave.connect_leave(move |leave| {
        if let Some(stars) = leave.widget().and_downcast::<gtk::Box>() {
            paint(&stars, 0);
        }
    });
    stars.add_controller(leave);
    stars
}

thread_local! {

    static ORGANISE: gio::Menu = gio::Menu::new();
}

pub(super) fn organise_menu() -> gio::Menu {
    ORGANISE.with(Clone::clone)
}

fn word_menu(name: &str, tip: &str) -> gtk::MenuButton {
    let button = gtk::MenuButton::new();
    button.set_label(name);
    button.set_has_frame(false);
    button.set_always_show_arrow(false);
    button.set_tooltip_text(Some(tip));
    button
}

fn keyed(menu: &gio::Menu, label: &str, action: &str, target: &str, key: &str) {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), Some(&target.to_variant()));
    item.set_attribute_value("accel", Some(&key.to_variant()));
    menu.append_item(&item);
}

fn mark_menu(stars: bool) -> gio::Menu {
    let menu = gio::Menu::new();
    if stars {
        let rating = gio::Menu::new();
        for value in (1..=5i32).rev() {
            let item = gio::MenuItem::new(Some(&stars_name(value)), None);
            item.set_action_and_target_value(Some("win.photo-rate"), Some(&value.to_variant()));
            item.set_attribute_value("accel", Some(&value.to_string().to_variant()));
            rating.append_item(&item);
        }
        menu.append_section(None, &rating);
    }
    let flags = gio::Menu::new();
    keyed(&flags, "Pick", "win.photo-flag", "pick", "p");
    keyed(&flags, "Reject", "win.photo-flag", "reject", "x");
    keyed(&flags, "Clear Flag", "win.photo-flag", "none", "u");
    menu.append_section(None, &flags);
    let labels = gio::Menu::new();
    for label in Label::ALL.into_iter().chain([Label::None]) {
        let key = label.key().map(|key| key.to_string()).unwrap_or_default();
        keyed(&labels, label.word(), "win.photo-label", label.name(), &key);
    }
    menu.append_section(None, &labels);
    let none = gio::Menu::new();
    let item = gio::MenuItem::new(Some("No Rating"), None);
    item.set_action_and_target_value(Some("win.photo-rate"), Some(&0i32.to_variant()));
    item.set_attribute_value("accel", Some(&"0".to_variant()));
    none.append_item(&item);
    menu.append_section(None, &none);
    menu
}

fn stars_name(value: i32) -> String {
    match value {
        0 => "No Rating".to_string(),
        1 => "1 Star".to_string(),
        n => format!("{n} Stars"),
    }
}

pub(super) fn edits_menu(state: &App) -> gio::Menu {
    let edits = gio::Menu::new();
    edits.append(Some("Copy Settings"), Some("win.photo-copy"));
    edits.append(Some("Paste Settings"), Some("win.photo-paste"));
    edits.append(Some("Choose What to Paste…"), Some("win.photo-paste-choose"));
    edits.append_submenu(Some("Apply Preset"), &state.copy_paste.presets_menu);
    edits
}

fn refill_organise(state: &App) {
    let chosen = state.grid.wall.chosen();
    ORGANISE.with(|menu| {
        menu.remove_all();
        menu.append_section(None, &state.libraries.albums_menu);
        let moves = gio::Menu::new();
        if move_library::offered(state) {
            moves.append(Some("Move to Library…"), Some("win.photo-move-library"));
        }
        if chosen >= 2 {
            let merges = gio::Menu::new();
            merges.append(Some("Merge to HDR"), Some("merge.hdr"));
            merges.append(Some("Merge for Less Noise"), Some("merge.less-noise"));
            merges.append(Some("Merge to Long Exposure"), Some("merge.long-exposure"));
            moves.append_submenu(Some("Merge"), &merges);
        }
        moves.append(Some("Adjust Date and Time…"), Some("win.photo-time"));
        if home::account(state).signed_in() {
            moves.append(Some(&format!("{}…", home::SEND_HOME)), Some("win.photo-send-home"));
        }
        menu.append_section(None, &moves);
        let names = gio::Menu::new();
        names.append(Some("Copy File Names"), Some("win.copy-names"));
        menu.append_section(None, &names);
    });
}

pub(super) fn install(state: &App, window: &adw::ApplicationWindow) {
    let compare = gio::SimpleAction::new("photo-compare", None);
    compare.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, _| open_compare(&state)
    ));
    window.add_action(&compare);

    let send = gio::SimpleAction::new("photo-send-home", None);
    send.connect_activate(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move |_, _| {
            home::choose_home(&state);
            export_selection(&state, &window);
        }
    ));
    window.add_action(&send);
    move_library::install(state, window);
}

pub(super) fn build(state: &App) -> gtk::ActionBar {
    let bar = gtk::ActionBar::new();
    bar.set_revealed(false);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.set_center_widget(Some(&row));

    let count = gtk::Label::new(None);
    count.add_css_class("heading");
    count.add_css_class("numeric");
    count.set_margin_start(6);
    count.set_margin_end(4);
    row.append(&count);
    let line = hairline();
    row.append(&line);
    let stars = stars();
    row.append(&stars);
    row.append(&hairline());

    let mark = word_menu("Mark", "Pick, Reject, a colour label, or none");
    let edits = word_menu("Edits", "Copy and paste settings, or apply a preset");
    edits.set_menu_model(Some(&edits_menu(state)));
    let organise = word_menu("Organise", "Albums, folders, merges and dates");
    for menu in [&mark, &edits, &organise] {
        back_to_grid(state, menu);
        row.append(menu);
    }

    let compare = gtk::Button::with_label("Compare");
    compare.add_css_class("flat");
    compare.set_action_name(Some("win.photo-compare"));
    compare.set_tooltip_text(Some("Compare two to four side by side (C)"));
    row.append(&compare);

    let trash = glyph("user-trash-symbolic", "Move to Trash… (Delete)");
    trash.set_action_name(Some("win.photo-delete"));
    row.append(&trash);

    let export = gtk::Button::new();
    primary(&export);
    export.set_margin_start(6);
    export.set_tooltip_text(Some("Export the selection, choosing how"));
    export.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |button| export_selection(&state, button)
    ));
    row.append(&export);

    let merges = merge_actions(state);
    bar.connect_realize(glib::clone!(
        #[strong]
        merges,
        move |bar| {
            if let Some(page) = bar.parent() {
                page.insert_action_group("merge", Some(&merges.0));
            }
        }
    ));

    let folds = Folds {
        stars: stars.clone(),
        compare: compare.clone(),
        mark: mark.clone(),
        edits: edits.clone(),
        organise: organise.clone(),
    };
    let fit = folding(state, &bar, folds);

    let update = Rc::new(glib::clone!(
        #[strong]
        fit,
        #[weak]
        bar,
        #[weak]
        count,
        #[weak]
        export,
        #[strong]
        state,
        move || {
            let chosen = state.grid.wall.chosen();
            let number = places::grouped(chosen as i64);
            count.set_text(&format!("{number} chosen"));
            refill_organise(&state);
            for (action, burst) in &merges.1 {
                action.set_enabled(can_merge(&state, *burst));
            }
            export.set_label(&format!("Export {number}…"));

            bar.set_revealed(chosen > 0 && !state.loupe.reveal.reveals_child());
            fit();
        }
    ));
    state.grid.wall.connect_selection_changed(glib::clone!(
        #[strong]
        update,
        move |_| update()
    ));
    state.loupe.reveal.connect_reveal_child_notify(move |_| update());
    keep_focus(bar.upcast_ref());
    lift_toasts(state, &bar);
    bar
}

fn lift_toasts(state: &App, bar: &gtk::ActionBar) {
    let lift = glib::clone!(
        #[strong(rename_to = toasts)]
        state.toasts,
        move |bar: &gtk::ActionBar| {
            if bar.is_revealed() && bar.is_mapped() {
                toasts.add_css_class("over-bar");
            } else {
                toasts.remove_css_class("over-bar");
            }
        }
    );
    bar.connect_revealed_notify(lift.clone());
    bar.connect_map(lift.clone());
    bar.connect_unmap(lift);
}

type Merges = Rc<(gio::SimpleActionGroup, Vec<(gio::SimpleAction, Option<burst::Mode>)>)>;

fn merge_actions(state: &App) -> Merges {
    let group = gio::SimpleActionGroup::new();
    let mut merges = Vec::new();
    for (name, burst) in [
        ("hdr", None),
        ("less-noise", Some(burst::Mode::LessNoise)),
        ("long-exposure", Some(burst::Mode::LongExposure)),
    ] {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(glib::clone!(
            #[strong]
            state,
            move |_, _| merge_selection(&state, burst)
        ));
        group.add_action(&action);
        merges.push((action, burst));
    }
    Rc::new((group, merges))
}

struct Folds {
    stars: gtk::Box,
    compare: gtk::Button,
    mark: gtk::MenuButton,
    edits: gtk::MenuButton,
    organise: gtk::MenuButton,
}

const MENUS: [(&str, &str); 3] =
    [("Mark", "emoji-flags-symbolic"), ("Edits", "numa-sliders-symbolic"), ("Organise", "folder-symbolic")];

fn folding(state: &App, bar: &gtk::ActionBar, folds: Folds) -> Rc<dyn Fn()> {
    let fit: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        bar,
        #[strong]
        state,
        move || fold(&bar, state.grid.wall.chosen(), &folds)
    ));

    let again = fit.clone();
    bar.connect_realize(move |bar| {
        let Some(over) = bar.parent().and_downcast::<gtk::Overlay>() else { return };
        let (fit, width) = (again.clone(), Rc::new(Cell::new(0)));
        over.connect_get_child_position(move |over, _| {
            if over.width() != width.replace(over.width()) {
                let fit = fit.clone();
                glib::idle_add_local_once(move || fit());
            }
            None
        });
    });
    fit
}

fn fold(bar: &gtk::ActionBar, chosen: usize, folds: &Folds) {
    let room = bar.parent().map_or(0, |page| page.width() - 2 * 16);
    let wide = |bar: &gtk::ActionBar| room <= 0 || bar.measure(gtk::Orientation::Horizontal, -1).1 <= room;
    let menus = [&folds.mark, &folds.edits, &folds.organise];
    let words = |on: bool| {
        for (menu, (word, icon)) in menus.iter().zip(MENUS) {
            if on {
                menu.set_label(word);
            } else {
                menu.set_icon_name(icon);
            }
            menu.update_property(&[gtk::accessible::Property::Label(word)]);
        }
    };
    words(true);
    folds.stars.set_visible(true);
    folds.compare.set_visible(chosen >= 2);
    folds.compare.set_sensitive((2..=4).contains(&chosen));
    let organise = gio::Menu::new();
    organise.append_section(None, &organise_menu());
    folds.organise.set_menu_model(Some(&organise));
    folds.mark.set_menu_model(Some(&mark_menu(false)));
    if wide(bar) {
        return;
    }
    words(false);
    if folds.compare.is_visible() && !wide(bar) {
        folds.compare.set_visible(false);
        let compare = gio::Menu::new();
        compare.append(Some("Compare"), Some("win.photo-compare"));
        organise.append_section(None, &compare);
    }
    if !wide(bar) {
        folds.stars.set_visible(false);
        folds.mark.set_menu_model(Some(&mark_menu(true)));
    }
}

pub(super) fn back_to_grid(state: &App, button: &gtk::MenuButton) {
    button.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |button| {
            if !button.is_active() && state.stack.visible_child_name().as_deref() == Some("library") {

                let wall = state.grid.wall.clone();
                glib::idle_add_local_once(move || {
                    wall.grab_focus();
                });
            }
        }
    ));
}

pub(super) fn keep_focus(root: &gtk::Widget) {
    if root.is::<gtk::Button>() {
        root.set_focus_on_click(false);
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        keep_focus(&widget);
        child = widget.next_sibling();
    }
}
