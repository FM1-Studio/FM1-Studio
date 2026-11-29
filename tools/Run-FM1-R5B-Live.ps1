# SPDX-License-Identifier: MIT
# FM1 Studio live diagnostics. Windows PowerShell 5.1 / PowerShell 7.
[CmdletBinding()]
param(
    [string]$Emulator = '',
    [string]$Output = '',
    [string]$FirmwareDir = ''
)
$ErrorActionPreference = 'Stop'
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $Emulator) { $Emulator = Join-Path $scriptDir 'fm1-live-v3.exe' }
$reference = Join-Path $scriptDir 'fm1-live.exe'
if (-not (Test-Path -LiteralPath $reference -PathType Leaf)) { throw 'Missing generic PGO fm1-live.exe' }
if (-not $Output) { $Output = Join-Path $scriptDir ('FM1-R5B-LiveAB-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
if (-not (Test-Path -LiteralPath $Emulator -PathType Leaf)) {
    throw 'fm1-live-v3.exe not found. Extract the full R5B package.'
}
$exe = (Resolve-Path -LiteralPath $Emulator).Path
$exes = @{ baseline=(Resolve-Path -LiteralPath $reference).Path; candidate=$exe }
$out = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $out) { throw "Output already exists: $out. Choose a new folder." }
[void](New-Item -ItemType Directory -Path $out)
$zip = "$out.zip"
$failed = $false
$saved = @{}
Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object {
    $saved[$_.Name] = $_.Value
    Remove-Item -LiteralPath ("Env:" + $_.Name)
}
try {
$guard = Join-Path $scriptDir 'Check-FM1-x64-v3.exe'
if (-not (Test-Path -LiteralPath $guard -PathType Leaf)) { throw 'Missing CPU compatibility checker' }
& $guard
if ($LASTEXITCODE -ne 0) { throw 'CPU does not support x86-64-v3; use the generic PGO build' }
if (-not $FirmwareDir) { $FirmwareDir = Join-Path $scriptDir 'FM1-Diagnostic-Firmwares' }
[void](New-Item -ItemType Directory -Force -Path $FirmwareDir)
$FirmwareDir = (Resolve-Path -LiteralPath $FirmwareDir).Path
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
# Official release assets: full SHA-256 from GitHub release metadata, matching
# the prefixes in upstream tests/catalog.json at baseline 3e94cf0.
$packages = @(
    @{ Id='386dx'; Version='2.0'; Urls=@('https://github.com/seajaysec/386-DX-FM1-KaraokeBot/releases/download/v2.0/386dx-2.0.fwsc','https://thefirmwarehub.com/fw/386dx-2.0.fwsc'); Hash='2ba90c24c0586c7519bc524113a9727e43fec60dd3314ddc245179833871e059' }
)
function Test-PackageHash([string]$Path, [string]$Expected) {
    return ((Test-Path -LiteralPath $Path -PathType Leaf) -and ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -eq $Expected))
}
$fw = @{}
foreach ($p in $packages) {
    $filename = $p.Id + '-' + $p.Version + '.fwsc'
    $file = Join-Path $FirmwareDir $filename
    if (-not (Test-PackageHash $file $p.Hash)) {
        # Reuse a verified copy from the user's library or previous failed runs.
        $roots = @(Join-Path $scriptDir 'Firmwares')
        $roots += @(Get-ChildItem -LiteralPath $scriptDir -Directory -Filter 'FM1-Diagnostic-*' | ForEach-Object { Join-Path $_.FullName 'firmware' })
        foreach ($root in $roots) {
            if (-not (Test-Path -LiteralPath $root -PathType Container)) { continue }
            $candidates = Get-ChildItem -LiteralPath $root -Recurse -File -Filter '*.fwsc' -ErrorAction SilentlyContinue | Where-Object { $_.Name -like ('*' + $p.Id + '*') }
            foreach ($candidate in $candidates) {
                if (Test-PackageHash $candidate.FullName $p.Hash) {
                    Copy-Item -LiteralPath $candidate.FullName -Destination $file -Force
                    Write-Host "Reused $filename from local library."
                    break
                }
            }
            if (Test-PackageHash $file $p.Hash) { break }
        }
    }
    if (-not (Test-PackageHash $file $p.Hash)) {
        foreach ($url in $p.Urls) {
            $tmp = "$file.download"
            try {
                Write-Host "Downloading $filename from $url"
                Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $tmp -TimeoutSec 120
                if (-not (Test-PackageHash $tmp $p.Hash)) { throw 'Downloaded package SHA256 mismatch.' }
                Move-Item -LiteralPath $tmp -Destination $file -Force
                break
            } catch {
                Write-Warning ("Download failed: " + $_.Exception.Message)
            } finally {
                if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Force }
            }
        }
    }
    if (-not (Test-PackageHash $file $p.Hash)) {
        throw "Exact package unavailable: $filename. Download from $($p.Urls[0]) and place it in $FirmwareDir, then rerun."
    }
    Write-Host "Verified $filename (SHA256 OK)"
    $fw[$p.Id] = @{ Path=$file; SHA256=$p.Hash; Version=$p.Version }
}

$builds = @{}
foreach ($variant in @('baseline','candidate')) {
    $bin = $exes[$variant]
    $version = (& $bin --version | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { throw "Unable to query $variant version" }
    $builds[$variant] = @{ version=$version; sha256=(Get-FileHash -LiteralPath $bin -Algorithm SHA256).Hash.ToLowerInvariant() }
}
if ($builds.baseline.sha256 -eq $builds.candidate.sha256) { throw 'Expected distinct binaries' }
$play = '3000:PLAY,3120:PLAY^'
$cases = @(
    @{ Name='r1-baseline'; Id='386dx'; Latency=80; Duration=60000; Keys=$play; Mode='window'; Reserve=0; Variant='baseline'; Round=1 },
    @{ Name='r1-candidate'; Id='386dx'; Latency=80; Duration=60000; Keys=$play; Mode='window'; Reserve=0; Variant='candidate'; Round=1 },
    @{ Name='r2-candidate'; Id='386dx'; Latency=80; Duration=60000; Keys=$play; Mode='window'; Reserve=0; Variant='candidate'; Round=2 },
    @{ Name='r2-baseline'; Id='386dx'; Latency=80; Duration=60000; Keys=$play; Mode='window'; Reserve=0; Variant='baseline'; Round=2 }
)
$cpu = $null
try { $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name } catch {}
[ordered]@{
    schema=6; created=(Get-Date).ToUniversalTime().ToString('o')
    builds=$builds; cpuTargets=@{baseline='default PGO';candidate='x86-64-v3 PGO'}
    cpu=$cpu; logicalProcessors=[Environment]::ProcessorCount
    firmware=@($packages | ForEach-Object { @{ id=$_.Id; version=$_.Version; sha256=$fw[$_.Id].SHA256 } })
    mhz=240; runBatch=20000; backend='shared CPAL'; cases=$cases
} | ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 (Join-Path $out 'metadata.json')
$results=@()
foreach ($c in $cases) {
    $name=$c.Name
    Write-Host "=== $name ($($c.Duration/1000) seconds, automatic input) ==="
    Write-Host "Round $($c.Round) / $($c.Variant) (generic PGO vs x64-v3 PGO). Same 80 ms audio target."
    Write-Host 'Listen without interacting; compare the sound in both versions.'
    $csv=Join-Path $out "$name.live.csv"
    $env:FM1_LIVE_REPORT=$csv
    $env:FM1_LIVE_MS=[string]$c.Duration
    $env:FM1_LIVE_MODE=$c.Mode
    $env:FM1_LIVE_RESERVE_MS=[string]$c.Reserve
    $env:FM1_BENCH_KEYS=$c.Keys
    $proc=New-Object System.Diagnostics.Process
    $proc.StartInfo.FileName=$exes[$c.Variant]
    $proc.StartInfo.Arguments='--fwsc "'+$fw[$c.Id].Path+'" --mhz 240 --midi none --map none --latency '+$c.Latency
    $proc.StartInfo.UseShellExecute=$false
    $proc.StartInfo.CreateNoWindow=$true
    $proc.StartInfo.RedirectStandardOutput=$true
    $proc.StartInfo.RedirectStandardError=$true
    $status='ok'
    try {
        if (-not $proc.Start()) { throw "Unable to start $name" }
        $stdout=$proc.StandardOutput.ReadToEndAsync()
        $stderr=$proc.StandardError.ReadToEndAsync()
        if (-not $proc.WaitForExit([int]($c.Duration+90000))) {
            $status='timeout'; $proc.Kill(); $proc.WaitForExit()
        }
        $exitCode=$proc.ExitCode
        if ($exitCode -ne 0 -and $status -eq 'ok') { $status="exit-$exitCode" }
        [IO.File]::WriteAllText((Join-Path $out "$name.stdout.log"),$stdout.GetAwaiter().GetResult())
        [IO.File]::WriteAllText((Join-Path $out "$name.stderr.log"),$stderr.GetAwaiter().GetResult())
    } finally { $proc.Dispose() }
    $rows=@()
    if (Test-Path -LiteralPath $csv) { $rows=@(Import-Csv -LiteralPath $csv) }
    $last=$null
    if ($rows.Count -gt 0) { $last=$rows[-1] }
    if ($status -eq 'ok' -and ($null -eq $last -or $last.phase -ne 'completed' -or [long]$last.wallMs -lt $c.Duration)) { $status='incomplete' }
    if ($status -eq 'ok' -and ($last.mode -ne $c.Mode -or [long]$last.runCalls -le 0 -or [long]$last.runNs -le 0)) { $status='invalid-timing' }
    if ($status -eq 'ok' -and $c.Mode -ne 'uncapped' -and ($last.deviceOpened -ne '1' -or [long]$last.outputCallbacks -le 0)) { $status='no-audio-device-or-callbacks' }
    if ($status -eq 'ok' -and $c.Mode -eq 'window' -and [long]$last.guiFrames -le 0) { $status='no-gui-frames' }
    if ($status -eq 'ok' -and $c.Mode -ne 'window' -and [long]$last.guiFrames -ne 0) { $status='unexpected-window' }
    if ($status -eq 'ok' -and $c.Mode -eq 'uncapped' -and ($last.deviceOpened -ne '0' -or [long]$last.outputCallbacks -ne 0 -or [long]$last.sleepCalls -ne 0)) { $status='unexpected-pacing-or-device' }
    if ($status -eq 'ok' -and ([int]$last.reserveMs -ne $c.Reserve -or $last.audioStarted -ne '1' -or [string]::IsNullOrWhiteSpace($last.prefillReadyWallMs))) { $status='invalid-reserve-report' }
    if ($status -eq 'ok' -and $c.Reserve -gt 0 -and ([double]$last.targetMs -ne $c.Reserve -or [long]$last.prefillCallbacks -le 0)) { $status='invalid-prefill' }
    if ($status -ne 'ok') { $failed=$true }
    $results += [pscustomobject][ordered]@{
        case=$name; round=$c.Round; variant=$c.Variant; mode=$c.Mode; status=$status; exitCode=$exitCode; rows=$rows.Count
        deviceOpened=$last.deviceOpened; deviceRate=$last.deviceRate; deviceChannels=$last.deviceChannels
        wallMs=$last.wallMs; emulatedMs=$last.emulatedMs
        hostUnderruns=$last.hostUnderruns; firmwareStarvedHalves=$last.firmwareStarvedHalves
        generatedFrames=$last.generatedFrames; nonzeroBatches=$last.nonzeroBatches
        outputCallbacks=$last.outputCallbacks; nonzeroCallbacks=$last.nonzeroCallbacks
        missingSourceFrames=$last.missingSourceFrames; audioErrors=$last.audioErrors
        droppedSourceFrames=$last.droppedSourceFrames; guiFrames=$last.guiFrames
        paceNs=$last.paceNs; paceCalls=$last.paceCalls; runNs=$last.runNs; runCalls=$last.runCalls
        sleepNs=$last.sleepNs; sleepCalls=$last.sleepCalls; audioNs=$last.audioNs; audioCalls=$last.audioCalls
        panelNs=$last.panelNs; panelCalls=$last.panelCalls; threadCpuNs=$last.threadCpuNs
        cpu0Instructions=$last.cpu0Instructions; cpu1Instructions=$last.cpu1Instructions
        reserveMs=$last.reserveMs; prefillCallbacks=$last.prefillCallbacks; prefillReadyWallMs=$last.prefillReadyWallMs
    }
    ConvertTo-Json -InputObject @($results) -Depth 5 | Set-Content -Encoding UTF8 (Join-Path $out 'summary.json')
    $results | Export-Csv -NoTypeInformation -Encoding UTF8 (Join-Path $out 'summary.csv')
    Write-Host "$name : $status"
}
$results | Format-Table case,status,deviceOpened,hostUnderruns,firmwareStarvedHalves,nonzeroCallbacks
} catch {
    $failed=$true
    $_ | Out-String | Set-Content -Encoding UTF8 (Join-Path $out 'ERROR.txt')
    Write-Warning $_.Exception.Message
} finally {
    Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object { Remove-Item -LiteralPath ("Env:" + $_.Name) }
    foreach ($key in $saved.Keys) { Set-Item -LiteralPath ("Env:" + $key) -Value $saved[$key] }
    Compress-Archive -LiteralPath $out -DestinationPath $zip
    Write-Host "SEND THIS ZIP: $zip"
}
if ($failed) { exit 1 }
exit 0
