mod crash;

pub(crate) fn version() -> String {
    match option_env!("NUMA_DEV_BUILD") {
        Some(build) => format!("{}-{build}", env!("CARGO_PKG_VERSION")),
        None => env!("CARGO_PKG_VERSION").to_string(),
    }
}
mod hang;
mod ui;

use adw::prelude::*;
use gtk::{gio, glib};

const APP_ID: &str = "com.tijmen.Numa";

fn main() -> glib::ExitCode {

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("numa=warn"))
        .format_timestamp(None)
        .init();

    numa::io::adopt_former_name();

    if let Err(err) = numa::io::presets::seed_looks(&numa::io::presets::dir()) {
        log::warn!("the looks could not be put in the presets folder: {err}");
    }

    serif_font();

    #[cfg(debug_assertions)]
    glib::log_set_default_handler(|domain, level, message| {

        if matches!(level, glib::LogLevel::Debug | glib::LogLevel::Info)
            && std::env::var_os("G_MESSAGES_DEBUG").is_none()
        {
            return;
        }
        eprintln!("{}: {message}", domain.unwrap_or("glib"));
        if matches!(level, glib::LogLevel::Critical | glib::LogLevel::Error) {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                eprintln!("{}", std::backtrace::Backtrace::force_capture());
            });
        }
    });

    let args: Vec<_> = std::env::args_os().collect();

    if args.get(1).is_some_and(|arg| arg == "--fit-profile") {
        return fit_profile(&args[2..]);
    }
    let self_test = args.get(1).is_some_and(|arg| arg == "--self-test");
    if self_test {
        if args.len() < 4 {
            eprintln!("usage: numa --self-test <folder for the JPEGs> <raw>…");
            return glib::ExitCode::from(2);
        }
        ui::window::request_self_test(args[2].clone().into(), args[3..].iter().map(Into::into).collect());
    }
    let beside =
        self_test || ["NUMA_OPEN", "NUMA_COMPARE", "NUMA_IMPORT"].iter().any(|name| std::env::var_os(name).is_some());
    let flags = match beside {
        true => gio::ApplicationFlags::NON_UNIQUE | gio::ApplicationFlags::HANDLES_OPEN,
        false => gio::ApplicationFlags::HANDLES_OPEN,
    };

    glib::set_prgname(Some(APP_ID));
    glib::set_application_name("Numa");
    let app = adw::Application::new(Some(APP_ID), flags);
    setup_actions(&app);

    app.connect_startup(|_| {

        unsafe {
            libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
        }

        crash::install();

        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_icon_theme_name(Some("Adwaita"));
            settings.connect_gtk_icon_theme_name_notify(|settings| {
                if settings.gtk_icon_theme_name().as_deref() != Some("Adwaita") {
                    settings.set_gtk_icon_theme_name(Some("Adwaita"));
                }
            });
        }
    });
    app.connect_shutdown(|_| crash::clean_exit());

    app.connect_activate(|app| {
        ui::window::build_window(app).present();
    });

    app.connect_open(|app, files, _| {
        let window = match app.active_window().and_downcast::<adw::ApplicationWindow>() {
            Some(window) => window,
            None => ui::window::build_window(app),
        };
        window.present();
        let Some(file) = files.first() else { return };

        let uri = file.uri();
        if uri.starts_with("numa:") {
            gio::prelude::ActionGroupExt::activate_action(&window, "open-link", Some(&uri.to_variant()));
        } else if let Some(path) = file.path() {
            gio::prelude::ActionGroupExt::activate_action(
                &window,
                "open-path",
                Some(&path.to_string_lossy().to_variant()),
            );
        }
    });

    if !self_test {
        return app.run();
    }
    let code = app.run_with_args(&args[..1].iter().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>());
    if ui::window::self_test_failed() {
        glib::ExitCode::FAILURE
    } else {
        code
    }
}

fn setup_actions(app: &adw::Application) {

    let quit = gio::SimpleAction::new("quit", None);
    quit.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| {
            for window in app.windows() {
                window.close();
            }
        }
    ));
    app.add_action(&quit);
    app.set_accels_for_action("app.quit", &["<primary>q"]);

    let about = gio::SimpleAction::new("about", None);
    about.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| show_about(app.active_window().as_ref())
    ));
    app.add_action(&about);
}

fn show_about(parent: Option<&gtk::Window>) {
    ui::window::show_app_about(parent);
}

fn fit_profile(args: &[std::ffi::OsString]) -> glib::ExitCode {
    let (out, raws) = match args.first() {
        Some(flag) if flag == "--out" && args.len() > 2 => (std::path::PathBuf::from(&args[1]), &args[2..]),
        Some(flag) if flag != "--out" => (std::path::PathBuf::from("."), args),
        _ => {
            eprintln!("usage: numa --fit-profile [--out <folder>] <raw>…");
            return glib::ExitCode::from(2);
        }
    };

    numa::io::dcp::set_automatic(numa::io::dcp::Automatic::Standard);
    let raws: Vec<std::path::PathBuf> = raws.iter().map(Into::into).collect();
    let fitted = match numa::io::fit::body_profile(&raws, &out) {
        Ok(fitted) => fitted,
        Err(why) => {
            eprintln!("No profile: {why}");
            return glib::ExitCode::FAILURE;
        }
    };
    for (name, why) in &fitted.skipped {
        println!("{name}: not fitted from, {why}");
    }
    println!("{}: wrote {}", fitted.body, fitted.file.display());
    println!("Fitted on {} frame(s), tested on {} ({}).", fitted.fitted_on, fitted.held_out, fitted.scene);
    println!(
        "Colour error against the camera's JPEG, lower is nearer: matrix {:.4}, this profile {:.4}{}.",
        fitted.matrix,
        fitted.fitted,
        match &fitted.reference {
            Some((name, error)) => format!(", {name} {error:.4}"),
            None => String::new(),
        }
    );
    if fitted.scene != "own scene" {
        println!("The test shows a scene the fit also saw. For a test on a new scene, add a raw taken more than half an hour apart.");
    }
    let (reference, reference_name) = fitted
        .reference
        .as_ref()
        .map_or(("-".to_string(), "-"), |(name, error)| (format!("{error:.4}"), name.as_str()));
    println!(
        "RESULT\t{}\t{}\t{}\t{:.4}\t{:.4}\t{reference}\t{reference_name}\t{}\t{}",
        fitted.body,
        fitted.fitted_on,
        fitted.held_out,
        fitted.matrix,
        fitted.fitted,
        fitted.scene,
        fitted.file.display()
    );
    glib::ExitCode::SUCCESS
}

fn serif_font() {
    use std::os::unix::ffi::OsStrExt;
    #[link(name = "fontconfig")]
    extern "C" {
        fn FcConfigAppFontAddFile(config: *mut std::ffi::c_void, file: *const std::ffi::c_char) -> i32;
    }
    let dir = glib::user_cache_dir().join("numa").join("fonts");
    for (name, bytes) in [
        ("SourceSerif4.ttf", &include_bytes!("../data/fonts/SourceSerif4.ttf")[..]),
        ("SourceSerif4-Italic.ttf", &include_bytes!("../data/fonts/SourceSerif4-Italic.ttf")[..]),
    ] {
        let path = dir.join(name);
        let held = std::fs::metadata(&path).is_ok_and(|have| have.len() == bytes.len() as u64);
        if !held && std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, bytes)).is_err() {
            continue;
        }
        if let Ok(file) = std::ffi::CString::new(path.as_os_str().as_bytes()) {

            unsafe { FcConfigAppFontAddFile(std::ptr::null_mut(), file.as_ptr()) };
        }
    }
}
