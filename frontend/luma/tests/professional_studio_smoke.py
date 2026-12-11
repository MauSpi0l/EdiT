"""Real professional Studio browser acceptance: selected bytes, library,
placement, rational rate, monitor mix and native local export."""
from pathlib import Path
from tempfile import TemporaryDirectory
import os,subprocess,secrets,select,json,hashlib
from playwright.sync_api import sync_playwright,expect
root=Path(__file__).resolve().parents[1]
exe=root.parents[1]/"target/debug/douno-studio"
def cmd(*args):
 return subprocess.run([str(exe),*map(str,args)],check=True,capture_output=True,text=True,timeout=120).stdout
def ff(*args):
 subprocess.run(["ffmpeg","-v","error","-y",*map(str,args)],check=True,timeout=60)
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def video(p,color):
 ff("-f","lavfi","-i",f"color={color}:s=160x90:r=30:d=2","-c:v","libx264","-threads","1","-bf","0","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-use_editlist","0",p)
with TemporaryDirectory(prefix="studio-r3-") as tmp:
 p=Path(tmp);src=p/"red.mp4";green=p/"green.mp4";still=p/"still.png";tone=p/"audio.wav";v1=p/"v1.json";v2=p/"v2.json";j=p/"journal"
 video(src,"red");video(green,"green")
 ff("-f","lavfi","-i","color=blue:s=160x90","-frames:v","1","-threads","1","-pix_fmt","rgb24",still)
 ff("-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=6","-ac","2","-c:a","pcm_f32le",tone)
 assert tone.stat().st_size>1024*1024
 inputs={str(x):sha(x) for x in (src,green,still,tone)}
 cmd("plan",v1,"-","cine","",src);v=json.loads(v1.read_text());v["profile"]="test";v["assume_sdr"]=True;v["shots"][0]["frames"]=60;v1.write_text(json.dumps(v))
 cmd("migrate",v1,v2);cmd("edit-init",v2,j);base=sha(j/"baseline.json")
 token=secrets.token_hex(32);env={**os.environ,"DOUNO_LUMA_TOKEN":token,"DOUNO_GPU_DECODE":"off"};env.pop("DOUNO_CRAFT_TIMELINE",None)
 with subprocess.Popen([str(exe),"luma-session",str(j)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=env) as proc:
  try:
   assert select.select([proc.stdout],[],[],15)[0]
   url=proc.stdout.readline().split("Open ",1)[1].split(" in your browser",1)[0]
   with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=os.environ["CHROMIUM"],args=["--no-sandbox","--disable-dev-shm-usage"])
    page=browser.new_page(viewport={"width":1440,"height":1000});errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
    page.goto(url);expect(page.locator("#status")).to_contain_text("revisión 0",timeout=15000)
    def library():return json.loads(cmd("media-library",j))
    def rpc(v):
     return page.evaluate("""async({token,v})=>{const r=await fetch('/rpc',{method:'POST',headers:{'Content-Type':'application/json','X-Luma-Token':token},body:JSON.stringify(v)});return {status:r.status,data:await r.json()}}""",{"token":token,"v":v})
    stamp=library()["status"]
    req={"method":"import_begin","revision":0,"document_sha256":stamp["document_sha256"],"request_id":"test-upload","name":"../secret.mp4","kind":"video","size":4,"image_frames":150}
    assert rpc(req)["status"]==409
    req["name"]="test.mp4";assert rpc(req)["status"]==200
    def chunk(offset,data,auth=token):
     return page.evaluate("""async({offset,data,auth})=>(await fetch('/import-chunk',{method:'POST',headers:{'Content-Type':'application/octet-stream','X-Luma-Token':auth,'X-Edit-Upload':'test-upload','X-Edit-Offset':String(offset)},body:new Uint8Array(data)})).status""",{"offset":offset,"data":data,"auth":auth})
    assert chunk(0,[1,2],"invalid")==403 and chunk(1,[1,2])==409 and chunk(0,[1,2])==200
    assert rpc({"method":"import_finish","request_id":"test-upload"})["status"]==409
    assert rpc({"method":"import_abort","request_id":"test-upload"})["status"]==200
    assert library()["status"]["revision"]==0
    def ingest(kind,path,rev,seconds=None):
     page.locator("#importKind").select_option(kind)
     if seconds is not None:page.locator("#imageSeconds").fill(str(seconds))
     page.locator("#importFile").set_input_files(str(path));expect(page.locator("#importStart")).to_be_enabled()
     page.locator("#importStart").click();expect(page.locator("#importState")).to_contain_text("revisión "+str(rev),timeout=120000)
     assert library()["status"]["revision"]==rev
     return page.locator("#placeAsset").input_value()
    a=ingest("video",green,1);b=ingest("image",still,2,1);c=ingest("audio",tone,3)
    assert len(library()["imports"])==3 and len({a,b,c})==3
    assert all(Path(m["source_path"]).is_relative_to(j/"selected-media") for m in library()["imports"].values())
    page.locator("#importKind").select_option("video");page.locator("#importFile").set_input_files(str(green));page.locator("#importStart").click();expect(page.locator("#importState")).to_have_text("Medio ya registrado",timeout=120000);assert library()["status"]["revision"]==3
    def commit(rev):
     expect(page.locator("#commit")).to_be_enabled(timeout=15000);page.locator("#commit").click();expect(page.locator("#status")).to_contain_text("revisión "+str(rev),timeout=15000)
    page.locator("#addTrack").click();commit(4);page.locator("#placementSettings summary").click()
    view=rpc({"method":"view"})["data"];vt=next(t["id"] for t in view["tracks"] if t["role"]=="video" and t["id"]!="V1")
    def place(asset,track,start,count,rev):
     page.locator("#placeAsset").select_option(asset);page.locator("#placeTrack").select_option(track);page.locator("#placeStart").fill(str(start));page.locator("#placeCount").fill(str(count));page.locator("#previewPlace").click();commit(rev)
    place(a,vt,0,30,5);place(b,vt,30,30,6)
    page.locator("#addAudioTrack").click();commit(7);view=rpc({"method":"view"})["data"];at=next(t["id"] for t in view["tracks"] if t["id"].startswith("A-"))
    place(c,at,0,60,8)
    page.locator("#sequenceSettings summary").click();page.locator("#sequenceRate").select_option("60/1");page.locator("#previewRate").click();commit(9)
    expect(page.locator("#timelineRate")).to_have_text("60 FPS · 48 kHz");view=rpc({"method":"view"})["data"];assert view["frames"]==120
    page.locator("#audioWs").click();expect(page.locator("#trackMixer")).to_contain_text(at)
    page.get_by_label(at+" gain",exact=True).fill("0.5");page.locator("#masterGain").fill("0.8")
    page.locator("#editWs").click();page.locator("#frame").fill("50");page.locator("#show").click();expect(page.locator("#status")).to_contain_text("Cuadro nativo",timeout=90000)
    page.locator("#deliveryWs").click();page.locator("#deliveryConfirm").check();page.locator("#deliver").click();expect(page.locator("#status")).to_have_text("Exportación local terminada",timeout=180000)
    outputs=list((j/"deliveries").glob("*.mp4"));assert len(outputs)==1
    report=json.loads(page.locator("#deliveryReport").inner_text().split("\n",2)[2]);assert report["frames"]==120 and report["fps"]=={"num":60,"den":1} and report["samples_per_channel"]==96000 and report["sha256"]==sha(outputs[0])
    assert sha(j/"baseline.json")==base and all(sha(Path(x))==h for x,h in inputs.items())
    assert not errors,errors
    (root/"validation").mkdir(exist_ok=True)
    (root/"validation/professional-studio-report.json").write_text(json.dumps({"status":"PASS","revision":9,"media_kinds":["video","image","audio"],"upload_chunk_security":True,"multi_chunk_bytes":tone.stat().st_size,"duplicate_noop":True,"exact_rate_change":True,"frames":120,"pcm_samples":96000,"delivery_sha256":report["sha256"],"baseline_unchanged":True,"source_originals_unchanged":True,"page_errors":errors},indent=2))
    (root/"preview").mkdir(exist_ok=True);page.screenshot(path=str(root/"preview/professional-studio-r3.png"))
    page.locator("#close").click();expect(page.locator("#status")).to_have_text("Sesión cerrada");browser.close()
   assert proc.wait(timeout=15)==0
  finally:
   if proc.poll() is None:proc.kill();proc.wait(timeout=10)
