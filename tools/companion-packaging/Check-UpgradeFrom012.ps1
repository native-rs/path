#Requires -Version 7.3
[CmdletBinding()]param(
    [Parameter(Mandatory)][string]$CandidatePackages,
    [Parameter(Mandatory)][string]$EvidenceDir,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{40}$')][string]$SourceCommit
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or ![Environment]::Is64BitProcess -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Disposable, hosted Windows x64 only' }
if (Test-Path -LiteralPath $EvidenceDir) { throw 'Use an empty evidence directory' }
[void](New-Item $EvidenceDir -ItemType Directory)
$cfg = Get-Content "$PSScriptRoot/contract.json" -Raw | ConvertFrom-Json
$proof = Get-Content (Join-Path $CandidatePackages 'proof.json') -Raw | ConvertFrom-Json
if ($cfg.source.upgrade_baseline -cne 'light-v0.3.7' -or $proof.path_commit -cne $SourceCommit) { throw 'Wrong baseline or candidate source' }
$programs = Join-Path $env:LOCALAPPDATA 'Programs'
$menu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\native.'
$arp = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$core = Join-Path $env:LOCALAPPDATA 'native/core'
$flags = Join-Path $env:LOCALAPPDATA 'native/components'
$receipts = [Collections.Generic.List[object]]::new()
function Get-WitnessHash([string]$Path) { (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant() }
function Same([bool]$value, [string]$reason) { if (!$value) { throw $reason } }
function Invoke-TestSetup([string]$file) {
    $proc = Start-Process -FilePath $file -ArgumentList '/silent' -PassThru
    try { if (!$proc.WaitForExit(90000) -or $proc.ExitCode -ne 0) { throw "Setup/uninstall failed: $file" } }
    finally { $proc.Dispose() }
}
function Shape([object]$recipe,[string]$folder,[string]$version) {
    $key=Join-Path $arp $recipe.arp; $row=Get-ItemProperty -LiteralPath $key
    Same ($row.DisplayVersion -ceq $version -and $row.InstallLocation.TrimEnd('\') -ieq $folder.TrimEnd('\')) "Wrong version/folder: $($recipe.id)"
    $u=Join-Path $folder 'Uninstall.exe'; $bin=Join-Path $folder $recipe.exe
    Same ($row.UninstallString -ieq ('"'+$u+'"') -and $row.QuietUninstallString -ieq ('"'+$u+'" /silent')) 'Wrong uninstall entry'
    Same ((Get-Item -LiteralPath $bin).VersionInfo.ProductVersion -ceq $version) 'Wrong installed PE version'
    $meta=Get-Content (Join-Path $folder 'native.json') -Raw | ConvertFrom-Json
    Same ($meta.id -ceq $recipe.id -and $meta.version -ceq $version) 'Wrong component manifest'
    $link=Join-Path $menu ($recipe.display+'.lnk')
    Same (Test-Path -LiteralPath $link -PathType Leaf) 'Start shortcut missing'
    $sh=New-Object -ComObject 'WScript.Shell'
    Same ($sh.CreateShortcut($link).TargetPath -ieq $bin) 'Shortcut does not launch installed exe'
    $single=@(Get-ChildItem -LiteralPath $arp | Where-Object {
        $r=Get-ItemProperty -LiteralPath $_.PSPath
        $r.Publisher -ieq 'native.' -and $r.DisplayName -imatch ('^'+[regex]::Escape($recipe.name)+'( Preview)?$')
    })
    Same ($single.Count -eq 1 -and $single[0].PSChildName -ceq $recipe.arp) 'Duplicate application registration'
    return $bin
}
$look=Join-Path $core 'look.v1.txt'
if (Test-Path -LiteralPath $look) {throw 'Already populated shared appearance; refusing to overwrite'}
[void](New-Item $core,$flags -ItemType Directory -Force)
[IO.File]::WriteAllText($look,("theme=light","density=compact","accent.peek=green","accent.find=orange","accent.disk=rose" -join [Environment]::NewLine))
$lookHash=Get-WitnessHash $look
try {
    foreach ($app in $cfg.apps) {
        $r=$app.recipe; $base=$app.upgrade_from
        Same ($base.version -ceq '0.1.2' -and $r.version -ceq '0.1.3' -and $base.name -ceq ($r.name+'-Preview-Setup-0.1.2-x64.exe')) 'Unexpected source/destination versions'
        $route=Join-Path $flags ($r.id+'.off'); $folder=Join-Path $programs $r.dir; $reg=Join-Path $arp $r.arp
        if ((Test-Path -LiteralPath $folder) -or (Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $route)) { throw "Profile not fresh: $($r.id)" }
        $old=Join-Path $EvidenceDir $base.name
        $download='https://github.com/native-rs/path/releases/download/light-v0.3.7/'+$base.name
        Invoke-WebRequest -TimeoutSec 120 -Uri $download -OutFile $old
        Invoke-WebRequest -TimeoutSec 60 -Uri ($download+'.sha256') -OutFile ($old+'.sha256')
        Same ((Get-WitnessHash $old) -ceq $base.sha256 -and (Get-Item $old).Length -eq $base.size -and (Get-WitnessHash ($old+'.sha256')) -ceq $base.sidecar_sha256 -and (Get-Item ($old+'.sha256')).Length -eq $base.sidecar_size) 'Released bytes differ from pinned asset or sidecar'
        Same ((Get-Content ($old+'.sha256') -Raw).Trim() -ceq ($base.sha256+'  '+$base.name)) 'Released sidecar content mismatch'
        $hit=@($proof.apps | Where-Object slug -CEQ $app.slug)
        Same ($hit.Count -eq 1 -and $hit[0].setup -ceq ($r.name+'-Preview-Setup-0.1.3-x64.exe')) 'Wrong candidate asset'
        $new=Join-Path $CandidatePackages $hit[0].setup
        Same ((Get-WitnessHash $new) -ceq $hit[0].sha256) 'Candidate changed after packaging'
        Invoke-TestSetup $old
        $oldPe=Shape $r $folder $base.version; $before=Get-WitnessHash $oldPe
        # Disposable evidence of unknown user data and enabled/disabled routing surviving install.
        $witness=Join-Path $folder ('user-file-'+[Guid]::NewGuid().ToString('N')+'.txt')
        [IO.File]::WriteAllText($witness,'Пользовательские настройки остаются в старой папке.')
        [IO.File]::WriteAllText($route,'disabled by the user')
        $markerHash=Get-WitnessHash $route; $dataHash=Get-WitnessHash $witness
        try {
            Invoke-TestSetup $new
            $newPe=Shape $r $folder $r.version; $after=Get-WitnessHash $newPe
            Same ($oldPe -ceq $newPe -and $before -cne $after -and $after -ceq $hit[0].exe_sha256) 'Not an in-place replacement by the sealed PE'
            Same ((Get-WitnessHash $witness) -ceq $dataHash -and (Get-WitnessHash $route) -ceq $markerHash -and (Get-WitnessHash $look) -ceq $lookHash) 'Upgrade modified user data, route off or profile'
            $record=[ordered]@{ id=$r.id; from=$base.version; to=$r.version; old_setup_sha256=$base.sha256; old_pe_sha256=$before; setup_sha256=$hit[0].sha256; installed_sha256=$after; installed_size=(Get-Item $newPe).Length; same_root=$true; arp_count=1; preserved=@('look','user-file','route-off','Start shortcut'); commit=$SourceCommit; run_id=$env:GITHUB_RUN_ID }
            $receipts.Add($record); Write-Host ('UPGRADE_RECEIPT '+(ConvertTo-Json -InputObject $record -Compress))
        } finally {
            $u=Join-Path $folder 'Uninstall.exe'
            if (Test-Path -LiteralPath $u -PathType Leaf) { Invoke-TestSetup $u }
            # Check ownership before removing the disposable test witnesses.
            Same ((Get-WitnessHash $witness) -ceq $dataHash) 'Uninstaller deleted unknown user data'
            if (Test-Path -LiteralPath $route) { Same ((Get-WitnessHash $route) -ceq $markerHash) 'Changed route flag'; Remove-Item -LiteralPath $route }
            Remove-Item -LiteralPath $witness
            if ((Test-Path -LiteralPath $folder) -and !(Get-ChildItem -LiteralPath $folder -Force)) { [IO.Directory]::Delete($folder) }
            Same (!(Test-Path -LiteralPath $reg) -and !(Test-Path -LiteralPath $oldPe)) 'Owned registration remained'
        }
    }
} finally {
    $receipts | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $EvidenceDir 'upgrade-results.json') -Encoding utf8NoBOM
    if ((Test-Path -LiteralPath $look) -and (Get-WitnessHash $look) -ceq $lookHash) { Remove-Item -LiteralPath $look }
}
