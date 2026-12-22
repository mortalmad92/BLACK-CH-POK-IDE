# Install the Windows user-facing executable from the existing locked Cargo target.
# Keep the Python bridge's legacy pinned artifact and do not touch migration data.
[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$root=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$dir=Join-Path $root 'rust\native_menu\target\release'
$source=Join-Path $dir 'blackchpok-menu.exe'
$dest=Join-Path $dir 'blackchpok.exe'
function Assert-Plain([string]$Path,[bool]$Directory=$false){
    $item=Get-Item -LiteralPath $Path -Force -ErrorAction Stop
    if(($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or ($item.PSIsContainer -ne $Directory)){
        throw "Unexpected native executable path: $Path"
    }
}
foreach($relative in @('rust','rust\native_menu','rust\native_menu\target','rust\native_menu\target\release')){
    Assert-Plain (Join-Path $root $relative) $true
}
Assert-Plain $source
$hash=(Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash
if(Test-Path -LiteralPath $dest){
    Assert-Plain $dest
    if((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -ceq $hash){return}
}
if(Get-Process -Name blackchpok,blackchpok_dx12,blackchpok-menu -ErrorAction SilentlyContinue){
    throw 'Close native IDE before installing a changed executable. No process was stopped.'
}
$temp=Join-Path $dir ('blackchpok_install_'+[guid]::NewGuid().ToString('N')+'.tmp')
try{
    [IO.File]::Copy($source,$temp,$false)
    if((Get-FileHash -LiteralPath $temp -Algorithm SHA256).Hash -cne $hash){throw 'Native executable copy hash mismatch'}
    if(Test-Path -LiteralPath $dest){
        Assert-Plain $dest
        [IO.File]::Replace($temp,$dest,$null)
    }else{[IO.File]::Move($temp,$dest)}
    if((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -cne $hash){throw 'Installed executable hash mismatch'}
    Write-Host "BLACKCHPOK_WINDOWS_EXE $dest SHA256=$hash"
}finally{
    if(Test-Path -LiteralPath $temp){Remove-Item -LiteralPath $temp -Force}
}
