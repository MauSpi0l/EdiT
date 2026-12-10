"""Full CLI regression gate; intended to run after Cargo build. No Python dependencies."""
import pathlib,subprocess,tempfile,struct,math,json,sys
exe=pathlib.Path(sys.argv[1]).resolve()
def run(*a):return subprocess.run([str(exe),*map(str,a)],capture_output=True,text=True,check=True)
with tempfile.TemporaryDirectory() as tmp:
 d=pathlib.Path(tmp);v=[math.sin(i*.071)*.3 for i in range(12345)];x=d/'input.raw';x.write_bytes(struct.pack('<'+'f'*len(v),*v));n=d/'noise.raw';n.write_bytes(bytes(12000*4));o=d/'out.raw';run('dsp-raw','--input',x,'--noise',n,'--noise-db',0,'--out',o);assert len(o.read_bytes())==len(v)*4;assert max(abs(a-b) for a,b in zip(v,struct.unpack('<'+'f'*len(v),o.read_bytes())))<2e-5
 style={'motion':{'layers':[{'id':'hole','start':0,'end':60,'shape':{'kind':'path','contours':[[[-.5,-.5],[.5,-.5],[.5,.5],[-.5,.5]],[[-.2,-.2],[-.2,.2],[.2,.2],[.2,-.2]]]},'paint':{'kind':'solid','rgb':[1,1,1]},'x':0,'y':0,'width':.8,'height':.8,'rotation':0,'opacity':1}]}};p=d/'path.json';p.write_text(json.dumps(style));out=d/'path.ppm';run('motion-frame','--style',p,'--width',100,'--height',100,'--frame',10,'--out',out);rgb=out.read_bytes().split(b'\n',3)[3];assert rgb[(50*100+50)*3]==0 and rgb[(20*100+20)*3]>200
 print('0.8.7 DSP and vector path CLI gate passed')
