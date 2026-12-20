use super::home::NUMA_HOME;
use super::*;
use numa::io::catalog::Walk;
use std::sync::atomic::Ordering::Relaxed;

struct Walking {
    id: u64,
    label: String,
    walk: Arc<Walk>,
}

thread_local! {
    static WALKS: RefCell<Vec<Walking>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static WATCHERS: RefCell<Vec<Rc<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
}

pub(super) struct Shown(u64);

impl Drop for Shown {
    fn drop(&mut self) {
        WALKS.with_borrow_mut(|walks| walks.retain(|walking| walking.id != self.0));
        changed();
    }
}

pub(super) fn walking(label: &str, walk: Arc<Walk>) -> Shown {
    let id = NEXT.get();
    NEXT.set(id + 1);
    WALKS.with_borrow_mut(|walks| walks.push(Walking { id, label: label.to_string(), walk }));
    changed();
    Shown(id)
}

pub(super) fn changed() {
    for watcher in WATCHERS.with_borrow(|watchers| watchers.clone()) {
        watcher();
    }
}

fn walk_line(walk: &Walk) -> String {
    let read = walk.read.load(Relaxed);
    let read = match read {
        1 => "1 photograph read".to_string(),
        n => format!("{} photographs read", places::grouped(n as i64)),
    };
    if walk.paused.load(Relaxed) {
        format!("Paused · {read}")
    } else {
        read
    }
}

fn thumbnails_line(progress: Option<(usize, usize, bool)>, paused: bool) -> String {
    let made = progress.map_or("Done".to_string(), |(done, asked, _)| format!("{done} of {asked}"));
    if paused {
        format!("Paused · {made}")
    } else {
        made
    }
}

fn thumbnails_shown() -> bool {
    thumbnail::paused() || thumbnail::progress().is_some_and(|(_, _, decoding)| decoding)
}

fn albums_shown() -> bool {
    album_round::paused() || album_round::sending().is_some()
}

fn albums_line(sending: Option<(usize, usize)>, paused: bool) -> String {
    let sent = sending.map_or("Waits".to_string(), |(sent, of)| format!("{sent} of {of}"));
    if paused {
        format!("Paused · {sent}")
    } else {
        sent
    }
}

fn shape() -> String {
    let walks: Vec<String> = WALKS.with_borrow(|walks| {
        walks.iter().map(|walking| format!("{}:{}", walking.id, walking.walk.paused.load(Relaxed))).collect()
    });
    format!(
        "{} {} {} {} {}",
        walks.join(","),
        thumbnails_shown(),
        thumbnail::paused(),
        albums_shown(),
        album_round::paused()
    )
}

pub(super) fn button() -> gtk::MenuButton {
    let ring = gtk::Stack::new();
    ring.add_named(&busy::spinner("Working"), Some("working"));
    ring.add_named(&gtk::Image::from_icon_name("media-playback-pause-symbolic"), Some("paused"));
    let button = gtk::MenuButton::new();
    button.set_child(Some(&ring));
    button.add_css_class("flat");
    button.set_tooltip_text(Some("Activity"));
    button.set_valign(gtk::Align::Center);
    button.set_visible(false);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
    list.set_margin_top(12);
    list.set_margin_bottom(12);
    list.set_margin_start(12);
    list.set_margin_end(12);
    let popover = gtk::Popover::new();
    popover.set_child(Some(&list));
    button.set_popover(Some(&popover));

    let lines: Rc<RefCell<Vec<(gtk::Label, Box<dyn Fn() -> String>)>>> = Rc::default();

    let made_for: Rc<RefCell<String>> = Rc::default();
    let refresh: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        button,
        #[weak]
        ring,
        #[weak]
        list,
        #[weak]
        popover,
        #[strong]
        lines,
        #[strong]
        made_for,
        move || {
            let walks = WALKS.with_borrow(|walks| walks.len());
            let (thumbnails, albums) = (thumbnails_shown(), albums_shown());
            button.set_visible(walks > 0 || thumbnails || albums);
            let all_paused = WALKS.with_borrow(|walks| walks.iter().all(|walking| walking.walk.paused.load(Relaxed)))
                && (!thumbnails || thumbnail::paused())
                && (!albums || album_round::paused());
            ring.set_visible_child_name(if all_paused { "paused" } else { "working" });
            let now = shape();
            if !popover.is_visible() {
                made_for.borrow_mut().clear();
            } else if *made_for.borrow() != now {
                fill(&list, &lines);
                *made_for.borrow_mut() = now;
            }
        }
    ));
    WATCHERS.with_borrow_mut(|watchers| watchers.push(refresh.clone()));
    let again = refresh.clone();
    thumbnail::watch(move || again());
    let again = refresh.clone();
    popover.connect_show(move |_| again());

    popover.connect_show(glib::clone!(
        #[strong]
        lines,
        move |popover| {
            let open = popover.downgrade();
            let lines = lines.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
                if !open.upgrade().is_some_and(|popover| popover.is_visible()) {
                    return glib::ControlFlow::Break;
                }
                for (label, say) in lines.borrow().iter() {
                    label.set_text(&say());
                }
                glib::ControlFlow::Continue
            });
        }
    ));
    button
}

fn fill(list: &gtk::Box, lines: &Rc<RefCell<Vec<(gtk::Label, Box<dyn Fn() -> String>)>>>) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    lines.borrow_mut().clear();
    let walks: Vec<(String, Arc<Walk>)> =
        WALKS.with_borrow(|walks| walks.iter().map(|walking| (walking.label.clone(), walking.walk.clone())).collect());
    for (label, walk) in walks {
        let (paused, stopped) = (walk.clone(), walk.clone());
        let said = walk.clone();
        list.append(&row(
            &format!("Reading {label}"),
            Box::new(move || walk_line(&said)),
            walk.paused.load(Relaxed),
            Rc::new(move |pause| {
                paused.paused.store(pause, Relaxed);
                changed();
            }),
            Rc::new(move || {
                stopped.stopped.store(true, Relaxed);
                stopped.paused.store(false, Relaxed);
            }),
            lines,
        ));
    }
    if thumbnails_shown() {
        list.append(&row(
            "Making thumbnails",
            Box::new(|| thumbnails_line(thumbnail::progress(), thumbnail::paused())),
            thumbnail::paused(),
            Rc::new(thumbnail::set_paused),
            Rc::new(|| {
                thumbnail::cancel_pending();
                thumbnail::set_paused(false);
            }),
            lines,
        ));
    }
    if albums_shown() {
        list.append(&row(
            &format!("Sending albums to {NUMA_HOME}"),
            Box::new(|| albums_line(album_round::sending(), album_round::paused())),
            album_round::paused(),
            Rc::new(album_round::set_paused),
            Rc::new(album_round::stop),
            lines,
        ));
    }
    if list.first_child().is_none() {
        let done = gtk::Label::new(Some("Nothing running"));
        done.add_css_class("dim-label");
        list.append(&done);
    }
}

fn row(
    title: &str,
    say: Box<dyn Fn() -> String>,
    paused: bool,
    pause: Rc<dyn Fn(bool)>,
    stop: Rc<dyn Fn()>,
    lines: &Rc<RefCell<Vec<(gtk::Label, Box<dyn Fn() -> String>)>>>,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
    words.set_hexpand(true);
    let heading = gtk::Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    heading.set_width_chars(28);
    kit::whole_on_hover(&heading);
    words.append(&heading);
    let line = gtk::Label::new(Some(&say()));
    line.set_xalign(0.0);
    line.add_css_class("dim-label");
    line.add_css_class("caption");
    line.add_css_class("numeric");
    words.append(&line);
    lines.borrow_mut().push((line, say));
    row.append(&words);
    let toggle = gtk::Button::from_icon_name(if paused {
        "media-playback-start-symbolic"
    } else {
        "media-playback-pause-symbolic"
    });
    toggle.set_tooltip_text(Some(if paused { "Play" } else { "Pause" }));
    toggle.add_css_class("flat");
    toggle.add_css_class("circular");
    toggle.set_valign(gtk::Align::Center);
    toggle.connect_clicked(move |_| pause(!paused));
    row.append(&toggle);
    let halt = gtk::Button::from_icon_name("media-playback-stop-symbolic");
    halt.set_tooltip_text(Some("Stop, keeping what is found"));
    halt.add_css_class("flat");
    halt.add_css_class("circular");
    halt.set_valign(gtk::Align::Center);
    halt.connect_clicked(move |_| stop());
    row.append(&halt);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_says_how_far_and_whether_paused() {
        let walk = Walk::default();
        walk.read.store(12_400, Relaxed);
        let n = places::grouped(12_400);
        assert_eq!(walk_line(&walk), format!("{n} photographs read"));
        walk.paused.store(true, Relaxed);
        assert_eq!(walk_line(&walk), format!("Paused · {n} photographs read"));
        assert_eq!(thumbnails_line(Some((3, 40, true)), false), "3 of 40");
        assert_eq!(thumbnails_line(Some((3, 40, true)), true), "Paused · 3 of 40");
        assert_eq!(albums_line(Some((2, 10)), false), "2 of 10");
        assert_eq!(albums_line(None, true), "Paused · Waits");
    }

    #[test]
    fn a_walk_leaves_activity_when_its_answer_goes() {
        let shown = walking("Trips", Arc::default());
        assert_eq!(WALKS.with_borrow(|walks| walks.len()), 1);
        drop(shown);
        assert_eq!(WALKS.with_borrow(|walks| walks.len()), 0);
    }
}
