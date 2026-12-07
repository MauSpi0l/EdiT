#!/usr/bin/env python3
"""Conformed HDR/SDR layer stack, common linear Rec.2020 in absolute nits.
Not a general timeline renderer. Constant opacity, aligned CFR sources, video-only.
"""
import argparse,json,os,pathlib,subprocess,tempfile,hashlib,contextlib
import numpy as np
FF=os.getenv('DOUNO_FFMPEG','ffmpeg'); FP=os.getenv('DOUNO_FFPROBE','ffprobe');P=pathlib.Path

def pq_encode(x):
    v=np.power(np.clip(x,0,10000)/10000,2610/16384);return np.power((3424/4096+2413/128*v)/(1+2392/128*v),2523/32)
def tone(x,peak,knee):
    y=np.einsum('c,chw->hw',np.array([.2627,.678,.0593],dtype=np.float32),x);d=np.maximum(0,y-knee);mapped=np.where(y<=knee,y,knee+(peak-knee)*d/(peak-knee+d));scale=np.minimum(mapped/np.maximum(y,1e-8),peak/np.maximum(np.max(x,axis=0),1e-8));return np.maximum(0,x*scale)
def metadata(path):
    m=json.loads(subprocess.check_output([FP,'-v','error','-select_streams','v:0','-count_frames','-show_streams','-of','json',str(path)]))['streams'][0];return m

def process(layers,out,peak=1000,knee=400,white=203,proof=None):
    if not 1<=len(layers)<=4 or not 100<=peak<=4000 or not 0<knee<peak or not 80<=white<=300:raise ValueError('invalid HDR settings')
    if out.exists() or (proof and proof.exists()):raise FileExistsError('new outputs required')
    ms=[metadata(p) for p,a in layers];m=ms[0];w,h=m['width'],m['height'];fps=m['r_frame_rate'];n=int(m['nb_read_frames']);
    if w*h>3840*2160 or w%2 or h%2 or fps not in ('24/1','30/1','60/1') or not 1<=n<=1800:raise ValueError('aligned CFR 24/30/60, even dimensions <=4K, 1800 frames maximum')
    if any((v['width'],v['height'],v['r_frame_rate'],v['avg_frame_rate'],int(v['nb_read_frames']))!=(w,h,fps,fps,n) or v.get('sample_aspect_ratio') not in (None,'1:1') or v.get('side_data_list') or v.get('color_range') not in ('tv','pc') for v in ms):raise ValueError('sources require equal preconformed geometry/rate/count, explicit range, no side data')
    # Check exact CFR timestamp increments, not just advertised average rate.
    for path,_ in layers:
        j=json.loads(subprocess.check_output([FP,'-v','error','-select_streams','v:0','-show_entries','frame=best_effort_timestamp_time','-of','json',str(path)]));ts=np.array([float(f['best_effort_timestamp_time']) for f in j['frames']]);
        if len(ts)!=n or abs(ts[0])>1e-5 or (n>1 and np.max(np.abs(np.diff(ts)-1/int(fps.split('/')[0])))>2e-5):raise ValueError('nonzero origin or VFR: conform first')
    size=w*h*3*4;out=out.resolve();hashes=[]
    for path,_ in layers:
        with open(path,'rb') as f:hashes.append(hashlib.file_digest(f,'sha256').hexdigest())
    with tempfile.TemporaryDirectory(dir=out.parent,prefix='.hdr-stack-') as stage, contextlib.ExitStack() as cleanup:
        tmp=P(stage)/'result.mp4';readers=[]
        def spawn(args,**kw):
            p=subprocess.Popen(args,**kw);cleanup.callback(lambda: (p.kill(),p.wait()) if p.poll() is None else None);return p
        for (path,alpha),v in zip(layers,ms):
            if not 0<=alpha<=1:raise ValueError('invalid opacity')
            tr,pr,mat=v.get('color_transfer'),v.get('color_primaries'),v.get('color_space');r='full' if v['color_range']=='pc' else 'limited'
            if (tr,pr,mat)==('bt709','bt709','bt709'):pin,tin,mi,scale='709','709','709',white
            elif tr=='smpte2084' and pr=='bt2020' and mat=='bt2020nc':pin,tin,mi,scale='2020',tr,'2020_ncl',100.
            else:raise ValueError('unsupported color metadata')
            vf=f'zscale=pin={pin}:tin={tin}:min={mi}:rin={r}:p=2020:t=linear:m=gbr:r=full:npl=100,format=gbrpf32le'
            readers.append((spawn([FF,'-v','error','-nostdin','-threads','1','-filter_threads','1','-noautorotate','-i',str(path),'-an','-vf',vf,'-fps_mode','passthrough','-f','rawvideo','-pix_fmt','gbrpf32le','-'],stdout=subprocess.PIPE),alpha,scale))
        vf='zscale=pin=2020:tin=smpte2084:min=gbr:rin=full:p=2020:t=smpte2084:m=2020_ncl:r=limited,format=yuv420p10le'
        enc=spawn([FF,'-v','error','-nostdin','-n','-f','rawvideo','-pix_fmt','gbrpf32le','-s',f'{w}x{h}','-r',fps,'-i','-','-filter_threads','1','-vf',vf,'-c:v','libx265','-preset','fast','-crf','18','-x265-params','pools=2:frame-threads=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc','-color_primaries','bt2020','-color_trc','smpte2084','-colorspace','bt2020nc','-color_range','tv',str(tmp)],stdin=subprocess.PIPE)
        peak_before=0.;proof_data=None
        for i in range(n):
            canvas=np.zeros((3,h,w),dtype=np.float32)
            for p,alpha,scale in readers:
                raw=p.stdout.read(size)
                if len(raw)!=size:raise ValueError('decoder premature EOF')
                x=np.frombuffer(raw,dtype='<f4').reshape(3,h,w)[[2,0,1]]*scale
                if not np.isfinite(x).all():raise ValueError('nonfinite source')
                canvas*=1-alpha;canvas+=x*alpha
            peak_before=max(peak_before,float(canvas.max()));mapped=tone(canvas,peak,knee);enc.stdin.write(pq_encode(mapped)[[1,2,0]].astype('<f4').tobytes())
            if i==0 and proof:
                # Same pre-encoding master; preview is a display transform, not identical to HDR display.
                rgb=np.einsum('ij,jhw->ihw',np.array([[1.660491,-.587641,-.072850],[-.124550,1.132900,-.008349],[-.018151,-.100579,1.118730]],dtype=np.float32),tone(mapped,100,60))/100
                rgb=np.clip(rgb,0,1);rgb=np.where(rgb<=.0031308,rgb*12.92,1.055*rgb**(1/2.4)-.055);proof_data=f'P6\n{w} {h}\n255\n'.encode()+np.rint(rgb.transpose(1,2,0)*255).astype('uint8').tobytes()
        enc.stdin.close();
        if enc.wait()!=0:raise ValueError('encode failed')
        for p,_,_ in readers:
            if p.stdout.read(1) or p.wait()!=0:raise ValueError('decoder frame count mismatch')
        v=metadata(tmp)
        if int(v['nb_read_frames'])!=n or v['color_transfer']!='smpte2084' or v['color_primaries']!='bt2020' or v['pix_fmt']!='yuv420p10le':raise ValueError('HDR output verification failed')
        for (path,_),expected in zip(layers,hashes):
            with open(path,'rb') as f:
                if hashlib.file_digest(f,'sha256').hexdigest()!=expected:raise ValueError('source changed')
        os.link(tmp,out)
        if proof:
            with open(proof,'xb') as f:f.write(proof_data)
        return {'frames':n,'layers':len(layers),'peak_before_tone_map_nits':peak_before,'output':'Rec.2020 PQ 10-bit','limits':'aligned CFR only, constant opacity, video only, display-referred common absolute nits; no HDR timeline graphs, metadata mastering or display calibration'}

def main():
    p=argparse.ArgumentParser();p.add_argument('--layer',nargs=2,action='append',required=True,metavar=('FILE','OPACITY'));p.add_argument('--out',type=P,required=True);p.add_argument('--proof',type=P);p.add_argument('--peak',type=float,default=1000);p.add_argument('--knee',type=float,default=400);p.add_argument('--white',type=float,default=203);a=p.parse_args();print(json.dumps(process([(P(p),float(o)) for p,o in a.layer],a.out,a.peak,a.knee,a.white,a.proof),indent=2))
if __name__=='__main__':main()
