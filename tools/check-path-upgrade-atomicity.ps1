# Run only on a fresh, disposable GitHub runner. Never exercise failure injection on an installed user system.
param([Parameter(Mandatory)][string]$SourceRun,[Parameter(Mandatory)][string]$CandidateHead)
$ErrorActionPreference='Stop'
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_REPOSITORY -cne 'native-rs/path' -or $env:GITHUB_REF_NAME -cne 'qa/path-073-install-atomicity') { throw 'Expected isolated native-rs/path QA runner' }
$key='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\native.Path.Rebuilt.Preview_is1'
$link=Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\native.\Path.lnk'
$root=Join-Path $env:RUNNER_TEMP 'path-atomicity-test'
$dir=Join-Path $root 'custom Path location'
$envReg=Join-Path $root 'evidence'
$uninstall=Join-Path $dir 'Uninstall.exe'
$binary=Join-Path $dir 'current\Path.exe'
if ((Test-Path $key) -or (Test-Path $link) -or (Test-Path $root)) { throw 'Expected no previous installation' }
$null=New-Item -ItemType Directory -Path $envReg -Force
function WaitExe([string]$File,[string[]]$Arguments) {
    $p=Start-Process -FilePath $File -ArgumentList $Arguments -PassThru
    try { $null=$p.Handle; if (!$p.WaitForExit(180000)) { $p.Kill(); throw "Timeout: $File" }; return $p.ExitCode } finally { $p.Dispose() }
}
function Sha([string]$File) { (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant() }
function Inventory {
    $semantics = [ordered]@{}
    foreach ($f in @(Get-ChildItem -LiteralPath $dir -File -Force -Recurse | Sort-Object FullName)) {
        $semantics[[IO.Path]::GetRelativePath($dir,$f.FullName)] = Sha $f.FullName
    }
    $arp=[ordered]@{}; $reg=Get-Item -LiteralPath $key
    foreach($n in @($reg.GetValueNames()|Sort-Object)) { $arp[$n]=$reg.GetValue($n) }
    [ordered]@{ files=$semantics; arp=$arp; shortcut=(Sha $link); pe=(Get-Item $binary).VersionInfo.ProductVersion }
}
$api="repos/native-rs/path/actions/runs/$SourceRun"
$run=(gh api $api) | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $run.head_sha -cne $CandidateHead -or $run.event -cne 'pull_request' -or $run.head_branch -cne 'release/path-0.3.73') { throw 'Unexpected source of candidate' }
$a=$null
for ($i=0; $i -lt 240; $i++) {
    $list=(gh api "$api/artifacts") | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect artifacts' }
    $a=@($list.artifacts | Where-Object { !$_.expired -and $_.name -ceq 'path-windows-x64' })
    if ($a.Count -eq 1) { $a=$a[0]; break }
    if ($a.Count -gt 1) { throw 'Ambiguous artifact' }
    if ((gh api $api --jq .status) -eq 'completed') { throw 'Source completed without an installer artifact' }
    Start-Sleep 10
}
if (!$a.id -or $a.digest -notmatch '^sha256:[0-9a-f]{64}$') { throw 'No verified artifact' }
$zip=Join-Path $root 'candidate.zip'
gh api "repos/native-rs/path/actions/artifacts/$($a.id)/zip" > $zip
if ($LASTEXITCODE -ne 0 -or 'sha256:'+(Sha $zip) -cne $a.digest) { throw 'Unexpected artifact archive checksum' }
Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $root 'candidate')
$setup=Join-Path $root 'candidate\Path-Rebuilt-Preview-Setup-0.3.73.exe'
$name=[IO.Path]::GetFileName($setup)
if ((Get-Content "$setup.sha256" -Raw).Trim() -cne "$(Sha $setup)  $name") { throw 'Setup checksum mismatch' }
$baseline=Join-Path $root 'Path-0.3.72-fixture.exe'
Invoke-WebRequest -Uri 'https://github.com/native-rs/path/releases/download/v0.3.72/Path-Rebuilt-Preview-Setup-0.3.72.exe' -OutFile $baseline
if ((Sha $baseline) -cne 'bdd295adab2d2acebcce05e1d7655b0455e60ba69df5150e0c7a6501e6990e5b') { throw 'Unexpected baseline' }
try {
    if ((WaitExe $baseline @('/silent',('"/DIR='+$dir+'"'))) -ne 0) { throw 'Baseline failed' }
    $settings=Join-Path $dir 'data\settings.toml'
    Add-Content -LiteralPath $settings -Value '# Existing Path user choices must survive a failed upgrade'
    $before=Inventory
    if ($before.pe -cne '0.3.72' -or $before.arp.DisplayVersion -cne '0.3.72') { throw 'Wrong starting installation' }
    $lock=[IO.File]::Open($uninstall,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
    try { $rc=WaitExe $setup @('/silent') } finally { $lock.Dispose() }
    $after=Inventory
    $changed=@(@($before.files.Keys)+@($after.files.Keys) | Sort-Object -Unique | Where-Object { $before.files[$_] -cne $after.files[$_] })
    $summary=[ordered]@{
        source_head=$CandidateHead; source_run=$SourceRun; source_artifact=$a.id; candidate_sha256=(Sha $setup);
        installer_exit=$rc; pe_before=$before.pe; pe_after=$after.pe; registry_before=$before.arp.DisplayVersion; registry_after=$after.arp.DisplayVersion;
        changed_files=$changed; settings_preserved=($before.files['data\settings.toml'] -ceq $after.files['data\settings.toml']);
        same_shortcut=($before.shortcut -ceq $after.shortcut); same_registry=(($before.arp|ConvertTo-Json -Compress) -ceq ($after.arp|ConvertTo-Json -Compress))
    }
    $before|ConvertTo-Json -Depth 8|Set-Content (Join-Path $envReg 'before.json')
    $after|ConvertTo-Json -Depth 8|Set-Content (Join-Path $envReg 'after.json')
    $summary|ConvertTo-Json -Depth 8|Tee-Object -FilePath (Join-Path $envReg 'result.json')
    if ($rc -eq 0 -or $changed.Count -ne 0 -or !$summary.same_shortcut -or !$summary.same_registry) { throw 'NO-GO: failed upgrade did not retain the old installation byte-for-byte' }
} finally {
    if (Test-Path $uninstall) { $null=WaitExe $uninstall @('/silent') }
}
