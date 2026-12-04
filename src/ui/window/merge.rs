use super::*;

pub(super) fn merge_selection(state: &App, burst: Option<burst::Mode>) {
    let Some(paths) = merge_frames(state, burst) else {
        state.toast(match burst {
            None => "Select at least two exposures",
            Some(_) => "Select two frames or more of one burst",
        });
        return;
    };
    if MERGING.replace(true) {
        return;
    }
    let what = merge_name(burst);
    state.toast(&format!("Merging {} frames: {what}…", paths.len().min(burst::MOST)));

    let state = state.clone();
    let sources = paths.clone();
    let edge = proxy_edge(&state);
    glib::spawn_future_local(async move {
        let merged = busy(&state, &format!("Merging: {what}…"), move || {
            let full = merged(&paths, burst)?;
            Ok::<_, String>(full.downscaled(edge).unwrap_or(full))
        })
        .await;
        MERGING.set(false);

        let proxy = match merged {
            Ok(Ok(proxy)) => proxy,
            Ok(Err(err)) => {
                state.toast(&format!("Merge failed: {err}"));
                return;
            }
            Err(_) => {
                state.toast("Merge was cancelled");
                return;
            }
        };

        open_merged(&state, proxy, sources, burst);
    });
}

thread_local! {

    static MERGING: Cell<bool> = const { Cell::new(false) };
}

fn merge_frames(state: &App, burst: Option<burst::Mode>) -> Option<Vec<PathBuf>> {
    let cards = state.grid.cards.borrow();
    let mut chosen: Vec<&Photo> = selected_ids(state).iter().filter_map(|id| cards.get(id)).collect();
    if chosen.len() < 2 {
        return None;
    }
    if burst.is_some() {
        let one = chosen[0].burst;
        if one.is_none() || chosen.iter().any(|photo| photo.burst != one) {
            return None;
        }
        chosen.sort_by_key(|photo| (!photo.best_of_burst, photo.taken, photo.path.clone()));
    }
    Some(chosen.iter().map(|photo| photo.path.clone()).collect())
}

pub(super) fn can_merge(state: &App, burst: Option<burst::Mode>) -> bool {
    merge_frames(state, burst).is_some()
}

pub(super) fn merged(paths: &[PathBuf], burst: Option<burst::Mode>) -> Result<LinearImage, String> {
    if let Some(mode) = burst {
        return burst::merge(paths.len(), mode, |index| raw::decode_with_exposure(&paths[index]));
    }
    let mut frames = Vec::with_capacity(paths.len());
    for path in paths {
        let (image, exposure) = raw::decode_with_exposure(path)?;
        let exposure = exposure.ok_or_else(|| format!("{} has no exposure metadata", path.display()))?;
        frames.push(bracket::Frame { image, exposure });
    }
    bracket::merge(&frames)
}

pub(super) fn merge_name(burst: Option<burst::Mode>) -> &'static str {
    match burst {
        None => "HDR",
        Some(burst::Mode::LessNoise) => "Less Noise",
        Some(burst::Mode::LongExposure) => "Long Exposure",
    }
}

pub(super) fn open_merged(state: &App, proxy: LinearImage, paths: Vec<PathBuf>, burst: Option<burst::Mode>) {

    begin_open(state);
    state.canvas.set_paintable(gtk::gdk::Paintable::NONE);
    state.editor_page.before.set_active(false);

    state.overlays.face_names.borrow_mut().clear();
    leave_crop(state);
    state.render.loading_full.set(false);
    state.crop.rect.set([0.0, 0.0, 1.0, 1.0]);

    state.applying.set(true);
    state.crop.straighten.set_value(0.0);
    state.applying.set(false);

    let as_shot = proxy
        .profile
        .map(|profile| profile.as_shot_white_balance())
        .unwrap_or(WhiteBalance { temperature: 5500.0, tint: 0.0 });

    let mut document = Document::new("merged".to_string());

    if burst.is_none() {
        document.set_basic(Basic::with(|b| b.presence.hdr = 50.0));
    }
    let basic = document.basic();

    let working_key = colour_key(&document);
    let inputs = render_inputs(&document);
    let working = render::to_working_space(&document, &proxy, &inputs);
    let full_size = (proxy.width, proxy.height);

    *state.open.borrow_mut() = Some(OpenPhoto {
        source: Source::Bracket { paths, burst },
        inputs,
        summary: None,

        lens_corrected: false,
        segmentation: None,
        mask_frame: None,
        embedding: None,
        embedding_pending: false,
        faces_pending: false,
        people: Vec::new(),
        segmenting: false,
        chips: None,
        draft: None,
        full_size,
        proxy: proxy.into(),
        working: working.into(),
        working_key,
        full_working: None,
        full_working_key: None,
        full_native: None,
        view: None,
        draft_view: None,
        behind: None,
            tone_guide: None,
        baseline: None,
        before_preset: None,
        history: History::new(EditState::of(&document)),
        document,
        as_shot,
        edits_unreadable: false,
    });

    state.zooming.level.set(FIT_ZOOM);
    startup::show_editor(state);

    state.applying.set(true);
    state.sliders.write(basic);
    state.mask_overlay.sliders_hold.set(None);
    state.sliders.write_white_balance(as_shot);
    refresh_slider_marks(state);
    state.applying.set(false);
    state.light.curve_area.queue_draw();

    sync_document(state);

    refresh_profile_picker(state);
    write_lens(state);
    refresh_crumbs(state);
    refresh_info(state);
    request_render(state);
}
