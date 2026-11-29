> S7 supersedes the acquisition/model limitations in this historical S5F freeze.
> `approved_s7()` implements DD-019; the Range–Doppler shape is 64×1076 and RAW/VALID
> metadata is explicit. The engine and layering remain intact. `mvp-v1` retains its
> historical outcome. See [S7 audit](../docs/checkpoints/simulator-s7-validation.md)
> and DD-S7-001 for the documented additive API/report changes.

# S5F — Headless core freeze for the thesis MVP

S1–S5 are complete and integrated into the primary project branch. The headless pipeline is
ready to serve as the backend for **S6 — Desktop GUI Foundation**. S6 is now implemented in
`radar-gui`; see [the desktop guide](S6-desktop.md). The freeze evidence below describes S5F.
This freezes the existing source-level boundary and JSON schema for the initial thesis MVP;
it is not a promise of long-term backward compatibility or a stable binary ABI beyond that MVP.

## Layer responsibilities

| Crate | Responsibility |
|---|---|
| `radar-model` | Frozen configuration, propagation/scene generation, seeded noise, synthetic real ADC and ideal quantization |
| `radar-dsp` | Complex Range FFT, same-slope Doppler FFT, power-domain CA-CFAR and detection consolidation |
| `radar-validation` | Single-run engine, typed scenarios, association, criteria, batch metrics, JSON reports and thin CLI |

`radar-gui` consumes these libraries; none of the three core crates may depend on GUI.
The GUI must not reproduce phase generation, range/velocity mapping, FFT normalization, CFAR,
association or metric calculations. The current engine is synchronous; a GUI can choose a worker
thread for responsiveness without moving mathematical logic out of the core.

## GUI-facing contract

| GUI operation | Existing public API / result |
|---|---|
| Construct/edit a run | `engine::SimulationRequest`: radar, scene, acquisition/noise seed, slope, windows, detector, truth/gates and retention options |
| Use a preset | `presets::mvp_suite()` / `built_in_scenario(id)` return typed `batch::Scenario` values |
| Run one simulation | `SimulationEngine.run(&request)` returns `Result<SimulationResult, ModelError>` |
| Inspect samples/Range FFT | Set `outputs.retain_adc_samples` / `retain_range_ffts` before execution; inspect optional `adc_capture` / `range_ffts` |
| Inspect Range-Doppler data | `SimulationResult.range_doppler`: complex coefficients and physical axes, 64 × 1251 for the frozen preset |
| Inspect CFAR/detections | `SimulationResult.detection`: raw hit powers/thresholds/counts and consolidated physical detections |
| Inspect validation | Optional `SimulationResult.metrics`; `ValidationCriteria.evaluate()` returns explicit acceptance/failure reasons |
| Run a batch | `batch::run_batch(id, &[Scenario])` returns ordered summaries and aggregate metrics; `Scenario::with_noise_seed()` supplies explicit reseeding |
| Export/use JSON | `BatchReport::to_json()`, including a one-scenario batch; CLI `radar-run` supports equivalent single/suite/seed runs |

JSON **`schema_version = 1`** is the initial MVP interchange schema. It records effective
configuration, seeds, detections, criteria and metrics; undefined metrics are null. Sample/FFT
arrays remain available in memory and are intentionally absent from compact JSON. Scenario JSON
import is not implemented. Detailed field semantics, units and examples remain in
[S5-engine.md](S5-engine.md). Changes to this MVP boundary/schema require an explicit documented
decision; this freeze does not expand its compatibility promise beyond the thesis MVP.

## Preserved validation status

The deterministic `mvp-v1` suite has **16/16 criteria passed**, TP=22, FP=4, FN=1; precision
84.6154% and recall 95.6522%. The expected low-SNR miss and allowed false positives remain
visible in those totals. All **56 tests** pass after integration, including S1–S5 regressions.

Additional S5 batches each used eight explicit seeds (1396965376..1396965383):

- Noisy two-target batch: TP=16, FP=16, FN=0; four criteria passes and four failures.
- Noise-only batch: FP=16; four criteria passes and four failures; recall is undefined.

These are the preserved S5 results, not new statistical performance claims. Seed-dependent FP
variability is expected evidence to retain. Nominal CA-CFAR Pfa is a configuration parameter,
**not experimentally calibrated radar Pfa**. Deterministic recall is not proven Pd. These known
validation limitations do **not** block GUI development, and S5F does not tune any CFAR parameter.

## Bounded review and integration evidence

Before integration, main was `9a91a31a71e27c2053ccf817da72dc1c69cce7be`. The common ancestor
was S3 `7d1fbd5c8eaaf8ea4713529ff98b2e18579bc386`; S1 and S2 were already ancestors of main.
Only S4 `4ee1ffd8d4112e1140115b872c9d99b08b8e3d3a` and S5
`5964f124075cfdee0bcbe1f8cdd98e2eb354e7bd` were missing. A non-fast-forward merge preserves
both original simulator commits and the two parallel hardware documentation commits.

The decision-log append conflict was resolved by retaining hardware DD-013 and simulator
DD-014/DD-015. DD-012, the superseded status of DD-008, the hardware progress history, approved
component selections and Checkpoint 11 gates remain unchanged. Simulator decisions are
S1=DD-009, S2=DD-010, S3=DD-011, S4=DD-014, S5=DD-015; this freeze is DD-016.

The review covered the engine/request/result path, retained complex FFT data, same-slope/sign
conventions, configurable criteria, aggregation/error paths, JSON/CLI boundary and dependency
graph. No integration or correctness issue requiring Rust/API changes was found. Source, tests,
manifests and lockfile are the S5 versions; S5F adds only integration/freeze documentation.
No immutable bachelor material or hardware design file is changed.

Verified in the integrated primary checkout with Rust 1.94.0 on Windows x86_64 MSVC:

```sh
cargo fmt --all --check --manifest-path simulator/Cargo.toml
cargo build --workspace --locked --manifest-path simulator/Cargo.toml
cargo test --workspace --locked --manifest-path simulator/Cargo.toml
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-validation --bin radar-run -- suite --output target/s5f-suite.json
```

The exported JSON is parsed and checked for schema 1, 16 completed/passed runs, the established
TP/FP/FN totals, map dimensions and recorded configuration. Dependency inspection confirms no GUI
dependency. Build reports live under ignored `target/`, not as committed generated datasets.

## Remaining work that does not block S6

Hardware-calibrated RF/link budget, realistic hardware ADC behavior, statistical Pd/Pfa
characterization, finite-ramp/reversal fidelity and advanced clutter/multipath are later model
improvements. They are explicitly **not blockers for beginning the GUI**. Existing nominal
carrier, range–Doppler coupling, window-resolution and CFAR masking/suppression limitations
remain documented in S2–S5. Hardware implementation continues separately under DD-012/DD-013
and Checkpoint 11; this software freeze does not reopen those approved architecture decisions
or relax Altium/PCB gates.
