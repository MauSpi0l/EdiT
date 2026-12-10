"""Independent mathematical tests plus actual optional-provider helpers. No Rust/GPU execution."""
import json,tempfile,pathlib,subprocess,sys,os
import numpy as np
from scipy import signal
import audio_providers as ap,kinetic_type as kt,flow_roto as fr,hdr_stack as hs
P=pathlib.Path
rng=np.random.default_rng(87); report={}
# Independent implementation of the exact overlap-add spectral restoration rule.
def dsp(x,noise,db):
    N=1024;H=512;w=np.sqrt(.5-.5*np.cos(2*np.pi*(np.arange(N)+.5)/N));p=np.mean([np.abs(np.fft.fft(noise[i:i+N]*w))**2 for i in range(0,len(noise)-N+1,N)],axis=0);pad=np.r_[np.zeros(H),x,np.zeros(H+(-len(x)%H))];out=np.zeros_like(pad);gain=np.ones(N)
    for i in range(0,len(pad)-N+1,H):
        a=np.fft.fft(pad[i:i+N]*w);t=np.sqrt(np.maximum(10**(-db/10),1-p/np.maximum(np.abs(a)**2,1e-12)));gain=.25*gain+.75*t;out[i:i+N]+=np.fft.ifft(a*gain).real*w
    return out[H:H+len(x)]
n=48000*3+137;t=np.arange(n)/48000;clean=.17*np.sin(2*np.pi*513*t)*(.5+.5*np.sin(2*np.pi*2*t)**2);noise=rng.normal(0,.025,n);profile=rng.normal(0,.025,48000);x=clean+noise;unity=dsp(x,profile,0);y=dsp(x,profile,12);snr=lambda z:10*np.log10(np.mean(clean**2)/np.mean((z-clean)**2));report['dsp_independent']={'frames':n,'unity_max_error':float(np.max(np.abs(x-unity))),'snr_input_db':float(snr(x)),'snr_output_db':float(snr(y))};assert len(y)==n and np.max(np.abs(x-unity))<1e-12 and snr(y)>snr(x)
# Echo inverse known coefficient; no inference of room response.
a=rng.normal(0,.1,40000);d=480;g=.55;b=a.copy();b[d:]+=g*a[:-d];z=signal.lfilter([1],np.r_[1,np.zeros(d-1),g],b);report['echo_known']={'max_error':float(np.max(np.abs(a-z)))};assert np.max(np.abs(a-z))<1e-12
# Actual WPE-inspired implementation on synthetic temporally structured signal.
a=signal.sosfilt(signal.butter(3,[200,4000],btype='bandpass',fs=48000,output='sos'),rng.normal(0,.1,48000*2));a*=np.repeat(np.array([1,.1,.8,0,1,.1,.8,0]),12000);b=a.copy();b[1024:]+=.55*a[:-1024];b[1900:]+=.3*a[:-1900];z=ap.dereverb(b[:,None].astype('float32'))[:,0];report['wpe_actual']={'frames':len(z),'finite':bool(np.isfinite(z).all()),'input_error_rms':float(np.sqrt(np.mean((b-a)**2))),'output_error_rms':float(np.sqrt(np.mean((z-a)**2)))};assert len(z)==len(a) and np.isfinite(z).all()
# actual alignment validator accepts identity, rejects 240 sample shift
x=rng.normal(0,.08,(48000*2,1)).astype('float32');_,votes=ap.check_aligned(x,x.copy());report['alignment']={'identity_lags':votes};
try:ap.check_aligned(x,np.roll(x,240,axis=0));raise AssertionError('shift accepted')
except ValueError:report['alignment']['five_ms_rejected']=True
# actual optical flow, translation 3.25 x 2.5 px with bilinear resampling
import cv2
im=np.random.default_rng(3).integers(0,256,(128,128),dtype=np.uint8);im=cv2.GaussianBlur(im,(5,5),0);M=np.float32([[1,0,3.25],[0,1,2.5]]);b=cv2.warpAffine(im,M,(128,128));pts=np.float32([[[44.8,44.8]],[[70.4,51.2]],[[76.8,76.8]],[[51.2,83.2]]]);q=fr.track(im,b,pts);assert q is not None;err=float(np.max(np.linalg.norm(q-pts-[3.25,2.5],axis=2)));assert err<.25;report['flow_actual']={'vertices':4,'max_error_px':err}
font=os.getenv('DOUNO_TEST_FONT','/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf');styles=[kt.build(font,'PRODUCCIÓN 08',mode,180) for mode in ('rise','slide','rotate')];report['kinetic_actual']={'templates':len(styles),'layers_each':[len(s['motion']['layers']) for s in styles],'contours':sum(len(l['shape']['contours']) for l in styles[0]['motion']['layers'])};assert all(s['motion']['layers'] for s in styles)
# actual HDR multi-source render (source metadata explicitly declared).
def ff(*args):subprocess.run(['ffmpeg','-v','error','-nostdin','-y',*map(str,args)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
with tempfile.TemporaryDirectory() as temp:
 d=P(temp);sdr=d/'sdr.mp4';hdr=d/'hdr.mp4';out=d/'out.mp4';proof=d/'proof.ppm';ff('-f','lavfi','-i','color=white:s=160x90:r=30:d=1','-vf','setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709','-c:v','libx264','-x264-params','colorprim=bt709:transfer=bt709:colormatrix=bt709',sdr)
 vf='zscale=pin=709:tin=709:min=709:rin=limited:p=2020:t=linear:m=gbr:r=full:npl=100,format=gbrpf32le,exposure=exposure=3,zscale=pin=2020:tin=linear:min=gbr:rin=full:p=2020:t=smpte2084:m=2020_ncl:r=limited:npl=100,format=yuv420p10le';ff('-i',sdr,'-filter_threads',1,'-vf',vf,'-c:v','libx265','-x265-params','pools=2:frame-threads=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc','-color_range','tv',hdr)
 report['hdr_actual']=hs.process([(sdr,1.),(hdr,.5)],out,proof=proof);assert report['hdr_actual']['frames']==30 and proof.stat().st_size>0 and report['hdr_actual']['peak_before_tone_map_nits']>300
r=np.random.default_rng(33);t=np.arange(48000)/48000;h=.2*np.sin(2*np.pi*440*t);p=np.zeros(48000);p[::4000]=.8;x=np.stack([h+p,h+p],axis=1).astype('float32');a,b=ap.hpss(x);err=float(np.max(np.abs(a+b-x)));assert err<1e-5;report['hpss_actual']={'frames':len(a),'reconstruction_max_error':err,'harmonic_rms':float(np.sqrt(np.mean(a*a))),'percussive_rms':float(np.sqrt(np.mean(b*b)))}
print(json.dumps(report,indent=2));(P(__file__).parent.parent/'docs'/'probe-087.json').write_text(json.dumps(report,indent=2))
