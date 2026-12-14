# enzo/perf-amd: LarpCity AMD + VODKA's CPU optimisations

Personal performance fork of **LarpCity `release/amd-v1.3.1`** (base commit `2554c23`,
the `v1.3.1-amd-rc.4` source) for a Radeon laptop (ROG Zephyrus G14 2022, Ryzen 9 6900HS,
8 GB VRAM, 16 GB RAM). GPL-3.0-or-later, like LarpCity and VODKA. Contains no game files.

Credits: LarpCity (gamingwithhomie and contributors), VODKA (skuza-oss), GIMZZY (`sendprep`,
`placeline`), DILIH.

## What is in it

| Change | Where | Switch | Status |
|---|---|---|---|
| Fat LTO, 1 codegen unit, `target-cpu=znver3` | `scripts/build-optimized.ps1` | build time | done, no code change |
| PGO (profile-guided optimisation) | `scripts/build-optimized.ps1 -Pgo Instrument/Use` | build time | done, see caveat below |
| Cloud build without local setup | `.github/workflows/build-optimized.yml` | Actions tab | done |
| `PREFER_FAST_TRACE` on ray-tracing top levels (VODKA `LARP_RT_FAST_TRACE`) | `crates/larp-gpu/src/rt.rs` (`fast_trace_flags`, used by `host_inputs`) | `LARP_RT_FAST_TRACE` = unset (TLAS) / `all` / `0` | done, not yet tested on Radeon |
| Submission split (`sendprep`, `LARP_SEND_AS_PREPARED`) | `crates/larp-gpu/src/host/sendprep.rs`, `host.rs` (`execute_late_group`, `submit`), `queue.rs`, `list.rs` | `LARP_SEND_AS_PREPARED` = unset (on) / `0` / `report` | ported, needs compile + play test |
| Spilled-buffer promotion (`placeline`, `LARP_PLACE_MOVE`) | `crates/larp-gpu/src/cardmem/placeline.rs`, `shadow.rs`, `cardmem.rs`, `askwhy.rs`, `host.rs` | `LARP_PLACE_MOVE` = unset (on) / `0` | ported, needs compile + play test |

Porting notes: `sendprep` and `placeline` were first left out, then ported with the plan below. They: they change how GPU submissions and title-memory
copies are synchronised in files that differ by thousands of lines between the two forks, and
they could not be compiled where this branch was written. They are to be ported with a
compile/test loop (GitHub Actions build of this branch + play test), one at a time.

## Building

Option A, no local setup: push this branch to your GitHub fork, open **Actions ->
Optimized AMD build (fat LTO) -> Run workflow**, download the `larp.exe` artifact.

Option B, local (needed for PGO): Rust via rustup (the repo pins its toolchain), Visual Studio
Build Tools with the C++ workload and a Windows 11 SDK (for `dxc.exe`), then:

```powershell
.\scripts\build-optimized.ps1                     # LTO + znver3
.\scripts\build-optimized.ps1 -Pgo Instrument     # then play, quit from the game menu
.\scripts\build-optimized.ps1 -Pgo Use            # final build
```

PGO caveat: the profile is written when the process exits normally. If no `.profraw` appears
in `target\pgo-data` after quitting, the game's exit path skips it; use the LTO build.

## Installing

1. Install the official **LarpCity v1.3.1-amd-rc.4** FULL zip as usual (same source as this branch).
2. Back up `Larp\bin\larp.exe`, copy the built `larp.exe` over it.
3. Launch with `series-s.cmd`. The title bar shows `LarpCity dev` for a self-built exe.

To go back: restore the backup. To turn the ray-tracing change off: `LARP_RT_FAST_TRACE=0`
in `Larp\bin\launch.ps1`.

## Measuring (do this, or the fork is guesswork)

Same save, same spot downtown, same settings, 60 s, stock exe vs this exe, 3 runs each.
Compare median fps and 1% low (F9 capture), and `play.log`. Change one thing at a time.

## Porting plan for the two missing items

### `placeline` (`LARP_PLACE_MOVE`): first, it targets VRAM spill

VODKA files: `crates/larp-gpu/src/cardmem/placeline.rs` (152 lines), `shadow.rs::place_move`,
hooks in `shadow.rs` (`Shadow.place: Mark`, `place.asked/wrote/spilled/promoted`, 7 sites),
`cardmem.rs::placement_room`, `lib.rs::enabled_by_default`, and `placeline::mover()` at the
start of `Host::submit` under the submission lock.
Already present in LarpCity: `cardmem::may_place`, `Host::card_mapped_buffer_as`,
`host::flights_write`, `Shadow::writes_pending`, `WINDOW_MAPPED_MOST`, `GPUUploadHeapSupported`.
To adapt: `window_mirror`/`mirrored` need a `card_only` argument; the buffer table's entry type.
Needs GPU upload heaps (Resizable BAR / Smart Access Memory enabled in the BIOS and driver),
otherwise it stays inactive.

### `sendprep` (`LARP_SEND_AS_PREPARED`)

VODKA file: `crates/larp-gpu/src/host/sendprep.rs` (756 lines), called from
`queue.rs::submit_cut` before `execute_late`.
Needs in LarpCity's `host.rs`: `Host.submitted` lock that can be taken by the caller and
handed back (`execute_late_group` = LarpCity's `execute_late` with
`submitted: Option<MutexGuard>` in and out); `Host::submit` taking and returning that guard;
`list::has_setup_sync`; hooks `sendprep::begin/prepared/blocked/sent` in `Host::submit`;
`summary()` rewritten against LarpCity's own `Step` enum (VODKA has `Step::GpuWrite`, LarpCity
does not). Start with `LARP_SEND_AS_PREPARED=report` (plans and times cuts, changes nothing)
before `live`. The log line's `order_violations` and `sent_with_unsent_dependency` must stay 0.

## Long sessions: fps falling with play time (2026-12-14)

A 12-minute Series S run (play.log.err, session watch lines) showed no leak: host copies of title
memory stayed at about 6,000 alive and 788 MB, objects waiting rose and fell. What drifted:

- free space trapped in the layer's heaps on the card: 621 MB at minute 1, 1,332 MB at minute 12
  (streamed textures' heaps 290 → 716, placed-buffer heaps 331 → 616); the card reached its
  budget (7,018 of 7,017 MB) at minute 10, and the PC's memory shared with the card went
  825 → 996 MB;
- the process's private memory in RAM fell 7.2 → 5.6 GB while its commit held at about
  17.5–18 GB (system commit 29.6 of 36 GB on 16 GB of RAM): Windows trimmed the game;
- preparing a submission went from 1.1 µs a draw to 2–3.4 µs, the card from 93% busy to 80%.

Changes:
- `texheap`: heaps of 32 MB instead of 64 (`LARP_TEXHEAP_BLOCK_MB` 16/32/64).
- `heaps`: placed-buffer heaps of 64 MB instead of 128 (`LARP_BUFFER_HEAP_MB` 64/128).
- `wsfloor`: a soft minimum working set, two fifths of the RAM within 2–8 GB
  (`LARP_WORKING_SET_MB`, 0 = none), so Windows trims other programs first.
- session watch: the process's private memory in RAM and the streamed textures' heap count.

To check: the same 20-minute session; compare `free in the layer's heaps on the card`,
`the process's private memory in RAM`, and fps by minute against the run above.

## From VODKA 0.7.1–0.7.3 (2026-12-14)

- BCPack decoding through fast-bcpack 0.2.0 (vodka#470): 3.4–4× faster than the layer's decoder
  here (BC7 65,536 blocks ×20: 1.10 s → 0.33 s; BC1 0.29 → 0.07 s; BC5 0.56 → 0.15 s, release, no
  target-cpu). The layer's decoder stays in `bcpack/bcpack.rs` as the store identity and the tests'
  oracle; real GDK blocks decode byte for byte the same. The two only differ on malformed or
  short synthetic streams (which one refuses).
- Not ported, with why: promoted bindings and CPU scheduling (VODKA's own thin-list translator and
  shader translator, NVIDIA-tuned, shader cache rebuild); LarpCity PR #5691 heap compaction and
  streaming pressure (large, texture relocation; worth a separate try against the long-session
  numbers); arena keep (LarpCity has no arena keep, it would add RAM); RDNA shader fixes (shader
  translator, full cache rebuild, for symptoms not seen here); DLSS 5 (NVIDIA only).

## Second long run (90 min, 2026-12-15) and ray tracing's own heaps

With 32 MB texture heaps and 64 MB buffer heaps the card stayed under budget for 64 minutes
(was 10). The working-set floor did not hold (private RAM 8.2 → 4.5 GB by minute 9, system commit
27 GB on 16 GB). At minute 65 a scripted police chase took ray tracing from ~400 MB to 1.0–1.3 GB;
after it, ray tracing fell back to ~500 MB but the card stayed 500–800 MB past budget to the end
with 1.3–1.8 GB free in the layer's heaps, and fps went 11–17 with the card waiting.

Change: ray tracing's reserved-buffer tiles (structures, positions) come from heaps of their own
(`heaps::Kind::CardRt`; `LARP_RT_OWN_HEAPS=0` for the shared heaps), so a burst's tiles lie
together and their heaps empty when it ends.
