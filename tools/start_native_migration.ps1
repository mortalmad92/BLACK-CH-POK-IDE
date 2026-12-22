# Windows x64 owner-operated native Rust migration bootstrap.
# No Python, llama-server, implicit HTTP fallback, new Guardian approval or model download.
[CmdletBinding()]
param([string]$ModelPath,[string]$RuntimeDir,[string]$RoutesPath,[string]$CurlPath,[switch]$Resume,[ValidateSet('Auto','Cuda','Cpu')][string]$Backend='Auto',[switch]$OpenIde,[switch]$LocalOnly,[int]$PrepareForIde=0,[switch]$BuildAdapterOnly,[switch]$SelfTest,[switch]$Diagnostic,[switch]$InterfaceTrial,[string]$ResumeRevision)
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
Set-StrictMode -Version Latest
$repo=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $repo
function Check-NativeExit([string]$step){if($LASTEXITCODE -ne 0){throw "$step failed (exit $LASTEXITCODE)"}}
# SM-18: one owner-visible report, separate immutable per-run console log.
# Write via same-directory replacement so a previous report is not truncated
# on a failed write; never follow a redirected report file.
function Publish-DiagnosticReport([string]$log,[string]$destination,[int]$exitCode,[string]$revision){
    $log=PlainFile $log
    $dir=Guard-Directory ([IO.Path]::GetDirectoryName($destination))
    $destination=Join-Path $dir ([IO.Path]::GetFileName($destination))
    if(Test-Path -LiteralPath $destination){$destination=PlainFile $destination}
    $temp=Join-Path $dir ('.blackchpok-report-'+[guid]::NewGuid().ToString('N')+'.tmp')
    try{
        $header="BLACK CHPOK NATIVE DIAGNOSTIC`r`nrevision=$revision`r`nprocess_exit=$exitCode`r`naccepted=0`r`ninternal_log=$log`r`n`r`n"
        [IO.File]::WriteAllText($temp,$header+[IO.File]::ReadAllText($log),[Text.UTF8Encoding]::new($false))
        if(Test-Path -LiteralPath $destination){$null=PlainFile $destination;[IO.File]::Replace($temp,$destination,[System.Management.Automation.Language.NullString]::Value)}
        else{[IO.File]::Move($temp,$destination)}
    }finally{if(Test-Path -LiteralPath $temp){Remove-Item -LiteralPath $temp}}
}
function Hash([string]$p){(Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash.ToLowerInvariant()}
function PlainFile([string]$p){
    $item=Get-Item -LiteralPath $p
    if($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw "Expected regular file: $p"}
    $item.FullName
}
function Guard-Directory([string]$p){
    New-Item -ItemType Directory -Force -Path $p | Out-Null
    $item=Get-Item -LiteralPath $p
    if(!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw "Expected regular directory: $p"}
    $item.FullName
}
# Explicit resume only removes stop markers created by the native UI.
# Never removes compiler locks, cloud quota/intent records or arbitrary files.
function Resume-NativeMarkers([string]$folder,[bool]$resume){
    $markers=@()
    foreach($name in @('STOP-MIGRATION','STOP-DISCOVERY')){
        $p=Join-Path $folder $name
        if(Test-Path -LiteralPath $p){
            if(!$resume){
                if($name -eq 'STOP-MIGRATION'){throw 'STOP-MIGRATION present; review evidence then use -Resume to clear a native UI stop marker'}
                continue
            }
            $p=PlainFile $p
            $item=Get-Item -LiteralPath $p
            if($item.Length -gt 128 -or [IO.File]::ReadAllText($p) -cne "Operator requested stop."+[char]10){throw "Unrecognized stop marker; manual review required: $p"}
            $markers+=$p
        }
    }
    foreach($p in $markers){Remove-Item -LiteralPath $p;Write-Host "Cleared reviewed native UI stop marker: $p"}
}
# New policy tooling is outside the old pinned source inventory. Permit
# ONLY its addition, never changes/removals of any existing Python source.
function Assert-ResumePythonChanges([string[]]$changes){
    $allowed=@("A`ttools/blackchpok_check_agent_rules.py","A`ttools/blackchpok_test_agent_rules.py")
    foreach($change in $changes){
        if($change -cnotin $allowed){throw "Resume Python source identity changed: $change"}
    }
}
function Default-ReviewedRoutes([string]$folder){
    $existing=Join-Path $folder 'approved-routes.tsv'
    if(Test-Path -LiteralPath $existing -PathType Leaf){return (PlainFile $existing)}
    # UI creates immutable versioned manifests. Offer the newest as a
    # configuration suggestion, never an automatic approval or API call.
    $latest=Get-ChildItem -LiteralPath $folder -File -Filter 'approved-routes-*.tsv' |
        Where-Object {$_.Name -cmatch '^approved-routes-[0-9]+-[0-9]+\.tsv$' -and !($_.Attributes -band [IO.FileAttributes]::ReparsePoint)} |
        Sort-Object -Property @{Expression='LastWriteTimeUtc';Descending=$true},@{Expression='Name';Descending=$true} |
        Select-Object -First 1
    if($latest){return (PlainFile $latest.FullName)}
    return ''
}
# SM-04: Python nightly DEFAULT_MODEL and owner-selected installed GGUF.
# Explicit -ModelPath stays authoritative. Never infer a primary from an
# unrelated filename or choose between duplicate exact primary files.
# SelfTest below covers primary/reserve, ambiguity and unknown-only input.
function Select-MigrationModel([IO.FileInfo[]]$models){
    foreach($name in @('Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf','Qwen2.5-14B-Instruct-Q4_K_M.gguf')){
        $matchesForName=@($models|Where-Object {$_.Name -ieq $name})
        if($matchesForName.Count -gt 1){throw "Multiple installed copies of $name; select explicitly using -ModelPath"}
        if($matchesForName.Count -eq 1){return (PlainFile $matchesForName[0].FullName)}
    }
    throw 'Selected Coder primary and Instruct reserve not found; use -ModelPath for an explicitly chosen existing GGUF'
}
function Select-Backend([string]$choice,[string]$driverReport,[bool]$nvidiaPresent){
    if($choice -eq 'Cpu'){return 'cpu'}
    if($driverReport -match '^CUDA_DRIVER_OK version=(\d+) devices=([1-9]\d*)\s*$'){
        if([int]$Matches[1] -ge 12040){return 'cuda'}
        throw 'CUDA driver API reports less than 12.4 support; update the driver or explicitly select -Backend Cpu'
    }
    if($choice -eq 'Cuda' -or $nvidiaPresent){throw "CUDA driver API did not confirm an available NVIDIA device: $driverReport"}
    if($driverReport -notmatch '^CUDA_DRIVER_MISSING error=126\s*$'){throw "CUDA driver probe failed; refusing silent CPU fallback: $driverReport"}
    return 'cpu'
}
function Assert-CoreDlls([string]$folder,[string]$reference){
    foreach($name in @('llama.dll','ggml.dll','ggml-base.dll')){
        $verified=PlainFile (Join-Path $folder $name)
        if($reference){
            $installed=PlainFile (Join-Path $reference $name)
            if((Hash $installed) -cne (Hash $verified)){throw "Explicit reference $name differs from pinned b12129 asset; existing files preserved"}
        }
    }
}
# Reuse only exact upstream header bytes from previously staged native builds.
function Copy-VerifiedHeader([string]$folder,[string]$dest,[string]$expected){
    $leaf=[IO.Path]::GetFileName($dest)
    foreach($dir in Get-ChildItem -LiteralPath $folder -Directory -Filter 'native-b12129-*' | Sort-Object LastWriteTimeUtc -Descending){
        if($dir.Attributes -band [IO.FileAttributes]::ReparsePoint){continue}
        $src=Join-Path (Join-Path $dir.FullName 'include') $leaf
        if($src -ieq $dest -or !(Test-Path -LiteralPath $src -PathType Leaf)){continue}
        $item=Get-Item -LiteralPath $src
        if(($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $item.Length -gt 4194304 -or ($item.Directory.Attributes -band [IO.FileAttributes]::ReparsePoint)){continue}
        $id=& git -C $repo hash-object --no-filters -- $src
        if($LASTEXITCODE -eq 0 -and $id -ceq $expected){
            [IO.File]::Copy($src,$dest,$false)
            return $true
        }
    }
    return $false
}
# SM-04: explicitly local bootstrap must not inherit a previous cloud run.
# Exercise the child environment in SelfTest before extending runtime options.
function Set-LocalMigrationEnvironment {
    $env:BLACKCHPOK_MIGRATION_CLOUD_24_7='0'
    $env:BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE='0'
    $env:BLACKCHPOK_MIGRATION_ROUTES=$null
    $env:BLACKCHPOK_MIGRATION_CURL=$null
    $env:CARGO_NET_OFFLINE='true'
}
if($LocalOnly -and ($RoutesPath -or $CurlPath)){throw 'LocalOnly cannot use online routes or curl'}
if($SelfTest){
    if($LocalOnly){
        $env:BLACKCHPOK_MIGRATION_CLOUD_24_7='1'
        $env:BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE='1'
        $env:BLACKCHPOK_MIGRATION_ROUTES='fixture'
        $env:BLACKCHPOK_MIGRATION_CURL='fixture'
        Set-LocalMigrationEnvironment
        if($env:BLACKCHPOK_MIGRATION_CLOUD_24_7 -ne '0' -or $env:BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE -ne '0' -or
           $env:BLACKCHPOK_MIGRATION_ROUTES -or $env:BLACKCHPOK_MIGRATION_CURL -or $env:CARGO_NET_OFFLINE -ne 'true'){throw 'Local-only isolation regression'}
    }
    if($OpenIde -or $BuildAdapterOnly -or $Diagnostic){throw 'SelfTest must run alone'}
    Assert-ResumePythonChanges @()
    Assert-ResumePythonChanges @("A`ttools/blackchpok_check_agent_rules.py","A`ttools/blackchpok_test_agent_rules.py")
    foreach($change in @("M`ttools/blackchpok_check_agent_rules.py","D`tblackchpok_ide/main_window.py","A`tblackchpok_ide/new_module.py")){
        $rejected=$false
        try{Assert-ResumePythonChanges @($change)}catch{$rejected=$true}
        if(!$rejected){throw 'Resume source identity regression'}
    }
    if((Select-Backend Auto 'CUDA_DRIVER_OK version=13000 devices=1' $true) -ne 'cuda'){throw 'CUDA 13.0 regression'}
    if((Select-Backend Auto 'CUDA_DRIVER_OK version=12040 devices=1' $true) -ne 'cuda'){throw 'CUDA 12.4 regression'}
    if((Select-Backend Auto 'CUDA_DRIVER_MISSING error=126' $false) -ne 'cpu'){throw 'CPU regression'}
    if((Select-Backend Cpu 'CUDA_DRIVER_OK version=13000 devices=1' $true) -ne 'cpu'){throw 'Explicit CPU regression'}
    $rejected=$false
    try{$null=Select-Backend Auto 'CUDA_DRIVER_OK version=12030 devices=1' $true}catch{$rejected=$true}
    if(!$rejected){throw 'Unsupported CUDA accepted'}
    $rejected=$false
    try{$null=Select-Backend Cuda '' $true}catch{$rejected=$true}
    if(!$rejected){throw 'Unconfirmed CUDA accepted'}
    $rejected=$false
    try{$null=Select-Backend Auto 'CUDA_DRIVER_INIT_FAILED code=100' $false}catch{$rejected=$true}
    if(!$rejected){throw 'Driver failure silently fell back to CPU'}
    $temp=Join-Path ([IO.Path]::GetTempPath()) ('bc-bootstrap-test-'+[guid]::NewGuid().ToString('N'))
    try{
        $stage=Guard-Directory (Join-Path $temp 'stage')
        $legacy=Guard-Directory (Join-Path $temp 'legacy')
        $prior=Guard-Directory (Join-Path $temp 'native-b12129-test\include')
        $primary=Join-Path $stage 'Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf'
        $reserveModel=Join-Path $stage 'Qwen2.5-14B-Instruct-Q4_K_M.gguf'
        $unknownModel=Join-Path $stage 'qwen-other-14b-q4_k_m.gguf'
        foreach($file in @($primary,$reserveModel,$unknownModel)){[IO.File]::WriteAllText($file,'synthetic only')}
        if((Select-MigrationModel @(Get-Item -LiteralPath $reserveModel,$primary,$unknownModel)) -cne (PlainFile $primary)){throw 'Selected Coder model was not preferred'}
        if((Select-MigrationModel @(Get-Item -LiteralPath $unknownModel,$reserveModel)) -cne (PlainFile $reserveModel)){throw 'Selected reserve regression'}
        $duplicate=Join-Path $legacy 'Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf'
        [IO.File]::WriteAllText($duplicate,'synthetic only')
        $rejected=$false
        try{$null=Select-MigrationModel @(Get-Item -LiteralPath $primary,$duplicate,$reserveModel)}catch{$rejected=$true}
        if(!$rejected){throw 'Ambiguous selected model accepted'}
        $rejected=$false
        try{$null=Select-MigrationModel @(Get-Item -LiteralPath $unknownModel)}catch{$rejected=$true}
        if(!$rejected){throw 'Unrelated model silently selected'}
        $rejected=$false
        try{$null=Select-MigrationModel @()}catch{$rejected=$true}
        if(!$rejected){throw 'Missing models accepted'}
        $diagLog=Join-Path $stage 'diagnostic.log'
        $diagReport=Join-Path $legacy 'BlackChpok_Diagnostics.txt'
        [IO.File]::WriteAllText($diagLog,'first')
        Publish-DiagnosticReport $diagLog $diagReport 1 'fixture'
        [IO.File]::WriteAllText($diagLog,'second')
        Publish-DiagnosticReport $diagLog $diagReport 0 'fixture'
        $diagText=[IO.File]::ReadAllText($diagReport)
        if(!$diagText.Contains('process_exit=0') -or !$diagText.Contains('second') -or $diagText.Contains('first')){throw 'Diagnostic report replacement regression'}
        $inputHeader=Join-Path $prior 'test.h'
        $outHeader=Join-Path $stage 'test.h'
        [IO.File]::WriteAllText($inputHeader,'known')
        $hash=& git -C $repo hash-object --no-filters -- $inputHeader
        if(Copy-VerifiedHeader $temp $outHeader ('0'*40)){throw 'Unverified header accepted'}
        if(!(Copy-VerifiedHeader $temp $outHeader $hash) -or [IO.File]::ReadAllText($outHeader) -cne 'known'){throw 'Verified cache reuse failed'}
        foreach($name in @('llama.dll','ggml.dll','ggml-base.dll')){
            [IO.File]::WriteAllText((Join-Path $stage $name),$name)
            [IO.File]::WriteAllText((Join-Path $legacy $name),$name)
        }
        [IO.File]::WriteAllText((Join-Path $legacy 'ggml-vulkan.dll'),'old')
        [IO.File]::WriteAllText((Join-Path $legacy 'ggml-cuda.dll'),'old')
        Assert-CoreDlls $stage ''
        Assert-CoreDlls $stage $legacy
        [IO.File]::WriteAllText((Join-Path $legacy 'llama.dll'),'different')
        $rejected=$false
        try{Assert-CoreDlls $stage $legacy}catch{$rejected=$true}
        if(!$rejected){throw 'Mismatched explicit ABI reference accepted'}
        Assert-CoreDlls $stage ''
        if(Test-Path -LiteralPath (Join-Path $legacy 'version.txt')){throw 'Legacy marker was fabricated'}
        $stop=Join-Path $legacy 'STOP-MIGRATION'
        $cloud=Join-Path $legacy 'STOP-DISCOVERY'
        [IO.File]::WriteAllText($stop,("Operator requested stop."+[char]10))
        [IO.File]::WriteAllText($cloud,'foreign marker')
        $rejected=$false
        try{Resume-NativeMarkers $legacy $true}catch{$rejected=$true}
        if(!$rejected -or !(Test-Path -LiteralPath $stop)){throw 'Resume deleted marker before validation completed'}
        [IO.File]::WriteAllText($cloud,("Operator requested stop."+[char]10))
        Resume-NativeMarkers $legacy $true
        if((Test-Path -LiteralPath $stop) -or (Test-Path -LiteralPath $cloud)){throw 'Native marker resume regression'}
        $route=Join-Path $legacy 'approved-routes-1-10.tsv'
        [IO.File]::WriteAllText($route,'test')
        [IO.File]::WriteAllText((Join-Path $legacy 'approved-routes-unreviewed.tsv'),'ignore')
        if((Default-ReviewedRoutes $legacy) -cne (PlainFile $route)){throw 'Reviewed route restore regression'}
    }finally{if(Test-Path -LiteralPath $temp){Remove-Item -LiteralPath $temp -Recurse -Force}}
    Write-Host 'NATIVE_BOOTSTRAP_SELFTEST_OK (synthetic backend and core hash fixtures)'
    return
}
if(-not [Environment]::Is64BitOperatingSystem -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64'){throw 'Windows x64 PowerShell required'}
if($LocalOnly){Set-LocalMigrationEnvironment}
if($InterfaceTrial -and (!$Diagnostic -or $Resume -or $SelfTest)){throw 'InterfaceTrial requires Diagnostic without Resume or SelfTest'}
if($Diagnostic -and ($OpenIde -or $PrepareForIde -or $BuildAdapterOnly)){throw 'Diagnostic is a bounded console run only'}
if($BuildAdapterOnly -and ($OpenIde -or $ModelPath -or $Resume -or $RoutesPath -or $CurlPath -or $Backend -eq 'Auto')){throw 'BuildAdapterOnly requires explicit Cpu or Cuda and does not start IDE, model or Guardian'}
if($PrepareForIde){
    if($OpenIde -or $Resume -or $BuildAdapterOnly -or $PrepareForIde -le 0){throw 'Invalid preparation mode'}
    $owner=Get-Process -Id $PrepareForIde -ErrorAction Stop
    $allowed=@('blackchpok.exe','blackchpok_dx12.exe','blackchpok-menu.exe')
    $expected=Join-Path $repo ('rust\native_menu\target\release\'+[IO.Path]::GetFileName($owner.Path))
    if(([IO.Path]::GetFileName($owner.Path) -cnotin $allowed) -or ($owner.Path -ine (PlainFile $expected))){throw 'Unexpected IDE process'}
}
if(!$BuildAdapterOnly -and @(Get-Process -Name 'llama-server','blackchpok','blackchpok_dx12','blackchpok-menu','blackchpok-migration' -ErrorAction SilentlyContinue|Where-Object {$_.Id -ne $PrepareForIde}).Count){throw 'Close IDE and existing model/migration processes first; no processes were killed'}
$roots=@()
if($env:BLACKCHPOK_HOME){$roots+=$env:BLACKCHPOK_HOME}
$roots+=@(Join-Path $env:APPDATA 'BlackChpokIDE'),(Join-Path $repo 'userdata'),$repo
# Explicit RuntimeDir is an optional strict reference check, never a DLL source.
if($RuntimeDir){$RuntimeDir=(Resolve-Path -LiteralPath $RuntimeDir).Path}
    # Use installed MSVC tooling, never an automatic SDK/compiler download.
    $vswhere=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if(!(Test-Path -LiteralPath $vswhere)){throw 'MSVC vswhere missing; Visual Studio C++ Build Tools required'}
    $vs=@(& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
    Check-NativeExit 'Locate MSVC'
    if($vs.Count -ne 1){throw 'No installed x64 MSVC C++ toolchain'}
    $dev=PlainFile (Join-Path $vs[0] 'Common7\Tools\VsDevCmd.bat')
if(!$BuildAdapterOnly){
if(!$ModelPath){
    $models=@($roots|ForEach-Object {Join-Path $_ 'models'}|Where-Object {Test-Path -LiteralPath $_ -PathType Container}|ForEach-Object {
        Get-ChildItem -LiteralPath $_ -File -Filter '*.gguf' -ErrorAction Stop
    }|Where-Object {$_.Name -match '(?i)qwen.*14b.*q4_k_m' -and $_.Name -notmatch '(?i)mmproj|embed'}|Sort-Object FullName -Unique)
    $ModelPath=Select-MigrationModel $models
}
$ModelPath=PlainFile $ModelPath
if([IO.Path]::GetExtension($ModelPath) -ine '.gguf'){throw 'GGUF model required'}
# Reuse exactly the previously owner-approved registry values. No new approval.
$names=@('DOCKER','IMAGE','APPROVED','RUST')
$present=@($names|Where-Object {[Environment]::GetEnvironmentVariable("BLACKCHPOK_GUARDIAN_$_",'Process')})
if($present.Count -eq 0){
    $reg=Get-ItemProperty -LiteralPath 'HKCU:\Software\BlackChpokIDE\RustMigration'
    foreach($n in $names){
        $v=$reg.PSObject.Properties[$n].Value
        if($v -isnot [string]){throw "Invalid existing Guardian value $n"}
        [Environment]::SetEnvironmentVariable("BLACKCHPOK_GUARDIAN_$n",$v,'Process')
    }
}elseif($present.Count -ne 4){throw 'Incomplete Guardian environment; use a clean PowerShell session'}
if($env:BLACKCHPOK_GUARDIAN_APPROVED -ne '1' -or $env:BLACKCHPOK_GUARDIAN_RUST -ne '1' -or $env:BLACKCHPOK_GUARDIAN_IMAGE -cnotmatch '^sha256:[0-9a-f]{64}$' -or ![IO.Path]::IsPathRooted($env:BLACKCHPOK_GUARDIAN_DOCKER)){throw 'Existing pinned Guardian approval required'}
$null=PlainFile $env:BLACKCHPOK_GUARDIAN_DOCKER
& $env:BLACKCHPOK_GUARDIAN_DOCKER image inspect $env:BLACKCHPOK_GUARDIAN_IMAGE --format '{{.Id}}'
Check-NativeExit 'Approved Guardian image lookup'
# Reuse the Python-reference optional Cargo pin only for the approved image.
$cargoProfile=$env:BLACKCHPOK_GUARDIAN_CARGO_PROFILE
if(!$cargoProfile){
    $saved=Get-ItemProperty -LiteralPath 'HKCU:\Software\BlackChpokIDE\RustMigration' -ErrorAction SilentlyContinue
    if($saved){
        $imageProperty=$saved.PSObject.Properties['IMAGE']
        $approvalProperty=$saved.PSObject.Properties['APPROVED']
        $rustProperty=$saved.PSObject.Properties['RUST']
        $cargoProperty=$saved.PSObject.Properties['CARGO_PROFILE']
        if($imageProperty -and $approvalProperty -and $rustProperty -and $cargoProperty -and $imageProperty.Value -ceq $env:BLACKCHPOK_GUARDIAN_IMAGE -and $approvalProperty.Value -eq '1' -and $rustProperty.Value -eq '1' -and $cargoProperty.Value -is [string]){
            $cargoProfile=$cargoProperty.Value
        }
    }
}
if($cargoProfile -cmatch '^[0-9a-f]{64}$'){
    $env:BLACKCHPOK_GUARDIAN_CARGO_PROFILE=$cargoProfile
    Write-Host 'Approved offline dependency profile configured'
}else{
    Remove-Item Env:BLACKCHPOK_GUARDIAN_CARGO_PROFILE -ErrorAction SilentlyContinue
    Write-Host 'Offline dependency profile unavailable; ordinary metadata checks remain active'
}
}
$base=Guard-Directory (Join-Path $env:LOCALAPPDATA 'BlackChpokMigration')
if(!$BuildAdapterOnly -and $env:BLACKCHPOK_MIGRATION_PROFILE){$profile=Guard-Directory $env:BLACKCHPOK_MIGRATION_PROFILE}else{$profile=$base}
$lock=[IO.File]::Open((Join-Path $base 'native-bootstrap.lock'),[IO.FileMode]::OpenOrCreate,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)
try{
    if(!$BuildAdapterOnly){
        Resume-NativeMarkers $profile ([bool]$Resume)
        if(!$LocalOnly){
            if($RoutesPath){$env:BLACKCHPOK_MIGRATION_ROUTES=PlainFile (Resolve-Path -LiteralPath $RoutesPath).Path}
            elseif(!$env:BLACKCHPOK_MIGRATION_ROUTES){
                # Only the conventional operator-created manifest; no automatic
                # admission from Python discovery caches or third-party docs.
                $existing=Default-ReviewedRoutes $profile
                if($existing){$env:BLACKCHPOK_MIGRATION_ROUTES=$existing}
            }
            if($CurlPath){$env:BLACKCHPOK_MIGRATION_CURL=PlainFile (Resolve-Path -LiteralPath $CurlPath).Path}
            elseif(!$env:BLACKCHPOK_MIGRATION_CURL){
                $systemCurl=Join-Path $env:SystemRoot 'System32\curl.exe'
                if(Test-Path -LiteralPath $systemCurl -PathType Leaf){$env:BLACKCHPOK_MIGRATION_CURL=PlainFile $systemCurl}
            }
            if($OpenIde -and !$env:BLACKCHPOK_MIGRATION_ROUTES){Write-Host 'No reviewed cloud routes yet; native local migration and public directory discovery can start independently.'}
        }
    }
    $cache=Guard-Directory (Join-Path $base 'native-b12129-cache')
    $stage=Guard-Directory (Join-Path $base ('native-b12129-'+[guid]::NewGuid().ToString('N')))
    $include=Guard-Directory (Join-Path $stage 'include')
    $build=Guard-Directory (Join-Path $stage 'build')
    # Only execute the trusted installed developer environment; import its variables locally.
    $envCmd=Join-Path $build 'msvc-env.cmd'
    @('@echo off',('call "'+$dev+'" -arch=x64 -host_arch=x64 >nul'),'if errorlevel 1 exit /b 1','set')|Set-Content -LiteralPath $envCmd -Encoding ASCII
    $rows=& $env:ComSpec /d /c $envCmd
    Check-NativeExit 'MSVC environment'
    foreach($row in $rows){
        if($row -match '^([A-Za-z_][A-Za-z0-9_()]*)=(.*)$'){[Environment]::SetEnvironmentVariable($Matches[1],$Matches[2],'Process')}
    }
    $cl=(Get-Command cl.exe -CommandType Application).Source
    $lib=(Get-Command lib.exe -CommandType Application).Source
    $dumpbin=(Get-Command dumpbin.exe -CommandType Application).Source
    $source=Join-Path $repo 'rust\native_engine_bridge.c'
    # Compile the trusted driver probe before any runtime download.
    $driverProbe=Join-Path $build 'cuda-driver-probe.exe'
    Push-Location -LiteralPath $build
    try{
        & $cl /nologo /std:c11 /MD /O2 /DBC_CUDA_DRIVER_PROBE=1 $source "/Fe:$driverProbe"
        Check-NativeExit 'CUDA driver probe build'
    }finally{Pop-Location}
    $driverProbe=PlainFile $driverProbe
    if($BuildAdapterOnly){
        $selectedBackend=$Backend.ToLowerInvariant()
        Write-Host "CI build-only $selectedBackend; no GPU or model acceptance"
    }elseif($Backend -eq 'Cpu'){$selectedBackend='cpu'}
    else{
        $driverReport=(& $driverProbe | Out-String).Trim()
        $probeExit=$LASTEXITCODE
        if($probeExit -ne 0 -and $driverReport -match '^CUDA_DRIVER_OK'){throw 'Inconsistent CUDA driver probe result'}
        if($probeExit -eq 0 -and $driverReport -notmatch '^CUDA_DRIVER_OK'){throw 'Inconsistent CUDA driver probe result'}
        $nvidiaPresent=$true
        if($Backend -eq 'Auto' -and $driverReport -match '^CUDA_DRIVER_MISSING error=126$'){
            try{$nvidiaPresent=@(Get-CimInstance Win32_VideoController -ErrorAction Stop|Where-Object {$_.PNPDeviceID -match 'VEN_10DE'}).Count -gt 0}catch{throw 'GPU inventory unavailable; explicitly select -Backend Cpu if intended'}
        }
        Write-Host $driverReport
        $selectedBackend=Select-Backend $Backend $driverReport $nvidiaPresent
    }
    Write-Host "Selected isolated pinned runtime: b12129 / $selectedBackend (no legacy DLL loading)"
    $backend=$selectedBackend
    $assets=@()
    switch($backend){
        'cuda' {
            $assets+=@{name='llama-b12129-bin-win-cuda-12.4-x64.zip';sha='c3e157e6262f077771c13081180fd5b9e258603ceaae2477fc15a67918614cac'}
            $assets+=@{name='cudart-llama-bin-win-cuda-12.4-x64.zip';sha='8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6'}
        }
        'cpu' {$assets+=@{name='llama-b12129-bin-win-cpu-x64.zip';sha='dc0a41cba90e986652d18c41675c01d316d2df1232138421172be129cac416b5'}}
        default {throw "Backend '$backend' is not in this reviewed Windows bootstrap"}
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    foreach($asset in $assets){
        $zip=Join-Path $cache $asset.name
        if(!(Test-Path -LiteralPath $zip)){
            if($LocalOnly){throw "LocalOnly requires cached pinned archive $($asset.name)"}
            Write-Host "Retrieving pinned runtime archive $($asset.name)"
            $part=$zip+'.'+[guid]::NewGuid().ToString('N')+'.part'
            Invoke-WebRequest -UseBasicParsing -Uri ('https://github.com/ggml-org/llama.cpp/releases/download/b12129/'+$asset.name) -OutFile $part
            if((Hash $part) -cne $asset.sha){throw 'Official runtime archive hash mismatch'}
            Move-Item -LiteralPath $part -Destination $zip
        }
        $zip=PlainFile $zip
        if((Hash $zip) -cne $asset.sha){throw 'Cached archive hash mismatch; inspect cache'}
        $archive=[IO.Compression.ZipFile]::OpenRead($zip)
        try{
            foreach($entry in $archive.Entries){
                $name=$entry.Name
                if($name -notmatch '(?i)\.dll$'){continue}
                if($name -notmatch '^[A-Za-z0-9_.-]+\.dll$'){throw 'Unexpected DLL name'}
                $dest=Join-Path $stage $name
                if(Test-Path -LiteralPath $dest){throw "Duplicate runtime DLL: $name"}
                # Only extract into our fresh directory; never extract archive paths or executables.
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$dest,$false)
            }
        }finally{$archive.Dispose()}
    }
    Assert-CoreDlls $stage $RuntimeDir
    Write-Host "Verified pinned b12129 archives and staged core DLLs ($backend)"
    # Header blobs are pinned to the exact reviewed source commit, not a moving master.
    $upstream='3259ab6e5dd86fad1931962d784702cb53c7877b'
    $headers=[ordered]@{
        'include/llama.h'='3877b69e2d1e8559e4614ba61a7dcc0e4dc2343e'
        'ggml/include/ggml.h'='3ed4181408fbc6d409a470e1a8ee9b4db379daea'
        'ggml/include/ggml-cpu.h'='dc6453c6eaa16667f720f987659ad42d03a403a2'
        'ggml/include/ggml-backend.h'='afb86338aac80da7c663b23bb5faf585f61a46b8'
        'ggml/include/ggml-alloc.h'='81cce2e2a60778f5fe6d923a74b38f7fa47d7dcc'
        'ggml/include/ggml-opt.h'='1c2ed79b77420e74fd3b81b83367109164380853'
        'ggml/include/gguf.h'='b3a1e1230a06110a0a5f04469d849ac2000b467c'
    }
    foreach($h in $headers.Keys){
        $dest=Join-Path $include ([IO.Path]::GetFileName($h))
        if(!(Copy-VerifiedHeader $base $dest $headers[$h])){
            if($LocalOnly){throw "LocalOnly requires cached verified header $h"}
            Invoke-WebRequest -UseBasicParsing -TimeoutSec 60 -Uri ("https://raw.githubusercontent.com/ggml-org/llama.cpp/$upstream/$h") -OutFile $dest
        }
        $blob=(& git -C $repo hash-object --no-filters -- $dest).Trim()
        Check-NativeExit 'Header blob hash'
        if($blob -cne $headers[$h]){throw "Header integrity mismatch: $h"}
    }
    $symbols=@([regex]::Matches((Get-Content -LiteralPath $source -Raw),'\b(?:llama|ggml)_\w+(?=\s*\()')|ForEach-Object {$_.Value}|Sort-Object -Unique)
    $byDll=@{}
    foreach($dll in @(Get-ChildItem -LiteralPath $stage -File -Filter '*.dll'|Where-Object {$_.Name -match '^(llama|ggml)([-_.].*)?\.dll$'})){
        $exports=& $dumpbin /nologo /exports $dll.FullName
        Check-NativeExit "Inspect $($dll.Name) exports"
        $found=@($exports|ForEach-Object {if($_ -match '^\s+\d+\s+[A-Fa-f0-9]+\s+[A-Fa-f0-9]+\s+(\w+)(?:\s|$)'){$Matches[1]}}|Where-Object {$symbols -ccontains $_}|Sort-Object -Unique)
        if($found.Count){$byDll[$dll.Name]=$found}
    }
    $imports=@()
    foreach($sym in $symbols){
        $owners=@($byDll.Keys|Where-Object {$byDll[$_] -ccontains $sym})
        if($owners.Count -ne 1){throw "Missing or ambiguous native export: $sym"}
    }
    foreach($name in $byDll.Keys){
        $def=Join-Path $build ($name+'.def')
        $out=Join-Path $build ($name+'.lib')
        @("LIBRARY $name",'EXPORTS')+$byDll[$name]|Set-Content -LiteralPath $def -Encoding ASCII
        & $lib /nologo /machine:x64 "/def:$def" "/out:$out"
        Check-NativeExit 'Generate import library'
        $imports+=$out
    }
    $bridge=Join-Path $stage 'blackchpok_native_bridge.dll'
    Write-Host 'Compiling direct Rust engine ABI V4 adapter against exact pinned release headers'
    Push-Location -LiteralPath $build
    try{
        & $cl /nologo /std:c11 /LD /MD /O2 /DGGML_SHARED /DLLAMA_SHARED /DBC_ENABLE_CPU_MOE=1 "/I$include" $source /link "/OUT:$bridge" @imports
        Check-NativeExit 'Native adapter compilation'
    }finally{Pop-Location}
    $bridge=PlainFile $bridge
    Write-Host "NATIVE_ADAPTER_BUILD_OK sha256=$(Hash $bridge) backend=$backend"
    if($BuildAdapterOnly){return}
    # Explicit owner invocation + verified source/archives + successful native header compilation.
    # Approval applies to this fresh adapter only. It is never persisted in registry or settings.
    $env:BLACKCHPOK_NATIVE_BRIDGE=$bridge
    $env:BLACKCHPOK_NATIVE_BRIDGE_SHA256=Hash $bridge
    $env:BLACKCHPOK_NATIVE_ABI_APPROVED='1'
    $env:BLACKCHPOK_NATIVE_MODEL=$ModelPath
    $env:BLACKCHPOK_MIGRATION_PROFILE=$profile
    $env:BLACKCHPOK_MIGRATION_REVISION=(& git -C $repo rev-parse HEAD).Trim()
    Check-NativeExit 'Pin project revision'
    if($ResumeRevision){
        if($Diagnostic -or $InterfaceTrial -or $ResumeRevision -cnotmatch '^[0-9a-f]{40}$'){throw 'Invalid resume revision'}
        & git -C $repo merge-base --is-ancestor $ResumeRevision $env:BLACKCHPOK_MIGRATION_REVISION
        Check-NativeExit 'Resume revision ancestry'
        $changes=@(& git -C $repo diff --name-status --no-renames $ResumeRevision $env:BLACKCHPOK_MIGRATION_REVISION -- '*.py')
        Check-NativeExit 'Resume Python source identity'
        Assert-ResumePythonChanges $changes
        $existing=Join-Path $profile ('native-drafts-'+$ResumeRevision)
        if(!(Test-Path -LiteralPath $existing -PathType Container)){throw 'Resume draft namespace missing'}
        $null=Guard-Directory $existing
        $env:BLACKCHPOK_MIGRATION_REVISION=$ResumeRevision
        Write-Host "RESUME_PINNED_SOURCE $ResumeRevision"
    }
    if(!$env:BLACKCHPOK_MIGRATION_REFRESH_SECONDS){$env:BLACKCHPOK_MIGRATION_REFRESH_SECONDS='60'}
    if(!$env:BLACKCHPOK_NATIVE_GPU_LAYERS){if($backend -eq 'cuda'){$env:BLACKCHPOK_NATIVE_GPU_LAYERS='auto'}else{$env:BLACKCHPOK_NATIVE_GPU_LAYERS='0'}}
    if($backend -eq 'cuda'){$env:BLACKCHPOK_NATIVE_REQUIRE_GPU='1'}else{$env:BLACKCHPOK_NATIVE_REQUIRE_GPU='0'}
    # Resolve dependencies from the verified staged DLL directory, not the old installation.
    $env:PATH="$stage;$env:PATH"
    Write-Host "Native runtime: native://blackchpok; profile: $profile"
    if($PrepareForIde){
        # Private pipe to the requesting native IDE only. No keys, commands or general environment export.
        if($owner.HasExited){throw 'IDE closed'}
        $null=PlainFile (Join-Path $repo 'target\release\blackchpok-migration.exe')
        $fields=@($profile,$env:BLACKCHPOK_MIGRATION_REVISION,$ModelPath,$bridge,$env:BLACKCHPOK_NATIVE_BRIDGE_SHA256,
            $env:BLACKCHPOK_NATIVE_GPU_LAYERS,$env:BLACKCHPOK_NATIVE_REQUIRE_GPU,$env:BLACKCHPOK_GUARDIAN_DOCKER,
            $env:BLACKCHPOK_GUARDIAN_IMAGE,$env:BLACKCHPOK_MIGRATION_CURL,$env:BLACKCHPOK_MIGRATION_ROUTES,$env:BLACKCHPOK_MIGRATION_REFRESH_SECONDS)
        [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
        if($env:BLACKCHPOK_GUARDIAN_CARGO_PROFILE){
            [Console]::WriteLine("BC_NATIVE_READY_2`t"+($fields -join "`t")+"`t"+$env:BLACKCHPOK_GUARDIAN_CARGO_PROFILE+"`tEND")
        }else{
            [Console]::WriteLine("BC_NATIVE_READY_1`t"+($fields -join "`t")+"`tEND")
        }
        return
    }
    if($InterfaceTrial){
        # Keep the bootstrap lock and approved runtime. Never enter the recurring queue.
        $verified=0
        & cargo test --manifest-path (Join-Path $repo 'Cargo.toml') --locked --offline --lib native_migration_compiler::tests::live_agent_interface -- --exact --ignored --nocapture | ForEach-Object {
            if($_ -cmatch '^INTERFACE_GUARDIAN standalone=.+ linked=Compiled codes=\[\] accepted=0$'){$verified++}
            Write-Host $_
        }
        Check-NativeExit 'Local agent interface diagnostic'
        if($verified -ne 2){throw 'Expected both retention and budget Guardian receipts'}
        return
    }
    & cargo build --release --locked --offline --bin blackchpok-migration
    Check-NativeExit 'Rust Supervisor build'
    if($OpenIde){
        if(!$env:BLACKCHPOK_MIGRATION_CLOUD_24_7){$env:BLACKCHPOK_MIGRATION_CLOUD_24_7='1'}
        if(!$env:BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE){$env:BLACKCHPOK_MIGRATION_ONLINE_KNOWLEDGE='1'}
        $env:BLACKCHPOK_MIGRATION_OPEN_PANEL='1'
        $env:BLACKCHPOK_MIGRATION_BINARY=Join-Path $repo 'target\release\blackchpok-migration.exe'
        & (Join-Path $repo 'tools/run_rust_migration.cmd') --native
        Check-NativeExit 'Native IDE'
    }else{
        Write-Host 'Starting direct native migration; real generation preflight runs before the queue'
        if($env:BLACKCHPOK_MIGRATION_ROUTES){Write-Host 'For approved concurrent cloud lane use -OpenIde; this console launch is local only'}
        $exe=Join-Path $repo 'target\release\blackchpok-migration.exe'
        $log=Join-Path $profile ('native-console-'+[DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss')+'-'+[guid]::NewGuid().ToString('N')+'.log')
        $mode=if($Diagnostic){'--pipeline-native-trial'}else{'--pipeline-native-watch'}
        $exitCode=1
        # Preserve live output and a local log; native stderr is ordinary diagnostic text.
        $previousPreference=$ErrorActionPreference
        try{
            $ErrorActionPreference='Continue'
            & $exe $mode $repo $env:BLACKCHPOK_MIGRATION_REVISION $profile 'native://blackchpok' $ModelPath 4096 1 2>&1 | Tee-Object -FilePath $log
            $exitCode=$LASTEXITCODE
            Check-NativeExit 'Native migration'
        }finally{
            $ErrorActionPreference=$previousPreference
            if($Diagnostic -and (Test-Path -LiteralPath $log -PathType Leaf)){
                $desktop=[Environment]::GetFolderPath([Environment+SpecialFolder]::DesktopDirectory)
                if(!$desktop){throw 'Owner Desktop unavailable; internal diagnostic log retained'}
                $report=Join-Path $desktop 'BlackChpok_Diagnostics.txt'
                Publish-DiagnosticReport $log $report $exitCode $env:BLACKCHPOK_MIGRATION_REVISION
                Write-Host "Diagnostic report: $report"
            }
        }
    }
}finally{$lock.Dispose()}
