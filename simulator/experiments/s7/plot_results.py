"""Render only exported Rust evidence; no synthetic/cosmetic detection results.
Usage: python experiments/s7/plot_results.py [data-directory]
Requires numpy and matplotlib. Outputs vector SVG, 300-dpi PNG, summary CSV/JSON.
"""
import csv
import hashlib
import json
from pathlib import Path
import sys
import numpy as np
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

ROOT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent / "data"
OUT = ROOT.parent / "plots"
OUT.mkdir(exist_ok=True)
plt.rcParams.update({"font.family": "DejaVu Sans", "font.size": 10,
    "axes.spines.top": False, "axes.spines.right": False, "axes.grid": True,
    "grid.alpha": .2, "svg.hashsalt": "radar-s7", "savefig.dpi": 300})

def read(name):
    with (ROOT / name).open(encoding="utf-8") as f:
        return list(csv.DictReader(f))

def save(fig, name):
    fig.savefig(OUT / (name + ".svg"), metadata={"Date": None}, bbox_inches="tight")
    svg=OUT/(name+".svg")
    svg.write_bytes(b"\n".join(line.rstrip() for line in svg.read_bytes().splitlines())+b"\n")
    fig.savefig(OUT / (name + ".png"), bbox_inches="tight")
    plt.close(fig)

def columns(name, *cols):
    data = read(name)
    return [np.array([float(r[c]) for r in data]) for c in cols]

manifest = json.loads((ROOT / "manifest.json").read_text())
example = json.loads((ROOT / "example.json").read_text())
t, tx, rx = columns("waveform.csv", "time_us", "tx_frequency_ghz", "delayed_frequency_ghz")
fig, ax = plt.subplots(figsize=(7, 3.6), layout="constrained")
ax.plot(t, tx, label="TX"); ax.plot(t, rx, "--", label="Delayed TX at initial range")
for a, b in [(6.8, 49.8), (61.8, 104.8)]: ax.axvspan(a, b, alpha=.1, color="green")
ax.set(xlabel="Time (µs)", ylabel="Instantaneous frequency (GHz)", title="Triangular FMCW: 175 MHz / 50 µs, 5 µs endpoint holds")
ax.legend(fontsize=8); save(fig, "01-fmcw-waveform")

t, x = columns("beat.csv", "fast_time_us", "real_if")
fig, axes = plt.subplots(2, 1, figsize=(7, 5), layout="constrained")
axes[0].plot(t, x, lw=.4); axes[0].axvspan(0, 6.8, color="red", alpha=.15)
axes[0].axvspan(49.8, 50, color="red", alpha=.15)
axes[0].set(title="RAW real IF; shaded samples excluded from DSP", ylabel="Relative amplitude")
sel=(t>=6.8)&(t<=7.2); axes[1].plot(t[sel], x[sel], ".-", ms=3)
axes[1].set(xlabel="Fast time from physical ramp start (µs)", ylabel="Relative amplitude",title="Start of VALID window (no timestamp reset)")
save(fig,"02-beat-signal")

r,a=columns("range-fft.csv","range_m","amplitude")
fig,ax=plt.subplots(figsize=(7,3.6),layout="constrained")
ax.plot(r,20*np.log10(np.maximum(a,1e-15))); ax.set(xlim=(0,1000),xlabel="Apparent range (m)",ylabel="Amplitude (dB re 1 relative unit)",title="Range FFT: 2150 VALID samples, periodic Hann")
save(fig,"03-range-fft")
v,a=columns("doppler.csv","velocity_m_s","amplitude")
fig,ax=plt.subplots(figsize=(7,3.6),layout="constrained")
ax.plot(v,20*np.log10(np.maximum(a,1e-15)),".-",ms=3)
ax.axvline(example["request"]["scene"]["targets"][0]["radial_velocity_m_s"],color="black",ls="--",label="Input velocity")
ax.set(xlabel="Receding velocity (m/s)",ylabel="Amplitude (dB re 1)",title="Doppler FFT at peak range: 64 same-slope chirps / 110 µs PRI")
ax.legend(fontsize=8); save(fig,"04-doppler-spectrum")

ra=np.array(example["range_axis_m"]); va=np.array(example["velocity_axis_m_s"]); power=np.array(example["power"])
fig,ax=plt.subplots(figsize=(7,4.5),layout="constrained")
im=ax.pcolormesh(ra,va,10*np.log10(np.maximum(power,1e-30)),shading="nearest",cmap="viridis",rasterized=True)
ax.set(xlim=(0,1000),xlabel="Apparent range (m)",ylabel="Receding velocity (m/s)",title="Range–Doppler power: seeded noisy moving target")
fig.colorbar(im,ax=ax,label="Power (dB re 1 relative unit²)"); save(fig,"05-range-doppler")
fig,ax=plt.subplots(figsize=(7,4.2),layout="constrained")
h=example["cfar_hits"]
ax.scatter([ra[z["bin"]] for z in h],[va[z["row"]] for z in h],s=14,label="CA-CFAR cells")
d=example["detections"]
ax.scatter([z["range_m"] for z in d],[z["radial_velocity_m_s"] for z in d],s=90,facecolors="none",edgecolors="red",label="Consolidated detections")
ax.set(xlim=(0,1000),ylim=(va.min(),va.max()),xlabel="Apparent range (m)",ylabel="Receding velocity (m/s)",title="2D CA-CFAR and peak suppression (nominal Pfa = 10⁻⁵)")
ax.legend(fontsize=8);save(fig,"06-cfar-map")

rows=read("scenario-targets.csv"); matched=[r for r in rows if r["detected_range_m"]]
for name,expected,detected,label in [("07-detected-expected-range","expected_range_m","detected_range_m","Apparent range (m)"),("08-detected-expected-velocity","expected_velocity_m_s","detected_velocity_m_s","Velocity (m/s)")]:
    x=np.array([float(r[expected]) for r in matched]); y=np.array([float(r[detected]) for r in matched])
    fig,ax=plt.subplots(figsize=(5,4.4),layout="constrained");ax.scatter(x,y,s=25)
    lo=min(x.min(),y.min());hi=max(x.max(),y.max());ax.plot([lo,hi],[lo,hi],"--",c="black",lw=1)
    ax.set(xlabel="Expected "+label.lower(),ylabel="Detected "+label.lower(),title=f"Matched targets only (n = {len(matched)})")
    save(fig,name)

for name,key,label in [("09-range-error","range_abs_error_m","Absolute apparent-range error (m)"),("10-velocity-error","velocity_abs_error_m","Absolute velocity error (m/s)")]:
    targets=[r for r in rows if r["input_range_m"]]
    fig,ax=plt.subplots(figsize=(7,8),layout="constrained")
    labels=[r["scenario_id"].removeprefix("s7-")+":"+r["target_index"] for r in targets]
    for i,row in enumerate(targets):
        if row[key]: ax.plot(float(row[key]),i,"o",color="#2675a9",ms=4)
        else: ax.text(.02,i,"MISSED",va="center",fontsize=8,color="#b14525")
    ax.set(yticks=range(len(labels)),yticklabels=labels,xlabel=label,title="All target rows; misses have no error estimate")
    ax.set_ylim(len(targets)-.5,-.5);save(fig,name)

trials=json.loads((ROOT/"integration-trials.json").read_text())
def wilson(k,n):
    z=1.959963984540054;p=k/n;den=1+z*z/n
    center=(p+z*z/(2*n))/den;half=z*np.sqrt(p*(1-p)/n+z*z/(4*n*n))/den
    return float(center-half),float(center+half)

summary=[]
for noise in [False,True]:
    for snr in sorted(set(t["snr_db"] for t in trials if t["noise_only"]==noise)):
        for mode in ["Baseline","Coherent","Noncoherent"]:
            group=[t for t in trials if t["noise_only"]==noise and t["snr_db"]==snr and t["mode"]==mode]
            n=len(group);tp=sum(t["metrics"]["true_positives"] for t in group);fn=sum(t["metrics"]["false_negatives"] for t in group)
            fp=sum(t["metrics"]["false_positives"] for t in group)
            def mean(key):
                vals=[t["metrics"][key] for t in group if t["metrics"][key] is not None]
                return float(np.mean(vals)) if vals else None
            ci=wilson(tp,n) if not noise else (None,None)
            summary.append(dict(snr_db=snr,noise_only=noise,mode=mode,trials=n,tp=tp,fp=fp,fn=fn,
                pd=tp/n if not noise else None,pd_ci_low=ci[0],pd_ci_high=ci[1],fp_per_trial=fp/n,
                range_mae_m=mean("mean_absolute_apparent_range_error_m"),velocity_mae_m_s=mean("mean_absolute_velocity_error_m_s"),
                raw_cell_false_alarm_fraction=sum(t["raw_cfar_hits"] for t in group)/sum(t["evaluated_cells"] for t in group) if noise else None,
                mean_map_power=float(np.mean([t["mean_map_power"] for t in group]))))
(ROOT/"integration-summary.json").write_text(json.dumps(summary,indent=2)+"\n",newline="\n")
with (ROOT/"integration-summary.csv").open("w",newline="") as f:
    w=csv.DictWriter(f,fieldnames=list(summary[0]),lineterminator="\n");w.writeheader();w.writerows(summary)

colors={"Baseline":"#52657a","Coherent":"#137d63","Noncoherent":"#c56b24"}
fig,axes=plt.subplots(2,1,figsize=(7,6),layout="constrained")
for mode,col in colors.items():
    g=[s for s in summary if not s["noise_only"] and s["mode"]==mode]; x=[s["snr_db"] for s in g]
    axes[0].plot(x,[s["pd"] for s in g],"o-",label=mode,color=col)
    axes[0].fill_between(x,[s["pd_ci_low"] for s in g],[s["pd_ci_high"] for s in g],alpha=.13,color=col)
    axes[1].plot(x,[s["fp_per_trial"] for s in g],"o-",label=mode,color=col)
axes[0].set(ylabel="Empirical Pd (32 trials)",ylim=(-.02,1.02),title="Phase-aligned CPI replay experiment; 95% Wilson intervals")
axes[0].legend();axes[1].set(xlabel="Input sample-domain SNR (dB)",ylabel="False positives per trial")
save(fig,"11-snr-detection")

fig,axes=plt.subplots(2,2,figsize=(8,6),layout="constrained")
for mode,col in colors.items():
    g=[s for s in summary if not s["noise_only"] and s["mode"]==mode]; x=[s["snr_db"] for s in g]
    for ax,key,label in zip(axes.flat,["pd","fp_per_trial","range_mae_m","velocity_mae_m_s"],["Empirical Pd","FP / trial","Matched range MAE (m)","Matched velocity MAE (m/s)"]):
        y=[np.nan if s[key] is None else s[key] for s in g]
        ax.plot(x,y,"o-",ms=3,label=mode,color=col);ax.set(xlabel="Input SNR (dB)",ylabel=label)
axes[0,0].legend(fontsize=8);fig.suptitle("One CPI vs four coherent / four noncoherent CPI replays")
save(fig,"12-integration-comparison")

files=sorted(p for p in ROOT.iterdir() if p.is_file() and p.name!="sha256.json")
(ROOT/"sha256.json").write_text(json.dumps({p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in files},indent=2)+"\n",newline="\n")
print(json.dumps({"figures":12,"formats":["SVG","PNG"],"summary_rows":len(summary),"noise_only":[s for s in summary if s["noise_only"]]},indent=2))
