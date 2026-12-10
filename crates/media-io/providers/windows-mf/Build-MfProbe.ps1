[CmdletBinding()]
param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
$vswhere=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if(!(Test-Path -LiteralPath $vswhere)){throw 'Visual Studio Build Tools with Windows SDK required'}
$vs=& $vswhere -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if(!$vs){throw 'MSVC x64 tools unavailable'}
$vc=Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
$src=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot 'mf_dxgi_probe.cpp')).Path
$out=[IO.Path]::GetFullPath($Output)
if(Test-Path -LiteralPath $out){throw 'Choose a new executable'}
$work=Join-Path ([IO.Path]::GetTempPath()) ('luma-mf-build-'+[Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($work)|Out-Null
try{
 $env:LUMA_VCVARS=$vc;$env:LUMA_MF_SOURCE=$src;$env:LUMA_MF_OUTPUT=$out
 $bat=Join-Path $work 'build.cmd'
 @'
@echo off
call "%LUMA_VCVARS%" >nul
if errorlevel 1 exit /b 1
cl /nologo /std:c++17 /EHsc /W4 /O2 "%LUMA_MF_SOURCE%" /Fe:"%LUMA_MF_OUTPUT%" /link mfplat.lib mfreadwrite.lib mfuuid.lib d3d11.lib dxgi.lib ole32.lib
exit /b %errorlevel%
'@ | Set-Content -LiteralPath $bat -Encoding ascii
 Push-Location $work
 try{& cmd.exe /d /c build.cmd;if($LASTEXITCODE -ne 0){throw 'MF provider compile failed'}}finally{Pop-Location}
 if(!(Test-Path -LiteralPath $out)){throw 'MF executable missing'}
 & $out --help
 if($LASTEXITCODE -ne 0){throw 'MF executable contract failed'}
}finally{Remove-Item Env:LUMA_VCVARS,Env:LUMA_MF_SOURCE,Env:LUMA_MF_OUTPUT -ErrorAction SilentlyContinue;Remove-Item -LiteralPath $work -Recurse -Force}
