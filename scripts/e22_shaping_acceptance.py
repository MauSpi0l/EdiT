"""Independent system HarfBuzz shaping oracle for one-script runs; no fonts redistributed."""
import json,subprocess,pathlib,hashlib,tempfile
font='/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'
exe=str(pathlib.Path('target/release/douno-studio').resolve())
rows=[]
for text in ['AV office','A\u0301','مرحبا','אבג','ÁÉÍÓÚ Ñ']:
 a=json.loads(subprocess.check_output([exe,'typography-shape',font,text]))['layout']
 b=json.loads(subprocess.check_output(['hb-shape','--output-format=json','--no-glyph-names','--utf8-clusters',font,text]))
 pen=0;expected=[]
 for g in b:
  expected.append((int(g['g']),g['cl'],pen+g.get('dx',0),g.get('dy',0),g['ax']))
  pen+=g['ax']
 actual=[(g['id'],g['cluster'],g['x'],g['y'],g['advance']) for g in a['glyphs']]
 assert actual==expected,(text,actual,expected)
 assert a['advance']==pen
 rows.append(dict(text=text,glyph_count=len(actual),advance=pen,exact=True))
# Variable font: select installed Inter file by actual supported axis, compare both extremes.
variable=None
for f in sorted(pathlib.Path('/usr/share/fonts').rglob('*.ttf')):
 if 'inter' not in f.name.lower():continue
 try:
  info=json.loads(subprocess.check_output([exe,'typography-shape',str(f),'AV office']))
 except subprocess.CalledProcessError:continue
 axis=next((a for a in info['axes'] if a['tag']=='wght' and a['min']<a['max']),None)
 if axis:
  variable=(f,axis);break
assert variable,'fonts-inter-variable must provide wght'
f,axis=variable
variable_rows=[]
with tempfile.TemporaryDirectory() as tmp:
 p=pathlib.Path(tmp)/'style.json'
 for value in [axis['min'],axis['max']]:
  style=dict(schema=1,rgb=[248]*3,plate=0,size=64,tracking=0,position=[0,0],opacity=1000,kern=True,liga=True,axes=[dict(tag='wght',milli=value)],animators=[])
  p.write_text(json.dumps(style))
  a=json.loads(subprocess.check_output([exe,'typography-shape',str(f),'AV office',str(p)]))['layout']
  b=json.loads(subprocess.check_output(['hb-shape','--output-format=json','--no-glyph-names','--utf8-clusters',f'--variations=wght={value/1000}',str(f),'AV office']))
  pen=0;expected=[]
  for g in b:
   expected.append((int(g['g']),g['cl'],pen+g.get('dx',0),g.get('dy',0),g['ax']))
   pen+=g['ax']
  actual=[(g['id'],g['cluster'],g['x'],g['y'],g['advance']) for g in a['glyphs']]
  assert actual==expected,('variable font',value,actual,expected)
  variable_rows.append(dict(milli=value,advance=pen,exact=True))
v=dict(variable_font_sha256=hashlib.sha256(f.read_bytes()).hexdigest(),variable_cases=variable_rows,scope='one-script horizontal shaping on system DejaVu Sans; independent HarfBuzz oracle, no visual/editor performance claim',font_sha256=hashlib.sha256(pathlib.Path(font).read_bytes()).hexdigest(),hb_version=subprocess.check_output(['hb-shape','--version'],text=True).strip(),cases=rows)
pathlib.Path('e22-shaping-receipt.json').write_text(json.dumps(v,ensure_ascii=False,indent=2));print(json.dumps(v,ensure_ascii=False))
