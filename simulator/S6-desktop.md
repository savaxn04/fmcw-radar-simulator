# S6 — Desktop GUI Foundation

`radar-gui` is a Rust-native eframe/egui application around the frozen S1–S5 engine.
Software baseline: `88e08a1323505d45f00d917da35cb2fa63d432c7`; implementation branches from
`4d99581` (the subsequent commits only preserve hardware documentation). DD-017 records this
software-only change. No backend Rust source, physical model, detector defaults or hardware
decision is changed.

## Run

From the repository root with Rust 1.94 and the platform linker available:

```sh
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-gui
```

On Windows the built executable is `simulator/target/debug/radar-gui.exe` with Cargo's default
target directory. Run it directly or use Cargo. Close the window to exit. The lockfile pins
eframe/egui 0.33.3 and egui_plot 0.34.0. These compatible versions were selected deliberately;
see [eframe](https://docs.rs/eframe/0.33.3/eframe/) and
[egui_plot's egui 0.33 dependency](https://docs.rs/crate/egui_plot/0.34.0/source/Cargo.toml).
The Glow renderer draws the UI; simulation/DSP and heatmap conversion execute on the CPU.
No GPU compute or async runtime is introduced.

## Workflow and panels

1. Load a scenario, or **Load MVP preset** (frozen radar + backend `clean-single`). Loading
   restores all editable controls. Choosing a dropdown entry alone does not load it.
2. Edit carrier/bandwidth/sample rate in Hz, ramp/PRI in seconds and integer chirp count.
   Scientific notation is accepted for real values. Sample count is the integer `Fs × Tr`;
   turnaround follows the existing `PRI/2 − Tr` constraint. Backend validation is authoritative.
   Frame rate and requirement envelope retain MVP values; up slope and Hann/Hann stay fixed.
3. Add/remove targets and edit initial range, signed radial velocity (+ receding), and relative
   amplitude. New targets reuse `stationary-10m` values. Empty scenes are valid. Preset reflection
   phases are preserved, although phase is not editable in S6.
4. Enable/disable AWGN; edit sample-domain sigma and exact decimal u64 seed. Enable/disable the
   ideal quantizer; edit its 1..24-bit software depth and relative full-scale magnitude.
   Inactive noise/ADC fields inherit the existing `quantized-noisy` synthetic settings.
5. Expand **Detection / CFAR** for nominal Pfa, absolute power floor, range/Doppler training and
   guard half-widths and suppression radii. Counts are per side in bins. No visual setting
   modifies CFAR input or acceptance criteria.
6. **Run Simulation** snapshots inputs. The explicit states are Idle, Running, Completed and
   Failed. Inputs and Run are disabled while the single worker runs; window repainting remains
   responsive. Parse/configuration/target errors and backend execution errors are shown above
   the panels. Invalid text is preserved for correction, never silently clamped.
7. Inspect the three central views and the bottom validation panel. Plots support zoom/pan and
   double-click reset. The result is labelled as the last completed snapshot; later input edits
   apply only to the next run. A successful launch clears the old result while the job runs.
8. Enter a new `.json` output path and choose **Export result (schema 1)**. Relative paths use
   the launch directory; the parent must exist. Existing files are rejected, not overwritten.

All 16 scenarios come directly from `presets::mvp_suite()`: `clean-single`, `separated`,
`same-range`, `similar-velocity`, `unequal-amplitude`, `noisy`, `quantized-noisy`, `nearby`,
`low-snr`, `noise-only`, `stationary-10m`, `stationary-1000m`, `positive-velocity`,
`negative-velocity`, `positive-envelope`, `negative-envelope`. Thus stationary, moving,
multi-target, noisy, quantized and MVP use cases share backend definitions, without duplicated
scene mathematics. Scenario ID remains the source preset; exported effective configuration
records any edits. The acceptance-policy section shows the inherited fixed scenario criteria;
editing a scene/radar does not silently relax them. Association gates are updated through the
backend's `AssociationGates::one_bin` API when constructing the request.

## Architecture and ownership

```text
radar-gui
  input.rs   editable text + target buffers -> validated typed Scenario/SimulationRequest
  job.rs     one std::thread -> SimulationEngine -> owned CompletedRun over std::sync::mpsc
  report.rs  completed result -> existing RunSummary/RunReport/BatchReport -> to_json()
  plots.rs   cached presentation points + CPU heatmap from result arrays and axes
  app.rs     widgets, JobState, completed result, ViewState, reserved ValidationState
  main.rs    native window startup
      -> radar-validation high-level engine/criteria/presets/report API
          -> radar-dsp / radar-model
```

Direct model/DSP imports in the GUI reuse typed configuration constructors; there is no DSP
invocation in widgets. None of the three core crates depends on GUI libraries. No phase,
FFT, CFAR, axis, association or validation-metric algorithm is duplicated. Text buffers are
needed to retain incomplete/malformed edits; successful construction reuses backend types.

The worker owns the request snapshot and result, evaluates criteria through the backend,
constructs the existing report and cached JSON, and prepares display data. A nonblocking
receiver transfers ownership once. Worker creation errors, backend errors, unwinding panics
and channel disconnection become Failed states. Completion wakes egui; a 100 ms fallback poll
keeps status responsive. Ordinary allocation aborts cannot be recovered by catch_unwind.
Export uses a separate short-lived file worker and reports file errors in the UI.

## Visualization and validation semantics

- **Range spectrum:** selected zero-based same-slope chirp's retained one-sided linear amplitude;
  x coordinates use the existing map range axis. Markers project consolidated CPI detections
  onto that chirp's spectrum, not independent per-chirp detections. No FFT is recomputed.
- **Range–Doppler:** nearest-filtered texture of `10 log10(|coefficient|²)`, referenced to unit
  normalized coefficient power. The fixed display-only interval is −120 to +20 dB, including
  zero at the lower display floor. Color swatches show the scale. Rows are reversed for image
  display so positive/receding velocity is up; half-bin image boundaries keep pixel centers
  on the backend axes. Detection markers and nearest-cell hover values include actual linear
  power. Power/thresholds supplied to CFAR never pass through this transform.
- **Detections:** index, apparent range, velocity, range bin, shifted Doppler row, signed bin,
  linear power, raw CFAR threshold and effective threshold. Raw-hit/evaluated counts are shown.
- **Validation:** backend TP/FP/FN, optional precision/recall, mean/max matched apparent and
  geometric range errors, mean/max velocity error, acceptance result and explicit failure
  reasons. Undefined values are labelled `undefined`. Max/aggregate errors use the existing
  `batch::aggregate`, not GUI calculations. ADC clipping counts are also shown. A Completed
  simulation may have FAIL acceptance; this is distinct from an execution error.

One completed result owns the large arrays. Line/marker coordinates and heatmap pixels are
prepared once per result on the worker. Plot lines borrow cached points; the UI uploads one
texture on completion and does not clone/rebuild matrices per frame. Hover searches axes only.

## JSON compatibility

Export constructs the existing S5 `BatchReport` types for one completed run and calls its
`to_json()`. `schema_version = 1`, null undefined metrics, seed precision, effective request,
criteria and summary semantics are unchanged. Export does not rerun the engine or serialize
the currently edited inputs. Large ADC/FFT arrays remain omitted; retention flags accurately
record the GUI's retained Range FFTs. A regression compares the report against `run_batch`
after accounting for this deliberate retention difference. Engine version currently matches
the shared workspace package version.

## Verification

Verified on Windows x86_64 MSVC, Rust/rustfmt 1.94.0:

```sh
cargo fmt --all --check --manifest-path simulator/Cargo.toml
cargo build --workspace --locked --manifest-path simulator/Cargo.toml
cargo test --workspace --locked --manifest-path simulator/Cargo.toml
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-validation --bin radar-run -- suite --output target/s6-suite.json
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-gui --example native_smoke -- target/s6-smoke.json
```

64 tests pass: all 56 frozen headless tests plus 8 desktop integration tests. These cover all
scenario roundtrips, coupled configuration edits, malformed/nonfinite/out-of-envelope inputs,
scene/noise/ADC/u64 conversion, one-job ownership/error recovery, unchanged plot data and row
orientation, JSON equivalence/nulls and no-overwrite/file-error behavior. The headless suite
retains 16/16 accepted cases, TP=22, FP=4, FN=1. Existing core dependency versions are retained.

`native_smoke` opens the real native renderer, invokes the production worker, visits all three
views, writes view screenshots beside the requested new JSON file and closes. It accepts an
optional backend scenario ID after the output path. It checks lifecycle/render/export without
fragile screen-coordinate automation; it is not a pixel-perfect rendering test. Native clean
and noisy scene smoke runs and visual review of screenshots verify the basic layout. Generated
reports/screenshots remain under ignored `target/`.

## Known limitations

- S6 is single-run only: no batch GUI, cancellation, queued jobs, JSON import, persistent session,
  hardware acquisition, tracking, 3D, GPU processing, installer or packaging. Closing the app
  terminates an in-flight simulation; completed results must be exported before exiting.
- No native file dialog. Export uses exclusive creation in an existing directory. A disk-write
  failure may leave a partial new file; the UI identifies it. Files are never replaced.
- Desktop resource guards reject more than 64 targets, 8190 samples/chirp, 1024 chirps or
  2,000,000 total samples. These are allocation/texture usability budgets, not physical limits.
  Backend radar, target, window and CFAR checks still apply within these bounds.
- No editable acceptance-policy or FFT-window/slope controls yet; inherited policy is visible.
  Errors use backend text, with field context for parsing/radar/target failures.
- Full cached Range FFT curves cost additional memory. Future work may lazily cache selected
  chirps or tile/decimate larger display textures; changes must preserve backend data.
- Display floor/ceiling and color mapping are fixed. Zoom for narrow peaks; the full map includes
  all returned range bins. Thresholds and strength are relative, not calibrated watts/dBm/SNR.
- Only Windows native launch is verified; other eframe-supported desktop platforms need their
  own build/launch checks. Existing S2–S5 physical/statistical limitations and all CP11 hardware
  implementation gates remain unchanged.
