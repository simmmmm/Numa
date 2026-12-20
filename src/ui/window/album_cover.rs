use super::*;

pub(super) fn offer(
    on: &impl IsA<gtk::Widget>,
    album: &str,
    day: i64,
    cover: Option<i64>,
    photo: impl Fn() -> Option<i64> + 'static,
) {
    let (on, album, photo) = (on.as_ref().clone(), album.to_string(), Rc::new(photo));
    let open = move |widget: &gtk::Widget, x: f64, y: f64| {
        let Some(id) = photo().filter(|id| Some(*id) != cover) else { return };
        let menu = gio::Menu::new();
        let item = gio::MenuItem::new(Some("Use as Cover"), None);
        item.set_action_and_target_value(Some("album.use-as-cover"), Some(&format!("{album}|{day}|{id}").to_variant()));
        menu.append_item(&item);
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_parent(widget);
        popover.set_has_arrow(false);
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    };
    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    let (clicked, opening) = (on.downgrade(), open.clone());
    click.connect_pressed(move |_, _, x, y| {
        if let Some(widget) = clicked.upgrade() {
            opening(&widget, x, y);
        }
    });
    on.add_controller(click);
    let press = gtk::GestureLongPress::new();
    press.set_touch_only(true);
    let pressed = on.downgrade();
    press.connect_pressed(move |_, x, y| {
        if let Some(widget) = pressed.upgrade() {
            open(&widget, x, y);
        }
    });
    on.add_controller(press);
}

pub(super) fn actions(state: &App, group: &gio::SimpleActionGroup) {
    let action = gio::SimpleAction::new("use-as-cover", Some(glib::VariantTy::STRING));
    let state = state.clone();
    action.connect_activate(move |_, target| {
        let Some(target) = target.and_then(|target| target.get::<String>()) else { return };
        let mut parts = target.splitn(3, '|');
        let (Some(album), Some(Ok(day)), Some(Ok(photo))) =
            (parts.next(), parts.next().map(str::parse::<i64>), parts.next().map(str::parse::<i64>))
        else {
            return;
        };
        let was = match state.catalog.set_day_cover(album, day, Some(photo)) {
            Ok(was) => was,
            Err(err) => return state.toast(&err),
        };
        album_chapter::changed(&state, &[]);
        let album = album.to_string();
        let words = "Cover set";
        album_dates::undo_toast(&state, words, move |state| state.catalog.set_day_cover(&album, day, was).map(|_| ()));
    });
    group.add_action(&action);
}
