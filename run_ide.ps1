#requires -Version 7.0
$ErrorActionPreference = 'Stop'
$Host.UI.RawUI.WindowTitle = 'BlackChpok IDE 3.1.0 (PowerShell 7.7.0)'

[Console]::InputEncoding  = [System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)

$env:PYTHONUTF8 = '1'
$env:PYTHONIOENCODING = 'utf-8'

Set-Location -LiteralPath $PSScriptRoot

# Фіксуємо шрифт Consolas для консолі (щоб кирилиця в UTF-8 відображалась коректно)
try {
    New-Item -Path 'HKCU:\Console' -Force | Out-Null
    Set-ItemProperty -Path 'HKCU:\Console' -Name 'FaceName' -Type String -Value 'Consolas' -ErrorAction SilentlyContinue
    Set-ItemProperty -Path 'HKCU:\Console' -Name 'FontFamily' -Type DWord -Value 54 -ErrorAction SilentlyContinue
} catch {}

$pyExe = Join-Path $PSScriptRoot '.venv\Scripts\python.exe'
if (-not (Test-Path -LiteralPath $pyExe)) {
    $pyExe = 'python'
}

& $pyExe -X utf8 (Join-Path $PSScriptRoot 'main.py') @args
$exitCode = $LASTEXITCODE

if ($exitCode -ne 0) {
    Write-Host ''
    Write-Host "[!] BlackChpok IDE exited with code $exitCode." -ForegroundColor Red
    $diagLog = Join-Path $PSScriptRoot 'diagnostic_report.log'
    if (Test-Path -LiteralPath $diagLog) {
        Get-Content -LiteralPath $diagLog -Encoding UTF8
    }
    Read-Host 'Press Enter to exit'
    exit $exitCode
}
