param([Parameter(Mandatory)][string]$Root)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'flat-reporter.ps1')
$dir=[System.IO.Path]::GetFullPath($Root)
$null=New-Item -ItemType Directory -Force $dir
[System.IO.File]::WriteAllText((Join-Path $dir 'Path.log'),'synthetic trace only')
$trace=Get-Content -LiteralPath (Join-Path $dir 'Path.log')
if(@($trace.PSObject.Properties.Name) -notcontains 'PSProvider'){throw 'need a Get-Content ETS envelope'}
$path=Join-Path $dir 'opening-evidence.tsv'
$writer=Open-QAWriter $path
$clock=[System.Diagnostics.Stopwatch]::StartNew()
$orig=[System.Threading.Thread]::CurrentThread.CurrentCulture
[System.Threading.Thread]::CurrentThread.CurrentCulture=[System.Globalization.CultureInfo]::GetCultureInfo('ru-RU')
try {
  QA-Write $writer 'fixture' ([ordered]@{
    series='warmup';count=[long]100000;digest='deadbeef01020304';ratio=[double]410.33
    got=$true;missing=$null;escaped="русский текст"+[char]9+[char]10+'%~';trace=$trace
  })
  foreach($v in @(@{payload=@{mass='x'}} , @{payload=[pscustomobject]@{more=1}} , @{payload=[double]::PositiveInfinity})){
    $rejected=$false
    try {QA-Write $writer 'unsafe' $v} catch {$rejected=$true}
    if(!$rejected){throw 'reporter serialized a non-scalar or nonfinite value'}
  }
  foreach($i in 0..1199){
    QA-Write $writer 'delivery' ([ordered]@{old=$i;count=$i+1;visible=$i+1;mode='worker';done=$false;apply_us=[long](1+($i%92));digest='deadbeef01020304'})
  }
  $ms=$clock.Elapsed.TotalMilliseconds
} finally {
  $writer.Dispose()
  [System.Threading.Thread]::CurrentThread.CurrentCulture=$orig
}
$lines=[System.IO.File]::ReadAllLines($path)
if($lines.Length -ne 1201){throw 'lost or forged an appended record'}
$x=$lines[0].Split([char]9)
if(@($x|Where-Object {$_ -ceq 'count=100000' -or $_ -ceq 'digest=deadbeef01020304' -or $_ -ceq 'ratio=410.33' -or $_ -ceq 'got=true' -or $_ -ceq 'missing=~' -or $_ -ceq 'escaped=русский текст%09%0A%25%7E' -or $_ -ceq 'trace=synthetic trace only'}).Count -ne 7){throw 'flat record changed a typed value'}
for($i=0;$i -lt 1200;$i++){
  if($lines[$i+1].Split([char]9)[1] -cne "old=$i"){throw 'append order changed'}
}
if((($lines -join ' ') -match 'PSProvider|PSDrive|ReadCount')){throw 'ETS fields leaked'}
Write-Host "reporter verified PowerShell $($PSVersionTable.PSVersion): $($lines.Length) ordered flat records, $((Get-Item -LiteralPath $path).Length) B, $ms ms; scalar values, UTF-8/escaping, no ETS; nested/nonfinite rejection"
