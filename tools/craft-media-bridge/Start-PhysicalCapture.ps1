param(
 [Parameter(Mandatory=$true)][string]$Studio,
 [Parameter(Mandatory=$true)][string]$Journal,
 [Parameter(Mandatory=$true)][string]$PresentMon,
 [Parameter(Mandatory=$true)][string]$AudioCollector,
 [Parameter(Mandatory=$true)][string]$NewEvidenceDirectory,
 [string]$Chromium,
 [string]$Scene,
 [ValidateRange(660,1800)][int]$CaptureSeconds=900
)
$ErrorActionPreference='Stop'
if (([bool]$Chromium) -ne ([bool]$Scene)) { throw 'Supply both Chromium and Scene or neither.' }
$Studio=(Resolve-Path -LiteralPath $Studio).Path
$Journal=(Resolve-Path -LiteralPath $Journal).Path
$PresentMon=(Resolve-Path -LiteralPath $PresentMon).Path
$AudioCollector=(Resolve-Path -LiteralPath $AudioCollector).Path
if (!(Test-Path (Join-Path (Split-Path $Studio) 'edit-hdr-presenter.exe'))) { throw 'Install native presenter next to Studio.' }
if (Test-Path -LiteralPath $NewEvidenceDirectory) { throw 'Evidence directory must not exist.' }
$root=(New-Item -ItemType Directory -Path $NewEvidenceDirectory).FullName
$trace=(New-Item -ItemType Directory -Path (Join-Path $root 'native')).FullName
$pmCsv=Join-Path $root 'presentmon.csv'
$audioDir=Join-Path $root 'audio'
$env:EDIT_HDR_TRACE_DIR=$trace
$env:EDIT_HDR_SURFACE='resident'
if ($Chromium) {
 $env:EDIT_HDR_CHROMIUM_EXE=(Resolve-Path -LiteralPath $Chromium).Path
 $env:EDIT_HDR_CHROMIUM_SCENE=(Resolve-Path -LiteralPath $Scene).Path
} else {
 Remove-Item Env:EDIT_HDR_CHROMIUM_EXE,Env:EDIT_HDR_CHROMIUM_SCENE -ErrorAction SilentlyContinue
}
$bytes=New-Object byte[] 32
$rng=[System.Security.Cryptography.RandomNumberGenerator]::Create()
try {$rng.GetBytes($bytes)} finally {$rng.Dispose()}
$env:DOUNO_LUMA_TOKEN=([BitConverter]::ToString($bytes)).Replace('-','').ToLowerInvariant()
$session='EdiT-R11-'+[Guid]::NewGuid().ToString('N')
# Explicit v1 QPC timestamps, include dropped events, track ETW loss.
# Capture tool must support --track_etw_status (see documented pinned version).
$pmArgs=@('--process_name','edit-hdr-presenter.exe','--v1_metrics','--qpc_time','--track_etw_status','--no_console_stats','--session_name',$session,'--output_file',('"' + $pmCsv + '"'),'--timed',"$CaptureSeconds",'--terminate_after_timed')
$pm=Start-Process -FilePath $PresentMon -ArgumentList $pmArgs -PassThru -NoNewWindow
$au=$null
try {
 $au=Start-Process -FilePath $AudioCollector -ArgumentList @(('"' + $audioDir + '"'),"$CaptureSeconds") -PassThru -NoNewWindow
 Start-Sleep -Seconds 2
 if ($pm.HasExited -or $au.HasExited) { throw 'Capture collector exited during startup.' }
 Write-Host 'Open the Studio URL, keep its native HDR window visible, start frame 0, run exactly one full reference sequence. Silence other applications. Close Studio after playback.'
 & $Studio luma-session $Journal
 if ($LASTEXITCODE -ne 0) { throw 'Studio exited unsuccessfully.' }
 # Do not kill the collectors: completion and ETW loss counters must be retained.
 Write-Host 'Studio closed; capture collectors continue until their configured stop time.'
 $pm.WaitForExit();$au.WaitForExit()
 if ($pm.ExitCode -ne 0 -or $au.ExitCode -ne 0) { throw 'Capture collector failed; evidence is incomplete.' }
 Write-Host ('Raw evidence retained: '+$root)
} finally {
 Remove-Item Env:DOUNO_LUMA_TOKEN,Env:EDIT_HDR_TRACE_DIR -ErrorAction SilentlyContinue
 # On error terminate only this invocation's collectors; partial files cannot pass the gate.
 if (!$pm.HasExited) {$pm.Kill()}
 if ($null -ne $au -and !$au.HasExited) {$au.Kill()}
}
