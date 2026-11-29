# SPDX-License-Identifier: MIT
# FM1 Studio baseline diagnostic harness. Windows PowerShell 5.1 / PowerShell 7.
[CmdletBinding()]
param(
    [string]$Emulator = '',
    [string]$Output = '',
    [string]$FirmwareDir = '',
    [ValidateRange(1,5)][int]$Rounds = 1,
    [ValidateSet('Diagnostic','Performance','HostProfile','DetailProfile')][string]$Mode = 'Diagnostic',
    [ValidateSet('20000','100000')][int]$RunBatch = 100000,
    [switch]$KeepAudio
)
$ErrorActionPreference = 'Stop'
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $Emulator) { $Emulator = Join-Path $scriptDir 'fm1-live.exe' }
if (-not $Output) { $Output = Join-Path $scriptDir ('FM1-Diagnostic-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
if (-not (Test-Path -LiteralPath $Emulator -PathType Leaf)) {
    throw 'fm1-live.exe not found. Put this script beside it or pass -Emulator with its full path.'
}
$exe = (Resolve-Path -LiteralPath $Emulator).Path
$out = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $out) { throw "Output already exists: $out. Choose a new folder." }
[void](New-Item -ItemType Directory -Path $out)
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
# Fresh virtual machine every run; never pass --flash or alter real hardware.
# Boot for 3 seconds, hold PLAY for 120 ms. Control uses a fixed C4 note.
$play = '3000:PLAY,3120:PLAY^'
$note = '3000:C4@100,4500:C4^,6000:C4@100,7500:C4^'
$cases = @(
    @{ Name='dx240-idle'; Id='386dx'; MHz=240; Keys=''; Profile=$false },
    @{ Name='dx240-play'; Id='386dx'; MHz=240; Keys=$play; Profile=$false },
    @{ Name='dx100-idle'; Id='386dx'; MHz=100; Keys=''; Profile=$false },
    @{ Name='dx100-play'; Id='386dx'; MHz=100; Keys=$play; Profile=$false },
    @{ Name='felucca240-note'; Id='felucca'; MHz=240; Keys=$note; Profile=$false },
    @{ Name='dx240-play-profile'; Id='386dx'; MHz=240; Keys=$play; Profile=$true }
)
if ($Mode -ne 'Diagnostic') {
    $cases = @($cases | Where-Object { $_.Name -in @('dx240-idle','dx240-play','felucca240-note') })
}
$version = (& $exe --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { throw 'Unable to query emulator version.' }
$cpu = $null
try { $cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name) } catch {}
$meta = [ordered]@{
    schema=3; mode=$Mode; created=(Get-Date).ToUniversalTime().ToString('o')
    emulatorVersion=$version
    emulatorSHA256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
    cpu=$cpu; logicalProcessors=[Environment]::ProcessorCount
    firmware=@($packages | ForEach-Object { @{ id=$_.Id; version=$_.Version; sha256=$fw[$_.Id].SHA256 } })
    durationMs=12000; steadyStartMs=4000; rounds=$Rounds; runBatch=$RunBatch
}
$meta | ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 (Join-Path $out 'metadata.json')
# Preserve ambient FM1 variables, but do not let an old trace, flash or JIT override alter the baseline.
$saved = @{}
Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object {
    $saved[$_.Name] = $_.Value
    Remove-Item -LiteralPath ("Env:" + $_.Name)
}
$rows = @()
try {
    for ($round=1; $round -le $Rounds; $round++) {
        $order = @($cases | Where-Object { -not $_.Profile })
        if ($round % 2 -eq 0) { [array]::Reverse($order) }
        # Profiled runs are intentionally separate; they are not speed benchmarks.
        $order += @($cases | Where-Object Profile)
        foreach ($c in $order) {
            $name = "r$round-$($c.Name)"
            Write-Host "Running $name ..."
            $json = Join-Path $out "$name.json"
            $pcm = Join-Path $out "$name.pcm"
            $stdout = Join-Path $out "$name.stdout.log"
            $stderr = Join-Path $out "$name.stderr.log"
            foreach ($key in @('FM1_BENCH_KEYS','FM1_BENCH_NOKEYS','FM1_BENCH_ROUTES','FM1_BENCH_PANEL','FM1_HOST_PROFILE_JSON','FM1_DETAIL_PROFILE_JSON')) {
                Remove-Item -LiteralPath ("Env:" + $key) -ErrorAction SilentlyContinue
            }
            if ($c.Keys) { $env:FM1_BENCH_KEYS=$c.Keys } else { $env:FM1_BENCH_NOKEYS='1' }
            if ($c.Profile) {
                $env:FM1_BENCH_ROUTES='1'
                $env:FM1_BENCH_PANEL=Join-Path $out "$name.ppm"
            }
            $env:FM1_WARMUP_MS='4000'
            $env:FM1_BENCH_BATCH=[string]$RunBatch
            $env:FM1_BENCH_JSON=$json
            $env:FM1_BENCH_WAV=$pcm
            $hostJson = Join-Path $out "$name.host.json"
            $detailJson = Join-Path $out "$name.detail.json"
            if ($Mode -in @('HostProfile','DetailProfile')) { $env:FM1_HOST_PROFILE_JSON=$hostJson }
            if ($Mode -eq 'DetailProfile') { $env:FM1_DETAIL_PROFILE_JSON=$detailJson }
            $argsLine = '--fwsc "' + $fw[$c.Id].Path + '" --mhz ' + $c.MHz + ' --bench 12000'
            # Keep our own process handle: Start-Process -PassThru can return a null
            # ExitCode on Windows PowerShell 5.1 even after WaitForExit.
            $proc = New-Object System.Diagnostics.Process
            $proc.StartInfo.FileName = $exe
            $proc.StartInfo.Arguments = $argsLine
            $proc.StartInfo.UseShellExecute = $false
            $proc.StartInfo.CreateNoWindow = $true
            $proc.StartInfo.RedirectStandardOutput = $true
            $proc.StartInfo.RedirectStandardError = $true
            $status='ok'
            $exitCode=$null
            try {
                if (-not $proc.Start()) { throw "Unable to start $exe" }
                $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
                $stderrTask = $proc.StandardError.ReadToEndAsync()
                if (-not $proc.WaitForExit(240000)) {
                    $status='timeout'; $proc.Kill(); $proc.WaitForExit()
                }
                $exitCode = $proc.ExitCode
                if ($status -eq 'ok' -and $exitCode -ne 0) { $status="exit-$exitCode" }
                [IO.File]::WriteAllText($stdout, $stdoutTask.GetAwaiter().GetResult())
                [IO.File]::WriteAllText($stderr, $stderrTask.GetAwaiter().GetResult())
            } finally { $proc.Dispose() }
            $m=$null
            if (Test-Path -LiteralPath $json) {
                try { $m=Get-Content -Raw -LiteralPath $json | ConvertFrom-Json } catch { if ($status -eq 'ok') { $status='invalid-json' } }
            } elseif ($status -eq 'ok') { $status='missing-json' }
            $samples=0; $nonzero=0; $peak=0; $audioHash=$null
            if (Test-Path -LiteralPath $pcm) {
                $bytes=[IO.File]::ReadAllBytes($pcm)
                if ($bytes.Length % 4 -ne 0) { if ($status -eq 'ok') { $status='invalid-pcm' } }
                $samples=[int][Math]::Floor($bytes.Length/2)
                $pcm16=New-Object 'System.Int16[]' $samples
                [Buffer]::BlockCopy($bytes,0,$pcm16,0,$samples*2)
                foreach ($s in $pcm16) {
                    if ($s -ne 0) { $nonzero++; $v=[Math]::Abs([int]$s); if ($v -gt $peak) { $peak=$v } }
                }
                $audioHash=(Get-FileHash -LiteralPath $pcm -Algorithm SHA256).Hash.ToLowerInvariant()
                if (-not $KeepAudio) { Remove-Item -LiteralPath $pcm -Force }
            } elseif ($status -eq 'ok') { $status='missing-pcm' }
            if ($status -eq 'ok' -and ($null -eq $m -or $m.emulatedMs -lt 12000)) { $status='incomplete' }
            if ($status -eq 'ok' -and $m.runBatch -ne $RunBatch) { $status='batch-mismatch' }
            if ($Mode -in @('HostProfile','DetailProfile') -and $status -eq 'ok' -and -not (Test-Path -LiteralPath $hostJson)) { $status='missing-host-profile' }
            if ($Mode -eq 'DetailProfile' -and $status -eq 'ok' -and -not (Test-Path -LiteralPath $detailJson)) { $status='missing-detail-profile' }
            $row=[pscustomobject][ordered]@{
                name=$name; firmware=$c.Id; mhz=$c.MHz; profile=$c.Profile; status=$status; exitCode=$exitCode
                emulatedMs=$m.emulatedMs; realtime=$m.realtime; steadyRealtime=$m.steadyRealtime
                wallSeconds=$m.wallSeconds; audioFrames=$m.audioFrames; starvedHalves=$m.starvedHalves
                pcmSamples=$samples; nonzeroSamples=$nonzero; peakPCM16=$peak; audioSHA256=$audioHash
                input=$c.Keys; runBatch=$m.runBatch
            }
            $rows += $row
            $rows | Export-Csv -NoTypeInformation -Encoding UTF8 (Join-Path $out 'summary.csv')
            ConvertTo-Json -InputObject @($rows) -Depth 5 | Set-Content -Encoding UTF8 (Join-Path $out 'summary.json')
            Write-Host ("  {0}; speed {1}; peak {2}; starved {3}" -f $status,$m.realtime,$peak,$m.starvedHalves)
        }
    }
} finally {
    Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object { Remove-Item -LiteralPath ("Env:" + $_.Name) }
    foreach ($key in $saved.Keys) { Set-Item -LiteralPath ("Env:" + $key) -Value $saved[$key] }
}
Write-Host "Reports: $out"
if (@($rows | Where-Object status -ne 'ok').Count -gt 0) { exit 1 }
exit 0
