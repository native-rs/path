#Requires -Version 7.3
[CmdletBinding()]
param([Parameter(Mandatory)][string]$IndexExe,[Parameter(Mandatory)][string]$Out)
$ErrorActionPreference='Stop'
$report=[ordered]@{schema=1; stage='preflight'; status='blocked'; error=$null; cleanup='not needed'; cache='warm filesystem, fresh process/index each arm'; trials=@()}
$diskPath=$null; $owned=$false; $outPath=$null; $before=@(); $size=512MB; $code=2
function Beneath([string]$P,[string]$Base) {
  return $Base -and $P.StartsWith(([IO.Path]::GetFullPath($Base).TrimEnd('\','/')+'\'),[StringComparison]::OrdinalIgnoreCase)
}
function OwnImage {
  if (!$owned -or !(Test-Path -LiteralPath $diskPath -PathType Leaf)) { throw 'No exact QA-owned VHDX file' }
  $v=Get-VHD -Path $diskPath
  if ([IO.Path]::GetFullPath([string]$v.Path) -ne $diskPath -or [uint64]$v.Size -ne $size) { throw 'Virtual disk file path or provisioned size differs' }
  return $v
}
function OwnDisk([string]$Style) {
  $v=OwnImage
  if (!$v.Attached -or $null -eq $v.DiskNumber -or [int]$v.DiskNumber -lt 1 -or $before -contains [int]$v.DiskNumber) { throw 'VHD is not attached as a verifiably new disk' }
  $d=Get-Disk -Number $v.DiskNumber
  $bus=([string]$d.BusType -replace '[ _-]','').ToLowerInvariant()
  if ([int]$d.Number -ne [int]$v.DiskNumber -or $d.IsBoot -or $d.IsSystem -or $d.IsReadOnly -or $d.IsOffline -or
      $bus -notin @('filebackedvirtual','15') -or [string]$d.PartitionStyle -ne $Style -or [uint64]$d.Size -ne $size) { throw "Owned VHD safety guard failed ($Style expected)" }
  return $d
}
function Corpus([string]$Root,[string]$Nonce) {
  $bytes=[byte[]]@(82,70,65,66)
  [void][IO.Directory]::CreateDirectory($Root)
  [IO.File]::WriteAllText((Join-Path $Root '.rf-index-ab-owned'),$Nonce,[Text.UTF8Encoding]::new($false))
  $many=[IO.Directory]::CreateDirectory((Join-Path $Root 'many')).FullName
  for ($d=0;$d -lt 384;$d++) {
    $sub=[IO.Directory]::CreateDirectory((Join-Path $many ('g{0:D2}\d{1:D4}' -f [int][Math]::Floor($d/64.0),$d))).FullName
    for ($i=0;$i -lt 96;$i++) {
      $stem=if ($i % 5 -eq 0) { 'Снимок-Şarkı-日本語' } else { 'asset-package-data' }
      [IO.File]::WriteAllBytes((Join-Path $sub ('{0}-{1:D4}-{2:D3}.txt' -f $stem,$d,$i)),$bytes)
    }
  }
  $wide=[IO.Directory]::CreateDirectory((Join-Path $Root 'wide')).FullName
  for ($i=0;$i -lt 8192;$i++) {
    $stem=if ($i % 5 -eq 0) { 'Отчёт-ışık-日本語' } else { 'package-metadata' }
    [IO.File]::WriteAllBytes((Join-Path $wide ('{0}-{1:D5}.json' -f $stem,$i)),$bytes)
  }
  $hidden=[IO.Directory]::CreateDirectory((Join-Path $Root 'hidden')).FullName
  [IO.File]::SetAttributes($hidden,[IO.FileAttributes]::Hidden)
  $known=Join-Path $hidden 'fixture-original.txt'
  [IO.File]::WriteAllBytes($known,$bytes)
  New-Item -ItemType HardLink -Path (Join-Path $Root 'fixture-hardlink.txt') -Target $known | Out-Null
  New-Item -ItemType Junction -Path (Join-Path $Root 'not-followed') -Target $hidden | Out-Null
  $cache=[IO.Directory]::CreateDirectory((Join-Path $Root 'cache')).FullName
  [IO.File]::WriteAllText((Join-Path $cache 'CACHEDIR.TAG'),'fixture marker')
  [IO.File]::WriteAllBytes((Join-Path $cache 'not-indexed.dat'),$bytes)
  return 45455
}
function Measure-Arm([string]$Mode,[string]$Group) {
  if ((Get-Partition -DriveLetter $letter).DiskNumber -ne (OwnDisk 'GPT').Number -or
      !(Test-Path -LiteralPath (Join-Path $root '.rf-index-ab-owned') -PathType Leaf)) { throw 'Fixture no longer belongs to the owned disk' }
  $info=[Diagnostics.ProcessStartInfo]::new()
  $info.FileName=$exe
  $info.WorkingDirectory=[IO.Path]::GetDirectoryName($exe)
  $info.UseShellExecute=$false; $info.RedirectStandardOutput=$true; $info.RedirectStandardError=$true
  foreach ($a in @([string]$letter,$nonce,$Mode)) { $info.ArgumentList.Add($a) }
  $proc=[Diagnostics.Process]::Start($info)
  try {
    $stdout=$proc.StandardOutput.ReadToEndAsync(); $stderr=$proc.StandardError.ReadToEndAsync()
    if (!$proc.WaitForExit(90000)) {
      # Do not dismount a volume being read. This handle is the exact child just created above.
      $proc.Kill(); $proc.WaitForExit()
      throw "QA-owned index example timed out in $Mode"
    }
    if ($proc.ExitCode) { throw "Index example $Mode exited $($proc.ExitCode): $($stderr.GetAwaiter().GetResult())" }
    $o=$stdout.GetAwaiter().GetResult().Trim() | ConvertFrom-Json -AsHashtable
    if ($o.mode -ne $Mode -or $o.live -ne $expectedLive -or $o.digest -notmatch '^[0-9a-f]{64}$' -or
        $o.process_id -ne $proc.Id) { throw "Unexpected mode, PID, BLAKE3 or live count for $Mode" }
    foreach ($k in @('wall_ms','cpu_ms','private_before_bytes','private_after_bytes','sampled_peak_private_bytes','private_samples','peak_working_set_bytes')) {
      if (!$o.Contains($k) -or ![double]::IsFinite([double]$o[$k]) -or [double]$o[$k] -lt 0) { throw "Invalid scalar $k" }
    }
    if ($o.wall_ms -le 0 -or $o.wall_ms -gt 90000 -or $o.cpu_ms -gt 16*$o.wall_ms+100 -or
        !$o.private_before_bytes -or !$o.private_after_bytes -or $o.sampled_peak_private_bytes -gt 1GB -or
        $o.peak_working_set_bytes -gt 1GB -or $o.sampled_peak_private_bytes -lt $o.private_after_bytes) { throw 'Untrustworthy timing/CPU or memory scalar' }
    $o['group']=$Group
    return $o
  } finally { $proc.Dispose() }
}
function Pct([double[]]$Values,[double]$P) {
  $v=@($Values | Sort-Object)
  if ($v.Count -lt 1) { throw 'No samples' }
  if ($P -eq 0.5 -and $v.Count % 2 -eq 0) { return ($v[$v.Count/2-1] + $v[$v.Count/2])/2.0 }
  return $v[[int][Math]::Ceiling($P*$v.Count)-1]
}
try {
  if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$IsWindows) {
    throw 'Only the disposable GitHub-hosted Windows runner is allowed'
  }
  $outPath=[IO.Path]::GetFullPath($Out)
  if (!(Beneath $outPath $env:GITHUB_WORKSPACE) -and !(Beneath $outPath $env:RUNNER_TEMP)) { $outPath=$null; throw 'Out must be a file in the hosted checkout or runner temp' }
  $exe=(Resolve-Path -LiteralPath $IndexExe).Path
  if (![IO.File]::Exists($exe) -or [IO.Path]::GetFileName($exe) -ne 'index_name_build_ab.exe' -or
      (!(Beneath $exe $env:GITHUB_WORKSPACE) -and !(Beneath $exe $env:RUNNER_TEMP))) { throw 'Expected the isolated index A/B executable' }
  $principal=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
  if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'No administrator token for disposable VHD fixture' }
  foreach ($n in @('New-VHD','Mount-VHD','Get-VHD','Dismount-VHD','Get-Disk','Initialize-Disk','New-Partition','Format-Volume','Get-Volume','Get-Partition')) {
    if (!(Get-Command $n -ErrorAction SilentlyContinue)) { throw "Hosted VHD/Storage capability unavailable: $n" }
  }
  $base=(Resolve-Path -LiteralPath $env:RUNNER_TEMP).Path
  $nonce=[Guid]::NewGuid().ToString('N')
  $temp=[IO.Path]::GetFullPath((Join-Path $base "rf-index-ab-vhd-$nonce"))
  if (!(Beneath $temp $base) -or (Test-Path -LiteralPath $temp)) { throw 'Cannot prove a unique owned scratch directory' }
  $before=@(Get-Disk | ForEach-Object Number)
  [void][IO.Directory]::CreateDirectory($temp)
  $diskPath=[IO.Path]::GetFullPath((Join-Path $temp 'synthetic-only.vhdx'))
  if (Test-Path -LiteralPath $diskPath) { throw 'Refusing to reuse a VHD image' }
  New-VHD -Path $diskPath -SizeBytes $size -Dynamic | Out-Null
  $owned=$true
  [void](OwnImage)
  Mount-VHD -Path $diskPath -NoDriveLetter -Passthru | Out-Null
  $disk=OwnDisk 'RAW'
  Initialize-Disk -Number $disk.Number -PartitionStyle GPT -PassThru | Out-Null
  $disk=OwnDisk 'GPT'
  $part=New-Partition -DiskNumber $disk.Number -UseMaximumSize -AssignDriveLetter
  if ($part.DiskNumber -ne (OwnDisk 'GPT').Number -or !$part.DriveLetter -or
      (([string]$part.DriveLetter+':') -eq $env:SystemDrive)) { throw 'Refusing to format an unverified partition' }
  $label='RFIDX-' + $nonce.Substring(0,8).ToUpperInvariant(); $letter=[char]$part.DriveLetter
  Format-Volume -Partition $part -FileSystem NTFS -NewFileSystemLabel $label -Confirm:$false | Out-Null
  if ((Get-Partition -DriveLetter $letter).DiskNumber -ne (OwnDisk 'GPT').Number) { throw 'Drive letter no longer belongs to the owned VHD' }
  $v=Get-Volume -DriveLetter $letter
  if ($v.FileSystem -ne 'NTFS' -or $v.FileSystemLabel -ne $label) { throw 'Fixture volume label/filesystem did not verify' }
  $report.stage='fixture'; $report.vhd_size_bytes=$size
  $root=Join-Path ([string]$letter+':\') "rf-index-ab-$nonce"
  if (Test-Path -LiteralPath $root) { throw 'Fixture path already exists' }
  $expectedLive=Corpus $root $nonce
  $report.fixture=[ordered]@{payload_files=45056; expected_live_including_root=$expectedLive; contains=@('ASCII/Unicode','many small directories','one wide directory','hidden file and directory','hardlink','non-followed junction','CACHEDIR.TAG')}
  $report.stage='measure'
  $trials=[Collections.Generic.List[object]]::new()
  foreach ($m in @('stock','append')) { $trials.Add((Measure-Arm $m 'warmup')); $report.trials=$trials.ToArray() }
  foreach ($m in @('stock','stock')) { $trials.Add((Measure-Arm $m 'AA')); $report.trials=$trials.ToArray() }
  for ($r=1;$r -le 3;$r++) {
    foreach ($m in @('stock','append','append','stock')) {
      $trials.Add((Measure-Arm $m "ABBA-$r")); $report.trials=$trials.ToArray()
    }
  }
  $a=@($trials | Where-Object { $_.mode -eq 'stock' -and $_.group -like 'ABBA-*' })
  $b=@($trials | Where-Object { $_.mode -eq 'append' -and $_.group -like 'ABBA-*' })
  $aa=@($trials | Where-Object group -eq 'AA')
  $sum=@($trials.digest | Sort-Object -Unique)
  if ($sum.Count -ne 1 -or $a.Count -ne 6 -or $b.Count -ne 6 -or $aa.Count -ne 2) { throw 'Path/flag/FRN parity or sample-count failure' }
  $report.digest=$sum[0]
  $stats=[ordered]@{}
  foreach ($k in @('wall_ms','cpu_ms','sampled_peak_private_bytes','peak_working_set_bytes')) {
    $ma=Pct @($a | ForEach-Object { $_[$k] }) 0.50; $mb=Pct @($b | ForEach-Object { $_[$k] }) 0.50
    $pa=Pct @($a | ForEach-Object { $_[$k] }) 0.95; $pb=Pct @($b | ForEach-Object { $_[$k] }) 0.95
    $stats[$k]=[ordered]@{stock_median=$ma; append_median=$mb; stock_p95=$pa; append_p95=$pb; gain_pct=$(if ($ma -gt 0) { 100*($ma-$mb)/$ma } else { $null })}
  }
  $report.metrics=$stats
  $aaSpread=[math]::Abs($aa[0].wall_ms-$aa[1].wall_ms)
  $aaLimit=[math]::Max(10.0,0.15*(($aa[0].wall_ms+$aa[1].wall_ms)/2.0))
  $report.aa_wall_delta_ms=$aaSpread; $report.aa_wall_limit_ms=$aaLimit
  $report.stage='gate'
  $report.thresholds=@{min_median_gain_pct=5; max_material_wall_p95_increase='max(5%, 10ms)'; max_material_cpu_p95_increase='max(5%, 16ms)'; max_material_memory_p95_increase='max(2%, 2MiB)'; min_private_samples_per_arm=3}
  $w=$stats.wall_ms; $c=$stats.cpu_ms; $p=$stats.sampled_peak_private_bytes; $s=$stats.peak_working_set_bytes
  $code=1
  if ($aaSpread -gt $aaLimit -or @(($a+$b) | Where-Object private_samples -lt 3).Count) { $report.status='matched_but_noisy_or_insufficient' }
  elseif ($w.append_p95 -gt $w.stock_p95+[math]::Max(10.0,0.05*$w.stock_p95) -or
          $c.append_p95 -gt $c.stock_p95+[math]::Max(16.0,0.05*$c.stock_p95) -or
          $p.append_p95 -gt $p.stock_p95+[math]::Max(2MB,0.02*$p.stock_p95) -or
          $s.append_p95 -gt $s.stock_p95+[math]::Max(2MB,0.02*$s.stock_p95)) { $report.status='matched_but_p95_regressed' }
  elseif (($null -eq $w.gain_pct -or $w.gain_pct -lt 5) -and ($null -eq $c.gain_pct -or $c.gain_pct -lt 5)) { $report.status='matched_but_gain_unproven' }
  else { $report.status='pass'; $code=0 }
} catch {
  $report.error=$_.Exception.Message
  if ($report.stage -in @('measure','gate')) { $report.status='failed'; $code=1 }
} finally {
  # Only the owned image may be dismounted; never traverse or remove anything inside it.
  if ($owned -and $diskPath) {
    try {
      if ((OwnImage).Attached) { Dismount-VHD -Path $diskPath -Confirm:$false }
      if ((OwnImage).Attached) { throw 'Owned VHD remains attached; it was not removed' }
      Remove-Item -LiteralPath $diskPath
      Remove-Item -LiteralPath (Split-Path -Parent $diskPath)
      $report.cleanup='only the owned VHD was detached and removed'
    } catch {
      $report.cleanup='blocked: '+$_.Exception.Message
      $report.status='cleanup_failed'; $code=1
    }
  }
  $json=$report | ConvertTo-Json -Depth 12
  if ($outPath) {
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($outPath))
    [IO.File]::WriteAllText($outPath,$json,[Text.UTF8Encoding]::new($false))
  }
  Write-Output $json
}
exit $code
