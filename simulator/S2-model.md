# Simulator Checkpoint S2 — Moving targets and Range-Doppler validation

This document records the S2 milestone. S3 subsequently adds coherent multi-target scenes,
seeded sample-domain noise, and ideal quantization; see [S3-model.md](S3-model.md). The S2
equations and regression scenarios remain unchanged; its single-target/no-noise limitations
below describe that historical API rather than the whole current workspace.

## Scope and evidence

The headless core now supports one deterministic constant-radial-velocity target, ideal real
ADC samples, complex Range FFT coefficients, and a same-slope Doppler FFT. No exact ADC
component is assumed. No CFAR, multi-target detection, noise/link budget, analog filtering,
quantization, hardware timing, firmware, GUI, or plotting was added.

DD-006/DD-007 remain the timing/acquisition authority. The S2 request supplies a carrier
around 24.125 GHz; this checkpoint interprets **24.125 GHz as a nominal sweep center**.
It is a configurable simulation parameter, not a measured/calibrated hardware value.
Together with B = 150 MHz this gives modeled ramp endpoints 24.050 and 24.200 GHz.
No ADC/hardware selection decision is made by S2; hardware investigations remain separate.

The dechirped delayed-chirp phase and phase-based velocity principle follow
[TI SPYY005, range and velocity measurement sections](https://www.ti.com/lit/SPYY005).
The conventional velocity sampling/design relations are also described in
[TI SWRA553A, section 2.2](https://www.ti.com/lit/pdf/SWRA553).
The exact classical constant-velocity retardation and derivatives below are derived here
from the stated propagation geometry; they are not asserted to model hardware nonidealities.
Use exact vacuum c = 299792458 m/s ([NIST](https://physics.nist.gov/cuu/Constants/Value/c.html)).

## Phase model and sign convention

Positive radial velocity means **receding**, negative means approaching. A target specifies
range R0 at global receive time zero, constant v, normalized amplitude A, and constant
reflection phase phi0. Global zero is the start of the first up-ramp. Reflection phase is
not a substitute for the computed propagation phase.

For slope sign d = +1 (up) or -1 (down), define:

```text
S = B/Tr = 3e12 Hz/s; s = d S
f0 = fc - d B/2
t_start(m,d) = m TPRI + offset(d)
offset(up) = 0; offset(down) = Tr + turnaround = 55 us
u = n/Fs, n = 0..2499
t = t_start + u
R(t) = R0 + v t
```

In classical monostatic propagation, reflection occurs at tr = t - R(tr)/c. Solving the
linear trajectory gives R(tr) = (R0 + vt)/(1 + v/c), hence:

```text
tau(t) = 2(R0 + vt)/(c + v)
a = d(tau)/dt = 2v/(c + v)
TX_phase_cycles(u) = f0 u + (s/2) u^2 + chirp_phase_constant
P(m,u) = TX_phase_cycles(u) - TX_phase_cycles(u - tau(t)) + phi0/(2 pi)
       = (f0 + s u) tau(t) - (s/2) tau(t)^2 + phi0/(2 pi)
x[m,n] = A cos(2 pi P(m,n/Fs))
```

The common chirp phase constant cancels; it is not reset as an arbitrary per-chirp target
phase. The delay evolves continuously with global time, including during each ramp and
the gaps between same-slope ramps. No Doppler bins are injected into the physical generator.
Tests compare this expansion with independently evaluated delayed TX phases, verify the
reflection-time geometry, differentiate fast-time phase, and check slow-time phase increments.

**Retained approximation:** the current ramp polynomial is continued backwards when
u < tau. This keeps the full 2500-sample ideal capture used in S1. It does not reproduce
prior-ramp returns, physical ramp reversal, settling, or a full continuous triangular TX
waveform at its boundaries. At 1000 m the round-trip delay is about 6.6713 us, so this
limitation is material. S2 is not a capture-synchronization or hardware feasibility proof.

The legacy `StationaryTarget`/`BeatSignal` API remains available for S1 regression tests;
its explicit IF phase differs from the propagation-derived S2 reflection-phase convention.
`MovingTarget` with v = 0 is the stationary limit of the S2 model, with coherent repeated chirps.

## Frequency, coupling, and reference epoch

The implemented phase has exact derivatives within the stated ideal model:

```text
fast-time beat: fb(m,u) = s tau + (f0 + s(u - tau)) a
slow-time frequency at fixed u: fd(m,u) = (f0 + s(u - tau)) a
first-order narrowband fd ~= 2 fc v/c
```

The positive-range axis reports R_app = |fb| c/(2S). For this contract the up beat stays
positive and down beat stays negative across the velocity envelope. To first order:

```text
R_app(up)   ~= R + fc v/S
R_app(down) ~= R - fc v/S
coupling bias at |v| = 25 m/s: |fc v/S| = 0.2010416667 m
```

The exact derivative prediction includes the small retardation and sweep-frequency terms.
Motion during a CPI also changes geometric range; this is distinct from the coupling bias.
The report uses the centroid of each selected window as its reference epoch. For rectangular
windows, u_ref = 24.99 us, t_ref(up) = 3.48999 ms, t_ref(down) = 3.54499 ms. Periodic Hann
has index centroid N/2 (rather than (N-1)/2), and validation adjusts the epoch accordingly.

Every chirp's Range FFT is checked against its own predicted apparent range. The 2D peak is
checked against apparent range at the reference epoch. Raw measured bias is R_FFT - R_ref;
the reported residual is |R_FFT - R_app(predicted)|. These are deliberately separate values.
The half-range-bin tolerance is 0.499654096667 m, with 1e-8 m numerical comparison slack.

`compensate_range_coupling` is a separate opt-in DSP function:
R_corrected = R_app - d fc v_est/S. Neither Range FFT nor the Range-Doppler map applies it
automatically. The runner prints it separately. This first-order correction does not remove
bin quantization, migration, or all finite-delay terms, and need not reduce error for every
individual coarse-bin estimate. Up/down joint compensation is deferred.

## Real ADC and signed Doppler

Input remains one **real** channel: 64 chirps × 2500 f64 samples per slope, with explicit
chirp-start timestamps. The physical 128-ramp frame is represented by separate up/down CPI
captures, each at the frozen 110 us same-slope PRI. A timestamp/layout check rejects an
interleaved 55 us sequence, wrong dimensions, or inconsistent sampling metadata.

Range FFT retains 1251 complex positive-frequency bins, including DC and Nyquist. Each
coefficient is divided by the sum of the range window and multiplied by two at interior
positive bins; DC/Nyquist are not doubled. Amplitudes are the coefficient magnitudes.
Complex data retain phase for the slow-time FFT; this is not simultaneous complex ADC I/Q.

For up-ramps, positive-frequency coefficients retain the phase of exp(+iP). For down-ramps,
the negative fast-time beat means the real positive-frequency coefficient represents
exp(-iP). The Doppler stage explicitly conjugates down-ramp coefficients before transforming
slow time, so both slopes use positive velocity for receding motion. The raw Range FFT
coefficients remain unchanged and available through `RangeFftCpi::spectra()`.

`RangeDopplerMap.coefficients[row][range_bin]` is a **64 × 1251 complex matrix**, with shifted
Doppler rows. It includes range, Doppler-frequency, velocity, and signed-bin axes plus slope
and window metadata. DC/Nyquist range endpoints are retained for completeness; the frozen
target beats lie away from these endpoints. A global-maximum accessor is for isolated-target
validation only, with no detection threshold or CFAR.

```text
M = 64, TPRI = 110 us, lambda = c/fc = 0.0124266303834197 m
q = row - 32 = -32..31
fd[q] = q/(M TPRI); delta_fd = 142.045454545... Hz
v[q] = lambda fd[q]/2
delta_v = 0.882573180641 m/s
unambiguous velocity interval = [-28.2423417805, +28.2423417805) m/s
```

The +Nyquist and -Nyquist velocities alias and are not distinct bins. The ±25 m/s envelope
is inside this interval. Tests additionally check the full phase-model frequency limits
near both range endpoints at both velocity signs and both slopes. Out-of-envelope targets,
trajectories leaving the range bounds, beat sign reversals, and fast/slow-time aliasing are rejected.

Mapping using nominal fc is narrowband: the exact phase derivative gives a small velocity
bias fd_exact lambda/2 - v. Validation exposes that bias, predicts the signed bin from
fd_exact, and permits half a velocity bin plus the absolute model bias (1e-9 m/s roundoff).
All fixed S2 scenarios also pass the stricter plain half-bin bound of 0.441286590320 m/s.

## Windows and resolution

Both Range and Doppler stages explicitly accept `Rectangular` or `PeriodicHann` windows.
S1's `range_fft` wrapper retains its rectangular default. Transforms are unpadded; no
zero-padding or sub-bin interpolation is used. Doppler coefficients are normalized by the
sum of the slow-time window; there is no one-sided doubling in the signed Doppler dimension.

FFT-bin spacing is a sampling grid, not a general claim of two-target spectral resolution.
For the ideal rectangular window, the center-to-first-null width is one unpadded bin,
giving the conventional nominal velocity resolution of 0.882573 m/s, below the 1 m/s target.
Periodic Hann broadens that width to two bins (1.765146 m/s); its use must not be described
as proving <=1 m/s resolution merely because the grid remains unchanged. Null-to-null
widths are respectively two and four bins. Actual two-target discrimination also depends
on amplitudes, noise, and the resolution criterion and is outside this single-target checkpoint.
Zero-padding, if later introduced, will interpolate the grid, not improve physical resolution.

## Measured deterministic results

Rectangular windows, A = 0.8 and reflection phase = 0.3 rad are explicit synthetic test stimuli.
These results are produced by `cargo run --locked --manifest-path simulator/Cargo.toml -p radar-validation`.
All 64 individual range spectra and the map are checked for each case.

| R0, m | v, m/s | Up range bin | Doppler q | Up FFT range, m | Estimated v, m/s | Velocity error, m/s | Predicted up coupling, m | Up range residual, m |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1000 | 0 | 1001 | 0 | 1000.307502 | 0 | 0 | 0 | 0.307502 |
| 100 | +10 | 100 | +11 | 99.930819 | +9.708305 | 0.291695 | +0.080407 | 0.184487 |
| 100 | -10 | 100 | -11 | 99.930819 | -9.708305 | 0.291695 | -0.080407 | 0.046126 |
| 400.3 | +25 | 401 | +28 | 400.722586 | +24.712049 | 0.287951 | +0.200941 | 0.134395 |
| 400.3 | -25 | 400 | -28 | 399.723277 | -24.712049 | 0.287951 | -0.200941 | 0.288532 |
| 347.2 | +13.4 | 348 | +15 | 347.759251 | +13.238598 | 0.161402 | +0.107712 | 0.404774 |

Separate down-CPIs produce range bins [1001, 100, 100, 400, 401, 347] in the same scenario
order, with the same signed Doppler bins and velocity estimates after explicit conjugation.
Their largest range residual is 0.464205 m (400.3 m, +25 m/s), below the half-bin bound.
That case's raw geometric range bias is -0.665347 m, including -0.201142 m predicted
coupling; the coupling is not hidden by comparing directly with R0 or widening a tolerance.
The largest absolute narrowband velocity-model bias in these rectangular cases is 0.008337 m/s.

All **22 tests** pass: the original 11 plus 11 S2 tests. Added checks cover propagation
geometry, coherent phase, derivative consistency, invalid motion/aliasing, preserved complex
range phase, window gain, odd/even Doppler FFT agreement with an independent direct DFT,
explicit compensation, velocity design limits, known signed bins, separate slopes, malformed
CPIs, exact repeatability of samples/maps, and periodic Hann behavior. Artificial complex
tones appear only in DSP unit-test fixtures, never in the physical moving-target generator.

## Remaining limitations

- Finite-ramp overlap/turnaround and hardware synchronization remain unmodeled as explained above.
- Nominal fc needs hardware calibration evidence later. No hardware ADC decision is encoded.
- One constant-velocity target; no acceleration, target association, multi-target detection,
  stochastic noise, link budget, analog effects, quantization, or hardware transport.
- Range migration and coupling are modeled but not jointly compensated. Phase-based velocity
  mapping has the documented small narrowband bias; no interpolated estimator is implemented.
- Window sidelobes and range-bin migration can affect arbitrary near-half-bin cases. The
  validators can report failure rather than silently widening tolerances or claiming all scenes pass.
- Determinism is exact within the same build/platform; cross-platform floating-point bitwise
  identity is not guaranteed. There is no random source and no seed is necessary.
- Repeated FFT planning and in-memory f64/complex arrays prioritize clarity over throughput.
  No real-time performance or embedded memory-budget claim is made.
