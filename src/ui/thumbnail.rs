use gtk::gdk;
use gtk::glib;
use numa::io::thumbs;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn max_concurrent() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8))
}

struct Job {
    path: PathBuf,
    mtime: i64,
    max_edge: u32,

    edits: Option<String>,

    fit: Option<u32>,
    apply: Box<dyn Fn(gdk::Texture)>,

    still_wanted: Box<dyn Fn() -> bool>,

    card: bool,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Job>> = const { RefCell::new(VecDeque::new()) };
    static IN_FLIGHT: Cell<usize> = const { Cell::new(0) };

    static ASKED: Cell<usize> = const { Cell::new(0) };
    static DONE: Cell<usize> = const { Cell::new(0) };
    static DECODED: Cell<bool> = const { Cell::new(false) };

    static RENDERING: Cell<bool> = const { Cell::new(false) };

    static WATCHERS: RefCell<Vec<Rc<dyn Fn()>>> = const { RefCell::new(Vec::new()) };

    static PAUSED: Cell<bool> = const { Cell::new(false) };
}

pub fn watch(watcher: impl Fn() + 'static) {
    WATCHERS.with_borrow_mut(|watchers| watchers.push(Rc::new(watcher)));
}

pub fn set_paused(paused: bool) {
    PAUSED.set(paused);
    if !paused {
        pump();
    }
    moved();
}

pub fn paused() -> bool {
    PAUSED.get()
}

fn moved() {
    for watcher in WATCHERS.with_borrow(|watchers| watchers.clone()) {
        watcher();
    }
}

pub fn progress() -> Option<(usize, usize, bool)> {
    (ASKED.get() > DONE.get()).then(|| (DONE.get(), ASKED.get(), DECODED.get()))
}

pub fn load_thumbnail_while<W: Fn() -> bool + 'static, F: Fn(gdk::Texture) + 'static>(
    path: &Path,
    mtime: i64,
    max_edge: u32,
    edits: Option<String>,
    fit: Option<u32>,
    still_wanted: W,
    apply: F,
) {
    enqueue(path, mtime, max_edge, edits, fit, Box::new(still_wanted), Box::new(apply), false);
}

pub fn load_thumbnail_first<W: Fn() -> bool + 'static, F: Fn(gdk::Texture) + 'static>(
    path: &Path,
    mtime: i64,
    max_edge: u32,
    edits: Option<String>,
    still_wanted: W,
    apply: F,
) {
    enqueue(path, mtime, max_edge, edits, None, Box::new(still_wanted), Box::new(apply), true);
}

fn enqueue(
    path: &Path,
    mtime: i64,
    max_edge: u32,
    edits: Option<String>,
    fit: Option<u32>,
    still_wanted: Box<dyn Fn() -> bool>,
    apply: Box<dyn Fn(gdk::Texture)>,
    first: bool,
) {
    let job = Job { path: path.to_path_buf(), mtime, max_edge, edits, fit, apply, still_wanted, card: !first };
    QUEUE.with(|queue| match first {
        true => queue.borrow_mut().push_front(job),
        false => queue.borrow_mut().push_back(job),
    });
    ASKED.set(ASKED.get() + 1);
    pump();
    moved();
}

pub fn cancel_pending() {
    let dropped = QUEUE.with(|queue| queue.borrow_mut().drain(..).count());
    ASKED.set(ASKED.get().saturating_sub(dropped));
    settle();
    moved();
}

fn pump() {
    while !PAUSED.get() && IN_FLIGHT.get() < max_concurrent() {
        let Some(job) = next_job() else { return };

        let rendering =
            job.edits.is_some() && !thumbs::is_cached(&job.path, job.mtime, job.max_edge, job.edits.as_deref());
        RENDERING.set(RENDERING.get() || rendering);
        IN_FLIGHT.set(IN_FLIGHT.get() + 1);
        glib::spawn_future_local(async move {
            let (path, mtime, max_edge, edits, fit, card) =
                (job.path, job.mtime, job.max_edge, job.edits, job.fit, job.card);
            let loaded = gtk::gio::spawn_blocking(move || {
                let edits = edits.as_deref();
                let decoded = !thumbs::is_cached(&path, mtime, max_edge, edits);
                let loaded = match card {
                    true => thumbs::load_card(&path, mtime, max_edge, edits),
                    false => thumbs::load(&path, mtime, max_edge, edits),
                };
                (decoded, loaded.map(|image| fitted(image, fit)))
            })
            .await
            .map(|(decoded, loaded)| {
                DECODED.set(DECODED.get() || decoded);
                loaded
            });

            if rendering {
                RENDERING.set(false);
            }
            IN_FLIGHT.set(IN_FLIGHT.get().saturating_sub(1));
            DONE.set(DONE.get() + 1);

            if let Ok(Ok(image)) = loaded {

                (job.apply)(crate::ui::display::texture(&image));
            }

            pump();
            settle();
            moved();
        });
    }
}

fn fitted(image: image::RgbImage, fit: Option<u32>) -> image::RgbImage {
    match fit {
        Some(fit) if fit > 0 && image.height() > fit => {
            let width = (image.width() as u64 * fit as u64 / image.height() as u64).max(1) as u32;
            thumbs::shrunk_to(image::DynamicImage::ImageRgb8(image), width, fit).into_rgb8()
        }
        _ => image,
    }
}

fn next_job() -> Option<Job> {
    loop {
        let job = QUEUE.with(|queue| {
            let mut queue = queue.borrow_mut();
            let at = match RENDERING.get() {
                false => 0,

                true => queue.iter().position(|job| {
                    job.edits.is_none() || thumbs::is_cached(&job.path, job.mtime, job.max_edge, job.edits.as_deref())
                })?,
            };
            queue.remove(at)
        })?;

        if (job.still_wanted)() {
            return Some(job);
        }
        DONE.set(DONE.get() + 1);
    }
}

fn settle() {
    if IN_FLIGHT.get() == 0 && QUEUE.with(|queue| queue.borrow().is_empty()) {
        ASKED.set(0);
        DONE.set(0);
        DECODED.set(false);
    }
}
