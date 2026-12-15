//! A sampling profile of the busiest threads (koro): `LARP_KORO_SAMPLE=1`
//! (or a number of seconds, default 900) samples the stacks of the
//! process's busiest threads about a thousand times a second and writes
//! them to `koro-samples.bin` beside the executable, for an analysis away
//! from the machine (module tables in the file, symbols from the build's
//! PDB).
//!
//! Each second the threads are ranked by the CPU they used in the last one
//! and the busiest [`WATCHED`] are watched; each millisecond one of them,
//! in turn, is suspended only while its context and the top of its stack
//! are copied (nothing in that window allocates or takes a lock the thread
//! could hold), then unwound in the copy ([`crate::crash::unwind_copy`]).
//! A sample carries the CPU cycles the thread used since its last one
//! (`QueryThreadCycleTime`), so a thread that waited weighs nothing.
//!
//! The file is a run of records, little-endian:
//! - `C` u64: the wall clock at the start, ms since 1970;
//! - `M` u64 base, u32 size, u16 length, name (UTF-8): a loaded module;
//! - `T` u32 thread, u64 start address, u16 length, name: a watched thread;
//! - `S` u32 ms since the start, u32 thread, u32 cycles / 1024, u8 count,
//!   that many u64 frames (the first the instruction pointer, the rest
//!   return addresses).

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io::Write;
use std::time::{Duration, Instant};

use windows_sys::Wdk::System::Threading::{NtQueryInformationThread, ThreadBasicInformation};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT_CONTROL_AMD64, CONTEXT_INTEGER_AMD64, GetThreadContext, ReadProcessMemory,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId, GetThreadDescription,
    GetThreadTimes, OpenThread, ResumeThread, SetThreadPriority, SuspendThread, THREAD_GET_CONTEXT,
    THREAD_PRIORITY_HIGHEST, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use crate::crash::unwind_copy;
use crate::stacks::{Aligned, BasicInfo, read_stack_bounds, start_of};

/// The threads watched at a time: the busiest of the last second.
const WATCHED: usize = 16;
/// The stack copied for a walk, and the zeros after it.
const COPY_BYTES: usize = 64 << 10;
const COPY_SLACK: usize = 64 << 10;
/// The frames written of a sample.
const FRAMES: usize = 24;
/// The file is closed past this size.
const MOST_BYTES: u64 = 400 << 20;

/// Starts the sampler if `LARP_KORO_SAMPLE` asks for it.
pub fn start_sampler() {
    let Ok(value) = std::env::var("LARP_KORO_SAMPLE") else {
        return;
    };
    let value = value.trim();
    if value.is_empty() || value == "0" {
        return;
    }
    let seconds = value.parse::<u64>().ok().filter(|&s| s > 1).unwrap_or(900);
    let Some(path) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("koro-samples.bin"))) else {
        return;
    };
    let _ = std::fs::rename(&path, path.with_extension("prev.bin"));
    let file = match std::fs::File::create(&path) {
        Ok(file) => file,
        Err(e) => {
            tracing::warn!("koro sampler: {} could not be made ({e})", path.display());
            return;
        }
    };
    tracing::info!("koro sampler: sampling the busiest threads for {seconds} s into {}", path.display());
    let _ = std::thread::Builder::new()
        .name("koro sampler".into())
        .spawn(move || run(std::io::BufWriter::with_capacity(4 << 20, file), Duration::from_secs(seconds)));
}

/// A watched thread.
struct Watched {
    id: u32,
    handle: HANDLE,
    teb: *const usize,
    /// Its cycles at its last sample (0: none yet).
    cycles: u64,
}

fn run(mut out: std::io::BufWriter<std::fs::File>, length: Duration) {
    // SAFETY: plain calls on this thread and process.
    let (me, process) = unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        (GetCurrentThreadId(), GetCurrentProcessId())
    };
    let began = Instant::now();
    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let mut written: u64 = 0;
    let mut record = Vec::with_capacity(64 + FRAMES * 8);
    record.push(b'C');
    record.extend_from_slice(&wall.to_le_bytes());
    put(&mut out, &mut written, &record);

    let mut copy = vec![0u8; COPY_BYTES + COPY_SLACK];
    let mut frames: Vec<u64> = Vec::with_capacity(64);
    let mut modules: HashSet<usize> = HashSet::new();
    let mut named: HashSet<u32> = HashSet::new();
    // Each thread's CPU (100 ns) at the last ranking.
    let mut cpu_before: HashMap<u32, u64> = HashMap::new();
    let mut watched: Vec<Watched> = Vec::new();
    let mut next = 0usize;
    let mut ranked_at = Instant::now() - Duration::from_secs(2);
    let mut modules_at = Instant::now() - Duration::from_secs(20);
    let mut samples: u64 = 0;
    let mut weighed: u64 = 0;
    let mut said_at = Instant::now();

    while began.elapsed() < length && written < MOST_BYTES {
        if modules_at.elapsed() >= Duration::from_secs(10) {
            modules_at = Instant::now();
            for (base, size, name) in loaded_modules(process) {
                if modules.insert(base) {
                    record.clear();
                    record.push(b'M');
                    record.extend_from_slice(&(base as u64).to_le_bytes());
                    record.extend_from_slice(&size.to_le_bytes());
                    let name = &name.as_bytes()[..name.len().min(1000)];
                    record.extend_from_slice(&(name.len() as u16).to_le_bytes());
                    record.extend_from_slice(name);
                    put(&mut out, &mut written, &record);
                }
            }
        }
        if ranked_at.elapsed() >= Duration::from_secs(1) {
            ranked_at = Instant::now();
            for w in watched.drain(..) {
                // SAFETY: opened by `rank`.
                unsafe { CloseHandle(w.handle) };
            }
            watched = rank(process, me, &mut cpu_before);
            next = 0;
            for w in &watched {
                if named.insert(w.id) {
                    let start = start_of(w.handle) as u64;
                    let name = name_of(w.handle);
                    record.clear();
                    record.push(b'T');
                    record.extend_from_slice(&w.id.to_le_bytes());
                    record.extend_from_slice(&start.to_le_bytes());
                    let name = &name.as_bytes()[..name.len().min(200)];
                    record.extend_from_slice(&(name.len() as u16).to_le_bytes());
                    record.extend_from_slice(name);
                    put(&mut out, &mut written, &record);
                }
            }
        }
        if said_at.elapsed() >= Duration::from_secs(60) {
            said_at = Instant::now();
            tracing::info!(
                "koro sampler: {samples} samples so far ({weighed} of running threads), {} MB written",
                written >> 20
            );
            let _ = out.flush();
        }
        std::thread::sleep(Duration::from_millis(1));
        if watched.is_empty() {
            continue;
        }
        let count = watched.len();
        let w = &mut watched[next % count];
        next += 1;
        let mut cycles = 0u64;
        // SAFETY: the handle was opened with query rights.
        if unsafe { QueryThreadCycleTime(w.handle, &mut cycles) } == 0 {
            continue;
        }
        let weight = if w.cycles == 0 { 0 } else { cycles.saturating_sub(w.cycles) };
        w.cycles = cycles;
        if weight == 0 {
            continue;
        }
        frames.clear();
        if !sample(w, &mut copy, &mut frames) {
            continue;
        }
        samples += 1;
        weighed += 1;
        let ms = began.elapsed().as_millis() as u32;
        let count = frames.len().min(FRAMES);
        record.clear();
        record.push(b'S');
        record.extend_from_slice(&ms.to_le_bytes());
        record.extend_from_slice(&w.id.to_le_bytes());
        record.extend_from_slice(&((weight >> 10).min(u64::from(u32::MAX)) as u32).to_le_bytes());
        record.push(count as u8);
        for &f in &frames[..count] {
            record.extend_from_slice(&f.to_le_bytes());
        }
        put(&mut out, &mut written, &record);
    }
    for w in watched.drain(..) {
        // SAFETY: opened by `rank`.
        unsafe { CloseHandle(w.handle) };
    }
    let _ = out.flush();
    tracing::info!("koro sampler: done, {samples} samples, {} MB", written >> 20);
}

/// Writes a record, counting its bytes (a failed write is left: the file is
/// a profile, not a record anything depends on).
fn put(out: &mut std::io::BufWriter<std::fs::File>, written: &mut u64, bytes: &[u8]) {
    *written += bytes.len() as u64;
    let _ = out.write_all(bytes);
}

/// The busiest threads of the last second but this one, opened.
fn rank(process: u32, me: u32, before: &mut HashMap<u32, u64>) -> Vec<Watched> {
    let mut now: Vec<(u64, u32)> = Vec::new();
    let mut seen: HashMap<u32, u64> = HashMap::new();
    // SAFETY: a snapshot of this process's threads, each opened to read its
    // times and closed.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = Thread32First(snap, &mut e) != 0;
        while ok {
            if e.th32OwnerProcessID == process && e.th32ThreadID != me {
                let h = OpenThread(THREAD_QUERY_INFORMATION, 0, e.th32ThreadID);
                if !h.is_null() {
                    let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                    let (mut c, mut x, mut k, mut u) = (z, z, z, z);
                    if GetThreadTimes(h, &mut c, &mut x, &mut k, &mut u) != 0 {
                        let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
                        let cpu = t(k) + t(u);
                        seen.insert(e.th32ThreadID, cpu);
                        if let Some(&was) = before.get(&e.th32ThreadID) {
                            now.push((cpu.saturating_sub(was), e.th32ThreadID));
                        }
                    }
                    CloseHandle(h);
                }
            }
            ok = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    *before = seen;
    now.sort_unstable_by(|a, b| b.cmp(a));
    now.into_iter()
        .filter(|&(cpu, _)| cpu > 0)
        .take(WATCHED)
        .filter_map(|(_, id)| {
            // SAFETY: opens a thread of this process; closed by the caller.
            let handle = unsafe {
                OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id)
            };
            if handle.is_null() {
                return None;
            }
            let mut info = BasicInfo {
                exit_status: 0,
                teb: std::ptr::null(),
                client_id: [0; 2],
                affinity: 0,
                priority: 0,
                base_priority: 0,
            };
            // SAFETY: writes `info`, whose layout and size are the system's.
            let status = unsafe {
                NtQueryInformationThread(
                    handle,
                    ThreadBasicInformation,
                    (&raw mut info).cast(),
                    size_of::<BasicInfo>() as u32,
                    std::ptr::null_mut(),
                )
            };
            if status != 0 || info.teb.is_null() {
                // SAFETY: opened just above.
                unsafe { CloseHandle(handle) };
                return None;
            }
            Some(Watched { id, handle, teb: info.teb, cycles: 0 })
        })
        .collect()
}

/// One sample of `w`'s stack into `frames`: suspended while its context and
/// the top of its stack are copied into `copy` (made beforehand), unwound
/// after the resume.
fn sample(w: &Watched, copy: &mut [u8], frames: &mut Vec<u64>) -> bool {
    // SAFETY: zeroed is a valid CONTEXT.
    let mut context = Aligned(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_CONTROL_AMD64 | CONTEXT_INTEGER_AMD64;
    let mut got = None;
    // SAFETY: suspends, reads and resumes a thread that is not this one;
    // nothing between suspend and resume allocates or takes a lock the
    // thread could hold.
    unsafe {
        if SuspendThread(w.handle) == u32::MAX {
            return false;
        }
        if GetThreadContext(w.handle, &mut context.0) != 0
            && let Some((high, low)) = read_stack_bounds(w.teb)
        {
            let rsp = context.0.Rsp as usize;
            let want = high.saturating_sub(rsp).min(COPY_BYTES);
            let mut read = 0usize;
            let ok = rsp >= low
                && want > 0
                && ReadProcessMemory(GetCurrentProcess(), rsp as *const c_void, copy.as_mut_ptr().cast(), want, &mut read)
                    != 0;
            got = Some(if ok { want } else { read });
        }
        ResumeThread(w.handle);
    }
    let Some(len) = got else {
        return false;
    };
    let zeros = (len + 4096).min(copy.len());
    copy[len..zeros].fill(0);
    if len == 0 {
        frames.push(context.0.Rip);
        return true;
    }
    unwind_copy(context.0, copy, len, frames);
    true
}

/// The process's modules: base, size, file name.
fn loaded_modules(process: u32) -> Vec<(usize, u32, String)> {
    let mut out = Vec::new();
    // SAFETY: a snapshot of this process's modules, closed after.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, process);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: MODULEENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<MODULEENTRY32W>() as u32;
        let mut ok = Module32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szModule.iter().position(|&c| c == 0).unwrap_or(e.szModule.len());
            out.push((e.modBaseAddr as usize, e.modBaseSize, String::from_utf16_lossy(&e.szModule[..len])));
            ok = Module32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

fn name_of(thread: HANDLE) -> String {
    let mut name = std::ptr::null_mut();
    // SAFETY: the system allocates the string (a few bytes a thread, left).
    unsafe {
        if GetThreadDescription(thread, &mut name) < 0 || name.is_null() {
            return String::new();
        }
        let len = (0..256).take_while(|&i| *name.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(name, len))
    }
}
