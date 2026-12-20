use super::*;
use numa::io::album_page::{shift_words, DayLayout};

fn photo_at(on: &gtk::Widget, x: f64, y: f64) -> Option<(gtk::Widget, i64)> {
    let mut widget = on.pick(x, y, gtk::PickFlags::DEFAULT);
    while let Some(found) = widget {
        if let Ok(id) = found.widget_name().parse::<i64>() {
            return Some((found, id));
        }
        if &found == on {
            return None;
        }
        widget = found.parent();
    }
    None
}

pub(super) fn drops_in_day(state: &App, album: &str, day: &DayLayout, on: &gtk::Widget) {
    let target = gtk::DropTarget::new(i64::static_type(), gtk::gdk::DragAction::COPY);
    let shown = day.shown.clone();
    let wanted = shown.clone();
    target.connect_accept(move |target, _| {
        target.value().and_then(|value| value.get::<i64>().ok()).is_none_or(|id| wanted.contains(&id))
    });
    let (state, album, number) = (state.clone(), album.to_string(), day.day);
    target.connect_drop(move |target, value, x, y| {
        let Ok(moved) = value.get::<i64>() else { return false };
        let Some(on) = target.widget() else { return false };
        if !shown.contains(&moved) {
            return false;
        }
        let Some((tile, at)) = photo_at(&on, x, y).filter(|(_, at)| *at != moved && shown.contains(at)) else {
            return false;
        };
        let others: Vec<i64> = shown.iter().copied().filter(|id| *id != moved).collect();
        let after = tile
            .compute_point(&on, &gtk::graphene::Point::zero())
            .is_some_and(|corner| x > f64::from(corner.x()) + f64::from(tile.width()) / 2.0);
        let to = others.iter().position(|id| *id == at).unwrap_or(others.len()) + usize::from(after);
        let point = on.compute_point(&state.libraries.album.root, &gtk::graphene::Point::new(x as f32, y as f32));
        reorder(&state, &album, number, &shown, (moved, to), point);
        true
    });
    on.add_controller(target);
}

fn reorder(
    state: &App,
    album: &str,
    day: i64,
    before: &[i64],
    (moved, to): (i64, usize),
    point: Option<gtk::graphene::Point>,
) {
    let mut order: Vec<i64> = before.iter().copied().filter(|id| *id != moved).collect();
    order.insert(to.min(order.len()), moved);
    if order == before {
        return;
    }
    let was = match state.catalog.set_day_order(album, &order) {
        Ok(was) => was,
        Err(err) => return state.toast(&err),
    };
    let offer = state.catalog.shift_offer(album, before, moved, to).ok().flatten();
    album_chapter::changed(state, &[]);
    match (offer, point) {
        (Some((camera, seconds)), Some(point)) => offer_shift(state, album, day, camera, seconds, was, point),
        _ => kept_toast(state, album, day, was),
    }
}

fn kept_toast(state: &App, album: &str, day: i64, was: Vec<(i64, Option<i64>)>) {
    let words = format!("{} kept in this order", numa::io::album_export::day_name(day));
    let album = album.to_string();
    undo_toast(state, &words, move |state| state.catalog.put_back_order(&album, &was));
}

fn undo_toast(state: &App, words: &str, undo: impl Fn(&App) -> Result<(), String> + 'static) {
    let toast = adw::Toast::new(&glib::markup_escape_text(words));
    toast.set_button_label(Some("Undo"));
    let again = state.clone();
    toast.connect_button_clicked(move |_| {
        if let Err(err) = undo(&again) {
            again.toast(&err);
        }
        album_chapter::changed(&again, &[]);
    });
    state.toasts.add_toast(toast);
}

fn offer_shift(
    state: &App,
    album: &str,
    day: i64,
    camera: String,
    seconds: i64,
    was: Vec<(i64, Option<i64>)>,
    point: gtk::graphene::Point,
) {
    let menu = gio::Menu::new();
    menu.append(Some(&format!("Shift All from This Camera by {}", shift_words(seconds))), Some("drop.shift"));
    menu.append(Some("Keep This Order"), Some("drop.keep"));
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_has_arrow(false);
    popover.set_parent(&state.libraries.album.root);
    popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1)));
    let group = gio::SimpleActionGroup::new();
    let chosen = Rc::new(Cell::new(false));
    let was = Rc::new(was);
    let shift = gio::SimpleAction::new("shift", None);
    shift.connect_activate(glib::clone!(
        #[strong]
        state,
        #[strong]
        chosen,
        #[strong]
        was,
        #[to_owned]
        album,
        move |_, _| {
            chosen.set(true);
            shift_camera(&state, &album, &camera, seconds, &was);
        }
    ));
    group.add_action(&shift);
    let keep = gio::SimpleAction::new("keep", None);
    keep.connect_activate(move |_, _| {});
    group.add_action(&keep);
    popover.insert_action_group("drop", Some(&group));
    popover.connect_closed(glib::clone!(
        #[strong]
        state,
        #[to_owned]
        album,
        move |popover| {

            let (state, album, chosen, was, popover) =
                (state.clone(), album.clone(), chosen.clone(), was.clone(), popover.clone());
            glib::idle_add_local_once(move || {
                if !chosen.get() {
                    kept_toast(&state, &album, day, was.as_ref().clone());
                }
                popover.unparent();
            });
        }
    ));
    popover.popup();
}

fn shift_camera(state: &App, album: &str, camera: &str, seconds: i64, order_was: &[(i64, Option<i64>)]) {
    if let Err(err) = state.catalog.put_back_order(album, order_was) {
        return state.toast(&err);
    }
    let before = match state.catalog.shift_camera(camera, seconds) {
        Ok(before) => before,
        Err(err) => return state.toast(&err),
    };
    clocks::clocks_moved(state);
    album_chapter::changed(state, &[]);
    let camera = camera.to_string();
    undo_toast(state, &format!("Camera shifted by {}", shift_words(seconds)), move |state| {
        state.catalog.set_camera_clock(&camera, before)?;
        clocks::clocks_moved(state);
        Ok(())
    });
}

pub(super) fn reset(state: &App, album: &str, chapter: Option<&str>, day: i64) {
    let Ok(page) = state.catalog.album_page(album, &numa::io::catalog::PageAsked::default()) else { return };
    let days = match chapter {
        Some(key) => page
            .chapters
            .iter()
            .zip(&page.layout.chapters)
            .find(|(have, _)| have.key == key)
            .map_or(&[][..], |(_, laid)| laid.by_day.as_slice()),
        None => page.layout.days.as_slice(),
    };
    let Some(one) = days.iter().find(|one| one.day == day) else { return };
    let was = match state.catalog.reset_day_order(album, &one.shown) {
        Ok(was) => was,
        Err(err) => return state.toast(&err),
    };
    album_chapter::changed(state, &[]);
    let album = album.to_string();
    let words = format!("{} in time order", numa::io::album_export::day_name(day));
    undo_toast(state, &words, move |state| state.catalog.put_back_order(&album, &was));
}
