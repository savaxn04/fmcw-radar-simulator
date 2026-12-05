# Simulator 0.1.1 — bounded extraction correction, 5 December 2026

Source baseline: `c108789908bdae7fef9ed7405612742bb3a1259c`, branch
`work/simulator-s7`. No hardware, acquisition, scene, seed, truth, acceptance
criterion, FFT, CFAR alpha or minimum-power change. Historical S7 evidence stays
byte-identical. The original 13/20 acceptance remains the result of version 0.1.0.

## Algorithm and decision

**Problem.** Greedy NMS with radius two suppresses one of two adjacent targets
despite both passing CFAR. Simply reducing/disabling NMS can count the same
window main lobe or interference lobes more than once.

**Options.** Retain the known limitation; reduce NMS radius; or verify a local
two-component spectral model. The last option was selected conservatively.
The original NMS path remains the fallback and the power-only integration path.

**Derivation.** For the normalized complex finite Fourier sum,
`D_N(x)=exp(j*pi*x*(N-1)/N)*sin(pi*x)/(N*sin(pi*x/N))`, with removable limits,
the periodic-Hann response is `H_N(x)=D_N(x)-[D_N(x-1)+D_N(x+1)]/2`.
The local two-dimensional template is `H_N(r-k)*H_M(d-l)`. Down-ramp processing
conjugates the range factor, matching the existing positive-beat convention.
Actual VALID FFT length is retained explicitly, including odd-length transforms.
The expression is checked against an independent direct DFT, not a second copy
of its closed form.

`radar-dsp/src/deblend.rs` receives only the complex map, original CFAR hits and
detector settings. For each NMS seed it considers at most 25 existing CFAR cells
within two bins and an 81-cell patch. Two complex amplitudes are solved by a
2-by-2 Hermitian least-squares system. A bounded local frequency fit (±0.49 bin
per coordinate) accommodates small off-grid offsets, including range/Doppler
coupling; output detections still use the original CFAR bin centers and powers.
A separately optimized continuous single-tone fit guards against splitting one
off-grid target. Candidate components must individually exceed the existing
CFAR threshold/floor in fitted amplitude-squared units; their original cells
must also have passed CFAR. Nearly singular fits are rejected.

Acceptance requires at least 99.9% explained patch energy and at least 100-fold
residual reduction versus the single-tone model (with a relative numerical
margin). These are conservative engineering model-quality gates, **not Pfa
calibration or a proof of two-target identifiability**. A 5% on-grid residual
prefilter bounds the search. Interference-related NMS peaks in the verified
pair's local support are consolidated, so a successful split does not leave
duplicate outer lobes. Rectangular windows, power-only maps and unverified fits
retain the original detector. No recursive super-resolution or tracking is added.
An existing additional NMS detection is never removed when its post-fit residual
still exceeds its original threshold; this protects significant weak third targets
that a relative total-energy gate alone could overlook.

**Consequences.** The fixed suite improves to 15/20, TP26/FP10/FN2, zero execution
errors. Both adjacent-bin cases become 2/0/0; the other 18 keep their detections.
This is a limited recovery of close targets with strongly supported local shape,
not a guarantee at arbitrary phases, off-grid separations, clutter or low SNR.
Nonseparable migration, acceleration, three-plus unresolved components and model
mismatch can still prevent splitting. Work is entirely in the headless core;
GUI single/batch and CLI share it. Four-replay integration is unchanged and must
not be described as four consecutive frames.

## Reproducible evidence and remaining failures

New evidence is in `simulator/experiments/extraction-2026-12-05/`:
`s7.json`, `mvp.json`, `paired-audit.json`, `before-after-20.csv`,
`verification.json`, the original verification receipt and three SVG/PNG figure pairs. Public CI records the standalone build/tests.
`analyze.py` asserts identical requests, seeds and criteria; verifies paired old
NMS detections against historical JSON and new detections against the CLI; and
hash-checks historical data/figures against the baseline Git revision.

The bounded controls use independent ranges, phases and seeds: eight off-grid
or on-grid singles, sixteen adjacent pairs (four phases × two axes × Up/Down),
three weak/strong pairs, one three-target regression, and 24 noisy runs (eight paired seeds × three amplitudes).
Two additional physical wrap scenes are preserved as expected input rejections:
they exceed the unchanged ±25 m/s scene envelope. Circular Doppler extraction is
instead tested using an independent direct-DFT map, without relaxing the contract.
These controls are a regression check, not a statistically powered Pd/Pfa study.
The 52 executed controls give TP37/FP33/FN28 before and TP56/FP33/FN9 after.
All 24 noise-control metrics are unchanged. The three-target case stays2/0/1:
its separately detected third target is retained, and the unresolved cluster falls
back rather than claiming a three-component solution. Two rejected physical wrap
inputs are separate from these totals.

The paired release measurement for the original20 scenes is2.5233s before and
3.8659s after (about53% extra time); extraction alone is0.8982s versus2.2408s.
This includes identical synthetic acquisition/FFT time in both totals, on this
Windows host under ordinary concurrent work. It is not an embedded or hard-real-time
benchmark. The native GUI worker remains asynchronous.

| Remaining strict failure | Evidence and interpretation | Specific possible follow-up |
|---|---|---|
| `s7-noisy` | Both targets found; FP2 exceeds allowed1, precision0.5 below2/3. Historical target-removed control preserves both FP cells. | Calibrate the complete windowed detector's false-alarm/recall tradeoff on independent noise/target ensembles. |
| `s7-quantized-noisy` | Same FP cells and criterion violations; zero clipped samples. This failure is not attributable to clipping. | Same detector calibration; separately characterize quantization spurs if an ADC-performance claim is needed. |
| `s7-low-snr` | Strong target found; weak A=0.0001 versus sigma0.2 has input SNR−69.03 dB and no nearby CFAR hit. One FN is allowed; actual strict failures include FP2 and precision1/3. | More measurement SNR/integration or a separately evaluated detector, with false-alarm cost quantified. Peak splitting cannot recover a subthreshold component reliably. |
| `s7-noise-only` | Two observed false detections, allowed1; no implementation error demonstrated. | Measure empirical cell and consolidated false-alarm rates with uncertainty, accounting for dependence. |
| `s7-near-threshold` | At sample SNR−35 dB, nearest-cell power0.326223 is below threshold0.461707; no target-neighborhood hit, plus two FP. Clean-case criteria require zero misses/FP. | A Pd-versus-SNR study and calibrated threshold tradeoff; additional independent measurements if the performance requirement demands it. |

CA-CFAR is unchanged: rectangular 2D ring, guards2+2, training4+4 per side,
144 training cells; range edges omitted, Doppler circular. Nominal single-look
`alpha=N*(Pfa^(-1/N)-1)`, Pfa=1e-5, assumes IID exponential CUT/training power.
Hann coefficients and neighboring training cells are correlated, so the nominal
Pfa is not an achieved rate. Two observed noise hits are statistically possible;
this small suite cannot distinguish exact calibration bias from sampling variation.
The same seed produces the same two noise cells in four scenes; the aggregate
FP10 therefore is not ten independent false-alarm observations. Raising alpha to
pass those seeds would also reduce weak-target Pd and is not an accepted fix.
No additional threshold-arithmetic defect was established in this bounded review.

## Reproduction

From `simulator/`, with Rust/MSVC and Python NumPy/Matplotlib:

```powershell
# Run in a terminal with the Rust/MSVC toolchain on PATH.
cargo test --workspace --locked
cargo run --release --locked -p radar-validation --bin radar-run -- s7 --output experiments/extraction-2026-12-05/s7.json
# Expected process exit 2: five preserved criterion failures, no execution errors.
cargo run --release --locked -p radar-validation --bin radar-run -- suite --output experiments/extraction-2026-12-05/mvp.json
cargo run --release --locked -p radar-validation --example peak_extraction_audit -- experiments/extraction-2026-12-05/paired-audit.json
python experiments/extraction-2026-12-05/analyze.py
cargo fmt --all --check
cargo build --release --locked -p radar-gui -p radar-validation --bin radar-gui --bin radar-run
```

Use a new output folder for independent reruns, then pass that folder as the first
argument to `analyze.py`; never overwrite the original `experiments/s7/` evidence. Paired timings
share the exact synthesis time/map and time old/new extraction separately;
the old measurement excludes the trivial power conversion, making the comparison
slightly conservative for the new path. One local Windows run is not a real-time
benchmark or an embedded-performance claim.

## Thesis acceptance mapping

| Experiment | Figure/table | Supported conclusion | Limitation |
|---|---|---|---|
| Same 20 scenarios, `radar-run s7` | `before-after-20.csv`, `before-after-summary.svg` | Two specific extraction failures corrected without additional suite FP | Five strict failures remain; conditional synthetic data |
| Identical adjacent-range map, paired audit | `adjacent-range.svg` | Two CFAR-supported targets replace one NMS output | Bin-center estimates; favorable high-SNR local model |
| Identical adjacent-Doppler map, paired audit | `adjacent-doppler.svg` | Same correction along slow-time frequency | Not arbitrary super-resolution or tracking |
| 54 independent/negative controls, paired audit and Rust tests | `paired-audit.json`, `verification.json` | Guarding singles, phases, slope sign, weak/strong cases, third-target preservation, unchanged sampled-noise outcomes | Eight noise seeds; no calibrated Pd/Pfa conclusion |
| Existing power integration and rectangular fallback | Rust tests | Phase-less input does not acquire fabricated complex evidence | Historical four replays remain distinct from consecutive frames |

Final command results, timing values, source/release hashes and native smoke are
recorded in the companion acceptance receipt after the frozen source build.

## Standalone publication

The numerical Rust source is byte-identical to accepted source commit `463ea0a3e7098043ff603495c69c0c856e790426`. The plot-analysis script uses the public `v0.1.0` tag for historical files instead of the original monorepo baseline. Run it into a separate results directory as documented; do not replace the frozen evidence. The source export hashes and unchanged executable hashes are in `PROVENANCE.json`.
