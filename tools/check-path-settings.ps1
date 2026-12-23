param([Parameter(Mandatory)][string]$Binary,[Parameter(Mandatory)][string]$Screenshots)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    throw 'Path settings smoke requires a disposable GitHub-hosted desktop and pwsh -STA.'
}
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,UIAutomationTypes,UIAutomationClient
. "$PSScriptRoot/ui.ps1"
$Screenshots = [IO.Path]::GetFullPath($Screenshots)
New-Item -ItemType Directory -Force $Screenshots | Out-Null
$id = [guid]::NewGuid().ToString('N')
$profile = "$env:RUNNER_TEMP/path-settings-$id"
$script:PathExe = (Resolve-Path -LiteralPath $Binary).Path
$work = Split-Path $script:PathExe
$lookExe = (Resolve-Path -LiteralPath (Join-Path $work 'directlook.exe')).Path
New-Item -ItemType Directory -Force $profile | Out-Null
$settings = Join-Path $profile 'settings.toml'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$task = "rustyfiles start ($env:USERNAME)"
function Run-Value([string]$Name) {
    $value = Get-ItemProperty -LiteralPath $runKey -Name $Name -ErrorAction SilentlyContinue
    if ($value) { [string]$value.$Name }
}
if ((Run-Value 'rustyfiles') -or (Run-Value 'DirectLook') -or (Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue)) {
    throw 'Existing Path/DirectLook startup registrations: refusing to test on this profile.'
}
@'
language = "en"
theme = "light"
backdrop = "solid"
menu_material = "solid"
accent_color = ""
compact_window = false
auto_update = false
addons_auto_update = false
catch_explorer_windows = false
run_in_background = false
dock_enabled = false
dock_one_switch = true
shell_desktop_cover = false
shell_win_key = false
shell_own_switcher = false
shell_tray_host = false
shell_hide_taskbar = false
directlook_enabled = false
name_index = false
search_index = false
quick_search = false
quick_setup_closed = true
tips_off = true
'@ | Set-Content -LiteralPath $settings -Encoding utf8NoBOM
@'
look_system_wide = false
look_topmost_settled = true
'@ | Set-Content -LiteralPath (Join-Path $profile 'directlook.toml') -Encoding utf8NoBOM

function Until([string]$What,[scriptblock]$Test,[int]$Seconds=12) {
    $end = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        $result = & $Test
        if ($result) { return $result }
        Start-Sleep -Milliseconds 110
    } while ([DateTime]::UtcNow -lt $end)
    throw "Timeout: $What"
}
function Stop-UI {
    if ($script:RF) {
        Stop-RF
        $null = $script:RF.WaitForExit(3000)
        $script:RF.Dispose()
        $script:RF = $null
    }
}
function Start-UI([string]$Page,[bool]$RealDock=$false) {
    Stop-UI
    $script:RF = Start-Process -FilePath $script:PathExe -ArgumentList $Page -PassThru -Environment @{
        PATH_CONFIG_DIR = $profile
        RUSTYFILES_CONFIG_DIR = $profile
        RUSTYFILES_MULTI_INSTANCE = '1'
        RUSTYFILES_NO_INDEX = '1'
        RUSTYFILES_LOOK_INSTANCE = $id
        RUSTYFILES_NO_DOCK = $(if ($RealDock) {'0'} else {'1'})
    }
    $null = Until "Path window $Page" {
        $script:RF.Refresh()
        if ($script:RF.HasExited) { throw "Path exited opening $Page" }
        $script:RF.MainWindowHandle -ne [IntPtr]::Zero
    } 18
    Focus-RF
}
function Find-Named([string]$Name,[bool]$Popup=$false) {
    $A = [System.Windows.Automation.AutomationElement]
    $scope = [System.Windows.Automation.TreeScope]
    $condition = [System.Windows.Automation.PropertyCondition]::new($A::NameProperty,$Name)
    try {
        $roots = if ($Popup) {
            $pidCondition = [System.Windows.Automation.PropertyCondition]::new($A::ProcessIdProperty,$script:RF.Id)
            $A::RootElement.FindAll($scope::Children,$pidCondition)
        } else { $A::FromHandle($script:RF.MainWindowHandle) }
        foreach ($root in $roots) {
            foreach ($item in $root.FindAll($scope::Descendants,$condition)) {
                if ($Popup -and $item.Current.ControlType -notin @(
                    [System.Windows.Automation.ControlType]::ListItem,
                    [System.Windows.Automation.ControlType]::DataItem)) { continue }
                if ($item.Current.ControlType -eq [System.Windows.Automation.ControlType]::Text) { continue }
                if (!$item.Current.IsOffscreen -and !$item.Current.BoundingRectangle.IsEmpty) { return $item }
            }
        }
    } catch [System.Windows.Automation.ElementNotAvailableException] {
        # The control tree is rebuilt during a switch.
    } catch [System.ArgumentException] {}
}
function Control([string]$Name,[bool]$Popup=$false) {
    Until "visible UIA control '$Name'" { Find-Named $Name $Popup }
}
function Point-Click([double]$X,[double]$Y) {
    [void][U]::SetCursorPos([int]$X,[int]$Y)
    Start-Sleep -Milliseconds 70
    [U]::mouse_event(2,0,0,0,[IntPtr]::Zero); [U]::mouse_event(4,0,0,0,[IntPtr]::Zero)
    Start-Sleep -Milliseconds 160
}
function Click-Control([string]$Name,[bool]$Popup=$false) {
    $r = (Control $Name $Popup).Current.BoundingRectangle
    Point-Click ($r.X + ($r.Width / 2)) ($r.Y + ($r.Height / 2))
}
function Is-Toggle([string]$Name) {
    $target = Find-Named $Name
    if ($target) {
        return $target.GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::IsTogglePatternAvailableProperty) -eq $true
    }
    return $false
}
function Tab-Px {
    $A = [System.Windows.Automation.AutomationElement]
    $scope = [System.Windows.Automation.TreeScope]
    $null = Control 'Settings'
    $root = $A::FromHandle($script:RF.MainWindowHandle)
    $tabType = [System.Windows.Automation.PropertyCondition]::new($A::ControlTypeProperty,[System.Windows.Automation.ControlType]::TabItem)
    $settingName = [System.Windows.Automation.PropertyCondition]::new($A::NameProperty,'Settings')
    $condition = [System.Windows.Automation.AndCondition]::new($tabType,$settingName)
    $tab = $root.FindFirst($scope::Descendants,$condition)
    if (!$tab -or $tab.Current.IsOffscreen) { throw 'Settings tab is not visible in the accessibility tree' }
    $tab.Current.BoundingRectangle.Height
}
function Assert-Toggle([string]$Name,[int]$Value) {
    $null = Until "switch '$Name' = $Value" {
        $target = Find-Named $Name
        if ($target) {
            $p = $target.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
            [int]$p.Current.ToggleState -eq $Value
        }
    }
}
function Assert-Saved([string]$Key,[string]$Value) {
    $null = Until "$Key saved as $Value" {
        $m = Select-String -LiteralPath $settings -Pattern ('^'+[regex]::Escape($Key)+'\s*=\s*(.+?)\s*$') | Select-Object -First 1
        $m -and $m.Matches[0].Groups[1].Value.Trim('"') -ceq $Value
    }
}
function Key-To([string]$Name) {
    Focus-RF
    for ($i=0; $i -lt 100; $i++) {
        $f = [System.Windows.Automation.AutomationElement]::FocusedElement
        if ($f -and $f.Current.Name -ceq $Name -and $f.Current.ProcessId -eq $script:RF.Id) { return }
        Send-Keys '{TAB}' 40
    }
    throw "Tab never reached '$Name'"
}
function Pixel([double]$X,[double]$Y) {
    $b = [Drawing.Bitmap]::new(1,1); $g = [Drawing.Graphics]::FromImage($b)
    try { $g.CopyFromScreen([int]$X,[int]$Y,0,0,$b.Size); $b.GetPixel(0,0) }
    finally { $g.Dispose(); $b.Dispose() }
}
function Shade([string]$Name) {
    $r = (Control $Name).Current.BoundingRectangle
    $c = Pixel ($r.Left + 0.62 * $r.Width) ($r.Top + $r.Height / 2)
    ($c.R + $c.G + $c.B) / 3
}
function Owned-Process([string]$Exe,[string]$CommandLinePattern='') {
    Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -eq $Exe -and (!$CommandLinePattern -or $_.CommandLine -match $CommandLinePattern) }
}

try {
    Start-UI '--settings=general/language'
    $null = Control 'Appearance'
    Click-Control 'English'
    [Windows.Forms.Clipboard]::SetText('Русский')
    Send-Keys '^v' 200
    Click-Control 'Русский' $true
    $null = Control 'Внешний вид'
    Assert-Saved language ru-RU
    Shot-Screen (Join-Path $Screenshots 'language-ru.png')
    Start-UI '--settings=general/language'
    Click-Control 'Русский'
    [Windows.Forms.Clipboard]::SetText('English')
    Send-Keys '^v' 200
    Click-Control 'English' $true
    $null = Control 'Appearance'
    Assert-Saved language en

    Start-UI '--settings=appearance/theme'
    $lightValue = Shade 'Light'
    Click-Control 'Light'
    Click-Control 'Dark' $true
    Assert-Saved theme dark
    $darkValue = Shade 'Dark'
    if ($lightValue -lt 150 -or $darkValue -gt 110 -or ($lightValue - $darkValue) -lt 70) {
        throw "Theme did not repaint the open window ($lightValue -> $darkValue)"
    }
    Click-Control '#F7630C'
    Assert-Saved accent_color '#F7630C'
    Shot-Screen (Join-Path $Screenshots 'theme-dark.png')
    Start-UI '--settings=appearance/theme'
    if ((Shade 'Dark') -gt 110) { throw 'Dark theme was not restored on relaunch' }

    Start-UI '--settings=appearance/window'
    $roomy = Tab-Px
    Click-Control 'Comfortable'
    Click-Control 'Compact' $true
    Assert-Saved compact_window true
    $compact = Tab-Px
    if ($compact -gt $roomy - 2) { throw "Compact density did not shrink the tab ($roomy -> $compact px)" }
    Start-UI '--settings=appearance/window'
    $null = Control 'Compact'
    if ([Math]::Abs((Tab-Px) - $compact) -gt 1) {
        throw 'Compact density was not restored on relaunch'
    }

    Start-UI '--settings=general/startup'
    $bg = 'Keep running in the background when the window is closed'
    $startup = 'Open Path when Windows starts'
    Assert-Toggle $bg 0
    Assert-Toggle $startup 0
    $r = (Control $bg).Current.BoundingRectangle
    if ($r.Height -lt 32 -or $r.Width -lt 65) { throw 'Switch state word and track must have one adequately sized hit target' }
    # Press the state word, not the thumb/track.
    Point-Click ($r.Left + 13) ($r.Top + $r.Height / 2)
    Assert-Toggle $bg 1
    Assert-Saved run_in_background true
    $r = (Control $bg).Current.BoundingRectangle
    $c = Pixel ($r.Right - (1.1 * $r.Height)) ($r.Top + $r.Height / 2)
    if (([int]$c.R - [int]$c.G) -lt 22) { throw 'The chosen orange accent did not repaint the enabled switch after relaunch' }
    if (Run-Value 'rustyfiles') { throw 'Changing window-close behavior altered Windows startup' }
    Key-To $bg
    Send-Keys ' '
    Assert-Toggle $bg 0
    Assert-Saved run_in_background false
    Send-Keys '{ENTER}'
    Assert-Toggle $bg 1
    Assert-Saved run_in_background true
    Start-UI '--settings=general/startup'
    Assert-Toggle $bg 1
    Click-Control $startup
    $null = Until 'Path startup points at the exact test executable' { (Run-Value 'rustyfiles') -eq ('"' + $script:PathExe + '" --background') } 22
    Assert-Toggle $startup 1
    if (Run-Value 'DirectLook') { throw 'Path startup enabled DirectLook startup too' }
    Click-Control $startup
    $null = Until 'Path startup removed' { !(Run-Value 'rustyfiles') } 22
    Assert-Toggle $startup 0
    if (Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue) { throw 'Path startup task remained after switch-off' }
    Click-Control $bg
    Assert-Saved run_in_background false

    Start-UI '--settings=directlook'
    $dl = 'Use DirectLook in Path'
    $dlGlobal = 'Preview with Space in Explorer and on the desktop too'
    Assert-Toggle $dl 0
    Click-Control $dl
    Assert-Toggle $dl 1
    Assert-Saved directlook_enabled true
    $null = Until 'DirectLook worker running' { Owned-Process $lookExe }
    if ((Run-Value 'DirectLook') -or (Run-Value 'rustyfiles')) {
        throw 'Enabling local DirectLook must not enable anything at Windows startup'
    }
    Assert-Toggle $dlGlobal 0
    # A same-named entry belonging to someone else must not be overwritten on enable.
    $witness = '"' + $profile + '\other-directlook.exe" --background'
    if (!(Test-Path $runKey)) { New-Item -Path $runKey -Force | Out-Null }
    New-ItemProperty $runKey -Name DirectLook -PropertyType String -Value $witness -ErrorAction Stop | Out-Null
    try {
        Click-Control $dlGlobal
        Assert-Toggle $dlGlobal 0
        if ((Run-Value 'DirectLook') -cne $witness) { throw 'Foreign startup entry was changed' }
        if ((Get-Content (Join-Path $profile 'directlook.toml') -Raw) -notmatch '(?m)^look_system_wide\s*=\s*false\s*$') { throw 'System-wide preference was not rolled back' }
        Write-Host 'Foreign Run value preserved; global toggle is off and the preference rolled back.'
        $null = Until 'ownership conflict is explained in the settings window' {
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
            $p = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, "Could not synchronize DirectLook’s settings and startup. Check Windows Startup Apps.")
            $null -ne $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $p)
        }
    } finally {
        if ((Run-Value 'DirectLook') -ceq $witness) { Remove-ItemProperty $runKey -Name DirectLook }
    }
    Click-Control $dlGlobal
    Assert-Toggle $dlGlobal 1
    $null = Until 'Only DirectLook startup registered with the explicit system-wide preference' {
        (Run-Value 'DirectLook') -eq ('"' + $lookExe + '" --background')
    }
    if (Run-Value 'rustyfiles') { throw 'Enabling global DirectLook also registered Path startup' }
    Click-Control $dl
    Assert-Toggle $dl 0
    Assert-Saved directlook_enabled false
    Assert-Toggle $dlGlobal 1
    Start-Sleep -Milliseconds 500
    if (!(Owned-Process $lookExe) -or !(Run-Value 'DirectLook')) {
        throw 'Turning off local DirectLook interrupted the explicitly enabled global worker'
    }
    Click-Control $dlGlobal
    Assert-Toggle $dlGlobal 0
    $null = Until 'DirectLook startup removed' { !(Run-Value 'DirectLook') }
    $null = Until 'DirectLook worker stopped when neither mode is active' { !(Owned-Process $lookExe) }
    Start-UI '--settings=directlook'
    Assert-Toggle $dl 0
    Assert-Toggle $dlGlobal 0

    # Start/stop the real Dock without replacing stock desktop, taskbar, Start, tray or Alt+Tab.
    Start-UI '--settings=shell/dock' $true
    $dock = 'Use the Path Dock'
    $dependent = 'Keep windows from going under the dock'
    Assert-Toggle $dock 0
    if (Is-Toggle $dependent) { throw 'Disabled Dock setting still advertises a toggle action' }
    if (Owned-Process $script:PathExe '\s--dock\b') { throw 'Dock process was running while off' }
    Click-Control $dock
    Assert-Toggle $dock 1
    Assert-Saved dock_enabled true
    $null = Until 'Dock worker started' { Owned-Process $script:PathExe '\s--dock\b' } 20
    $null = Control $dependent
    Shot-Screen (Join-Path $Screenshots 'dock-enabled.png')
    Click-Control $dock
    Assert-Toggle $dock 0
    Assert-Saved dock_enabled false
    $null = Until 'Dock worker ended' { !(Owned-Process $script:PathExe '\s--dock\b') } 20
    if (Is-Toggle $dependent) { throw 'Dock-only switch is still interactive while off' }
    # Read the installed package's actual capabilities. Do not start a helper, elevate,
    # install an add-on or change a Windows task in this test.
    $message = { param([string]$Expected)
        $tree = [System.Windows.Automation.AutomationElement]::FromHandle($script:RF.MainWindowHandle)
        $cond = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,$Expected)
        @($tree.FindAll([System.Windows.Automation.TreeScope]::Descendants,$cond) | Where-Object { !$_.Current.IsOffscreen }).Count -gt 0
    }
    $manifestBefore = [Environment]::GetEnvironmentVariable('RUSTYFILES_ADDONS_MANIFEST','Process')
    try {
        [Environment]::SetEnvironmentVariable('RUSTYFILES_ADDONS_MANIFEST',$null,'Process')
        Start-UI '--settings=addons/addons'
        $null = Until 'Upstream third-party catalog attribution' { & $message "Source: gelenmedya’s third-party GitHub catalog. These are not Native Hub components. Installation is optional; downloads are checked against the catalog’s SHA-256." }
        $autoAddon = 'Update add-ons automatically'
        Assert-Toggle $autoAddon 0
        # An empty/missing custom fixture must not hide the preference, download a tool or be attributed to upstream.
        $env:RUSTYFILES_ADDONS_MANIFEST = Join-Path $profile 'absent-addon-catalog.json'
        Start-UI '--settings=addons/addons'
        $null = Until 'Custom catalog failure does not display its external URL or file path' { & $message "The custom add-on catalog could not be read. Check its location and permissions, then try again." }
        $null = Until 'Custom catalog provenance visible' { & $message "A custom add-on catalog is in use, not the Native Hub catalog. Downloads are checked against this catalog’s SHA-256." }
        Assert-Toggle $autoAddon 0
        Click-Control $autoAddon
        Assert-Toggle $autoAddon 1
        Assert-Saved addons_auto_update true
        Start-UI '--settings=addons/addons'
        Assert-Toggle $autoAddon 1
        Click-Control $autoAddon
        Assert-Saved addons_auto_update false
        Shot-Screen (Join-Path $Screenshots 'addon-catalog-unavailable.png')
    } finally { [Environment]::SetEnvironmentVariable('RUSTYFILES_ADDONS_MANIFEST',$manifestBefore,'Process') }
    if (Test-Path -LiteralPath (Join-Path $work 'rustyfiles-elevated.exe')) { throw 'Fixture no longer represents the release without the helper; update both branches of the UI check.' }
    Start-UI '--settings=advanced/admin'
    $null = Until 'Missing helper explanation with working disk-usage fallback' { & $message "The administrator helper is not included in this Path build. Disk usage stays available." }
    if (Is-Toggle 'Features that need administrator rights') { throw 'A missing helper is offered as a working toggle' }
    Shot-Screen (Join-Path $Screenshots 'admin-helper-unavailable.png')
    Write-Host "Path settings smoke: language en -> ru -> en, live theme $lightValue -> $darkValue, density $roomy -> $compact, accent, mouse and keyboard, startup, DirectLook and Dock."
} catch {
    if ($script:RF -and !$script:RF.HasExited) {
        try { Shot-Screen (Join-Path $Screenshots 'settings-failed.png') } catch {}
    }
    throw
} finally {
    [Windows.Forms.Clipboard]::Clear()
    foreach ($name in 'rustyfiles','DirectLook') {
        $v = Run-Value $name
        if ($v -and $v.StartsWith('"' + $work + '\', [StringComparison]::OrdinalIgnoreCase)) {
            Remove-ItemProperty -LiteralPath $runKey -Name $name
        }
    }
    $scheduled = Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue
    if ($scheduled -and @($scheduled.Actions.Execute) -contains $script:PathExe) {
        Unregister-ScheduledTask -TaskName $task -Confirm:$false
    }
    Stop-UI
    foreach ($exe in $script:PathExe, $lookExe) {
        Owned-Process $exe | ForEach-Object { Stop-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
    }
}
