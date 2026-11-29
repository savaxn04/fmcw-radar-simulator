"""Independent export/summary consistency checks. Run after plot_results.py."""
import csv
import hashlib
import json
import math
from pathlib import Path

root=Path(__file__).parent
data=root/"data"
read=lambda name:json.loads((data/name).read_text())
manifest=read("manifest.json")
assert (manifest["raw_samples"],manifest["valid_samples"],manifest["valid_indices_inclusive"])==(2500,2150,[340,2489])
suite=read("suite.json")
assert len(suite["runs"])==20
for r in suite["runs"]:
    a=r["summary"]["adc"]
    assert (a["raw_samples_per_ramp"],a["valid_samples_per_ramp"],a["valid_start_index"],a["valid_end_exclusive"])==(2500,2150,340,2490)
    assert r["summary"]["range_doppler_dimensions"]==[64,1076]
assert suite==json.loads((root/"evidence/s7-cli.json").read_text())
for key in ["true_positives","false_positives","false_negatives"]:
    assert sum(r["summary"]["metrics"][key] for r in suite["runs"])==suite["aggregate"][key]

trials=read("integration-trials.json"); summary=read("integration-summary.json")
assert len(trials)==864 and len(summary)==27
for s in summary:
    group=[t for t in trials if (t["snr_db"],t["noise_only"],t["mode"])==(s["snr_db"],s["noise_only"],s["mode"])]
    assert len(group)==32
    for short,long in [("tp","true_positives"),("fp","false_positives"),("fn","false_negatives")]:
        assert s[short]==sum(t["metrics"][long] for t in group)
    if not s["noise_only"]:assert s["pd"]==s["tp"]/32 and s["pd_ci_low"]<=s["pd"]<=s["pd_ci_high"]
    for t in group:
        assert t["evaluated_cells"]==67968
        assert len(t["seeds"])==t["accumulated_cpis"]
        assert t["accumulated_valid_samples"]==2150*64*t["accumulated_cpis"]

before=json.loads((root/"evidence/mvp-before.json").read_text())
after=json.loads((root/"evidence/mvp-after.json").read_text())
assert before["aggregate"]==after["aggregate"]
for a,b in zip(before["runs"],after["runs"]):
    assert a["summary"]["metrics"]==b["summary"]["metrics"]
    assert a["summary"]["detections"]==b["summary"]["detections"]
for name,digest in read("sha256.json").items():
    assert hashlib.sha256((data/name).read_bytes()).hexdigest()==digest,name
for suffix in ["svg","png"]:assert len(list((root/"plots").glob("*."+suffix)))==12
with (data/"scenario-targets.csv").open() as f:
    rows=list(csv.DictReader(f))
    assert sum(r["result"]=="MISSED" for r in rows)==suite["aggregate"]["false_negatives"]
    for r in rows:
        if r["result"]=="MISSED":assert not r["range_abs_error_m"] and not r["velocity_abs_error_m"]
        elif r["result"]=="DETECTED":
            error=abs(float(r["detected_range_m"])-float(r["expected_range_m"]))
            assert math.isclose(error,float(r["range_abs_error_m"]),abs_tol=2e-12)
print("PASS: approved metadata; CLI/export identity; 864 trials; summary counts; legacy detections unchanged; CSV errors/nulls; hashes; 12 SVG + 12 PNG")
