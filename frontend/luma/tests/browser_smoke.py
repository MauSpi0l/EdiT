"""Browser interaction acceptance. Native engine and physical GPU not tested."""
import json,os,statistics
from pathlib import Path
from playwright.sync_api import sync_playwright
ROOT=Path(__file__).resolve().parents[1]; html=(ROOT/'dist/LUMA-Studio.html').read_text(encoding='utf-8');out=ROOT/'preview';out.mkdir(exist_ok=True);(ROOT/'validation').mkdir(exist_ok=True);report={}
with sync_playwright() as pw:
 b=pw.chromium.launch(executable_path=os.environ.get('CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox','--disable-dev-shm-usage'])
 page=b.new_page(viewport={'width':1440,'height':900},device_scale_factor=1);errors=[];page.on('pageerror',lambda e:errors.append(str(e)))
 page.evaluate("""()=>{const m=new Map();Object.defineProperty(window,'localStorage',{configurable:true,value:{getItem:k=>m.get(k)??null,setItem:(k,v)=>m.set(k,String(v)),removeItem:k=>m.delete(k)}})}""")
 page.set_content(html);page.wait_for_function('window.LUMA_STUDIO !== undefined');page.wait_for_timeout(300)
 def state():return page.evaluate('LUMA_STUDIO.project')
 def clip(i):return next(c for c in state()['clips'] if c['id']==i)
 def action(a):page.evaluate('(a)=>LUMA_STUDIO.actions[a]()',a)
 def seek(f):page.evaluate('(f)=>LUMA_STUDIO.setFrame(f)',f)
 def loc(f,y):
  r=page.locator('#timelineScroll').bounding_box();z=page.evaluate('LUMA_STUDIO.zoom');return r['x']+f*z,r['y']+y
 def drag(f,y,to,dy=None):
  x,yy=loc(f,y);xx,yyy=loc(to,y if dy is None else dy);page.mouse.move(x,yy);page.mouse.down();page.mouse.move(xx,yyy,steps=9);page.mouse.up();page.wait_for_timeout(60)
 assert len(state()['clips'])==12;page.screenshot(path=str(out/'studio-edit.png'))
 action('snap');drag(350,55,380);assert clip('t1')['start']==330,clip('t1')
 drag(503,55,480);assert clip('t1')['out']==151,clip('t1')
 page.keyboard.press('c');x,y=loc(400,55);page.mouse.click(x,y);assert len(state()['clips'])==13
 page.keyboard.press('Control+z');assert len(state()['clips'])==12;page.keyboard.press('Control+Shift+z');assert len(state()['clips'])==13;page.keyboard.press('Control+z');page.keyboard.press('v')
 page.evaluate("LUMA_STUDIO.select(['t1'])");seek(450);page.keyboard.press('m');assert any(m['frame']==450 for m in state()['markers']);page.keyboard.press('i');assert state()['range']['in']==450;seek(900);page.keyboard.press('o');assert state()['range']['out']==900
 page.evaluate("LUMA_STUDIO.select(['v2'])");seek(375);page.locator('input[data-prop=scale]').fill('125');page.locator('input[data-prop=scale]').press('Tab');assert clip('v2')['effects']['scale']==125
 page.locator('button.key[data-key=scale]').click();assert clip('v2')['keyframes']['scale'][0]['frame']==135
 seek(390);page.locator('button.key[data-key=scale]').click();assert clip('v2')['keyframes']['scale'][-1]['frame']==150
 page.locator('button[data-workspace="Color"]').click();assert page.locator('input[data-prop=exposure]').is_visible()
 page.locator('button[data-workspace="Audio"]').click();assert page.locator('input[data-prop=volume]').is_visible()
 page.locator('button[data-workspace="Edición"]').click();r=page.locator('#splitLeft').bounding_box();page.mouse.move(r['x']+2,r['y']+30);page.mouse.down();page.mouse.move(r['x']+37,r['y']+30,steps=6);page.mouse.up();assert page.evaluate('LUMA_STUDIO.layout.left')>280
 page.locator('button[data-action=maximizeMonitor]').click();assert page.locator('#app').get_attribute('data-max')=='monitor';page.keyboard.press('Escape');assert page.locator('#app').get_attribute('data-max')==''
 action('addTrack');page.locator('#popover button').filter(has_text='Pista de video').click();assert len(state()['tracks'])==6
 page.evaluate("LUMA_STUDIO.select(['v2']);LUMA_STUDIO.setFrame(375)");old=clip('v2')['start'];page.locator('[data-track-id=V1][data-track-action=locked]').click();action('delete');assert clip('v2')['start']==old;page.locator('[data-track-id=V1][data-track-action=locked]').click()
 action('save');assert page.evaluate("JSON.parse(localStorage.getItem(STUDIO_CONFIG.storageKey)).clips.length")==len(state()['clips'])
 page.keyboard.press('Control+Shift+p');assert page.locator('#commandDialog').is_visible();page.locator('#commandSearch').fill('Guardar proyecto');page.locator('#commandSearch').press('Enter');assert not page.locator('#commandDialog').is_visible()
 page.locator('[data-action=exportWorkspace]').click();assert page.locator('#exportDialog').is_visible();page.keyboard.press('Escape');page.locator('button[data-workspace="Edición"]').click()
 stress=page.evaluate("""()=>{const q=StudioModel.defaults();q.duration=10000;q.range={in:0,out:q.duration};q.markers=[];q.tracks=[...q.tracks,{id:'V3',name:'B-roll',type:'video',height:48,locked:false,mute:false,solo:false}];q.clips=[];for(let t of q.tracks){for(let i=0;i<100;i++){q.clips.push({id:t.id+'-'+i,assetId:t.type==='audio'?'voice':'ridge',trackId:t.id,start:i*90,in:0,out:75,speed:100,effects:StudioModel.properties(),keyframes:{}})}}LUMA_STUDIO.loadFixture(q);LUMA_STUDIO.renderNow();return{total:q.clips.length,drawn:LUMA_STUDIO.drawn}}""");assert stress['total']==600 and 0<stress['drawn']<600,stress
 times=page.evaluate("""()=>{let a=[];for(let i=0;i<80;i++){let s=performance.now();LUMA_STUDIO.setFrame(i*3);LUMA_STUDIO.renderNow();a.push(performance.now()-s)}return a}""");stress['median_sync_draw_ms']=round(statistics.median(times),3);stress['p95_sync_draw_ms']=round(sorted(times)[int(.95*(len(times)-1))],3);stress['scope']='Software/headless synchronous draw; not hardware FPS.'
 assert not errors,errors;report['desktop']={'status':'PASS','errors':errors,'stress':stress};page.close()
 mobile=b.new_page(viewport={'width':390,'height':844},device_scale_factor=1);errs=[];mobile.on('pageerror',lambda e:errs.append(str(e)));mobile.set_content(html);mobile.wait_for_function('window.LUMA_STUDIO !== undefined');mobile.wait_for_timeout(200);dims=mobile.evaluate('({scrollWidth:document.documentElement.scrollWidth,width:innerWidth})');assert dims['scrollWidth']<=dims['width']+1,dims;assert not errs,errs;report['mobile']={'status':'PASS','dimensions':dims,'errors':errs};mobile.close();b.close()
(ROOT/'validation/browser-report.json').write_text(json.dumps(report,indent=2,ensure_ascii=False),encoding='utf-8');print(json.dumps(report,indent=2,ensure_ascii=False))
