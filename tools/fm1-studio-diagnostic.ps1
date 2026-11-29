# SPDX-License-Identifier: MIT
# FM1 Studio baseline diagnostic harness. Windows PowerShell 5.1 / PowerShell 7.
[CmdletBinding()]
param(
    [string]$Emulator = '',
    [string]$Output = '',
    [string]$FirmwareDir = '',
    [ValidateRange(1,5)][int]$Rounds = 1,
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
if (-not $FirmwareDir) { $FirmwareDir = Join-Path $out 'firmware' }
[void](New-Item -ItemType Directory -Force -Path $FirmwareDir)
$FirmwareDir = (Resolve-Path -LiteralPath $FirmwareDir).Path
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
# Exact package IDs recorded by upstream tests/catalog.json at baseline 3e94cf0.
$packages = @(
    @{ Id='386dx'; Version='2.0'; Url='https://thefirmwarehub.com/fw/386dx-2.0.fwsc'; Prefix='2ba90c24c0586c75' },
    @{ Id='felucca'; Version='1.8.2'; Url='https://thefirmwarehub.com/fw/felucca-1.8.2.fwsc'; Prefix='770ea7c756088d08' }
)
$fw = @{}
foreach ($p in $packages) {
    $file = Join-Path $FirmwareDir ($p.Id + '-' + $p.Version + '.fwsc')
    if (-not (Test-Path -LiteralPath $file)) {
        $tmp = "$file.download"
        try {
            Write-Host "Downloading $($p.Id) $($p.Version)..."
            Invoke-WebRequest -UseBasicParsing -Uri $p.Url -OutFile $tmp -TimeoutSec 120
            $h = (Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash.ToLowerInvariant()
            if (-not $h.StartsWith($p.Prefix)) { throw "Unexpected firmware SHA256: $h" }
            Move-Item -LiteralPath $tmp -Destination $file
        } finally {
            if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Force }
        }
    }
    $h = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    if (-not $h.StartsWith($p.Prefix)) { throw "Unexpected $($p.Id) SHA256: $h. No benchmark performed with this package." }
    $fw[$p.Id] = @{ Path=$file; SHA256=$h; Version=$p.Version }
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
$version = (& $exe --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { throw 'Unable to query emulator version.' }
$cpu = $null
try { $cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name) } catch {}
$meta = [ordered]@{
    schema=1; created=(Get-Date).ToUniversalTime().ToString('o')
    emulatorVersion=$version
    emulatorSHA256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
    cpu=$cpu; logicalProcessors=[Environment]::ProcessorCount
    firmware=@($packages | ForEach-Object { @{ id=$_.Id; version=$_.Version; sha256=$fw[$_.Id].SHA256 } })
    durationMs=12000; steadyStartMs=4000; rounds=$Rounds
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
            foreach ($key in @('FM1_BENCH_KEYS','FM1_BENCH_NOKEYS','FM1_BENCH_ROUTES','FM1_BENCH_PANEL')) {
                Remove-Item -LiteralPath ("Env:" + $key) -ErrorAction SilentlyContinue
            }
            if ($c.Keys) { $env:FM1_BENCH_KEYS=$c.Keys } else { $env:FM1_BENCH_NOKEYS='1' }
            if ($c.Profile) {
                $env:FM1_BENCH_ROUTES='1'
                $env:FM1_BENCH_PANEL=Join-Path $out "$name.ppm"
            }
            $env:FM1_WARMUP_MS='4000'
            $env:FM1_BENCH_JSON=$json
            $env:FM1_BENCH_WAV=$pcm
            $argsLine = '--fwsc "' + $fw[$c.Id].Path + '" --mhz ' + $c.MHz + ' --bench 12000'
            $proc = Start-Process -FilePath $exe -ArgumentList $argsLine -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru -WindowStyle Hidden
            $status='ok'
            try {
                if (-not $proc.WaitForExit(240000)) {
                    $status='timeout'; $proc.Kill(); $proc.WaitForExit()
                } elseif ($proc.ExitCode -ne 0) { $status="exit-$($proc.ExitCode)" }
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
            $row=[pscustomobject][ordered]@{
                name=$name; firmware=$c.Id; mhz=$c.MHz; profile=$c.Profile; status=$status
                emulatedMs=$m.emulatedMs; realtime=$m.realtime; steadyRealtime=$m.steadyRealtime
                wallSeconds=$m.wallSeconds; audioFrames=$m.audioFrames; starvedHalves=$m.starvedHalves
                pcmSamples=$samples; nonzeroSamples=$nonzero; peakPCM16=$peak; audioSHA256=$audioHash
                input=$c.Keys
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
