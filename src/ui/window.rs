use adw::prelude::*;
use gtk::{gio, glib};
#[cfg(test)]
use numa::core::beautify::Beautify;
use numa::core::color::{self, WhiteBalance};
use numa::core::curve::Curve;
use numa::core::document::{
    Balance, Basic, Calibration, Detail, Document, EditParts, Effects, Optics, Perspective, Presence, Tone,
};
use numa::core::grading::{Grading, Range};
use numa::core::image::LinearImage;
use numa::core::mask::{Alpha, Mask, Pixels, RegionPoint, Shape, Stroke};
use numa::core::mixer::{Mixer, BANDS};
use numa::core::point::PointColour;
#[cfg(test)]
use numa::core::point::PointColours;
use numa::core::retouch::{Retouch, Spot};
use numa::core::space::ColourSpace;
use numa::cull;
use numa::io::catalog::{Catalog, FileType, Filter, Flag, Info, Label, Library, Photo, SetTime, Sort};
use numa::io::dcp;
use numa::io::export;
use numa::io::raw;
use numa::render;
use numa::render::bracket;
use numa::render::burst;
use numa::render::sam;
use numa::render::segment::{self, Segmentation};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use crate::ui::justified::{self, Justified};
use crate::ui::thumbnail;

mod activity;
mod add_library;
mod add_photos;
mod adjust_time;
mod ai_denoise;
mod album_add_days;
mod album_card;
mod album_chapter;
mod album_cover;
mod album_dates;
mod album_days;
mod album_page;
mod album_people;
mod album_round;
mod album_share;
mod album_trip;
mod album_words;
mod albums;
mod audit;
mod auto_plan;
mod badges;
mod band;
mod busy;
mod camera_look;
mod caption;
mod card_render;
mod cards;
mod choosing;
mod client_picks;
mod clocks;
mod colour;
mod compare;
mod copy_paste;
mod crop;
mod cullbar;
mod culling;
mod day_order;
mod desktop;
mod detail;
mod downloads;
mod editor_page;
mod effects;
mod experiments;
mod export_album;
mod export_ui;
mod exporting;
mod feel;
mod filmstrip;
mod filter;
mod filter_menu;
mod folder_card;
mod folder_offers;
mod folder_rules;
mod folders;
mod from_apps;
mod geometry;
mod grade;
mod grid;
mod head_strip;
mod header;
mod history;
mod home;
mod home_fetch;
mod home_leftovers;
mod home_pair;
mod home_sync;
mod icons;
mod import_done;
mod import_jpegs;
mod import_look;
mod import_verdict;
mod importing;
mod info;
mod info_fields;
mod kit;
mod libraries;
mod libraries_dialog;
mod library_bar;
mod library_page;
mod light;
mod live_shot;
mod live_view;
mod loupe;
mod loupe_group;
mod loupe_zoom;
mod lut;
mod map_view;
mod mask_edits;
mod mask_list;
mod mask_overlay;
mod mask_parts;
mod masks;
mod measure;
mod menu_marks;
mod merge;
mod move_library;
mod open;
mod overlays;
mod own_profile;
mod panel;
mod panel_sliders;
mod panel_values;
mod people;
mod picker;
mod pipeline;
mod pipettes;
mod places;
mod places_page;
mod preferences;
mod prefetch;
mod presets;
mod rating;
mod reference;
mod render_job;
mod render_loop;
mod retouch;
mod retouch_overlay;
mod same_photos;
mod scrubber;
mod self_test;
mod sidebar;
mod sidecars;
mod signals;
mod slider;
mod spots;
mod startup;
mod tethering;
mod text_field;
mod tidy;
mod today;
mod today_trip;
mod tracks;
mod trip_make;
mod unusable;
mod updates;
mod whats_new;
mod wizard;
mod wizard_list;
mod zoom;
mod zooming;
use clocks::*;
mod proof;
mod tokens;
mod words;
use add_library::*;
use albums::*;
use audit::*;
use auto_plan::*;
use badges::*;
use busy::*;
use caption::*;
use card_render::*;
use cards::*;
use client_picks::*;
use colour::*;
use compare::*;
use copy_paste::*;
use crop::*;
use culling::*;
use desktop::*;
use detail::*;
use editor_page::*;
use effects::*;
use export_ui::*;
use filmstrip::*;
use filter::*;
use folders::*;
use geometry::*;
use grade::*;
use grid::*;
pub use header::show_app_about;
use header::*;
use history::*;
use icons::*;
use importing::*;
use info::*;
use kit::*;
use libraries::*;
use libraries_dialog::*;
use library_page::*;
use light::*;
use live_shot::*;
use live_view::*;
use loupe::*;
use mask_edits::*;
use mask_list::*;
use mask_overlay::*;
use mask_parts::*;
use mask_toolbar::*;
use masks::*;
use measure::*;
use merge::*;
use open::*;
use overlays::*;
use panel::*;
use panel_sliders::*;
use panel_values::*;
use people::*;
use picker::*;
use pipeline::*;
use pipettes::*;
use preferences::*;
use presets::*;
use rating::*;
use reference::*;
use render_job::*;
use render_loop::*;
use retouch::*;
use retouch_overlay::*;
use self_test::*;
pub use self_test::{request_self_test, self_test_failed};
use sidecars::*;
use slider::*;
use tethering::*;
use updates::*;
use zoom::*;
use zooming::*;

const GRID_THUMB_EDGE: u32 = numa::io::thumbs::LIBRARY_EDGE;

const PROXY_EDGE: u32 = 2400;
const PROXY_FLOOR: u32 = 1400;

const SLIDER_COUNT: usize = 40;

const FIT_ZOOM: f64 = 0.0;

const ZOOM_PER_NOTCH: f64 = 1.25;

const MAX_ZOOM: f64 = 8.0;

const FULL_RESOLUTION_ZOOM: f64 = 1.0;

fn needs_full_resolution(state: &App, zoom: f64) -> bool {
    let open = state.open.borrow();
    match open.as_ref() {
        Some(photo) => zoom > proxy_runs_out_at(photo),
        None => zoom >= FULL_RESOLUTION_ZOOM,
    }
}

const PANEL_WIDTH: i32 = 372;

const RAIL_WIDTH: i32 = 68;

const FILMSTRIP_STEP: f64 = 110.0;

const LAST_LIBRARY: &str = "last-library";

const WINDOW_STATE: &str = "window";
const GRID_FILTER: &str = "filter";

const GRID_SIZES: &str = "grid-sizes";

const OFFERED_MODELS: &str = "offered-models";

const OFFERED_MENU_ENTRY: &str = "offered-menu-entry";
const EXPORT_SETTINGS: &str = "export";

const COPY_EDGE: &str = "copy-edge";

#[derive(serde::Serialize, serde::Deserialize)]
struct WindowState {
    width: i32,
    height: i32,
    maximised: bool,
}

const CSS: &str = include_str!("style.css");

const TOKENS: &str = include_str!("tokens.css");

fn stylesheet(dark: bool, high_contrast: bool) -> String {
    let (tokens, contrast) = TOKENS.split_once("/* contrast */").unwrap_or((TOKENS, ""));
    let (dark_half, light_half) = tokens.split_once("/* light */").unwrap_or((tokens, ""));
    let (contrast_dark, contrast_light) = contrast.split_once("/* contrast light */").unwrap_or((contrast, ""));
    let light = |half: &'static str| if dark { "" } else { half };
    let contrast = if high_contrast { format!("{contrast_dark}{}", light(contrast_light)) } else { String::new() };

    let sea = format!("@define-color numa_map_sea {};\n", map_view::colour(dark, "water"));
    format!("{dark_half}{}{contrast}{sea}{CSS}", light(light_half))
}

fn load_css() {
    let provider = gtk::CssProvider::new();
    let style = adw::StyleManager::default();
    let load = |provider: &gtk::CssProvider, style: &adw::StyleManager| {
        provider.load_from_string(&stylesheet(style.is_dark(), style.is_high_contrast()))
    };
    load(&provider, &style);
    style.connect_dark_notify(glib::clone!(
        #[strong]
        provider,
        move |style| load(&provider, style)
    ));
    style.connect_high_contrast_notify(glib::clone!(
        #[strong]
        provider,
        move |style| load(&provider, style)
    ));

    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

        #[cfg(debug_assertions)]
        gtk::IconTheme::for_display(&display).add_search_path(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
    }
}

#[derive(Clone)]
struct App {

    catalog: Rc<Catalog>,

    libraries: libraries::State,

    grid: grid::State,

    open: Rc<RefCell<Option<OpenPhoto>>>,

    zooming: zooming::State,
    stack: gtk::Stack,
    canvas: gtk::Picture,

    colour: colour::State,

    info: info::State,

    editor_page: editor_page::State,

    crop: crop::State,

    overlays: overlays::State,

    light: light::State,

    sliders: Sliders,

    applying: Rc<Cell<bool>>,

    render: render_loop::State,

    open_generation: Rc<Cell<u64>>,

    filmstrip: filmstrip::State,

    grade: grade::State,

    retouch: retouch::State,

    mask_overlay: mask_overlay::State,

    busy: Rc<Cell<bool>>,

    panel: panel::State,

    masks: masks::State,

    reference: reference::State,

    loupe: loupe::State,

    compare: compare::State,

    copy_paste: copy_paste::State,

    export: export_ui::State,
    toasts: adw::ToastOverlay,
}

impl App {

    fn toast(&self, message: &str) {
        self_test::told(message);
        self.toasts.add_toast(adw::Toast::new(&glib::markup_escape_text(message)));
    }
}

pub fn build_window(app: &adw::Application) -> adw::ApplicationWindow {
    load_css();

    let window = adw::ApplicationWindow::new(app);
    window.set_title(Some("Numa"));

    let Some(catalog) = open_catalog_or_explain(app, &window) else { return window };

    crate::ui::power::watch();
    downloads::start_gpu(&catalog);
    start_automatic_profile(&catalog);
    start_preview_budget(&catalog);

    let canvas = gtk::Picture::new();
    canvas.set_can_shrink(true);
    canvas.set_content_fit(gtk::ContentFit::Contain);

    let empty = kit::empty_page(numa::io::pages::Page::NoMatches, |_| {});

    let state = App {
        catalog: Rc::new(catalog),
        libraries: libraries::State::new(),
        grid: grid::State::new(empty),
        open: Rc::new(RefCell::new(None)),
        zooming: zooming::State::new(&canvas),
        stack: gtk::Stack::new(),
        canvas,
        colour: colour::State::new(),
        info: info::State::new(),
        editor_page: editor_page::State::new(),
        crop: crop::State::new(),
        overlays: overlays::State::new(),
        light: light::State::new(),
        sliders: Sliders::new(),
        applying: Rc::new(Cell::new(false)),
        render: render_loop::State::new(),
        open_generation: Rc::new(Cell::new(0)),
        filmstrip: filmstrip::State::new(),
        grade: grade::State::new(),
        masks: masks::State::new(),
        retouch: retouch::State::new(),
        mask_overlay: mask_overlay::State::new(),
        busy: Rc::new(Cell::new(false)),
        panel: panel::State::new(),
        reference: reference::State::new(),
        loupe: loupe::State::new(),
        compare: compare::State::new(),
        copy_paste: copy_paste::State::new(),
        export: export_ui::State::new(),
        toasts: adw::ToastOverlay::new(),
    };

    recall_window_state(&state, &window);
    build_window_content(&state, &window);
    install_window_lifecycle(&state, &window);

    window
}

fn open_catalog_or_explain(app: &adw::Application, window: &adw::ApplicationWindow) -> Option<Catalog> {
    match Catalog::open_default() {
        Ok(catalog) => Some(catalog),
        Err(err) => {

            let dialog = adw::AlertDialog::new(Some("Cannot open the catalog"), Some(&err));
            dialog.add_response("quit", "Quit");
            dialog.present(Some(window));
            let app = app.clone();
            dialog.connect_response(None, move |_, _| app.quit());
            None
        }
    }
}

fn recall_window_state(state: &App, window: &adw::ApplicationWindow) {

    match state.catalog.recall::<WindowState>(WINDOW_STATE) {
        Some(remembered) => {
            window.set_default_size(remembered.width.max(640), remembered.height.max(480));
            if remembered.maximised {
                window.maximize();
            }
        }
        None => window.set_default_size(1280, 860),
    }
    if let Some(filter) = state.catalog.recall::<Filter>(GRID_FILTER) {
        *state.libraries.filter.borrow_mut() = filter;
    }
    if let Some(settings) = state.catalog.recall::<export::ExportSettings>(EXPORT_SETTINGS) {
        *state.export.settings.borrow_mut() = settings;
    }
}

fn build_window_content(state: &App, window: &adw::ApplicationWindow) {
    tethering::recall(state);
    export_ui::recall_hdr(state);
    experiments::recall(state);

    watch_the_button(state, window);

    state.stack.set_transition_type(gtk::StackTransitionType::None);
    state.stack.add_named(&build_library_page(state, window), Some("library"));

    state.stack.add_named(&today::page(state), Some("today"));
    for (column, name) in [
        (&state.libraries.albums, "albums"),
        (&state.libraries.people, "people"),
        (&state.libraries.home, "home"),
        (&state.libraries.tidy, "tidy"),
    ] {
        state.stack.add_named(&build_page(column), Some(name));
    }

    state.stack.add_named(&album_page::build(state), Some("album"));
    album_chapter::install_actions(state, window);

    state.stack.add_named(&places_page::build(state), Some("places"));

    state.stack.add_named(&library_bar::page(state, &build_page(&state.libraries.shelves)), Some("libraries"));
    state.stack.set_visible_child_name("library");

    state.stack.connect_visible_child_name_notify(glib::clone!(
        #[strong(rename_to = wall)]
        state.grid.wall,
        move |stack| {
            if stack.visible_child_name().as_deref() == Some("library") {
                let wall = wall.clone();
                glib::idle_add_local_once(move || {
                    wall.grab_focus();
                });
            }
        }
    ));

    glib::idle_add_local_once(glib::clone!(
        #[strong]
        state,
        move || startup::ensure_editor_page(&state)
    ));

    let view = adw::ToolbarView::new();
    view.add_top_bar(&build_header(state, window));
    view.add_top_bar(&banners(state));
    view.set_content(Some(&state.stack));

    state.stack.connect_visible_child_name_notify(glib::clone!(
        #[weak]
        view,
        move |stack| {
            let page = stack.visible_child_name();

            match page.as_deref() {
                Some("editor") => view.add_css_class("ruled"),
                _ => view.remove_css_class("ruled"),
            }
            today::under_bar(&view, page.as_deref() == Some("today"));
        }
    ));

    state.toasts.set_child(Some(&view));
    window.set_content(Some(&sidebar::build(state, window, &state.toasts)));

    install_rating_shortcuts(state, window);

    for key in ["library-view", "rapid-clipping"] {
        state.catalog.forget(key);
    }

    name_icon_buttons(view.upcast_ref());
    startup::fill_the_window(state, window);

    glib::timeout_add_seconds_local_once(60, || {
        std::thread::spawn(|| {
            unsafe { libc::nice(19) };
            let freed = numa::io::thumbs::prune(numa::io::thumbs::CACHE_BUDGET);
            if freed > 0 {
                log::info!("thumbnail cache: {} MB of the least used let go", freed >> 20);
            }
        });
    });
}

fn install_window_lifecycle(state: &App, window: &adw::ApplicationWindow) {

    window.connect_is_active_notify(glib::clone!(
        #[strong]
        state,
        move |window| {
            if window.is_active() {
                rescan_in_background(&state, false);

                folder_offers::look(&state);

                today_trip::to_front(&state);
            }
        }
    ));

    window.connect_close_request(glib::clone!(
        #[strong]
        state,
        move |window| {
            save_open_edits(&state);

            loupe::flush_decisions(&state);

            if let Some(library) = state.libraries.current.borrow().as_ref() {
                state.catalog.keep_for_offline(library.id);
            }

            let (width, height) = window.default_size();
            state.catalog.remember(WINDOW_STATE, &WindowState { width, height, maximised: window.is_maximized() });
            glib::Propagation::Proceed
        }
    ));
}

fn render_inputs(document: &Document) -> render::RenderInputs {
    numa::io::inputs::render_inputs(document)
}

struct OpenPhoto {
    source: Source,

    edits_unreadable: bool,
    proxy: Arc<LinearImage>,

    working: Arc<LinearImage>,

    draft: Option<Arc<LinearImage>>,

    inputs: render::RenderInputs,

    summary: Option<raw::Summary>,

    lens_corrected: bool,

    segmentation: Option<Arc<Segmentation>>,

    mask_frame: Option<Arc<image::RgbImage>>,

    embedding: Option<Arc<sam::Embedding>>,
    embedding_pending: bool,

    faces_pending: bool,

    people: Vec<SeenFace>,

    segmenting: bool,

    chips: Option<numa::io::masks::Chips>,

    full_size: (u32, u32),

    full_working: Option<Arc<LinearImage>>,

    full_working_key: Option<(ColourKey, FullHeld)>,

    full_native: Option<Native>,

    view: Option<ViewTile>,

    draft_view: Option<ViewTile>,

    behind: Option<(u64, Arc<image::RgbImage>)>,

    tone_guide: Option<(u64, bool, Arc<render::local::ToneGuide>)>,

    baseline: Option<gtk::gdk::Paintable>,

    working_key: ColourKey,
    document: Document,

    before_preset: Option<PresetOn>,
    history: History,

    as_shot: WhiteBalance,
}

#[derive(Clone)]
enum Source {

    Photo { id: i64, path: PathBuf },

    Bracket { paths: Vec<PathBuf>, burst: Option<burst::Mode> },
}

impl Source {

    fn full_resolution(&self) -> Result<LinearImage, String> {
        match self {

            Source::Photo { path, .. } if raw::is_raw(path) => raw::decode_linear_best(path),
            Source::Photo { path, .. } => raw::decode_linear_any(path),
            Source::Bracket { paths, burst } => merged(paths, *burst),
        }
    }

    fn name(&self) -> PathBuf {
        match self {
            Source::Photo { path, .. } => path.clone(),
            Source::Bracket { paths, burst } => {
                let stem = paths
                    .first()
                    .and_then(|path| path.file_stem())
                    .map_or_else(|| "merged".to_string(), |stem| stem.to_string_lossy().to_string());
                PathBuf::from(format!("{stem} {}", merge_name(*burst)))
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod shelves;

#[cfg(test)]
mod crop_aspect;

#[cfg(test)]
mod brush_scale;

mod how_made;
mod hud;
mod mask_toolbar;
mod watermark;
