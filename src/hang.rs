use gtk::glib;
use std::ffi::{c_int, c_void};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

const TICK: u32 = 2;

const MISSES: u32 = 3;
const DEPTH: usize = 96;

static BEAT: AtomicU64 = AtomicU64::new(0);

const IDLE: i64 = 0;
const BUSY: i64 = -1;
const DONE: i64 = -2;

static ASKED: AtomicI64 = AtomicI64::new(IDLE);
static FRAMES: [AtomicUsize; DEPTH] = [const { AtomicUsize::new(0) }; DEPTH];
static COUNT: AtomicUsize = AtomicUsize::new(0);

static WAS_AT: AtomicUsize = AtomicUsize::new(0);

pub fn watch(dir: &Path) {
    let signal = libc::SIGRTMIN() + 8;

    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(signal, std::ptr::null(), &mut old);
        if old.sa_sigaction != libc::SIG_DFL {
            return;
        }
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_ask as extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void) as usize;
        action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(signal, &action, std::ptr::null_mut());
    }

    glib::timeout_add(Duration::from_secs(TICK.into()), || {
        BEAT.fetch_add(1, Ordering::Relaxed);
        glib::ControlFlow::Continue
    });
    let path = dir.join(crate::crash::HANG);
    let header = crate::crash::header();
    let _ = std::thread::Builder::new().name("hang-watch".to_string()).spawn(move || watcher(signal, &path, &header));
    test_stall();
}

fn watcher(signal: c_int, path: &Path, header: &str) {

    backtrace::trace(|_| false);
    let tick = Duration::from_secs(TICK.into());
    let (mut seen, mut missed, mut reported) = (BEAT.load(Ordering::Relaxed), 0, false);
    loop {
        let before = clocks();
        std::thread::sleep(tick);
        let after = clocks();
        let beat = BEAT.load(Ordering::Relaxed);
        if beat != seen {
            if reported {
                append(path, &format!("\nResponded again after about {} s.\n", missed * TICK));
            }
            (seen, missed, reported) = (beat, 0, false);
            continue;
        }

        let awake = after.0.saturating_sub(before.0);
        let asleep = after.1.saturating_sub(before.1).saturating_sub(awake);
        if awake > tick + Duration::from_secs(1) || asleep > Duration::from_millis(500) || traced() {
            missed = 0;
            continue;
        }
        missed += 1;
        if missed == MISSES && !reported && !crate::crash::ended() {
            report(signal, path, header, missed * TICK);
            reported = true;
        }
    }
}

fn clocks() -> (Duration, Duration) {
    let read = |clock| {
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };

        unsafe { libc::clock_gettime(clock, &mut time) };
        Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
    };
    (read(libc::CLOCK_MONOTONIC), read(libc::CLOCK_BOOTTIME))
}

fn traced() -> bool {
    status("/proc/self/status", "TracerPid:").is_some_and(|pid| pid != "0")
}

fn status(file: &str, field: &str) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    Some(text.lines().find_map(|line| line.strip_prefix(field))?.trim().to_string())
}

struct Stack {
    names: Vec<String>,

    frames: Option<Vec<usize>>,
}

fn report(signal: c_int, path: &Path, header: &str, seconds: u32) {
    let maps = Maps::read();
    let pid = std::process::id() as i32;
    let head = format!("{header}Stopped responding: the window did not respond for {seconds} s.\n");

    let main = ask(signal, pid, pid);
    let mut first = format!("{head}\nThread 'main':\n");
    for (at, ip) in main.iter().flatten().enumerate() {
        let _ = writeln!(first, "{at:>4}: {}", maps.place(*ip));
    }
    let _ = std::fs::write(path, &first);

    let mut stacks = vec![Stack { names: vec!["main".to_string()], frames: main }];
    let mut tasks: Vec<i32> = std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    tasks.sort_unstable();

    let own = unsafe { libc::syscall(libc::SYS_gettid) } as i32;
    for tid in tasks.into_iter().filter(|tid| *tid != pid && *tid != own) {
        let name = std::fs::read_to_string(format!("/proc/self/task/{tid}/comm"))
            .map_or(String::new(), |name| name.trim().to_string());
        let frames = ask(signal, pid, tid);

        match stacks.iter_mut().skip(1).find(|stack| stack.frames == frames) {
            Some(same) => same.names.push(name),
            None => stacks.push(Stack { names: vec![name], frames }),
        }
    }

    let mut text = head;
    for stack in &stacks {
        let names = stack.names.iter().map(|name| format!("'{name}'")).collect::<Vec<_>>().join(", ");
        let _ = match stack.names.len() {
            1 => write!(text, "\nThread {names}:\n"),
            many => write!(text, "\n{many} threads, {names}:\n"),
        };
        match &stack.frames {
            None => text.push_str("      blocks signals, or did not answer\n"),
            Some(frames) => frames.iter().enumerate().for_each(|(at, ip)| text.push_str(&frame(at, *ip, &maps))),
        }
    }

    let whole = path.with_extension("new");
    if std::fs::write(&whole, crate::crash::tilde(&text)).is_ok() {
        let _ = std::fs::rename(&whole, path);
    }

    if crate::crash::ended() {
        let _ = std::fs::remove_file(path);
    }
}

fn ask(signal: c_int, pid: i32, tid: i32) -> Option<Vec<usize>> {

    let blocked = status(&format!("/proc/self/task/{tid}/status"), "SigBlk:")?;
    if u64::from_str_radix(&blocked, 16).ok()? & (1 << (signal - 1)) != 0 {
        return None;
    }
    ASKED.store(tid.into(), Ordering::SeqCst);

    if unsafe { libc::syscall(libc::SYS_tgkill, pid, tid, signal) } != 0 {
        ASKED.store(IDLE, Ordering::SeqCst);
        return None;
    }
    let mut waited = 0;
    while ASKED.load(Ordering::SeqCst) != DONE {
        std::thread::sleep(Duration::from_millis(1));
        waited += 1;

        if waited == 250 && ASKED.compare_exchange(tid.into(), IDLE, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            return None;
        }
        if waited > 2000 {
            return None;
        }
    }
    let frames: Vec<usize> =
        FRAMES[..COUNT.load(Ordering::SeqCst)].iter().map(|frame| frame.load(Ordering::SeqCst)).collect();
    ASKED.store(IDLE, Ordering::SeqCst);
    let was_at = WAS_AT.load(Ordering::SeqCst);
    let from = frames.iter().position(|ip| *ip == was_at).unwrap_or(0);
    Some(frames[from..].iter().copied().filter(|ip| *ip != 0).collect())
}

extern "C" fn on_ask(_: c_int, _: *mut libc::siginfo_t, context: *mut c_void) {

    unsafe {
        let tid = libc::syscall(libc::SYS_gettid);
        if ASKED.compare_exchange(tid, BUSY, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return;
        }
        let errno = *libc::__errno_location();
        WAS_AT.store(was_at(context), Ordering::SeqCst);
        let mut count = 0;
        backtrace::trace_unsynchronized(|frame| {
            FRAMES[count].store(frame.ip() as usize, Ordering::SeqCst);
            count += 1;
            count < DEPTH
        });
        COUNT.store(count, Ordering::SeqCst);
        *libc::__errno_location() = errno;
        ASKED.store(DONE, Ordering::SeqCst);
    }
}

#[allow(unused_variables)]
unsafe fn was_at(context: *mut c_void) -> usize {
    let context = context.cast::<libc::ucontext_t>();
    #[cfg(target_arch = "x86_64")]
    return (*context).uc_mcontext.gregs[libc::REG_RIP as usize] as usize;
    #[cfg(target_arch = "aarch64")]
    return (*context).uc_mcontext.pc as usize;
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    0
}

fn frame(at: usize, ip: usize, maps: &Maps) -> String {
    let mut line = String::new();
    backtrace::resolve(ip as *mut c_void, |symbol| {
        if !line.is_empty() {
            return;
        }
        let Some(name) = symbol.name() else { return };
        let _ = writeln!(line, "{at:>4}: {}", crate::crash::unhashed(&format!("{name:#}")));
        if let (Some(file), Some(number)) = (symbol.filename(), symbol.lineno()) {
            let _ = writeln!(line, "          at {}:{number}", file.display());
        }
    });
    if line.is_empty() {
        let _ = writeln!(line, "{at:>4}: {}", maps.place(ip));
    }
    line
}

struct Maps(Vec<(usize, usize, PathBuf)>);

impl Maps {
    fn read() -> Maps {
        Maps::parse(&std::fs::read_to_string("/proc/self/maps").unwrap_or_default())
    }

    fn parse(text: &str) -> Maps {
        let line = |line: &str| {
            let mut fields = line.splitn(6, ' ');
            let (from, to) = fields.next()?.split_once('-')?;
            let file = fields.nth(4)?.trim_start();
            let hex = |text| usize::from_str_radix(text, 16).ok();
            file.starts_with('/').then_some((hex(from)?, hex(to)?, PathBuf::from(file)))
        };
        Maps(text.lines().filter_map(line).collect())
    }

    fn place(&self, ip: usize) -> String {
        let Some((_, _, file)) = self.0.iter().find(|(from, to, _)| (*from..*to).contains(&ip)) else {
            return format!("0x{ip:x}");
        };
        let base = self.0.iter().filter(|(_, _, other)| other == file).map(|(from, _, _)| *from).min().unwrap_or(0);
        format!("{}+0x{:x}", file.file_name().unwrap_or_default().to_string_lossy(), ip - base)
    }
}

fn append(path: &Path, text: &str) {
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = file.write_all(text.as_bytes());
    }
}

fn test_stall() {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[inline(never)]
    fn stalled_on_purpose() {

        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
    #[inline(never)]
    fn waits_for_the_lock() {
        drop(std::hint::black_box(LOCK.lock()));
    }
    #[inline(never)]
    fn holds_the_lock() {
        let _held = LOCK.lock();
        std::thread::sleep(Duration::from_secs(3600));
    }
    let stall: fn() = match std::env::var("NUMA_TEST_STALL").as_deref() {
        Ok("sleep") => stalled_on_purpose,
        Ok("lock") => {
            let _ = std::thread::Builder::new().name("lock-holder".to_string()).spawn(holds_the_lock);
            waits_for_the_lock
        }
        _ => return,
    };
    glib::timeout_add_seconds_local_once(3, stall);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_without_a_name_is_a_file_and_an_offset() {
        let maps = Maps::parse(
            "55d0a0000000-55d0a0100000 r--p 00000000 fd:01 1 /app/bin/numa\n\
             55d0a0100000-55d0a0900000 r-xp 00100000 fd:01 1 /app/bin/numa\n\
             7f0000000000-7f0000200000 r-xp 00000000 fd:01 2 /usr/lib/My Libs/libgtk-4.so.1\n\
             7ffd00000000-7ffd00021000 rw-p 00000000 00:00 0 [stack]\n",
        );
        assert_eq!(maps.place(0x55d0_a012_3456), "numa+0x123456");
        assert_eq!(maps.place(0x7f00_0000_0010), "libgtk-4.so.1+0x10");
        assert_eq!(maps.place(0x7ffd_0000_0010), "0x7ffd00000010");
    }

    #[test]
    fn this_thread_s_own_stack_has_names() {
        let mut ips = Vec::new();
        backtrace::trace(|frame| {
            ips.push(frame.ip() as usize);
            true
        });
        let text: String = ips.iter().enumerate().map(|(at, ip)| frame(at, *ip, &Maps::read())).collect();
        assert!(text.contains("this_thread_s_own_stack_has_names"), "{text}");
    }
}
