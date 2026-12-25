param([switch]$Uninstall)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$startupDir = [Environment]::GetFolderPath('Startup')
$legacy1 = Join-Path $startupDir 'PromptEnhancer.vbs'
$legacy2 = Join-Path $startupDir 'PromptOptimizerCompanion.vbs'
$sparkInVbs = Join-Path $startupDir 'SparkIn.vbs'

foreach ($old in @($legacy1, $legacy2)) {
  if (Test-Path $old) { Remove-Item $old -Force }
}

if ($Uninstall) {
  if (Test-Path $sparkInVbs) { Remove-Item $sparkInVbs -Force }
  Write-Host "已移除 SparkIn 开机自启。" -ForegroundColor Yellow
  exit 0
}

$startScript = Join-Path $root 'start.vbs'
$content = "Set sh = CreateObject(""WScript.Shell"")`r`nsh.Run ""wscript.exe """"$startScript"""""", 0, False`r`n"
[System.IO.File]::WriteAllText($sparkInVbs, $content, [System.Text.Encoding]::ASCII)
Write-Host "已配置 SparkIn 开机静默自启: $sparkInVbs -> $startScript" -ForegroundColor Green
