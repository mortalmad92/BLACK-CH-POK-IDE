#requires -Version 7.0
# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: reliable native exit handling and optional interactive pause.
$ErrorActionPreference = 'Stop'
# Native command failure is handled explicitly below, even with PS 7.3+.
$PSNativeCommandUseErrorActionPreference = $false

try { $Host.UI.RawUI.WindowTitle = 'BlackChpok IDE' } catch {}
try {
    [Console]::InputEncoding  = [System.Text.UTF8Encoding]::new($false)
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
} catch {}
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)

$env:PYTHONUTF8 = '1'
$env:PYTHONIOENCODING = 'utf-8'

Set-Location -LiteralPath $PSScriptRoot

$venvPython = if ($IsWindows) { '.venv/Scripts/python.exe' } else { '.venv/bin/python' }
$pyExe = Join-Path $PSScriptRoot $venvPython
if (-not (Test-Path -LiteralPath $pyExe -PathType Leaf)) {
    $names = if ($IsWindows) { @('python.exe', 'python3.exe') } else { @('python3', 'python') }
    $command = Get-Command -Name $names -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if (-not $command) {
        [Console]::Error.WriteLine('[!] Python 3.11+ not found.')
        exit 1
    }
    $pyExe = $command.Source
}

& $pyExe -c 'import sys; sys.exit(sys.version_info < (3,11) or sys.maxsize <= 2**32)'
if ($LASTEXITCODE -ne 0) {
    [Console]::Error.WriteLine('[!] Python 3.11+ (64-bit) required. Run the installer.')
    exit 1
}
& $pyExe -X utf8 (Join-Path $PSScriptRoot 'main.py') @args
$exitCode = $LASTEXITCODE
if ($exitCode -ne 0) {
    [Console]::Error.WriteLine("[!] BlackChpok IDE exited with code $exitCode.")
    if ($env:BLACKCHPOK_PAUSE_ON_ERROR -eq '1' -and -not [Console]::IsInputRedirected) {
        try { Read-Host 'Press Enter to exit' | Out-Null } catch {}
    }
}
exit $exitCode
