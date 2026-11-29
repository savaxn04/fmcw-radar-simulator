# S5 — Headless validation engine and stable API boundary

Continues S4 commit `4ee1ffd8d4112e1140115b872c9d99b08b8e3d3a` in the existing
`codex/fmcw-s4-detection` worktree/branch. No merge or cherry-pick occurred during S5.
S5F subsequently integrates this work into main; see the current [headless MVP contract](HEADLESS-CONTRACT.md).
DD-015 records the architecture. Frozen waveform, propagation, velocity sign, noise/quantizer
algorithms, FFT normalization and S4 CFAR/floor/suppression settings are unchanged.

## Public boundary and layering

```text
future radar-gui / radar-run CLI
    -> radar-validation::{engine, presets, batch, criteria}
        -> existing scene/detection validation
        -> radar-dsp (Range/Doppler FFT, CFAR, detections)
        -> radar-model (configuration, scene, waveform, noise, ADC)
```

No core crate depends on a GUI. The GUI may edit typed requests, call the synchronous engine
from its chosen worker, receive complex arrays and detections, and display library-computed
metrics/failure reasons. It must not duplicate phase, axis, CFAR, matching or metric calculations.
No worker framework, cancellation, plotting or GUI code is introduced here.

`radar-validation::engine` defines:

- `SimulationRequest`: radar configuration, scene/target amplitudes/phases, acquisition (noise
  standard deviation and seed, ADC mode), slope, separate FFT windows, detector configuration,
  optional truth, association gates, and output retention choices. FFT lengths/timing follow the
  supplied radar configuration; no separate inconsistent transform length is introduced.
- `SimulationEngine::run(&request) -> Result<SimulationResult, ModelError>`: the complete existing
  synthesis → ADC → Range FFT → Doppler FFT → CFAR → consolidation → optional association pipeline.
- `SimulationResult`: effective request, ADC metadata, optional `SceneCapture` (real samples,
  integer codes, timestamps), optional complex `RangeFftCpi`, always-retained complex
  `RangeDopplerMap`, raw CFAR hits/thresholds/counts, consolidated detections, and optional metrics.
- `OutputSelection`: ADC capture and Range FFT retention default to false. They control returned
  data only, not calculations. The frozen map remains 64 Doppler rows × 1251 positive range bins.
- `AdcMetadata`: chirp/sample counts, Fs/TPRI, clipped count, peak input magnitude and whether
  quantized codes were generated. Generated codes are accessible only when ADC retention is on.

`GroundTruth::Scene` derives predicted apparent/geometric range at the FFT window centroids
using existing S4 conventions. `GroundTruth::Explicit` accepts typed `TargetTruth` in those same
units/epoch/conventions. `None` runs the detector without metrics. The detector never receives
truth; association is a later stage. S4's gates remain distinct from validation error limits.

Example library use (inside a function returning `Result`):

```rust
use radar_validation::{engine::SimulationEngine, presets::built_in_scenario};

let mut scenario = built_in_scenario("noisy")?;
scenario.request.outputs.retain_adc_samples = true;
scenario.request.outputs.retain_range_ffts = true;
let result = SimulationEngine.run(&scenario.request)?;
let complex_map = &result.range_doppler;
let detections = &result.detection.detections;
let decision = scenario.criteria.evaluate(result.metrics.as_ref())?;
```

The public facade is the intended maintained source-level boundary; the crate is still version
0.1.0, not a binary ABI promise. JSON reports have a separate explicit `schema_version = 1`.

## Scenarios, batches and criteria

`batch::Scenario` contains an identifier, complete typed request and `ValidationCriteria`.
`presets::mvp_suite()` supplies the named **mvp-v1** suite. S4 scenario constructors are reused,
not rewritten. Original S1–S4 regression tests remain intact.

`Scenario::with_noise_seed(u64)` clones a scenario with a replaced seed and unchanged sigma.
It rejects noiseless scenarios instead of silently ignoring a requested seed. Repeating a
scenario identifier is allowed in batches; `run_index` and recorded `noise_seed` identify runs.

```rust
use radar_validation::{batch::run_batch, presets::built_in_scenario};

let base = built_in_scenario("noisy")?;
let scenarios = [1396965376, 1396965377].into_iter()
    .map(|seed| base.with_noise_seed(seed))
    .collect::<Result<Vec<_>, _>>()?;
let report = run_batch("two-seed-example", &scenarios)?;
let json = report.to_json()?;
```

Batches run sequentially in caller order. They disable retained ADC/Range FFT outputs and record
that effective selection. One full simulation is alive at a time; summaries, detections and
per-target errors remain in the report. Empty batches/empty batch IDs are rejected. Invalid
scenario configurations produce an `execution_failed` record and do not stop later scenarios.
Invalid inputs have no effective configuration; reports preserve ID/seed/error instead of turning
invalid float configuration values into misleading JSON nulls.

Criteria are independent of both DSP and association. Every field is optional (`None` disables
that check): maximum absolute **apparent** range error in metres, maximum absolute velocity error
in m/s, allowed FP, allowed missed targets, minimum precision, and minimum recall. Bounds are
inclusive. Negative/nonfinite error bounds and probabilities outside [0,1] are rejected.

Failure reasons are typed values: `missing_ground_truth`, `undefined_metric`, `above_maximum`,
`below_minimum`, and `count_exceeded`. Limit failures include metric name, measured value and
bound. A requested error check with no matched targets fails as undefined; a requested precision
or recall minimum with a zero denominator also fails as undefined. Missing truth cannot pass a
batch validation silently, even when all criteria are disabled. It remains a valid unscored
single simulation via `SimulationEngine`.

## Metrics and aggregation

Per-run metrics reuse S4 TP/FP/FN, optional precision/recall, per-match signed apparent/geometric
range and velocity errors, and mean absolute errors. Reports also retain detection count, all
consolidated detections, raw CFAR hit count, training count, threshold multiplier and evaluated
CUT count. Single-run results retain each raw hit; summaries omit the potentially long raw-hit list.

Aggregate precision = sum(TP)/(sum(TP)+sum(FP)); recall = sum(TP)/(sum(TP)+sum(FN)). These are
micro-averages, not averages of per-frame percentages. Error means weight individual matched
targets, not frame means. Maxima are absolute per-match errors. Apparent and geometric range
errors are reported separately; no coupling compensation is added. No matches means null errors.
An incremental mean avoids unnecessary large error sums.

Aggregate counters distinguish all runs, completed runs, execution errors, runs with metrics,
passed criteria and failed runs. Failed runs include execution errors and completed runs that
fail criteria. Detection totals/errors include every completed run with truth, whether its criteria
pass or fail. Execution errors and runs without truth contribute no invented TP/FP/FN; their
counts stay visible. An error can therefore never disappear behind an apparently good precision.
All reported recall is deterministic empirical recall, not statistically established Pd.

## JSON export

Uses [Serde derives](https://serde.rs/derive.html) and
[serde_json](https://docs.rs/serde_json/1.0.151/serde_json/) with versions/checksums in `Cargo.lock`.
Serialize derives on existing configuration/scene/metric data do not change their constructors
or algorithms. Only `radar-validation` depends on the JSON format; the lower crates expose the
format-independent Serialize trait.

`BatchReport::to_json()` emits pretty JSON in struct/array order, with:

- `schema_version`, `engine_version`, `batch_id`;
- ordered `runs`: run index, scenario ID, explicit seed or null, and tagged outcome;
- completed outcomes: full effective request, criteria, summary, validation decision/reasons;
- execution-error outcomes: error text, without pretending execution/configuration succeeded;
- `aggregate`: counts, optional ratios, match count, mean/max absolute errors.

The full request records the nominal carrier, all radar values, targets and phases, windows,
CFAR and suppression/floor configuration. Fields ending `_m`, `_m_s`, `_hz`, `_s` use SI units.
`amplitude`, noise `standard_deviation`, quantizer `full_scale`/derived `step`, and ADC
`peak_input_magnitude` use the S3 relative IF amplitude units. Detection power/thresholds use
squared normalized complex coefficient units. Ratios are linear fractions, never percentages.
Seeds are JSON unsigned integer literals; consumers must preserve u64 precision (a JavaScript
double cannot exactly represent every possible u64). Current built-in seeds are below 2^53.

Undefined metrics use JSON null. No NaN/Infinity is a valid result metric. The optional
power/training-mean ratio is deliberately omitted from JSON; both finite powers remain available
and the Rust detection still exposes the ratio. No large ADC/FFT arrays or wall-clock values are
serialized. Compact export is distinct from the richer in-memory result. Scenario/request types
also implement Serialize, but **JSON scenario loading is deferred**: parsing must preserve validated
private amplitude/noise/quantizer construction rather than bypassing it with blind Deserialize.

Small excerpt from the measured suite report (other fields and per-run records omitted):

```json
{
  "schema_version": 1,
  "engine_version": "0.1.0",
  "batch_id": "mvp-v1",
  "aggregate": {
    "run_count": 16,
    "passed_runs": 16,
    "failed_runs": 0,
    "true_positives": 22,
    "false_positives": 4,
    "false_negatives": 1,
    "precision": 0.8461538461538461,
    "recall": 0.9565217391304348,
    "mean_absolute_range_error_m": 0.28190730953169907,
    "max_absolute_range_error_m": 0.4853449327899284,
    "mean_absolute_velocity_error_m_s": 0.18228540150087813,
    "max_absolute_velocity_error_m_s": 0.3560245289684403
  }
}
```

## CLI and deterministic suite

Run from the simulator worktree root:

```sh
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-validation --bin radar-run -- list
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-validation --bin radar-run -- scenario noisy --output single.json
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-validation --bin radar-run -- suite --output suite.json
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-validation --bin radar-run -- seeds noisy --seeds 1396965376,1396965377 --output batch.json
```

Without `--output`, JSON goes to stdout. The short summary/errors go to stderr. Output files are
replaced explicitly; parent directories must exist. Seed lists are decimal u64 values with a
CLI bound of 64 runs (a usability limit, not a radar parameter). Library callers supply their own
finite list. Exit 0 means all criteria passed; exit 2 means a complete report contains failures;
exit 1 means a usage, batch setup or export error. The historical `radar-validation` runner remains
the default executable; S4's example remains available. CLI code contains no DSP or metric logic.

The 16-case suite contains the ten S4 cases: clean-single, separated/opposite velocities,
same-range, similar-velocity, unequal-amplitude, noisy, quantized-noisy, nearby, low-snr and
noise-only. It adds stationary 10 m and 1000 m, isolated ±13.4 m/s, and ±25 m/s envelope cases.
It uses the current physical scene model for all cases; historical S1 tone regressions remain
separate. All suite requests use up ramps and Hann/Hann; earlier tests still cover both slopes.

Clean cases require zero FP/FN, precision/recall 1, and one-bin maximum errors. Noisy/quantized
cases allow one FP and require precision ≥2/3, recall 1. The low-SNR case allows one FP and one
miss, with precision/recall ≥1/2. Noise-only allows one FP, with precision/recall and error checks
disabled because there is no true target to recover. These are explicit **fixed-scenario acceptance
criteria**, not statistical confidence bounds. Noise seed is 0x5eed2026 for the original S4 cases.

## Measured verification

Rust 1.94.0, Windows x86_64 MSVC; unmodified S4 detector. The 16-case suite has 16 passes,
TP=22, FP=4, FN=1; precision 84.6154%, recall 95.6522%. Matched apparent-range MAE/max are
0.281907/0.485345 m; velocity MAE/max are 0.182285/0.356025 m/s. Geometric-range MAE/max
are 0.310910/0.564780 m, including uncorrected coupling and bin error.

Additional bounded batches use seeds **1396965376..1396965383 inclusive** (0x53440000..07),
with all S4 settings and original acceptance criteria retained:

| Batch | Completed | Passed / failed criteria | TP / FP / FN | Precision | Recall |
|---|---:|---:|---:|---:|---:|
| Noisy two-target | 8 | 4 / 4 | 16 / 16 / 0 | 0.5 | 1 |
| Noise-only | 8 | 4 / 4 | 0 / 16 / 0 | 0 | undefined |

Each batch has per-seed consolidated FP counts **[2, 1, 5, 1, 1, 2, 1, 3]**. Four frames exceed
the one-FP bound; the noisy case additionally falls below precision 2/3. Both CLI commands return
2 after writing complete reports. These are measured validation failures, not engine crashes.
No CFAR threshold or criterion was relaxed to make the reseeded experiment pass. Noisy-batch
apparent-range MAE/max are 0.234940/0.284842 m; velocity MAE/max are 0.226549/0.291695 m/s.
The original S4 eight-seed Hann noise-only result (16 consolidated detections) is preserved.

56 tests pass: all 47 existing S1–S4 tests plus 9 S5 integration tests. New coverage includes
single-run equivalence and exact repeatability including samples/complex arrays, retention,
optional/explicit truth, the full suite and JSON semantics, failed-run continuation, undefined
metrics, every criterion/boundary, match-weighted aggregation, seed batches and CLI success/error/
failure exports. Formatting and workspace build pass. No GUI dependency was introduced.

## Reproducibility and remaining limits

Same request/seed, ordered scene and locked build/platform reproduce samples, maps, detections,
metrics and ordered JSON reports. No wall-clock timestamp or runtime duration is included in
deterministic results; callers may measure duration externally. Cross-platform bitwise agreement
of floating-point transcendentals/FFTs is not promised. Pin code, toolchain and lockfile when
comparing reports. Global RNG state and nondeterministic parallel reductions are absent.

S5 adds orchestration and reporting, not physical fidelity or detector performance. S2–S4 limits
remain: finite-ramp continuation, nominal carrier, no RF link budget/hardware ADC or timing,
range–Doppler coupling, window correlations, CA training-target masking and suppression merging.
Sequential in-memory batches retain summaries proportional to run/detection count; there is no
streaming exporter, cancellation, GPU optimization, hardware capture, tracking, GUI or plotting.
General detection-resolution/Pd/Pfa calibration and scenario JSON import remain future work.
