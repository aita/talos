//! Stopping a running simulation: SIGINT (Ctrl-C) and SIGTERM.
//!
//! The first signal only raises a flag. The kernel looks at it between
//! processes, the interpreter and compiled code at every loop iteration, so
//! that a simulation stuck in a loop can be stopped too; the simulation then
//! ends as with `$finish` (final blocks, waveforms and coverage databases are
//! completed, see Kernel::finish_run). A second signal, or one that comes
//! while nothing is being simulated, has its default effect: the process dies
//! at once. Signals right after the first one are ignored: `timeout` sends
//! its signal to the process and to the process group.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, Ordering::Relaxed};

/// a signal asked to stop
const SIGNAL: u32 = 1;
/// the simulation ended ($finish, a run-time error) in a call made by
/// compiled code: its loops are left (interpreted code unwinds by itself)
const LEAVE: u32 = 2;

static FLAG: AtomicU32 = AtomicU32::new(0);
static ARMED: AtomicBool = AtomicBool::new(false);
static SIG: AtomicI32 = AtomicI32::new(0);
/// when the first signal came (monotonic clock, ms; 0: none came)
static SINCE: AtomicI64 = AtomicI64::new(0);
/// signals this soon (ms) after the first one belong to it
const REPEAT: i64 = 300;

/// the error that unwinds the interpreter to the end of the simulation
pub const ERR: &str = "$interrupted";

pub const SIGINT: i32 = 2;
pub const SIGTERM: i32 = 15;
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;

extern "C" {
    fn signal(sig: i32, handler: usize) -> usize;
    fn raise(sig: i32) -> i32;
    fn clock_gettime(clock: i32, ts: *mut [i64; 2]) -> i32;
}

fn now_ms() -> i64 {
    const CLOCK_MONOTONIC: i32 = 1;
    let mut ts = [0i64; 2];
    unsafe { clock_gettime(CLOCK_MONOTONIC, &mut ts) };
    ts[0] * 1000 + ts[1] / 1_000_000
}

// (only async-signal-safe operations)
extern "C" fn on_signal(sig: i32) {
    if ARMED.swap(false, Relaxed) {
        SIG.store(sig, Relaxed);
        SINCE.store(now_ms().max(1), Relaxed);
        FLAG.fetch_or(SIGNAL, Relaxed);
    } else if SINCE.load(Relaxed) != 0 && now_ms() - SINCE.load(Relaxed) < REPEAT {
        // the same request
    } else {
        unsafe {
            signal(sig, SIG_DFL);
            raise(sig);
        }
    }
}

/// Install the handlers. Called before VPI modules are loaded: one with a
/// handler of its own (Python, for cocotb) replaces them. A signal the
/// parent process ignores (nohup, background jobs) stays ignored.
pub fn install() {
    for s in [SIGINT, SIGTERM] {
        unsafe {
            if signal(s, on_signal as extern "C" fn(i32) as usize) == SIG_IGN {
                signal(s, SIG_IGN);
            }
        }
    }
}

/// The simulation starts: from now on the first signal stops it cleanly.
pub fn arm() {
    ARMED.store(true, Relaxed);
}

/// whether a signal asked to stop
#[inline]
pub fn raised() -> bool {
    FLAG.load(Relaxed) & SIGNAL != 0
}

/// The signal that asked to stop, if any; the flag is cleared (the final
/// blocks still have to run).
pub fn take() -> Option<i32> {
    if FLAG.fetch_and(!SIGNAL, Relaxed) & SIGNAL != 0 {
        Some(SIG.load(Relaxed))
    } else {
        None
    }
}

/// compiled code has to leave its loops
pub fn leave_compiled() {
    FLAG.fetch_or(LEAVE, Relaxed);
}

/// compiled code returned to the kernel
#[inline]
pub fn compiled_left() {
    if FLAG.load(Relaxed) & LEAVE != 0 {
        FLAG.fetch_and(!LEAVE, Relaxed);
    }
}

/// address of the flag (an aligned u32) compiled code polls: it leaves its
/// loops when it is not 0
pub fn flag_addr() -> usize {
    FLAG.as_ptr() as usize
}
