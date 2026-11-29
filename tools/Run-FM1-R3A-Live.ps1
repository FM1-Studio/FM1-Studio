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
if (-not $Emulator) { $Emulator = Join-Path $scriptDir 'fm1-live.exe' }
if (-not $Output) { $Output = Join-Path $scriptDir ('FM1-R3A-Live-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
if (-not (Test-Path -LiteralPath $Emulator -PathType Leaf)) {
    throw 'fm1-live.exe not found. Put this script beside it or pass -Emulator with its full path.'
}
$exe = (Resolve-Path -LiteralPath $Emulator).Path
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
if (-not $FirmwareDir) { $FirmwareDir = Join-Path $scriptDir 'FM1-Diagnostic-Firmwares' }
[void](New-Item -ItemType Directory -Force -Path $FirmwareDir)
$FirmwareDir = (Resolve-Path -LiteralPath $FirmwareDir).Path
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
# Official release assets: full SHA-256 from GitHub release metadata, matching
# the prefixes in upstream tests/catalog.json at baseline 3e94cf0.
$packages = @(
    @{ Id='386dx'; Version='2.0'; Urls=@('https://github.com/seajaysec/386-DX-FM1-KaraokeBot/releases/download/v2.0/386dx-2.0.fwsc','https://thefirmwarehub.com/fw/386dx-2.0.fwsc'); Hash='2ba90c24c0586c7519bc524113a9727e43fec60dd3314ddc245179833871e059' },
    @{ Id='felucca'; Version='1.8.2'; Urls=@('https://github.com/hugelton/Felucca/releases/download/v1.8.2/felucca-1.8.2.fwsc','https://thefirmwarehub.com/fw/felucca-1.8.2.fwsc'); Hash='770ea7c756088d08ac59a193f1ae78126476c3c8251a86938c837ead5ab0048a' }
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

$version = (& $exe --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { throw 'Unable to query emulator version' }
$play = '3000:PLAY,3120:PLAY^'
$notes = @()
foreach ($ms in @(3000,6000,9000,12000,15000,18000,21000)) {
    $notes += "$($ms):C4@100"
    $notes += "$($ms+1500):C4^"
}
$cases = @(
    @{ Name='dx240-20k'; Id='386dx'; Latency=80; Duration=60000; Keys=$play; Batch=20000 },
    @{ Name='dx240-100k'; Id='386dx'; Latency=80; Duration=60000; Keys=$play; Batch=100000 },
    @{ Name='felucca240-100k'; Id='felucca'; Latency=12; Duration=25000; Keys=($notes -join ','); Batch=100000 },
    @{ Name='felucca240-20k'; Id='felucca'; Latency=12; Duration=25000; Keys=($notes -join ','); Batch=20000 }
)
$cpu = $null
try { $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name } catch {}
[ordered]@{
    schema=1; created=(Get-Date).ToUniversalTime().ToString('o')
    emulatorVersion=$version; emulatorSHA256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
    cpu=$cpu; logicalProcessors=[Environment]::ProcessorCount
    firmware=@($packages | ForEach-Object { @{ id=$_.Id; version=$_.Version; sha256=$fw[$_.Id].SHA256 } })
    mhz=240; backend='shared CPAL'; cases=$cases
} | ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 (Join-Path $out 'metadata.json')
$results=@()
foreach ($c in $cases) {
    $name=$c.Name
    Write-Host "=== $name ($($c.Duration/1000) seconds, automatic input) ==="
    Write-Host "Listen if possible; no keyboard/mouse input or resizing is needed."
    $csv=Join-Path $out "$name.live.csv"
    $env:FM1_LIVE_REPORT=$csv
    $env:FM1_LIVE_MS=[string]$c.Duration
    $env:FM1_LIVE_BATCH=[string]$c.Batch
    $env:FM1_BENCH_KEYS=$c.Keys
    $proc=New-Object System.Diagnostics.Process
    $proc.StartInfo.FileName=$exe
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
    $errText = Get-Content -Raw -LiteralPath (Join-Path $out "$name.stderr.log")
    if ($status -eq 'ok' -and $errText -notmatch ('live diagnostics: run batch ' + $c.Batch + '\b')) { $status='batch-mismatch' }
    if ($status -ne 'ok') { $failed=$true }
    $results += [pscustomobject][ordered]@{
        case=$name; runBatch=$c.Batch; latencyFloorMs=$c.Latency; status=$status; exitCode=$exitCode; rows=$rows.Count
        deviceOpened=$last.deviceOpened; deviceRate=$last.deviceRate; deviceChannels=$last.deviceChannels
        wallMs=$last.wallMs; emulatedMs=$last.emulatedMs
        hostUnderruns=$last.hostUnderruns; firmwareStarvedHalves=$last.firmwareStarvedHalves
        generatedFrames=$last.generatedFrames; nonzeroBatches=$last.nonzeroBatches
        outputCallbacks=$last.outputCallbacks; nonzeroCallbacks=$last.nonzeroCallbacks
        missingSourceFrames=$last.missingSourceFrames; audioErrors=$last.audioErrors
        droppedSourceFrames=$last.droppedSourceFrames; guiFrames=$last.guiFrames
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
