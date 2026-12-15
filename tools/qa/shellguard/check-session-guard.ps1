param(
    [Parameter(Mandatory = $true)][string]$Guard,
    [Parameter(Mandatory = $true)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$GuardSha256,
    [string]$Rustc = 'rustc.exe'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'A real Windows desktop is required.' }
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -and $env:SHELL_TEST_DISPOSABLE_VM -cne '1') {
    throw 'Only run on an isolated GitHub-hosted desktop or an explicitly marked disposable VM.'
}
Add-Type -Path (Join-Path $PSScriptRoot 'SessionWatchdog.cs')
$stock = [NativeSessionWatchdog]::Desktop()
if ($stock.PID -eq 0 -or $stock.Window -eq [IntPtr]::Zero -or
    (Get-Process -Id $stock.PID).ProcessName -ine 'explorer') {
    throw 'The watchdog needs an interactive session whose existing desktop is owned by stock Explorer.'
}

# Read the literal values; never create a key, enable a policy or serialize any user's data.
function Read-ShellPolicies {
    $winlogon = 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
    $userPolicy = 'Software\Microsoft\Windows\CurrentVersion\Policies\System'
    $devicePolicy = 'SOFTWARE\Microsoft\PolicyManager\current\device\WindowsLogon'
    $rows = foreach ($probe in @(
        @(@('CurrentUser', $winlogon, 'Shell'), @('CurrentUser', $userPolicy, 'Shell')) +
        @(@('LocalMachine', $winlogon, 'Shell'), @('LocalMachine', $devicePolicy, 'OverrideShellProgram'))
    )) {
        $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]$probe[0], 'Registry64')
        try {
            $key = $base.OpenSubKey($probe[1], $false)
            if ($null -eq $key) { [pscustomobject]@{ Key = $false; Kind = ''; Data = $null }; continue }
            try {
                if ($key.GetValueNames() -inotcontains $probe[2]) {
                    [pscustomobject]@{ Key = $true; Kind = ''; Data = $null }
                } else {
                    [pscustomobject]@{ Key = $true; Kind = [string]$key.GetValueKind($probe[2]);
                        Data = $key.GetValue($probe[2], $null, 'DoNotExpandEnvironmentNames') }
                }
            } finally { $key.Dispose() }
        } finally { $base.Dispose() }
    }
    ConvertTo-Json -InputObject @($rows) -Compress -Depth 4
}
$before = Read-ShellPolicies
$work = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('native shell guard evidence ' + [Guid]::NewGuid().ToString('N')))
Write-Host "Evidence: $($work.FullName)"
$guardExe = Join-Path $work.FullName 'PinnedPathGuard.exe'
Copy-Item -LiteralPath (Resolve-Path -LiteralPath $Guard).Path -Destination $guardExe
if ((Get-FileHash -LiteralPath $guardExe -Algorithm SHA256).Hash -ine $GuardSha256) { throw 'Guard SHA-256 mismatch.' }
$hostExe = Join-Path $work.FullName 'FixtureHost.exe'
$returnExe = Join-Path $work.FullName 'FixtureReturn.exe'
& $Rustc --edition 2024 (Join-Path $PSScriptRoot 'session-fixture.rs') -C opt-level=1 -o $hostExe
if ($LASTEXITCODE -ne 0) { throw "Fixture compilation failed: $LASTEXITCODE" }
Copy-Item -LiteralPath $hostExe -Destination $returnExe

function Read-HostSteps([string]$Trace, [string]$Step) {
    @($Trace -split '\r?\n' | ForEach-Object { if ($_ -cmatch ('^([0-9]+) ' + $Step + '$')) { [int]$Matches[1] } })
}

$metrics = foreach ($case in @('return', 'crash-loop', 'timeout-then-return')) {
    $run = New-Item -ItemType Directory -Path (Join-Path $work.FullName $case)
    [IO.File]::WriteAllText((Join-Path $run.FullName 'scenario.txt'), $case, [Text.Encoding]::ASCII)
    $deadline = if ($case -ceq 'timeout-then-return') { 55000 } else { 18000 }
    try {
        $elapsed = [NativeSessionWatchdog]::Run($guardExe, $hostExe, $returnExe, $run.FullName, $deadline, $stock)
    } finally {
        if ((Read-ShellPolicies) -cne $before) { throw 'A shell assignment/policy value changed during the fixture run.' }
    }
    $reason = if ($case -ceq 'crash-loop') { 'crash_loop' } else { 'user_exit' }
    $state = Get-Content -LiteralPath (Join-Path $run.FullName 'shell-state.json') -Raw | ConvertFrom-Json
    $log = Get-Content -LiteralPath (Join-Path $run.FullName 'shell-guard.log') -Raw
    $trace = Get-Content -LiteralPath (Join-Path $run.FullName 'host-trace.txt') -Raw
    $fallback = (Get-Content -LiteralPath (Join-Path $run.FullName 'fallback-observed.txt') -Raw).Trim()
    if ($state.fallback_reason -cne $reason -or !$state.value_cleared -or !$state.fallback_explorer_up -or
        $fallback -cnotmatch '^[0-9]+ fallback$' -or $log -cnotmatch 'event: HostReady' -or
        [regex]::Matches($log, 'action: start explorer\.exe by its full path').Count -ne 1) {
        throw "$case did not produce the expected real guard history and a single fallback child."
    }
    $starts = @(Read-HostSteps $trace 'start')
    $ready = @(Read-HostSteps $trace 'ready-ack')
    $returns = @(Read-HostSteps $trace 'return')
    $crashes = @(Read-HostSteps $trace 'crash')
    $withheld = @(Read-HostSteps $trace 'withheld')
    switch ($case) {
        'return' {
            if ($starts.Count -ne 1 -or $ready.Count -ne 1 -or $ready[0] -ne $starts[0] -or
                $returns.Count -ne 1 -or $returns[0] -ne $starts[0] -or $crashes.Count -ne 0) {
                throw 'Expected one acknowledged host to request return without restart.'
            }
        }
        'crash-loop' {
            if ($starts.Count -lt 2 -or $starts.Count -gt 3 -or $crashes.Count -ne $starts.Count -or
                $ready.Count -ne $starts.Count -or $returns.Count -ne 0 -or $withheld.Count -ne 0 -or
                ($starts -join ',') -cne ($crashes -join ',') -or ($starts -join ',') -cne ($ready -join ',')) {
                throw 'Expected bounded repeated crashing hosts followed by one fallback.'
            }
        }
        'timeout-then-return' {
            if ($elapsed -lt 28000 -or $starts.Count -ne 2 -or $withheld.Count -ne 1 -or
                $starts[0] -ne $withheld[0] -or $starts[1] -eq $starts[0] -or
                $ready.Count -ne 1 -or $ready[0] -ne $starts[1] -or $returns.Count -ne 1 -or
                $returns[0] -ne $starts[1] -or $log -cnotmatch 'action: stop the shell host if it is still alive') {
                throw 'The guard did not replace the first unready host with a distinct responsive host.'
            }
        }
    }
    [pscustomobject]@{ Scenario = $case; GuardMs = $elapsed; ObservedStarts = $starts.Count; Fallback = $reason;
        Result = 'fixture passed'; StockDesktopUnchanged = $true; SampledShellPoliciesUnchanged = $true }
}
$report = [pscustomobject]@{ Scope = 'test-fixtures-only; not Windows logon replacement';
    GuardSha256 = $GuardSha256.ToLowerInvariant(); OSBuild = [Environment]::OSVersion.Version.Build;
    Scenarios = @($metrics) }
$report | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $work.FullName 'guard-report.json') -Encoding UTF8
$metrics | Format-Table -AutoSize
