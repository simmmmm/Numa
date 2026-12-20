use super::*;

pub(super) const UPDATE_CHECK: &str = "check-for-updates";
pub(super) const UPDATE_CHECKED_AT: &str = "updates-checked-at";

pub(super) fn consider_update_check(state: &App, window: &adw::ApplicationWindow) {
    if !checks_itself() || state.libraries.current.borrow().is_none() {
        return;
    }
    match state.catalog.setting(UPDATE_CHECK).as_deref() {
        Some("yes") => check_for_update(state, window),
        Some(_) => {}
        None => {
            let banner = &state.grid.update_banner;
            banner.set_title("Look for new versions once a day?");
            banner.set_button_label(Some("Check Daily"));
            banner.connect_button_clicked(glib::clone!(
                #[strong]
                state,
                #[weak]
                window,
                move |banner| {
                    banner.set_revealed(false);
                    let _ = state.catalog.set_setting(UPDATE_CHECK, "yes");
                    check_for_update(&state, &window);
                }
            ));
            banner.set_revealed(true);

            let seen = glib::clone!(
                #[strong]
                state,
                move |banner: &adw::Banner| {
                    if banner.get_visible() && state.catalog.setting(UPDATE_CHECK).is_none() {
                        let _ = state.catalog.set_setting(UPDATE_CHECK, "no");
                    }
                }
            );
            seen(banner);
            banner.connect_visible_notify(seen);
        }
    }
}

pub(super) fn checks_itself() -> bool {
    std::env::var_os("APPIMAGE").is_some() && numa::io::update::checks_itself(std::env::var_os("FLATPAK_ID").as_deref())
}

pub(super) fn check_for_update(state: &App, window: &adw::ApplicationWindow) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let last: u64 = state.catalog.setting(UPDATE_CHECKED_AT).and_then(|at| at.parse().ok()).unwrap_or(0);
    if now.saturating_sub(last) < 24 * 3600 {
        return;
    }
    let _ = state.catalog.set_setting(UPDATE_CHECKED_AT, &now.to_string());
    let argv: [&std::ffi::OsStr; 5] =
        ["curl".as_ref(), "--silent".as_ref(), "--location".as_ref(), "--max-time".as_ref(), "15".as_ref()];
    let argv: Vec<&std::ffi::OsStr> = argv.into_iter().chain([numa::io::update::RELEASES.as_ref()]).collect();
    let Ok(process) =
        gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE)
    else {
        return;
    };
    let (state, window) = (state.clone(), window.clone());
    glib::spawn_future_local(async move {
        let Ok((Some(json), _)) = process.communicate_utf8_future(None).await else { return };

        let Some((version, _)) = numa::io::update::newer_release(&json, env!("CARGO_PKG_VERSION")) else { return };
        let toast = adw::Toast::new(&format!("Numa {version} is available"));
        toast.set_button_label(Some("What's New"));
        toast.set_timeout(0);
        toast.connect_button_clicked(move |_| {
            gtk::UriLauncher::new(numa::io::whats_new::DOWNLOAD_LINUX).launch(
                Some(&window),
                gio::Cancellable::NONE,
                |_| {},
            );
        });
        state.toasts.add_toast(toast);
    });
}

pub(super) fn banners(state: &App) -> gtk::Revealer {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    folder_offers::install(state);

    let all: Rc<Vec<adw::Banner>> = Rc::new(vec![
        tether_banner(),
        state.grid.card_banner.clone(),
        state.grid.folders_banner.clone(),
        state.grid.extras_banner.clone(),
        state.grid.update_banner.clone(),
    ]);
    let one = Rc::new(glib::clone!(
        #[strong]
        all,
        move || {
            let mut shown = false;
            for banner in all.iter() {
                banner.set_visible(!shown);
                shown |= banner.is_revealed();
            }
        }
    ));
    for banner in all.iter() {
        column.append(banner);
        let one = one.clone();
        banner.connect_revealed_notify(move |_| one());
    }
    one();

    let slide = gtk::Revealer::new();

    slide.set_transition_type(gtk::RevealerTransitionType::None);
    slide.set_reveal_child(true);
    slide.set_child(Some(&column));
    state.stack.connect_visible_child_name_notify(glib::clone!(
        #[weak]
        slide,
        move |stack| slide.set_reveal_child(stack.visible_child_name().as_deref() != Some("editor"))
    ));
    slide
}
