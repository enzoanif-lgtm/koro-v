//! The CPU side of a frame, by thread (this fork's; with `LARP_CARD_TIMES`).
//!
//! Two figures a thread, per frame over each report of the card's times
//! (`crate::cardzones`): the CPU time Windows counts for it
//! (`GetThreadTimes`, user and kernel), and of that the time spent inside the
//! layer's command-list calls the title makes (`crate::list`'s
//! `with_state`), measured around each call. The threads are every thread
//! of the process, the heaviest first. A thread whose CPU time is near the
//! frame's length holds the frame back; its layer share says whether the
//! title's code or the layer's translation is what fills it.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

const SLOTS: usize = 64;

struct Slot {
    tid: AtomicU32,
    ns: AtomicU64,
    calls: AtomicU64,
}

static TAKEN: AtomicUsize = AtomicUsize::new(0);
static TABLE: [Slot; SLOTS] = [const { Slot { tid: AtomicU32::new(0), ns: AtomicU64::new(0), calls: AtomicU64::new(0) } }; SLOTS];

thread_local! {
    static MINE: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

fn slot() -> Option<&'static Slot> {
    let i = MINE.with(|m| {
        if m.get() == usize::MAX {
            let i = TAKEN.fetch_add(1, Relaxed);
            if i < SLOTS {
                TABLE[i].tid.store(current_tid(), Relaxed);
            }
            m.set(i);
        }
        m.get()
    });
    TABLE.get(i)
}

#[cfg(windows)]
fn current_tid() -> u32 {
    // SAFETY: no arguments.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

#[cfg(not(windows))]
fn current_tid() -> u32 {
    0
}

/// A started measurement of one of the layer's calls, when the card's times
/// are on and `LARP_KORO_ZONES` asks for these too: each costs two clock
/// reads, near a tenth of a recording thread's time with every part timed.
pub(crate) fn start() -> Option<Instant> {
    on().then(Instant::now)
}

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::cardzones::times() && *ON.get_or_init(|| larp_core::switch::on("LARP_KORO_ZONES"))
}


/// The layer's list calls by kind: the closure's type name (which names the
/// call it was made in), its time and calls.
const KINDS: usize = 256;
struct Kind {
    name: AtomicUsize,
    len: AtomicUsize,
    ns: AtomicU64,
    calls: AtomicU64,
}
static KIND: [Kind; KINDS] = [const {
    Kind { name: AtomicUsize::new(0), len: AtomicUsize::new(0), ns: AtomicU64::new(0), calls: AtomicU64::new(0) }
}; KINDS];

/// The end of a measurement [`start`] began, counted for the call `kind`
/// (a static name) too.
pub(crate) fn end_kind(started: Option<Instant>, kind: &'static str) {
    let Some(t) = started else { return };
    let ns = t.elapsed().as_nanos() as u64;
    if let Some(s) = slot() {
        s.ns.fetch_add(ns, Relaxed);
        s.calls.fetch_add(1, Relaxed);
    }
    add_kind(ns, kind);
}

/// A part of a call (`kind` a static name, as `"bind: tables"`), counted by
/// kind alone: the parts are inside the calls the threads' figures count.
pub(crate) fn zone(started: Option<Instant>, kind: &'static str) {
    if let Some(t) = started {
        add_kind(t.elapsed().as_nanos() as u64, kind);
    }
}

fn add_kind(ns: u64, kind: &'static str) {
    let key = kind.as_ptr() as usize;
    let mut i = (key >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15) % KINDS;
    for _ in 0..KINDS {
        let k = &KIND[i];
        let at = k.name.load(Relaxed);
        let mine = if at == key {
            true
        } else if at == 0 {
            match k.name.compare_exchange(0, key, Relaxed, Relaxed) {
                Ok(_) => {
                    k.len.store(kind.len(), Relaxed);
                    true
                }
                Err(other) => other == key,
            }
        } else {
            false
        };
        if mine {
            k.ns.fetch_add(ns, Relaxed);
            k.calls.fetch_add(1, Relaxed);
            return;
        }
        i = (i + 1) % KINDS;
    }
}

fn kinds_report(frames: f64) {
    let mut rows: Vec<(f64, f64, String)> = Vec::new();
    for k in &KIND {
        let (name, len) = (k.name.load(Relaxed), k.len.load(Relaxed));
        if name == 0 || len == 0 {
            continue;
        }
        let (ns, calls) = (k.ns.swap(0, Relaxed), k.calls.swap(0, Relaxed));
        if calls == 0 {
            continue;
        }
        // SAFETY: `name` and `len` are a static str's pointer and length,
        // stored by `end_kind`.
        let text = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(name as *const u8, len)) };
        let short = text.trim_end_matches("::{{closure}}").replace("larp_gpu::", "");
        rows.push((ns as f64 / 1e6 / frames, calls as f64 / frames, short));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let top: Vec<String> = rows
        .iter()
        .take(24)
        .map(|(ms, calls, name)| format!("{name} {ms:.2} ms in {calls:.0} ({:.2} us each)", ms * 1000.0 / calls.max(1e-9)))
        .collect();
    if !top.is_empty() {
        tracing::info!("the layer's list calls by kind (LARP_CARD_TIMES), ms a frame over {frames:.0} frames, all threads: {}", top.join("; "));
    }
}

/// Each thread's CPU time (100 ns units) at the last report.
#[cfg(windows)]
static LAST: std::sync::Mutex<Vec<(u32, u64)>> = std::sync::Mutex::new(Vec::new());

/// Says the figures over the `frames` since the last report.
#[cfg(windows)]
pub(crate) fn report(frames: f64) {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetThreadDescription, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
    };
    if frames <= 0.0 {
        return;
    }
    kinds_report(frames);
    let mut layer: std::collections::HashMap<u32, (u64, u64)> = std::collections::HashMap::new();
    for s in TABLE.iter().take(TAKEN.load(Relaxed).min(SLOTS)) {
        let (ns, calls) = (s.ns.swap(0, Relaxed), s.calls.swap(0, Relaxed));
        layer.insert(s.tid.load(Relaxed), (ns, calls));
    }
    // SAFETY: plain queries of this process's threads; every handle opened is
    // closed, the description freed by its owner (LocalFree is skipped: a few
    // bytes a thread a report).
    let now: Vec<(u32, u64, String)> = unsafe {
        let pid = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return;
        }
        let mut out = Vec::new();
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = Thread32First(snap, &mut e) != 0;
        while ok {
            if e.th32OwnerProcessID == pid {
                let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, e.th32ThreadID);
                if !h.is_null() {
                    let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                    let (mut c, mut x, mut k, mut u) = (z, z, z, z);
                    if GetThreadTimes(h, &mut c, &mut x, &mut k, &mut u) != 0 {
                        let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
                        let mut name = String::new();
                        let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
                        if GetThreadDescription(h, &mut p) >= 0 && !p.is_null() {
                            let mut n = 0;
                            while *p.add(n) != 0 && n < 64 {
                                n += 1;
                            }
                            name = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                        }
                        out.push((e.th32ThreadID, t(k) + t(u), name));
                    }
                    CloseHandle(h);
                }
            }
            ok = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        out
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let before: std::collections::HashMap<u32, u64> = last.iter().copied().collect();
    let mut rows: Vec<(f64, f64, f64, u32, String)> = now
        .iter()
        .filter_map(|(tid, cpu, name)| {
            let was = *before.get(tid)?;
            let cpu_ms = cpu.saturating_sub(was) as f64 / 10_000.0 / frames;
            let (ns, calls) = layer.get(tid).copied().unwrap_or((0, 0));
            Some((cpu_ms, ns as f64 / 1e6 / frames, calls as f64 / frames, *tid, name.clone()))
        })
        .collect();
    *last = now.iter().map(|(t, c, _)| (*t, *c)).collect();
    if rows.is_empty() {
        return;
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let total: f64 = rows.iter().map(|r| r.0).sum();
    let in_layer: f64 = rows.iter().map(|r| r.1).sum();
    let top: Vec<String> = rows
        .iter()
        .take(16)
        .map(|(cpu, lay, calls, tid, name)| {
            format!("{tid}{} {cpu:.1} ms (layer calls {lay:.1} ms in {calls:.0})", if name.is_empty() { String::new() } else { format!(" '{name}'") })
        })
        .collect();
    tracing::info!(
        "the CPU by thread (LARP_CARD_TIMES), ms a frame over {frames:.0} frames: all threads {total:.1} ms, of it in \
         the layer's list calls {in_layer:.1} ms; the heaviest: {}",
        top.join("; ")
    );
}

#[cfg(not(windows))]
pub(crate) fn report(_frames: f64) {}
