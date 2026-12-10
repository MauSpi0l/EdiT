"""Production Studio: lightweight local desktop application, no web server."""
import copy,json,os,queue,shutil,subprocess,sys,tempfile,threading,uuid
from pathlib import Path
import tkinter as tk
from tkinter import ttk,filedialog,messagebox
import production_runtime as rt
BG='#101216'; PANEL='#191c22'; FG='#e9e7e3'; MUTED='#9299a5'; ACC='#b5a7f5'; LINE='#323640'
class App:
 def __init__(self,root):
  self.root=root;root.title('douno  |  BY MAUCHRYS — Production Studio 0.8.8');root.geometry('1200x830');root.minsize(900,650);root.configure(bg=BG)
  self.p=rt.new_project();self.media=[];self.path=None;self.cache_root=Path.home()/'.by-mauchrys'/'cache-088';self.busy=False;self.cancel=threading.Event();self.q=queue.Queue();self.preview=None;self.preview_key=None;self.preview_fingerprint=None;self.player=None;self.undo=[];self.redo=[];self.photo=None;self.tmp=tempfile.TemporaryDirectory(prefix='bym-studio-');self.session=Path(self.tmp.name)
  self.vars={k:tk.StringVar(value=v) for k,v in {'profile':'16:9','tone':'cine','music':'','look':'neutral','fit':'contain','title':'','template':'none','source':'0','length':'3.2','name':'No hay proyecto','status':'Importa material para comenzar','font':''}.items()};self.protect=tk.BooleanVar();self.dialogue=tk.BooleanVar();self.locked=tk.BooleanVar();self.norm=tk.BooleanVar(value=True);self.clean=tk.BooleanVar(value=True)
  style=ttk.Style(root);style.theme_use('clam');style.configure('.',background=PANEL,foreground=FG,fieldbackground='#22262e',font=('Segoe UI',10));style.configure('TButton',padding=(10,6),background='#292d37',foreground=FG,borderwidth=0);style.map('TButton',background=[('active','#454051'),('disabled','#1d2025')]);style.configure('Accent.TButton',background=ACC,foreground='#151321');style.map('Accent.TButton',background=[('active','#c5bafa')]);style.configure('Treeview',rowheight=27,background=PANEL,fieldbackground=PANEL,foreground=FG,borderwidth=0);style.configure('Treeview.Heading',background='#252933',foreground=MUTED);style.map('Treeview',background=[('selected','#494365')]);style.configure('TCombobox',fieldbackground=PANEL,foreground=FG,arrowcolor=FG);style.map('TCombobox',fieldbackground=[('readonly','#22262e')],foreground=[('readonly',FG)]);root.option_add('*TCombobox*Listbox.background','#22262e');root.option_add('*TCombobox*Listbox.foreground',FG);style.configure('TCheckbutton',background=PANEL,foreground=FG);style.configure('TLabel',background=PANEL,foreground=FG)
  top=tk.Frame(root,bg=BG,padx=20,pady=12);top.pack(fill='x');tk.Label(top,text='douno',font=('Segoe UI',10),fg=MUTED,bg=BG).pack(side='left');tk.Label(top,text='BY MAUCHRYS',font=('Segoe UI',17,'bold'),fg=FG,bg=BG,padx=10).pack(side='left');tk.Label(top,text='PRODUCTION / EDIT',font=('Segoe UI',10),fg=ACC,bg=BG).pack(side='left',padx=16)
  self.controls=[]
  def btn(parent,text,fn,accent=False,side='left'):
   b=ttk.Button(parent,text=text,command=fn,style='Accent.TButton' if accent else 'TButton');b.pack(side=side,padx=3,pady=3);self.controls.append(b);return b
  self.btn=btn;btn(top,'Abrir',self.open,side='right');btn(top,'Guardar',self.save,side='right');btn(top,'Deshacer',self.undo_edit,side='right');btn(top,'Rehacer',self.redo_edit,side='right')
  bar=tk.Frame(root,bg=PANEL,padx=15,pady=6);bar.pack(fill='x',padx=18);btn(bar,'Importar clips',self.import_media);btn(bar,'Música',self.music);btn(bar,'Planificar montaje',self.plan,True);btn(bar,'Lote',self.batch);btn(bar,'Render Rust',self.native);tk.Label(bar,textvariable=self.vars['name'],bg=PANEL,fg=MUTED).pack(side='right')
  body=tk.PanedWindow(root,bg=BG,sashwidth=5,bd=0,orient='horizontal');body.pack(fill='both',expand=True,padx=18,pady=9)
  left=tk.Frame(body,bg=PANEL,padx=12,pady=10);body.add(left,minsize=450,stretch='always');rightwrap=tk.Frame(body,bg=PANEL);body.add(rightwrap,minsize=290,width=340);scroll=tk.Canvas(rightwrap,bg=PANEL,highlightthickness=0);sb=ttk.Scrollbar(rightwrap,orient='vertical',command=scroll.yview);sb.pack(side='right',fill='y');scroll.pack(side='left',fill='both',expand=True);scroll.configure(yscrollcommand=sb.set);right=tk.Frame(scroll,bg=PANEL,padx=15,pady=10);win=scroll.create_window((0,0),window=right,anchor='nw');right.bind('<Configure>',lambda e:scroll.configure(scrollregion=scroll.bbox('all')));scroll.bind('<Configure>',lambda e:scroll.itemconfigure(win,width=e.width))
  tk.Label(left,text='MONITOR  /  MASTER REVIEW',fg=MUTED,bg=PANEL,font=('Segoe UI',10,'bold')).pack(anchor='w');self.screen=tk.Canvas(left,bg='#0b0d10',height=205,highlightthickness=0);self.screen.pack(fill='both',expand=True,pady=(8,5));self.screen.bind('<Configure>',self.draw_monitor)
  playback=tk.Frame(left,bg=PANEL);playback.pack(fill='x');btn(playback,'Generar revisión',self.review,True);btn(playback,'Reproducir',self.play);btn(playback,'Exportar MP4',self.export,True)
  self.time=tk.Canvas(left,height=58,bg='#14171d',highlightthickness=0);self.time.pack(fill='x',pady=(8,2));self.time.bind('<Configure>',self.draw_timeline);self.time.bind('<Button-1>',self.click_timeline)
  self.tree=ttk.Treeview(left,columns=('file','in','dur','voice','title','lock'),show='headings',height=5,selectmode='browse');self.tree.pack(fill='both',expand=True);self.tree.bind('<<TreeviewSelect>>',self.select)
  for col,label,width in [('file','PLANO',160),('in','IN',53),('dur','SEG',55),('voice','VOZ',44),('title','MOTION',90),('lock','FIJO',45)]:self.tree.heading(col,text=label);self.tree.column(col,width=width,minwidth=35,stretch=col=='file')
  actions=tk.Frame(left,bg=PANEL);actions.pack(fill='x',side='bottom',before=self.tree);btn(actions,'↑',lambda:self.move(-1));btn(actions,'↓',lambda:self.move(1));btn(actions,'Quitar',self.remove);btn(actions,'Añadir al final',self.append_media)
  def label(text):tk.Label(right,text=text,fg=MUTED,bg=PANEL,font=('Segoe UI',9,'bold')).pack(anchor='w',pady=(10,3))
  def combo(k,values):c=ttk.Combobox(right,textvariable=self.vars[k],values=list(values),state='readonly');c.pack(fill='x');self.controls.append(c);return c
  def entry(k):c=ttk.Entry(right,textvariable=self.vars[k]);c.pack(fill='x');self.controls.append(c);return c
  label('PROYECTO · FORMATO');combo('profile',rt.PROFILES);label('DIRECCIÓN EDITORIAL');combo('tone',rt.TONES);label('COLOR / ENCUADRE');combo('look',rt.LOOKS);combo('fit',('contain','cover'));ttk.Checkbutton(right,text='Proteger audio al planificar',variable=self.protect).pack(anchor='w',pady=4);ttk.Checkbutton(right,text='Normalizar mezcla a −16 LUFS',variable=self.norm).pack(anchor='w');ttk.Checkbutton(right,text='Limpieza espectral de diálogo',variable=self.clean).pack(anchor='w');btn(right,'Aplicar proyecto',self.apply_global,side='top')
  label('PLANO · ENTRADA Y DURACIÓN (s)');row=tk.Frame(right,bg=PANEL);row.pack(fill='x');ttk.Entry(row,textvariable=self.vars['source'],width=10).pack(side='left',fill='x',expand=True);ttk.Entry(row,textvariable=self.vars['length'],width=10).pack(side='left',fill='x',expand=True,padx=(5,0));ttk.Checkbutton(right,text='Conservar y tratar diálogo',variable=self.dialogue).pack(anchor='w',pady=3);ttk.Checkbutton(right,text='Bloquear plano',variable=self.locked).pack(anchor='w')
  label('MOTION GRAPHICS · TÍTULO');entry('title');combo('template',rt.TEMPLATES);btn(right,'Tipografía local',self.font,side='top');btn(right,'Aplicar plano',self.apply_shot,True,side='top');self.reason=tk.Label(right,text='',bg=PANEL,fg=MUTED,wraplength=270,justify='left');self.reason.pack(anchor='w',pady=6)
  footer=tk.Frame(root,bg=BG,padx=20,pady=7);footer.pack(fill='x',side='bottom',before=body);tk.Label(footer,textvariable=self.vars['status'],bg=BG,fg=MUTED,anchor='w').pack(side='left',fill='x',expand=True);self.cancelbtn=ttk.Button(footer,text='Cancelar',command=self.cancel.set,state='disabled');self.cancelbtn.pack(side='right');root.after(80,self.poll);root.protocol('WM_DELETE_WINDOW',self.close)
 def tell(self,s):self.vars['status'].set(s)
 def guard(self,fn):
  try:fn()
  except Exception as e:messagebox.showerror('BY MAUCHRYS',str(e),parent=self.root)
 def snapshot(self):self.undo.append(copy.deepcopy(self.p));self.undo=self.undo[-50:];self.redo.clear()
 def invalidate(self):self.preview_key=None;self.photo=None;self.draw_monitor();self.refresh()
 def undo_edit(self):
  if self.undo:self.redo.append(copy.deepcopy(self.p));self.p=self.undo.pop();self.sync_vars();self.invalidate()
 def redo_edit(self):
  if self.redo:self.undo.append(copy.deepcopy(self.p));self.p=self.redo.pop();self.sync_vars();self.invalidate()
 def sync_vars(self):
  for k in ('profile','tone','music','look','fit','font'):self.vars[k].set(self.p[k])
  self.norm.set(self.p['normalize']);self.clean.set(self.p.get('clean_dialogue',True))
 def import_media(self):
  paths=filedialog.askopenfilenames(filetypes=[('Video','*.mp4 *.mov *.mkv *.avi *.webm *.m4v'),('Todos','*')]);self.media.extend(x for x in paths if x not in self.media);self.tell(f'{len(self.media)} fuentes en selección · Planificar montaje')
 def music(self):
  f=filedialog.askopenfilename(filetypes=[('Audio','*.wav *.mp3 *.m4a *.flac *.aac *.ogg'),('Todos','*')]);
  if f:self.vars['music'].set(f);self.tell('Música seleccionada · aplica proyecto o planifica')
 def font(self):
  f=filedialog.askopenfilename(filetypes=[('Tipografía','*.ttf *.otf')]);
  if f:self.vars['font'].set(f);self.tell('Tipografía seleccionada · aplica proyecto')
 def task(self,fn,done):
  if self.busy:return
  self.busy=True;self.cancel.clear();self.done=done;self.cancelbtn.configure(state='normal');[c.configure(state='disabled') for c in self.controls];self.tell('Procesando…')
  def work():
   try:self.q.put(('done',fn(rt.Runner(self.cancel.is_set,lambda s:self.q.put(('log',s))))))
   except Exception as e:self.q.put(('error',str(e)))
  threading.Thread(target=work,daemon=True).start()
 def poll(self):
  try:
   while True:
    kind,v=self.q.get_nowait()
    if kind=='log':self.tell(v);continue
    self.busy=False;self.cancelbtn.configure(state='disabled');[c.configure(state='readonly' if isinstance(c,ttk.Combobox) else 'normal') for c in self.controls]
    if kind=='done':self.guard(lambda:self.done(v))
    else:self.tell(v[:160]);messagebox.showerror('Proceso detenido',v,parent=self.root)
  except queue.Empty:pass
  self.root.after(80,self.poll)
 def plan(self):
  if not self.media:return self.tell('Importa clips primero')
  if any(s['locked'] for s in self.p['shots']):return self.tell('Hay planos bloqueados: desbloquea explícitamente antes de replanificar')
  if self.p['shots'] and not messagebox.askyesno('Replanificar','¿Sustituir la secuencia actual? Puedes deshacer.',parent=self.root):return
  paths=list(self.media);music=self.vars['music'].get();tone=self.vars['tone'].get();title=self.vars['title'].get();protect=self.protect.get();globalv={k:self.vars[k].get() for k in ('profile','look','fit','font')};norm=self.norm.get();clean=self.clean.get()
  def work(r):p=rt.plan(paths,music,tone,title,r,protect);p.update(globalv,normalize=norm,clean_dialogue=clean);return rt.validate(p)
  def done(p):self.snapshot();self.p=p;self.invalidate();self.tell(f'{len(p["shots"])} planos · montaje generado, revisa decisiones')
  self.task(work,done)
 def append_media(self):
  f=filedialog.askopenfilename();
  if not f:return
  def done(a):
   q=copy.deepcopy(self.p);q['shots'].append(dict(**a,id=uuid.uuid4().hex,start=0,frames=min(a['available'],120),locked=False,dialogue=False,title='',template='none',reason='añadido manualmente'));rt.validate(q);self.snapshot();self.p=q;self.invalidate()
  self.task(lambda r:rt.inspect(f,r),done)
 def refresh(self):
  sel=self.tree.selection();self.tree.delete(*self.tree.get_children());
  for s in self.p['shots']:self.tree.insert('', 'end',iid=s['id'],values=(Path(s['path']).name,f'{s["start"]/rt.FPS:.2f}',f'{s["frames"]/rt.FPS:.2f}','sí' if s['dialogue'] else '—',s['template'],'sí' if s['locked'] else '—'))
  if sel and self.tree.exists(sel[0]):self.tree.selection_set(sel[0])
  self.draw_timeline()
 def selected(self):
  sel=self.tree.selection();return next((i for i,s in enumerate(self.p['shots']) if sel and s['id']==sel[0]),None)
 def select(self,event=None):
  i=self.selected();
  if i is None:return
  s=self.p['shots'][i];self.vars['source'].set(f'{s["start"]/rt.FPS:.3f}');self.vars['length'].set(f'{s["frames"]/rt.FPS:.3f}');self.vars['title'].set(s['title']);self.vars['template'].set(s['template']);self.dialogue.set(s['dialogue']);self.locked.set(s['locked']);self.reason.configure(text=s['reason']);self.draw_timeline()
 def apply_global(self):
  def work():
   q=copy.deepcopy(self.p);q.update({k:self.vars[k].get() for k in ('profile','tone','music','look','fit','font')});q['normalize']=self.norm.get();q['clean_dialogue']=self.clean.get();
   if q['shots']:rt.validate(q)
   self.snapshot();self.p=q;self.invalidate();self.tell('Configuración aplicada')
  self.guard(work)
 def apply_shot(self):
  def work():
   i=self.selected();
   if i is None:raise ValueError('Selecciona un plano')
   q=copy.deepcopy(self.p);s=q['shots'][i];new=dict(start=round(float(self.vars['source'].get())*rt.FPS),frames=round(float(self.vars['length'].get())*rt.FPS),title=self.vars['title'].get(),template=self.vars['template'].get(),dialogue=self.dialogue.get(),locked=self.locked.get());
   if s['locked'] and any(s[k]!=new[k] for k in new if k!='locked'):raise ValueError('Desbloquea el plano antes de editarlo')
   if s['frames']!=new['frames'] and any(t['locked'] for t in q['shots'][i+1:]):raise ValueError('La duración desplazaría un plano bloqueado')
   s.update(new);s['reason']='edición manual';rt.validate(q);self.snapshot();self.p=q;self.invalidate();self.tell('Plano actualizado')
  self.guard(work)
 def move(self,delta):
  i=self.selected();j=None if i is None else i+delta
  if i is None or not 0<=j<len(self.p['shots']):return
  if self.p['shots'][i]['locked'] or self.p['shots'][j]['locked']:return self.tell('No se pueden mover planos bloqueados')
  self.snapshot();s=self.p['shots'];s[i],s[j]=s[j],s[i];self.invalidate()
 def remove(self):
  i=self.selected();
  if i is None:return
  if self.p['shots'][i]['locked'] or any(s['locked'] for s in self.p['shots'][i+1:]):return self.tell('No se puede desplazar un plano bloqueado')
  self.snapshot();self.p['shots'].pop(i);self.invalidate()
 def open(self):
  f=filedialog.askopenfilename(filetypes=[('Proyecto Studio','*.json')]);
  if not f:return
  def work():p=rt.load_project(f);self.snapshot();self.p=p;self.media=list(dict.fromkeys(s['path'] for s in p['shots']));self.path=Path(f);self.vars['name'].set(self.path.name);self.sync_vars();self.invalidate();self.tell('Proyecto abierto')
  self.guard(work)
 def save(self):
  f=self.path or filedialog.asksaveasfilename(defaultextension='.studio.json',filetypes=[('Proyecto Studio','*.json')]);
  if not f:return
  def work():rt.validate(self.p);rt.atomic_json(f,self.p);self.path=Path(f);self.vars['name'].set(self.path.name);self.tell('Proyecto guardado')
  self.guard(work)
 def cache(self):return self.cache_root
 def review(self):
  if not self.p['shots']:return self.tell('No hay secuencia')
  p=copy.deepcopy(self.p);dest=self.session/(uuid.uuid4().hex+'.mp4');k=rt.key(p)
  def work(r):report=rt.render(p,dest,self.cache(),r);thumb=dest.with_suffix('.ppm');r.ff('-ss',str(min(1.1,report['duration']/2)),'-i',dest,'-frames:v','1','-vf','scale=560:315:force_original_aspect_ratio=decrease','-c:v','ppm',thumb);return report,thumb
  def done(v):
   if self.preview and self.preview!=dest:self.preview.unlink(missing_ok=True);self.preview.with_suffix('.ppm').unlink(missing_ok=True)
   self.preview=dest;self.preview_key=k;self.preview_fingerprint=v[0]['input_fingerprint'];self.photo=tk.PhotoImage(file=str(v[1]));self.draw_monitor();self.tell(f'Revisión lista · {v[0]["frames"]} cuadros · {v[0]["cache_hits"]} planos reutilizados · audio {v[0]["normalization"]["status"]}')
  self.task(work,done)
 def play(self):
  if not self.preview or self.preview_key!=rt.key(self.p):return self.tell('Genera una revisión de la secuencia actual')
  self.guard(lambda:self.launch(self.preview))
 def launch(self,path):
  if self.player and self.player.poll() is None:self.player.terminate()
  exe=os.environ.get('DOUNO_FFPLAY','ffplay');self.player=subprocess.Popen([exe,'-autoexit','-window_title','BY MAUCHRYS — Master Review',str(path)],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 def export(self):
  if not self.p['shots']:return self.tell('No hay secuencia')
  f=filedialog.asksaveasfilename(defaultextension='.mp4',filetypes=[('MP4','*.mp4')]);
  if not f:return
  p=copy.deepcopy(self.p);dest=Path(f);preview=self.preview if self.preview_key==rt.key(p) else None
  def work(r):
   if preview and rt.input_fingerprint(p)==self.preview_fingerprint:
    if dest.exists():raise ValueError('No se sobrescribe un archivo existente')
    with tempfile.TemporaryDirectory(dir=dest.parent) as t:
     q=Path(t)/'master.mp4';shutil.copyfile(preview,q);os.link(q,dest)
    return {'sha256':rt.digest(dest),'preview_reused':True}
   return rt.render(p,dest,self.cache(),r)
  self.task(work,lambda report:self.tell('Exportado · SHA-256 '+report['sha256'][:16]))
 def batch(self):
  jobs=filedialog.askopenfilename(title='Cola de trabajos JSON',filetypes=[('JSON','*.json')]);
  if not jobs:return
  report=filedialog.asksaveasfilename(title='Informe persistente (puede reutilizar el anterior)',defaultextension='.json')
  if not report:return
  self.task(lambda r:rt.batch(json.loads(Path(jobs).read_text(encoding='utf8')),r,report),lambda v:self.tell(f'Lote: {sum(x["status"]=="ok" for x in v)}/{len(v)} trabajos correctos · informe guardado'))
 def native(self):
  p=filedialog.askopenfilename(title='Proyecto Rust',filetypes=[('JSON','*.json')]);
  if not p:return
  s=filedialog.askopenfilename(title='Estilo Rust (cancelar para usar predeterminado)',filetypes=[('JSON','*.json')]);out=filedialog.asksaveasfilename(defaultextension='.mp4');
  if out:self.task(lambda r:rt.native_render(p,s,out,r),lambda _:self.tell('Render Rust terminado'))
 def draw_monitor(self,event=None):
  c=self.screen;c.delete('all');w=max(c.winfo_width(),1);h=max(c.winfo_height(),1)
  if self.photo:
   factor=max(1,(self.photo.width()+w-1)//w,(self.photo.height()+h-1)//h);self.display_photo=self.photo if factor==1 else self.photo.subsample(factor,factor);c.create_image(w/2,h/2,image=self.display_photo)
  else:c.create_text(w/2,h/2,text='MASTER REVIEW\nGenera una revisión para ver el resultado',fill=MUTED,font=('Segoe UI',11),justify='center')
 def draw_timeline(self,event=None):
  c=self.time;c.delete('all');w=max(c.winfo_width()-12,1);total=sum(s['frames'] for s in self.p['shots']);pos=0
  if not total:return
  for s in self.p['shots']:
   x=6+pos*w/total;end=6+(pos+s['frames'])*w/total;c.create_rectangle(x,19,end-1,44,fill=ACC if s['id'] in self.tree.selection() else '#51496e',outline='');
   if end-x>32:c.create_text(x+5,31,text=f'{s["frames"]/rt.FPS:.1f}s',fill=BG if s['id'] in self.tree.selection() else FG,anchor='w',font=('Segoe UI',9));
   if s['title']:c.create_rectangle(x,9,end-1,15,fill='#c6a77a',outline='')
   if s['dialogue']:c.create_rectangle(x,47,end-1,53,fill='#6cad99',outline='')
   pos+=s['frames']
 def click_timeline(self,event):
  total=sum(s['frames'] for s in self.p['shots']);x=(event.x-6)/max(self.time.winfo_width()-12,1)*total;pos=0
  for s in self.p['shots']:
   pos+=s['frames']
   if x<pos:self.tree.selection_set(s['id']);self.tree.see(s['id']);break
 def close(self):
  if self.busy:self.cancel.set();self.tell('Cancelando tarea; cierra al terminar');return
  if self.player and self.player.poll() is None:self.player.terminate()
  self.tmp.cleanup();self.root.destroy()
if __name__=='__main__':
 root=tk.Tk();app=App(root);root.mainloop()
