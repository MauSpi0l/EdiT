"""Desktop smoke test (real Tk widgets, background render, preview and edits). Run under display/Xvfb."""
import sys,json,time,copy,tempfile
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'studio'))
import studio,production_runtime as rt
studio.messagebox.showerror=lambda title,msg,**kw: (_ for _ in ()).throw(RuntimeError(f"{title}: {msg}"))
import tkinter as tk
root=tk.Tk();app=studio.App(root);root.update();p=rt.validate(json.loads(Path(sys.argv[1]).read_text(encoding='utf8')));app.p=p;app.vars['name'].set('Demo · production');app.cache_root=Path(sys.argv[1]).resolve().parent/'cache';app.sync_vars();app.refresh();root.update();app.tree.selection_set(p['shots'][0]['id']);app.select();root.update();assert len(app.tree.get_children())==len(p['shots']);app.review();deadline=time.monotonic()+45
while app.busy and time.monotonic()<deadline:root.update();time.sleep(.05)
assert not app.busy and app.preview and app.preview.is_file() and app.photo
# copy approved review through the actual export action with a test-selected destination.
out=Path(sys.argv[1]).resolve().parent/'gui-approved.mp4';out.unlink(missing_ok=True);studio.filedialog.asksaveasfilename=lambda **kw:str(out);app.export()
while app.busy and time.monotonic()<deadline:root.update();time.sleep(.05)
assert out.exists() and rt.digest(out)==rt.digest(app.preview)
app.vars['template'].set('slide');app.apply_shot();root.update();assert app.p['shots'][0]['template']=='slide' and app.preview_key is None;app.undo_edit();assert app.p['shots'][0]['template']=='rise'
app.review();deadline=time.monotonic()+45
while app.busy and time.monotonic()<deadline:root.update();time.sleep(.05)
assert app.photo
if len(sys.argv)>2:
 import subprocess;subprocess.run([rt.FF,'-v','error','-y','-f','x11grab','-video_size',f'{root.winfo_width()}x{root.winfo_height()}','-i',__import__('os').environ['DISPLAY'],'-frames:v','1',sys.argv[2]],check=True)
print(json.dumps({'gui_opened':True,'timeline_rows':len(app.tree.get_children()),'background_render':True,'review_export_byte_identical':True,'edit_undo':True,'preview_image':True,'tk_version':root.tk.call('info','patchlevel')}));app.close()
