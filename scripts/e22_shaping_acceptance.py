"""Independent system HarfBuzz shaping oracle for one-script runs; no fonts redistributed."""
import json,subprocess,pathlib,hashlib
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
v=dict(scope='one-script horizontal shaping on system DejaVu Sans; independent HarfBuzz oracle, no visual/editor performance claim',font_sha256=hashlib.sha256(pathlib.Path(font).read_bytes()).hexdigest(),hb_version=subprocess.check_output(['hb-shape','--version'],text=True).strip(),cases=rows)
pathlib.Path('e22-shaping-receipt.json').write_text(json.dumps(v,ensure_ascii=False,indent=2));print(json.dumps(v,ensure_ascii=False))
