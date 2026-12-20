use super::*;

use numa::io::models::{packed, ModelFile, MIRROR, MODELS, PROFILES as PROFILES_ARCHIVE};

const GPU_PLUGIN_WHEEL: [ModelFile; 2] = [(
    "onnxruntime_ep_webgpu-0.3.0-py3-none-manylinux_2_28_x86_64.whl",
    "https://files.pythonhosted.org/packages/97/9c/d37bc05c56c3d91d44585db7bebbf0f068ece5d01df5b3898449771d4bf2/onnxruntime_ep_webgpu-0.3.0-py3-none-manylinux_2_28_x86_64.whl",
    6_599_236, "865ce82d80319d7f259a4a65e66e32834f0f117db55ae4377868b4f28016e7bf",
), (

    "scunet_color_real_psnr_fp16.onnx",
    "https://github.com/simmmmm/Numa/releases/download/models/scunet_color_real_psnr_fp16.onnx",
    40_325_163, "83bd516b28c9d6a3fb733d33fc81c840407764d82d273d43b98903bd21e231cc",
)];

const GPU_ENABLED: &str = "gpu-acceleration";

const GPU_GUARD: &str = "gpu-attempt";

const DECODE_GUARD: &str = "gpu-decode-attempt";

fn download_dir(file: &str) -> PathBuf {
    if file.ends_with(".tar.gz") {
        numa::core::paths::data_dir()
    } else {
        numa::core::paths::models_dir()
    }
}

fn model_on_disk(entry @ (file, ..): &ModelFile) -> Option<PathBuf> {
    if file.ends_with(".tar.gz") {
        let unpacked = dcp::downloaded_profiles_dir();
        return unpacked.is_dir().then_some(unpacked);
    }
    if file.ends_with(".whl") {
        return numa::infer::gpu_plugin(&numa::core::paths::models_dir());
    }
    numa::io::models::on_disk(entry)
}

fn unpack_wheel(wheel: &Path, dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(wheel).map_err(|err| err.to_string())?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|err| err.to_string())?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|err| err.to_string())?;

        let name = entry.enclosed_name().and_then(|path| Some(path.file_name()?.to_owned()));
        let keep = match name.as_deref().and_then(|name| name.to_str()) {
            Some(name) if name == numa::infer::GPU_PLUGIN => name.to_string(),
            Some("LICENSE") => "onnxruntime_providers_webgpu.LICENSE.txt".to_string(),
            Some("ThirdPartyNotices.txt") => "onnxruntime_providers_webgpu.ThirdPartyNotices.txt".to_string(),
            _ => continue,
        };
        let mut out = std::fs::File::create(dir.join(keep)).map_err(|err| err.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|err| err.to_string())?;
    }

    match dir.join(numa::infer::GPU_PLUGIN).is_file() {
        true => Ok(()),
        false => Err(format!("no {} inside the wheel", numa::infer::GPU_PLUGIN)),
    }
}

fn profiles_available() -> bool {
    let own = dcp::profiles_dir();
    let numa = dcp::numa_profiles_dir();
    dcp::search_paths().into_iter().filter(|dir| Some(dir) != own.as_ref() && Some(dir) != numa.as_ref()).any(|dir| {
        std::fs::read_dir(dir).is_ok_and(|entries| {
            entries.flatten().any(|entry| entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dcp")))
        })
    })
}

pub(super) fn megabytes(files: &[ModelFile]) -> u64 {
    (files.iter().map(fetched_bytes).sum::<u64>() + 500_000) / 1_000_000
}

fn fetched_bytes(file: &ModelFile) -> u64 {
    packed(file.0).map_or(file.2, |packed| packed.2)
}

use numa::io::models::files_of;

pub(super) fn offer_additional_files(state: &App) {
    let any = MODELS.iter().any(|(_, _, files)| files.iter().all(|file| model_on_disk(file).is_some()));
    if any || state.catalog.recall::<bool>(OFFERED_MODELS).unwrap_or(false) {
        return;
    }
    let banner = &state.grid.extras_banner;
    banner.set_title("Some tools need extra files: Select, Faces, AI Denoise");
    banner.set_button_label(Some("Download…"));
    banner.connect_button_clicked(glib::clone!(
        #[strong]
        state,
        move |banner| {
            banner.set_revealed(false);
            if let Some(window) = state.stack.root().and_downcast::<adw::ApplicationWindow>() {
                additional_files_dialog(&state, &window);
            }
        }
    ));
    banner.set_revealed(true);
}

pub(super) fn get_models_button(state: &App) -> gtk::Button {
    let button = gtk::Button::with_label("Get Models…");
    button.set_halign(gtk::Align::Start);
    button.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |button| {
            if let Some(window) = button.root().and_downcast::<adw::ApplicationWindow>() {
                additional_files_dialog(&state, &window);
            }
        }
    ));
    button
}

fn additional_files_dialog(state: &App, window: &adw::ApplicationWindow) {
    let missing = missing_model_files();

    let dialog = adw::Dialog::new();
    dialog.set_content_width(560);
    let view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_title(false);
    view.add_top_bar(&header);

    let column = gtk::Box::new(gtk::Orientation::Vertical, 18);
    column.set_margin_start(24);
    column.set_margin_end(24);
    column.set_margin_bottom(24);

    let icon = gtk::Image::from_icon_name("folder-download-symbolic");
    icon.set_pixel_size(64);
    icon.add_css_class("dim-label");
    column.append(&icon);
    let title = gtk::Label::new(Some("Additional files"));
    title.add_css_class("title-1");
    column.append(&title);
    let intro = gtk::Label::new(Some(
        "A few features need extra files that are not part of the download. \
         Everything else in Numa works without them.",
    ));
    intro.set_wrap(true);
    intro.add_css_class("body");
    intro.set_justify(gtk::Justification::Center);
    column.append(&intro);

    let features = adw::PreferencesGroup::new();
    let mut rows = vec![
        (
            "weather-few-clouds-symbolic",
            "Masks that find things for you",
            "The sky, greenery, buildings, water, people",
            files_of(&["EfficientViT-Seg B2"]),
        ),
        (
            "input-mouse-symbolic",
            "Select anything with a click",
            "Including things no preset has a name for",
            files_of(&["SlimSAM"]),
        ),
        (
            "edit-cut-symbolic",
            "Clean edges",
            "Hair, fur and feathers in a subject mask",
            files_of(&["BiRefNet", "ViTMatte-S"]),
        ),
        (
            "system-users-symbolic",
            "Faces and people",
            "Face retouching, browsing by person, and closed eyes in culling",
            files_of(&["YuNet", "SFace", "Open-closed eye"]),
        ),
        (
            "emoji-nature-symbolic",
            "Animals by name",
            "A subject mask that says Bird or Dog",
            files_of(&["PP-ResNet50"]),
        ),
        (
            "image-x-generic-symbolic",
            "AI denoise",
            "Clean high-ISO photographs, kept once worked out",
            files_of(&["SCUNet"]),
        ),
        (
            "edit-clear-symbolic",
            "Remove",
            "Take out a sign, a wire or a stranger, filled from around it",
            files_of(&["LaMa", "YOLOX-s"]),
        ),
        (
            "image-x-generic-symbolic",
            "AI sharpen",
            "Undo the blur of a hand that moved, kept once worked out",
            files_of(&["Restormer"]),
        ),
        (
            "zoom-in-symbolic",
            "Super Resolution",
            "Export at twice the size, with detail rather than blur",
            files_of(&["RealPLKSR"]),
        ),
    ];

    if missing.contains(&PROFILES_ARCHIVE) {
        rows.push((
            "camera-photo-symbolic",
            "Colour for your camera",
            "Camera profiles for 161 cameras, from RawTherapee",
            vec![PROFILES_ARCHIVE],
        ));
    }
    for (icon, title, subtitle, files) in rows {
        let row = adw::ActionRow::new();
        row.set_title(title);
        row.set_subtitle(subtitle);
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        let size = gtk::Label::new(Some(&format!("{} MB", megabytes(&files).max(1))));
        size.add_css_class("dim-label");
        size.add_css_class("numeric");
        row.add_suffix(&size);
        features.add(&row);
    }

    let models = adw::ExpanderRow::new();
    models.set_title("What Is Downloaded");
    models.set_subtitle("Machine-learning models that run on this computer, and camera profiles");
    models.add_prefix(&gtk::Image::from_icon_name("dialog-information-symbolic"));
    for (name, what, _) in MODELS {
        let row = adw::ActionRow::new();
        row.set_title(name);
        row.set_subtitle(what);
        models.add_row(&row);
    }
    let profiles = adw::ActionRow::new();
    profiles.set_title("RawTherapee camera profiles");
    profiles.set_subtitle("Colour for your camera · GPL-3.0 · 67 MB");
    models.add_row(&profiles);
    features.add(&models);
    column.append(&features);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    buttons.set_halign(gtk::Align::Center);
    let later = gtk::Button::with_label("Not Now");
    later.add_css_class("pill");
    let download = gtk::Button::with_label(&format!("Download {} MB", megabytes(&missing)));
    download.add_css_class("pill");
    primary(&download);
    buttons.append(&later);
    buttons.append(&download);
    column.append(&buttons);

    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.set_propagate_natural_height(true);
    scroller.set_child(Some(&column));
    view.set_content(Some(&scroller));
    dialog.set_child(Some(&view));

    later.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        dialog,
        move |_| {
            state.catalog.remember(OFFERED_MODELS, &true);
            dialog.close();
        }
    ));
    download.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        dialog,
        move |_| {
            state.catalog.remember(OFFERED_MODELS, &true);
            dialog.close();
            download_additional(&state, missing.clone());
        }
    ));

    glib::idle_add_local_once(glib::clone!(
        #[weak]
        window,
        move || dialog.present(Some(&window))
    ));
}

pub(super) fn download_additional(state: &App, files: Vec<ModelFile>) {
    let cancel = Cancel::default();
    let (toast, text, bar) = progress_toast(state, &cancel);
    let progress = move |got: u64, total: u64| {
        text.set_text(&format!("Downloading additional files — {} of {} MB", got / 1_000_000, total / 1_000_000));
        bar.set_fraction(got as f64 / total.max(1) as f64);
    };
    let state = state.clone();
    download_model(files, progress, cancel, move |result| {
        toast.dismiss();
        match result {
            Ok(()) => state.toast("Additional files installed — restart Numa to use them"),
            Err(err) if err == "stopped" => state.toast("Download stopped — continue any time from Preferences"),
            Err(err) => {
                log::warn!("downloading the additional files: {err}");
                state.toast("Some files could not be downloaded — Preferences shows which")
            }
        }
    });
}

pub(super) fn not_yet_here(files: Vec<ModelFile>) -> Vec<ModelFile> {
    files.into_iter().filter(|file| model_on_disk(file).is_none()).collect()
}

pub(super) fn ask_for(state: &App, model: &str, heading: &str, body: &str, then: impl Fn(&App) + 'static) {
    let files = files_of(&[model]);
    let then = Rc::new(then);
    let alert = adw::AlertDialog::new(Some(heading), Some(body));
    alert.add_response("later", "Not Now");
    alert.add_response("download", &format!("Download {} MB", megabytes(&files)));

    alert.set_close_response("later");
    alert.connect_response(
        Some("download"),
        glib::clone!(
            #[strong]
            state,
            move |_, _| {
                let cancel = Cancel::default();
                let (toast, text, bar) = progress_toast(&state, &cancel);
                let progress = move |got: u64, total: u64| {
                    text.set_text(&format!("Downloading — {} of {} MB", got / 1_000_000, total / 1_000_000));
                    bar.set_fraction(got as f64 / total.max(1) as f64);
                };
                let (state, files, then) = (state.clone(), files.clone(), then.clone());
                download_model(files, progress, cancel, move |result| {
                    toast.dismiss();
                    match result {
                        Ok(()) => then(&state),
                        Err(err) if err == "stopped" => {
                            state.toast("Download stopped — continue any time from Preferences")
                        }
                        Err(err) => {
                            log::warn!("downloading: {err}");
                            state.toast("The download did not finish — Preferences shows what is missing")
                        }
                    }
                });
            }
        ),
    );
    alert.present(state.stack.root().as_ref());
}

fn download_model(
    files: Vec<ModelFile>,
    progress: impl Fn(u64, u64) + 'static,
    cancel: Cancel,
    done: impl FnOnce(Result<(), String>) + 'static,
) {
    let total: u64 = files.iter().map(fetched_bytes).sum();
    let running: Rc<RefCell<Option<gio::Subprocess>>> = Rc::default();
    let ticker = {
        let (files, running, cancel) = (files.clone(), running.clone(), cancel.clone());
        glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
            if cancel.stopped() {
                if let Some(process) = running.borrow().as_ref() {
                    process.force_exit();
                }
            }
            let got: u64 = files
                .iter()
                .map(|entry @ (file, ..)| {
                    let bytes = fetched_bytes(entry);
                    if model_on_disk(entry).is_some() {
                        return bytes;
                    }
                    let part = |name: &str| {
                        std::fs::metadata(download_dir(file).join(format!("{name}.part"))).map_or(0, |meta| meta.len())
                    };
                    (packed(file).map_or(0, |zst| part(zst.1)) + part(file)).min(bytes)
                })
                .sum();
            progress(got.min(total), total);
            glib::ControlFlow::Continue
        })
    };

    glib::spawn_future_local(async move {
        let result = async {
            let mut failed = Vec::new();
            for entry @ (file, _, _, sha256) in &files {
                if model_on_disk(entry).is_some() {
                    continue;
                }
                let dir = download_dir(file);
                std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
                let part = dir.join(format!("{file}.part"));

                let mut error = String::new();
                let mut fetched = false;

                if let Some((_, name, _, packed_sha, unpacked_sha)) = packed(file) {
                    let zst = dir.join(format!("{name}.part"));
                    let finished = match fetch(&running, &zst, &format!("{MIRROR}/{name}")).await {
                        Ok(()) => checked(&zst, packed_sha).await,
                        failed => failed,
                    };
                    if cancel.stopped() {
                        return Err("stopped".to_string());
                    }
                    let finished = match finished {
                        Ok(()) => {
                            let (from, to) = (zst.clone(), part.clone());
                            match gio::spawn_blocking(move || numa::io::models::unpack(&from, &to)).await {
                                Ok(Ok(())) => checked(&part, unpacked_sha).await,
                                Ok(Err(err)) => Err(err.to_string()),
                                Err(_) => Err("unpacking stopped".to_string()),
                            }
                        }
                        failed => failed,
                    };
                    let _ = std::fs::remove_file(&zst);
                    match finished {
                        Ok(()) => fetched = true,
                        Err(err) => {
                            log::info!("{name}: {err}; fetching {file} itself");
                            let _ = std::fs::remove_file(&part);
                        }
                    }
                }
                let urls = if fetched { vec![] } else { numa::io::models::links(entry) };
                for url in &urls {
                    if cancel.stopped() {
                        return Err("stopped".to_string());
                    }
                    let finished = fetch(&running, &part, url).await;
                    let finished = match finished {
                        Ok(()) => checked(&part, sha256).await,
                        failed => failed,
                    };
                    if cancel.stopped() {
                        return Err("stopped".to_string());
                    }
                    match finished {
                        Ok(()) => {
                            fetched = true;
                            break;
                        }

                        Err(err) => {
                            let _ = std::fs::remove_file(&part);
                            error = err;
                        }
                    }
                }

                if !fetched {
                    failed.push(format!("{file}: {error}"));
                    continue;
                }
                if file.ends_with(".tar.gz") {
                    let unpacked = run(
                        &running,
                        &["tar".as_ref(), "-xzf".as_ref(), part.as_os_str(), "-C".as_ref(), dir.as_os_str()],
                    )
                    .await;
                    let _ = std::fs::remove_file(&part);
                    if let Err(err) = unpacked {
                        failed.push(format!("{file}: {err}"));
                    }
                } else if file.ends_with(".whl") {

                    let unpacked = unpack_wheel(&part, &dir);
                    let _ = std::fs::remove_file(&part);
                    if let Err(err) = unpacked {
                        failed.push(format!("{file}: {err}"));
                    }
                } else {
                    std::fs::rename(&part, dir.join(file)).map_err(|err| err.to_string())?;
                }
            }
            if failed.is_empty() {
                Ok(())
            } else {
                Err(failed.join("; "))
            }
        }
        .await;
        ticker.remove();
        done(result);
    });
}

async fn fetch(running: &Rc<RefCell<Option<gio::Subprocess>>>, part: &Path, url: &str) -> Result<(), String> {
    run(
        running,
        &[
            "curl".as_ref(),
            "--fail".as_ref(),
            "--location".as_ref(),
            "--retry".as_ref(),
            "3".as_ref(),
            "--continue-at".as_ref(),
            "-".as_ref(),
            "--output".as_ref(),
            part.as_os_str(),
            url.as_ref(),
        ],
    )
    .await
}

async fn run(running: &Rc<RefCell<Option<gio::Subprocess>>>, argv: &[&std::ffi::OsStr]) -> Result<(), String> {
    let process = gio::Subprocess::newv(argv, gio::SubprocessFlags::STDERR_PIPE)
        .map_err(|_| format!("{} is not installed", argv[0].to_string_lossy()))?;
    running.replace(Some(process.clone()));
    let finished = process.wait_check_future().await;
    running.replace(None);
    finished.map_err(|err| err.message().to_string())
}

async fn checked(path: &Path, sha256: &str) -> Result<(), String> {
    let process = gio::Subprocess::newv(&["sha256sum".as_ref(), path.as_os_str()], gio::SubprocessFlags::STDOUT_PIPE)
        .map_err(|_| "sha256sum is not installed".to_string())?;
    let (out, _) = process.communicate_utf8_future(None).await.map_err(|err| err.message().to_string())?;
    match out.as_deref().and_then(|out| out.split_whitespace().next()) {
        Some(got) if got == sha256 => Ok(()),
        got => Err(format!("checksum mismatch ({})", got.unwrap_or("none"))),
    }
}

fn missing_model_files() -> Vec<ModelFile> {
    let mut missing: Vec<ModelFile> = MODELS
        .iter()
        .filter(|(name, _, _)| *name != numa::io::words::MODEL)
        .flat_map(|(_, _, files)| files.iter().copied())
        .filter(|file| model_on_disk(file).is_none())
        .collect();
    if !profiles_available() {
        missing.push(PROFILES_ARCHIVE);
    }
    missing
}

fn download_row(
    dialog: &adw::ToastOverlay,
    name: &'static str,
    what: &'static str,
    files: &'static [ModelFile],
) -> (adw::ActionRow, Option<gtk::Button>) {
    let row = adw::ActionRow::new();
    row.set_title(name);
    row.set_subtitle(what);

    let state = gtk::Stack::new();
    state.set_valign(gtk::Align::Center);
    let installed = gtk::Label::new(Some("Installed"));
    let get = gtk::Button::with_label("Download");
    let bar = gtk::ProgressBar::new();
    bar.set_size_request(120, -1);
    bar.set_valign(gtk::Align::Center);
    state.add_named(&installed, Some("installed"));
    state.add_named(&get, Some("get"));
    state.add_named(&bar, Some("busy"));

    let present = files.iter().all(|file| model_on_disk(file).is_some());
    state.set_visible_child_name(if present { "installed" } else { "get" });

    get.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        state,
        #[weak]
        bar,
        #[weak]
        row,
        move |_| {
            state.set_visible_child_name("busy");
            let bar = bar.clone();
            let progress = move |got: u64, total: u64| bar.set_fraction(got as f64 / total.max(1) as f64);
            download_model(files.to_vec(), progress, Cancel::default(), move |result| match result {
                Ok(()) => {
                    state.set_visible_child_name("installed");
                    dialog.add_toast(adw::Toast::new(&format!("{name} installed — restart Numa to use it")));
                }
                Err(err) => {
                    log::warn!("downloading {name} failed: {err}");
                    state.set_visible_child_name("get");
                    row.set_subtitle(&format!("Download failed: {err}"));

                    if let Some((_, url, _, _)) = files.iter().find(|file| model_on_disk(file).is_none()) {
                        let link = gtk::Button::from_icon_name("web-browser-symbolic");
                        link.set_tooltip_text(Some("Open the download link in a browser"));
                        link.set_valign(gtk::Align::Center);
                        link.add_css_class("flat");
                        let url = url.to_string();
                        link.connect_clicked(move |button| {
                            let window = button.root().and_downcast::<gtk::Window>();
                            gtk::UriLauncher::new(&url).launch(window.as_ref(), None::<&gio::Cancellable>, |_| {});
                        });
                        row.add_suffix(&link);
                    }
                }
            });
        }
    ));
    row.add_suffix(&state);
    (row, (!present).then_some(get))
}

pub(super) fn models_group(
    dialog: &adw::ToastOverlay,
    folder_row: &dyn Fn(&str, PathBuf) -> adw::ActionRow,
) -> adw::PreferencesGroup {
    let models_dir = numa::core::paths::models_dir();
    let models = adw::PreferencesGroup::new();
    models.set_title("Models");

    let total: u64 = MODELS.iter().flat_map(|(_, _, files)| files.iter()).map(|file| file.2).sum();
    models.set_description(Some(&format!(
        "Models for masks, faces and the AI tools, {} in all. They run on this computer; \
         everything else works without them.",
        glib::format_size(total)
    )));
    let everything = gtk::Button::with_label("Download All");
    everything.set_valign(gtk::Align::Center);
    models.set_header_suffix(Some(&everything));
    models.add(&folder_row("Models folder", models_dir));
    let mut downloads: Vec<gtk::Button> = Vec::new();
    for (name, what, files) in MODELS {
        let (row, get) = download_row(dialog, name, what, files);
        downloads.extend(get);
        models.add(&row);
    }
    everything.set_sensitive(!downloads.is_empty());

    everything.connect_clicked(move |button| {
        button.set_sensitive(false);
        for get in &downloads {
            get.emit_clicked();
        }
    });
    models
}

pub(super) fn gpu_group(state: &App, dialog: &adw::ToastOverlay) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title("Acceleration");
    for row in gpu_rows(state, dialog) {
        group.add(&row);
    }
    group
}

fn gpu_rows(state: &App, dialog: &adw::ToastOverlay) -> Vec<gtk::Widget> {
    let (row, _) = download_row(
        dialog,
        "GPU acceleration",
        "Found masks, click-to-select and AI denoise 3–6× faster · MIT · 47 MB",
        &GPU_PLUGIN_WHEEL,
    );
    let switch = adw::SwitchRow::new();
    switch.set_title("Use GPU acceleration");
    switch.set_subtitle(
        "Opening photographs, and with the download the models too. Off, or where the \
         graphics card will not do it, the processor does it instead — slower, and the \
         same picture. Takes effect the next time Numa starts.",
    );
    switch.set_active(state.catalog.setting(GPU_ENABLED).as_deref() != Some("no"));
    switch.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |switch| {
            let _ = state.catalog.set_setting(GPU_ENABLED, if switch.is_active() { "yes" } else { "no" });
        }
    ));
    vec![row.upcast(), switch.upcast()]
}

thread_local! {

    static SAFE_MODE: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn at_startup(state: &App, wizard_open: bool) {
    if SAFE_MODE.get() {
        state.toast("GPU acceleration is off after a crash — Preferences turns it back on");
    }

    if !wizard_open {
        offer_additional_files(state);
    }
}

pub(super) fn start_gpu(catalog: &Catalog) {
    let models = numa::core::paths::models_dir();
    let guard = numa::core::paths::data_dir().join(GPU_GUARD);
    let decode_guard = numa::core::paths::data_dir().join(DECODE_GUARD);
    if guard.exists() || decode_guard.exists() {
        let _ = std::fs::remove_file(&guard);
        let _ = std::fs::remove_file(&decode_guard);
        let _ = catalog.set_setting(GPU_ENABLED, "no");
        SAFE_MODE.set(true);
        return;
    }
    if catalog.setting(GPU_ENABLED).as_deref() == Some("no") {
        return;
    }
    numa::io::raw::warm_up_gpu(Some(decode_guard));
    if numa::infer::gpu_plugin(&models).is_some() {
        numa::infer::enable_gpu(&models, &guard);
        numa::infer::keep_graphs(&numa::core::paths::cache_dir().join("graphs"));
    }
}

pub(super) fn profiles_group(
    dialog: &adw::ToastOverlay,
    folder_row: &dyn Fn(&str, PathBuf) -> adw::ActionRow,
) -> adw::PreferencesGroup {
    let profiles = adw::PreferencesGroup::new();
    profiles.set_title("Camera Profiles");
    profiles.set_description(Some(
        "A camera profile (.dcp) refines one camera's colour. Numa finds it by the camera \
         model inside the file.",
    ));
    let (download, _) = download_row(
        dialog,
        "RawTherapee camera profiles",
        "161 cameras from Canon, Fujifilm, Nikon, Sony and more · GPL-3.0 · 67 MB",
        std::slice::from_ref(&PROFILES_ARCHIVE),
    );
    profiles.add(&download);
    let own = dcp::profiles_dir();
    let numa_dir = dcp::numa_profiles_dir();
    for dir in dcp::search_paths() {
        let count = std::fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dcp")))
                    .count()
            })
            .unwrap_or(0);
        let yours = Some(&dir) == own.as_ref();

        if !yours && count == 0 {
            continue;
        }
        let title = if yours {
            "Your profiles"
        } else if Some(&dir) == numa_dir.as_ref() {
            "Numa's own profiles"
        } else {
            "RawTherapee's profiles"
        };
        let row = folder_row(title, dir);
        let label = gtk::Label::new(Some(&match count {
            1 => "1 profile".to_string(),
            count => format!("{count} profiles"),
        }));
        label.add_css_class("dim-label");
        row.add_suffix(&label);
        profiles.add(&row);
    }
    profiles
}

#[cfg(test)]
mod tests {
    use super::{checked, unpack_wheel};
    use std::io::Write;

    #[test]
    fn a_download_is_the_file_its_digest_names() {
        let path = std::env::temp_dir().join(format!("numa-sha256-test-{}", std::process::id()));
        std::fs::write(&path, "abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let context = gtk::glib::MainContext::default();
        assert_eq!(context.block_on(checked(&path, abc)), Ok(()));
        std::fs::write(&path, "abd").unwrap();
        assert!(context.block_on(checked(&path, abc)).is_err());
        let _ = std::fs::remove_file(&path);
    }

    fn wheel(dir: &std::path::Path, with_provider: bool) -> std::path::PathBuf {
        let path = dir.join("test.whl");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let mut entries = vec![
            ("onnxruntime_ep_webgpu/__init__.py", "import os\n"),
            ("onnxruntime_ep_webgpu-0.3.0.dist-info/licenses/LICENSE", "MIT\n"),
            ("onnxruntime_ep_webgpu-0.3.0.dist-info/licenses/ThirdPartyNotices.txt", "notices\n"),
        ];
        if with_provider {
            entries.push(("onnxruntime_ep_webgpu/libonnxruntime_providers_webgpu.so", "ELF"));
        }
        for (name, body) in entries {
            zip.start_file(name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn a_wheel_gives_up_the_provider_and_its_notices() {
        let dir = std::env::temp_dir().join(format!("numa-wheel-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let path = wheel(&dir, true);
        unpack_wheel(&path, &dir).unwrap();
        for name in [
            numa::infer::GPU_PLUGIN,
            "onnxruntime_providers_webgpu.LICENSE.txt",
            "onnxruntime_providers_webgpu.ThirdPartyNotices.txt",
        ] {
            assert!(dir.join(name).is_file(), "{name} should have been unpacked");
        }
        assert!(!dir.join("__init__.py").exists(), "the Python is not ours to install");

        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let path = wheel(&empty, false);
        assert!(unpack_wheel(&path, &empty).is_err(), "a wheel with no provider is a failure");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
