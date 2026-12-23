param(
  [Parameter(Mandatory)][ValidateRange(1,10)][int]$Runs,
  [Parameter(Mandatory)][string]$Result,
  [switch]$Pilot
)
$ErrorActionPreference='Stop'
if(!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
   $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or
   $env:GITHUB_REF -cne 'refs/heads/qa/path-078-scroll-method'){
  throw 'Only run the published installer in an isolated hosted Windows desktop.'
}
$key='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\native.Path.Rebuilt.Preview_is1'
if(Test-Path $key){throw 'Expected no prior Path registration'}
$work=New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP 'path-078-install')
$install=Join-Path $work.FullName 'Product'
$tag='v0.3.78';$asset='Path-Rebuilt-Preview-Setup-0.3.78.exe'
$sha='a79ec1761f24dcf6ffd45fe1cec8443ea3f485e6cba9e86267785ab2ecd76a60'
$file=Join-Path $work.FullName $asset
Invoke-WebRequest "https://github.com/native-rs/path/releases/download/$tag/$asset" -OutFile $file -MaximumRetryCount 3 -TimeoutSec 120
if((Get-Item $file).Length -ne 36664698 -or (Get-FileHash $file -Algorithm SHA256).Hash -ine $sha){throw 'Downloaded installer is not the published 0.3.78 package'}
$routes=@(
    'Folder\shell\open\command',
    'Folder\shell\explore\command',
    'CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command'
)
function Get-Routes {
 $values=@()
 foreach($route in $routes){
   $reg=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\Classes\$route")
   try{$values += [ordered]@{route=$route;command=if($reg){$reg.GetValue('',$null,'DoNotExpandEnvironmentNames')};delegate=if($reg){$reg.GetValue('DelegateExecute',$null,'DoNotExpandEnvironmentNames')}}}
   finally{if($reg){$reg.Dispose()}}
 }
 foreach($view in 'Registry64','Registry32'){
   $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser',$view)
   try{
     foreach($id in '{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}','{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}'){
       $reg=$base.OpenSubKey("Software\Classes\CLSID\$id\InprocServer32")
       try{$values+=[ordered]@{route="$view $id";command=if($reg){$reg.GetValue('',$null,'DoNotExpandEnvironmentNames')};threading=if($reg){$reg.GetValue('ThreadingModel')}}}
       finally{if($reg){$reg.Dispose()}}
     }
   }finally{$base.Dispose()}
 }
 ConvertTo-Json -InputObject $values -Compress
}
$before=Get-Routes
$info=[Diagnostics.ProcessStartInfo]::new($file)
$info.UseShellExecute=$false
$info.ArgumentList.Add('/silent')
$info.ArgumentList.Add("/DIR=$install")
$p=[Diagnostics.Process]::Start($info)
try {if(!$p.WaitForExit(90000) -or $p.ExitCode){throw 'Published setup did not install normally'}}finally{$p.Dispose()}
$arp=Get-ItemProperty $key
$exe=Join-Path $arp.InstallLocation 'current\Path.exe'
$look=Join-Path $arp.InstallLocation 'current\directlook.exe'
$seed=Join-Path $arp.InstallLocation 'data\settings.toml'
if($arp.DisplayVersion -cne '0.3.78' -or $arp.InstallLocation -ne $install -or
   (Get-Item $exe).VersionInfo.ProductVersion -cne '0.3.78' -or
   (Get-Routes) -cne $before){throw 'Installed version, directory, or stock system routes mismatch'}
$binaryHash=(Get-FileHash $exe).Hash
$lookHash=(Get-FileHash $look).Hash
$seedHash=(Get-FileHash $seed).Hash
Write-Host "Published native-setup .78 installed. Path.exe: $binaryHash. DirectLook.exe: $lookHash. Settings seed: $seedHash."
powershell.exe -STA -NoLogo -NoProfile -File (Join-Path $PSScriptRoot 'measure-path-explorer.ps1') -PathExe $exe -Result $Result -Seed $seed -ExpectedBinarySha256 $binaryHash -ExpectedLookSha256 $lookHash -ExpectedSeedSha256 $seedHash -Runs $Runs -Profile shipping-isolated
if($LASTEXITCODE){throw "Benchmark failed ($LASTEXITCODE); preserve raw result."}
if((Get-Routes) -cne $before){throw 'System routes changed during benchmark'}
$evidence=Get-Content -LiteralPath $Result -Raw | ConvertFrom-Json
if($Pilot -and @($evidence.samples|Where-Object {$_.scroll_status -ne 'verified'}).Count -ne 0){
  throw 'Exact Page Down proof missing in scroll-method pilot. Do not infer motion or start the longer run.'
}
# This is a throwaway runner; close only the benchmark windows/Path Job in the
# driver. Do not kill Explorer, clear NTFS caches, or install anything else.
