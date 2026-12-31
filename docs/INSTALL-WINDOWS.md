# Windows x64 portable installation
Use the exact successful GitHub Actions artifact native-studio-windows-x64, extracted into a new directory. This is an unsigned portable development distribution, not an MSI or signed commercial release. Independently obtain expected source commit and executable SHA-256 from trusted CI; a checksum from the same untrusted ZIP alone does not authenticate it. Review license inventory and third-party terms before redistribution. FFmpeg and FFprobe must already be installed from a trusted provider; not bundled or downloaded here. No Rust, Docker, Python or admin required for the installed binary.
 
From PowerShell in the extracted bundle, substitute the real hashes and provider paths:
 
    .\scripts\Install-Studio.ps1 -ExpectedCommit YOUR_40_HEX_COMMIT -ExpectedExecutableSha256 YOUR_64_HEX_SHA256 -ExpectedPresenterSha256 PRESENTER_64_HEX_SHA256 [-Ffmpeg 'C:\ffmpeg\bin\ffmpeg.exe' -Ffprobe 'C:\ffmpeg\bin\ffprobe.exe']  # opcionales: respaldo explícito, ambos o ninguno
 
The script prints a versioned path under LOCALAPPDATA\BY-MAUCHRYS\Studio. Run Launch-Studio.ps1 inside that directory with your normal PowerShell policy. Do not disable security controls. The launcher checks the installed executable SHA256, not the publisher identity or provider authenticity. No auto-launch on install, registry modifications, PATH updates or previous-version overwrite. To remove a version close Studio and remove only its installation folder. Keep projects/journals outside installation folders. GUI/hardware tests and code signing are separate gates.

## E13 HDR Studio
The Windows production artifact now includes the actual R13 presenter, built from the same checkout, tested by its WARP contracts and bound by a separately supplied SHA-256. It is copied beside Studio and checked again at launch. Existing installs need a new versioned bundle. Neither hash is a signature.
Launch the actual journal-bound LUMA Studio:
    .\Launch-Studio.ps1 -Journal 'C:\projects\journal' -HdrMode Unified
Explicit alternatives: Resident (CPU-prepared high-depth tiles, D3D11 compositor), Reference (CPU PQ10 pipe). Without Journal the old SDR desktop remains. The selected route is fixed in the launcher process; no global Windows HDR changes. Unified mode admits supported SDR/PQ sources via MF, other supported layers take the existing high-depth compatible route. Hardware/output admission is still mandatory. No silent SDR conversion. Developer builds with no INSTALL-CONFIG remain local trusted-development mode.
