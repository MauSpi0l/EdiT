# Explicit user-selected local paths; no network listener or downloads.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$StudioExe,[Parameter(Mandatory)][string]$Project,[Parameter(Mandatory)][string]$OutputDirectory,[switch]$Render)
$ErrorActionPreference='Stop'
$exe=(Resolve-Path -LiteralPath $StudioExe).Path
$projectPath=(Resolve-Path -LiteralPath $Project).Path
$out=[IO.Path]::GetFullPath($OutputDirectory)
if(Test-Path -LiteralPath $out){throw 'Choose a new output directory'}
$raw=& $exe luma-audit $projectPath
if($LASTEXITCODE -ne 0){throw 'Project audit failed'}
$a=($raw -join "`n") | ConvertFrom-Json
if(!$a.ready){$a.blockers | ForEach-Object {Write-Host $_};throw 'Unsupported edits: native transfer blocked'}
$bindings=@()
foreach($s in $a.sources){
 Write-Host "Select original: $($s.name) [$($s.asset_id)]"
 $path=Read-Host 'Absolute file path (without quotation marks)'
 $f=Get-Item -LiteralPath $path
 if($f.PSIsContainer -or $f.Name -ne $s.name -or $f.Length -ne $s.bytes){throw 'Selected file metadata differs'}
 $bindings+=@{asset_id=$s.asset_id;path=$f.FullName;sha256=(Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
}
$tmp=Join-Path ([IO.Path]::GetTempPath()) ('luma-bind-'+[Guid]::NewGuid().ToString('N')+'.json')
try{
 [IO.File]::WriteAllText($tmp,(@{schema=1;sources=$bindings}|ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
 & $exe luma-import $projectPath $tmp $out
 if($LASTEXITCODE -ne 0){throw 'Native import failed; no complete handoff unless receipt exists'}
 if($Render){
  & $exe sequence-render-mixed (Join-Path $out 'journal') (Join-Path $out 'delivery.mp4') (Join-Path $out 'source-cache') (Join-Path $out 'block-cache') (Join-Path $out 'mix.json')
  if($LASTEXITCODE -ne 0){throw 'Native export failed; imported journal retained'}
 }
}finally{if(Test-Path -LiteralPath $tmp){Remove-Item -LiteralPath $tmp -Force}}
