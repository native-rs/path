param([Parameter(Mandatory)][string]$Measure,[Parameter(Mandatory)][string]$Out)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !(Test-Path $env:RUNNER_TEMP)) { throw 'Hosted Windows QA only' }
if ($PSVersionTable.PSVersion.Major -ne 5 -or [Threading.Thread]::CurrentThread.ApartmentState -ne 'STA') { throw 'Expected desktop WinPS 5.1 STA' }
$null=New-Item -ItemType Directory -Force $Out
$report=[ordered]@{ PowerShell=$PSVersionTable.PSVersion.ToString(); checks=[ordered]@{} }
# Parse the exact reviewed script and use its real probe/key/clipboard/shot functions, not copies.
$all=[IO.File]::ReadAllText((Resolve-Path $Measure).Path)
$tokens=$null; $errors=$null
$ast=[System.Management.Automation.Language.Parser]::ParseInput($all,[ref]$tokens,[ref]$errors)
if ($errors.Count -ne 0){throw ($errors|Out-String)}
$types=$ast.FindAll({param($n) $n -is [System.Management.Automation.Language.TypeExpressionAst] -or $n -is [System.Management.Automation.Language.TypeConstraintAst]},$true)|ForEach-Object {$_.TypeName.FullName}|Sort-Object -Unique
$required=@('System.UInt16','System.Drawing.Graphics','System.Drawing.Imaging.ImageFormat','System.Windows.Forms.Clipboard','System.Windows.Automation.ElementNotAvailableException')
if($null -ne (Compare-Object @($types|Where-Object {$_ -in $required}) $required -CaseSensitive)){throw 'Type scope drift'}
if($types -contains 'ushort'){throw 'Legacy alias is still present'}
$report.checks['reviewed AST uses absolute types']=$true
$lhs=$all.IndexOf('Add-Type -AssemblyName')
$rhs=$all.IndexOf('$spawned=@()',$lhs)
if($lhs -lt 0 -or $rhs -lt 0){throw 'Reviewed script helpers missing'}
. ([ScriptBlock]::Create($all.Substring($lhs,$rhs-$lhs)))
foreach($type in $required){if(!($type -as [type])){throw "Cannot resolve $type"}}
$report.checks['real helper C# compiles and WinPS .NET types resolve']=$true

# An isolated owned WinForms window proves the harness plumbing, not the GPUI semantics.
$fixture=Join-Path $Out 'fixture.ps1'
@'
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$form=[System.Windows.Forms.Form]::new()
$form.Text='Companion QA Harness'
$form.StartPosition='CenterScreen'
$form.TopMost=$true
$form.Width=430
$form.Height=320
$edit=[System.Windows.Forms.TextBox]::new()
$edit.AccessibleName='Поле поиска'
$edit.SetBounds(14,12,375,26)
$edit.TabIndex=0
$list=[System.Windows.Forms.ListBox]::new()
$list.AccessibleName='Результаты'
$list.SetBounds(14,53,375,140)
$list.TabIndex=1
$status=[System.Windows.Forms.Button]::new()
$status.SetBounds(14,212,375,29)
$status.Text='Enter · начать поиск'
$status.TabStop=$false
$edit.Add_KeyDown({
  param($sender,$e)
  if($e.KeyCode -eq [System.Windows.Forms.Keys]::Enter -and $edit.Text -ceq 'needle'){
    $null=$list.Items.Add('needle-000.txt')
    $null=$list.Items.Add('needle-001.txt')
    $null=$list.Items.Add('Вторая папка')
    $status.Text='Поиск завершён'
    $e.SuppressKeyPress=$true
  }
})
$list.Add_KeyDown({
  param($sender,$e)
  if($e.Control -and $e.Shift -and $e.KeyCode -eq [System.Windows.Forms.Keys]::C -and $list.SelectedIndex -ge 0){
    [System.Windows.Forms.Clipboard]::SetText([string]$list.SelectedItem)
    $e.SuppressKeyPress=$true
  }
})
$list.Add_DoubleClick({ $status.Text='Открыто: '+$list.SelectedItem })
$form.Controls.AddRange(@($edit,$list,$status))
$form.Add_Shown({$edit.Focus()|Out-Null})
[System.Windows.Forms.Application]::Run($form)
'@|Set-Content -LiteralPath $fixture -Encoding utf8
$p=$null; $hwnd=[IntPtr]::Zero
try{
  $p=Start-Process powershell.exe -WindowStyle Hidden -PassThru -ArgumentList "-STA -NoLogo -NoProfile -File ""$fixture"""
  $hwnd=Until {
    $p.Refresh()
    if($p.MainWindowHandle -ne 0 -and $p.MainWindowTitle -eq 'Companion QA Harness' -and [CompProbe]::Focus($p.MainWindowHandle,$p.Id)){$p.MainWindowHandle}
  } 'Could not verify owned foreground fixture HWND'
  $null=Until {[CompProbe]::Has($hwnd,'Enter · начать поиск',$false)} 'UIA exact Unicode ready caption not found'
  $report.checks['UTF-8/BOM Cyrillic matches real UIA Name']= $true
  [CompProbe]::Text($hwnd,'needle')
  Key $hwnd 13
  $null=Until {[CompProbe]::Has($hwnd,'needle-000.txt',$true)} 'real keyboard Unicode packet/Enter or UIA row failed'
  $report.checks['SendInput real packet + vk Enter, exact row name']= $true
  Key $hwnd 65 -Ctrl
  Key $hwnd 67 -Ctrl
  $null=Until { [System.Windows.Forms.Clipboard]::GetText() -ceq 'needle' } 'real editor copy failed'
  $report.checks['native Ctrl+C in Edit']= $true
  Key $hwnd 9
  Key $hwnd 40
  [CompProbe]::Click($hwnd,'needle-001.txt',$true,$false)
  Copy-Proof $hwnd 'needle-001.txt' 'real pointer, focused clipboard shortcut'
  [CompProbe]::Click($hwnd,'Вторая папка',$true,$true)
  $null=Until {[CompProbe]::Has($hwnd,'Открыто: Вторая папка',$false)} 'real double-click/action or UIA name failed'
  $report.checks['real double-click and exact Russian result name']= $true
  Shot $hwnd 'owned-fixture'
} catch{
  $report.error=$_.Exception.Message
  $report.stack=$_.ScriptStackTrace
  if($hwnd -ne [IntPtr]::Zero){
    [CompProbe]::Describe($hwnd)|Set-Content -LiteralPath (Join-Path $Out 'uia.txt') -Encoding utf8
    try {Shot $hwnd 'failure'} catch {}
  }
  throw
} finally{
  if($null -ne $p -and !$p.HasExited){[void]$p.CloseMainWindow();if(!$p.WaitForExit(3000)){$p.Kill();$p.WaitForExit()}}
  $report|ConvertTo-Json -Depth 6|Set-Content -LiteralPath (Join-Path $Out 'results.json') -Encoding utf8
}
