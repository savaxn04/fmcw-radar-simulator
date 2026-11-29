# Simulator Checkpoint S3 — Multi-target scenes, noise, and ideal quantization

S3 extends commit `3f2768488471ebfa53f0b7dfd9ff75f1e5a6d29e`. The S1/S2 APIs and tests
remain intact. There is no CFAR, target detector, GUI, hardware ADC model, analog filter,
receiver noise figure, RF link budget, multipath, or clutter model.

## Signal and amplitude model

`Scene` holds an ordered list of `SceneTarget` values: initial range, constant radial
velocity, `RelativeAmplitude`, and constant reflection phase (zero by default).
Positive velocity remains receding. Every target reuses the S2 propagation-derived phase
P_j(m,u), with no inserted Doppler bins. See [S2-model.md](S2-model.md) for the delay geometry,
same-ramp continuation approximation, frequency derivatives, and range-Doppler coupling.

At each requested sample time the continuous ideal IF contributions are coherently summed:

```text
s(m,u) = sum_j A_j cos(2 pi P_j(m,u))
z[m,n] = s(m,n/Fs) + sigma Z[m,n]
y[m,n] = z[m,n]                    (IdealFloat)
       = Q(z[m,n])                 (Quantized)
```

Summation preserves phase/interference; it is not a sum of powers or FFT magnitudes.
Noise is added once to the aggregate, and a single quantizer acts afterwards. Tests verify
the sum against independently captured S2 contributions and verify coherent cancellation
with opposite reflection phases. No per-target clipping or automatic normalization occurs.

`RelativeAmplitude` is a finite, nonnegative **peak IF amplitude in arbitrary simulation
units**. Zero mutes a target and values greater than one are allowed. It is not RCS, watts,
dBm, or a range-dependent path-loss law. Noise sigma and quantizer full scale use the same
units. All amplitudes, phases, seeds, bit depths, and full scales in the scenarios below are
synthetic validation stimuli, not hardware parameters. No 1-km link-budget assumption is used.
The legacy S2 target's normalized-amplitude constraint is unchanged; the scene adapter
uses its unit-amplitude propagation signal and applies `RelativeAmplitude` separately.

Target order defines floating-point addition order. Empty scenes are valid zero/noise-only
inputs. Invalid trajectories/phases and arithmetic overflow return errors instead of
silently normalizing or saturating a floating-point scene.

## Seeded AWGN

`Awgn::new(standard_deviation, seed)` accepts finite sigma >= 0 and an explicit u64 seed.
Noise is ideal, zero-mean, independent real Gaussian noise at ADC sample instants. Its
sample-domain variance is sigma squared. It is not a continuous analog noise process,
noise spectral density, receiver NF, or a filtered noise model. No SNR definition is inferred
for coherent multi-target sums; the standard deviation is the explicit parameter.

The frozen algorithm is **SplitMix64 + Box-Muller v1**, implemented without new dependencies:

- Integer generator: [Sebastiano Vigna's public-domain SplitMix64 reference](https://prng.di.unimi.it/splitmix64.c).
  The Rust implementation uses explicit wrapping u64 arithmetic and reference-vector tests.
- Uniform samples use the upper 52 bits: U = ((word >> 12) + 0.5) / 2^52. These exactly
  representable cell midpoints avoid both 0 and 1, so log(U) is defined.
- Box-Muller: radius = sqrt(-2 ln U1), angle = 2 pi U2; emit radius cos(angle), cache
  radius sin(angle), and multiply each by sigma. Reference: Box and Muller (1958),
  [A Note on the Generation of Random Normal Deviates](https://doi.org/10.1214/aoms/1177706645).
- Up stream starts with state = seed. Down stream starts with state = seed XOR
  `0xd1b54a32d192ed03`. They are distinct reproducible streams; no independence proof or
  cryptographic claim is made. Noise is consumed chirp-major without restarting per chirp.
- Sigma = 0 produces exact zero; `None` disables noise. Changing target count does not
  change the noise draws for fixed capture dimensions, slope, seed and sigma.

Repeated captures with identical inputs reproduce ADC samples, integer codes, complex
Range FFTs and complex Range-Doppler maps exactly within the same build/platform.
Cross-platform bitwise identity is not promised because transcendental functions and FFT
implementations may differ. Finite-precision PRNG output approximates an unbounded Gaussian.

Tests check empirical mean (within six standard errors), variance (within 3%), and lag-1
and lag-2500 correlations (absolute value below 0.015) on 160000 seeded samples. These are
regression sanity checks, not a statistical certification of arbitrary generator use.

## Quantizer convention

`AdcMode::IdealFloat` retains finite real f64 input unchanged, even above magnitude one.
It has no implicit full scale and returns no integer codes.

`IdealQuantizer::new(bits, full_scale)` uses signed integer codes and an ideal uniform
transfer function. Let b be the bit depth and F the **negative full-scale magnitude**:

```text
1 <= b <= 24                      software support limit, not ADC selection
LSB = F / 2^(b-1) = 2F / 2^b
code_min = -2^(b-1)
code_max =  2^(b-1) - 1
lower reconstruction rail = -F
upper reconstruction rail = F - LSB
bounded = clamp(input, lower_rail, upper_rail)
code = clamp(round_nearest_ties_away_from_zero(bounded / LSB), code_min, code_max)
reconstructed sample = code * LSB
```

`F` is an amplitude in simulation units, not volts. The nominal bipolar span is 2F;
positive F is not representable. Zero maps to code zero. Signed codes are a mathematical
representation, not a hardware serial/parallel format. Full scale and bit depth are
configurable independently of radar timing and hardware ADC choice.

A sample is counted as **clipped** when its input lies strictly outside the reconstruction
rails, before rounding. Thus values just above F-LSB also count; this is an explicit rail
excursion metric, not a device-specific overflow flag. Exact rail inputs are not counted.
For unclipped inputs the quantization error is at most LSB/2, allowing floating-point
roundoff. Nonfinite inputs, invalid bit depths/full scales, and an underflowed LSB are rejected.

The usual ideal quantization model uses a full-scale span divided into 2^b steps; see
[Analog Devices, INL/DNL Measurements](https://www.analog.com/en/resources/technical-articles/inldnl-measurements-for-types-of-highspeed-adcs.html).
Our signed-code, rounding, and clipping conventions above are explicit simulator choices.
No white/independent quantization-error or universal ADC SNR claim is assumed.

`SceneCapture` returns the real reconstructed samples, optional chirp-major integer codes,
clipped-sample count, peak input magnitude before quantization, and acquisition settings.

## Range-Doppler interfaces and validation method

The DSP core is unchanged: 64 same-slope chirps × 2500 real samples produce a **64 × 1251
complex Range-Doppler map**. Up and down captures are separate and retain the S2 timestamp
and sign conventions. `SceneRun` exposes the capture, complex `RangeFftCpi`, and complex map
for later CFAR work. No GUI-specific structure or detector output is introduced.

The six scene checks use periodic Hann windows in both dimensions. Bin spacings remain
0.999308193333 m and 0.882573180641 m/s. Window main-lobe width is distinct from spacing;
these deliberately separated scenes do not prove <=1 m/s two-target resolution. No padding.

`check_expected_peaks` requires the supplied target ground truth. It predicts apparent
range and Doppler from the S2 derivatives at the window-centroid epoch, then checks only
a fixed +/-1-bin neighborhood around each expected position. Each candidate must be a
local maximum with at least 25% of that target's input amplitude, a deliberately loose
scenario visibility bound. Exact amplitude equality is neither required nor expected.
Overlapping truth neighborhoods and duplicate matches return errors.

This is a test assertion, not a general target detector: there is no full-map enumeration,
adaptive threshold, CFAR, probability-of-detection metric, or false-alarm claim. Missing-target
and noise-only controls fail the expected-peak assertions. Clipping fixtures are checked for
ADC behavior, not treated as unresolved targets that the validator should somehow separate.

Scene tolerances are one range bin relative to the **predicted apparent range**, and one
velocity bin plus the explicitly calculated S2 narrowband velocity-mapping bias. Numerical
slack is 1e-8 m and 1e-9 m/s. Coupling is retained and reported separately from geometric
range; it is not compensated inside the maps. These S3 tolerances do not weaken S1/S2 tests.

## Deterministic scenarios and results

All six cases pass on both slopes. The table lists up-chirp `(range bin, signed Doppler bin)`
and peak amplitudes after Hann coherent-gain normalization.

| Scenario | Targets (R0 m, v m/s, amplitude) | Noise / ADC | Expected peaks found | Peak amplitudes |
|---|---|---|---|---|
| separated | (100, +10, 0.55); (347.2, -13.4, 0.35) | none / float | (100,+11); (347,-15) | 0.501260; 0.325219 |
| same-range | (200.3, -12, 0.45); (200.3, +14.2, 0.35) | none / float | (200,-14); (201,+16) | 0.381328; 0.314307 |
| similar-velocity | (120.2, +8, 0.5); (450.4, +8.2, 0.3) | none / float | (120,+9); (451,+9) | 0.454842; 0.277548 |
| unequal-amplitude | (300.2, +6, 0.8); (312.2, +6, 0.12) | none / float | (300,+7); (312,+7) | 0.670906; 0.100240 |
| noisy | same as separated | sigma 0.2 / float | (100,+11); (347,-15) | 0.498771; 0.326497 |
| quantized-noisy | same as separated | sigma 0.1 / 10 bits, F=2 | (100,+11); (347,-15) | 0.500009; 0.325865 |

Both noisy cases use seed `0x5eed2026`. Reflection phases in target order are (0.3,1.1)
for separated/noisy/quantized-noisy, (0.2,0.8) for same-range, (0.4,1.2) for similar-velocity,
and (0.3,0.7) for unequal-amplitude. These values are arbitrary deterministic test stimuli.

Down-chirp bins match the up results except the same-range +14.2 m/s target uses range
bin 200 instead of 201 because of the opposite coupling. All velocity signs are preserved.
Across all 24 target/slope checks, the maximum apparent-range residual is **0.499622 m**,
and maximum velocity error is **0.356025 m/s**. Peak-to-input amplitude ratios range from
0.7683 to 0.9584. All six scenarios have zero clipped samples.

The 10-bit case has LSB = 0.00390625; its samples differ from the corresponding noisy float
capture by at most 0.001953125. Integer codes reconstruct the DSP input exactly.

Clipping fixture: two coincident, in-phase stationary contributions at 100 m, amplitude
0.8 each, no noise, 8 bits and F=1. Each contribution alone does not clip. Their coherent sum
reaches magnitude **1.599999** and produces **91328 / 160000 clipped samples**, reproducibly.
Both saturation rails are exercised; the floating version remains unclipped. The resulting
64 × 1251 map is available, but clipping distortion is not claimed to preserve clean peaks.

## Verification and limitations

Use the build, format, test and runner commands in [README.md](README.md). The workspace has
**36 passing tests** (23 unit + 13 integration), retaining all 22 S1/S2 tests and adding 14 S3
tests. New coverage includes coherent sums/S2 equivalence/cancellation, relative amplitude,
RNG vectors, Gaussian statistics, seeded repetition, signed scenes on both slopes, weak-target
visibility, negative controls, quantizer codes/ties/error bounds, aggregate clipping, empty
scenes, invalid parameters, and overflow handling. No new external dependency is required.

Limitations remain: nominal carrier, finite-ramp overlap/turnaround approximation, constant
velocity only, arbitrary relative amplitude, sample-domain Gaussian noise, ideal quantization,
and no real-time performance guarantee. No calibrated power, ADC nonlinearity, jitter,
hardware timing, multipath, clutter, or full RF chain is modeled. Quantization/clipping can
create spurs and mask targets; arbitrary amplitude ratios, close targets and low SNR are not
guaranteed to satisfy the scenario bounds. The next CFAR checkpoint must separately define
power normalization, edge handling, noise statistics after windowing, and detection metrics.
