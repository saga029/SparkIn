$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

Get-Process -Name 'SparkIn','sparkin' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

Write-Host "正在使用 Cargo 编译 Tauri v2 + Rust 跨平台内核..." -ForegroundColor Cyan
Push-Location (Join-Path $root 'src-tauri')
try {
  & cargo build --release
  if ($LASTEXITCODE -ne 0) { throw "Cargo 编译失败 (ExitCode=$LASTEXITCODE)" }
} finally {
  Pop-Location
}

$builtExe = Join-Path $root 'src-tauri\target\release\sparkin.exe'
$builtDll = Join-Path $root 'src-tauri\target\release\WebView2Loader.dll'
$destExe  = Join-Path $root 'SparkIn.exe'
Copy-Item $builtExe $destExe -Force
if (Test-Path $builtDll) {
  Copy-Item $builtDll (Join-Path $root 'WebView2Loader.dll') -Force
}

$item = Get-Item $destExe
Write-Host ("编译完成 (纯 Rust 单二进制，零 Node 守护依赖): {0} ({1:N2} MB)" -f $item.FullName, ($item.Length / 1MB)) -ForegroundColor Green
