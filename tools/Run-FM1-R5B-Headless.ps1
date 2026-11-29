# SPDX-License-Identifier: MIT
# Paired A/B: Identical source, default PGO vs x86-64-v3 PGO.
[CmdletBinding()]
param(
    [string]$Output = '',
    [string]$FirmwareDir = '',
    [ValidateRange(1,5)][int]$Rounds = 3
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $Output) { $Output = Join-Path $root ('FM1-R5B-Headless-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
if (-not $FirmwareDir) { $FirmwareDir = Join-Path $root 'FM1-Diagnostic-Firmwares' }
$report = [IO.Path]::GetFullPath($Output)
$zip = "$report.zip"
if ((Test-Path -LiteralPath $report) -or (Test-Path -LiteralPath $zip)) { throw "Output already exists: $report" }
[void](New-Item -ItemType Directory -Path $report)
$ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$harness = Join-Path $root 'fm1-studio-diagnostic.ps1'
$exes = @{ baseline=(Join-Path $root 'fm1-live.exe'); candidate=(Join-Path $root 'fm1-live-v3.exe') }
$golden = @{
    'dx240-idle'='4e585420f3403e67c9fb8768ca766b3228e34122b58ce9983e9bc3a328ea9887'
    'dx240-play'='caf905970de85b21228a0e4d1a73804aba215e6222384919e50b7bbfbbfa1669'
    'felucca240-note'='6fc4b8019b5e5b18d29a6759f8702e6885770a8c38208f01484f28c6a1fcd34b'
}
$all = @()
$failed = $false
function Get-Median($values) {
    $v = @($values | ForEach-Object { [double]$_ } | Sort-Object)
    if ($v.Count -eq 0) { throw 'No values to calculate median' }
    $i = [int][Math]::Floor($v.Count / 2)
    if ($v.Count % 2 -eq 1) { return $v[$i] }
    return ($v[$i-1] + $v[$i]) / 2.0
}
try {
    $guard = Join-Path $root 'Check-FM1-x64-v3.exe'
    if (-not (Test-Path -LiteralPath $guard -PathType Leaf)) { throw 'Missing CPU compatibility checker' }
    & $guard
    if ($LASTEXITCODE -ne 0) { throw 'CPU does not support x86-64-v3; use generic PGO instead' }
    foreach ($f in @($harness,$ps,$exes.baseline,$exes.candidate)) {
        if (-not (Test-Path -LiteralPath $f -PathType Leaf)) { throw "Missing $f" }
    }
    foreach ($round in 1..$Rounds) {
        $order = @('baseline','candidate')
        if ($round % 2 -eq 0) { [array]::Reverse($order) }
        foreach ($variant in $order) {
            $dir = Join-Path $report ("round-$round-$variant")
            Write-Host "=== Round $round / $variant ==="
            & $ps -NoProfile -ExecutionPolicy Bypass -File $harness -Emulator $exes[$variant] -Output $dir -FirmwareDir $FirmwareDir -Rounds 1 -Mode Performance
            if ($LASTEXITCODE -ne 0) { throw "Benchmark failed: $round/$variant ($LASTEXITCODE)" }
            $rows = @(Import-Csv -LiteralPath (Join-Path $dir 'summary.csv'))
            if ($rows.Count -ne 3) { throw "Expected three cases: $round/$variant" }
            foreach ($r in $rows) {
                $case = $r.name -replace '^r\d+-',''
                if (-not $golden.ContainsKey($case)) { throw "Unknown case: $case" }
                $log = Get-Content -Raw -LiteralPath (Join-Path $dir ($r.name + '.stdout.log'))
                $cpu1 = 0L
                if ($log -match 'cpu1:\s+(\d+)\s+instructions') { $cpu1 = [long]$Matches[1] }
                $row = [pscustomobject][ordered]@{
                    round=$round; variant=$variant; case=$case; status=$r.status
                    emulatedMs=[int]$r.emulatedMs; realtime=[double]$r.steadyRealtime
                    audioFrames=[int]$r.audioFrames; starvedHalves=$r.starvedHalves
                    cpu1Instructions=$cpu1; audioSHA256=$r.audioSHA256
                    matchesReference=($r.audioSHA256 -eq $golden[$case])
                }
                $all += $row
                $all | Export-Csv -NoTypeInformation -Encoding UTF8 (Join-Path $report 'runs.csv')
                if ($row.status -ne 'ok' -or $row.emulatedMs -lt 12000 -or $row.realtime -le 0 -or $row.audioFrames -le 0 -or $row.starvedHalves -ne '0' -or -not $row.matchesReference) {
                    $failed=$true
                    Write-Warning "Correctness regression or invalid benchmark: $round/$variant/$case"
                }
            }
        }
    }
    $comparison=@()
    foreach ($case in @('dx240-idle','dx240-play','felucca240-note')) {
        $a=@($all | Where-Object { $_.case -eq $case -and $_.variant -eq 'baseline' })
        $b=@($all | Where-Object { $_.case -eq $case -and $_.variant -eq 'candidate' })
        if ($a.Count -ne $Rounds -or $b.Count -ne $Rounds) { throw "Missing results: $case" }
        $ma=Get-Median @($a | Select-Object -ExpandProperty realtime)
        $mb=Get-Median @($b | Select-Object -ExpandProperty realtime)
        $both = @($a + $b)
        $identical = @($both | Select-Object -ExpandProperty audioSHA256 -Unique).Count -eq 1
        $sameFrames = @($both | Select-Object -ExpandProperty audioFrames -Unique).Count -eq 1
        $sameCpu1 = @($both | Select-Object -ExpandProperty cpu1Instructions -Unique).Count -eq 1
        if ($case -like 'dx*' -and (@($both | Where-Object cpu1Instructions -le 0).Count -gt 0)) { $sameCpu1=$false }
        $reference = @($both | Where-Object { -not $_.matchesReference }).Count -eq 0
        if (-not ($identical -and $sameFrames -and $sameCpu1 -and $reference)) { $failed=$true }
        $comparison += [pscustomobject][ordered]@{
            case=$case; baselineMedian=$ma; candidateMedian=$mb
            gainPercent=[Math]::Round(100*($mb/$ma-1),2)
            identicalPCM=$identical; sameFrames=$sameFrames; sameCpu1Instructions=$sameCpu1; matchesReference=$reference
        }
    }
    $comparison | Export-Csv -NoTypeInformation -Encoding UTF8 (Join-Path $report 'comparison.csv')
    ConvertTo-Json -InputObject @($comparison) -Depth 5 | Set-Content -Encoding UTF8 (Join-Path $report 'comparison.json')
    $comparison | Format-Table case,baselineMedian,candidateMedian,gainPercent,identicalPCM,sameCpu1Instructions
} catch {
    $failed=$true
    $_ | Out-String | Set-Content -Encoding UTF8 (Join-Path $report 'ERROR.txt')
    Write-Warning $_.Exception.Message
} finally {
    Compress-Archive -LiteralPath $report -DestinationPath $zip
    Write-Host ''
    Write-Host "SEND THIS ZIP: $zip"
}
if ($failed) { exit 1 }
exit 0
