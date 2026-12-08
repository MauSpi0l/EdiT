# Windows x64 portable installation
Use the exact successful GitHub Actions artifact native-studio-windows-x64, extracted into a new directory. This is an unsigned portable development distribution, not an MSI or signed commercial release. Independently obtain expected source commit and executable SHA-256 from trusted CI; a checksum from the same untrusted ZIP alone does not authenticate it. Review license inventory and third-party terms before redistribution. FFmpeg and FFprobe must already be installed from a trusted provider; not bundled or downloaded here. No Rust, Docker, Python or admin required for the installed binary.
 
From PowerShell in the extracted bundle, substitute the real hashes and provider paths:
 
    .\scripts\Install-Studio.ps1 -ExpectedCommit YOUR_40_HEX_COMMIT -ExpectedExecutableSha256 YOUR_64_HEX_SHA256 -Ffmpeg 'C:\ffmpeg\bin\ffmpeg.exe' -Ffprobe 'C:\ffmpeg\bin\ffprobe.exe'
 
The script prints a versioned path under LOCALAPPDATA\BY-MAUCHRYS\Studio. Run Launch-Studio.ps1 inside that directory with your normal PowerShell policy. Do not disable security controls. The launcher checks the installed executable SHA256, not the publisher identity or provider authenticity. No auto-launch on install, registry modifications, PATH updates or previous-version overwrite. To remove a version close Studio and remove only its installation folder. Keep projects/journals outside installation folders. GUI/hardware tests and code signing are separate gates.


## PR-012 H R4 — installed entry point
The installed launcher accepts four explicit modes; no second engine or project schema:
    .\Launch-Studio.ps1 -Mode Doctor
    .\Launch-Studio.ps1 -Mode Desktop
    .\Launch-Studio.ps1 -Mode CheckJournal -Journal 'C:\Projects\Example\journal'
    .\Launch-Studio.ps1 -Mode Session -Journal 'C:\Projects\Example\journal'
For verified proxies add -ProxyRoot 'C:\Projects\Example\proxies'. Add -D3D11 only after hardware qualification; it requires ProxyRoot and never silently falls back to CPU. Open the private URL printed by the session; keep it secret and do not share the token. Close via Studio or Ctrl+C. Desktop remains the existing compatibility GUI. Doctor checks receipt, installed executable size/hash, lock and inventory identity, and bounded provider version calls (10 s each). It does not certify publisher identity, hardware, codecs or GUI. Session checks the native journal and uses a fresh token; no new runtime dependencies. No automatic project creation/import or export UI added; existing native journal creation/handoff commands still required. Scripts are unsigned; obey local execution policy.

Acceptance: scripts/Test-InstalledStudio.ps1 runs the installed executable on a generated video + audio fixture, checks authenticated RPC and invalid-token rejection, receives actual LAV1 data and closes without mutating the journal. It records startup elapsed time including PowerShell job overhead (not display latency). Exact Windows CI pending; physical GUI/device tests remain separate.
