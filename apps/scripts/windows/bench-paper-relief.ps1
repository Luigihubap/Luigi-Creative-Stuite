<#
.SYNOPSIS
  Measures LAS2's GPU compositor on this computer: Luigi Art paper and Acrylic paint thickness, CPU vs GPU.

.DESCRIPTION
  1. Prints the graphics adapter(s) and driver.
  2. Runs the CPU/GPU parity tests for the paper and relief kernels on this GPU (DirectX 12 by default).
     These must pass before the timings mean anything: a fast GPU that draws different colours is a bug.
  3. Runs the benchmark `bench_paper_relief` in release mode.
  Everything is logged to bench-results\paper-relief-<timestamp>.txt (and a .csv): send those files back.

.PARAMETER Quick
  Smaller documents, fewer runs (about a minute). Use this first.
.PARAMETER Backend
  wgpu backend for the tests: dx12 (default), vulkan, or auto (let wgpu choose; parity tests may then skip).
.PARAMETER SkipParity
  Only run the benchmark.
.PARAMETER Fxc
  Also run the parity tests with the legacy FXC shader compiler (DirectX 12), which the project supports.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\windows\bench-paper-relief.ps1 -Quick
#>
param(
  [switch]$Quick,
  [ValidateSet('dx12', 'vulkan', 'auto')][string]$Backend = 'dx12',
  [switch]$SkipParity,
  [switch]$Fxc
)

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))   # repository root

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
  throw 'cargo was not found. Install Rust from https://rustup.rs (the repository pins its own toolchain in rust-toolchain.toml).'
}

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$outDir = Join-Path (Get-Location) 'bench-results'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$log = Join-Path $outDir "paper-relief-$stamp.txt"
$csv = Join-Path $outDir "paper-relief-$stamp.csv"
Start-Transcript -Path $log | Out-Null

try {
  Write-Host '== System ==' -ForegroundColor Cyan
  Get-CimInstance Win32_VideoController | ForEach-Object { "{0}  driver {1}  ({2} MB)" -f $_.Name, $_.DriverVersion, [int]($_.AdapterRAM / 1MB) }
  Get-CimInstance Win32_Processor | ForEach-Object { "{0}  ({1} cores)" -f $_.Name, $_.NumberOfCores }
  "{0} GB RAM" -f [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB)
  cargo --version
  git rev-parse --short HEAD 2>$null

  $filters = @('luigi_art_paper', 'paint_relief', 'paper_and_relief')
  if (-not $SkipParity) {
    $runs = @(@{ Label = "$Backend"; Compiler = $null })
    if ($Fxc -and $Backend -eq 'dx12') { $runs += @{ Label = 'dx12 + FXC'; Compiler = 'fxc' } }
    foreach ($r in $runs) {
      Write-Host "`n== Parity tests: paper and relief, GPU vs CPU ($($r.Label)) ==" -ForegroundColor Cyan
      if ($Backend -ne 'auto') { $env:WGPU_BACKEND = $Backend } else { Remove-Item Env:WGPU_BACKEND -ErrorAction SilentlyContinue }
      if ($r.Compiler) { $env:WGPU_DX12_COMPILER = $r.Compiler } else { Remove-Item Env:WGPU_DX12_COMPILER -ErrorAction SilentlyContinue }
      cargo test -p labsgraphics-gpu --test it -- @filters --test-threads=1
      if ($LASTEXITCODE -ne 0) {
        throw "Parity tests FAILED on $($r.Label). The GPU output differs from the CPU compositor: do not trust the timings. Send $log."
      }
    }
    Remove-Item Env:WGPU_BACKEND -ErrorAction SilentlyContinue
    Remove-Item Env:WGPU_DX12_COMPILER -ErrorAction SilentlyContinue
  }

  Write-Host "`n== Benchmark ==" -ForegroundColor Cyan
  $benchArgs = @('--csv', $csv)
  if ($Quick) { $benchArgs = @('--quick') + $benchArgs }
  cargo run --release -p labsgraphics-gpu --example bench_paper_relief -- @benchArgs
  if ($LASTEXITCODE -ne 0) { throw 'The benchmark failed.' }

  Write-Host "`nDone. Send these files back:`n  $log`n  $csv" -ForegroundColor Green
}
finally {
  Stop-Transcript | Out-Null
}
