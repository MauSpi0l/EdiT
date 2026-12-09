"""Export native T01 box observations for external TrackEval evaluation.
Use same frame clock/geometry as annotations; no predicted boxes exported.
MOTChallenge format 10 columns. Does not compute official metrics."""
import argparse,json,math
from pathlib import Path

def export(report,w,h,frame_offset=1):
    if w<=0 or h<=0 or type(frame_offset)!=int:raise ValueError('geometry')
    lines=[];seen=set()
    for row in report['frames']:
        f=row['frame']+frame_offset
        if f<1:raise ValueError('MOT frames are one-based')
        for q in row['observations']:
            b=q['bbox']
            if b is None:continue
            k=(f,q['id'])
            if k in seen or q['id']<1 or len(b)!=4 or not all(math.isfinite(x) for x in b) or min(b[2:])<=0:raise ValueError('observation')
            seen.add(k)
            x,y,bw,bh=b
            lines.append(f"{f},{q['id']},{x*w:.6f},{y*h:.6f},{bw*w:.6f},{bh*h:.6f},{q['confidence']:.6f},-1,-1,-1")
    return '\n'.join(lines)+('\n' if lines else '')
def main():
    p=argparse.ArgumentParser();p.add_argument('report',type=Path);p.add_argument('output',type=Path);p.add_argument('--width',type=int,required=True);p.add_argument('--height',type=int,required=True);p.add_argument('--frame-offset',type=int,default=1);a=p.parse_args()
    with a.output.open('x') as f:f.write(export(json.loads(a.report.read_text()),a.width,a.height,a.frame_offset))
if __name__=='__main__':main()
