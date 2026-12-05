# FMCW Radar Simulator

A desktop simulator for studying FMCW radar signals, range and radial velocity estimation, and target detection. The application is written in Rust with an egui interface. It generates synthetic ADC samples and processes them with range FFT, Doppler FFT and two-dimensional CA-CFAR.

[Українською](README.uk.md) · [User guide in Ukrainian](simulator/USER-GUIDE-uk.md) · [Windows releases](https://github.com/savaxn04/fmcw-radar-simulator/releases)

## Download and run

1. Download `FMCW-Radar-Simulator-v0.1.1-Windows-x64.zip` from [release v0.1.1](https://github.com/savaxn04/fmcw-radar-simulator/releases/tag/v0.1.1).
2. Extract the entire ZIP to a writable folder.
3. Run `radar-gui.exe`. Rust and Cargo are not required for the packaged application.
4. Choose **Run example**, or load a saved scenario and choose **Run scenario**.

The Windows x64 package has an English interface and an offline Ukrainian guide under **Help → User Guide**. The ZIP includes example scenarios and reports. `SHA256SUMS.txt` identifies the downloadable artifacts.

## What it does

- Configure waveform, targets, noise, ADC quantization and detection settings.
- Inspect RAW/VALID ADC samples, range spectra and range–Doppler maps.
- Compare detections with the synthetic target positions and velocities.
- Run the 20-scenario validation batch and inspect each result.
- Save and reopen scenarios; export complete JSON reports.

![Range and velocity map for a stationary target](docs/images/figure-5-2.png)

The current S7 preset uses a 24.125 GHz carrier, a 175 MHz sweep, finite triangular ramps, 50 MS/s sampling, and 2500 RAW samples per ramp. Processing uses the 2150 VALID samples in `[340, 2490)` and 64 same-slope chirps per CPI. The repository also preserves explicitly historical S1–S6 fixtures and model notes.

All signals and target detections are synthetic. The model does not establish the measured range, sensitivity, or false-alarm probability of a physical radar. Target amplitudes and noise levels are model inputs.

## Build from source

The accepted development toolchain is Rust **1.94.0**, Windows x64 MSVC, and the Microsoft C++ build tools. The commands below run from the repository root. `Cargo.lock` fixes dependency versions.

```sh
cargo build --release --locked --manifest-path simulator/Cargo.toml -p radar-gui
cargo run --release --locked --manifest-path simulator/Cargo.toml -p radar-gui
cargo test --workspace --locked --manifest-path simulator/Cargo.toml
cargo fmt --all --check --manifest-path simulator/Cargo.toml
```

The executable is `simulator/target/release/radar-gui.exe`. The first build needs access to the Rust package registry. Later builds can use `--offline` when the dependencies are cached. The downloadable release is for Windows; other platforms have not received the same desktop acceptance checks.

## Run without the GUI

```sh
cargo run --release --locked --manifest-path simulator/Cargo.toml -p radar-validation --bin radar-run -- list
cargo run --release --locked --manifest-path simulator/Cargo.toml -p radar-validation --bin radar-run -- s7 --output s7-report.json
```

The accepted S7 batch has **15 of 20 criteria sets satisfied**, with **26 true positives, 10 false positives, 2 false negatives, and 0 execution errors**. Five unmet scenario criteria remain visible in this version. Version 0.1.1 adds conservative complex-Hann peak separation after CFAR/NMS and recovers both adjacent-target cases without changing scenes or thresholds. Version 0.1.0 remains available with its historical 13/20 result. A validation command can return exit code 2 for unmet criteria while still producing a complete report. These are distinct from the passing software tests.

## Repository contents

| Location | Contents |
| --- | --- |
| `simulator/crates/radar-model` | Waveform, target scene, noise and ADC model |
| `simulator/crates/radar-dsp` | FFT, windows, integration, CFAR and detections |
| `simulator/crates/radar-validation` | Scenarios, metrics and command-line tools |
| `simulator/crates/radar-gui` | Desktop interface and background processing |
| `simulator/experiments/s7` | Historical 0.1.0 experiment inputs, results and plots |
| `simulator/experiments/extraction-2026-12-05` | Current 0.1.1 comparison, controls, reports and plots |
| `examples` | A saved scenario and example JSON reports |
| `docs/images` | Screenshots of the accepted application |
| `PROVENANCE.json` | Original source revisions and file hashes |

See the [current validation notes](docs/checkpoints/simulator-extraction-20261205.md) and the [Ukrainian user guide](simulator/USER-GUIDE-uk.md) for interpretation of results. Scenario JSON and result-report JSON have different purposes: open `examples/custom-scenario.json` as a scenario; the `final-*.json` files are exported reports.

## Cite this software

Savchenko, D. (2026). *FMCW Radar Simulator* (Version 0.1.1) [Computer software]. https://github.com/savaxn04/fmcw-radar-simulator/releases/tag/v0.1.1

Machine-readable citation metadata is in [CITATION.cff](CITATION.cff). Cite a tagged release to identify the version used in an experiment or thesis.

## License information

The author has not assigned a separate license to this project's original code. Third-party dependencies retain their own licenses; their notices are collected in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) and `THIRD_PARTY_LICENSES/`.
