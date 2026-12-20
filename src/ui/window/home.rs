use super::*;
use numa::io::home::{self as api, sync::Pace, Account, Failure};
use std::ffi::OsString;

pub(super) const NUMA_HOME: &str = "Numa Home";
pub(super) const SEND_HOME: &str = "Send Home";

const ACCOUNT: &str = "numa-home";
const CHOICE: &str = "numa-home-export";

pub(super) fn choose_home(state: &App) {
    let (_, way): (u32, u32) = state.catalog.recall(CHOICE).unwrap_or_default();
    state.catalog.remember(CHOICE, &(1u32, way));
}

fn refused(address: &str, name: Option<&str>) -> Option<&'static str> {
    match (address.is_empty(), name) {
        (true, None) => Some("Fill in the address"),
        (true, Some(_)) | (false, Some("")) => Some("Fill in the address and your name"),
        _ if api::http_outside(address) => Some("This address is not on your own network, so the password would travel unprotected. Use an address that starts with https://"),
        _ => None,
    }
}

pub(super) fn account(state: &App) -> Account {
    state.catalog.recall(ACCOUNT).unwrap_or_default()
}

pub(super) fn forget_token(state: &App) {
    state.catalog.remember(ACCOUNT, &Account { token: String::new(), ..account(state) });
}

pub(super) fn signed_out() -> String {
    format!("Signed out of {NUMA_HOME}. Sign in again in Preferences.")
}

pub(super) fn sign_in_first(account: &Account, host: &str) -> String {
    match account.signed_in() {
        true => format!("Sign in to {NUMA_HOME} at {host} in Preferences first."),
        false => format!("Sign in to {NUMA_HOME} in Preferences first."),
    }
}

pub(super) type Running = Rc<RefCell<Option<gio::Subprocess>>>;

pub(super) async fn curl(argv: Vec<OsString>, input: String, running: &Running) -> String {
    let argv: Vec<&std::ffi::OsStr> = argv.iter().map(OsString::as_os_str).collect();
    let flags =
        gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    let Ok(process) = gio::Subprocess::newv(&argv, flags) else {
        log::warn!("Send Home: curl is not installed");
        return String::new();
    };
    running.replace(Some(process.clone()));
    let out = process.communicate_utf8_future(Some(input)).await;
    running.replace(None);
    match out {
        Ok((out, err)) => {
            if let Some(err) = err.filter(|err| !err.is_empty()) {
                log::warn!("Send Home: {}", err.trim());
            }
            out.map(String::from).unwrap_or_default()
        }
        Err(err) => {
            log::warn!("Send Home: {err}");
            String::new()
        }
    }
}

pub(super) async fn sha256(path: &Path) -> Result<String, Failure> {
    let unread = || Failure::Said(format!("{} could not be read", path.display()));
    let process = gio::Subprocess::newv(&["sha256sum".as_ref(), path.as_os_str()], gio::SubprocessFlags::STDOUT_PIPE)
        .map_err(|_| Failure::Said("sha256sum is not installed".to_string()))?;
    let (out, _) = process.communicate_utf8_future(None).await.map_err(|_| unread())?;
    out.as_deref()
        .and_then(|out| out.split_whitespace().next())
        .filter(|hex| hex.len() == 64)
        .map(str::to_string)
        .ok_or_else(unread)
}

pub(super) fn said(failure: Failure, account: &Account) -> String {
    match failure {
        Failure::SignIn(_) => signed_out(),
        Failure::Unreachable => format!("{NUMA_HOME} at {} cannot be reached.", api::host(&account.address)),
        Failure::Said(sentence) => sentence,
    }
}

pub(super) fn preferences_group(state: &App, dialog: &adw::ToastOverlay) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title(NUMA_HOME);

    group.set_description(Some("The household's own photo server, as nas.local or 192.168.1.20."));
    let address = adw::EntryRow::new();
    address.set_title("Address");
    let name = adw::EntryRow::new();
    name.set_title("Name");
    let password = adw::PasswordEntryRow::new();
    password.set_title("Password");
    let sign_in = gtk::Button::with_label("Sign In");
    sign_in.set_valign(gtk::Align::Center);
    let passkey = passkey_row();
    let signed = adw::ActionRow::new();
    let sign_out = gtk::Button::with_label("Sign Out");
    sign_out.set_valign(gtk::Align::Center);
    signed.add_suffix(&sign_out);
    for row in [
        address.upcast_ref::<gtk::Widget>(),
        name.upcast_ref(),
        password.upcast_ref(),
        passkey.upcast_ref(),
        signed.upcast_ref(),
    ] {
        group.add(row);
    }
    group.set_header_suffix(Some(&sign_in));

    let kept =
        state.catalog.libraries().unwrap_or_default().iter().any(|library| home_sync::is_linked(state, library.id));
    let [keep, metered] = pace_rows(state);
    group.add(&keep);
    group.add(&metered);

    let show: Rc<dyn Fn(&Account)> = Rc::new(glib::clone!(
        #[weak]
        address,
        #[weak]
        name,
        #[weak]
        password,
        #[weak]
        sign_in,
        #[weak]
        passkey,
        #[weak]
        signed,
        #[weak]
        keep,
        #[weak]
        metered,
        move |account: &Account| {
            address.set_text(&account.address);
            name.set_text(&account.name);
            for row in [
                address.upcast_ref::<gtk::Widget>(),
                name.upcast_ref(),
                password.upcast_ref(),
                passkey.upcast_ref(),
                sign_in.upcast_ref(),
            ] {
                row.set_visible(!account.signed_in());
            }
            for row in [&keep, &metered] {
                row.set_visible(account.signed_in() && kept);
            }
            signed.set_visible(account.signed_in());
            signed.set_title(&format!("Signed in as {} at {}", account.name, api::host(&account.address)));
        }
    ));
    show(&account(state));

    password.connect_entry_activated(glib::clone!(
        #[weak]
        sign_in,
        move |_| sign_in.emit_clicked()
    ));
    sign_in.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        show,
        #[weak]
        dialog,
        #[weak]
        address,
        #[weak]
        name,
        #[weak]
        password,
        move |button| {
            let account = Account {
                address: address.text().trim().to_string(),
                name: name.text().trim().to_string(),
                token: String::new(),
            };
            if let Some(why) = refused(&account.address, Some(&account.name)) {
                return dialog.add_toast(adw::Toast::new(why));
            }
            let body = api::login_body(&account.name, &password.text(), &glib::host_name());
            button.set_sensitive(false);
            glib::spawn_future_local(glib::clone!(
                #[strong]
                state,
                #[strong]
                show,
                #[weak]
                dialog,
                #[weak]
                password,
                #[weak]
                button,
                async move {
                    let out = curl(api::login(&account.address), body, &Running::default()).await;
                    button.set_sensitive(true);
                    if keep_session(&state, &*show, &dialog, &out, account) {
                        password.set_text("");
                    }
                }
            ));
        }
    ));
    passkey.connect_activated(glib::clone!(
        #[strong]
        state,
        #[strong]
        show,
        #[weak]
        dialog,
        #[weak]
        address,
        move |row| passkey_sign_in(&state, &show, &dialog, address.text().trim(), row)
    ));
    sign_out.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        show,
        move |_| {
            let account = account(&state);

            let (argv, header) = (api::logout(&account.address), account.header());
            glib::spawn_future_local(async move {
                let _ = api::taken(&curl(argv, header, &Running::default()).await);
            });
            let account = Account { token: String::new(), ..account };
            state.catalog.remember(ACCOUNT, &account);
            show(&account);
        }
    ));
    group
}

fn passkey_row() -> adw::ActionRow {
    let passkey = adw::ActionRow::new();
    passkey.set_title("Sign In with a Passkey…");
    passkey.set_subtitle("In your browser, on Numa Home's own page");
    passkey.set_activatable(true);
    passkey.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    passkey
}

fn passkey_sign_in(
    state: &App,
    show: &Rc<dyn Fn(&Account)>,
    dialog: &adw::ToastOverlay,
    address: &str,
    row: &adw::ActionRow,
) {
    let account = Account { address: address.to_string(), name: String::new(), token: String::new() };
    if let Some(why) = refused(&account.address, None) {
        return dialog.add_toast(adw::Toast::new(why));
    }

    let secret = std::fs::File::open("/dev/urandom").and_then(|mut source| {
        let mut bytes = [0u8; 32];
        std::io::Read::read_exact(&mut source, &mut bytes)
            .map(|()| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>())
    });
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0));
    let (Ok(verifier), Ok(listener)) = (secret, listener) else {
        dialog.add_toast(adw::Toast::new("The sign-in could not be started"));
        return;
    };
    let Some(challenge) = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, &verifier) else { return };
    let port = listener.local_addr().map_or(0, |at| at.port());
    let device = glib::host_name().to_string();
    gtk::UriLauncher::new(&api::app_page(&account.address, &challenge, &device, port)).launch(
        None::<&gtk::Window>,
        gio::Cancellable::NONE,
        |_| {},
    );
    row.set_sensitive(false);
    glib::spawn_future_local(glib::clone!(
        #[strong]
        state,
        #[strong]
        show,
        #[weak]
        dialog,
        #[weak]
        row,
        async move {
            let code = gio::spawn_blocking(move || api::await_code(listener, std::time::Duration::from_secs(300)))
                .await
                .ok()
                .flatten();
            row.set_sensitive(true);

            let Some(code) = code else { return };
            let out = curl(
                api::app_token(&account.address),
                api::app_token_body(&code, &verifier, &device),
                &Running::default(),
            )
            .await;
            keep_session(&state, &*show, &dialog, &out, account);
        }
    ));
}

fn keep_session(state: &App, show: &dyn Fn(&Account), dialog: &adw::ToastOverlay, out: &str, account: Account) -> bool {
    match api::signed_in(out) {
        Ok((token, name)) => {
            let account = Account { name, token, ..account };
            state.catalog.remember(ACCOUNT, &account);

            use std::os::unix::fs::PermissionsExt;
            let catalog = numa::io::catalog::default_path();
            let _ = std::fs::set_permissions(catalog, std::fs::Permissions::from_mode(0o600));
            show(&account);

            home_sync::adopt(state, true);
            true
        }
        Err(Failure::SignIn(sentence)) => {
            dialog.add_toast(adw::Toast::new(&glib::markup_escape_text(&sentence)));
            false
        }
        Err(failure) => {
            dialog.add_toast(adw::Toast::new(&glib::markup_escape_text(&said(failure, &account))));
            false
        }
    }
}

fn pace_rows(state: &App) -> [adw::PreferencesRow; 2] {
    let pace = home_sync::pace(state);
    let keep = adw::ComboRow::new();
    keep.set_title("Update Kept Folders");
    keep.set_model(Some(&gtk::StringList::new(&["At Night", "While Open"])));
    keep.set_selected(if pace.night { 0 } else { 1 });
    let said = |keep: &adw::ComboRow| {
        keep.set_subtitle(match keep.selected() {
            0 => "01:00 to 06:00, with Numa open: Linux has no background service",
            _ => "Every few minutes, with Numa open",
        });
    };
    said(&keep);
    keep.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        move |keep| {
            said(keep);
            home_sync::set_pace(&state, Pace { night: keep.selected() == 0, ..home_sync::pace(&state) });
        }
    ));

    let metered = adw::SwitchRow::new();
    metered.set_title("Also on Metered Connections");
    metered.set_subtitle("Off: not over a phone's hotspot or another connection the system calls metered");
    metered.set_active(!pace.unmetered);
    metered.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |row| home_sync::set_pace(&state, Pace { unmetered: !row.is_active(), ..home_sync::pace(&state) })
    ));
    [keep.upcast(), metered.upcast()]
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum How {

    Jpeg,

    Originals,
}

#[derive(Clone)]
pub(super) struct Destination {
    pub(super) group: adw::PreferencesGroup,
    to: adw::ComboRow,
    signed_in: bool,
}

impl Destination {
    pub(super) fn new(state: &App) -> Self {
        let to = adw::ComboRow::new();
        to.set_title("Destination");

        let originals = format!("{NUMA_HOME}, Original");
        to.set_model(Some(&gtk::StringList::new(&["Folder", NUMA_HOME, originals.as_str()])));
        let signed_in = account(state).signed_in();
        if signed_in {

            let (at, way): (u32, u32) = state.catalog.recall(CHOICE).unwrap_or_default();
            to.set_selected(if at == 0 { 0 } else { 1 + way.min(1) });
        } else {
            to.set_sensitive(false);
        }
        let group = adw::PreferencesGroup::new();
        group.add(&to);
        Self { group, to, signed_in }
    }

    pub(super) fn chosen(&self) -> Option<How> {
        match self.to.selected() {
            0 => None,
            1 => Some(How::Jpeg),
            _ => Some(How::Originals),
        }
    }

    pub(super) fn remember(&self, state: &App) {

        if !self.signed_in {
            return;
        }
        let (_, way): (u32, u32) = state.catalog.recall(CHOICE).unwrap_or_default();
        let now = match self.to.selected() {
            0 => (0, way),
            at => (1, at - 1),
        };
        state.catalog.remember(CHOICE, &now);
    }

    fn said(&self) -> String {
        match (self.signed_in, self.to.selected()) {
            (false, _) => format!("Sign in to {NUMA_HOME} in Preferences"),
            (true, 0) => String::new(),
            (true, 1) => "The export set up below, as a JPEG".to_string(),
            (true, _) => "Original and Edits: nothing below applies".to_string(),
        }
    }

    pub(super) fn connect_changed(&self, changed: impl Fn(Option<How>) + 'static) {
        let changed = Rc::new(move |this: &Self| {
            this.to.set_subtitle(&this.said());
            changed(this.chosen());
        });
        changed(self);
        self.to.connect_selected_notify(glib::clone!(
            #[strong(rename_to = this)]
            self,
            #[strong]
            changed,
            move |_| changed(&this)
        ));
    }
}

pub(super) fn scratch() -> PathBuf {
    let root = numa::core::paths::cache_dir().join("send-home");
    let day = std::time::Duration::from_secs(24 * 3600);
    for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        let old =
            entry.metadata().and_then(|meta| meta.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > day));
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let folder = root.join(format!("{}-{at}", std::process::id()));
    if let Err(err) = std::fs::create_dir_all(&folder) {
        log::warn!("Send Home: {}: {err}", folder.display());
    }
    folder
}

pub(super) fn send(state: &App, jobs: Vec<ExportJob>, how: How, settings: export::ExportSettings) {
    let folder = scratch();
    match how {
        How::Jpeg => {
            let settings =
                export::ExportSettings { format: export::Format::Jpeg, folder: Some(folder.clone()), ..settings };

            exporting::run_export_then(state, jobs, settings, folder.clone(), move |state, _, failures, _| {
                let mut files: Vec<PathBuf> =
                    std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
                files.sort();
                upload(state, files.into_iter().map(|file| (file, None)).collect(), failures.to_vec(), folder);
            });
        }
        How::Originals => {
            let mut failures = Vec::new();
            let photos: Vec<(i64, PathBuf)> = jobs
                .into_iter()
                .filter_map(|job| match job.source {
                    Source::Photo { id, path } => Some((id, path)),
                    Source::Bracket { .. } => {
                        failures.push("An HDR merge has no one original: send it As JPEG".to_string());
                        None
                    }
                })
                .collect();
            let paths: Vec<PathBuf> = photos.iter().map(|(_, path)| path.clone()).collect();

            let files = api::originals(&paths)
                .into_iter()
                .map(|at| (photos[at].1.clone(), state.catalog.edits_json(photos[at].0).ok().flatten()))
                .collect();
            upload(state, files, failures, folder);
        }
    }
}

fn upload(state: &App, files: Vec<(PathBuf, Option<String>)>, mut failures: Vec<String>, folder: PathBuf) {
    let account = account(state);
    let total = files.len();
    let cancel = Cancel::default();
    let running = Running::default();
    let (toast, text, bar) = progress_toast(state, &cancel);

    toast.connect_button_clicked(glib::clone!(
        #[strong]
        running,
        move |_| {
            if let Some(process) = running.borrow().as_ref() {
                process.force_exit();
            }
        }
    ));
    let state = state.clone();
    glib::spawn_future_local(async move {
        let (mut sent, mut already) = (0, 0);
        for (at, (file, edits)) in files.iter().enumerate() {
            if cancel.stopped() {
                break;
            }
            text.set_text(&format!("Sending {} of {total} home", at + 1));
            bar.set_fraction(at as f64 / total as f64);
            match one(&account, file, edits.as_deref(), &folder, &running).await {
                Ok(duplicate) => {
                    sent += 1;
                    already += duplicate as usize;
                }
                Err(_) if cancel.stopped() => break,
                Err(failure) => {

                    let last = !matches!(failure, Failure::Said(_));
                    if let Failure::SignIn(_) = failure {
                        forget_token(&state);
                    }
                    failures.push(said(failure, &account));
                    if last {
                        break;
                    }
                }
            }
        }
        toast.dismiss();
        let _ = std::fs::remove_dir_all(&folder);
        for failure in &failures {
            log::warn!("Send Home: {failure}");
        }
        state.toast(&summary(sent, already, total, cancel.stopped(), &failures));
    });
}

async fn one(
    account: &Account,
    file: &Path,
    edits: Option<&str>,
    folder: &Path,
    running: &Running,
) -> Result<bool, Failure> {
    let sha256 = sha256(file).await?;
    let sent = api::sent(&curl(api::send(&account.address, file, &sha256), account.header(), running).await)?;
    if let Some(edits) = edits {
        let stack = folder.join("edits.json");
        std::fs::write(&stack, edits).map_err(|err| Failure::Said(err.to_string()))?;
        api::taken(&curl(api::edits(&account.address, &sent.id, &stack, None), account.header(), running).await)?;
    }
    Ok(sent.duplicate)
}

fn summary(sent: usize, already: usize, total: usize, stopped: bool, failures: &[String]) -> String {
    let photographs = |n: usize| if n == 1 { "1 photograph".to_string() } else { format!("{n} photographs") };
    let there = match already {
        0 => String::new(),
        1 => ", one was there already".to_string(),
        n => format!(", {n} were there already"),
    };
    match failures {
        _ if stopped => format!("Stopped after {sent} of {total}; those are on {NUMA_HOME}"),
        [] => format!("{} sent home{there}", photographs(sent)),
        [only] if sent == 0 => only.clone(),
        [first, ..] => format!("Sent {sent}, {} failed: {first}", failures.len()),
    }
}
