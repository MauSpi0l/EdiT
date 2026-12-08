"""Generate known flash/click signals and measure a supplied real capture.
No synthetic measurement is labeled physical. Python stdlib + external FFmpeg.
"""
import argparse, json, math, statistics, subprocess, wave, struct
from pathlib import Path
def run(args):return subprocess.run(args,check=True,capture_output=True,timeout=180).stdout
def generate(out,seconds):
 if out.exists():raise SystemExit("Choose a new MP4")
 # White frame and 10 ms pulse every 2s, first at 1s.
 video="color=c=black:s=640x360:r=30:d="+str(seconds)
 vf="drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='eq(mod(n,60),30)'"
 audio="aevalsrc=0.65*sin(2*PI*1000*t)*between(mod(t,2),1,1.0099):s=48000:d="+str(seconds)
 run(["ffmpeg","-hide_banner","-loglevel","error","-nostdin","-n","-f","lavfi","-i",video,"-f","lavfi","-i",audio,"-vf",vf,"-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-b:a","192k","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv",str(out)])
def measure(src,physical):
 # Preserve actual decoded frame PTS using ffprobe rather than assume CFR.
 # A decoded 1x1 gray pixel per presented frame estimates global luminance.
 info=json.loads(run(["ffprobe","-v","error","-show_streams","-show_format","-of","json",str(src)]))
 duration=float(info["format"]["duration"])
 if not 0<duration<=120:raise SystemExit("Capture duration must be 0–120 seconds")
 frames=json.loads(run(["ffprobe","-v","error","-select_streams","v:0","-show_frames","-show_entries","frame=best_effort_timestamp_time","-of","json",str(src)]))["frames"]
 pts=[float(f["best_effort_timestamp_time"]) for f in frames]
 pixels=run(["ffmpeg","-v","error","-nostdin","-i",str(src),"-map","0:v:0","-an","-vf","scale=1:1,format=gray","-fps_mode","passthrough","-f","rawvideo","-"])
 if len(pixels)!=len(pts):raise SystemExit("Video PTS mismatch")
 audio=run(["ffmpeg","-v","error","-nostdin","-i",str(src),"-map","0:a:0","-vn","-ac","1","-ar","48000","-f","s16le","-"])
 astream=next(s for s in info["streams"] if s["codec_type"]=="audio")
 origin=float(astream.get("start_time","0"))
 flash=[t for i,t in enumerate(pts) if pixels[i]>180 and (i==0 or pixels[i-1]<=180)]
 samples=struct.iter_unpack("<h",audio);pulse=[];last=-48000
 for i,(x,) in enumerate(samples):
  if abs(x)>5000 and i-last>24000:pulse.append(origin+i/48000);last=i
 # Reject ambiguous alignment instead of silently pairing distant events.
 offsets=[];used=set()
 for v in flash:
  choices=[(abs(a-v),k,a) for k,a in enumerate(pulse) if k not in used and abs(a-v)<=.5]
  if choices:
   _,k,a=min(choices);used.add(k);offsets.append((a-v)*1000)
 if len(offsets)<3:raise SystemExit("Need >=3 matched flash/click events; check exposure, framing, capture audio and thresholds")
 delta=[b-a for a,b in zip(pts,pts[1:]) if b>a]
 return {"schema":1,"capture_declared_physical":physical,"physical_certified":False,"events":len(offsets),"audio_minus_video_ms":offsets,"median_offset_ms":statistics.median(offsets),"max_abs_offset_ms":max(map(abs,offsets)),"offset_change_ms":offsets[-1]-offsets[0],"capture_fps":1/statistics.median(delta),"capture_fps_is_editor_fps":False,"limitations":"Capture device A/V offset must be independently calibrated; global threshold and camera frame period limit accuracy. Capture FPS is not editor FPS."}
if __name__=="__main__":
 p=argparse.ArgumentParser();sub=p.add_subparsers(dest="cmd",required=True)
 g=sub.add_parser("generate");g.add_argument("output",type=Path);g.add_argument("--seconds",type=int,default=12)
 m=sub.add_parser("measure");m.add_argument("input",type=Path);m.add_argument("--physical-capture",action="store_true")
 a=p.parse_args()
 if a.cmd=="generate":
  if not 8<=a.seconds<=120:raise SystemExit("8–120 seconds required")
  generate(a.output,a.seconds)
 else:print(json.dumps(measure(a.input,a.physical_capture),indent=2))
