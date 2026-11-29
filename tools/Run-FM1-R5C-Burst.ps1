# SPDX-License-Identifier: MIT
[CmdletBinding()]
param([string]$Output='', [string]$FirmwareDir='', [ValidateRange(5000,60000)][int]$GuestMs=30000)
$ErrorActionPreference='Stop'
$scriptDir=$PSScriptRoot
if (-not $Output) { $Output=Join-Path $scriptDir ('FM1-R5C-Burst-'+(Get-Date -Format 'yyyyMMdd-HHmmss')) }
$out=[IO.Path]::GetFullPath($Output)
$zip="$out.zip"
if ((Test-Path -LiteralPath $out) -or (Test-Path -LiteralPath $zip)) { throw "Output exists: $out" }
[void](New-Item -ItemType Directory -Path $out)
$saved=@{}
Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object {
    $saved[$_.Name]=$_.Value
    Remove-Item -LiteralPath ("Env:"+$_.Name)
}
$failed=$false
try {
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

$exes=[ordered]@{
    standard=(Join-Path $scriptDir 'fm1-live-baseline.exe')
    pgo=(Join-Path $scriptDir 'fm1-live.exe')
    detail=(Join-Path $scriptDir 'fm1-live-detail.exe')
}
$builds=@{}
foreach ($variant in $exes.Keys) {
    $bin=$exes[$variant]
    if (-not (Test-Path -LiteralPath $bin -PathType Leaf)) { throw "Missing $bin" }
    $version=(& $bin --version | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { throw "Version failed: $variant" }
    $builds[$variant]=@{version=$version;sha256=(Get-FileHash -LiteralPath $bin -Algorithm SHA256).Hash.ToLowerInvariant()}
}
$cpu=$null
try { $cpu=Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name } catch {}
[ordered]@{schema=1; builds=$builds; cpu=$cpu; guestMs=$GuestMs; windowMs=250; mhz=240; runBatch=20000; keys='3000:PLAY,3120:PLAY^'; firmwareSHA256=$fw['386dx'].SHA256} | ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 (Join-Path $out 'metadata.json')
$results=@()
$rowsByVariant=@{}
foreach ($variant in $exes.Keys) {
    Write-Host "=== $variant : fixed guest-time profiling (intentionally silent) ==="
    $dir=Join-Path $out $variant
    [void](New-Item -ItemType Directory -Path $dir)
    $env:FM1_BENCH_BURST_DIR=$dir
    $env:FM1_BENCH_BURST_DETAIL=if ($variant -eq 'detail') {'1'} else {$null}
    $env:FM1_BENCH_THREAD='1'
    $env:FM1_BENCH_KEYS='3000:PLAY,3120:PLAY^'
    $proc=New-Object System.Diagnostics.Process
    $proc.StartInfo.FileName=$exes[$variant]
    $proc.StartInfo.Arguments='--fwsc "'+$fw['386dx'].Path+'" --mhz 240 --midi none --map none --bench '+$GuestMs
    $proc.StartInfo.UseShellExecute=$false
    $proc.StartInfo.CreateNoWindow=$true
    $proc.StartInfo.RedirectStandardOutput=$true
    $proc.StartInfo.RedirectStandardError=$true
    try {
        if (-not $proc.Start()) { throw "Cannot start $variant" }
        $stdout=$proc.StandardOutput.ReadToEndAsync()
        $stderr=$proc.StandardError.ReadToEndAsync()
        $timeout=-not $proc.WaitForExit(300000)
        if ($timeout) { $proc.Kill(); $proc.WaitForExit() }
        [IO.File]::WriteAllText((Join-Path $dir 'stdout.log'),$stdout.GetAwaiter().GetResult())
        [IO.File]::WriteAllText((Join-Path $dir 'stderr.log'),$stderr.GetAwaiter().GetResult())
        if ($timeout -or $proc.ExitCode -ne 0) { throw "$variant failed or timed out ($($proc.ExitCode))" }
    } finally { $proc.Dispose() }
    $rows=@(Import-Csv -LiteralPath (Join-Path $dir 'windows.csv'))
    if ($rows.Count -lt 10) { throw "Missing windows: $variant" }
    $wall=0.0
    $helperSamples=0L
    for ($i=0; $i -lt $rows.Count; $i++) {
        $r=$rows[$i]
        if ([int]$r.index -ne $i -or [long]$r.endMs -le [long]$r.startMs -or [long]$r.wallNs -le 0 -or [long]$r.runCalls -le 0 -or [long]$r.starvedHalves -ne 0 -or ($i -gt 0 -and $r.startMs -ne $rows[$i-1].endMs)) { throw "Invalid window: $variant/$i" }
        $wall += [double]$r.wallNs
        if ($variant -eq 'detail') {
            $stem=Join-Path $dir ('window-{0:D4}' -f $i)
            $d=Get-Content -Raw -LiteralPath "$stem.detail.json" | ConvertFrom-Json
            $h=Get-Content -Raw -LiteralPath "$stem.host.json" | ConvertFrom-Json
            if ($d.startMs -ne [long]$r.startMs -or $d.endMs -ne [long]$r.endMs -or $h.startMs -ne $d.startMs -or $h.endMs -ne $d.endMs -or @($d.regions).Count -ne 22 -or $d.sampleRate -ne 256 -or $h.machineCalls -ne [long]$r.runCalls) { throw "Invalid detail: $i" }
            $helperSamples += [long](($d.helperSamples | Measure-Object -Property samples -Sum).Sum)
        }
    }
    $last=$rows[-1]
    if ([long]$last.endMs -lt $GuestMs -or [long]$last.cpu1Instructions -le 0 -or [long]$last.audioFrames -le 0) { throw "Incomplete run: $variant" }
    if ($variant -eq 'detail' -and $helperSamples -le 0) { throw 'No sampled helpers' }
    $pcm=Join-Path $dir 'audio.raw'
    if ((Get-Item -LiteralPath $pcm).Length -ne 4*[long]$last.audioFrames) { throw "PCM length mismatch: $variant" }
    $hash=(Get-FileHash -LiteralPath $pcm -Algorithm SHA256).Hash.ToLowerInvariant()
    Remove-Item -LiteralPath $pcm -Force
    $rowsByVariant[$variant]=$rows
    $results += [pscustomobject]@{variant=$variant; windows=$rows.Count; guestMs=[long]$last.endMs; measuredWallSeconds=$wall/1e9; realtime=([double]$last.endMs*1e6/$wall); audioFrames=[long]$last.audioFrames; pcmSHA256=$hash; cpu0Instructions=[long]$last.cpu0Instructions; cpu1Instructions=[long]$last.cpu1Instructions; starvedHalves=[long]$last.starvedHalves; helperSamples=$helperSamples}
    ConvertTo-Json -InputObject @($results) -Depth 4 | Set-Content -Encoding UTF8 (Join-Path $out 'summary.json')
}
if (@($results | Select-Object -ExpandProperty pcmSHA256 -Unique).Count -ne 1) { throw 'Burst PCM mismatch' }
$fields=@('index','startMs','endMs','runCalls','cycles','cpu0Instructions','cpu1Instructions','audioFrames','starvedHalves')
foreach ($variant in @('pgo','detail')) {
    $a=$rowsByVariant['standard']; $b=$rowsByVariant[$variant]
    if ($a.Count -ne $b.Count) { throw "Window count mismatch: $variant" }
    for ($i=0; $i -lt $a.Count; $i++) {
        foreach ($field in $fields) {
            if ($a[$i].$field -ne $b[$i].$field) { throw "Checkpoint mismatch: $variant/$i/$field" }
        }
    }
}
$results | Format-Table variant,realtime,audioFrames,starvedHalves,helperSamples
Write-Host 'PASS: identical PCM and every guest checkpoint.'
} catch {
    $failed=$true
    $_ | Out-String | Set-Content -Encoding UTF8 (Join-Path $out 'ERROR.txt')
    Write-Warning $_.Exception.Message
} finally {
    Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object { Remove-Item -LiteralPath ("Env:"+$_.Name) }
    foreach ($key in $saved.Keys) { Set-Item -LiteralPath ("Env:"+$key) -Value $saved[$key] }
    Compress-Archive -LiteralPath $out -DestinationPath $zip
    Write-Host "SEND THIS ZIP: $zip"
}
if ($failed) { exit 1 }
exit 0
