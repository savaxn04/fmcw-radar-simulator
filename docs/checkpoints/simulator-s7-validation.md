# Current S7 validation

The public snapshot preserves the accepted numerical implementation. The active preset uses finite triangular ramps at 24.125 GHz, a 175 MHz sweep, 50 MS/s and 64 same-slope chirps. Each ramp contains 2500 RAW samples; the VALID interval is `[340, 2490)`.

The accepted software baseline passed 85 unit and integration tests. The separate 20-scenario S7 model batch satisfies 13 scenario criteria sets and reports TP24 / FP10 / FN4, with zero execution errors. The historical 16-scenario regression remains distinct from S7. A passing software test suite does not imply that every modeled detection criterion is satisfied.

Full example reports are in `examples/`; experiment data are in `simulator/experiments/s7/`. Missed targets remain misses, and their range/velocity errors remain absent rather than being replaced with zero. Original scenario thresholds and numerical processing are retained.

The CLI's exit code 2 indicates a completed validation report with unmet criteria. It must not be silently converted to a claim that all detection criteria passed.

These results concern synthetic scenes. They do not establish the sensitivity, calibrated false-alarm probability, or operating range of a hardware radar. Earlier S1–S6 documents are retained as model-development notes; their older 150 MHz preset and test counts do not describe the current preset.

Original private-project source identities and hashes of unchanged exported files are recorded in `PROVENANCE.json`. Public commits and release tags provide the independently accessible version identifiers for citation.
