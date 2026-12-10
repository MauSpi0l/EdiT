"""Real decoder acceptance on generated fixtures. Developer test only."""
import json, os
from pathlib import Path
from playwright.sync_api import sync_playwright
ROOT=Path(__file__).resolve().parents[1]; html=(ROOT/'dist/LUMA-Studio.html').read_text(encoding='utf-8'); report={}
(ROOT/'preview').mkdir(exist_ok=True);(ROOT/'validation').mkdir(exist_ok=True)
with sync_playwright() as pw:
 b=pw.chromium.launch(executable_path=os.environ.get('CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox','--disable-dev-shm-usage'])
 page=b.new_page(viewport={'width':1440,'height':900}); errors=[];page.on('pageerror',lambda e:errors.append(str(e)))
 page.evaluate("""()=>{const m=new Map();Object.defineProperty(window,'localStorage',{configurable:true,value:{getItem:k=>m.get(k)??null,setItem:(k,v)=>m.set(k,String(v)),removeItem:k=>m.delete(k)}})}""");page.set_content(html);page.wait_for_function('window.LUMA_STUDIO !== undefined');page.on('dialog',lambda d:d.accept())
 page.locator('[data-action=newProject]').click();assert len(page.evaluate('LUMA_STUDIO.project.clips'))==0
 page.locator('#mediaFile').set_input_files([str(ROOT/'tests/fixtures/demo.webm'),str(ROOT/'tests/fixtures/tone.wav'),str(ROOT/'tests/fixtures/demo.mp4')]);page.wait_for_function("document.querySelector('#statusText').textContent.includes('importados')",timeout=60000)
 p=page.evaluate('LUMA_STUDIO.project');assets={a['name']:a for a in p['assets']};assert {'demo.webm','tone.wav','demo.mp4'}<=set(assets),p
 report['imported']={k:{'frames':v['duration'],'width':v['local']['width'],'height':v['local']['height']} for k,v in assets.items()}
 vid=assets['demo.webm']['id'];audio=assets['tone.wav']['id']
 page.locator(f'[data-asset="{vid}"]').dblclick();page.locator(f'[data-asset="{audio}"]').dblclick();page.wait_for_function('LUMA_STUDIO.media.videoReady>=2',timeout=15000)
 assert page.evaluate(f'!!LumaMedia.get("{vid}").thumb');assert page.evaluate(f'LumaMedia.get("{audio}").peaks.some(x=>x>0.01)');assert len(page.evaluate('LUMA_STUDIO.project.clips'))==2
 page.evaluate('LUMA_STUDIO.setFrame(30)');page.wait_for_function('Math.abs(LUMA_STUDIO.media.videoTime-1)<.07');report['seek_seconds']=page.evaluate('LUMA_STUDIO.media.videoTime')
 page.locator('#playButton').click();page.wait_for_function('LUMA_STUDIO.frame>=55 && !LUMA_STUDIO.media.videoPaused',timeout=15000);page.wait_for_timeout(250)
 report['playback']=page.evaluate('({frame:LUMA_STUDIO.frame,...LUMA_STUDIO.media,meters:LumaMedia.levels()})');assert report['playback']['active']==2;assert abs(report['playback']['videoTime']-report['playback']['frame']/30)<.3;assert max(report['playback']['meters'])>0
 page.screenshot(path=str(ROOT/'preview/studio-real-media.png'));page.locator('#playButton').click();page.wait_for_function('LUMA_STUDIO.media.videoPaused');f=page.evaluate('LUMA_STUDIO.frame');page.wait_for_timeout(200);assert page.evaluate('LUMA_STUDIO.frame')==f
 page.evaluate('LUMA_STUDIO.setFrame(45)');page.wait_for_function('Math.abs(LUMA_STUDIO.media.videoTime-1.5)<.07');page.evaluate('LUMA_STUDIO.actions.split()');assert len(page.evaluate('LUMA_STUDIO.project.clips'))>=3
 q=page.evaluate('LUMA_STUDIO.project');assert all('url' not in a.get('local',{}) for a in q['assets']);assert not errors,errors
 page.evaluate('LUMA_STUDIO.setFrame(120)');mp4=assets['demo.mp4']['id'];page.locator(f'[data-asset="{mp4}"]').dblclick();page.wait_for_function('LUMA_STUDIO.media.videoReady>=2',timeout=15000);page.evaluate('LUMA_STUDIO.setFrame(119)');page.locator('#playButton').click();page.wait_for_function('LUMA_STUDIO.frame>=130 && !LUMA_STUDIO.media.videoPaused',timeout=15000);report['mp4_transition']=page.evaluate('({frame:LUMA_STUDIO.frame,time:LUMA_STUDIO.media.videoTime})');assert abs(report['mp4_transition']['time']-(report['mp4_transition']['frame']-120)/30)<.3;page.locator('#playButton').click()
 before=len(page.evaluate('LUMA_STUDIO.project.assets'));bad=page.evaluate("()=>LUMA_STUDIO.importFiles([new File(['not a movie'],'bad.mp4',{type:'video/mp4'})])");assert bad['good']==0 and bad['errors'] and len(page.evaluate('LUMA_STUDIO.project.assets'))==before;report['corrupt_rejected']=True
 other=b.new_page();other.set_content(html);other.wait_for_function('window.LUMA_STUDIO !== undefined');other.evaluate('(q)=>LUMA_STUDIO.loadFixture(q)',q);assert other.evaluate('LUMA_STUDIO.media.linked')==0
 other.locator('[data-action=relinkMedia]').click();other.locator('#mediaFile').set_input_files(str(ROOT/'tests/fixtures/demo.webm'));other.wait_for_function("document.querySelector('#statusText').textContent.includes('revinculados')",timeout=20000);assert other.evaluate('LUMA_STUDIO.media.linked')==1
 assert not errors,errors;report['errors']=errors;report['relink']='PASS';report['status']='PASS';b.close()
(ROOT/'validation/media-report.json').write_text(json.dumps(report,indent=2,ensure_ascii=False),encoding='utf-8');print(json.dumps(report,indent=2,ensure_ascii=False))
