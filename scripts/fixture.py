"""Synthetic, original 30 s audio and five 6 s videos. No external assets."""
import math, wave, struct, subprocess, pathlib, sys
root=pathlib.Path(sys.argv[1] if len(sys.argv)>1 else 'fixtures').resolve(); root.mkdir(parents=True,exist_ok=True); media=root/'media';media.mkdir(exist_ok=True)
sr=48000
with wave.open(str(root/'music.wav'),'wb') as w:
 w.setparams((1,2,sr,0,'NONE','not compressed'))
 data=bytearray()
 for i in range(sr*30):
  t=i/sr; beat=t%0.5; gain=0.55 if t<12 else 0.8 if t<24 else 0.45
  kick=math.sin(2*math.pi*65*beat)*math.exp(-beat*28)
  tick=math.sin(2*math.pi*2700*beat)*math.exp(-beat*100)
  bed=0.06*math.sin(2*math.pi*220*t)
  data.extend(struct.pack('<h',int(max(-1,min(1,gain*(0.6*kick+0.2*tick)+bed))*32767)))
 w.writeframes(data)
for j,color in enumerate(['0x293b62','0x884b43','0x305e52','0x694875','0xa18443']):
 # Testsrc2 moves continuously; hue and boxed frame vary by asset.
 subprocess.run(['ffmpeg','-v','error','-y','-f','lavfi','-i','testsrc2=size=640x360:rate=30:duration=6','-vf',f'hue=h={j*51},drawbox=x=12:y=12:w=616:h=336:color={color}:t=12','-an','-c:v','mpeg4','-q:v','5',str(media/f'clip{j+1}.mp4')],check=True)
print(root)
