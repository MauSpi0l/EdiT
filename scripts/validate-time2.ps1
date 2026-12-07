param([switch]$Gpu)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
function Invoke-Cargo([string[]]$Arguments) {
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed: $Arguments" }
}
Invoke-Cargo @('test','--workspace')
Invoke-Cargo @('test','-p','douno-studio','--test','production','--','--ignored','--nocapture','--test-threads=1')
Invoke-Cargo @('test','-p','douno-studio','--features','native-audio','--lib')
$features = 'desktop,native-audio'
if ($Gpu) { $features += ',gpu' }
Invoke-Cargo @('build','--release','-p','douno-studio','--features',$features)
