# One hosted VM per condition. Never remove any real installation or launch a registry command.
param([ValidateSet('normal','locked','modified','foreign')][string]$Scenario,[ValidateSet('Peek','Find','Disk')][string]$Name,[ValidateSet('nsis','sdk')][string]$Baseline)
$ErrorActionPreference='Stop'
$slug=$Name.ToLowerInvariant()
$bin="$slug.exe"
$shortcut="$Name Preview.lnk"
$arpName="native.$Name.Preview_is1"
$oldPins=@{
    Peek=@('0c5257314b6b1232ab668d181dc83adf105684cf66aafce03feae0e72fb1b15c','6067e3d621f1b3f33cf9b29fbee0836f27a3b3b3b1f640edefa5ce69d8cda9ae','9e97a91343bb769f5fa8c97e613fa2dc7cbfc31fcd7239b9672a55bf7f8f2fd3')
    Find=@('ca747ada18f1465f2e7bc3e8b9a20cfdf85ef0487f4f9c52ef7a22df8d2e6901','d323818783313966245dc49b1b158a1ea945acd3cffbf0fde186c1a693c9c395','b645376ba87098eb1bd7b979e59f77e496516b4caf2c591cfa4440ec16f9bcbe')
    Disk=@('0f75375efa308827229b2e7a589d9663d9f3e73c0776822e3cc021c535b4de07','fadc6a2ebcfe644f4f5422b9a0daa22b204fad36486e465379ac3c01e98f3b56','1cfa835196819e05836337e916258e413e1d683de08532cfa87048e5f17cc287')
}[$Name]
$sdkPins=@{
    Peek='b54fca5b5ba1bf9a2646c91d7d4a56906e37a1d6669280a485377708c2d1b316'
    Find='13cdadf59c6dd019990254e9e7f9817e26c753a062292851bd18b2af72ca5b4b'
    Disk='efcf8123a64029f65d3c8cc9f34d51d4f299f5a659422dedb729361b9bdd03ea'
}[$Name]
$previous=if($Baseline -ceq 'nsis') {'0.1.0'} else {'0.1.2'}
$oldTag=if($Baseline -ceq 'nsis') {'v0.3.5'} else {'light-v0.3.7'}
if (!$IsWindows -or !$env:GITHUB_ACTIONS -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or ![Environment]::Is64BitProcess) { throw 'Disposable hosted Windows x64 only' }
$dir=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) "Programs\native\apps\$slug"
$apps=Split-Path -Parent $dir
$base='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$key=Join-Path $base $arpName
$menu=Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'Microsoft\Windows\Start Menu\Programs\native.'
$marker=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) "native\components\native.$slug.off"
$settings=Join-Path ([Environment]::GetFolderPath('ApplicationData')) "native\$slug\qa-settings.json"
$core=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'native\core\settings.v1.json'
$rec=[ordered]@{component=$Name; scenario=$Scenario; baseline=$previous; platform='Windows Server hosted x64'; candidate_run=50998583960; replay_run=$env:GITHUB_RUN_ID; candidate_source='8dcf947dfbbf8f2b9254df8222c6c04709ad7701'; gate='not-reached'}
function Hash($p) { (Get-FileHash -LiteralPath $p).Hash.ToLowerInvariant() }
function WaitCode($exe,$flag) {
    $p=Start-Process -FilePath $exe -ArgumentList $flag -PassThru
    try { if(!$p.WaitForExit(90000)) { throw 'Installer did not exit' }; return $p.ExitCode } finally { $p.Dispose() }
}
function Snap {
    $out=[ordered]@{files=[ordered]@{}; values=[ordered]@{}; arpRows=@(); menu=[ordered]@{}; installs=@(); settings=@()}
    foreach ($f in (Get-ChildItem -LiteralPath $dir -File -Recurse -Force | Sort-Object FullName)) {
        $out.files[[IO.Path]::GetRelativePath($dir,$f.FullName)]=Hash $f.FullName
    }
    $reg=Get-Item -LiteralPath $key
    foreach ($n in ($reg.GetValueNames()|Sort-Object)) { $out.values[$n]=@($reg.GetValueKind($n).ToString(),$reg.GetValue($n)) }
    $out.arpRows=@(Get-ChildItem $base|Where-Object { $_.PSChildName -match ("^native\."+ $Name +"([.]|$)") -or $_.GetValue('DisplayName') -match ("^(native[. ]+)?"+$Name+"( Preview)?$") -or $_.GetValue('InstallLocation') -eq $dir }|ForEach-Object PSChildName|Sort-Object)
    foreach ($f in (Get-ChildItem $menu -Filter "*$Name*.lnk" -File|Sort-Object Name)) {
        $lnk=(New-Object -ComObject WScript.Shell).CreateShortcut($f.FullName)
        $out.menu[$f.Name]=@((Hash $f.FullName),$lnk.TargetPath,$lnk.Arguments,$lnk.WorkingDirectory,$lnk.Description,$lnk.Hotkey,$lnk.IconLocation,$lnk.WindowStyle)
    }
    $out.installs=@(Get-ChildItem $apps -Filter $bin -File -Recurse -Force|ForEach-Object FullName|Sort-Object)
    $out.settings=@((Hash $marker),(Hash $settings),(Hash $core))
    return $out
}
try {
    foreach ($p in @($dir,$key,(Join-Path $menu $shortcut),$marker,$settings)) { if(Test-Path -LiteralPath $p) { throw 'Refusing existing profile' } }
    $output=Join-Path $env:RUNNER_TEMP 'candidate'
    $receipt=Get-Content -Raw -LiteralPath (Join-Path $output 'evidence/build.json')|ConvertFrom-Json
    if($receipt.runtime_sdk -cne '67d01a2783b73f288c7a04e0262c3ce936ded147' -or
       $receipt.setup_sdk -cne '3918f7b28b87526802d9d685ae183eee7425b105' -or
       $receipt.path_source -cne '8dcf947dfbbf8f2b9254df8222c6c04709ad7701'){throw 'Unreviewed source pin'}
    if ($receipt.design -cne 'e488e7f63f20c4ba1b91cd7e6abf94af548e8d39') { throw 'Wrong Design source' }
    $ap=@($receipt.apps|Where-Object {$_.slug -ceq $slug})
    if($ap.Count -ne 1 -or $ap[0].release_name -cne "$Name-Preview-Setup-0.1.3-x64.exe") {throw 'Expected exactly one Hub-compatible candidate'}
    $candidate=Join-Path (Join-Path $output 'release-assets') $ap[0].release_name
    $rec.candidate_sha=Hash $candidate; $rec.sdk_git=$receipt.setup_sdk
    # Re-check all six byte counts/digests against the first successful build/run.
    $sealed = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'sealed.json') | ConvertFrom-Json
    $sealedApp=@($sealed.apps | Where-Object slug -CEQ $slug)
    if ($sealedApp.Count -ne 1 -or $rec.candidate_sha -cne $sealedApp[0].sha256 -or (Get-Item $candidate).Length -ne $sealedApp[0].size -or
        (Hash ($candidate+'.sha256')) -cne $sealedApp[0].sidecar_sha256 -or (Get-Item ($candidate+'.sha256')).Length -ne $sealedApp[0].sidecar_size) {throw 'Exact released-shaped asset proof mismatch'}
    if($rec.candidate_sha -cne $ap[0].sha256) {throw 'Downloaded bytes mismatch sealed installer'}
    $old=Join-Path $env:RUNNER_TEMP "$Name-Preview-Setup-$previous-x64.exe"
    Invoke-WebRequest "https://github.com/native-rs/path/releases/download/$oldTag/$Name-Preview-Setup-$previous-x64.exe" -OutFile $old
    $rec.baseline_sha=Hash $old
    if($Baseline -ceq 'nsis') {
        if($rec.baseline_sha -cne $oldPins[0]){throw 'Genuine NSIS installer hash mismatch'}
        if((WaitCode $old '/S') -ne 0){throw 'Historical NSIS setup failed'}
        if((Hash (Join-Path $dir 'Uninstall.exe')) -cne $oldPins[1] -or (Hash (Join-Path $dir $bin)) -cne $oldPins[2]){throw 'Original NSIS payload mismatch'}
    } else {
        if($rec.baseline_sha -cne $sdkPins){throw 'Genuine SDK installer hash mismatch'}
        if((WaitCode $old '/silent') -ne 0){throw 'Historical SDK setup failed'}
        if((Hash (Join-Path $dir $bin)) -cne $ap[0].baseline_pe_sha256 -or ((Get-Content (Join-Path $dir 'native.json') -Raw | ConvertFrom-Json).version -cne $previous)) {throw 'Original SDK payload mismatch'}
    }
    foreach($p in @($marker,$settings)) { $null=New-Item -Force -ItemType Directory -Path (Split-Path $p -Parent); [IO.File]::WriteAllText($p,'{"qa":"retain"}') }
    if(!(Test-Path $core)) { $null=New-Item -Force -ItemType Directory -Path (Split-Path $core -Parent); [IO.File]::WriteAllText($core,'{"theme":"dark","fixture":"preserve"}') }
    [IO.File]::WriteAllText((Join-Path $dir 'my-note.txt'),'leave this unknown file alone')
    if ($Scenario -eq 'modified') { [IO.File]::AppendAllText((Join-Path $dir 'native.json'), " ") }
    if ($Scenario -ceq 'foreign') {
        $collision=Join-Path $dir 'inter-OFL.txt'
        if ((Test-Path -LiteralPath $collision) -or $Baseline -cne 'nsis') {throw 'Expected new unowned filename in legacy baseline'}
        [IO.File]::WriteAllText($collision,'personal file, not the package license')
    }
    $a=Snap
    if($a.values.DisplayVersion[1] -cne $previous -or $a.arpRows.Count -ne 1 -or $a.menu.Count -ne 1 -or $a.installs.Count -ne 1){throw 'Bad old baseline'}
    if ($Baseline -ceq 'nsis') {
        $rec.legacy_probe=WaitCode $candidate '/check-legacy'
        if (($Scenario -ceq 'modified' -and $rec.legacy_probe -ne 4) -or ($Scenario -cne 'modified' -and $rec.legacy_probe -ne 0)){throw 'Legacy identity probe does not match hashed public historical state'}
        if (($a|ConvertTo-Json -Depth 8 -Compress) -cne ((Snap)|ConvertTo-Json -Depth 8 -Compress)){throw 'Legacy identity probe changed files or registry'}
    }
    $lock=$null
    if($Scenario -eq 'locked'){ $lock=[IO.File]::Open((Join-Path $dir 'Uninstall.exe'),[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read) }
    try {$rec.exit=WaitCode $candidate '/silent'} finally {if($lock){$lock.Dispose()}}
    $b=Snap
    $rec.before=$a; $rec.after=$b
    $setupLog=Join-Path $env:LOCALAPPDATA ("native/setup/native."+$slug+".log")
    if(Test-Path -LiteralPath $setupLog) { Get-Content -LiteralPath $setupLog -Encoding utf8 -Tail 4 | ForEach-Object { Write-Host ("Installer: "+$_) } }
    $rec.settings_unchanged=(($a.settings -join ':') -ceq ($b.settings -join ':')) -and ($a.files['my-note.txt'] -ceq $b.files['my-note.txt'])
    $rec.one_identity=($b.arpRows.Count -eq 1 -and $b.arpRows[0] -ceq $arpName -and $b.installs.Count -eq 1 -and $b.installs[0] -ieq (Join-Path $dir $bin) -and $b.menu.Count -eq 1)
    if($Scenario -ne 'normal'){
       $rec.exact_rollback=(($a|ConvertTo-Json -Depth 8 -Compress) -ceq ($b|ConvertTo-Json -Depth 8 -Compress))
       if($rec.exit -eq 0 -or !$rec.exact_rollback) {$rec.gate='FAIL-not-atomic';throw 'NO-GO: failed upgrade must preserve original bytes/ARP'}
       if ($Scenario -ceq 'locked') {
           if ((WaitCode $candidate '/silent') -ne 0) {throw 'Releasing the lock did not make the identical installer work'}
           $retried=Snap
           if ($retried.values.DisplayVersion[1] -cne '0.1.3' -or $retried.files[$bin] -cne $sealedApp[0].exe_sha256 -or $retried.files['native.json'] -cne $sealedApp[0].info_sha256 -or $retried.arpRows.Count -ne 1 -or $retried.installs.Count -ne 1 -or ($retried.settings -join ':') -cne ($a.settings -join ':') -or $retried.files['my-note.txt'] -cne $a.files['my-note.txt']) {throw 'Retry after release is not an in-place migration'}
           $rec.unlocked_retry='PASS'
       }
    } else {
       $rec.actual_pe=$b.files[$bin]; $rec.expected_pe=$ap[0].exe_sha256
       if ($rec.actual_pe -cne $sealedApp[0].exe_sha256 -or (Get-Item (Join-Path $dir $bin)).Length -ne $sealedApp[0].exe_size -or $b.files['native.json'] -cne $sealedApp[0].info_sha256 -or (Get-Item (Join-Path $dir 'native.json')).Length -ne $sealedApp[0].info_size) {throw 'Installed PE or native.json no longer matches first clean install'}
       if($rec.exit -ne 0 -or !$rec.settings_unchanged -or !$rec.one_identity -or $b.values.DisplayVersion[1] -cne '0.1.3' -or $rec.actual_pe -cne $rec.expected_pe -or $b.files['native.json'] -cne $ap[0].info_sha256 -or $b.values.QuietUninstallString[1] -cne ('"'+(Join-Path $dir 'Uninstall.exe')+'" /silent') -or $b.menu[$shortcut][1] -ine (Join-Path $dir $bin)) { $rec.gate='FAIL-real-upgrade';throw 'NO-GO: genuine in-place upgrade failed' }
    }
    if($Scenario -eq 'normal') {
        $rec.shortcut_bytes_unchanged=($a.menu[$shortcut][0] -ceq $b.menu[$shortcut][0])
        $rec.shortcut_fields_unchanged=(($a.menu[$shortcut][1..7]|ConvertTo-Json -Compress) -ceq ($b.menu[$shortcut][1..7]|ConvertTo-Json -Compress))
        if(!$rec.shortcut_fields_unchanged -or ($Baseline -ceq 'nsis' -and !$rec.shortcut_bytes_unchanged)){throw 'Start menu shortcut semantics changed'}
        if((WaitCode $candidate '/silent') -ne 0){throw 'SDK reinstall failed'}
        $again=Snap
        if($again.arpRows.Count -ne 1 -or $again.installs.Count -ne 1 -or $again.files[$bin] -cne $ap[0].exe_sha256 -or ($again.settings -join ':') -cne ($a.settings -join ':')){throw 'Repeat installation duplicated files or lost settings'}
        $rec.repeat='PASS'
        if ($Baseline -ceq 'sdk') {
            # Same EXE installed by the release-shaped setup, previously hash-bound in Snap.
            $evidenceName=@{Find='find-rank-evidence';Disk='disk-progress-evidence';Peek='peek-encoding-evidence'}[$Name]
            & (Join-Path $PSScriptRoot "$Name-Ui.ps1") -ArtifactDir $dir -EvidenceDir (Join-Path $env:RUNNER_TEMP $evidenceName) -ExpectedHash $ap[0].exe_sha256
            $rec.installed_ui='PASS'
        }
        $un=Join-Path $dir 'Uninstall.exe'
        if ((WaitCode $un '/silent') -ne 0) {throw 'Exact known SDK uninstaller failed'}
        $clock=[Diagnostics.Stopwatch]::StartNew()
        while((Test-Path -LiteralPath $un) -and $clock.Elapsed.TotalSeconds -lt 20){Start-Sleep -Milliseconds 100}
        foreach($p in @($un,$key,(Join-Path $dir $bin),(Join-Path $dir 'native.json'),(Join-Path $menu $shortcut))) {
            if(Test-Path -LiteralPath $p){throw "Owned item remains after SDK uninstall: $p"}
        }
        if((Hash (Join-Path $dir 'my-note.txt')) -cne $a.files['my-note.txt'] -or (Hash $marker) -cne $a.settings[0] -or (Hash $settings) -cne $a.settings[1] -or (Hash $core) -cne $a.settings[2]) {throw 'Unexpected change to user data on removal'}
        $rec.removal='PASS'
    }
    $rec.gate='PASS'
} finally {
    $rec|ConvertTo-Json -Depth 9|Set-Content -LiteralPath (Join-Path $env:RUNNER_TEMP "$slug-gate.json") -Encoding utf8NoBOM
    Write-Host "GATE $Name : $($rec.gate), exit=$($rec.exit), single identity=$($rec.one_identity), settings=$($rec.settings_unchanged), exact rollback=$($rec.exact_rollback)"
}
