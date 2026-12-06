//! Native creation defers SIGHUP, SIGINT and SIGTERM (Ctrl+C and Ctrl+Break in a
//! Windows console) until the worktree is complete or Twig stops: before registration
//! nothing refers to staging, so an interrupt removes it first; after, Twig finishes
//! the worktree and says so. Adoption defers them while checkouts move. SIGKILL
//! cannot be deferred; what it interrupts is retained like any other crash.
//! specs/staging_lifecycle.spock, specs/adopt_layout.spock.
use std::sync::atomic::{AtomicI32, Ordering};

#[cfg(unix)]
const SIGNALS: [libc::c_int; 3] = [libc::SIGHUP, libc::SIGINT, libc::SIGTERM];
#[cfg(unix)]
static DEFERRED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static RECEIVED: AtomicI32 = AtomicI32::new(0);

#[cfg(windows)]
static CONSOLE_HANDLER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The C runtime's numbers for the console events Twig defers.
#[cfg(windows)]
const SIGINT: i32 = 2;
#[cfg(windows)]
const SIGBREAK: i32 = 21;
/// How the default console handler ends a process: ExitProcess with this code.
#[cfg(windows)]
const STATUS_CONTROL_C_EXIT: u32 = 0xC000_013A;

/// Runs on a thread Windows creates for the event. Close, logoff and shutdown
/// events are left to the default handler: Windows ends the process anyway.
#[cfg(windows)]
unsafe extern "system" fn console(event: u32) -> windows_sys::core::BOOL {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    let signal = match event {
        CTRL_C_EVENT => SIGINT,
        CTRL_BREAK_EVENT => SIGBREAK,
        _ => return 0,
    };
    RECEIVED.store(signal, Ordering::SeqCst);
    1
}

#[cfg(unix)]
extern "C" fn record(signal: libc::c_int) {
    // Async-signal-safe: a single lock-free atomic store.
    RECEIVED.store(signal, Ordering::SeqCst);
}

/// Record termination signals instead of dying. Ignored or handled signals are left alone.
pub(super) fn defer() {
    #[cfg(unix)]
    {
        for signal in SIGNALS {
            // SAFETY: a zeroed sigaction is valid; sigaction only reads and writes it,
            // and the installed handler is async-signal-safe.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, std::ptr::null(), &mut action) != 0
                    || action.sa_sigaction != libc::SIG_DFL
                {
                    continue;
                }
                // Without SA_RESTART, blocking calls that do not retry EINTR fail early.
                action.sa_sigaction = record as extern "C" fn(libc::c_int) as libc::sighandler_t;
                action.sa_flags = 0;
                libc::sigemptyset(&mut action.sa_mask);
                if libc::sigaction(signal, &action, std::ptr::null_mut()) == 0 {
                    DEFERRED.fetch_or(1 << signal, Ordering::SeqCst);
                }
            }
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
        if !CONSOLE_HANDLER.swap(true, Ordering::SeqCst) {
            // SAFETY: registers a handler that only stores an atomic. A process
            // started with Ctrl+C ignored (a new process group) keeps ignoring it.
            let registered = unsafe { SetConsoleCtrlHandler(Some(console), 1) };
            if registered == 0 {
                CONSOLE_HANDLER.store(false, Ordering::SeqCst);
            }
        }
    }
}

/// The signal that arrived while deferred, if any.
pub(super) fn received() -> Option<i32> {
    match RECEIVED.load(Ordering::SeqCst) {
        0 => None,
        signal => Some(signal),
    }
}

/// Stop deferring: later signals terminate as before. Returns a signal that already arrived.
pub(super) fn resume() -> Option<i32> {
    #[cfg(unix)]
    {
        let deferred = DEFERRED.swap(0, Ordering::SeqCst);
        for signal in SIGNALS {
            if deferred & (1 << signal) != 0 {
                // SAFETY: reinstates the default disposition that defer() replaced.
                unsafe {
                    libc::signal(signal, libc::SIG_DFL);
                }
            }
        }
    }
    #[cfg(windows)]
    if CONSOLE_HANDLER.swap(false, Ordering::SeqCst) {
        use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
        // SAFETY: removes the handler defer() registered.
        unsafe {
            SetConsoleCtrlHandler(Some(console), 0);
        }
    }
    received()
}

/// After resume(), terminate by the signal the way its default disposition would have.
// semguard-file: -rust/no-process-exit -- raise is the deferred signal's termination; nothing may run after it
pub(super) fn raise(signal: i32) -> ! {
    #[cfg(unix)]
    {
        // SAFETY: raise only delivers the signal to this thread.
        unsafe {
            libc::raise(signal);
        }
    }
    #[cfg(windows)]
    {
        let _ = signal;
        std::process::exit(STATUS_CONTROL_C_EXIT as i32)
    }
    #[cfg(not(windows))]
    std::process::exit(128 + signal)
}
