# Hardware provider qualification; Windows only. No automatic decoder switching.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Source,[Parameter(Mandatory)][string]$Report,[string]$Ffmpeg='ffmpeg',[ValidateRange(1,300)][int]$Frames=60)
$ErrorActionPreference='Stop'
$src=(Resolve-Path -LiteralPath $Source).Path
$dest=[IO.Path]::GetFullPath($Report)
if(Test-Path -LiteralPath $dest){throw 'Choose a new report'}
if([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT){throw 'Windows required'}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class LumaWindowsProbe {
 [DllImport("mfplat.dll", ExactSpelling=true)] static extern int MFStartup(uint version,uint flags);
 [DllImport("mfplat.dll", ExactSpelling=true)] static extern int MFShutdown();
 [DllImport("d3d11.dll", ExactSpelling=true)] static extern int D3D11CreateDevice(IntPtr adapter,int driver,IntPtr software,uint flags,IntPtr levels,uint count,uint sdk,out IntPtr device,out uint feature,out IntPtr context);
 public static int[] Probe() {
  int mf=unchecked((int)0x80004005), shutdown=mf, d3d=mf; uint feature=0; IntPtr dev=IntPtr.Zero,ctx=IntPtr.Zero;
  try { mf=MFStartup(0x00020070,0); if(mf>=0) shutdown=MFShutdown(); } catch(DllNotFoundException) {} catch(EntryPointNotFoundException) {}
  try { d3d=D3D11CreateDevice(IntPtr.Zero,1,IntPtr.Zero,0x820,IntPtr.Zero,0,7,out dev,out feature,out ctx); }
  catch(DllNotFoundException) {} catch(EntryPointNotFoundException) {}
  finally { if(ctx!=IntPtr.Zero) Marshal.Release(ctx); if(dev!=IntPtr.Zero) Marshal.Release(dev); }
  return new int[]{mf,shutdown,d3d,(int)feature};
 }
}
'@
$api=[LumaWindowsProbe]::Probe()
$work=Join-Path ([IO.Path]::GetTempPath()) ('luma-hw-'+[Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($work)|Out-Null
function Decode($mode){
 $out=Join-Path $work ($mode+'.sha')
 $log=Join-Path $work ($mode+'.log')
 $opt=@()
 $filter='format=nv12'
 if($mode -eq 'd3d11va'){$opt=@('-hwaccel','d3d11va','-hwaccel_output_format','d3d11');$filter='hwdownload,format=nv12'}
 $sw=[Diagnostics.Stopwatch]::StartNew()
 # Explicit hardware surfaces + hwdownload prevent silent software qualification.
 $previous=$ErrorActionPreference
 try{$ErrorActionPreference='Continue';& $Ffmpeg -hide_banner -nostdin -loglevel error @opt -i $src -map '0:v:0' -an -sn -dn -frames:v $Frames -vf $filter -f framehash -hash sha256 -n $out 2> $log;$exit=$LASTEXITCODE}finally{$ErrorActionPreference=$previous}
 $sw.Stop()
 $rows=@()
 if($exit -eq 0 -and (Test-Path -LiteralPath $out)){$rows=@(Get-Content -LiteralPath $out|Where-Object{$_ -match '^\s*\d+,'})}
 return @{exit=$exit;elapsed_ms=$sw.Elapsed.TotalMilliseconds;frames=$rows.Count;rows=$rows;diagnostic=(Get-Content -LiteralPath $log -Raw -ErrorAction SilentlyContinue)}
}
try{
 $cpu=Decode 'cpu'
 $gpu=Decode 'd3d11va'
 $match=$false
 if($cpu.exit -eq 0 -and $gpu.exit -eq 0 -and $cpu.frames -gt 0 -and $cpu.frames -eq $gpu.frames){$match=(($cpu.rows -join "`n") -ceq ($gpu.rows -join "`n"))}
 $obj=@{schema=1;source_sha256=(Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash.ToLowerInvariant();mf_startup_hresult=$api[0];mf_shutdown_hresult=$api[1];d3d11_create_hresult=$api[2];d3d_feature_level=$api[3];software=$cpu;hardware=$gpu;framehash_exact=$match;hardware_decode_qualified=($match -and $api[2] -ge 0);mf_source_reader_connected=$false;scope='NV12 8-bit qualification only; no compositor or physical latency claim'}
 [IO.File]::WriteAllText($dest,($obj|ConvertTo-Json -Depth 6),[Text.UTF8Encoding]::new($false))
 $obj|ConvertTo-Json -Depth 6
}finally{Remove-Item -LiteralPath $work -Recurse -Force}
