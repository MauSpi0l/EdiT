"""One-time import of the exact PR003 source set; CI tooling only."""
from pathlib import Path, PurePosixPath
import hashlib, json, zipfile, shutil, tempfile, subprocess
root = Path.cwd()
archives = {
    "0.9.0-source.zip": "1f11b30699c2f8739dd83db0770c02906ce5852e58307fbf97b651ff826120af",
    "0.9.1-overlay.zip": "8664d032edc25c2b1036dfee2a35bf62ca7605694519719a11daf1a27785683c",
    "0.9.2-overlay.zip": "2d1a717c4f7e2bf19863998c4b197d5820fdb37971a78707c3e86e755f76def2",
    "0.9.3-overlay.zip": "7d9a96c113d693568bc5cf046693f333ed4a95651d7d22070982bf63a390cc12",
    "0.9.3-r2-overlay.zip": "0030bc0a7d559d47b4e9ed5fc33d430658366f24fece1bc932fc96f5737ffd3e",
    "pr003-overlay.zip": "a9845de9df00fa2920313089027ac97ac0f7a0853b1efe8522667c9cb0dcb218",
}
def digest(data): return hashlib.sha256(data).hexdigest()
def safe(name):
    p = PurePosixPath(name)
    if p.is_absolute() or any(c in ("..", ".", ".git") for c in p.parts) or "\\" in name or ":" in name or not p.parts:
        raise ValueError(f"unsafe path: {name}")
    return Path(*p.parts)
files = {}
for name, expected in archives.items():
    data = (root/"workspace"/name).read_bytes()
    if digest(data) != expected: raise RuntimeError(f"wrong archive hash: {name}")
    with zipfile.ZipFile(root/"workspace"/name) as z:
        for item in z.infolist():
            if item.is_dir(): continue
            safe(item.filename)
            if item.file_size > 20_000_000: raise ValueError("file too large")
            files[item.filename] = z.read(item)
manifest_bytes = files["PUBLICATION-MANIFEST.json"]
manifest = json.loads(manifest_bytes)
if len(manifest["paths"]) != 262: raise RuntimeError("wrong manifest length")
for name, expected in manifest["paths"].items():
    safe(name)
    if digest(files[name]) != expected: raise RuntimeError(f"source mismatch: {name}")
# Keep only explicitly selected source + reviewed professional infrastructure.
keep = {
  ".github/workflows/professional-ci.yml", "CONTRIBUTING.md",
  ".github/pull_request_template.md", "docs/DEVELOPMENT.md", "docs/CAPABILITIES.md",
}
for name in keep: safe(name)
# Snapshot all output before touching the checkout.
with tempfile.TemporaryDirectory() as tmp:
    stage = Path(tmp)
    for name in manifest["paths"]:
        dest = stage/safe(name); dest.parent.mkdir(parents=True, exist_ok=True); dest.write_bytes(files[name])
    (stage/"PUBLICATION-MANIFEST.json").write_bytes(manifest_bytes)
    for name in keep:
        dest = stage/safe(name); dest.parent.mkdir(parents=True,exist_ok=True)
        shutil.copyfile(root/name, dest)
    for src,dest in [(".github/workflows/import-pr003.yml","docs/legacy-ci/import-pr003.yml"),("scripts/import-pr003.py","docs/legacy-ci/import-pr003.py")]:
        out = stage/safe(dest); out.parent.mkdir(parents=True,exist_ok=True); shutil.copyfile(root/src,out)
    # No hidden/ignored or user files are removed. This is a dedicated CI checkout.
    subprocess.run(["git","rm","-r","-f","--","."], check=True, stdout=subprocess.DEVNULL)
    shutil.copytree(stage,root,dirs_exist_ok=True)
    for name, expected in manifest["paths"].items():
        if digest((root/safe(name)).read_bytes()) != expected: raise RuntimeError(f"postcopy mismatch {name}")
print(f"Verified {len(manifest['paths'])} exact source paths; no historical binary archives included.")
