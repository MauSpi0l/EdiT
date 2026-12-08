"""Generate synthetic media only, with explicit ffmpeg provider and no user input."""
from pathlib import Path
import subprocess,os
p=Path(__file__).resolve().parent/'fixtures';p.mkdir(exist_ok=True)
def run(name,args):
    dest=p/name
    if dest.exists(): raise SystemExit(f'Refusing overwrite: {dest}')
    subprocess.run([os.environ.get('FFMPEG','ffmpeg'),'-hide_banner','-loglevel','error','-nostdin','-n',*args,str(dest)],check=True)
run('demo.webm',['-f','lavfi','-i','testsrc2=size=640x360:rate=30','-f','lavfi','-i','sine=frequency=440:sample_rate=48000','-t','4','-c:v','libvpx','-b:v','450k','-c:a','libopus'])
run('tone.wav',['-f','lavfi','-i','sine=frequency=880:sample_rate=48000','-t','4','-ac','1','-c:a','pcm_s16le'])
run('demo.mp4',['-f','lavfi','-i','testsrc2=size=320x180:rate=30','-t','3','-c:v','libx264','-pix_fmt','yuv420p','-movflags','+faststart'])
