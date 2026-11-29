# S4 — CA-CFAR, detections and validation

Implemented on the S3 baseline `7d1fbd5c8eaaf8ea4713529ff98b2e18579bc386`.
The physical model, frozen waveform, noise generator, ADC, FFTs and S1–S3 tests are unchanged.
All amplitudes/noise/floor settings below are synthetic software policy, not hardware specifications.

## Modules and reproduction

- `radar-dsp::cfar`: rectangular-ring CA-CFAR on supplied linear power, independent of FFT layout.
- `radar-dsp::detection`: conversion from complex map, absolute floor, bounded suppression and physical detections.
- `radar-validation::detection`: scenario truth, deterministic association, metrics and noise batches.
- `radar-validation/examples/s4.rs`: ten scenario reports and eight noise-only seeds per window.
- `radar-validation/tests/detections.rs`: end-to-end regression assertions and a four-seed batch per window.

```sh
cargo build --workspace --locked --manifest-path simulator/Cargo.toml
cargo fmt --all --check --manifest-path simulator/Cargo.toml
cargo test --workspace --locked --manifest-path simulator/Cargo.toml
cargo run --locked --manifest-path simulator/Cargo.toml -p radar-validation --example s4
```

The example reports measured results; the tests assert the checkpoint expectations. After caching
dependencies, build/test/run support `--offline`. No new external dependency, GUI, tracking or firmware.

## CA-CFAR definition

Input is `P[d][r] = |Z[d][r]|^2`, where Z contains the existing coherently normalized complex
Range-Doppler coefficients. This is linear relative power, without display scaling or logarithms.
The primary map is 64 shifted Doppler rows × 1251 positive range bins from 64 up ramps. Down ramps
can run separately through the identical detector after the established velocity-sign normalization.

`CaCfarConfig` exposes guard and training half-widths for both dimensions and nominal `pfa`.
The outer box has dimensions `(2(Gr+Tr)+1) × (2(Gd+Td)+1)`. Subtract the entire inner guard
rectangle `(2Gr+1) × (2Gd+1)`, including the CUT. For N remaining cells:

```text
noise_mean = sum(training power) / N
alpha = N * (Pfa^(-1/N) - 1)
threshold = alpha * noise_mean
raw hit iff CUT_power > threshold
```

The threshold law assumes independent, identically distributed exponential powers from
square-law complex Gaussian noise. The implementation uses `expm1(-ln(Pfa)/N)` for numerical
stability. This is the usual CA-CFAR baseline described by
[MathWorks, CFAR Detection](https://www.mathworks.com/help/phased/ug/constant-false-alarm-rate-cfar-detection.html).
The two-dimensional rectangular training band is also described in the
[CFARDetector2D reference](https://www.mathworks.com/help/phased/ref/phased.cfardetector2d-system-object.html).
The implementation is independent Rust code, with an analytical training-cell fixture and an
IID exponential-power sanity test, not a dependency on MATLAB.

S4 policy uses guards **2 range / 2 Doppler bins per side**, training extensions **4 / 4**,
and nominal **Pfa = 1e-5**. Thus N = 13×13 − 5×5 = **144**, alpha ≈ **11.9856741811**.
Counts describe a rectangular ring, not just four axial strips. These settings are an explicit
baseline for testing and are not claimed optimal for all target separations/amplitudes.

Range does not wrap. The generic primitive accepts an explicit usable range interval and skips
CUTs lacking a complete training window; it does not shrink windows or change N near an edge.
Doppler wraps with period 64; windows wider than a period are rejected to avoid duplicate cells.
The detector excludes bins 0 and 1250 (DC/Nyquist) from both testing and training because their
real-FFT scaling/statistics differ. Conservatively the final positive bin is also omitted if an
odd-length FFT is supplied. For the frozen map, tested range bins are **7 through 1243 inclusive**,
so there are **79,168 evaluated CUTs/frame**. There is no truth-conditioned search region or
Rmin/Rmax/velocity-envelope post-filter: detections outside the target design envelope still count
as false positives. Invalid/ragged/nonfinite/negative power maps and impossible configurations fail.

## Absolute floor and consolidation

Pure relative CA-CFAR is ill-conditioned as a useful detector in an exactly noiseless scene:
small deterministic leakage/rounding residuals can exceed an even smaller local mean. The first
no-floor run produced 719 raw hits and 397 consolidated outputs for the clean stationary target.
This is not concealed by adding noise or altering the propagation model.

`DetectorConfig.minimum_power` is a separate, explicit absolute floor, set to **1e-12** in S4
(coefficient amplitude 1e-6, −120 dB power relative to unit coefficient). Zero disables it. The
floor is a software visibility cutoff, not a receiver sensitivity or physical noise floor. It
necessarily breaks scale invariance below this level; scenes in different relative units must
choose a correspondingly appropriate floor. Raw CFAR hits/counts remain accessible before the
floor. This cutoff is far below the noise power for the sigma=0.2 validation stimuli (approximately
1e-6 rectangular and 2.25e-6 Hann interior-bin mean after the two normalized FFTs).

Remaining hits are sorted by descending power, breaking exact ties by Doppler row then range
bin. Greedily retain a hit unless an already retained hit lies within **±2 range bins AND ±2
circular Doppler bins**. This is bounded neighborhood suppression, not clustering/tracking.
No interpolation is applied. Close targets can be merged; a target in another target's training
ring can raise its threshold. A dedicated unit test shows masking by a strong training target
and recovery when a larger guard excludes it. The nearby scene below tests the actual waveform
with the fixed S4 settings; it does not establish a general two-target resolution envelope.

Each `Detection` contains range index, Doppler row and signed bin, uncompensated apparent range,
signed radial velocity, CUT power, raw CFAR threshold, effective threshold `max(CFAR, floor)`,
training mean, and optional `power / training_mean` (undefined when mean is zero). The ratio is
not calibrated target SNR; training cells may contain target energy. Complex FFT/map coefficients
remain available through the existing S3 APIs. Detector execution never receives scene truth.

## Association and error conventions

`scene_truth` evaluates the independent S2 equations at the range/slow-time window centroids.
It retains geometric and predicted apparent range separately. The latter includes propagation
delay, motion and single-slope range–Doppler coupling. No compensation is silently applied.
Association gates are ±one range bin (**0.999308193333 m**) and ±one velocity bin
(**0.882573180641 m/s**) around predicted apparent range and physical target velocity.
Velocity association is linear within the frozen unambiguous target envelope; DSP suppression
and CFAR use circular FFT-row distances. Positive velocity remains receding.

Matching is deterministic maximum-cardinality bipartite association. Each truth visits gated
detections by normalized squared distance (index breaks ties); augmenting paths repair greedy
conflicts. Truth input order breaks remaining ambiguities. It is not a global minimum-error fit.
No detection or truth can be counted twice. Tests include overlapping gates where naive greedy
matching would create an unnecessary miss.

TP is the match count, FP the unmatched detection count, FN the unmatched truth count.
Precision = TP/(TP+FP); recall = TP/(TP+FN). An empty denominator is `None`, not a fabricated
zero or one. Signed apparent-range, geometric-range and velocity errors are returned per match,
with mean absolute errors over matches only. Errors therefore exclude misses; report recall
alongside them. Deterministic recall is **not statistically established Pd**. Muted targets supplied
as truth remain truth and may correctly produce misses.

## Deterministic results

Measured with Rust 1.94.0, Windows x86_64 MSVC. All main scenarios use periodic Hann in both
dimensions. There is no zero padding, and bin spacing is not a claim about Hann spectral resolution.
Each target below is `(initial range m, radial velocity m/s, relative amplitude)`; S3 reflection
phases are retained. Additional clean-single/nearby/low-SNR targets use phase zero.

| Scenario | Targets / acquisition | TP / FP / FN | Precision | Recall | Raw CFAR hits |
|---|---|---:|---:|---:|---:|
| clean-single | (100, 0, .55), ideal | 1 / 0 / 0 | 1 | 1 | 719 |
| separated | (100, +10, .55), (347.2, −13.4, .35), ideal | 2 / 0 / 0 | 1 | 1 | 57 |
| same-range | (200.3, −12, .45), (200.3, +14.2, .35), ideal | 2 / 0 / 0 | 1 | 1 | 110 |
| similar-velocity | (120.2, +8, .5), (450.4, +8.2, .3), ideal | 2 / 0 / 0 | 1 | 1 | 173 |
| unequal-amplitude | (300.2, +6, .8), (312.2, +6, .12), ideal | 2 / 0 / 0 | 1 | 1 | 160 |
| noisy | separated, sigma=.2, seed 0x5eed2026 | 2 / 1 / 0 | 2/3 | 1 | 19 |
| quantized-noisy | separated, sigma=.1, same seed, 10-bit F=2 | 2 / 1 / 0 | 2/3 | 1 | 19 |
| nearby | (250.2, +6, .5), (254.2, +6, .4), ideal | 2 / 0 / 0 | 1 | 1 | 64 |
| low-snr | (100, +10, .55), (347.2, −13.4, .0001), sigma=.2, same seed | 1 / 1 / 1 | 1/2 | 1/2 | 10 |
| noise-only | no targets, sigma=.2, same seed | 0 / 1 / 0 | 0 | undefined | 1 |

The low-SNR weak target has sample-domain isolated-tone SNR A²/(2 sigma²) = 1.25e-7
(about −69.03 dB); the processing gain does not rescue it in this seeded frame. The strong target
remains matched. Noisy, quantized and noise-only false detections are reported, not filtered using truth.

| Scenario | Matched apparent-range MAE, m | Matched velocity MAE, m/s |
|---|---:|---:|
| clean-single | .069181 | 0 |
| separated / noisy / quantized-noisy | .234940 | .226549 |
| same-range | .347895 | .217427 |
| similar-velocity | .284361 | .156841 |
| unequal-amplitude | .481194 | .178012 |
| nearby | .443840 | .178012 |
| low-snr (strong match only) | .185037 | .291695 |

Every match is within the one-bin gates. For example the separated scene returns
(r=100, q=+11): **99.930819 m, +9.708305 m/s** and (r=347, q=−15):
**346.759943 m, −13.238598 m/s**. Their signed geometric-range errors at the window centroid
are −0.104631 and −0.392554 m, distinct from apparent-range errors −0.185037 and −0.284842 m.
The down-slope separated regression also requires two correctly signed matches and no FP/FN.

## Bounded empirical noise sanity check

Eight up-slope noise-only frames per window, seeds **0x53440000..0x53440007**, sigma=.2,
ideal real ADC, identical CFAR and suppression. Each window processes **633,344 CUTs**.

| Both FFT windows | Raw false-alarm cells | Raw cells / evaluated CUTs | Consolidated false detections |
|---|---:|---:|---:|
| Rectangular | 7 | 1.10524454e-5 | 7 |
| Periodic Hann | 19 | 2.99994947e-5 | 16 |

This is an empirical cell fraction, not the probability of at least one alarm per frame and not
the consolidated false-detection rate. Hann correlates nearby coefficients; overlapping training
windows further correlate decisions. The ideal IID threshold law is therefore not a calibrated Pfa
guarantee for the windowed pipeline. Counts are too small for a precise characterization; no IID
confidence interval or laboratory-grade Pd/Pfa claim is made. The automated test runs the first
four seeds for both windows and checks a broad fraction below 1e-4 plus nonzero false alarms.
The full eight-seed report remains a bounded standalone example, without an open-ended sweep.

## Verification and remaining limits

47 tests (30 unit + 17 integration): all 36 S1–S3 tests plus 11 S4 tests. Workspace build and
format check pass. New checks cover analytical thresholds/counts/guard exclusion, periodic
boundaries, masking, invalid/zero input, IID power and scale invariance, deterministic suppression,
the separate floor, physical detections, association conflicts/empty denominators, full scenes,
down-slope signs, seeded repeatability and empirical noise batches.

CA-CFAR assumes locally homogeneous background. Strong training targets, leakage, quantization
and clipping can distort that estimate; no robust alternative algorithm, clutter, calibrated SNR,
tracking or resolution guarantee is included. The floor and suppression require application-specific
choice. Dense-scene computation is a straightforward bounded CPU baseline, not real-time firmware.
All S2/S3 physical limitations remain: ideal full-ramp continuation, no finite-ramp overlap/reversal
model, no calibrated RF link budget or hardware timing. No GUI or hardware ADC dependence was added.
