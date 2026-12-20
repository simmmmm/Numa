use super::downloads::{download_additional, megabytes, not_yet_here};
use super::*;

use numa::io::models::{files_of, ModelFile};

const WIZARD: &str = "first-start-wizard";
const STEPS: usize = 2;

struct Tile {
    title: &'static str,
    line: &'static str,
    models: &'static [&'static str],
    ticked: bool,

    clip: Clip,
}

struct Clip(&'static str, &'static [u8], &'static [u8]);

macro_rules! clip {
    ($name:literal) => {
        Clip(
            $name,
            include_bytes!(concat!("../../../data/wizard-loops/", $name, ".webm")),
            include_bytes!(concat!("../../../data/wizard-loops/", $name, ".jpg")),
        )
    };
}

static TILES: [Tile; 13] = [
    Tile {
        title: "Sky and greenery",
        line: "Finds the sky, trees and grass so you can edit them alone.",
        models: &["EfficientViT-Seg B2"],
        ticked: true,
        clip: clip!("sky"),
    },
    Tile {
        title: "Click to select",
        line: "Click on something in the photograph to select it.",
        models: &["SlimSAM"],
        ticked: true,
        clip: clip!("select"),
    },
    Tile {
        title: "The subject",
        line: "Picks out the subject and its edges.",
        models: &["BiRefNet"],
        ticked: false,
        clip: clip!("subject"),
    },
    Tile {
        title: "Hair and fur",
        line: "Cleaner edges around hair and fur.",
        models: &["ViTMatte-S"],
        ticked: false,
        clip: clip!("hair"),
    },
    Tile {
        title: "Faces and people",
        line: "Finds faces and groups the same person together.",
        models: &["YuNet", "SFace"],
        ticked: true,
        clip: clip!("faces"),
    },
    Tile {
        title: "Closed eyes",
        line: "Flags photographs where eyes are closed, when culling.",
        models: &["Open-closed eye"],
        ticked: true,
        clip: clip!("eyes"),
    },
    Tile {
        title: "Animals",
        line: "Names the animal when the subject is one.",
        models: &["PP-ResNet50"],
        ticked: false,
        clip: clip!("animals"),
    },
    Tile {
        title: "Remove a spot",
        line: "Fills a spot from what is around it.",
        models: &["LaMa"],
        ticked: false,
        clip: clip!("spot"),
    },
    Tile {
        title: "Remove people",
        line: "Finds passers-by so you can remove them.",
        models: &["YOLOX-s"],
        ticked: false,
        clip: clip!("people"),
    },
    Tile {
        title: "Sharpen",
        line: "Reduces blur from camera shake.",
        models: &["Restormer"],
        ticked: false,
        clip: clip!("sharpen"),
    },
    Tile {
        title: "Enlarge",
        line: "Exports at twice the size.",
        models: &["RealPLKSR"],
        ticked: false,
        clip: clip!("enlarge"),
    },
    Tile {
        title: "Reduce noise",
        line: "Cleans up grain in high-ISO photographs.",
        models: &["SCUNet"],
        ticked: false,
        clip: clip!("noise"),
    },
    Tile {
        title: "Search by words",
        line: "Find photographs by describing them.",
        models: &[numa::io::words::MODEL],
        ticked: false,
        clip: clip!("search"),
    },
];

fn opens(asked: Option<bool>, libraries: usize) -> bool {
    asked.is_none() && libraries == 0
}

fn default_ticks() -> [bool; TILES.len()] {
    std::array::from_fn(|index| TILES[index].ticked)
}

fn files_for(ticks: &[bool]) -> Vec<ModelFile> {
    let mut files: Vec<ModelFile> = Vec::new();
    for (tile, _) in TILES.iter().zip(ticks).filter(|(_, ticked)| **ticked) {
        for file in files_of(tile.models) {
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }
    not_yet_here(files)
}

fn size_text(megabytes: u64) -> String {
    match megabytes {
        0 => "< 1 MB".to_string(),
        1..=999 => format!("{megabytes} MB"),
        _ => format!("{:.1} GB", megabytes as f64 / 1000.0),
    }
}

pub(super) fn beside() -> bool {
    std::env::args().nth(1).is_some_and(|arg| arg == "--self-test")
        || ["NUMA_OPEN", "NUMA_COMPARE", "NUMA_IMPORT"].iter().any(|name| std::env::var_os(name).is_some())
}

pub(super) fn open_if_first_start(state: &App, window: &adw::ApplicationWindow) -> bool {
    let beside = beside();
    let libraries = state.catalog.libraries().map_or(0, |libraries| libraries.len());
    let asked = state.catalog.recall::<bool>(WIZARD);
    if beside || !opens(asked, libraries) {

        if asked.is_none() {
            state.catalog.remember(WIZARD, &true);
        }
        return false;
    }

    glib::idle_add_local_once(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        move || present(&state, &window)
    ));
    true
}

pub(super) fn step_page(title: &str, intro: &str, body: &impl IsA<gtk::Widget>) -> (gtk::Box, gtk::Label) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.set_margin_start(24);
    column.set_margin_end(24);
    column.set_margin_top(12);
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("title-1");
    heading.set_wrap(true);
    column.append(&heading);
    let line = gtk::Label::new(Some(intro));
    line.set_wrap(true);
    line.add_css_class("body");
    line.set_xalign(0.5);
    line.set_justify(gtk::Justification::Center);
    column.append(&line);
    body.set_vexpand(true);
    column.append(body);
    (column, line)
}

fn centred_step(title: &str, intro: &str, card: &gtk::Box) -> gtk::Box {
    let body = scrolling(card);
    body.set_propagate_natural_height(true);
    let (page, _) = step_page(title, intro, &body);
    body.set_vexpand(false);
    page.set_valign(gtk::Align::Center);

    let shown = glib::clone!(
        #[weak]
        card,
        #[weak]
        body,
        move || body.set_visible(
            std::iter::successors(card.first_child(), |child| child.next_sibling()).any(|child| child.get_visible())
        )
    );
    let mut child = card.first_child();
    while let Some(each) = child {
        each.connect_visible_notify(glib::clone!(
            #[strong]
            shown,
            move |_| shown()
        ));
        child = each.next_sibling();
    }
    shown();
    page
}

fn scrolling(card: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(card).build()
}

pub(super) fn button_row(grey: &[&gtk::Button], white: &gtk::Button) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_halign(gtk::Align::Center);
    row.set_margin_top(12);
    row.set_margin_bottom(24);
    for button in grey {
        button.add_css_class("pill");
        row.append(*button);
    }
    white.add_css_class("pill");
    row.append(white);
    row
}

fn titled(place: &gtk::Label, page: Option<&str>) {
    let step = if page == Some("1") { 2 } else { 1 };
    place.set_text(&format!("Step {step} of {STEPS}"));
}

type Go = Rc<dyn Fn(usize)>;

fn present(state: &App, window: &adw::ApplicationWindow) {
    let dialog = adw::Dialog::new();
    dialog.set_content_width(720);
    dialog.set_content_height(640);
    dialog.set_size_request(kit::DIALOG_LEAST.0, kit::DIALOG_LEAST.1);
    let view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let place = gtk::Label::new(None);
    place.add_css_class("dim-label");
    place.add_css_class("caption");
    header.set_title_widget(Some(&place));
    let back = gtk::Button::from_icon_name("go-previous-symbolic");
    back.set_tooltip_text(Some("Back"));
    back.set_visible(false);
    header.pack_start(&back);
    view.add_top_bar(&header);
    let pages = gtk::Stack::new();
    pages.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
    pages.connect_visible_child_name_notify(glib::clone!(
        #[weak]
        place,
        move |pages| titled(&place, pages.visible_child_name().as_deref())
    ));
    view.set_content(Some(&pages));
    dialog.set_child(Some(&view));

    let go: Go = Rc::new(glib::clone!(
        #[weak]
        pages,
        #[weak]
        back,
        move |step: usize| {
            pages.set_visible_child_name(&step.to_string());
            back.set_visible(step > 0);
        }
    ));
    back.connect_clicked(glib::clone!(
        #[weak]
        pages,
        #[strong]
        go,
        move |_| {
            let at: usize = pages.visible_child_name().and_then(|name| name.parse().ok()).unwrap_or(0);
            go(at.saturating_sub(1));
        }
    ));

    let page: Rc<dyn Fn(Option<&gtk::Widget>)> = Rc::new(glib::clone!(
        #[weak]
        pages,
        #[weak]
        back,
        #[strong]
        go,
        move |widget: Option<&gtk::Widget>| match widget {
            Some(widget) => {
                pages.add_named(widget, Some("rules"));
                pages.set_visible_child(widget);
                back.set_visible(true);
            }

            None => go(1),
        }
    ));
    pages.add_named(&photographs_step(state, window, &go, page), Some("0"));
    pages.add_named(&extras_step(state, &dialog), Some("1"));
    ask_once(state, &dialog);
    warm_loops();

    state.stack.set_opacity(0.0);
    dialog.connect_closed(glib::clone!(
        #[weak(rename_to = stack)]
        state.stack,
        move |_| stack.set_opacity(1.0)
    ));
    go(0);
    titled(&place, pages.visible_child_name().as_deref());
    dialog.present(Some(window));
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Walk {

    Reading(usize),

    Found(usize),
}

fn walk_line(walk: Walk) -> String {
    match walk {
        Walk::Reading(0) => "Finding photographs…".to_string(),
        Walk::Reading(n) => format!("Finding photographs… {} so far", places::grouped(n as i64)),
        Walk::Found(0) => "No photographs in this folder. Choose another one.".to_string(),
        Walk::Found(1) => "1 photograph found.".to_string(),
        Walk::Found(n) => format!("{} photographs found.", places::grouped(n as i64)),
    }
}

fn photographs_step(
    state: &App,
    window: &adw::ApplicationWindow,
    go: &Go,
    page: Rc<dyn Fn(Option<&gtk::Widget>)>,
) -> gtk::Box {
    let continue_1 = gtk::Button::with_label(NOT_NOW);
    let add = primary_button("Add Folder…");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
    card.set_valign(gtk::Align::Center);
    card.set_halign(gtk::Align::Center);
    card.set_margin_top(16);
    card.set_margin_bottom(16);
    let title = gtk::Label::new(None);
    title.add_css_class("title-3");
    title.set_visible(false);
    card.append(&title);
    let line = gtk::Label::new(None);
    line.add_css_class("dim-label");
    line.add_css_class("numeric");
    line.set_wrap(true);
    let waiting = spinner("Finding photographs");
    waiting.set_visible(false);
    let line_row = walk_row(&waiting, &line);
    card.append(&line_row);
    let behind = behind_line();
    let hello = welcome();

    let told = Rc::new(add_library::Told {
        chosen: Box::new(glib::clone!(
            #[weak]
            continue_1,
            #[weak]
            add,
            #[weak]
            title,
            #[weak]
            line,
            #[weak]
            waiting,
            #[weak]
            behind,
            #[weak]
            line_row,
            #[weak]
            hello,
            move |path, read| {
                hello.set_visible(false);
                line_row.set_visible(true);
                title.set_visible(true);
                to_continue(&continue_1, &add);
                add.set_sensitive(false);
                title.set_text(
                    &path
                        .file_name()
                        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned()),
                );
                waiting.set_visible(true);
                behind.set_opacity(1.0);
                line.set_text(&walk_line(Walk::Reading(0)));

                glib::timeout_add_local(
                    std::time::Duration::from_millis(200),
                    glib::clone!(
                        #[weak]
                        line,
                        #[weak]
                        waiting,
                        #[upgrade_or]
                        glib::ControlFlow::Break,
                        move || {
                            if !waiting.is_visible() {
                                return glib::ControlFlow::Break;
                            }
                            line.set_text(&walk_line(Walk::Reading(
                                read.read.load(std::sync::atomic::Ordering::Relaxed),
                            )));
                            glib::ControlFlow::Continue
                        }
                    ),
                );
            }
        )),
        done: Box::new(glib::clone!(
            #[strong]
            state,
            #[weak]
            continue_1,
            #[weak]
            add,
            #[weak]
            title,
            #[weak]
            line,
            #[weak]
            waiting,
            #[weak]
            behind,
            #[weak]
            line_row,
            #[weak]
            hello,
            move |added| {
                waiting.set_visible(false);
                behind.set_opacity(0.0);
                add.set_sensitive(true);
                let Some(added) = added else {

                    if state.catalog.libraries().is_ok_and(|libraries| libraries.is_empty()) {
                        title.set_visible(false);
                        line_row.set_visible(false);
                        hello.set_visible(true);
                        to_not_now(&continue_1, &add);
                    }
                    return;
                };

                let count: usize = added
                    .iter()
                    .map(|(library, count)| state.catalog.photo_count(*library).map_or(*count, |held| held as usize))
                    .sum();
                line.set_text(&walk_line(Walk::Found(count)));
            }
        )),
        page,
    });
    add.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        window,
        #[strong]
        told,
        move |_| add_library::add_library_then(&state, &window, Some(told.clone()))
    ));

    card.append(&from_apps::rows(state, window, told.clone()));
    let one = centred_step(
        PHOTOGRAPHS,
        "To get started, point Numa to your photos, or to where Lightroom or darktable keeps them.",
        &card,
    );
    one.prepend(&hello);
    let foot = button_row(&[&continue_1], &add);
    if state.catalog.libraries().is_ok_and(|libraries| !libraries.is_empty()) {
        to_continue(&continue_1, &add);
        hello.set_visible(false);
    }
    foot.set_margin_bottom(8);
    one.append(&foot);
    behind.set_margin_bottom(16);
    one.append(&behind);
    continue_1.connect_clicked(glib::clone!(
        #[strong]
        go,
        move |_| go(1)
    ));
    one
}

fn welcome() -> gtk::Box {
    let fan = places::fan(WELCOME_PRINT);
    fan.set_halign(gtk::Align::Center);
    let edge = WELCOME_PRINT as u32 * 2;
    let prints = [
        square(include_bytes!("../../../data/wizard-loops/sources/travel9.jpg"), edge),
        square(include_bytes!("../../../data/wizard-loops/sources/travel5.jpg"), edge),
        marked(edge),
    ];

    let mut child = fan.first_child();
    for print in prints {
        let Some(frame) = child else { break };
        if let Some(picture) =
            frame.downcast_ref::<gtk::Frame>().and_then(|frame| frame.child()).and_downcast::<gtk::Image>()
        {
            picture.set_paintable(print.map(|image| render_loop::texture_from(&image)).as_ref());
        }
        child = frame.next_sibling();
    }
    let name = gtk::Label::new(Some("Welcome to Numa"));
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.set_halign(gtk::Align::Center);
    column.append(&fan);
    column.append(&name);
    column
}

const WELCOME_PRINT: f32 = 96.0;

fn square(bytes: &[u8], edge: u32) -> Option<image::RgbImage> {
    let whole = image::load_from_memory(bytes).ok()?;
    let side = whole.width().min(whole.height());
    Some(
        whole
            .crop_imm((whole.width() - side) / 2, (whole.height() - side) / 2, side, side)
            .resize_exact(edge, edge, image::imageops::FilterType::Triangle)
            .to_rgb8(),
    )
}

fn marked(edge: u32) -> Option<image::RgbImage> {
    let mark = image::load_from_memory(include_bytes!("../../../data/branding/mark.png")).ok()?;
    let wide = edge * 3 / 5;
    let tall = wide * mark.height() / mark.width();
    let mark = mark.resize_exact(wide, tall, image::imageops::FilterType::Triangle).to_rgba8();
    let mut ground = image::RgbaImage::from_pixel(edge, edge, image::Rgba([0x0e, 0x0e, 0x0e, 0xff]));
    image::imageops::overlay(&mut ground, &mark, ((edge - wide) / 2).into(), ((edge - tall) / 2).into());
    Some(image::DynamicImage::ImageRgba8(ground).to_rgb8())
}

pub(super) const PHOTOGRAPHS: &str = "Where are your photographs?";
pub(super) const NOT_NOW: &str = "Not Now";

fn to_continue(next: &gtk::Button, add: &gtk::Button) {
    next.set_label("Continue");
    add.remove_css_class("numa-primary");
    add.remove_css_class("opaque");
    kit::primary(next);
    white_last(add, next);
}

fn white_last(grey: &gtk::Button, white: &gtk::Button) {
    if let Some(row) = white.parent().and_downcast::<gtk::Box>() {
        row.reorder_child_after(white, Some(grey));
    }
}

fn behind_line() -> gtk::Label {
    let behind = gtk::Label::new(Some("Numa goes on reading the folder in the background."));
    behind.add_css_class("dim-label");
    behind.add_css_class("caption");
    behind.set_opacity(0.0);
    behind
}

fn to_not_now(next: &gtk::Button, add: &gtk::Button) {
    next.set_label(NOT_NOW);
    next.remove_css_class("numa-primary");
    next.remove_css_class("opaque");
    kit::primary(add);
    white_last(next, add);
}

fn walk_row(waiting: &impl IsA<gtk::Widget>, line: &gtk::Label) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::Center);
    row.set_margin_start(24);
    row.set_margin_end(24);
    row.append(waiting);
    row.append(line);
    row.set_visible(false);
    row
}

fn extras_step(state: &App, dialog: &adw::Dialog) -> adw::ToolbarView {
    let ticks = Rc::new(RefCell::new(default_ticks()));
    let boxes: Vec<gtk::CheckButton> = TILES.iter().map(|_| gtk::CheckButton::new()).collect();
    let everything = gtk::CheckButton::new();
    let summary = gtk::Label::new(None);
    summary.add_css_class("numeric");
    summary.set_xalign(0.0);
    summary.set_hexpand(true);
    let download = primary_button("Download");
    let refresh = Rc::new(glib::clone!(
        #[strong]
        ticks,
        #[weak]
        summary,
        #[weak]
        download,
        move || {
            let ticks = ticks.borrow();
            let files = files_for(&*ticks);
            let count = ticks.iter().filter(|ticked| **ticked).count();
            summary.set_text(&format!("{count} selected · {}", size_text(megabytes(&files))));
            download.set_sensitive(!files.is_empty());
        }
    ));
    let mut all_mb = 0;
    let mut rows = Vec::new();
    for (index, (tile, check)) in TILES.iter().zip(&boxes).enumerate() {
        let (row, missing) = tile_row(index, tile, check, &ticks, &refresh);
        all_mb += missing;
        rows.push(row);
    }
    let body = boxed_list(&rows);
    body.set_margin_top(8);
    body.set_margin_bottom(16);
    let later_2 = gtk::Button::with_label("Not Now");
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    bar.append(&summary);
    later_2.add_css_class("pill");
    download.add_css_class("pill");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    buttons.append(&later_2);
    buttons.append(&download);
    bar.append(&buttons);

    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        560.0,
        adw::LengthUnit::Px,
    ));
    narrow.add_setter(&bar, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
    narrow.add_setter(&buttons, "halign", Some(&gtk::Align::End.to_value()));
    dialog.add_breakpoint(narrow);
    let (two, _) = step_page("Choose what Numa can do", "Everything here runs on your own computer. Your photographs are never sent online. Each one downloads once, only when you choose Download, and you can add more in Preferences.", &body);

    let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&two).build();
    let page = adw::ToolbarView::new();
    page.set_content(Some(&scroll));

    let foot = gtk::Box::new(gtk::Orientation::Vertical, 12);
    foot.set_margin_start(24);
    foot.set_margin_end(24);
    foot.set_margin_top(12);
    foot.set_margin_bottom(12);
    foot.append(&everything_row(&everything, &boxes, all_mb));
    foot.append(&bar);
    page.add_bottom_bar(&foot);
    page.set_bottom_bar_style(adw::ToolbarStyle::Raised);
    refresh();
    later_2.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    download.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        dialog,
        #[strong]
        ticks,
        move |_| {
            download_additional(&state, files_for(&*ticks.borrow()));
            dialog.close();
        }
    ));
    page
}

fn tile_row(
    index: usize,
    tile: &'static Tile,
    check: &gtk::CheckButton,
    ticks: &Rc<RefCell<[bool; TILES.len()]>>,
    refresh: &Rc<impl Fn() + 'static>,
) -> (adw::ActionRow, u64) {
    let files = files_of(tile.models);
    let here = not_yet_here(files.clone()).is_empty();
    let mb = megabytes(&files);
    let missing = megabytes(&not_yet_here(files));

    let row = adw::ActionRow::new();
    row.set_title(tile.title);
    row.set_subtitle(tile.line);
    row.add_prefix(&preview(&tile.clip, &row));
    let size = gtk::Label::new(Some(&if here { "Installed".to_string() } else { size_text(mb) }));
    size.add_css_class("dim-label");
    size.add_css_class("numeric");
    row.add_suffix(&size);
    check.set_valign(gtk::Align::Center);
    check.update_property(&[gtk::accessible::Property::Label(tile.title)]);
    check.set_active(tile.ticked && !here);
    check.set_sensitive(!here);
    if here {
        ticks.borrow_mut()[index] = false;
    }
    row.add_suffix(check);
    row.set_activatable_widget(Some(check));
    check.connect_toggled(glib::clone!(
        #[strong]
        ticks,
        #[strong]
        refresh,
        move |check| {
            ticks.borrow_mut()[index] = check.is_active();
            refresh();
        }
    ));
    (row, missing)
}

const CLIP: (i32, i32) = (120, 80);

fn preview(clip: &'static Clip, row: &adw::ActionRow) -> gtk::Frame {
    let still = gtk::gdk::Texture::from_bytes(&glib::Bytes::from_static(clip.2)).ok();
    let picture = gtk::Picture::new();
    picture.set_paintable(still.as_ref());
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_size_request(CLIP.0, CLIP.1);
    picture.set_can_shrink(true);
    let frame = gtk::Frame::new(None);
    frame.add_css_class("print");
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.set_valign(gtk::Align::Center);
    frame.set_margin_top(8);
    frame.set_margin_bottom(8);
    frame.set_child(Some(&picture));

    let media: Rc<RefCell<Option<gtk::MediaFile>>> = Rc::default();
    let hover = gtk::EventControllerMotion::new();
    hover.connect_enter(glib::clone!(
        #[weak]
        picture,
        #[strong]
        media,
        #[strong]
        still,
        move |_, _, _| {
            if !can_play() {
                return;
            }
            let made = media.borrow_mut().get_or_insert_with(|| open_clip(clip, &picture, still.clone())).clone();
            if made.error().is_none() {
                if made.is_prepared() {
                    picture.set_paintable(Some(&made));
                }
                made.play();
            }
        }
    ));
    hover.connect_leave(glib::clone!(
        #[weak]
        picture,
        #[strong]
        media,
        #[strong]
        still,
        move |_| {
            if let Some(media) = media.borrow().as_ref() {
                media.pause();
                media.seek(0);
            }
            picture.set_paintable(still.as_ref());
        }
    ));
    row.add_controller(hover);
    frame
}

fn can_play() -> bool {
    static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CAN.get_or_init(|| {
        let listed = |name: &str| std::env::var_os(name).map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>());
        let mut folders =
            listed("GST_PLUGIN_SYSTEM_PATH_1_0").or_else(|| listed("GST_PLUGIN_SYSTEM_PATH")).unwrap_or_else(|| {
                ["/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu", "/app/lib"]
                    .iter()
                    .map(|lib| Path::new(lib).join("gstreamer-1.0"))
                    .collect()
            });
        folders.extend(listed("GST_PLUGIN_PATH_1_0").or_else(|| listed("GST_PLUGIN_PATH")).unwrap_or_default());
        plugins_for_loops(&folders)
    })
}

fn warm_loops() {
    if !can_play() {
        return;
    }
    std::thread::spawn(|| unsafe {
        let library = libc::dlopen(c"libgstreamer-1.0.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
        if library.is_null() {
            return;
        }
        let init = libc::dlsym(library, c"gst_init_check".as_ptr());
        if !init.is_null() {
            let init: extern "C" fn(*mut i32, *mut *mut *mut i8, *mut *mut std::ffi::c_void) -> i32 =
                std::mem::transmute(init);
            init(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        }
    });
}

fn plugins_for_loops(folders: &[PathBuf]) -> bool {
    let has = |plugin: &str| folders.iter().any(|folder| folder.join(format!("libgst{plugin}.so")).is_file());
    has("playback") && has("matroska") && (has("vpx") || has("libav"))
}

fn open_clip(clip: &Clip, picture: &gtk::Picture, still: Option<gtk::gdk::Texture>) -> gtk::MediaFile {
    let folder = glib::user_cache_dir().join("numa").join("wizard-loops");
    let file = folder.join(format!("{}.webm", clip.0));
    if std::fs::metadata(&file).map(|meta| meta.len()).ok() != Some(clip.1.len() as u64) {
        let written = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, clip.1));
        if let Err(err) = written {
            log::warn!("could not keep the loop {}: {err}", file.display());
        }
    }
    let media = gtk::MediaFile::for_filename(&file);
    media.set_loop(true);
    media.set_muted(true);
    media.connect_prepared_notify(glib::clone!(
        #[weak]
        picture,
        move |media| {
            if media.is_prepared() && media.error().is_none() && media.is_playing() {
                picture.set_paintable(Some(media));
            }
        }
    ));
    media.connect_error_notify(glib::clone!(
        #[weak]
        picture,
        move |media| {
            if let Some(err) = media.error() {
                log::info!("a first-start loop will not play, its first frame stays: {err}");
                picture.set_paintable(still.as_ref());
            }
        }
    ));
    media
}

fn everything_row(everything: &gtk::CheckButton, boxes: &[gtk::CheckButton], all_mb: u64) -> gtk::ListBox {
    let boxes = boxes.to_vec();
    let row = adw::ActionRow::new();
    row.set_title("Download Everything");
    row.set_subtitle(&format!("All of the above · {} · best on Wi-Fi", size_text(all_mb)));
    everything.set_valign(gtk::Align::Center);
    row.add_suffix(everything);
    row.set_activatable_widget(Some(everything));
    everything.update_property(&[gtk::accessible::Property::Label("Download Everything")]);
    everything.connect_toggled(glib::clone!(
        #[strong]
        boxes,
        move |everything| {
            for check in boxes.iter().filter(|check| check.is_sensitive()) {
                check.set_active(everything.is_active());
            }
        }
    ));
    boxed_list(&[row])
}

fn boxed_list(rows: &[adw::ActionRow]) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    for row in rows {
        list.append(row);
    }
    list
}

fn ask_once(state: &App, dialog: &adw::Dialog) {
    dialog.connect_closed(glib::clone!(
        #[strong]
        state,
        move |_| {
            state.catalog.remember(WIZARD, &true);
            state.catalog.remember(OFFERED_MODELS, &true);
        }
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wizard_opens_on_a_first_start_only() {
        assert!(opens(None, 0));
        assert!(!opens(Some(true), 0), "finished or skipped: never again");
        assert!(!opens(None, 2), "an update from before the wizard");
    }

    #[test]
    fn four_things_are_ticked_at_first_and_nothing_downloads_unasked() {
        let ticked: Vec<&str> = TILES.iter().filter(|tile| tile.ticked).map(|tile| tile.title).collect();
        assert_eq!(ticked, ["Sky and greenery", "Click to select", "Faces and people", "Closed eyes"]);
        assert!(files_for(&[false; TILES.len()]).is_empty());
        assert_eq!(size_text(0), "< 1 MB");
        assert_eq!(size_text(140), "140 MB");
        assert_eq!(size_text(2200), "2.2 GB");
    }

    #[test]
    fn the_walk_is_counted_then_summed_up() {
        assert_eq!(walk_line(Walk::Reading(0)), "Finding photographs…");
        assert_eq!(walk_line(Walk::Reading(1234)), "Finding photographs… 1\u{a0}234 so far");
        assert_eq!(walk_line(Walk::Found(1)), "1 photograph found.");
        assert_eq!(walk_line(Walk::Found(0)), "No photographs in this folder. Choose another one.");
    }

    #[test]
    fn every_tile_has_its_loop() {
        for tile in &TILES {
            assert!(!tile.clip.1.is_empty() && !tile.clip.2.is_empty(), "{} has no loop", tile.clip.0);
        }
    }

    #[test]
    fn a_loop_plays_only_where_gstreamer_can_play_it() {
        let folder = std::env::temp_dir().join(format!("numa-gst-plugins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let folders = [folder.clone()];
        assert!(!plugins_for_loops(&folders), "no plugins: the first frame stays");
        for plugin in ["playback", "matroska"] {
            std::fs::write(folder.join(format!("libgst{plugin}.so")), b"").unwrap();
        }
        assert!(!plugins_for_loops(&folders), "no VP9 decoder");
        std::fs::write(folder.join("libgstvpx.so"), b"").unwrap();
        assert!(plugins_for_loops(&folders));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
