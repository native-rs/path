param([string]$Root,[string]$Out,[string]$Harness)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
# Execute the exact original setup and functions. Only the original Focus case is called.
$runtime=[IO.File]::ReadAllText((Join-Path $Harness 'quick-sources.ps1'))
$sha=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes($runtime))).Replace('-','').ToLowerInvariant()
if($sha -cne '5de0404a1d02803c12f3bb5360f99681f5d77eabb36122effbd926d4a4e8a2de'){throw 'Pinned original QA runtime mismatch.'}
$bound=[regex]::Matches($runtime,'(?m)^\$bad=@\(\)\r?$')
if($bound.Count -ne 1){throw 'Pinned runtime must have one unmodified dispatcher boundary.'}
. ([ScriptBlock]::Create($runtime.Substring(0,$bound[0].Index))) -Root $Root -Out $Out -Harness $Harness
$verdict=$null
try {
 try {Run-Case 'Race-focus' 'refresh' 0 'focus'} catch {
  $verdict=$_.Exception.Message
  QA-Write $events 'fail_original' ([ordered]@{arm='Race-focus';message=$verdict})
 }
 $cfg=Join-Path $rootFull 'profile-Race-focus'
 $item=Get-Item -LiteralPath (Join-Path $cfg 'settings-catalogue.tsv') -ErrorAction Stop
 if($item.Length -gt 2097152 -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)){
  throw 'Refuse to read a nonstandard fixture catalogue.'
 }
 $entries=@()
 $n=0
 foreach($line in [IO.File]::ReadLines($item.FullName,[Text.Encoding]::UTF8)){
  $n++
  if($n -eq 1){
   if(!$line.StartsWith("rustyfiles-settings-catalogue"+[char]9+"2"+[char]9,[StringComparison]::Ordinal)){
    throw 'Not the exact app catalogue format.'
   }
   continue
  }
  $fields=$line.Split([char]9)
  if($fields.Length -ne 4 -or $fields[0] -ine 'Mouse settings'){continue}
  $link=$fields[3]
  $profileSafe=$link -cmatch '^page:[a-zA-Z0-9_-]{1,128}$|^cpl:Microsoft\.[a-zA-Z0-9.]{1,128}(\\[a-zA-Z0-9_.-]{1,128})?$'
  $h=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes($link))).Replace('-','').ToLowerInvariant()
  $sep=$link.IndexOf(':')
  $kind='unknown'
  if($sep -gt 0 -and $link.Substring(0,$sep) -cin 'page','cpl','cmd','shell'){$kind=$link.Substring(0,$sep)}
  $entry=[ordered]@{name_is_mouse_settings=$true;rankable_page=($kind -eq 'page' -and $fields[1] -eq '');
   link_kind=$kind;link_sha256=$h;static_identifier=if($profileSafe){$link}else{$null};candidate_index=$n}
  $entries+=@($entry)
  QA-Write $events 'catalogue_named_row' $entry
 }
 $trace=@(Rows $cfg)
 $chosen=@($trace | Where-Object {$_.phase -eq 'action' -and $_.query -eq 'mouse'})
 $late=@($trace | Where-Object {$_.phase -eq 'published' -and $_.query -eq 'mouse'})
 $catalogue=(Get-FileHash -LiteralPath $item.FullName).Hash.ToLowerInvariant()
 QA-Write $events 'replay_receipt' ([ordered]@{original_job=49870789199;original_exe_artifact=17035891798;runtime_source_sha256=$sha;
  catalogue_sha256=$catalogue;same_as_measured_catalogue=($catalogue -eq '7b06e4c9b646b1c1ddbdca62a90774363171f01f17d579e45a24b2e56e92a8ae');
  canonical_named_rows=$entries.Count;published_rows_count=$late.Count;matched_outcome_actions=$chosen.Count;
  exact_original_gate_passed=($null -eq $verdict);settings_command_not_run=$true})
 if($entries.Count -eq 0){throw 'Could not find the named row in the owned generated catalogue.'}
 if($null -ne $verdict){throw ("Original verdict retained: "+$verdict)}
} finally {$events.Dispose()}
