<#
.SYNOPSIS
  Build and package ResinSupport for Windows x64.

.DESCRIPTION
  Produces, in $env:DIST (default: dist/release):
    resinsupport-<version>-windows-x64.exe   the app alone, with its icon and version resource

  The binary links the C runtime statically (+crt-static), so nothing else needs installing. It is
  a GUI-subsystem program: it opens no console window, so --help and --version print nothing when
  started from a terminal. It is unsigned.

  Needs: Rust with the MSVC toolchain (rc.exe from the Windows SDK embeds the resource).

  Adapted from SolidCraft's packaging/windows/package.ps1 (MIT OR Apache-2.0) at cd1d2449b, itself
  adapted from PhotoCraft's (storytold/photocraft, Apache-2.0); see ATTRIBUTION.md.

.EXAMPLE
  pwsh packaging/windows/package.ps1
  pwsh packaging/windows/package.ps1 -SkipBuild
#>
param(
  [switch] $SkipBuild
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path

function Invoke-Native([string] $What, [scriptblock] $Block) {
  Write-Output "==> $What"
  & $Block
  if ($LASTEXITCODE -ne 0) { throw "$What failed with exit code $LASTEXITCODE" }
}

# The version lives in one place: [workspace.package] version in the root Cargo.toml.
$Version = $env:RESINSUPPORT_VERSION
if (-not $Version) {
  $inPkg = $false
  foreach ($line in Get-Content (Join-Path $Root 'Cargo.toml')) {
    if ($line -match '^\s*\[') { $inPkg = ($line.Trim() -eq '[workspace.package]'); continue }
    if ($inPkg -and $line -match '^\s*version\s*=\s*"([^"]+)"') { $Version = $Matches[1]; break }
  }
}
if (-not $Version) { throw 'could not read [workspace.package] version from Cargo.toml' }

$Target = 'x86_64-pc-windows-msvc'
$Dist = if ($env:DIST) { $env:DIST } else { Join-Path $Root 'dist\release' }
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
New-Item -ItemType Directory -Force -Path $Dist | Out-Null

Write-Output "ResinSupport $Version for Windows x64 ($Target)"

if (-not $SkipBuild) {
  # Static CRT: no VC++ redistributable needed. Scoped to the target so host build scripts and
  # proc-macros are unaffected.
  $flagVar = 'CARGO_TARGET_' + ($Target.ToUpper() -replace '-', '_') + '_RUSTFLAGS'
  [Environment]::SetEnvironmentVariable($flagVar, '-C target-feature=+crt-static')
  # The version resource reads it (apps/resinsupport/build.rs).
  $env:RESINSUPPORT_VERSION = $Version
  Invoke-Native "cargo build ($Target)" { cargo build --release --locked -p resinsupport --target $Target }
}
$Exe = Join-Path $TargetDir "$Target\release\resinsupport.exe"

# PE header: Machine 0x8664 (x64), Subsystem 2 (GUI: no console window opens).
$bytes = [System.IO.File]::ReadAllBytes($Exe)
$pe = [BitConverter]::ToInt32($bytes, 0x3C)
$machine = [BitConverter]::ToUInt16($bytes, $pe + 4)
$subsystem = [BitConverter]::ToUInt16($bytes, $pe + 0x5C)
if ($machine -ne 0x8664) { throw "resinsupport.exe is for machine 0x$('{0:X}' -f $machine), expected 0x8664 (x64)" }
if ($subsystem -ne 2) { throw "resinsupport.exe has PE subsystem $subsystem, expected 2 (GUI)" }
Write-Output "ok resinsupport.exe: x64, PE subsystem $subsystem"

# The icon and the version resource are embedded (apps/resinsupport/build.rs).
$info = (Get-Item $Exe).VersionInfo
if ($info.ProductName -ne 'ResinSupport') { throw "resinsupport.exe has no version resource (ProductName '$($info.ProductName)')" }
if ($info.ProductVersion -ne $Version) { throw "resinsupport.exe says version '$($info.ProductVersion)', expected '$Version'" }
Write-Output "ok resinsupport.exe: ProductVersion $($info.ProductVersion)"
& (Join-Path $PSScriptRoot 'check-icon.ps1') -Path $Exe

# No VC++ runtime DLLs: +crt-static must have taken.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = if (Test-Path $vswhere) { & $vswhere -latest -products * -property installationPath }
$dumpbin = if ($vs) { Get-ChildItem (Join-Path $vs 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe') -ErrorAction SilentlyContinue | Select-Object -Last 1 }
if ($dumpbin) {
  $imports = @(& $dumpbin.FullName /nologo /dependents $Exe | Select-String '^\s+(\S+\.dll)\s*$' | ForEach-Object { $_.Matches[0].Groups[1].Value })
  $crt = @($imports | Where-Object { $_ -match '^(vcruntime|msvcp|ucrtbase)' })
  if ($crt.Count -gt 0) { throw "resinsupport.exe imports the C runtime ($($crt -join ', ')): +crt-static did not apply" }
  Write-Output "ok resinsupport.exe: no C runtime DLL ($($imports.Count) DLLs)"
} else {
  Write-Output 'skipping the DLL import check: dumpbin not found'
}

$Out = Join-Path $Dist "resinsupport-$Version-windows-x64.exe"
Copy-Item -Force $Exe $Out
Get-Item $Out | Format-Table Name, Length
