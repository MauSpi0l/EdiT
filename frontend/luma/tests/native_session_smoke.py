"""Real browser <-> Rust loopback acceptance, no mock server or external URL."""
from pathlib import Path
from tempfile import TemporaryDirectory
import os,subprocess,secrets,select,json,hashlib,time
from playwright.sync_api import sync_playwright, expect
root=Path(__file__).resolve().parents[1]
exe=root.parents[1]/'target/debug/douno-studio'
assert exe.is_file(),exe
def cmd(*args):return subprocess.run([str(exe),*map(str,args)],check=True,capture_output=True,text=True,timeout=90).stdout
with TemporaryDirectory(prefix='luma-native-') as tmp:
 p=Path(tmp);source=p/'red.mp4';v1=p/'v1.json';v2=p/'v2.json';journal=p/'journal'
 subprocess.run(['ffmpeg','-hide_banner','-loglevel','error','-nostdin','-n','-f','lavfi','-i','color=c=red:s=160x90:r=30:d=2','-c:v','libx264','-pix_fmt','yuv420p','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709','-color_range','tv','-x264-params','colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv',str(source)],check=True,timeout=30)
 tone=p/'tone.wav';subprocess.run(['ffmpeg','-hide_banner','-loglevel','error','-nostdin','-n','-f','lavfi','-i','sine=frequency=440:sample_rate=48000:duration=2','-c:a','pcm_s16le',str(tone)],check=True,timeout=30)
 cmd('plan',v1,tone,'cine','',source)
 data=json.loads(v1.read_text());data['profile']='test';data['assume_sdr']=True;data['shots'][0]['frames']=60;v1.write_text(json.dumps(data))
 cmd('migrate',v1,v2);cmd('edit-init',v2,journal)
 token=secrets.token_hex(32);env={**os.environ,'DOUNO_LUMA_TOKEN':token}
 with subprocess.Popen([str(exe),'luma-session',str(journal)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=env) as proc:
  try:
   assert select.select([proc.stdout],[],[],15)[0],'Session did not start'
   line=proc.stdout.readline();url=line.split('Open ',1)[1].split(' in your browser',1)[0];assert url.startswith('http://127.0.0.1:') and url.endswith('#'+token)
   with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=os.environ['CHROMIUM'],args=['--no-sandbox','--disable-dev-shm-usage'])
    page=browser.new_page(viewport={'width':1440,'height':900});errors=[];page.on('pageerror',lambda e:errors.append(str(e)))
    page.goto(url);expect(page.locator('#status')).to_contain_text('revisión 0',timeout=15000)
    assert page.locator('.clip[data-role=video]').count()==1
    assert page.locator('#assetBin .native-asset').count()>=2
    page.locator('#automationWs').click()
    assert page.locator("textarea:visible, #agentArgs, #gradeJsonLoad").count()==0
    assert page.locator('[data-guide]').count()==6
    page.locator('[data-guide="ce2Preset"]').click()
    expect(page.locator('#ce2Preset')).to_be_visible()
    assert page.locator('textarea:visible').count()==0
    page.locator('#automationWs').click()
    page.locator('[data-guide="gradeAuto"]').click()
    expect(page.locator('#gradeAuto')).to_be_visible(timeout=15000)
    page.wait_for_function("() => !busy")
    page.locator('#automationWs').click()
    for control in ('spatialAnalyze','gradeKeyAdd','ce2Live','analyzeAudio'):
        page.locator(f'[data-guide="{control}"]').click()
        expect(page.locator('#'+control)).to_be_visible(timeout=15000)
        page.wait_for_function("() => !busy")
        page.locator('#automationWs').click()
    # Exercise the internal protocol independently of the editor controls.
    agent,again=page.evaluate("""async () => {
     const catalog=await rpc({method:'agent_discover'});
     if(catalog.operations.length!==9) throw Error('catalog');
     const agreement=await rpc({method:'agent_negotiate',digest:catalog.digest,ids:catalog.operations.map(o=>o.id)});
     if(!agreement.capabilities.every(row=>row[1])) throw Error('negotiation');
     const packet={digest:catalog.digest,calls:[[11,48000],[11,48000]]};
     return [await rpc({method:'agent_execute',packet}),await rpc({method:'agent_execute',packet})];
    }""")
    assert agent['executed']==1 and agent['reused']==1 and agent['results'][0][2]==30 and not agent['applied'],agent
    assert again['executed']==0 and again['session_hits']==1
    assert json.loads(cmd('edit-status',journal))['revision']==0
    (root/'preview').mkdir(exist_ok=True);page.screenshot(path=str(root/'preview/native-automation.png'))
    page.locator('#compositionWs').click();page.locator('#inspectComposition').click();expect(page.locator('#status')).to_contain_text('Composición nativa analizada',timeout=90000)
    composition=json.loads(page.locator('#compositionReport').inner_text());assert composition['revision']==0 and composition['frame']==0 and len(composition['scales'])==3,composition
    assert not composition['geometry']['lines'] and not composition['analysis']['regions'],composition
    assert composition['hierarchy']['regions']==[] and composition['hierarchy']['quiet_rectangles'][0]==[0.0,0.0,1.0,1.0],composition
    assert len(composition['atlas']['evidence'])==15 and any(x['id']=='semantic' and x['state']=='not_observed' for x in composition['atlas']['evidence']),composition
    assert composition['atlas']['shapes']==[] and composition['atlas']['occupied_box_union']==0,composition
    assert composition['atlas']['version']==2 and composition['atlas']['area_grid']==[0.0]*9 and composition['atlas']['contrast_area_grid']==[0.0]*9,composition
    page.locator('#compositionScale').select_option('0');expect(page.locator('#compositionStamp')).to_contain_text('frame 0')
    assert json.loads(cmd('edit-status',journal))['revision']==0
    page.screenshot(path=str(root/'preview/native-composition.png'))
    page.locator('#diagnosticsWs').click();expect(page.locator('#projectMetrics')).to_contain_text('Revisión')
    page.locator('#readEngineStats').click();expect(page.locator('#engineStats')).to_contain_text('fragmentos reutilizados',timeout=15000)
    assert 'window_hits' in page.evaluate("() => rpc({method:'av_stats'})")
    page.locator('#editWs').click();expect(page.locator('.advanced-edit').filter(has_text='Montaje avanzado')).to_be_visible()
    page.locator('#prepareSemantic').click();expect(page.locator('#status')).to_contain_text('Análisis rítmico local',timeout=120000)
    assert json.loads(cmd('edit-status',journal))['revision']==0
    page.locator('#audioWs').click();expect(page.locator('#mixFile')).to_be_visible()
    page.locator('#analysisCount').fill('30');page.locator('#analyzeAudio').click();expect(page.locator('#status')).to_contain_text('Análisis acústico terminado',timeout=120000)
    report=page.locator('#analysisReport').inner_text();assert 'LUFS integrado:' in report and 'LUFS integrado: N/D' not in report,report
    assert json.loads(cmd('edit-status',journal))['revision']==0
    page.locator('#analysisTrack').select_option('A2');page.locator('#analyzeAudio').click();expect(page.locator('#status')).to_contain_text('Análisis acústico terminado',timeout=120000);expect(page.locator('#analysisReport')).to_contain_text('Pista aislada: A2');assert page.locator('#applyAudio').is_disabled()
    page.locator('#analysisTrack').select_option('');page.locator('#editWs').click();expect(page.locator('#split')).to_be_visible()
    page.locator('#seek').fill('12');assert page.locator('#frame').input_value()=='12'
    expect(page.locator('#timecode')).to_have_text('00:00:00:12')
    assert page.evaluate("location.hash")=='' and token not in page.url
    assert page.evaluate("""async()=> (await fetch('/rpc',{method:'POST',headers:{'Content-Type':'application/json','X-Luma-Token':'bad'},body:'{"method":"view"}'})).status""")==403
    page.locator('#frame').fill('30');page.locator('#split').click();expect(page.locator('#commit')).to_be_enabled(timeout=15000)
    assert json.loads(cmd('edit-status',journal))['revision']==0
    page.locator('#frame').fill('25');assert page.locator('#commit').is_disabled()
    page.locator('#frame').fill('30');page.locator('#split').click();expect(page.locator('#commit')).to_be_enabled(timeout=15000);page.locator('#commit').click();expect(page.locator('#status')).to_contain_text('revisión 1',timeout=15000)
    assert page.locator('.clip[data-role=video]').count()==2
    bounds=page.locator('.clip[data-role=video]').evaluate_all("(els)=>els.map(e=>({x:e.getBoundingClientRect().x,w:e.getBoundingClientRect().width}))")
    assert bounds[1]['x']>bounds[0]['x']+bounds[0]['w']-2,bounds
    # Native timeline R2: navigation, zoom, staged direct trim and cancellation.
    page.locator('#frame').fill('0');page.locator('#nextCut').click();assert page.locator('#frame').input_value()=='30'
    page.locator('#timelineZoom').fill('4');expect(page.locator('#timelineWindow')).to_contain_text('–')
    page.locator('#fitTimeline').click();expect(page.locator('#timelineWindow')).to_have_text('0–60 f')
    page.locator('#snapTimeline').uncheck()
    edge=page.locator('.clip[data-role=video]').nth(1).locator('.trim-handle.end').bounding_box()
    rail=page.locator('.clip[data-role=video]').nth(1).locator('..').bounding_box()
    page.mouse.move(edge['x']+edge['width']/2,edge['y']+edge['height']/2)
    page.mouse.down();page.mouse.move(edge['x']+edge['width']/2-rail['width']*5/60,edge['y']+edge['height']/2,steps=6);page.mouse.up()
    expect(page.locator('#commit')).to_be_enabled(timeout=15000)
    expect(page.locator('#editImpact')).to_contain_text('elementos afectados')
    assert json.loads(cmd('edit-status',journal))['revision']==1
    assert page.locator('.edit-ghost').count()>=1
    impact=json.loads(page.locator('#receipt').inner_text());assert impact['before_frames']==60 and impact['after_frames']==60 and any(i['end']==55 for i in impact['after']),impact
    assert impact['receipt']['revision']==2 and len(impact['receipt']['document_sha256'])==64
    page.screenshot(path=str(root/'preview/native-timeline-r2.png'))
    page.locator('#cancelEdit').click();assert page.locator('#commit').is_disabled();assert page.locator('.edit-ghost').count()==0
    page.locator('.clip[data-role=video]').nth(0).click()
    page.locator('.clip[data-role=video]').nth(1).click(modifiers=['Shift'])
    expect(page.locator('#selectionCount')).to_have_text('2 seleccionados')
    # Boundary violation must not publish a transaction.
    page.locator('#nudgeRight').click();expect(page.locator('#status')).to_contain_text('fuera de rango',timeout=15000)
    assert json.loads(cmd('edit-status',journal))['revision']==1
    page.locator('#snapTimeline').check()
    page.locator('#frame').fill('15');page.locator('#show').click();expect(page.locator('#status')).to_contain_text('Cuadro nativo SDR · 15',timeout=90000)
    rgb=page.locator('#proof').evaluate("c=>Array.from(c.getContext('2d').getImageData(c.width/2|0,c.height/2|0,1,1).data)")
    reference=p/'reference.ppm';cmd('sequence-proof',journal,15,480,reference)
    magic,dimensions,maximum,pixels=reference.read_bytes().split(b'\n',3)
    width,height=map(int,dimensions.split());assert magic==b'P6' and maximum==b'255' and len(pixels)==width*height*3
    actual=page.locator('#proof').evaluate("""async c=>{const rgba=c.getContext('2d').getImageData(0,0,c.width,c.height).data;const rgb=new Uint8Array(c.width*c.height*3);for(let i=0,j=0;i<rgba.length;i+=4,j+=3){rgb[j]=rgba[i];rgb[j+1]=rgba[i+1];rgb[j+2]=rgba[i+2]}return {width:c.width,height:c.height,sha:Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',rgb)),b=>b.toString(16).padStart(2,'0')).join('')}}""")
    assert actual=={'width':width,'height':height,'sha':hashlib.sha256(pixels).hexdigest()},actual
    assert rgb[0]>180 and rgb[0]>rgb[1]+100 and rgb[0]>rgb[2]+100 and rgb[3]==255,rgb
    page.locator('#frame').fill('56');page.locator('#play').click()
    expect(page.locator('#status')).to_contain_text('Monitor · 59',timeout=120000)
    expect(page.locator('#play')).to_be_enabled(timeout=15000)
    assert page.locator('#frame').input_value()=='59'
    page.locator('#frame').fill('50');page.locator('#playAv').click()
    expect(page.locator('#status')).to_contain_text('A/V · 59',timeout=120000)
    expect(page.locator('#playAv')).to_be_enabled(timeout=15000)
    status=page.locator('#status').inner_text();peak=float(status.split('pico ')[1].split(' ·')[0]);assert peak>0,status
    assert page.locator('#frame').input_value()=='59'
    def rpc(payload,binary=False):
     return page.evaluate("""async ({token,payload,binary})=>{const r=await fetch('/rpc',{method:'POST',headers:{'Content-Type':'application/json','X-Luma-Token':token},body:JSON.stringify(payload)});if(!r.ok)throw Error(await r.text());if(!binary)return r.json();const a=await r.arrayBuffer(),d=new DataView(a),at=32+d.getUint32(4,true)*d.getUint32(8,true)*3*d.getUint32(12,true);const pcm=a.slice(at);return {bytes:pcm.byteLength,sha:Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',pcm)),b=>b.toString(16).padStart(2,'0')).join('')}}""",{'token':token,'payload':payload,'binary':binary})
    stamp=rpc({'method':'view'})['status'];req={'method':'av_batch','revision':stamp['revision'],'document_sha256':stamp['document_sha256'],'start':30,'count':8,'mix':{'raw_dialogue':True,'master_gain':.65}}
    t=time.perf_counter();first=rpc(req,True);cold_ms=(time.perf_counter()-t)*1000;stats1=rpc({'method':'av_stats'})
    t=time.perf_counter();second=rpc(req,True);warm_ms=(time.perf_counter()-t)*1000;stats2=rpc({'method':'av_stats'})
    assert first==second and first['bytes']==8*1600*8
    assert stats2['window_renders']==stats1['window_renders'] and stats2['window_hits']==stats1['window_hits']+2
    mix=p/'mix.json';mix.write_text(json.dumps(req['mix']));reference_audio=p/'reference.raw'
    cmd('sequence-audio-cached',journal,reference_audio,p/'ref-cache',p/'ref-blocks',30*1600,8*1600,mix)
    assert first['sha']==hashlib.sha256(reference_audio.read_bytes()).hexdigest(),first
    assert stats2['resident_pcm_bytes']<=819200
    video_equivalent=page.evaluate("""async ({token,req})=>{async function get(p){const r=await fetch('/rpc',{method:'POST',headers:{'Content-Type':'application/json','X-Luma-Token':token},body:JSON.stringify(p)});if(!r.ok)throw Error(await r.text());return new Uint8Array(await r.arrayBuffer())}const a=await get(req);const {mix,...v}=req;v.method='preview_batch';const b=await get(v);return b.length>=32&&a.length===b.length+req.count*1600*8&&b.slice(4,24).every((x,i)=>x===a[i+4])&&b.slice(32).every((x,i)=>x===a[i+32])}""",{'token':token,'req':req})
    assert video_equivalent, 'A/V batch image differs from independent preview'
    expect(page.locator('#exportPerf')).to_be_hidden()
    perf=page.locator('#perf').text_content();assert 'p95' in perf
    metrics=json.loads(page.locator('#perf').get_attribute('data-metrics'));assert metrics['requested_frames']==10 and metrics['presented_frames']+metrics['dropped_frames']==10 and metrics['first_frame_ms']>=0 and metrics['scope']=='logical_canvas_updates_not_physical',metrics
    (root/'preview').mkdir(exist_ok=True);page.screenshot(path=str(root/'preview/native-session.png'))
    page.locator('#undo').click();expect(page.locator('#status')).to_contain_text('revisión 2',timeout=15000);assert page.locator('.clip[data-role=video]').count()==1
    page.locator('#close').click();expect(page.locator('#status')).to_contain_text('Sesión cerrada',timeout=15000);assert not errors,errors
    browser.close()
   assert proc.wait(timeout=15)==0
   (root/'validation').mkdir(exist_ok=True)
   (root/'validation/native-session-report.json').write_text(json.dumps({'status':'PASS','revision':2,'preview_nonmutating':True,'stale_form_disarmed':True,'token_rejected':True,'native_frame_rgba':rgb,'reference_rgb_sha256':actual['sha'],'av_peak':peak,'av_last_frame':59,'av_pcm_sha256':first['sha'],'av_cache_stats':stats2,'av_first_ms':cold_ms,'av_repeat_ms':warm_ms,'av_video_equivalent':video_equivalent,'av_transport_perf':perf,'av_logical_presentation':metrics,'acoustic_analysis':report,'agent_native_result':agent,'agent_cache_reuse':True,'composition_inspector':composition,'timeline_r2':{'zoom_fit':True,'boundary_navigation':True,'drag_preview_nonmutating':True,'cancelled':True,'multi_selection':True,'out_of_range_rejected':True,'native_impact':impact},'page_errors':errors},indent=2))
  finally:
   if proc.poll() is None:proc.terminate();proc.wait(timeout=10)
