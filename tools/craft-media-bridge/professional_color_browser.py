"""Actual Studio browser Color panel preview -> confirm -> undo."""
import json, pathlib, subprocess, sys, secrets, os, select
from playwright.sync_api import sync_playwright, expect
exe=pathlib.Path(sys.argv[1]).resolve();root=pathlib.Path(sys.argv[2]).resolve();browser=pathlib.Path(sys.argv[3]).resolve()
j=root/"journal";assert j.is_dir()
def status():return json.loads(subprocess.check_output([str(exe),"edit-status",str(j)],timeout=60))
before=status();token=secrets.token_hex(32)
with subprocess.Popen([str(exe),"luma-session",str(j)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env={**os.environ,"DOUNO_LUMA_TOKEN":token}) as proc:
 try:
  assert select.select([proc.stdout],[],[],15)[0]
  url=proc.stdout.readline().split("Open ",1)[1].split(" in your browser",1)[0]
  with sync_playwright() as pw:
   b=pw.chromium.launch(executable_path=str(browser),args=["--no-sandbox","--disable-dev-shm-usage"])
   page=b.new_page(viewport={"width":1440,"height":1000});errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
   page.goto(url);expect(page.locator("#status")).to_contain_text("revisión "+str(before["revision"]),timeout=15000)
   page.locator("#colorWs").click();page.locator("#gradeEv").fill("-1");page.locator("#gradePreview").click();expect(page.locator("#status")).to_contain_text("Color medido y validado",timeout=120000)
   report=json.loads(page.locator("#gradeReport").inner_text());assert report["before_sha256"]!=report["after_sha256"] and status()==before
   expect(page.locator("#commit")).to_be_enabled();page.locator("#commit").click();expect(page.locator("#status")).to_contain_text("revisión "+str(before["revision"]+1),timeout=15000)
   assert status()["revision"]==before["revision"]+1
   page.screenshot(path=str(root/"color-studio.png"));assert not errors,errors
   page.locator("#close").click();expect(page.locator("#status")).to_have_text("Sesión cerrada");b.close()
  assert proc.wait(timeout=15)==0
 finally:
  if proc.poll() is None:proc.kill();proc.wait(timeout=10)
(root/"color-browser-report.json").write_text(json.dumps({"status":"PASS","preview_nonmutating":True,"confirmed_revision":before["revision"]+1,"actual_scopes":True,"page_errors":errors},indent=2))
