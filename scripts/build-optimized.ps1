<#
.SYNOPSIS
  Builds larp.exe with the CPU-side compiler optimisations VODKA uses
  (fat LTO, one codegen unit, a CPU-specific target), plus optional PGO.

.DESCRIPTION
  No source change: the same code as the branch, compiled harder.

  Normal build (one step):
      .\scripts\build-optimized.ps1

  PGO build (three steps):
      .\scripts\build-optimized.ps1 -Pgo Instrument
          -> copy out\larp.exe into Larp\bin, launch with series-s.cmd,
             play ~10-15 min (drive downtown, walk, open the map),
             then QUIT FROM THE GAME MENU. A killed process writes no profile.
      .\scripts\build-optimized.ps1 -Pgo Use
          -> out\larp.exe is the final optimised build.

  The instrumented build is noticeably slower: that is expected, it only
  collects data.

.PARAMETER Cpu
  LLVM target CPU. znver3 = Ryzen 5000/6000 (ASUS ROG Zephyrus G14 2022,
  Ryzen 9 6900HS). Use x86-64-v3 for a binary that runs on any AVX2 CPU,
  znver4 for Ryzen 7000/8000, znver5 for Ryzen 9000.

.PARAMETER Pgo
  Off (default), Instrument, or Use.
#>
[CmdletBinding()]
param(
    [string]$Cpu = 'znver3',
    [ValidateSet('Off', 'Instrument', 'Use')]
    [string]$Pgo = 'Off',
    [string]$OutDir = (Join-Path $PSScriptRoot '..\out')
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$triple = 'x86_64-pc-windows-msvc'
$pgoDir = Join-Path $repo 'target\pgo-data'
$merged = Join-Path $pgoDir 'merged.profdata'

function Find-LlvmProfdata {
    $sysroot = (& rustc --print sysroot).Trim()
    $found = Get-ChildItem -Path (Join-Path $sysroot 'lib\rustlib') -Recurse -Filter 'llvm-profdata.exe' -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if (-not $found) {
        throw "llvm-profdata not found. Run: rustup component add llvm-tools"
    }
    $found.FullName
}

# --target makes RUSTFLAGS apply to larp.exe only, not to build scripts and
# proc-macros (which would otherwise also be instrumented by PGO).
$flags = @("-C target-cpu=$Cpu")

switch ($Pgo) {
    'Instrument' {
        if (Test-Path $pgoDir) { Remove-Item -Recurse -Force $pgoDir }
        New-Item -ItemType Directory -Force $pgoDir | Out-Null
        # Forward slashes: LLVM reads the path from the environment at run time.
        $flags += "-C profile-generate=$($pgoDir -replace '\\', '/')"
    }
    'Use' {
        $raw = @(Get-ChildItem -Path $pgoDir -Filter '*.profraw' -ErrorAction SilentlyContinue)
        if ($raw.Count -eq 0) {
            throw "No .profraw in $pgoDir. Run -Pgo Instrument, play, and quit the game from its menu first."
        }
        $profdata = Find-LlvmProfdata
        & $profdata merge -o $merged $raw.FullName
        if ($LASTEXITCODE -ne 0) { throw 'llvm-profdata merge failed.' }
        Write-Host "PGO: merged $($raw.Count) profile(s) into $merged"
        $flags += "-C profile-use=$($merged -replace '\\', '/')"
        # Code changed since the profile was taken only loses its PGO hints.
        $flags += '-C llvm-args=-pgo-warn-mismatch=false'
    }
}

$env:RUSTFLAGS = $flags -join ' '
$env:CARGO_ENCODED_RUSTFLAGS = $null
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:CARGO_PROFILE_RELEASE_PANIC = $null

Write-Host "RUSTFLAGS = $env:RUSTFLAGS"
Write-Host 'LTO = fat, codegen-units = 1 (expect a long final link: 10-30 min on a laptop)'

Push-Location $repo
try {
    cargo build --release --locked -p larp --target $triple
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed.' }
} finally {
    Pop-Location
}

$exe = Join-Path $repo "target\$triple\release\larp.exe"
New-Item -ItemType Directory -Force $OutDir | Out-Null
Copy-Item $exe (Join-Path $OutDir 'larp.exe') -Force
$tag = if ($Pgo -eq 'Off') { 'lto' } else { "lto-pgo-$($Pgo.ToLower())" }
Write-Host ''
Write-Host "Done ($tag, $Cpu): $(Join-Path (Resolve-Path $OutDir) 'larp.exe')"
Write-Host 'Back up Larp\bin\larp.exe, then copy this one over it.'
if ($Pgo -eq 'Instrument') {
    Write-Host "Profiles will be written to $pgoDir when the game exits normally."
}
