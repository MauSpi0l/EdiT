"""0.8.8 integrated SDR assembly provider. Python stdlib + FFmpeg; no network."""
import argparse, array, hashlib, json, math, os, pathlib, re, shutil, statistics, subprocess, tempfile, time, uuid
from pathlib import Path
VERSION='0.8.8'; FPS=30; SR=48000; SPF=SR//FPS
FF=os.environ.get('DOUNO_FFMPEG','ffmpeg'); FP=os.environ.get('DOUNO_FFPROBE','ffprobe')
PROFILES={'16:9':(1920,1080),'9:16':(1080,1920),'1:1':(1080,1080),'720p':(1280,720),'test':(320,180)}
TONES={'cine':(2.0,4.8,7.5),'balanced':(1.4,3.2,5.8),'hype':(.8,1.8,3.8),'calm':(2.5,5.5,9.0)}
LOOKS={'neutral':'','editorial':'eq=contrast=1.06:saturation=1.08','vivid':'eq=contrast=1.09:saturation=1.20','mono':'hue=s=0','warm':'colorbalance=rs=.025:bs=-.025:rm=.035:bm=-.025'}
TEMPLATES=('none','rise','slide','center')
class Cancelled(RuntimeError):pass
class Runner:
 def __init__(self,stop=lambda:False,log=lambda s:None):self.stop=stop;self.log=log
 def run(self,args,cwd=None):
  if self.stop():raise Cancelled('Cancelado')
  # Files, rather than pipes, avoid deadlock and cap retained diagnostics.
  with tempfile.TemporaryFile() as out,tempfile.TemporaryFile() as err:
   p=subprocess.Popen([str(v) for v in args],cwd=cwd,stdin=subprocess.DEVNULL,stdout=out,stderr=err,creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0))
   try:
    while p.poll() is None:
     if self.stop():p.terminate();raise Cancelled('Cancelado')
     time.sleep(.04)
   finally:
    if p.poll() is None:
     try:p.wait(timeout=2)
     except subprocess.TimeoutExpired:p.kill();p.wait()
   err.seek(0,2);err.seek(max(0,err.tell()-24000));e=err.read().decode('utf-8','replace');out.seek(0)
   if p.returncode:raise RuntimeError(f'{Path(str(args[0])).name}: {e[-4000:]}')
   return out.read(),e
 def ff(self,*args,cwd=None,verbose=False):return self.run([FF,'-hide_banner','-nostdin','-loglevel','info' if verbose else 'error','-y','-filter_threads','1','-filter_complex_threads','1',*args],cwd)
 def probe(self,path,count=False):
  b,_=self.run([FP,'-v','error',*(['-count_frames'] if count else []),'-show_streams','-show_format','-of','json',str(path)]);return json.loads(b)
def digest(path):
 h=hashlib.sha256()
 with open(path,'rb') as f:
  for b in iter(lambda:f.read(1024*1024),b''):h.update(b)
 return h.hexdigest()
def key(obj):return hashlib.sha256(json.dumps(obj,sort_keys=True,ensure_ascii=False,allow_nan=False).encode()).hexdigest()
def atomic_json(path,obj):
 p=Path(path);p.parent.mkdir(parents=True,exist_ok=True);tmp=p.with_name(p.name+'.'+uuid.uuid4().hex+'.tmp')
 try:
  with tmp.open('x',encoding='utf8') as f:json.dump(obj,f,ensure_ascii=False,indent=2,allow_nan=False);f.flush();os.fsync(f.fileno())
  os.replace(tmp,p)
 finally:tmp.unlink(missing_ok=True)
def new_project():return dict(schema=1,profile='16:9',tone='cine',music='',font='',look='neutral',fit='contain',music_gain=.22,normalize=True,clean_dialogue=True,shots=[])
def inspect(path,r):
 p=Path(path).resolve(strict=True);d=r.probe(p);v=next((s for s in d['streams'] if s['codec_type']=='video' and not s.get('disposition',{}).get('attached_pic')),None)
 if not v:raise ValueError(f'Sin video: {p.name}')
 if v.get('color_transfer') in ('smpte2084','arib-std-b67') or v.get('color_primaries') in ('bt2020','smpte432'):raise ValueError('HDR/gamut amplio: usar proveedor HDR especializado, no conversión SDR silenciosa')
 duration=float(v.get('duration',d['format'].get('duration',0)))
 if not math.isfinite(duration) or not 0<duration<=1800:raise ValueError('Duración no admitida (máximo 30 min por fuente)')
 return dict(path=str(p),available=math.floor(duration*FPS+1e-6),has_audio=any(s['codec_type']=='audio' for s in d['streams']),sha256=digest(p))
def music_features(path,r,folder):
 if not path:return [],[]
 raw=Path(folder)/'analysis.f32';r.ff('-i',path,'-vn','-ac','1','-ar','8000','-t','1800','-f','f32le',raw)
 rms=[]
 with raw.open('rb') as f:
  while True:
   b=f.read(400*4)
   if not b:break
   a=array.array('f');a.frombytes(b[:len(b)//4*4]);
   if os.sys.byteorder!='little':a.byteswap()
   if a:rms.append(math.sqrt(sum(x*x for x in a)/len(a)))
 raw.unlink();ref=max(.001,sorted(rms)[int(.9*(len(rms)-1))]) if rms else 1
 e=[min(1,x/ref) for x in rms];flux=[max(0,e[i]-e[i-1]) for i in range(1,len(e))];threshold=max(.08,statistics.median(flux)*3) if flux else 1
 accents=[round((i+1)*1.5) for i,x in enumerate(flux) if x>=threshold and (i==0 or x>=flux[i-1]) and (i==len(flux)-1 or x>=flux[i+1])]
 return e,accents
def plan(paths,music,tone,title,r,protect_audio=False):
 if tone not in TONES or not 1<=len(paths)<=500:raise ValueError('1–500 fuentes; estilo válido')
 assets=[inspect(p,r) for p in paths]
 if any(a['available']<1 for a in assets):raise ValueError('Fuente sin fotogramas suficientes')
 music=str(Path(music).resolve(strict=True)) if music else ''
 if music:
  info=r.probe(music);d=float(info['format']['duration']);
  if not any(s['codec_type']=='audio' for s in info['streams']) or not 0<d<=1800:raise ValueError('Música inválida o mayor de 30 min')
 with tempfile.TemporaryDirectory() as td:e,accents=music_features(music,r,td)
 low,base,high=TONES[tone];pos=0;shots=[]
 for i,a in enumerate(assets):
  energy=statistics.mean(e[min(len(e)-1,round(pos/1.5)):min(len(e),round(pos/1.5)+40)]) if e else .5
  keep=bool(protect_audio and a['has_audio']);opening=bool(title and i==0);closing=i==len(assets)-1
  minf=round(low*FPS);target=round((base+(0.5-energy)*(high-low)*.7)*FPS);maxf=round(high*FPS)
  reason='ritmo variable según energía acústica' if e else 'ritmo narrativo del perfil'
  if opening:minf=max(minf,round(3.2*FPS));target=max(target,minf);maxf=max(maxf,minf);reason+='; espacio para título'
  if closing:target=max(target,round(base*FPS));reason+='; cierre con permanencia'
  if keep:n=a['available'];reason='audio protegido: plano completo, sin cortes internos'
  else:
   n=min(a['available'],max(minf,min(maxf,target)));candidates=[b for b in accents if pos+minf<=b<=pos+min(maxf,a['available']) and abs(b-pos-n)<=round(.45*FPS)]
   if candidates and not opening and not closing:n=min(candidates,key=lambda b:abs(b-pos-n))-pos;reason+='; acento cercano'
   if n<minf:reason+='; fuente corta: revisar respiración'
  if opening and n<round(2.6*FPS):reason+='; título omitido: no hay tiempo de lectura';opening=False
  shots.append(dict(**a,id=key([i,a['sha256']])[:24],start=0,frames=n,locked=False,dialogue=keep,title=title if opening else '',template='rise' if opening else 'none',reason=reason));pos+=n
 p=new_project();p.update(music=music,tone=tone,shots=shots);validate(p);return p
def validate(p):
 if p.get('schema')!=1 or p['profile'] not in PROFILES or p['tone'] not in TONES or p['look'] not in LOOKS or p['fit'] not in ('contain','cover'):raise ValueError('Proyecto no compatible')
 p.setdefault('clean_dialogue',True)
 if not 0<=p['music_gain']<=1 or not isinstance(p['normalize'],bool) or not isinstance(p['clean_dialogue'],bool):raise ValueError('Configuración de audio inválida')
 shots=p['shots'];ids=set()
 if not 1<=len(shots)<=500 or sum(s['frames'] for s in shots)>1800*FPS:raise ValueError('Secuencia de 1–500 planos, máximo 30 min')
 for s in shots:
  if s['id'] in ids or any(type(s[k]) is not int for k in ('frames','start','available')) or s['frames']<1 or s['start']<0 or s['start']+s['frames']>s['available']:raise ValueError('Plano o intervalo inválido')
  ids.add(s['id'])
  if s['template'] not in TEMPLATES or len(s['title'])>80 or any(ord(c)<32 for c in s['title']):raise ValueError('Título inválido')
  if s['title'] and (s['template']=='none' or s['frames']<78):raise ValueError('Título necesita mínimo 2.6 segundos y plantilla')
  if s['dialogue'] and not s['has_audio']:raise ValueError('El plano no tiene audio')
 return p
def input_fingerprint(p):
 return key({'sources':[(s['path'],digest(s['path'])) for s in p['shots']], 'music':digest(p['music']) if p['music'] else '', 'font':digest(font_file(p)) if any(s['title'] for s in p['shots']) else ''})
def spectral_delay(r):
 with tempfile.TemporaryDirectory() as td:
  d=Path(td);x=array.array('f',[0.0])*48000;x[10000]=0.8
  if os.sys.byteorder!='little':x.byteswap()
  (d/'in.raw').write_bytes(x.tobytes());r.ff('-f','f32le','-ar',SR,'-ac','1','-i',d/'in.raw','-af','apad=pad_len=4800,afftdn=nr=10:nf=-45','-f','f32le',d/'out.raw');a=array.array('f');a.frombytes((d/'out.raw').read_bytes())
  if os.sys.byteorder!='little':a.byteswap()
  idx=max(range(len(a)),key=lambda i:abs(a[i]));delay=idx-10000
  if not 0<=delay<=4800 or abs(a[idx])<0.1:raise RuntimeError('No se pudo calibrar el retardo de limpieza espectral')
  return delay
def load_project(path):
 path=Path(path).resolve(strict=True);p=validate(json.loads(path.read_text(encoding='utf8')))
 def resolve(v):return str((path.parent/Path(v)).resolve()) if v else ''
 p['music']=resolve(p['music']);p['font']=resolve(p['font'])
 for s in p['shots']:s['path']=resolve(s['path'])
 return p
def font_file(p):
 if p.get('font'):return Path(p['font']).resolve(strict=True)
 for f in [Path(os.environ.get('WINDIR','C:/Windows'))/'Fonts'/'segoeui.ttf',Path('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'),Path('/System/Library/Fonts/Supplemental/Arial.ttf')]:
  if f.is_file():return f
 raise ValueError('Selecciona una tipografía TTF/OTF local')
def video_filter(p,s,w,h,folder):
 fit='decrease' if p['fit']=='contain' else 'increase';vf=f'fps={FPS},scale={w}:{h}:force_original_aspect_ratio={fit}:force_divisible_by=2,'+ (f'pad={w}:{h}:(ow-iw)/2:(oh-ih)/2' if fit=='decrease' else f'crop={w}:{h}')+',setsar=1'
 if LOOKS[p['look']]:vf+=','+LOOKS[p['look']]
 if s['title']:
  (folder/'title.txt').write_text(s['title'],encoding='utf8');shutil.copyfile(font_file(p),folder/'font.ttf');dur=s['frames']/FPS;end=min(dur,4.5);fade=.35
  # Smoothstep entry; fixed textfile path avoids interpolation of user text into filter syntax.
  t="min(1,max(0,t/0.5))";ease=f'({t})*({t})*(3-2*({t}))';alpha=f"if(lt(t,0.35),t/0.35,if(gt(t,{end-fade}),max(0,({end}-t)/0.35),1))"
  fs=max(10,min(round(h*.064),int(w*.76/max(1,len(s['title']))/0.70)));x=f'{w*.08:.2f}';y=f'{h*.79:.2f}'
  if s['template']=='rise':y+=f'+{h*.09:.2f}*(1-({ease}))'
  elif s['template']=='slide':x+=f'-{w*.10:.2f}*(1-({ease}))'
  elif s['template']=='center':x='(w-tw)/2';y='(h-th)/2'
  vf+=f",drawtext=fontfile=font.ttf:textfile=title.txt:expansion=none:fontsize={fs}:fontcolor=white:box=1:boxcolor=black@0.50:boxborderw={max(4,round(h*.014))}:x='{x}':y='{y}':alpha='{alpha}':enable='lt(t,{end})'"
 return vf+',format=yuv420p'
def verify_video(path,frames,w,h,r):
 info=r.probe(path,True);v=next(s for s in info['streams'] if s['codec_type']=='video')
 if int(v.get('nb_read_frames',0))!=frames or (v['width'],v['height'])!=(w,h):raise RuntimeError('Verificación de fotogramas o dimensiones fallida')
 return info
def cache_size(cache):return sum(f.stat().st_size for f in cache.glob('*/*') if f.is_file())
def render(p,out,cache,r=None,budget_mib=2048):
 cache=Path(cache).resolve();cache.mkdir(parents=True,exist_ok=True);lock=cache/'.render.lock'
 try:fd=os.open(lock,os.O_CREAT|os.O_EXCL|os.O_WRONLY)
 except FileExistsError:raise RuntimeError('Caché en uso: cierra la otra instancia; si se interrumpió abruptamente, verifica y elimina .render.lock')
 try:
  with os.fdopen(fd,'w') as f:f.write(str(os.getpid()))
  return _render(p,out,cache,r,budget_mib)
 finally:lock.unlink(missing_ok=True)
def _render(p,out,cache,r=None,budget_mib=2048):
 r=r or Runner();validate(p);out=Path(out).resolve();cache=Path(cache).resolve();cache.mkdir(parents=True,exist_ok=True);out.parent.mkdir(parents=True,exist_ok=True)
 if out.suffix.lower()!='.mp4' or out.exists():raise ValueError('Salida nueva .mp4 requerida (no sobrescribe)')
 if not 64<=budget_mib<=32768:raise ValueError('Presupuesto de caché inválido')
 budget=budget_mib*1048576;w,h=PROFILES[p['profile']];total=sum(s['frames'] for s in p['shots']);provider=r.run([FF,'-version'])[0].decode().splitlines()[0];segments=[];hits=0;checked={};delay=None;fingerprint=input_fingerprint(p);fontsha=digest(font_file(p)) if any(s['title'] for s in p['shots']) else ''
 for i,s in enumerate(p['shots']):
  if s['path'] not in checked:checked[s['path']]=digest(s['path'])
  if checked[s['path']]!=s['sha256']:raise ValueError('Fuente cambió desde la importación: '+s['path'])
  k=key(dict(v=VERSION,provider=provider,profile=p['profile'],look=p['look'],fit=p['fit'],font=fontsha if s['title'] else '',clean_dialogue=p['clean_dialogue'],shot={a:s[a] for a in ('sha256','start','frames','dialogue','title','template')}));folder=cache/k;folder.mkdir(exist_ok=True);v=folder/'video.mp4';a=folder/'audio.f32';manifest=folder/'ok.json';n=s['frames'];samples=n*SPF;reuse=False
  if manifest.exists() and v.exists() and a.exists():
   try:m=json.loads(manifest.read_text());reuse=m=={'video':digest(v),'audio':digest(a)} and a.stat().st_size==samples*8
   except (OSError,ValueError):pass
  if reuse:hits+=1;r.log(f'Plano {i+1}/{len(p["shots"])} · caché')
  else:
   r.log(f'Plano {i+1}/{len(p["shots"])} · render');manifest.unlink(missing_ok=True)
   if cache_size(cache)+samples*8>budget or shutil.disk_usage(cache).free<64*1048576:raise RuntimeError('Presupuesto de caché/disco agotado; limpiar caché o ampliar límite')
   with tempfile.TemporaryDirectory(dir=folder) as td:
    temp=Path(td);vf=video_filter(p,s,w,h,temp);start=f'{s["start"]/FPS:.9f}';dur=f'{n/FPS:.9f}'
    r.ff('-ss',start,'-i',s['path'],'-map','0:v:0','-an','-vf',vf,'-frames:v',n,'-c:v','libx264','-preset','veryfast','-crf','18','-threads','2','-pix_fmt','yuv420p','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709','-color_range','tv',temp/'video.mp4',cwd=temp)
    verify_video(temp/'video.mp4',n,w,h,r)
    if s['dialogue']:
     af='aresample=48000,highpass=f=80'
     if p['clean_dialogue']:
      if delay is None:delay=spectral_delay(r);r.log(f'Limpieza espectral · compensación {delay} muestras')
      af+=f',apad=pad_len={delay+4800},afftdn=nr=10:nf=-45,atrim=start_sample={delay},asetpts=PTS-STARTPTS'
     af+=f',equalizer=f=250:t=q:w=1:g=-2,acompressor=threshold=0.125:ratio=2:attack=10:release=120,apad,atrim=end_sample={samples}'
     r.ff('-ss',start,'-i',s['path'],'-map','0:a:0','-vn','-af',af,'-ac','2','-ar',SR,'-f','f32le',temp/'audio.f32')
    else:
     with (temp/'audio.f32').open('wb') as f:f.truncate(samples*8)
    if (temp/'audio.f32').stat().st_size!=samples*8:raise RuntimeError('Longitud de audio inesperada')
    if cache_size(cache)+(temp/'video.mp4').stat().st_size+samples*8>budget:raise RuntimeError('El plano excede el presupuesto de caché')
    os.replace(temp/'video.mp4',v);os.replace(temp/'audio.f32',a);atomic_json(manifest,{'video':digest(v),'audio':digest(a)})
  segments.append((v,a,n))
 # Assemble in sequential bounded-memory passes, never one decoder per clip.
 r.log('Ensamblando secuencia y mezcla');dur=total/FPS;samples=total*SPF
 if shutil.disk_usage(out.parent).free<samples*8+sum(v.stat().st_size for v,_,_ in segments)*2+64*1048576:raise RuntimeError('Espacio insuficiente para ensamblaje')
 with tempfile.TemporaryDirectory(dir=out.parent,prefix='.bym-') as td:
  temp=Path(td);lst=temp/'concat.txt';raw=temp/'dialogue.f32'
  # Paths are controlled relative symlinks? use copies/hardlinks with safe names; no escaped user paths in concat.
  with lst.open('w',encoding='ascii') as f,raw.open('wb') as dst:
   for i,(v,a,n) in enumerate(segments):
    name=f'shot{i:05}.mp4';target=temp/name
    try:os.link(v,target)
    except OSError:shutil.copyfile(v,target)
    f.write(f"file '{name}'\nduration {n/FPS:.12f}\n")
    with a.open('rb') as src:shutil.copyfileobj(src,dst,1024*1024)
  r.ff('-f','concat','-safe','1','-i',lst,'-map','0:v:0','-c','copy',temp/'video.mp4');verify_video(temp/'video.mp4',total,w,h,r)
  audio_args=['-f','f32le','-ar',SR,'-ac',2,'-i',raw];has_dialogue=any(s['dialogue'] for s in p['shots']);audible=has_dialogue or bool(p['music'])
  if p['music']:
   audio_args+=['-stream_loop','-1','-i',p['music']];fade=min(.5,dur/4);music=f'[1:a]aresample=48000,aformat=channel_layouts=stereo,atrim=end_sample={samples},volume={p["music_gain"]},afade=t=out:st={dur-fade}:d={fade}[m]'
   graph=music+(';[0:a]asplit[d][sc];[m][sc]sidechaincompress=threshold=0.035:ratio=6:attack=15:release=250[duck];[d][duck]amix=inputs=2:duration=first:normalize=0[mix]' if has_dialogue else ';[m][0:a]amix=inputs=2:duration=first:normalize=0[mix]')
  else:graph='[0:a]anull[mix]'
  r.ff(*audio_args,'-filter_complex',graph,'-map','[mix]','-t',f'{dur:.9f}','-ar',SR,'-ac','2','-c:a','pcm_f32le',temp/'mix.wav')
  norm={'status':'disabled_or_silent'};af='anull'
  if p['normalize'] and audible:
   _,err=r.ff('-i',temp/'mix.wav','-af','loudnorm=I=-16:TP=-1.5:LRA=11:print_format=json','-f','null','-',verbose=True);matches=re.findall(r'\{[^{}]*"input_i"[^{}]*\}',err,re.S)
   if not matches:raise RuntimeError('Medición de sonoridad no disponible')
   m=json.loads(matches[-1]);vals=[float(m[k]) for k in ('input_i','input_tp','input_lra','input_thresh','target_offset')]
   if all(math.isfinite(x) for x in vals):
    af=f'loudnorm=I=-16:TP=-1.5:LRA=11:measured_I={vals[0]}:measured_TP={vals[1]}:measured_LRA={vals[2]}:measured_thresh={vals[3]}:offset={vals[4]}:linear=true';norm={'status':'applied','input_lufs':vals[0]}
   else:norm={'status':'silent_or_unmeasurable'}
  final=temp/'final.mp4';r.ff('-i',temp/'video.mp4','-i',temp/'mix.wav','-map','0:v:0','-map','1:a:0','-c:v','copy','-af',af+f',aresample=48000,apad,atrim=end_sample={samples}','-c:a','aac','-b:a','192k','-movflags','+faststart',final)
  info=verify_video(final,total,w,h,r);audio=next(s for s in info['streams'] if s['codec_type']=='audio');vd=float(next(s for s in info['streams'] if s['codec_type']=='video')['duration']);ad=float(audio['duration'])
  if abs(vd-dur)>1/FPS+.002 or abs(ad-dur)>.04:raise RuntimeError(f'Duración de salida no coincide {vd}/{ad}/{dur}')
  if norm['status']=='applied':
   _,err=r.ff('-i',final,'-vn','-af','loudnorm=I=-16:TP=-1.5:LRA=11:print_format=json','-f','null','-',verbose=True);m=json.loads(re.findall(r'\{[^{}]*"input_i"[^{}]*\}',err,re.S)[-1]);norm.update(output_lufs=float(m['input_i']),output_dbtp=float(m['input_tp']));norm['status']='verified' if abs(norm['output_lufs']+16)<=1 and norm['output_dbtp']<=-1.3 else 'outside_target'
  # Atomic no-overwrite publication on same filesystem. Failure leaves existing files untouched.
  if r.stop():raise Cancelled('Cancelado')
  if input_fingerprint(p)!=fingerprint:raise RuntimeError('Una fuente cambió durante el render')
  os.link(final,out)
 return dict(version=VERSION,provider=provider,frames=total,duration=dur,dimensions=[w,h],audio_seconds=ad,video_seconds=vd,cache_hits=hits,shots=len(segments),normalization=norm,spectral_delay_samples=delay,input_fingerprint=fingerprint,sha256=digest(out))
def batch(jobs,r,report_path=None):
 if not isinstance(jobs,list) or not 1<=len(jobs)<=1000:raise ValueError('Cola de 1–1000 trabajos')
 previous={}
 if report_path and Path(report_path).is_file():
  previous={v.get('job_key'):v for v in json.loads(Path(report_path).read_text(encoding='utf8')) if v.get('status')=='ok'}
 results=[]
 for i,j in enumerate(jobs):
  if r.stop():break
  job_key=None
  try:
   p=load_project(j['project']);job_key=key({'job':j,'project':p,'sources':input_fingerprint(p),'version':VERSION});old=previous.get(job_key);out=Path(j['out']);r.log(f'Lote {i+1}/{len(jobs)}')
   if old and out.is_file() and digest(out)==old['report']['sha256']:
    results.append({**old,'resumed':True})
   else:results.append({'project':j['project'],'job_key':job_key,'status':'ok','report':render(p,out,j['cache'],r,j.get('budget_mib',2048))})
  except Cancelled:break
  except Exception as e:results.append({'project':j.get('project') if isinstance(j,dict) else None,'job_key':job_key,'status':'error','error':str(e)})
  if report_path:
   seen={v.get('job_key') for v in results};atomic_json(report_path,results+[v for k,v in previous.items() if k not in seen])
 return results
def native_render(project,style,out,r,exe=None):
 # Explicit bridge; do not silently substitute a simpler provider for an unsupported project.
 root=Path(__file__).resolve().parents[1];exe=Path(exe) if exe else root/'target/release'/('douno.exe' if os.name=='nt' else 'douno')
 if not exe.is_file():raise RuntimeError('Compila el workspace Rust primero (cargo build --release -p douno)')
 if Path(out).exists():raise ValueError('No se sobrescribe un archivo existente')
 args=[exe,'linear-render','--project',project,'--gpu','cpu','--out',out]
 if style:args+=['--style',style]
 r.run(args)
def main():
 a=argparse.ArgumentParser();sub=a.add_subparsers(dest='cmd',required=True)
 x=sub.add_parser('plan');x.add_argument('--clips',nargs='+',required=True);x.add_argument('--music',default='');x.add_argument('--tone',choices=TONES,default='cine');x.add_argument('--title',default='');x.add_argument('--protect-audio',action='store_true');x.add_argument('--profile',choices=PROFILES,default='16:9');x.add_argument('--out',required=True)
 x=sub.add_parser('render');x.add_argument('--project',required=True);x.add_argument('--out',required=True);x.add_argument('--cache',required=True);x.add_argument('--budget-mib',type=int,default=2048)
 x=sub.add_parser('batch');x.add_argument('--jobs',required=True);x.add_argument('--report',required=True)
 x=sub.add_parser('native-render');x.add_argument('--project',required=True);x.add_argument('--style');x.add_argument('--out',required=True);x.add_argument('--exe')
 o=a.parse_args();r=Runner(log=lambda s:print(s,flush=True))
 if o.cmd=='plan':p=plan(o.clips,o.music,o.tone,o.title,r,o.protect_audio);p['profile']=o.profile;atomic_json(o.out,p)
 elif o.cmd=='render':print(json.dumps(render(load_project(o.project),o.out,o.cache,r,o.budget_mib),indent=2))
 elif o.cmd=='batch':v=batch(json.loads(Path(o.jobs).read_text(encoding='utf8')),r,o.report);raise SystemExit(int(any(j['status']!='ok' for j in v)))
 else:native_render(o.project,o.style,o.out,r,o.exe)
if __name__=='__main__':main()
