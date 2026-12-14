# Stage 3B: background frame rendering

Scope: move frame rendering off the UI thread, schedule requests safely, avoid duplicate renders, and keep the Motion
screen responsive. No new engine, `Session`, project model or undo system; no `unsafe`. Not touched: Graphics, Luigi Art,
the 3D workspace, `third_party/effectcraft`, `Cargo.lock`, `.git`.

## How it works

- `Session` stays with its single owner (`MotionEngine`, on the UI thread). The worker thread never sees it.
- The worker runs EffectCraft's own off-thread render job, `Session::thumbnail_job`: a `Send + 'static` closure that owns
  clones of the immutable project snapshot, the footage and expression hosts and the session's layer cache (so the
  engine's cache is reused), and which stops if the project is closed. Edits replace the session's project `Arc`, so a job
  always renders the snapshot it was made from.
- Scheduling is latest wins with no duplicates: one render runs, one waits. A newer request replaces the waiting one
  (never rendered). A frame that is cached, running, waiting or known to fail is not queued again.
- `MotionEngine::request_frame` / `request_current` return at once: `Ready`, `Pending { stale }` (the previous frame of the
  *same* composition, never another one) or `Failed`. `set_frame_wake` lets the worker ask the UI for a repaint, so
  nothing polls. `pump()` also reports `frame_ready`. `render_cached` still works and shares the same one-frame cache.
- Motion screen: `backend_native::frame()` now uses `request_frame`, shows the previous texture while a new frame renders,
  and installs the repaint callback once. No drawing code changed; the screen still renders time 0.

## Changed files (all others identical to Stage 3A)

| File | Change |
|---|---|
| `crates/motion-engine/src/frames.rs` | new: worker thread, queue, 6 unit tests |
| `crates/motion-engine/src/lib.rs` | modified: `request_frame`, `request_current`, `set_frame_wake`, `render_busy`, `frame_stats`, `FrameStatus`, `FrameStats`, `Pump::frame_ready`, `MotionError::Worker` |
| `crates/motion-engine/tests/it/frames.rs` | new: 11 integration tests |
| `crates/motion-engine/tests/it/main.rs` | one line: `mod frames;` |
| `crates/ui-egui/src/panels/motion_2d/backend_native.rs` | modified: async `frame()`, `show()`, test helper `frame_settled` |
| `crates/ui-egui/src/panels/motion_2d.rs` | modified, **test module only**: one test adapted, one added |

## Tests

Linux x86_64 sandbox, Rust 1.100.0 (the repo's pinned toolchain), `--locked --offline`.

**Executed and passed**

- `cargo test -p labsgraphics-motion-engine --locked`: **38 passed, 0 failed** (6 worker unit tests, 32 integration tests;
  the 21 from Stages 2 and 3A still pass). Run again after the last formatting edit.
  - Worker: jobs run on the worker thread, not the caller's; latest wins and a replaced job never runs; a panicking job is
    reported and the worker survives; a job with nothing to render is a failure; the wake callback runs; dropping the
    worker discards a waiting job.
  - Engine: a request returns `Pending` at once; the background pixels are byte-identical to the blocking render; the same
    frame is rendered once for many requests; an edit renders again while the old frame stays visible; no stale frame
    across compositions; a burst of 59 times ends on the last one with every queued job accounted for
    (`submitted == completed + superseded`); the wake callback and `pump()` report a finished frame once; the blocking and
    background paths share one cache; bad requests fail at once and start no worker; `request_current` follows the
    playhead; dropping the engine mid-render is clean.
  - Robustness: the suites ran 40 times in a row, 3 times single-threaded, and 10 times with the one CPU core saturated by
    busy loops: no failures.
  - Mutation checks: disabling the duplicate check made 3 tests fail; removing the same-composition filter made 1 fail.
    Both were reverted and the source verified identical.
- `cargo clippy -p labsgraphics-motion-engine --all-targets`: nothing from the new code. The two `chunks_exact` warnings in
  Stage 2's `tests/it/render.rs` remain, untouched.
- `cargo fmt --check`: the new code is clean. Two Stage 2 spots (`CompSettings::default`, a line in `render.rs`) are not
  rustfmt-clean and were left untouched.

**Compiled only**

- `cargo check -p labsgraphics-ui-egui --lib` passes with the new `backend_native.rs` (native, Linux).

**Not run**

- **The Motion screen's UI tests** (`cargo test -p labsgraphics-ui-egui --lib -- motion_2d`), including the one test I adapted
  and the one I added. The test binary for that crate is large; building it on this single-core sandbox ran the disk out of
  space (about 17 GB used of a small writable quota), and I freed only regenerable scratch caches (never project files). The
  build had not finished, so those two edited tests have **not been compiled or run**, only read over. Treat them as
  unverified until `cargo test -p labsgraphics-ui-egui --lib -- motion_2d --test-threads=1` is run.
- The web (wasm) build, and the Windows CI workflow.
- The panic and project-closed paths are tested at the worker level, not through the engine.

## Limitations (for later stages)

- The screen still asks for time 0 and does not call `pump()`; playhead, playback and prefetch are Stage 3E.
- One frame is cached; there is no prefetch or multi-frame cache.
- A render that is already running is not cancelled; a newer request waits for it to finish, then runs.
- Rendering is CPU only (no accelerator is set).
- Nothing was committed; changes are in the working tree on top of the Stage 3A state.
