# Simulator workspace

See the [repository README](../README.md) for the current Windows release, build commands, validation results and citation. The [Ukrainian user guide](USER-GUIDE-uk.md) describes the English application interface.

The active preset is S7: finite triangular ramps, a 175 MHz sweep, and 2500 RAW / 2150 VALID samples per ramp. S2–S6 documents preserve the earlier model development and apply only where explicitly compatible with the current S7 implementation. See [current validation notes](../docs/checkpoints/simulator-extraction-20261205.md).

From this directory:

```sh
cargo run --release --locked -p radar-gui
cargo test --workspace --locked
cargo run --release --locked -p radar-validation --bin radar-run -- s7 --output s7-report.json
```

Model details: [motion](S2-model.md), [noise and ADC](S3-model.md), [detection](S4-detection.md), [engine API](S5-engine.md), [desktop architecture](S6-desktop.md), [historical headless contract](HEADLESS-CONTRACT.md).
