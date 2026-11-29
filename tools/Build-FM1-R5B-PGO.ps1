# SPDX-License-Identifier: MIT
# Both PGO builds use identical source/training; train separately for each CPU target.
# Run on Windows CI, not on the user's PC.
[CmdletBinding()]
param([string]$Work = "$env:RUNNER_TEMP\fm1-r5b")
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = [IO.Path]::GetFullPath($Work)
if (Test-Path -LiteralPath $work) { throw "Clean PGO directory required: $work" }
[void](New-Item -ItemType Directory -Path $work)
$fw = Join-Path $work 'firmware'
$logs = Join-Path $work 'logs'
foreach ($dir in @($fw,$logs)) { [void](New-Item -ItemType Directory -Path $dir) }
$env:RUSTFLAGS = $null
$env:CARGO_ENCODED_RUSTFLAGS = $null
$env:LLVM_PROFILE_FILE = $null
Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object { Remove-Item -LiteralPath ("Env:" + $_.Name) }
function Check-Native([string]$what) {
    if ($LASTEXITCODE -ne 0) { throw "$what failed ($LASTEXITCODE)" }
}
Push-Location $root
try {
    rustup target add x86_64-pc-windows-msvc
    Check-Native 'rustup target'
    rustup component add llvm-tools-preview
    Check-Native 'rustup LLVM tools'
    rustc -vV | Tee-Object -FilePath (Join-Path $logs 'rustc.txt')
    Check-Native 'rustc version'
    $sysroot = (& rustc --print sysroot | Out-String).Trim()
    Check-Native 'rustc sysroot'
    $profdata = Join-Path $sysroot 'lib\rustlib\x86_64-pc-windows-msvc\bin\llvm-profdata.exe'
    if (-not (Test-Path -LiteralPath $profdata -PathType Leaf)) { throw "Missing $profdata" }
    & $profdata --version
    Check-Native 'llvm-profdata version'
    # A generic binary checks both the processor and OS before any v3 executable runs.
    $stage = Join-Path $root 'stage'
    [void](New-Item -ItemType Directory -Force -Path $stage)
    $guard = Join-Path $stage 'Check-FM1-x64-v3.exe'
    rustc --edition 2021 --target x86_64-pc-windows-msvc -C opt-level=2 -C target-cpu=x86-64 tools/fm1-x64-v3-check.rs -o $guard
    Check-Native 'generic CPU compatibility checker build'
    & $guard
    Check-Native 'CI CPU compatibility'
    $cpus = (& rustc --print target-cpus --target x86_64-pc-windows-msvc | Out-String)
    Check-Native 'rustc supported CPUs'
    if ($cpus -notmatch '\bx86-64-v3\b') { throw 'Compiler does not support x86-64-v3' }
    $binaryPath = 'x86_64-pc-windows-msvc\release\fm1-live.exe'

    # Official firmware packages, full pinned hashes. The profile build is not shipped.
    $packages = @(
        @{ Name='386dx-2.0.fwsc'; Url='https://github.com/seajaysec/386-DX-FM1-KaraokeBot/releases/download/v2.0/386dx-2.0.fwsc'; Hash='2ba90c24c0586c7519bc524113a9727e43fec60dd3314ddc245179833871e059' },
        @{ Name='felucca-1.8.2.fwsc'; Url='https://github.com/hugelton/Felucca/releases/download/v1.8.2/felucca-1.8.2.fwsc'; Hash='770ea7c756088d08ac59a193f1ae78126476c3c8251a86938c837ead5ab0048a' }
    )
    foreach ($p in $packages) {
        $path = Join-Path $fw $p.Name
        Invoke-WebRequest -UseBasicParsing -Uri $p.Url -OutFile $path -TimeoutSec 120
        if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $p.Hash) { throw "Firmware hash mismatch: $($p.Name)" }
    }

    $train = @(
        @{ Name='dx-idle'; File='386dx-2.0.fwsc'; Ms=8000; Keys=''; NoKeys=$true },
        @{ Name='dx-play'; File='386dx-2.0.fwsc'; Ms=24000; Keys='3000:PLAY,3120:PLAY^'; NoKeys=$false },
        @{ Name='felucca-notes'; File='felucca-1.8.2.fwsc'; Ms=12000; Keys='3000:C4@100,4500:C4^,6000:C4@100,7500:C4^'; NoKeys=$false }
    )
    $builds = @{}
    foreach ($flavor in @('generic','v3')) {
        $raw = Join-Path $work "$flavor-raw"
        $flavorLogs = Join-Path $logs $flavor
        foreach ($dir in @($raw,$flavorLogs)) { [void](New-Item -ItemType Directory -Path $dir) }
        $genTarget = Join-Path $work "$flavor-generate"
        $useTarget = Join-Path $work "$flavor-optimized"
        $cpuFlag = if ($flavor -eq 'v3') { '-Ctarget-cpu=x86-64-v3' + [char]31 } else { '' }
        $env:CARGO_ENCODED_RUSTFLAGS = $cpuFlag + "-Cprofile-generate=$raw"
        cargo build --release --locked --target x86_64-pc-windows-msvc --target-dir $genTarget -p fm1-live
        Check-Native "$flavor instrumented build"
        $env:CARGO_ENCODED_RUSTFLAGS = $null
        $instrumented = Join-Path $genTarget $binaryPath
        foreach ($c in $train) {
            Write-Host "PGO training $flavor / $($c.Name)"
            $env:LLVM_PROFILE_FILE = Join-Path $raw ($c.Name + '-%p-%m.profraw')
            $env:FM1_BENCH_NOKEYS = if ($c.NoKeys) { '1' } else { $null }
            $env:FM1_BENCH_KEYS = if ($c.NoKeys) { $null } else { $c.Keys }
            $env:FM1_BENCH_JSON = Join-Path $flavorLogs ($c.Name + '.json')
            & $instrumented --fwsc (Join-Path $fw $c.File) --mhz 240 --midi none --map none --bench $c.Ms | Tee-Object -FilePath (Join-Path $flavorLogs ($c.Name + '.log'))
            Check-Native "$flavor training $($c.Name)"
            $bench = Get-Content -Raw -LiteralPath $env:FM1_BENCH_JSON | ConvertFrom-Json
            if ([long]$bench.emulatedMs -lt $c.Ms -or [long]$bench.audioFrames -le 0 -or [long]$bench.starvedHalves -ne 0) { throw "Invalid training workload: $flavor / $($c.Name)" }
            $files = @(Get-ChildItem -LiteralPath $raw -Filter ($c.Name+'-*.profraw') -File | Where-Object Length -gt 0)
            if ($files.Count -eq 0) { throw "No profile generated for $flavor / $($c.Name)" }
        }
        $env:LLVM_PROFILE_FILE = $null
        Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object { Remove-Item -LiteralPath ("Env:" + $_.Name) }
        $merged = Join-Path $work "$flavor.profdata"
        & $profdata merge -o $merged $raw
        Check-Native "$flavor profile merge"
        if (-not (Test-Path -LiteralPath $merged -PathType Leaf) -or (Get-Item -LiteralPath $merged).Length -le 0) { throw "Empty profile: $flavor" }
        & $profdata show $merged | Tee-Object -FilePath (Join-Path $flavorLogs 'profile-summary.txt')
        Check-Native "$flavor profile summary"
        $env:CARGO_ENCODED_RUSTFLAGS = $cpuFlag + "-Cprofile-use=$merged" + [char]31 + '-Cllvm-args=-pgo-warn-missing-function'
        cargo build --release --locked --target x86_64-pc-windows-msvc --target-dir $useTarget -p fm1-live
        Check-Native "$flavor PGO optimized build"
        $env:CARGO_ENCODED_RUSTFLAGS = $null
        $name = if ($flavor -eq 'v3') { 'fm1-live-v3.exe' } else { 'fm1-live.exe' }
        $dest = Join-Path $stage $name
        Copy-Item -LiteralPath (Join-Path $useTarget $binaryPath) -Destination $dest
        $builds[$flavor] = @{
            file=$name; sha256=(Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash.ToLowerInvariant()
            profileSHA256=(Get-FileHash -LiteralPath $merged -Algorithm SHA256).Hash.ToLowerInvariant()
            cpuTarget= $(if ($flavor -eq 'v3') { 'x86-64-v3' } else { 'default' })
        }
        Copy-Item -LiteralPath (Join-Path $flavorLogs 'profile-summary.txt') -Destination (Join-Path $stage "$flavor-profile-summary.txt")
    }
    if ($builds.generic.sha256 -eq $builds.v3.sha256) { throw 'Expected distinct optimized binaries' }
    [ordered]@{
        source=$env:GITHUB_SHA; target='x86_64-pc-windows-msvc'; profile='release LTO PGO'
        builds=$builds; training=$train
    } | ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 (Join-Path $stage 'BUILD.json')
    Copy-Item -LiteralPath (Join-Path $logs 'rustc.txt') -Destination $stage
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $null
    $env:LLVM_PROFILE_FILE = $null
    Get-ChildItem Env: | Where-Object Name -like 'FM1_*' | ForEach-Object { Remove-Item -LiteralPath ("Env:" + $_.Name) }
    Pop-Location
}
