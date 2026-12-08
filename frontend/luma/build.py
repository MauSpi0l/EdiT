"""Build both offline LUMA entry points from the separated modules.
Python stdlib only. --check compares against committed, original v0.3.0 bundles."""
from pathlib import Path
import argparse,base64,json,re
root=Path(__file__).resolve().parent
def read(p): return p.read_bytes().decode('utf-8')
def bundle():
    p=root/'studio'; h=read(p/'index.html')
    css=read(p/'src/studio.css')
    js='\n'.join(read(x) for x in [p/'src/config.js',p/'src/model.js',root/'multimedia/browser/media.js',p/'src/studio.js'])
    for image in (p/'assets').glob('*.jpg'):
        js=js.replace('assets/'+image.name,'data:image/jpeg;base64,'+base64.b64encode(image.read_bytes()).decode())
    h=re.sub(r'<link rel="stylesheet" href="src/studio.css">(?:<script defer src="[^"<>]+"></script>)+','',h)
    h=h.replace('href="../glass-suite/index.html"','href="LUMA-Landing.html"')
    h=h.replace('</head>','<style>'+css+'</style></head>')
    h=h.replace('</body>','<script>'+js.replace('</script','<\\/script')+'</script></body>')
    p=root/'glass-suite'; c=read(p/'src/styles.css')
    for name in ('tree','cube'):
        c=c.replace(f'../assets/{name}.svg','data:image/svg+xml;base64,'+base64.b64encode((p/f'assets/{name}.svg').read_bytes()).decode())
    l=read(p/'index.html');render=json.dumps(read(p/'src/renderer.js')).replace('</','<\\/')
    l=l.replace('<link rel="stylesheet" href="src/styles.css"><script defer src="src/config.js"></script><script defer src="src/app.js"></script>','<style>'+c+'</style><script>'+read(p/'src/config.js')+'\nwindow.__LUMA_RENDERER_SOURCE='+render+';</script>')
    app=read(p/'src/app.js').replace("'../studio/index.html'","'../LUMA-Studio.html'")
    l=l.replace('</body>','<script>'+app+'</script></body>')
    return {'LUMA-Studio.html':h.encode('utf-8'),'LUMA-Landing.html':l.encode('utf-8')}
if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--check',action='store_true');args=parser.parse_args()
    for name,data in bundle().items():
        p=root/'dist'/name
        if args.check:
            if p.read_bytes()!=data: raise SystemExit(f'Bundle drift: {name}')
            print(f'PASS byte-identical: {name}')
        else:
            p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(data);print(p)
