# Windows installed-package smoke. No physical GUI/GPU claim. Run with PowerShell 7.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$InstallDirectory,[Parameter(Mandatory)][string]$Report)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
$launch=Join-Path $InstallDirectory 'Launch-Studio.ps1'
$exe=Join-Path $InstallDirectory 'douno-studio.exe'
$config=Get-Content -LiteralPath (Join-Path $InstallDirectory 'INSTALL-CONFIG.json') -Raw | ConvertFrom-Json
$doctor=(& $launch -Mode Doctor | Out-String | ConvertFrom-Json)
if($doctor.status -ne 'PASS' -or $doctor.source_commit -ne $config.source_commit){throw 'Doctor mismatch'}
function Run([string]$program,[string[]]$arguments){
 & $program @arguments
 if($LASTEXITCODE -ne 0){throw "Child exit code $LASTEXITCODE"}
}
$work=Join-Path ([IO.Path]::GetTempPath()) ('studio smoke '+[Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($work)|Out-Null
$job=$null
$client=$null
$uri=$null
$token=$null
function Rpc([string]$json,[string]$credential){
 $req=[Net.Http.HttpRequestMessage]::new([Net.Http.HttpMethod]::Post,($uri+'/rpc'))
 $req.Headers.Add('Origin',$uri)
 $req.Headers.Add('X-Luma-Token',$credential)
 $req.Content=[Net.Http.StringContent]::new($json)
 $req.Content.Headers.ContentType=[Net.Http.Headers.MediaTypeHeaderValue]::new('application/json')
 try{
  $res=$client.SendAsync($req).GetAwaiter().GetResult()
  try{return @{status=[int]$res.StatusCode;bytes=$res.Content.ReadAsByteArrayAsync().GetAwaiter().GetResult()}}
  finally{$res.Dispose()}
 }finally{$req.Dispose()}
}
$oldFfmpeg=$env:DOUNO_FFMPEG
$oldFfprobe=$env:DOUNO_FFPROBE
try{
 $env:DOUNO_FFMPEG=$config.ffmpeg
 $env:DOUNO_FFPROBE=$config.ffprobe
 $source=Join-Path $work 'red video.mp4'
 $tone=Join-Path $work 'tone.wav'
 $v1=Join-Path $work 'v1.json'
 $v2=Join-Path $work 'v2.json'
 $journal=Join-Path $work 'journal'
 Run $config.ffmpeg @('-hide_banner','-loglevel','error','-nostdin','-n','-f','lavfi','-i','color=c=red:s=160x90:r=30:d=2','-c:v','libx264','-pix_fmt','yuv420p','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709','-color_range','tv',$source)
 Run $config.ffmpeg @('-hide_banner','-loglevel','error','-nostdin','-n','-f','lavfi','-i','sine=frequency=440:sample_rate=48000:duration=2','-c:a','pcm_s16le',$tone)
 Run $exe @('plan',$v1,$tone,'cine','Acceptance',$source)
 $p=Get-Content -LiteralPath $v1 -Raw | ConvertFrom-Json
 $p.profile='test';$p.assume_sdr=$true;$p.shots[0].frames=60
 [IO.File]::WriteAllText($v1,($p|ConvertTo-Json -Depth 100),[Text.UTF8Encoding]::new($false))
 Run $exe @('migrate',$v1,$v2)
 Run $exe @('edit-init',$v2,$journal)
 $before=(& $launch -Mode CheckJournal -Journal $journal | Out-String | ConvertFrom-Json)
 if($before.revision -ne 0){throw 'Unexpected initial revision'}
 $rejected=$false
 try{& $launch -Mode Session -Journal $journal -D3D11}catch{$rejected=$true}
 if(!$rejected){throw 'D3D11 without proxy was accepted'}
 $watch=[Diagnostics.Stopwatch]::StartNew()
 $job=Start-Job -ScriptBlock {param($script,$j) & $script -Mode Session -Journal $j} -ArgumentList $launch,$journal
 while($watch.ElapsedMilliseconds -lt 30000 -and !$uri){
  $lines=@(Receive-Job -Job $job -ErrorAction Stop)
  foreach($line in $lines){
   if([string]$line -match '^Open (http://127\.0\.0\.1:\d+)/#([a-f0-9]{64}) in your browser'){
    $uri=$Matches[1];$token=$Matches[2];break
   }
  }
  if(!$uri -and $job.State -notin @('Running','NotStarted')){throw 'Installed session exited before readiness'}
  if(!$uri){Start-Sleep -Milliseconds 100}
 }
 if(!$uri){throw 'Installed session readiness timeout'}
 $watch.Stop()
 $handler=[Net.Http.HttpClientHandler]::new()
 $handler.UseProxy=$false
 $client=[Net.Http.HttpClient]::new($handler)
 $client.Timeout=[TimeSpan]::FromSeconds(90)
 $bad=Rpc '{"method":"view"}' ('0'*64)
 if($bad.status -ne 403){throw 'Invalid session token accepted'}
 $view=Rpc '{"method":"view"}' $token
 if($view.status -ne 200){throw 'Installed session view failed'}
 $status=([Text.Encoding]::UTF8.GetString($view.bytes)|ConvertFrom-Json).status
 if($status.revision -ne 0){throw 'Unexpected session revision'}
 $request=@{method='av_batch';revision=$status.revision;document_sha256=$status.document_sha256;start=0;count=2;mix=@{raw_dialogue=$true;master_gain=0.65}}|ConvertTo-Json -Depth 5 -Compress
 $av=Rpc $request $token
 if($av.status -ne 200 -or $av.bytes.Length -lt 32 -or [Text.Encoding]::ASCII.GetString($av.bytes,0,4) -ne 'LAV1'){throw 'Installed A/V response invalid'}
 $close=Rpc '{"method":"close"}' $token
 if($close.status -ne 200){throw 'Session close failed'}
 $null=Wait-Job -Job $job -Timeout 15
 if($job.State -ne 'Completed'){throw 'Session did not exit cleanly'}
 $null=Receive-Job -Job $job -ErrorAction Stop
 $after=(& $launch -Mode CheckJournal -Journal $journal|Out-String|ConvertFrom-Json)
 if($after.revision -ne $before.revision){throw 'Read-only playback mutated journal'}
 $result=[ordered]@{schema=1;status='PASS';source_commit=$config.source_commit;doctor=$doctor;session_ready_ms=$watch.ElapsedMilliseconds;timing_scope='includes PowerShell job startup, not physical first frame';bad_token_rejected=$true;av_response_bytes=$av.bytes.Length;journal_unchanged=$true;clean_exit=$true;physical_gui_tested=$false;hardware_tested=$false}
 [IO.File]::WriteAllText([IO.Path]::GetFullPath($Report),($result|ConvertTo-Json -Depth 6),[Text.UTF8Encoding]::new($false))
 $result|ConvertTo-Json -Depth 6
}finally{
 if($job){
  if($job.State -eq 'Running'){
   if($client -and $uri -and $token){try{$null=Rpc '{"method":"close"}' $token}catch{}}
   Stop-Job -Job $job -ErrorAction SilentlyContinue
  }
  Remove-Job -Job $job -Force -ErrorAction SilentlyContinue
 }
 if($client){$client.Dispose()}
 $env:DOUNO_FFMPEG=$oldFfmpeg
 $env:DOUNO_FFPROBE=$oldFfprobe
 Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
