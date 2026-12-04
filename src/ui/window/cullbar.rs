use super::*;

fn flag_buttons(state: &App) -> Vec<gtk::Button> {
    [
        ("Pick", "emoji-flags-symbolic", "Pick (P), again to clear", Flag::Picked),
        ("Reject", "window-close-symbolic", "Reject (X), again to clear", Flag::Rejected),
    ]
    .into_iter()
    .map(|(label, icon, tip, flag)| {
        let button = gtk::Button::new();
        button.set_child(Some(&labelled(label, icon)));
        button.add_css_class("flat");
        button.set_tooltip_text(Some(tip));
        button.connect_clicked(glib::clone!(
            #[strong] state,
            move |_| apply_to_selection(&state, toggled(&state, &selected_ids(&state), Action::Flag(flag)))
        ));
        button
    })
    .collect()
}

pub(super) fn build(state: &App) -> gtk::ActionBar {
    let bar = gtk::ActionBar::new();
    bar.set_revealed(false);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bar.set_center_widget(Some(&row));

    let clear = gtk::Button::from_icon_name("edit-clear-all-symbolic");
    clear.add_css_class("flat");
    clear.set_tooltip_text(Some("Clear (Esc)"));
    clear.connect_clicked(glib::clone!(
        #[strong] state,
        move |_| state.grid.wall.unpick()
    ));
    let count = gtk::Label::new(None);
    count.add_css_class("heading");
    count.add_css_class("numeric");
    count.set_margin_start(4);
    count.set_margin_end(10);
    row.append(&clear);
    row.append(&count);

    let everything = gtk::Button::with_label("Select All");
    everything.set_tooltip_text(Some("Select All (Ctrl+A)"));
    everything.connect_clicked(glib::clone!(
        #[strong] state,
        move |_| state.grid.wall.select_all()
    ));
    let chip = chip_row();
    chip.set_valign(gtk::Align::Center);
    chip.set_margin_end(4);
    chip.append(&everything);
    row.append(&chip);

    let mut acts: Vec<gtk::Widget> = Vec::new();

    let rate = rate_button("win.photo-rate");
    back_to_grid(state, &rate);
    row.append(&rate);
    acts.push(rate.clone().upcast());
    let flags = flag_buttons(state);
    for button in &flags {
        row.append(button);
        acts.push(button.clone().upcast());
    }
    let label = label_button();
    row.append(&label);
    acts.push(label.clone().upcast());
    let line = gtk::Separator::new(gtk::Orientation::Vertical);
    line.set_margin_start(6);
    line.set_margin_end(6);
    row.append(&line);
    acts.push(line.clone().upcast());

    let paste = gtk::Button::with_label("Paste Settings");
    paste.add_css_class("flat");
    paste.set_action_name(Some("win.photo-paste"));

    paste.set_tooltip_text(Some(
        "Paste the settings copied with Copy Settings — a photograph's right-click menu, or Ctrl+C in the editor — onto the selection (Ctrl+V)",
    ));
    row.append(&paste);
    let album = album_button(state);
    back_to_grid(state, &album);
    row.append(&album);

    acts.push(paste.clone().upcast());

    let (merge, merges) = merge_button(state, &bar);
    row.append(&merge);

    let export = gtk::Button::new();
    export.set_tooltip_text(Some("Export the selection, choosing how"));
    export.connect_clicked(glib::clone!(
        #[strong] state,
        move |button| export_selection(&state, button)
    ));
    let more = more_button(state);
    acts.extend([merge.clone().upcast(), export.clone().upcast(), more.clone().upcast()]);

    row.append(&more);
    row.append(&export);

    let folds = Rc::new(vec![
        Fold { widget: paste.clone().upcast(), chosen: true, item: Folded::Item("Paste Settings", "win.photo-paste", None) },
        Fold { widget: line.clone().upcast(), chosen: true, item: Folded::Nothing },
        Fold { widget: merge.clone().upcast(), chosen: true, item: Folded::Menu("Merge", merge.menu_model()) },
        Fold { widget: label.clone().upcast(), chosen: true, item: Folded::Menu("Colour Label", label.menu_model()) },
        Fold { widget: album.clone().upcast(), chosen: true, item: Folded::Albums },
        Fold { widget: chip.clone().upcast(), chosen: false, item: Folded::Item("Select All", "fold.select-all", None) },
        Fold { widget: rate.clone().upcast(), chosen: true, item: Folded::Menu("Rate", rate.menu_model()) },
        Fold { widget: flags[1].clone().upcast(), chosen: true, item: Folded::Item("Reject", "win.photo-flag", Some("reject")) },
        Fold { widget: flags[0].clone().upcast(), chosen: true, item: Folded::Item("Pick", "win.photo-flag", Some("pick")) },
    ]);
    let fit = folding(state, &bar, &more, folds);

    let update = Rc::new(glib::clone!(
        #[strong] fit,
        #[weak] bar,
        #[weak] count,
        #[weak] export,
        #[weak] album,
        #[strong] state,
        move || {
            let chosen = state.grid.wall.chosen();
            let number = places::grouped(chosen as i64);
            count.set_text(&match chosen {
                0 => "Choose photographs".to_string(),
                _ => format!("{number} chosen"),
            });
            for act in &acts {
                act.set_visible(chosen > 0);
            }
            album.set_visible(chosen > 0);
            for (action, burst) in &merges {
                action.set_enabled(can_merge(&state, *burst));
            }
            export.set_label(&format!("Export {number}…"));

            let open = chosen > 0 || state.grid.wall.choosing();
            bar.set_revealed(open && !state.loupe.reveal.reveals_child());
            fit();
        }
    ));
    state.grid.wall.connect_selection_changed(glib::clone!(
        #[strong] update,
        move |_| update()
    ));
    state.loupe.reveal.connect_reveal_child_notify(move |_| update());
    keep_focus(bar.upcast_ref());
    lift_toasts(state, &bar);
    bar
}

fn lift_toasts(state: &App, bar: &gtk::ActionBar) {
    let lift = glib::clone!(
        #[strong(rename_to = toasts)] state.toasts,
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

fn merge_button(state: &App, bar: &gtk::ActionBar) -> (gtk::MenuButton, Vec<(gio::SimpleAction, Option<burst::Mode>)>) {
    let group = gio::SimpleActionGroup::new();
    let menu = gio::Menu::new();
    let mut merges = Vec::new();
    for (name, label, burst) in [
        ("hdr", "Merge to HDR", None),
        ("less-noise", "Merge for Less Noise", Some(burst::Mode::LessNoise)),
        ("long-exposure", "Merge to Long Exposure", Some(burst::Mode::LongExposure)),
    ] {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(glib::clone!(
            #[strong] state,
            move |_, _| merge_selection(&state, burst)
        ));
        group.add_action(&action);
        menu.append(Some(label), Some(&format!("merge.{name}")));
        merges.push((action, burst));
    }
    bar.insert_action_group("merge", Some(&group));
    let merge = gtk::MenuButton::new();
    merge.set_label("Merge");
    merge.set_has_frame(false);
    merge.set_menu_model(Some(&menu));
    merge.set_tooltip_text(Some(
        "Merge the selected photographs: exposures of a bracket to HDR, or frames of one burst for less noise or to a long exposure",
    ));
    back_to_grid(state, &merge);
    (merge, merges)
}

fn more_button(state: &App) -> gtk::MenuButton {
    let more = gtk::MenuButton::new();
    more.set_icon_name("view-more-symbolic");
    more.set_has_frame(false);
    more.set_menu_model(Some(&more_menu(state, &[])));
    more.set_tooltip_text(Some("More"));
    back_to_grid(state, &more);
    more
}

fn folding(state: &App, bar: &gtk::ActionBar, more: &gtk::MenuButton, folds: Rc<Vec<Fold>>) -> Rc<dyn Fn()> {
    let folded = Rc::new(Cell::new(0usize));
    let actions = gio::SimpleActionGroup::new();
    let select_all = gio::SimpleAction::new("select-all", None);
    select_all.connect_activate(glib::clone!(
        #[strong] state,
        move |_, _| state.grid.wall.select_all()
    ));
    actions.add_action(&select_all);
    bar.insert_action_group("fold", Some(&actions));
    more.set_create_popup_func(glib::clone!(
        #[strong] state,
        #[strong] folds,
        #[strong] folded,
        move |more| more.set_menu_model(Some(&more_menu(&state, &folds[..folded.get()])))
    ));
    let fit: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak] bar,
        #[strong] state,
        #[strong] folds,
        #[strong] folded,
        move || fold(&bar, state.grid.wall.chosen() > 0, &folds, &folded)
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

struct Fold {
    widget: gtk::Widget,

    chosen: bool,
    item: Folded,
}

enum Folded {

    Item(&'static str, &'static str, Option<&'static str>),
    Menu(&'static str, Option<gio::MenuModel>),

    Albums,
    Nothing,
}

fn more_menu(state: &App, folded: &[Fold]) -> gio::Menu {
    let menu = gio::Menu::new();
    let section = gio::Menu::new();
    let chosen = state.grid.wall.chosen() > 0;
    for fold in folded.iter().rev().filter(|fold| !fold.chosen || chosen) {
        match &fold.item {
            Folded::Item(label, action, target) => {
                let item = gio::MenuItem::new(Some(label), None);
                item.set_action_and_target_value(Some(action), target.map(|target| target.to_variant()).as_ref());
                section.append_item(&item);
            }
            Folded::Menu(label, Some(model)) => section.append_submenu(Some(label), model),
            Folded::Albums => {
                if let Some(albums) = state.libraries.albums_menu.item_link(0, gio::MENU_LINK_SUBMENU) {
                    section.append_submenu(Some("Add to Album"), &albums);
                }
            }
            Folded::Menu(_, None) | Folded::Nothing => {}
        }
    }
    if section.n_items() > 0 {
        menu.append_section(None, &section);
    }
    menu.append(Some("Copy File Names"), Some("win.copy-names"));
    menu
}

fn fold(bar: &gtk::ActionBar, chosen: bool, folds: &[Fold], folded: &Cell<usize>) {
    let Some(page) = bar.parent() else { return };
    let room = page.width() - 2 * 16;
    if room <= 0 {
        return;
    }
    for fold in folds {
        fold.widget.set_visible(!fold.chosen || chosen);
    }
    let mut count = 0;
    while count < folds.len() && bar.measure(gtk::Orientation::Horizontal, -1).1 > room {
        folds[count].widget.set_visible(false);
        count += 1;
    }
    folded.set(count);
}

pub(super) fn back_to_grid(state: &App, button: &gtk::MenuButton) {
    button.connect_active_notify(glib::clone!(
        #[strong] state,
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

fn labelled(label: &str, icon: &str) -> adw::ButtonContent {
    let content = adw::ButtonContent::new();
    content.set_label(label);
    content.set_icon_name(icon);
    content
}

pub(super) fn rate_button(action: &str) -> gtk::MenuButton {
    let menu = gio::Menu::new();
    for stars in 0..=5i32 {
        let label = match stars {
            0 => "No Rating".to_string(),
            1 => "1 Star".to_string(),
            n => format!("{n} Stars"),
        };
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some(action), Some(&stars.to_variant()));
        menu.append_item(&item);
    }
    let rate = gtk::MenuButton::new();
    rate.set_child(Some(&labelled("Rate", "non-starred-symbolic")));
    rate.set_always_show_arrow(true);
    rate.set_has_frame(false);
    rate.set_menu_model(Some(&menu));
    rate.set_tooltip_text(Some("Rate the selection (0–5)"));
    rate
}

fn label_button() -> gtk::MenuButton {
    let menu = gio::Menu::new();
    for label in Label::ALL.into_iter().chain([Label::None]) {
        let words = label.key().map_or(label.word().to_string(), |key| format!("{} ({key})", label.word()));
        let item = gio::MenuItem::new(Some(&words), None);
        item.set_action_and_target_value(Some("win.photo-label"), Some(&label.name().to_variant()));
        menu.append_item(&item);
    }
    let button = gtk::MenuButton::new();
    button.set_label("Colour Label");
    button.set_always_show_arrow(true);
    button.set_has_frame(false);
    button.set_menu_model(Some(&menu));
    button.set_tooltip_text(Some("Give the selection a colour label (6–9)"));
    button
}

fn album_button(state: &App) -> gtk::MenuButton {
    let album = gtk::MenuButton::new();
    album.set_label("Add to Album");
    album.set_has_frame(false);
    album.set_tooltip_text(Some("Add the selection to an album"));
    album.set_create_popup_func(glib::clone!(
        #[strong] state,
        move |button| {
            let adding = state.libraries.albums_menu.item_link(0, gio::MENU_LINK_SUBMENU);
            button.set_menu_model(adding.as_ref());
        }
    ));
    album
}
