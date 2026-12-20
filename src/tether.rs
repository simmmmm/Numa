use std::ffi::{c_char, c_int, c_ulong, c_void, CStr};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::io::raw;

const WAIT_MS: c_int = 100;

const RETRY: Duration = Duration::from_secs(2);

const LIVE_WAIT_MS: c_int = 20;

const LIVE_EVERY: Duration = Duration::from_millis(100);

const LIVE_TRIES: u32 = 3;

const DELETE_TRIES: u32 = 5;

const PAIR_WAIT: Duration = Duration::from_secs(3);

const LIVE_BACK_OFF: Duration = Duration::from_millis(500);

const LIVE_HOLD: Duration = Duration::from_secs(3);

static LOOKING: Mutex<()> = Mutex::new(());

fn looking() -> std::sync::MutexGuard<'static, ()> {
    LOOKING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

const EVENT_FILE_ADDED: c_int = 2;
const FILE_TYPE_NORMAL: c_int = 1;
const ERROR_NOT_SUPPORTED: c_int = -6;
const ERROR_TIMEOUT: c_int = -10;
const CAPTURE_IMAGE: c_int = 0;

const OPERATION_CAPTURE_IMAGE: c_int = 1 << 0;
const OPERATION_TRIGGER_CAPTURE: c_int = 1 << 5;
const ABILITIES_OPERATIONS_AT: usize = 128 + 4 + 4 + 64 * 4;
const ERROR_IO_USB_CLAIM: c_int = -53;
const ERROR_CAMERA_BUSY: c_int = -110;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {

    Connected(String),

    Usb2(String),

    Waiting(Waiting),

    Arrived(PathBuf),

    Failed(String, String),

    Frame,

    NoLiveView,

    NotTaken(String),

    NoShutter,

    Settings(Vec<Setting>),

    NotSet(String, String),

    NotCopied(String, String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {

    pub key: String,

    pub value: String,

    pub shown: String,

    pub choices: Vec<(String, String)>,
}

const SETTINGS: [&std::ffi::CStr; 9] = [
    c"shutterspeed",
    c"f-number",
    c"aperture",
    c"iso",
    c"exposurecompensation",
    c"whitebalance",
    c"filmsimulation",

    c"picturestyle",
    c"focusmode",
];

pub fn setting_shown(key: &str, value: &str, choice: bool) -> Option<String> {
    if value.is_empty() || value.starts_with("Unknown value") {
        return None;
    }
    Some(match key {
        "iso" if choice && value.starts_with('-') => format!("ISO Auto {}", value.trim_start_matches('-')),

        "iso" if choice && value.contains("Multi") => return None,
        "iso" => iso_shown(value),

        "shutterspeed" => shutter_shown(value),
        "f-number" | "aperture" if value.starts_with("f/") => value.to_string(),
        "f-number" | "aperture" => format!("f/{}", value.parse::<f64>().ok()?),
        "exposurecompensation" => ev_shown(value)?,
        "whitebalance" => match value {
            "Automatic" | "Auto" => "AWB".into(),
            "Choose Color Temperature" | "Color Temperature" => "K".into(),
            "Shadow" => "Shade".into(),
            _ => value.replace("Fluorescent Lamp", "Fluorescent").replace("Preset Custom", "Custom"),
        },

        "filmsimulation" => value.split('/').next().unwrap_or(value).trim_end_matches(',').to_string(),
        "focusmode" => focus_shown(value),
        _ => value.to_string(),
    })
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Destination {
    pub library: PathBuf,
    pub backup: Option<PathBuf>,
    pub naming: Naming,

    pub shoot: String,

    pub word: String,
    pub shot: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Naming {
    #[default]
    Camera,
    ShootNumber,
    WordNumber,
    ShootWordNumber,
    WordCamera,
}

impl Naming {
    pub const ALL: [Naming; 5] =
        [Naming::Camera, Naming::ShootNumber, Naming::WordNumber, Naming::ShootWordNumber, Naming::WordCamera];

    pub fn uses_word(self) -> bool {
        matches!(self, Naming::WordNumber | Naming::ShootWordNumber | Naming::WordCamera)
    }

    fn numbered(self) -> bool {
        matches!(self, Naming::ShootNumber | Naming::WordNumber | Naming::ShootWordNumber)
    }
}

impl Destination {
    pub fn new(library: PathBuf) -> Destination {
        Destination { library, ..Destination::default() }
    }

    fn folder(&self) -> PathBuf {
        match &self.shot {
            Some(shot) => self.library.join(shot),
            None => self.library.clone(),
        }
    }

    fn backup_folder(&self) -> Option<PathBuf> {
        let backup = self.backup.as_ref()?.join(self.library.file_name().unwrap_or_default());
        Some(match &self.shot {
            Some(shot) => backup.join(shot),
            None => backup,
        })
    }

    fn prefix(&self) -> Option<String> {
        if !self.naming.numbered() {
            return None;
        }
        let shoot = (self.naming != Naming::WordNumber).then(|| word_shown(&self.shoot));
        let word = self.naming.uses_word().then(|| word_shown(&self.word));
        Some(shoot.into_iter().chain(word).filter(|part| !part.is_empty()).map(|part| part + "_").collect())
    }

    pub fn file_name(&self, camera: &str, number: u32) -> String {
        let camera = Path::new(camera);
        let extension = camera.extension().map(|ext| format!(".{}", ext.to_string_lossy())).unwrap_or_default();
        let own = camera.file_stem().unwrap_or_default().to_string_lossy();
        let stem = match self.prefix() {
            Some(prefix) => format!("{prefix}{number:04}"),
            None if self.naming == Naming::WordCamera && !word_shown(&self.word).is_empty() => {
                format!("{}_{own}", word_shown(&self.word))
            }
            None => own.into_owned(),
        };
        stem + &extension
    }
}

pub fn word_shown(word: &str) -> String {
    word.trim()
        .chars()
        .filter_map(|c| match c {
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            ' ' => Some('-'),
            _ => None,
        })
        .collect()
}

#[derive(Default)]
struct Numbering {

    counting: (PathBuf, String),
    next: u32,
    last: Option<(u32, bool, Instant)>,
}

impl Numbering {
    fn name(&mut self, to: &Destination, camera: &str) -> String {
        let Some(prefix) = to.prefix() else { return to.file_name(camera, 0) };
        let is_raw = raw::is_raw(Path::new(camera));
        let counting = (to.folder(), prefix);
        if counting != self.counting || self.next == 0 {
            self.next = highest(&counting.0, &counting.1) + 1;
            self.counting = counting;
            self.last = None;
        }
        let number = match self.last {
            Some((number, raw, at)) if raw != is_raw && at.elapsed() < PAIR_WAIT => {
                self.last = None;
                number
            }
            _ => {
                let number = self.next;
                self.next += 1;
                self.last = Some((number, is_raw, Instant::now()));
                number
            }
        };
        to.file_name(camera, number)
    }
}

fn highest(folder: &Path, prefix: &str) -> u32 {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stem = Path::new(&name).file_stem()?.to_string_lossy().into_owned();
            stem.strip_prefix(prefix)?.parse::<u32>().ok()
        })
        .max()
        .unwrap_or(0)
}

pub fn overlaps(library: &Path, backup: &Path) -> bool {
    library.starts_with(backup) || backup.starts_with(library)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Waiting {

    NoCamera,

    Held,

    Lost,

    NotShooting,
}

pub struct Session {
    control: Arc<Control>,
}

#[derive(Default)]
struct Control {
    stop: AtomicBool,
    live: AtomicBool,
    shoot: AtomicBool,
    raws_only: AtomicBool,
    frame: Mutex<Option<Vec<u8>>>,
    to: Mutex<Destination>,

    set: Mutex<Vec<(String, String)>>,
}

impl Control {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn wants_frame(&self) -> bool {
        self.live.load(Ordering::Relaxed) && self.frame.lock().is_ok_and(|slot| slot.is_none())
    }

    fn destination(&self) -> Destination {
        self.to.lock().map(|to| to.clone()).unwrap_or_default()
    }

    fn offer(&self, frame: Vec<u8>, told: &dyn Fn(Event)) {
        let empty = self.frame.lock().map(|mut slot| slot.replace(frame).is_none()).unwrap_or(false);
        if empty {
            told(Event::Frame);
        }
    }
}

impl Session {

    pub fn set_raws_only(&self, on: bool) {
        self.control.raws_only.store(on, Ordering::Relaxed);
    }

    pub fn set_live(&self, on: bool) {
        self.control.live.store(on, Ordering::Relaxed);
    }

    pub fn new_shot(&self, name: &str) {
        let name = word_shown(name);
        if let Ok(mut to) = self.control.to.lock() {
            to.shot = (!name.is_empty()).then_some(name);
        }
    }

    pub fn set(&self, key: &str, value: &str) {
        if let Ok(mut set) = self.control.set.lock() {
            set.retain(|(was, _)| was != key);
            set.push((key.to_string(), value.to_string()));
        }
    }

    pub fn shoot(&self) {
        self.control.shoot.store(true, Ordering::Relaxed);
    }

    pub fn frame(&self) -> Option<Vec<u8>> {
        self.control.frame.lock().ok()?.take()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
    }
}

static TURNED_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn turn_on(on: bool) {
    TURNED_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn installed() -> bool {
    std::env::var_os(STAND_IN).is_some() || lib().is_some()
}

pub fn available() -> bool {
    std::env::var_os(STAND_IN).is_some() || (TURNED_ON.load(std::sync::atomic::Ordering::Relaxed) && lib().is_some())
}

const STAND_IN: &str = "NUMA_TETHER_FROM";

fn stand_in_name(from: &Path) -> String {
    from.file_name().map_or_else(|| "Stand-in".into(), |name| name.to_string_lossy().into_owned())
}

pub fn cameras() -> Vec<String> {
    if let Some(from) = std::env::var_os(STAND_IN) {
        return vec![stand_in_name(Path::new(&from))];
    }
    let Some(lib) = lib() else { return Vec::new() };
    let _one = looking();
    unsafe {
        let context = (lib.context_new)();
        let found = detect(lib, context);
        (lib.context_unref)(context);
        found.iter().map(|(name, _)| tidy(name)).collect()
    }
}

pub fn start(to: Destination, told: impl Fn(Event) + Send + 'static) -> Option<Session> {
    let control = Arc::new(Control { to: Mutex::new(to), ..Control::default() });
    let running = control.clone();
    let thread = std::thread::Builder::new().name("tether".into());
    match std::env::var_os(STAND_IN) {
        Some(from) => thread.spawn(move || stand_in(Path::new(&from), &running, &told)).ok()?,
        None => {
            let lib = lib()?;
            thread.spawn(move || run(lib, &running, &told)).ok()?
        }
    };
    Some(Session { control })
}

fn stand_in(from: &Path, control: &Control, told: &dyn Fn(Event)) {
    let mut taken: Vec<PathBuf> = std::fs::read_dir(from)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| raw::is_supported(path))
        .collect();
    taken.sort();
    let mut numbering = Numbering::default();

    let mut iso = "-2".to_string();
    let mut said = false;
    told(Event::Connected(stand_in_name(from)));
    for path in taken {

        let mut view = None;
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(3)
            && !control.stopped()
            && !control.shoot.swap(false, Ordering::Relaxed)
        {
            if control.wants_frame() {
                let frame = view.get_or_insert_with(|| stand_in_view(&path)).clone();
                control.offer(frame, told);
            }
            for (key, value) in control.set.lock().map(|mut set| std::mem::take(&mut *set)).unwrap_or_default() {
                if key == "iso" {
                    (iso, said) = (value, false);
                }
            }
            if control.live.load(Ordering::Relaxed) && !said {
                said = true;
                let choices = ["200", "400", "800", "-1", "-2"];
                told(Event::Settings(vec![
                    Setting {
                        key: "shutterspeed".into(),
                        value: "1/125".into(),
                        shown: "1/125".into(),
                        choices: vec![],
                    },
                    Setting {
                        key: "iso".into(),
                        shown: setting_shown("iso", &iso, false).unwrap_or_default(),
                        value: iso.clone(),
                        choices: choices
                            .iter()
                            .map(|c| (c.to_string(), setting_shown("iso", c, true).unwrap_or_default()))
                            .collect(),
                    },
                    Setting { key: "batterylevel".into(), value: "80%".into(), shown: "80%".into(), choices: vec![] },
                ]));
            }
            std::thread::sleep(LIVE_EVERY);
        }
        if control.stopped() {
            return;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match std::fs::read(&path) {
            Ok(bytes) => {
                let to = control.destination();
                keep(&to, &numbering.name(&to, &name), &bytes, told);
            }
            Err(err) => told(Event::Failed(name, err.to_string())),
        }
    }
}

fn stand_in_view(path: &Path) -> Vec<u8> {
    let mut jpeg = Vec::new();
    if let Ok(small) = raw::load_thumbnail(path, 1024) {
        let _ = small.write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg);
    }
    jpeg
}

struct Live {
    gives: bool,

    seen: bool,
    failed: u32,

    next: Option<Instant>,
}

impl Live {
    fn new() -> Live {
        Live { gives: true, seen: false, failed: 0, next: None }
    }

    fn hold(&mut self, length: Duration) {
        self.next = Some(Instant::now() + length);
    }

    fn step(&mut self, open: &Camera, control: &Control, told: &dyn Fn(Event)) -> bool {
        if !self.gives || !control.wants_frame() || self.next.is_some_and(|next| Instant::now() < next) {
            return false;
        }
        self.hold(LIVE_EVERY);
        match open.preview() {
            Ok(frame) => {
                self.seen = true;
                self.failed = 0;
                control.offer(frame, told);
                return true;
            }
            Err(result) if result == ERROR_NOT_SUPPORTED || (!self.seen && self.failed + 1 >= LIVE_TRIES) => {
                self.gives = false;
                told(Event::NoLiveView);
            }
            Err(result) => {
                self.failed += 1;
                log::debug!("tethering: no live frame ({result}), {} in a row", self.failed);
                self.hold(LIVE_BACK_OFF);
            }
        }
        false
    }
}

fn run(lib: &'static Lib, control: &Control, told: &dyn Fn(Event)) {
    let context = unsafe { (lib.context_new)() };
    let mut camera: Option<Camera> = None;
    let mut said: Option<Waiting> = None;

    let mut fetched = std::collections::HashSet::new();
    let mut live = Live::new();
    let mut viewing = false;
    let mut settings = (Instant::now(), Vec::new());

    let mut carried = Vec::new();
    let mut refused = 0;
    let pairs = Pairs::default();

    let mut sweep = false;
    while !control.stopped() {
        let Some(open) = &camera else {
            match Camera::open(lib, context) {
                Ok((open, name, usb2)) => {
                    let shooting = open.shoots();
                    let fires = open.fires();
                    *open.undeleted.borrow_mut() = std::mem::take(&mut carried);
                    refused = 0;
                    camera = Some(open);
                    fetched.clear();
                    sweep = true;
                    live = Live::new();
                    viewing = false;
                    said = None;
                    told(Event::Connected(name.clone()));
                    if usb2 {
                        told(Event::Usb2(name));
                    }
                    if !fires {
                        told(Event::NoShutter);
                    }
                    if !shooting {
                        said = Some(Waiting::NotShooting);
                        told(Event::Waiting(Waiting::NotShooting));
                    }
                }
                Err(why) => {

                    control.shoot.store(false, Ordering::Relaxed);
                    if said != Some(why) {
                        said = Some(why);
                        told(Event::Waiting(why));
                    }
                    nap(control, RETRY);
                }
            }
            continue;
        };
        let take = |fetched: &mut Fetched, key| take(open, control, &pairs, told, fetched, key);
        pairs.place(told, false);
        if std::mem::take(&mut sweep) && open.fuji {
            for key in open.waiting() {
                take(&mut fetched, key);
            }
        }
        if control.shoot.swap(false, Ordering::Relaxed) {
            live.hold(LIVE_HOLD);

            if open.fuji {
                viewing = false;
            }
            match open.shoot() {

                Ok(None) => {}
                Ok(Some(key)) => {
                    take(&mut fetched, key);
                    live.hold(Duration::ZERO);
                }
                Err(why) => {
                    live.hold(Duration::ZERO);
                    told(Event::NotTaken(why));
                }
            }
        }
        if open.any_due() {
            if viewing {
                open.end_live_view();
                viewing = false;
            }
            if !open.delete_left() {
                refused = 0;
            } else {
                refused += 1;
                if refused >= DELETE_TRIES {
                    log::info!("tethering: the camera keeps a frame; opened afresh to clear it");
                    carried = std::mem::take(&mut *open.undeleted.borrow_mut());
                    camera = None;
                    continue;
                }
            }
        }
        viewing |= live.step(open, control, told);

        let asked = control.set.lock().map(|mut set| std::mem::take(&mut *set)).unwrap_or_default();
        let changed = !asked.is_empty();
        for (key, value) in asked {
            if let Err(why) = open.set_setting(&key, &value) {
                told(Event::NotSet(setting_shown(&key, &value, true).unwrap_or(value), why));
            }
        }

        if viewing && (changed || settings.0.elapsed() >= Duration::from_secs(2)) {
            let now = open.settings();
            if now != settings.1 {
                told(Event::Settings(now.clone()));
            }
            settings = (Instant::now(), now);
        }

        let wanted = control.live.load(Ordering::Relaxed) && live.gives;
        if viewing && !wanted {
            open.end_live_view();
            viewing = false;
        }
        match open.next_file(if wanted { LIVE_WAIT_MS } else { WAIT_MS }) {
            Ok(Some(key)) => {
                if take(&mut fetched, key) {
                    live.hold(Duration::ZERO);
                }
            }
            Ok(None) => {}
            Err(_) => {
                camera = None;
                said = Some(Waiting::Lost);
                told(Event::Waiting(Waiting::Lost));
            }
        }
    }
    drop(camera);

    pairs.place(told, true);
    unsafe { (lib.context_unref)(context) };
}

type Fetched = std::collections::HashSet<(std::ffi::CString, std::ffi::CString)>;

#[derive(Default)]
struct Pairs {
    held: std::cell::RefCell<Vec<(String, Vec<u8>, Instant, Destination)>>,
    last_raw: std::cell::Cell<Option<Instant>>,

    numbering: std::cell::RefCell<Numbering>,
}

impl Pairs {

    fn place(&self, told: &dyn Fn(Event), all: bool) {
        self.held.borrow_mut().retain(|(name, bytes, since, to)| {
            if !all && since.elapsed() < PAIR_WAIT {
                return true;
            }
            keep(to, name, bytes, told);
            false
        });
    }
}

fn take(
    open: &Camera,
    control: &Control,
    pairs: &Pairs,
    told: &dyn Fn(Event),
    fetched: &mut Fetched,
    key: (std::ffi::CString, std::ffi::CString),
) -> bool {
    let shown = key.1.to_string_lossy().into_owned();

    if open.fuji && shown.starts_with("LIVE") {
        return false;
    }

    if !raw::is_supported(Path::new(&shown)) || fetched.contains(&key) {
        return false;
    }
    log::debug!("tethering: fetch {:?}", key.1);
    let is_raw = raw::is_raw(Path::new(&shown));
    let to = control.destination();
    let fetched_bytes = open.fetch(&key.0, &key.1);

    let named = pairs.numbering.borrow_mut().name(&to, &shown);

    if control.raws_only.load(Ordering::Relaxed) {
        if is_raw {
            pairs.held.borrow_mut().clear();
            pairs.last_raw.set(Some(Instant::now()));
        } else if let Ok(bytes) = &fetched_bytes {
            let paired = pairs.last_raw.get().is_some_and(|at| at.elapsed() < PAIR_WAIT);
            if !paired {
                pairs.held.borrow_mut().push((named, bytes.clone(), Instant::now(), to));
            }
            if open.fuji {
                open.undeleted.borrow_mut().push((key.clone(), Instant::now()));
            }
            fetched.insert(key);
            return false;
        }
    }
    let bytes = match fetched_bytes {
        Ok(bytes) => bytes,
        Err(why) => {
            told(Event::Failed(shown, why));
            return false;
        }
    };
    if !keep(&to, &named, &bytes, told) {
        return false;
    }

    if open.fuji {
        open.undeleted.borrow_mut().push((key.clone(), Instant::now()));
    }
    fetched.insert(key);
    true
}

fn keep(to: &Destination, name: &str, bytes: &[u8], told: &dyn Fn(Event)) -> bool {
    let path = match place(&to.folder(), name, bytes) {
        Ok(path) => path,
        Err(err) => {
            told(Event::Failed(name.to_string(), err.to_string()));
            return false;
        }
    };
    if let Some(backup) = to.backup_folder() {
        let kept = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Err(err) = place(&backup, &kept, bytes) {
            told(Event::NotCopied(kept, err.to_string()));
        }
    }
    told(Event::Arrived(path));
    true
}

fn nap(control: &Control, length: Duration) {
    let step = Duration::from_millis(100);
    let mut slept = Duration::ZERO;
    while slept < length && !control.stopped() {
        std::thread::sleep(step);
        slept += step;
    }
}

fn place(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let name =
        Path::new(name).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "photo".into());
    std::fs::create_dir_all(folder)?;

    let partial = folder.join(format!(".{name}.part"));
    let mut file = std::fs::File::create(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    let path = Path::new(&name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().map(|ext| format!(".{}", ext.to_string_lossy())).unwrap_or_default();
    let mut to = folder.join(&name);
    let mut suffix = 2;

    loop {
        match std::fs::hard_link(&partial, &to) {
            Ok(()) => break,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {

                if std::fs::read(&to).is_ok_and(|there| there == bytes) {
                    std::fs::remove_file(&partial)?;
                    return Ok(to);
                }
                to = folder.join(format!("{stem}-{suffix}{extension}"));
                suffix += 1;
            }
            Err(err) => {
                let _ = std::fs::remove_file(&partial);
                return Err(err);
            }
        }
    }
    std::fs::remove_file(&partial)?;
    Ok(to)
}

fn tidy(name: &str) -> String {
    let name = name.replace(':', " ");
    let mut words = name.split_whitespace();
    let (Some(first), Some(second)) = (words.next(), words.next()) else { return name.trim().to_string() };
    let repeated = second.to_lowercase().starts_with(&first.to_lowercase());
    let rest: Vec<&str> = words.collect();
    let start = if repeated { vec![second] } else { vec![first, second] };
    start.into_iter().chain(rest).collect::<Vec<_>>().join(" ")
}

struct Camera {
    lib: &'static Lib,
    camera: *mut c_void,
    context: *mut c_void,

    fuji: bool,

    undeleted: std::cell::RefCell<Vec<((std::ffi::CString, std::ffi::CString), Instant)>>,

    raw_deleted: std::cell::Cell<Option<Instant>>,
}

#[repr(C)]
struct FilePath {
    name: [c_char; 128],
    folder: [c_char; 1024],
}

fn operations_fire(operations: c_int) -> bool {
    operations & (OPERATION_TRIGGER_CAPTURE | OPERATION_CAPTURE_IMAGE) != 0
}

impl Camera {

    fn open(lib: &'static Lib, context: *mut c_void) -> Result<(Camera, String, bool), Waiting> {
        let _one = looking();
        let names = unsafe { detect(lib, context) };
        let Some((name, port)) = names.first() else { return Err(Waiting::NoCamera) };
        let mut camera = std::ptr::null_mut();
        unsafe {
            if (lib.camera_new)(&mut camera) < 0 {
                return Err(Waiting::Lost);
            }
            let result = (lib.camera_init)(camera, context);
            if result < 0 {
                log::warn!("tethering: the camera did not open: {}", error(lib, result));
                (lib.camera_unref)(camera);
                return Err(match result {
                    ERROR_IO_USB_CLAIM | ERROR_CAMERA_BUSY => Waiting::Held,
                    _ => Waiting::Lost,
                });
            }
        }
        let name = tidy(name);
        let usb2 = on_usb2(port);
        Ok((
            Camera {
                lib,
                camera,
                context,
                fuji: name.starts_with("Fujifilm"),
                undeleted: Default::default(),
                raw_deleted: Default::default(),
            },
            name,
            usb2,
        ))
        .map(|(camera, name, usb2)| {
            camera.sharpest_live_view();
            (camera, name, usb2)
        })
    }

    fn sharpest_live_view(&self) {
        if !self.fuji {
            return;
        }
        let lib = self.lib;
        unsafe {
            let mut widget = std::ptr::null_mut();
            if (lib.camera_get_single_config)(self.camera, c"liveviewsize".as_ptr(), &mut widget, self.context) < 0
                || widget.is_null()
            {
                return;
            }
            let mut largest: Option<(u32, *const c_char)> = None;
            for index in 0..(lib.widget.count_choices)(widget).max(0) {
                let mut choice: *const c_char = std::ptr::null();
                if (lib.widget.get_choice)(widget, index, &mut choice) >= 0 && !choice.is_null() {
                    let area = live_area(&std::ffi::CStr::from_ptr(choice).to_string_lossy());
                    if largest.is_none_or(|(most, _)| area > most) {
                        largest = Some((area, choice));
                    }
                }
            }
            if let Some((_, choice)) = largest {
                if (lib.widget.set_value)(widget, choice.cast()) >= 0 {
                    (lib.camera_set_single_config)(self.camera, c"liveviewsize".as_ptr(), widget, self.context);
                }
            }
            (lib.widget.free)(widget);
        }
    }

    fn fires(&self) -> bool {

        let mut abilities = [0u32; 1024];
        let result = unsafe { (self.lib.camera_get_abilities)(self.camera, abilities.as_mut_ptr().cast()) };
        if result < 0 {

            return true;
        }
        operations_fire(abilities[ABILITIES_OPERATIONS_AT / 4] as c_int)
    }

    fn shoots(&self) -> bool {
        let mut root = std::ptr::null_mut();
        if unsafe { (self.lib.camera_get_config)(self.camera, &mut root, self.context) } < 0 || root.is_null() {
            return true;
        }
        let mut capture = std::ptr::null_mut();
        let shoots = unsafe { (self.lib.widget.get_child_by_name)(root, c"capturesettings".as_ptr(), &mut capture) }
            < 0
            || unsafe { (self.lib.widget.count_children)(capture) } > 0;
        unsafe { (self.lib.widget.free)(root) };
        shoots
    }

    fn next_file(&self, wait: c_int) -> Result<Option<(std::ffi::CString, std::ffi::CString)>, c_int> {
        let mut kind: c_int = 0;
        let mut data: *mut c_void = std::ptr::null_mut();
        let result = unsafe { (self.lib.camera_wait_for_event)(self.camera, wait, &mut kind, &mut data, self.context) };
        let file = (result >= 0 && kind == EVENT_FILE_ADDED && !data.is_null()).then(|| unsafe {
            let path = &*(data as *const FilePath);
            (CStr::from_ptr(path.folder.as_ptr()).to_owned(), CStr::from_ptr(path.name.as_ptr()).to_owned())
        });

        if !data.is_null() {
            unsafe { libc::free(data) };
        }
        match result {
            ERROR_TIMEOUT => Ok(None),
            result if result < 0 => {
                log::warn!("tethering: the camera stopped answering: {}", error(self.lib, result));
                Err(result)
            }
            _ => Ok(file),
        }
    }

    fn preview(&self) -> Result<Vec<u8>, c_int> {
        let lib = self.lib;
        unsafe {
            let mut file = std::ptr::null_mut();
            if (lib.file_new)(&mut file) < 0 {
                return Err(ERROR_NOT_SUPPORTED);
            }
            let result = (lib.camera_capture_preview)(self.camera, file, self.context);
            let frame = match result {
                result if result < 0 => Err(result),
                _ => {
                    let (mut data, mut size): (*const c_char, c_ulong) = (std::ptr::null(), 0);
                    (lib.file_get_data_and_size)(file, &mut data, &mut size);
                    match data.is_null() || size == 0 {
                        true => Err(ERROR_NOT_SUPPORTED),
                        false => Ok(std::slice::from_raw_parts(data.cast::<u8>(), size as usize).to_vec()),
                    }
                }
            };
            (lib.file_unref)(file);
            frame
        }
    }

    fn shoot(&self) -> Result<Option<(std::ffi::CString, std::ffi::CString)>, String> {
        let lib = self.lib;
        if !self.fuji {
            let result = unsafe { (lib.camera_trigger_capture)(self.camera, self.context) };
            if result != ERROR_NOT_SUPPORTED {
                return if result < 0 { Err(error(lib, result)) } else { Ok(None) };
            }
        }
        let mut path = FilePath { name: [0; 128], folder: [0; 1024] };
        let result = unsafe { (lib.camera_capture)(self.camera, CAPTURE_IMAGE, &mut path, self.context) };
        if result < 0 {
            return Err(error(lib, result));
        }
        Ok(Some(unsafe {
            (CStr::from_ptr(path.folder.as_ptr()).to_owned(), CStr::from_ptr(path.name.as_ptr()).to_owned())
        }))
    }

    fn end_live_view(&self) {
        let setting = if self.fuji { c"movie" } else { c"viewfinder" };
        let lib = self.lib;

        unsafe {
            let mut widget = std::ptr::null_mut();
            if (lib.camera_get_single_config)(self.camera, setting.as_ptr(), &mut widget, self.context) < 0
                || widget.is_null()
            {
                return;
            }
            let off: c_int = 0;
            if (lib.widget.set_value)(widget, (&off as *const c_int).cast()) >= 0 {
                (lib.camera_set_single_config)(self.camera, setting.as_ptr(), widget, self.context);
            }
            (lib.widget.free)(widget);
        }
    }

    fn setting(&self, name: &std::ffi::CStr) -> Option<(String, Vec<String>)> {
        let lib = self.lib;
        unsafe {
            let mut widget = std::ptr::null_mut();
            if (lib.camera_get_single_config)(self.camera, name.as_ptr(), &mut widget, self.context) < 0
                || widget.is_null()
            {
                return None;
            }
            let mut value: *const c_char = std::ptr::null();
            let read = (lib.widget.get_value)(widget, (&mut value as *mut *const c_char).cast());
            let text =
                (read >= 0 && !value.is_null()).then(|| std::ffi::CStr::from_ptr(value).to_string_lossy().into_owned());
            let mut readonly: c_int = 0;
            let mut choices = Vec::new();
            if (lib.widget.get_readonly)(widget, &mut readonly) >= 0 && readonly == 0 {
                for index in 0..(lib.widget.count_choices)(widget).max(0) {
                    let mut choice: *const c_char = std::ptr::null();
                    if (lib.widget.get_choice)(widget, index, &mut choice) >= 0 && !choice.is_null() {
                        choices.push(std::ffi::CStr::from_ptr(choice).to_string_lossy().into_owned());
                    }
                }
            }
            (lib.widget.free)(widget);
            text.map(|text| (text, choices))
        }
    }

    fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let lib = self.lib;
        let (Ok(key), Ok(value)) = (std::ffi::CString::new(key), std::ffi::CString::new(value)) else {
            return Err("not a setting".into());
        };
        unsafe {
            let mut widget = std::ptr::null_mut();
            let result = (lib.camera_get_single_config)(self.camera, key.as_ptr(), &mut widget, self.context);
            if result < 0 || widget.is_null() {
                return Err(error(lib, result));
            }
            let mut result = (lib.widget.set_value)(widget, value.as_ptr().cast());
            if result >= 0 {
                result = (lib.camera_set_single_config)(self.camera, key.as_ptr(), widget, self.context);
            }
            (lib.widget.free)(widget);
            if result < 0 {
                return Err(error(lib, result));
            }
        }
        Ok(())
    }

    fn settings(&self) -> Vec<Setting> {
        let mut found = Vec::new();
        for name in SETTINGS {
            let key = name.to_string_lossy().into_owned();

            if key == "aperture" && found.iter().any(|setting: &Setting| setting.key == "f-number") {
                continue;
            }
            let Some((value, choices)) = self.setting(name) else { continue };
            let Some(shown) = setting_shown(&key, &value, false) else { continue };
            let choices: Vec<(String, String)> = choices
                .into_iter()
                .filter_map(|choice| setting_shown(&key, &choice, true).map(|shown| (choice, shown)))
                .collect();
            let choices = if choices.len() > 1 { choices } else { Vec::new() };
            found.push(Setting { key, value, shown, choices });
        }

        let battery = self.setting(c"batterylevel").map(|(value, _)| value).or_else(|| {
            self.setting(c"d36b").and_then(|(value, _)| value.split(',').next().map(|level| format!("{level}%")))
        });
        if let Some(battery) = battery.filter(|battery| !battery.is_empty()) {
            found.push(Setting {
                key: "batterylevel".into(),
                value: battery.clone(),
                shown: battery,
                choices: Vec::new(),
            });
        }
        found
    }

    fn waiting(&self) -> Vec<(std::ffi::CString, std::ffi::CString)> {
        let lib = self.lib;
        unsafe {
            names(lib, |list| (lib.camera_folder_list_folders)(self.camera, c"/".as_ptr(), list, self.context))
                .into_iter()
                .flat_map(|store| {
                    let folder = std::ffi::CString::new([b"/", store.as_bytes()].concat()).unwrap_or_default();
                    names(lib, |list| (lib.camera_folder_list_files)(self.camera, folder.as_ptr(), list, self.context))
                        .into_iter()
                        .map(move |name| (folder.clone(), name))
                })
                .collect()
        }
    }

    fn due(&self, (folder_name, since): &((std::ffi::CString, std::ffi::CString), Instant)) -> bool {
        raw::is_raw(Path::new(&*folder_name.1.to_string_lossy()))
            || since.elapsed() >= PAIR_WAIT
            || self.raw_deleted.get().is_some_and(|at| at + PAIR_WAIT >= *since)
    }

    fn any_due(&self) -> bool {
        self.undeleted.borrow().iter().any(|entry| self.due(entry))
    }

    fn delete_left(&self) -> bool {
        let mut left = std::mem::take(&mut *self.undeleted.borrow_mut());
        left.sort_by_key(|(key, _)| !raw::is_raw(Path::new(&*key.1.to_string_lossy())));
        let mut refused = false;
        let mut still = Vec::new();
        for entry in left {
            if !self.due(&entry) {
                still.push(entry);
            } else if self.deleted(&entry.0) {
                if raw::is_raw(Path::new(&*entry.0 .1.to_string_lossy())) {
                    self.raw_deleted.set(Some(Instant::now()));
                }
            } else {
                refused = true;
                still.push(entry);
            }
        }
        *self.undeleted.borrow_mut() = still;
        refused
    }

    fn deleted(&self, (folder, name): &(std::ffi::CString, std::ffi::CString)) -> bool {
        let result =
            unsafe { (self.lib.camera_file_delete)(self.camera, folder.as_ptr(), name.as_ptr(), self.context) };
        log::debug!("tethering: delete {name:?}: {result}");

        result >= 0 || result == -108
    }

    fn fetch(&self, folder: &CStr, name: &CStr) -> Result<Vec<u8>, String> {
        let lib = self.lib;
        unsafe {
            let mut file = std::ptr::null_mut();
            if (lib.file_new)(&mut file) < 0 {
                return Err("out of memory".into());
            }
            let result = (lib.camera_file_get)(
                self.camera,
                folder.as_ptr(),
                name.as_ptr(),
                FILE_TYPE_NORMAL,
                file,
                self.context,
            );
            let fetched = match result {
                result if result < 0 => Err(error(lib, result)),
                _ => {
                    let (mut data, mut size): (*const c_char, c_ulong) = (std::ptr::null(), 0);
                    (lib.file_get_data_and_size)(file, &mut data, &mut size);
                    match data.is_null() {
                        true => Err("the camera sent nothing".into()),
                        false => Ok(std::slice::from_raw_parts(data.cast::<u8>(), size as usize).to_vec()),
                    }
                }
            };
            (lib.file_unref)(file);
            fetched
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        unsafe {
            (self.lib.camera_exit)(self.camera, self.context);
            (self.lib.camera_unref)(self.camera);
        }
    }
}

fn error(lib: &Lib, result: c_int) -> String {
    let text = unsafe { (lib.result_as_string)(result) };
    match text.is_null() {
        true => format!("error {result}"),
        false => unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned(),
    }
}

unsafe fn detect(lib: &Lib, context: *mut c_void) -> Vec<(String, String)> {
    let mut list = std::ptr::null_mut();
    if (lib.list_new)(&mut list) < 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    if (lib.camera_autodetect)(list, context) >= 0 {
        for at in 0..(lib.list_count)(list).max(0) {
            let (mut name, mut port) = (std::ptr::null(), std::ptr::null());
            if (lib.list_get_name)(list, at, &mut name) >= 0 && !name.is_null() {
                let port = match (lib.list_get_value)(list, at, &mut port) >= 0 && !port.is_null() {
                    true => CStr::from_ptr(port).to_string_lossy().into_owned(),
                    false => String::new(),
                };
                found.push((CStr::from_ptr(name).to_string_lossy().into_owned(), port));
            }
        }
    }
    (lib.list_unref)(list);
    found
}

fn usb_address(port: &str) -> Option<(u32, u32)> {
    let (bus, device) = port.strip_prefix("usb:")?.split_once(',')?;
    Some((bus.parse().ok()?, device.parse().ok()?))
}

fn on_usb2(port: &str) -> bool {
    let Some((bus, device)) = usb_address(port) else { return false };
    let Ok(devices) = std::fs::read_dir("/sys/bus/usb/devices") else { return false };
    let read = |at: &Path, what: &str| std::fs::read_to_string(at.join(what)).ok()?.trim().parse::<f64>().ok();
    devices
        .flatten()
        .map(|entry| entry.path())
        .find(|at| read(at, "busnum") == Some(bus.into()) && read(at, "devnum") == Some(device.into()))
        .and_then(|at| read(&at, "speed"))
        .is_some_and(|speed| speed < 5000.0)
}

unsafe fn names(lib: &Lib, fill: impl FnOnce(*mut c_void) -> c_int) -> Vec<std::ffi::CString> {
    let mut list = std::ptr::null_mut();
    if (lib.list_new)(&mut list) < 0 {
        return Vec::new();
    }
    let mut names = Vec::new();
    if fill(list) >= 0 {
        for at in 0..(lib.list_count)(list).max(0) {
            let mut name = std::ptr::null();
            if (lib.list_get_name)(list, at, &mut name) >= 0 && !name.is_null() {
                names.push(CStr::from_ptr(name).to_owned());
            }
        }
    }
    (lib.list_unref)(list);
    names
}

struct Widgets {
    get_child_by_name: unsafe extern "C" fn(*mut c_void, *const c_char, *mut *mut c_void) -> c_int,
    count_children: unsafe extern "C" fn(*mut c_void) -> c_int,
    free: unsafe extern "C" fn(*mut c_void) -> c_int,
    set_value: unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int,
    get_value: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    count_choices: unsafe extern "C" fn(*mut c_void) -> c_int,
    get_choice: unsafe extern "C" fn(*mut c_void, c_int, *mut *const c_char) -> c_int,
    get_readonly: unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int,
}

struct Lib {

    widget: Widgets,
    context_new: unsafe extern "C" fn() -> *mut c_void,
    context_unref: unsafe extern "C" fn(*mut c_void),
    camera_new: unsafe extern "C" fn(*mut *mut c_void) -> c_int,
    camera_init: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    camera_exit: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    camera_unref: unsafe extern "C" fn(*mut c_void) -> c_int,
    camera_autodetect: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    camera_get_config: unsafe extern "C" fn(*mut c_void, *mut *mut c_void, *mut c_void) -> c_int,
    camera_get_single_config: unsafe extern "C" fn(*mut c_void, *const c_char, *mut *mut c_void, *mut c_void) -> c_int,
    camera_set_single_config: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> c_int,
    camera_capture_preview: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> c_int,
    camera_get_abilities: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    camera_trigger_capture: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    camera_capture: unsafe extern "C" fn(*mut c_void, c_int, *mut FilePath, *mut c_void) -> c_int,
    camera_wait_for_event: unsafe extern "C" fn(*mut c_void, c_int, *mut c_int, *mut *mut c_void, *mut c_void) -> c_int,
    camera_file_get:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, c_int, *mut c_void, *mut c_void) -> c_int,
    camera_folder_list_folders: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> c_int,
    camera_folder_list_files: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> c_int,
    camera_file_delete: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, *mut c_void) -> c_int,
    file_new: unsafe extern "C" fn(*mut *mut c_void) -> c_int,
    file_get_data_and_size: unsafe extern "C" fn(*mut c_void, *mut *const c_char, *mut c_ulong) -> c_int,
    file_unref: unsafe extern "C" fn(*mut c_void) -> c_int,
    list_new: unsafe extern "C" fn(*mut *mut c_void) -> c_int,
    list_count: unsafe extern "C" fn(*mut c_void) -> c_int,
    list_get_name: unsafe extern "C" fn(*mut c_void, c_int, *mut *const c_char) -> c_int,
    list_get_value: unsafe extern "C" fn(*mut c_void, c_int, *mut *const c_char) -> c_int,
    list_unref: unsafe extern "C" fn(*mut c_void) -> c_int,
    result_as_string: unsafe extern "C" fn(c_int) -> *const c_char,
}

fn live_area(name: &str) -> u32 {
    match name {
        "QVGA" => 320 * 240,
        "VGA" => 640 * 480,
        "XGA" => 1024 * 768,
        "SXGA" => 1280 * 1024,
        _ => name
            .split_once(['x', '×'])
            .and_then(|(w, h)| Some(w.trim().parse::<u32>().ok()? * h.trim().parse::<u32>().ok()?))
            .unwrap_or(0),
    }
}

fn iso_shown(iso: &str) -> String {
    if iso.starts_with('-') || iso.to_ascii_lowercase().contains("auto") {
        "ISO Auto".into()
    } else {
        format!("ISO {iso}")
    }
}

fn ev_shown(ev: &str) -> Option<String> {
    let thirds = (ev.parse::<f64>().ok()? * 3.0).round() as i64;
    if thirds == 0 {
        return Some("±0".into());
    }
    let sign = if thirds < 0 { "−" } else { "+" };
    let (whole, part) = (thirds.abs() / 3, ["", "⅓", "⅔"][(thirds.abs() % 3) as usize]);
    Some(match (whole, part) {
        (0, part) => format!("{sign}{part}"),
        (whole, part) => format!("{sign}{whole}{part}"),
    })
}

fn focus_shown(focus: &str) -> String {
    match focus {
        "Continuous-Servo AF" => "AF-C".into(),
        "Single-Servo AF" => "AF-S".into(),
        "Manual" => "MF".into(),

        "One Shot" => "AF-S".into(),
        "AI Servo" => "AF-C".into(),
        "AI Focus" => "AF-A".into(),
        "Automatic" => "AF".into(),
        other => other.into(),
    }
}

fn shutter_shown(value: &str) -> String {
    let seconds = match value.split_once('/') {
        Some(("1", _)) => return value.to_string(),
        Some((n, d)) => match (n.parse::<f64>(), d.parse::<f64>()) {
            (Ok(n), Ok(d)) if d > 0.0 => n / d,
            _ => return value.to_string(),
        },
        None => match value.trim_end_matches('s').parse::<f64>() {
            Ok(seconds) if seconds > 0.0 => seconds,
            _ => return value.to_string(),
        },
    };
    if seconds < 0.3 {
        const MARKS: [f64; 34] = [
            8000.0, 6400.0, 5000.0, 4000.0, 3200.0, 2500.0, 2000.0, 1600.0, 1250.0, 1000.0, 800.0, 640.0, 500.0, 400.0,
            320.0, 250.0, 200.0, 160.0, 125.0, 100.0, 80.0, 60.0, 50.0, 40.0, 30.0, 25.0, 20.0, 15.0, 13.0, 10.0, 8.0,
            6.0, 5.0, 4.0,
        ];
        let off = |mark: f64| (mark * seconds).ln().abs();
        let nearest = MARKS.into_iter().min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(1.0 / seconds);
        return format!("1/{nearest}");
    }
    format!("{}s", (seconds * 10.0).round() / 10.0)
}

fn lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {

        let handle = libc::dlopen(c"libgphoto2.so.6".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        if handle.is_null() {
            return None;
        }
        macro_rules! symbol {
            ($name:literal) => {{
                let found = libc::dlsym(handle, concat!($name, "\0").as_ptr().cast());
                if found.is_null() {
                    log::warn!("tethering: libgphoto2 has no {}", $name);
                    return None;
                }
                std::mem::transmute(found)
            }};
        }
        Some(Lib {
            widget: Widgets {
                get_child_by_name: symbol!("gp_widget_get_child_by_name"),
                count_children: symbol!("gp_widget_count_children"),
                free: symbol!("gp_widget_free"),
                set_value: symbol!("gp_widget_set_value"),
                get_value: symbol!("gp_widget_get_value"),
                count_choices: symbol!("gp_widget_count_choices"),
                get_choice: symbol!("gp_widget_get_choice"),
                get_readonly: symbol!("gp_widget_get_readonly"),
            },
            context_new: symbol!("gp_context_new"),
            context_unref: symbol!("gp_context_unref"),
            camera_new: symbol!("gp_camera_new"),
            camera_init: symbol!("gp_camera_init"),
            camera_exit: symbol!("gp_camera_exit"),
            camera_unref: symbol!("gp_camera_unref"),
            camera_autodetect: symbol!("gp_camera_autodetect"),
            camera_get_config: symbol!("gp_camera_get_config"),
            camera_get_single_config: symbol!("gp_camera_get_single_config"),
            camera_set_single_config: symbol!("gp_camera_set_single_config"),
            camera_capture_preview: symbol!("gp_camera_capture_preview"),
            camera_get_abilities: symbol!("gp_camera_get_abilities"),
            camera_trigger_capture: symbol!("gp_camera_trigger_capture"),
            camera_capture: symbol!("gp_camera_capture"),
            camera_wait_for_event: symbol!("gp_camera_wait_for_event"),
            camera_file_get: symbol!("gp_camera_file_get"),
            camera_folder_list_folders: symbol!("gp_camera_folder_list_folders"),
            camera_folder_list_files: symbol!("gp_camera_folder_list_files"),
            camera_file_delete: symbol!("gp_camera_file_delete"),
            file_new: symbol!("gp_file_new"),
            file_get_data_and_size: symbol!("gp_file_get_data_and_size"),
            file_unref: symbol!("gp_file_unref"),
            list_new: symbol!("gp_list_new"),
            list_count: symbol!("gp_list_count"),
            list_get_name: symbol!("gp_list_get_name"),
            list_get_value: symbol!("gp_list_get_value"),
            list_unref: symbol!("gp_list_unref"),
            result_as_string: symbol!("gp_result_as_string"),
        })
    })
    .as_ref()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_usb_port_reads_as_its_bus_and_device() {
        assert_eq!(super::usb_address("usb:003,012"), Some((3, 12)));
        assert_eq!(super::usb_address("ptpip:192.168.1.5"), None);
        assert_eq!(super::usb_address("usb:"), None);
    }

    #[test]
    fn settings_read_as_a_camera_shows_them() {
        assert_eq!(super::iso_shown("-2"), "ISO Auto");
        assert_eq!(super::iso_shown("400"), "ISO 400");
        assert_eq!(super::ev_shown("0").as_deref(), Some("±0"));
        assert_eq!(super::ev_shown("-0.667").as_deref(), Some("−⅔"));
        assert_eq!(super::ev_shown("1.333").as_deref(), Some("+1⅓"));
        assert_eq!(super::focus_shown("Continuous-Servo AF"), "AF-C");

        let shown = |key, value, choice| super::setting_shown(key, value, choice);
        assert_eq!(shown("iso", "-2", false).as_deref(), Some("ISO Auto"));
        assert_eq!(shown("iso", "-2", true).as_deref(), Some("ISO Auto 2"));
        assert_eq!(shown("exposurecompensation", "-0.333", true).as_deref(), Some("−⅓"));
        assert_eq!(shown("whitebalance", "Fluorescent Lamp 1", true).as_deref(), Some("Fluorescent 1"));
        assert_eq!(shown("filmsimulation", "ACROS+R Filter,", true).as_deref(), Some("ACROS+R Filter"));
        assert_eq!(shown("filmsimulation", "Unknown value 0013", true), None);
        assert_eq!(shown("shutterspeed", "1/50", false).as_deref(), Some("1/50"));

        assert_eq!(shown("shutterspeed", "0.0080s", false).as_deref(), Some("1/125"));
        assert_eq!(shown("shutterspeed", "13/10", false).as_deref(), Some("1.3s"));
        assert_eq!(shown("shutterspeed", "30", false).as_deref(), Some("30s"));
        assert_eq!(shown("aperture", "5.6", true).as_deref(), Some("f/5.6"));
        assert_eq!(shown("aperture", "implicit auto", false), None);
        assert_eq!(shown("iso", "Auto ISO", false).as_deref(), Some("ISO Auto"));
        assert_eq!(shown("focusmode", "AI Servo", false).as_deref(), Some("AF-C"));
        assert_eq!(shown("whitebalance", "Auto", true).as_deref(), Some("AWB"));
        assert!(super::live_area("XGA") > super::live_area("VGA"));
        assert_eq!(super::live_area("1280x720"), 1280 * 720);
    }

    use super::*;

    #[test]
    fn a_second_photograph_of_the_same_name_is_kept_beside_the_first() {
        let folder = std::env::temp_dir().join(format!("numa-tether-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let first = place(&folder, "DSCF0001.RAF", b"one").unwrap();
        let second = place(&folder, "DSCF0001.RAF", b"two").unwrap();

        let third = place(&folder, "../../DSCF0002.JPG", b"three").unwrap();
        assert_eq!(first, folder.join("DSCF0001.RAF"));
        assert_eq!(second, folder.join("DSCF0001-2.RAF"));
        assert_eq!(third, folder.join("DSCF0002.JPG"));
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");

        assert_eq!(place(&folder, "DSCF0001.RAF", b"two").unwrap(), second);

        let hidden = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with('.'))
            .count();
        assert_eq!(hidden, 0);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_session_says_where_it_is() {
        let (send, receive) = std::sync::mpsc::channel();
        let Some(session) = start(Destination::new(std::env::temp_dir()), move |event| {
            let _ = send.send(event);
        }) else {
            return;
        };
        let event = receive.recv_timeout(Duration::from_secs(10)).expect("a session that says nothing");
        assert!(matches!(event, Event::Waiting(_) | Event::Connected(_)), "{event:?}");
        drop(session);
        let _ = cameras();
    }

    #[test]
    fn the_stand_in_shows_live_view_and_takes_on_the_shutter() {
        let root = std::env::temp_dir().join(format!("numa-tether-live-{}", std::process::id()));
        let (from, folder) = (root.join("Stand-in"), root.join("library"));
        std::fs::create_dir_all(&from).unwrap();
        image::RgbImage::from_pixel(64, 48, image::Rgb([200, 120, 40])).save(from.join("A.jpg")).unwrap();
        let control = Arc::new(Control { to: Mutex::new(Destination::new(folder.clone())), ..Control::default() });
        control.live.store(true, Ordering::Relaxed);
        let (send, receive) = std::sync::mpsc::channel();
        let running = control.clone();
        let thread = std::thread::spawn(move || {
            stand_in(&from, &running, &move |event| {
                let _ = send.send(event);
            })
        });
        assert!(matches!(receive.recv_timeout(Duration::from_secs(5)), Ok(Event::Connected(_))));
        assert_eq!(receive.recv_timeout(Duration::from_secs(5)), Ok(Event::Frame));
        let frame = control.frame.lock().unwrap().take().unwrap();
        assert!(frame.starts_with(&[0xFF, 0xD8]), "a JPEG");
        let pressed = Instant::now();
        control.shoot.store(true, Ordering::Relaxed);
        let arrived = loop {
            match receive.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Arrived(path) => break path,
                _ => continue,
            }
        };
        assert!(pressed.elapsed() < Duration::from_secs(2), "the shutter, not the timer");
        assert!(arrived.ends_with("A.jpg"));
        thread.join().unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_second_copy_is_kept_beside_the_library() {
        let root = std::env::temp_dir().join(format!("numa-tether-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let library = root.join("Studio");
        let told = std::cell::RefCell::new(Vec::new());
        let tell = |event| told.borrow_mut().push(event);
        let to = Destination { backup: Some(root.join("Backup")), ..Destination::new(library.clone()) };
        assert!(keep(&to, "DSCF0001.RAF", b"one", &tell));
        assert_eq!(std::fs::read(root.join("Backup/Studio/DSCF0001.RAF")).unwrap(), b"one");
        assert_eq!(told.borrow().as_slice(), [Event::Arrived(library.join("DSCF0001.RAF"))]);
        told.borrow_mut().clear();

        std::fs::write(root.join("Blocked"), b"").unwrap();
        let to = Destination { backup: Some(root.join("Blocked")), ..Destination::new(library.clone()) };
        assert!(keep(&to, "DSCF0002.RAF", b"two", &tell));
        assert!(matches!(&told.borrow()[..], [Event::NotCopied(name, _), Event::Arrived(_)] if name == "DSCF0002.RAF"));
        assert!(overlaps(&library, &library.join("Copies")) && overlaps(&library, &root));
        assert!(!overlaps(&library, &root.join("Backup")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn frames_are_named_and_numbered_by_shot() {
        let root = std::env::temp_dir().join(format!("numa-tether-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Studio_Anna_0007.RAF"), b"").unwrap();
        let mut to = Destination {
            naming: Naming::ShootWordNumber,
            shoot: "Studio".into(),
            word: " Anna/K ".into(),
            ..Destination::new(root.clone())
        };
        assert_eq!(Destination::new(root.clone()).file_name("DSCF0001.RAF", 3), "DSCF0001.RAF");
        let mut numbering = Numbering::default();
        assert_eq!(numbering.name(&to, "DSCF0012.RAF"), "Studio_AnnaK_0001.RAF");
        to.word = "Anna".into();
        assert_eq!(numbering.name(&to, "DSCF0013.RAF"), "Studio_Anna_0008.RAF");

        assert_eq!(numbering.name(&to, "DSCF0014.JPG"), "Studio_Anna_0008.JPG");
        assert_eq!(numbering.name(&to, "DSCF0015.RAF"), "Studio_Anna_0009.RAF");
        to.shot = Some("Look 2".into());
        assert_eq!(numbering.name(&to, "DSCF0016.RAF"), "Studio_Anna_0001.RAF");
        assert_eq!(to.folder(), root.join("Look 2"));
        to.naming = Naming::WordCamera;
        assert_eq!(numbering.name(&to, "DSCF0017.RAF"), "Anna_DSCF0017.RAF");
        to.word.clear();
        assert_eq!(numbering.name(&to, "DSCF0018.RAF"), "DSCF0018.RAF");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_camera_is_named_by_its_maker_once() {
        assert_eq!(tidy("Fuji Fujifilm X-T5"), "Fujifilm X-T5");
        assert_eq!(tidy("Fuji:Fujifilm X-H2"), "Fujifilm X-H2");
        assert_eq!(tidy("Canon EOS R6"), "Canon EOS R6");
        assert_eq!(tidy("Sony Alpha-A7 IV (Control)"), "Sony Alpha-A7 IV (Control)");
        assert_eq!(tidy("Mass Storage Camera"), "Mass Storage Camera");
    }

    #[test]
    fn the_shutter_shows_only_for_a_camera_that_fires() {
        assert!(operations_fire(OPERATION_TRIGGER_CAPTURE));
        assert!(operations_fire(OPERATION_CAPTURE_IMAGE));

        assert!(!operations_fire(1 << 3 | 1 << 4));
        assert!(!operations_fire(0));
    }
}
