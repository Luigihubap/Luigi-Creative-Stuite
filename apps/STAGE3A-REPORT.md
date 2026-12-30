# Stage 3A: adapter hardening (`crates/motion-engine`)

Scope: the approved Stage 3A plan only. No UI change, no change to `third_party/effectcraft`, Graphics, Luigi Art or the
3D workspace. No new engine, Session, project model, undo system or animation system: the adapter still owns exactly one
EffectCraft `Session` (from `effectcraft_host::session()`) and drives it through `Session::execute`.

## 1. Is `Session` Send?

**Yes, and `Sync` too.** Proven by compilation (`assert_send::<Session>()` and `assert_send::<MotionEngine>()` build), no
`unsafe` anywhere (the workspace forbids it). Nothing was forced. The adapter still does **not** share the session: one
owner, `&self` / `&mut self` only, and the Motion screen keeps it on the UI thread exactly as in Stage 2. Send is a
fact for later stages (an off-thread frame service), not something this stage uses. The assertion stays in the test suite
so an EffectCraft update that adds a non-Send field fails the build.

## 2. Changes

| File | Change |
|---|---|
| `crates/motion-engine/src/lib.rs` | modified (Stage 2 code kept; additive except `revision()` semantics, below) |
| `crates/motion-engine/tests/it/main.rs` | one line: `mod contract;` |
| `crates/motion-engine/tests/it/contract.rs` | **new**, 11 tests |
| `STAGE3A-REPORT.md` | **new**, this file |

`lib.rs`, in detail:

1. **Revision (bug fix).** Stage 2 counted every successful `execute`, so a read-only query (`layer.tree`, `prop.get`,
   `command.describe`) would have thrown away the cached frame. `revision()` is now the engine's own `Session::revision`
   (committed edits, undo and redo included) + `Session::prefs_revision` + an adapter `epoch` (bumped by a finished
   background job or a purge request). It never goes down. The Motion screen's texture-cache key (`engine.revision()`)
   keeps working unchanged.
2. **Time.** New `time(comp)`, `set_time(comp, seconds)` (the engine snaps to a whole frame and clamps to the
   composition; the time actually set is returned; NaN/infinity and unknown comps are errors) and
   `render_current(comp, max_side)`. `render_cached(comp, seconds, max_side)` keeps its signature, so the unmodified UI
   still renders time 0. `render_frame` now refuses non-finite times with `MotionError::Settings`.
   Time is editor state, not an edit: it is not in undo history and does not move `revision()`.
3. **Pump.** New `pump() -> Pump`: polls `poll_jobs` and `poll_offload`, drains engine events and reports `changed`,
   `jobs_finished`, `purged`, `toasts`, `open_comp`, plus counts of `ignored` (frontend-only) and `dropped` events.
   It never renders and never runs a command. Because the Stage 2 screen does not call it, `execute()` also moves engine
   events into an adapter queue capped at `MAX_PENDING_EVENTS` (1024), so the engine's event list cannot grow without
   bound. A `PurgeCaches` event empties the adapter's frame cache immediately.
4. **Command contract.** The command ids the adapter runs are constants (`command::COMP_NEW`, `COMP_OPEN`,
   `LAYER_NEW_SOLID`, listed in `COMMANDS_USED`); `verify_commands()` checks them against the engine's registry
   (`effectcraft_engine::find_command`).

## 3. Tests

Environment: Linux x86_64 sandbox, Rust **1.100.0** (the repo's pinned toolchain, installed from conda-forge),
`--locked --offline`, `Cargo.lock` unchanged. Not Windows.

**Executed and passed**

- `cargo test -p labsgraphics-motion-engine --locked`: **21 passed, 0 failed**.
  - 10 existing Stage 2 tests (`render.rs`): run on the untouched code first (10/10), and again after the change (10/10).
  - 11 new tests (`contract.rs`): Session/adapter are Send; every adapter command exists; every parameter key the adapter
    sends is in the command's published schema (via `command.describe`); a query does not invalidate the cached frame;
    an edit does, and undo restores the pixels; time snapping, clamping and validation; setting time is not an edit;
    `render_current` follows the playhead (a layer trimmed to 1 s is visible at 0.5 s, gone at 1.5 s); pump reports a change
    once; a purge drops the cached frame; the event queue stays bounded without a pump.
- Mutation check: temporarily restoring the Stage 2 behaviour (every command moves the revision) made 2 of the new tests
  fail, then the file was restored and re-verified identical.

**Compiled / linted only**

- `cargo check` and `cargo clippy --all-targets` for `labsgraphics-motion-engine`: no warnings from the new code. Two
  warnings exist in Stage 2's own `tests/it/render.rs` (`chunks_exact`), left untouched.
- `cargo fmt --check`: none of the new code is flagged. Two places in Stage 2 code (`CompSettings::default`, one line
  in `render.rs`) are not rustfmt-clean; left untouched.

**Not run**

- The `labsgraphics-ui-egui` test suite (the crate itself was only compile-checked): see section 4.
- The Windows CI workflow (`test-motion.yml`).
- The `jobs_finished == true` path of `pump()`: it is called on every pump, but no test produces a finished background job
  (that needs footage import, a later stage).

## 4. UI crate status

**Compiled only:** `cargo check -p labsgraphics-ui-egui --lib --locked` succeeds (native, Linux). The Motion screen, which
this stage did not touch, builds unchanged against the changed adapter: it only calls `MotionEngine::new`, `create_comp`,
`select_comp`, `active_comp`, `comps`, `revision` and `render_cached`, and none of those signatures changed. The crate
reports 27 warnings (for example in `scene3d.rs`); this stage changed no `ui-egui` file and I did not triage them.

**Not run:** the `labsgraphics-ui-egui` test suite, including the Motion screen tests the CI workflow runs
(`cargo test -p labsgraphics-ui-egui --lib -- <filter> --test-threads=1`). Building that test binary on this single-core
sandbox did not fit the remaining budget, so those tests were neither compiled nor run here. The web (wasm) build was not
checked either (`motion-engine` is excluded from wasm by `xtask`).

## 5. Remaining limitations (by design, for later stages)

- The Motion screen is unchanged: it still renders time 0 on the UI thread and does not call `pump()`. Playhead, async
  frame service and live layers are Stage 3B and later.
- `Pump::open_comp` is reported, not acted on.
- Rendering is CPU only (no GPU accelerator is set by the adapter).
- Nothing was committed: the changes sit in the working tree on top of the existing uncommitted Stage 2 state. `.git`
  is untouched.
