# SPDX-License-Identifier: MIT
# Paired normal/profile builds with identical firmware and input.
[CmdletBinding()]
param(
    [string]$Output = '',
    [string]$FirmwareDir = '',
    [ValidateRange(1,5)][int]$Rounds = 1,
    [ValidateRange(1,5)][int]$ProfileRounds = 1
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $Output) { $Output = Join-Path $root ('FM1-R2-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
if (-not $FirmwareDir) { $FirmwareDir = Join-Path $root 'FM1-Diagnostic-Firmwares' }
$report = [IO.Path]::GetFullPath($Output)
$zip = "$report.zip"
if ((Test-Path -LiteralPath $report) -or (Test-Path -LiteralPath $zip)) { throw "Output already exists: $report" }
[void](New-Item -ItemType Directory -Path $report)
$normal = Join-Path $report 'normal'
$profile = Join-Path $report 'detail-profile'
$harness = Join-Path $root 'fm1-studio-diagnostic.ps1'
$normalExe = Join-Path $root 'fm1-live.exe'
$profileExe = Join-Path $root 'fm1-live-detail.exe'
$ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$failed = $false
function Get-Median($values) {
    $v = @($values | ForEach-Object { [double]$_ } | Sort-Object)
    if ($v.Count -eq 0) { throw 'No values to calculate median' }
    $i = [int][Math]::Floor($v.Count / 2)
    if ($v.Count % 2 -eq 1) { return $v[$i] }
    return ($v[$i-1] + $v[$i]) / 2.0
}
try {
    foreach ($f in @($harness,$normalExe,$profileExe,$ps)) {
        if (-not (Test-Path -LiteralPath $f -PathType Leaf)) { throw "Missing $f" }
    }
    Write-Host '=== Uninstrumented speed tests ==='
    & $ps -NoProfile -ExecutionPolicy Bypass -File $harness -Emulator $normalExe -Output $normal -FirmwareDir $FirmwareDir -Rounds $Rounds -Mode Performance
    if ($LASTEXITCODE -ne 0) { throw "Normal benchmark failed: $LASTEXITCODE" }
    Write-Host '=== Separate native detail and host wall-time profile ==='
    & $ps -NoProfile -ExecutionPolicy Bypass -File $harness -Emulator $profileExe -Output $profile -FirmwareDir $FirmwareDir -Rounds $ProfileRounds -Mode DetailProfile
    if ($LASTEXITCODE -ne 0) { throw "Host benchmark failed: $LASTEXITCODE" }
    $a = @(Import-Csv -LiteralPath (Join-Path $normal 'summary.csv'))
    $b = @(Import-Csv -LiteralPath (Join-Path $profile 'summary.csv'))
    if ($a.Count -ne 3*$Rounds -or $b.Count -ne 3*$ProfileRounds) { throw 'Unexpected result count' }
    # Reference PCM from the a0a9921 diagnostic: identical input and firmware.
    $golden = @{
        'dx240-idle'='4e585420f3403e67c9fb8768ca766b3228e34122b58ce9983e9bc3a328ea9887'
        'dx240-play'='caf905970de85b21228a0e4d1a73804aba215e6222384919e50b7bbfbbfa1669'
        'felucca240-note'='6fc4b8019b5e5b18d29a6759f8702e6885770a8c38208f01484f28c6a1fcd34b'
    }
    $results = @()
    foreach ($case in @('dx240-idle','dx240-play','felucca240-note')) {
        $ra = @($a | Where-Object { ($_.name -replace '^r\d+-','') -eq $case })
        $rb = @($b | Where-Object { ($_.name -replace '^r\d+-','') -eq $case })
        if ($ra.Count -ne $Rounds -or $rb.Count -ne $ProfileRounds) { throw "Missing case: $case" }
        foreach ($r in @($ra + $rb)) {
            if ($r.status -ne 'ok' -or [int]$r.emulatedMs -lt 12000 -or [int]$r.pcmSamples -le 0 -or $r.audioSHA256 -notmatch '^[0-9a-f]{64}$') { throw "Incomplete benchmark: $($r.name)" }
            if ($case -ne 'dx240-idle' -and [int]$r.nonzeroSamples -le 0) { throw "No audio signal: $($r.name)" }
            if ($r.starvedHalves -ne '0') { throw "Unexpected firmware starvation or missing counter: $($r.name)" }
        }
        $hashes = @(($ra + $rb) | Select-Object -ExpandProperty audioSHA256 -Unique)
        $sameAudio = $hashes.Count -eq 1
        $matchesReference = $sameAudio -and $hashes[0] -eq $golden[$case]
        if (-not $sameAudio) { $failed=$true; Write-Warning "PCM differs between runs: $case" }
        if (-not $matchesReference) { $failed=$true; Write-Warning "PCM differs from recorded reference: $case" }
        $ma = Get-Median @($ra | Select-Object -ExpandProperty steadyRealtime)
        $mb = Get-Median @($rb | Select-Object -ExpandProperty steadyRealtime)
        if ($ma -le 0 -or $mb -le 0) { throw "Invalid benchmark speed: $case" }
        $total=0.0; $cpu0=0.0; $cpu1=0.0; $wait=0.0; $rest=0.0
        foreach ($r in $rb) {
            $d = Get-Content -Raw -LiteralPath (Join-Path $profile ($r.name + '.detail.json')) | ConvertFrom-Json
            if ($d.schema -ne 1 -or $d.sampleRate -ne 256 -or $d.startMs -lt 4000 -or $d.endMs -lt 12000 -or @($d.regions).Count -ne 22 -or @($d.emittedPrefixes).Count -eq 0) {
                throw "Invalid native detail profile: $($r.name)"
            }
            $cores = @(0)
            if ($case -like 'dx*') { $cores += 1 }
            foreach ($cpu in $cores) {
                foreach ($region in @('jitRun','jitCode','blockLookup')) {
                    $bucket = @($d.regions | Where-Object { $_.core -eq $cpu -and $_.region -eq $region })
                    if ($bucket.Count -ne 1 -or $bucket[0].calls -le 0 -or $bucket[0].samples -le 0 -or $bucket[0].samples -gt $bucket[0].calls -or $bucket[0].sampleNs -le 0) {
                        throw "Missing sampled region: $($r.name) CPU $cpu $region"
                    }
                }
            }
            $p = Get-Content -Raw -LiteralPath (Join-Path $profile ($r.name + '.host.json')) | ConvertFrom-Json
            if ($p.schema -ne 1 -or $p.machineNs -le 0 -or $p.machineCalls -le 0 -or $p.startMs -lt 4000 -or $p.endMs -lt 12000) { throw "Invalid host profile interval: $($r.name)" }
            if ($p.cpu0Ns + $p.cpu1Ns + $p.cpu1WaitNs + $p.schedulerNs -ne $p.machineNs) { throw "Overlapping or invalid host timing: $($r.name)" }
            $total += [double]$p.machineNs
            $cpu0 += [double]$p.cpu0Ns
            $cpu1 += [double]$p.cpu1Ns
            $wait += [double]$p.cpu1WaitNs
            $rest += [double]$p.schedulerNs
        }
        $results += [pscustomobject][ordered]@{
            case=$case; normalMedianRealtime=$ma; profiledMedianRealtime=$mb
            speedReductionPercent=[Math]::Round(100*(1-$mb/$ma),2)
            cpu0WallPercent=[Math]::Round(100*$cpu0/$total,2)
            cpu1WallPercent=[Math]::Round(100*$cpu1/$total,2)
            cpu1LockWaitWallPercent=[Math]::Round(100*$wait/$total,2)
            schedulerResidualPercent=[Math]::Round(100*$rest/$total,2)
            identicalPCM=$sameAudio; matchesReference=$matchesReference
        }
    }
    $results | Export-Csv -NoTypeInformation -Encoding UTF8 (Join-Path $report 'comparison.csv')
    ConvertTo-Json -InputObject @($results) -Depth 5 | Set-Content -Encoding UTF8 (Join-Path $report 'comparison.json')
    $results | Format-Table case,normalMedianRealtime,cpu0WallPercent,cpu1WallPercent,cpu1LockWaitWallPercent,identicalPCM
} catch {
    $failed = $true
    $_ | Out-String | Set-Content -Encoding UTF8 (Join-Path $report 'ERROR.txt')
    Write-Warning $_.Exception.Message
} finally {
    # Firmware cache stays outside the report. One ready-to-send ZIP, even on failure.
    Compress-Archive -LiteralPath $report -DestinationPath $zip
    Write-Host ''
    Write-Host "SEND THIS ZIP: $zip"
}
if ($failed) { exit 1 }
exit 0
