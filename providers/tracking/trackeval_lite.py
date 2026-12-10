"""Thin reporting adapter over EdiT Rust MOT metrics and TrackEval parity.
No substitute for official preprocessing; metrics retain full precision.
"""
import argparse,json,math
from pathlib import Path
KEYS=('hota','idf1','deta','assa')
def summarize(metrics,baseline):
    if baseline not in metrics:raise ValueError('baseline missing')
    b=metrics[baseline];out={}
    for name,p in metrics.items():
        if not p.get('trackeval_parity'):raise ValueError('oracle mismatch: '+name)
        if any(not math.isfinite(p[k]) or not 0<=p[k]<=1 for k in KEYS):raise ValueError('metric range')
        t=p.get('temporal',{});c=p.get('continuity',t)
        tracks=sorted(t.get('tracks',[]),key=lambda x:(-x['missed'],-x['id_changes'],x['truth_id']))
        out[name]=dict(scores={k:p[k] for k in KEYS},delta_pp={k:100*(p[k]-b[k]) for k in KEYS},nonregression=all(p[k]>=b[k]-1e-9 for k in ('hota','idf1')),matched=c.get('matched_iou50'),missed=c.get('missed_iou50'),diagnostic_id_changes=c.get('matched_id_changes'),worst_tracks=tracks[:10],compute_ms=p.get('wall_ms'),evidence='TrackEval parity with native metrics')
    return dict(baseline=baseline,profiles=out,scope='per-sequence diagnostic, not global promotion; identity changes are diagnostic not CLEAR IDSW')
def main():
    p=argparse.ArgumentParser();p.add_argument('input',type=Path);p.add_argument('output',type=Path);p.add_argument('--baseline',default='multiscale_history');a=p.parse_args()
    r=json.loads(a.input.read_text());result={k:summarize(v['metrics'],a.baseline) for k,v in r['sequences'].items()}
    a.output.write_text(json.dumps(result,indent=2,allow_nan=False))
if __name__=='__main__':main()
