#!/usr/bin/env python3
"""Optional offline pyramidal Lucas-Kanade vertex tracking. Input is an already conformed CFR clip.
Output roto keyframes relative to its first frame. Stops at first unreliable vertex, never invents hidden contours.
"""
import argparse,json,pathlib,subprocess,os
import cv2,numpy as np

def track(a,b,points):
    q,ok,err=cv2.calcOpticalFlowPyrLK(a,b,points,None,winSize=(21,21),maxLevel=3,criteria=(cv2.TERM_CRITERIA_EPS|cv2.TERM_CRITERIA_COUNT,30,.01))
    if q is None:return None
    back,ok2,_=cv2.calcOpticalFlowPyrLK(b,a,q,None,winSize=(21,21),maxLevel=3,criteria=(cv2.TERM_CRITERIA_EPS|cv2.TERM_CRITERIA_COUNT,30,.01))
    if back is None or not np.all(ok) or not np.all(ok2) or not np.isfinite(q).all() or np.max(np.linalg.norm(back-points,axis=2))>1.0:return None
    return q

def main():
    p=argparse.ArgumentParser();p.add_argument('input');p.add_argument('seed',help='JSON list of normalized vertices');p.add_argument('out');p.add_argument('--clip-id',type=int,required=True);p.add_argument('--fps',type=int,choices=[24,30,60],required=True);p.add_argument('--max-frames',type=int,default=900);a=p.parse_args()
    if not 2<=a.max_frames<=4096:raise ValueError('frame budget 2..4096')
    meta=json.loads(subprocess.check_output([os.getenv('DOUNO_FFPROBE','ffprobe'),'-v','error','-select_streams','v:0','-read_intervals',f'%+{(a.max_frames+2)/a.fps:.6f}','-show_entries','frame=best_effort_timestamp_time:stream=sample_aspect_ratio:stream_side_data=rotation','-of','json',a.input]));ts=np.array([float(f['best_effort_timestamp_time']) for f in meta['frames']]);st=meta['streams'][0]
    if len(ts)<2 or np.max(np.abs(np.diff(ts)-1/a.fps))>2e-5 or st.get('sample_aspect_ratio') not in ('1:1',None) or any(v.get('rotation',0)!=0 for v in st.get('side_data_list',[])):raise ValueError('requires preconformed CFR square-pixel unrotated clip')
    pts=np.asarray(json.loads(pathlib.Path(a.seed).read_text()),dtype=np.float32)
    if pts.ndim!=2 or pts.shape[1]!=2 or not 3<=len(pts)<=128 or not np.isfinite(pts).all() or np.min(pts)<0 or np.max(pts)>1:raise ValueError('invalid seed')
    cap=cv2.VideoCapture(a.input);ok,img=cap.read()
    if not ok:raise ValueError('cannot open first frame')
    h,w=img.shape[:2];scale=min(1,640/max(w,h));w,h=max(2,round(w*scale)),max(2,round(h*scale));dims=np.array([w-1,h-1],dtype=np.float32);pts=(pts*dims).reshape(-1,1,2);prev=cv2.cvtColor(cv2.resize(img,(w,h)),cv2.COLOR_BGR2GRAY);keys=[];stopped=None
    for f in range(min(a.max_frames,len(ts))):
        if f:
            ok,img=cap.read()
            if not ok:stopped=f;break
            cur=cv2.cvtColor(cv2.resize(img,(w,h)),cv2.COLOR_BGR2GRAY);q=track(prev,cur,pts)
            if q is None or np.any(q<0) or np.any(q>dims):stopped=f;break
            pts=q;prev=cur
        keys.append({'frame':f,'points':(pts[:,0,:]/dims).tolist()})
    cap.release();style={'layers':{str(a.clip_id):{'roto':{'keys':keys,'feather':.01}}}};report={'style':style,'last_accepted':keys[-1]['frame'],'stopped_at':stopped,'policy':'hold last accepted mask; inspect manually; no semantic segmentation','source_fps':a.fps}
    with open(a.out,'x',encoding='utf-8') as f:json.dump(report,f,indent=2)
if __name__=='__main__':main()
