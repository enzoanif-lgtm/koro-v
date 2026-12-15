//! The koro bench (this fork's): with `LARP_KORO_BENCH` set, F8 in the world
//! runs a list of settings variants one after the other, each for a fixed
//! window, with the run's own settings between them, and says each change in
//! the log with its time. Stand still where the frame rate is what you want
//! to raise: the windows then differ by the settings alone, and the card's
//! times (`LARP_CARD_TIMES`) and the frame lines of each window say what each
//! variant costs or saves. Nothing is written to the settings file: at the
//! end (or at a second F8) every option touched goes back to what the run
//! had.
//!
//! F8 starts it (one beep); holding F8 for a second and a half stops it (two
//! beeps); a short press while it runs does nothing. Three beeps: done.
//!
//! `LARP_KORO_BENCH`: `1` for the built-in list ([`DEFAULT`]), or a list of
//! variants separated by `;`, each `name: key=value, key=value` (a value of
//! `default` gives the option back to the title or the layer).
//! `LARP_KORO_BENCH_SECONDS`: a window's length, 30 by default (10 to 120).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{Pick, QUEUED, When, state};

/// The built-in variants, between which the run's own settings come back:
/// what the CPU does a frame (a bench of the open world as a Series S found
/// the frame held by the title's submissions with the card idle 9-14 ms a
/// frame, frame generation off saving the card 5 ms and no frame). Options
/// the title takes at a frame reset, the upscaler's mode, the queues' use
/// and VRS are left out: changing them while it runs lost the card twice.
const DEFAULT: &str = "\
crowd 0: crowd_density=0%;\
traffic 0: traffic_density=0%;\
-;\
draw distance 70%: draw_scale=70%;\
draw distance 50%: draw_scale=50%;\
-;\
objects 0.25: object_detail_distance=0.25;\
small objects culled: small_cull_threshold=2;\
-;\
grass 0.25: grass_lod=0.25;\
texture upgrades 1: texture_upgrades_a_frame=1;\
-;\
fg 2x: frame_generation=2x;\
fg off: frame_generation=off;\
-";

/// A variant: its name and its changes (`-`: the run's own settings, a
/// baseline window).
struct Variant {
    name: String,
    changes: Vec<(String, String)>,
}

fn parse(text: &str) -> Vec<Variant> {
    let mut out = vec![Variant { name: "baseline".to_owned(), changes: Vec::new() }];
    for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        if part == "-" || part == "baseline" {
            out.push(Variant { name: "baseline".to_owned(), changes: Vec::new() });
            continue;
        }
        let (name, list) = part.split_once(':').unwrap_or((part, part));
        let changes: Vec<(String, String)> = list
            .split(',')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .filter(|(k, _)| !k.is_empty())
            .collect();
        out.push(Variant { name: name.trim().to_owned(), changes });
    }
    out
}

/// Gives option `key` the pick of text `value` at once, as the menu does but
/// without writing the file. Returns what it was (to give it back), or why
/// not.
fn give(key: &str, value: &str) -> Result<Pick, String> {
    let mut guard = state();
    let s = guard.as_mut().ok_or("no settings")?;
    let live = s.live;
    let o = s.opts.iter().position(|o| o.def.key == key).ok_or_else(|| format!("no option {key}"))?;
    let opt = &mut s.opts[o];
    let def = opt.def;
    let to: Pick = if value == "default" || value == "title" {
        None
    } else {
        Some(def.choices.iter().position(|c| c.text == value).ok_or_else(|| format!("{key} has no {value}"))?)
    };
    let was = opt.queued.unwrap_or(opt.running);
    match opt.when(live) {
        When::Now | When::Reset if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
        }
        When::Now | When::Reset => {
            opt.queued = Some(to);
            QUEUED.store(true, Ordering::Release);
        }
        When::Start(why) => return Err(format!("{key} takes effect at the next start ({why})")),
    }
    Ok(was)
}

/// Gives option `key` back the pick it had.
fn give_back(key: &str, pick: Pick) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let live = s.live;
    let Some(o) = s.opts.iter().position(|o| o.def.key == key) else { return };
    let opt = &mut s.opts[o];
    let def = opt.def;
    match opt.when(live) {
        When::Now | When::Reset if !def.target.in_block() => {
            opt.running = pick;
            super::ours(def.target, pick.map(|i| def.choices[i].value));
        }
        When::Now | When::Reset => {
            opt.queued = Some(pick);
            QUEUED.store(true, Ordering::Release);
        }
        When::Start(_) => {}
    }
}

fn f8_down() -> bool {
    #[cfg(windows)]
    {
        // SAFETY: a plain query of the key's state.
        unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x77) < 0 }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Waits `d`, watching F8; true when it was held for `hold` meanwhile (a
/// shorter press is let go of and ignored).
fn wait_or_f8(d: Duration, hold: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if f8_down() {
            let down = Instant::now();
            while f8_down() {
                std::thread::sleep(Duration::from_millis(30));
            }
            if down.elapsed() >= hold {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// A beep (the PC's sound), `count` times: one when the bench starts, three
/// when it ends, two when it is stopped.
fn beep(count: u32, hz: u32) {
    #[cfg(windows)]
    for _ in 0..count {
        // SAFETY: a plain call; it blocks this thread for its length.
        unsafe { windows_sys::Win32::System::Diagnostics::Debug::Beep(hz, 180) };
        std::thread::sleep(Duration::from_millis(120));
    }
    #[cfg(not(windows))]
    let _ = (count, hz);
}

/// Starts the bench's thread once, when `LARP_KORO_BENCH` is set.
pub(super) fn start() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    let Some(text) = std::env::var("LARP_KORO_BENCH").ok().filter(|t| !t.trim().is_empty() && t.trim() != "0") else {
        return;
    };
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let variants = parse(if text.trim() == "1" { DEFAULT } else { &text });
    let seconds = std::env::var("LARP_KORO_BENCH_SECONDS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(30, |s| s.clamp(10, 120));
    let _ = std::thread::Builder::new().name("koro bench".to_owned()).spawn(move || run(&variants, seconds));
}

fn run(variants: &[Variant], seconds: u64) {
    tracing::info!(
        variants = variants.len(),
        seconds,
        "koro bench: ready; stand still in the world and press F8 to start (F8 again stops)"
    );
    loop {
        // Wait for F8 while the title's settings take changes at once.
        while !(wait_or_f8(Duration::from_secs(3600), Duration::ZERO) && super::live() && !super::menu_open()) {}
        beep(1, 880);
        tracing::info!("koro bench: started, {} windows of {seconds} s", variants.len());
        let mut stopped = false;
        for (i, v) in variants.iter().enumerate() {
            let mut was: Vec<(String, Pick)> = Vec::new();
            let mut said = Vec::new();
            for (k, val) in &v.changes {
                match give(k, val) {
                    Ok(p) => {
                        was.push((k.clone(), p));
                        said.push(format!("{k}={val}"));
                    }
                    Err(e) => said.push(format!("({e})")),
                }
            }
            tracing::info!(
                "koro bench: window {}/{}: {} [{}]",
                i + 1,
                variants.len(),
                v.name,
                said.join(", ")
            );
            let pressed = wait_or_f8(Duration::from_secs(seconds), Duration::from_millis(1500));
            for (k, p) in was.into_iter().rev() {
                give_back(&k, p);
            }
            if pressed {
                stopped = true;
                break;
            }
        }
        tracing::info!(
            "koro bench: {}; every option touched has the run's value again",
            if stopped { "stopped by F8" } else { "done" }
        );
        if stopped { beep(2, 440) } else { beep(3, 660) }
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT, parse};

    #[test]
    fn the_built_in_list_parses_with_baselines_between() {
        let v = parse(DEFAULT);
        assert_eq!(v[0].name, "baseline");
        assert_eq!(v[1].name, "crowd 0");
        assert_eq!(v[1].changes, vec![("crowd_density".to_owned(), "0%".to_owned())]);
        assert!(v.iter().filter(|v| v.name == "baseline").count() >= 5);
        assert!(v.iter().all(|v| v.name == "baseline" || !v.changes.is_empty()));
    }
}
