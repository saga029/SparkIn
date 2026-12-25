$ErrorActionPreference = 'SilentlyContinue'
Get-Process -Name 'SparkIn','sparkin' -ErrorAction SilentlyContinue | Stop-Process -Force
Write-Host "已停止 SparkIn (Rust + Tauri v2)。" -ForegroundColor Yellow
