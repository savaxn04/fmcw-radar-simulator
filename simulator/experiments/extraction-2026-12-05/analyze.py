"""Verify the fixed suite, preserve historical evidence, export thesis artifacts."""
import csv
import hashlib
import json
import subprocess
import sys
from pathlib import Path
import numpy as np
import matplotlib
matplotlib.use('Agg')
import matplotlib.pyplot as plt

ROOT = Path(__file__).resolve().parents[3]
HERE = Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(__file__).resolve().parent
OLD = ROOT / 'simulator/experiments/s7'
before = json.loads((OLD/'data/suite.json').read_text())
after = json.loads((HERE/'s7.json').read_text())
audit = json.loads((HERE/'paired-audit.json').read_text())
paired = {r['id']: r for r in audit['rows']}
assert len(before['runs']) == len(after['runs']) == 20
table = []
for old, new in zip(before['runs'], after['runs']):
    for key in ('scenario_id','noise_seed','effective_request','criteria'):
        assert old[key] == new[key], (key, old['scenario_id'])
    control = paired[old['scenario_id']]
    assert control['before'] == old['summary']['metrics']
    assert control['before_detections'] == old['summary']['detections']
    assert control['after'] == new['summary']['metrics']
    assert control['after_detections'] == new['summary']['detections']
    row = {'scenario_id': old['scenario_id']}
    for label, run in [('before',old),('after',new)]:
        row[label+'_pass'] = run['validation']['passed']
        for key in ('true_positives','false_positives','false_negatives',
                    'mean_absolute_apparent_range_error_m','mean_absolute_velocity_error_m_s'):
            row[label+'_'+key] = run['summary']['metrics'][key]
    table.append(row)
with (HERE/'before-after-20.csv').open('w',newline='',encoding='utf-8') as f:
    writer=csv.DictWriter(f,fieldnames=list(table[0]));writer.writeheader();writer.writerows(table)

controls = [r for r in audit['rows'] if not r['id'].startswith('s7-')]
valid = [r for r in controls if 'after' in r]
assert len(controls)==54 and len(valid)==52
assert all(r['after']['false_positives']<=r['before']['false_positives'] for r in valid)
assert all(r['after']['true_positives']>=r['before']['true_positives'] for r in valid)
assert all(r['after']==r['before'] for r in valid if r['id'].startswith('noise-'))

historical = {}
for file in sorted(OLD.rglob('*')):
    if not file.is_file() or file.suffix not in ('.json','.csv','.svg','.png'): continue
    relative=file.relative_to(ROOT).as_posix()
    committed=subprocess.check_output(['git','show','v0.1.0:'+relative],cwd=ROOT)
    digest=hashlib.sha256(file.read_bytes()).hexdigest()
    if committed.startswith(b'version https://git-lfs.github.com/spec/v1'):
        expected=committed.decode().split('oid sha256:')[1].splitlines()[0]
    else: expected=hashlib.sha256(committed).hexdigest()
    assert digest==expected,relative
    historical[relative]=digest

suite=[paired[r['scenario_id']] for r in before['runs']]
timing={label:sum(r['synthesis_seconds']+r[label+'_detection_seconds'] for r in suite) for label in ('before','after')}
timing.update({label+'_detection_only_seconds':sum(r[label+'_detection_seconds'] for r in suite) for label in ('before','after')})
summary={'version':'0.1.1','before':before['aggregate'],'after':after['aggregate'],
         'controls':{'total':54,'executed':52,'expected_envelope_rejections':2,
                     'noise_seed_count':8,'noise_amplitudes':[0,0.003,0.01],
                     'before':{k:sum(r['before'][k] for r in valid) for k in ('true_positives','false_positives','false_negatives')},
                     'after':{k:sum(r['after'][k] for r in valid) for k in ('true_positives','false_positives','false_negatives')}},
         'paired_runtime_seconds':timing,'historical_hashes':historical}
(HERE/'verification.json').write_text(json.dumps(summary,indent=2)+'\n',encoding='utf-8')

plt.rcParams.update({'font.family':'DejaVu Sans','font.size':10,'svg.hashsalt':'fmcw-extraction-011'})
for name in ('range','doppler'):
    row=paired['s7-adjacent-'+name]; cuts=row['cuts']
    power=np.asarray(cuts['power']); ra=np.asarray(cuts['range_axis_m']); va=np.asarray(cuts['velocity_axis_m_s'])
    fig,axes=plt.subplots(1,2,figsize=(10,4),layout='constrained')
    for ax,label,title in zip(axes,('before','after'),('v0.1.0 — NMS','v0.1.1 — verified pair')):
        if name=='range':
            values=power[32];x=ra; axis='Apparent range [m]'
        else:
            values=power[:,5];x=va; axis='Radial velocity [m/s]'
        db=10*np.log10(np.maximum(values,1e-12))
        ax.plot(x,db,'o-',ms=3,label='Same simulated spectrum')
        for i,d in enumerate(row[label+'_detections']):
            pos=d['range_m'] if name=='range' else d['radial_velocity_m_s']
            ax.axvline(pos,color='tab:red',ls='--',label='Detection' if i==0 else None)
        positions=[t['apparent_range_m'] if name=='range' else t['velocity_m_s'] for t in row['truth']]
        ax.scatter(positions,[.035]*len(positions),marker='D',s=28,color='tab:green',transform=ax.get_xaxis_transform(),label='Expected coordinate',zorder=5)
        ax.set(title=title,xlabel=axis,ylabel='Power [dB re 1 relative unit²]',ylim=(-80,5))
        if name=='doppler':ax.set_xlim(2.5,7)
        ax.grid(alpha=.25);ax.legend(fontsize=8)
    for ext in ('svg','png'):fig.savefig(HERE/f'adjacent-{name}.{ext}',dpi=300,metadata={'Date':None} if ext=='svg' else None)
    plt.close(fig)
fig,ax=plt.subplots(figsize=(7,4),layout='constrained')
labels=['Passed scenarios','TP','FP','FN'];x=np.arange(4)
for i,(label,report) in enumerate([('v0.1.0',before),('v0.1.1',after)]):
    values=[report['aggregate'][k] for k in ('passed_runs','true_positives','false_positives','false_negatives')]
    bars=ax.bar(x+(i-.5)*.35,values,.35,label=label);ax.bar_label(bars)
ax.set_xticks(x,labels);ax.set_ylabel('Count in the same 20 scenarios');ax.set_ylim(0,30);ax.legend()
for ext in ('svg','png'):fig.savefig(HERE/f'before-after-summary.{ext}',dpi=300,metadata={'Date':None} if ext=='svg' else None)
plt.close(fig)
print(json.dumps({k:v for k,v in summary.items() if k!='historical_hashes'},indent=2))
print('Historical files preserved:',len(historical))
