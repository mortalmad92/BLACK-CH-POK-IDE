# Windows x64 owner-operated native Rust migration bootstrap.
# No Python, llama-server, implicit HTTP fallback, new Guardian approval or model download.
[CmdletBinding()]
param([string]$ModelPath,[string]$RuntimeDir,[switch]$OpenIde)
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
Set-StrictMode -Version Latest
$repo=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $repo
function Check-NativeExit([string]$step){if($LASTEXITCODE -ne 0){throw "$step failed (exit $LASTEXITCODE)"}}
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
if(-not [Environment]::Is64BitOperatingSystem -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64'){throw 'Windows x64 PowerShell required'}
if(@(Get-Process -Name 'llama-server','blackchpok-menu','blackchpok-migration' -ErrorAction SilentlyContinue).Count){throw 'Close IDE and existing model/migration processes first; no processes were killed'}
$roots=@()
if($env:BLACKCHPOK_HOME){$roots+=$env:BLACKCHPOK_HOME}
$roots+=@(Join-Path $env:APPDATA 'BlackChpokIDE'),(Join-Path $repo 'userdata'),$repo
function Read-RuntimeMarker([string]$folder,[string]$name){
    $p=Join-Path $folder $name
    if(!(Test-Path -LiteralPath $p)){return ''}
    $p=PlainFile $p
    ([string](Get-Content -LiteralPath $p -Raw)).Trim()
}
function Get-RuntimeEvidence([string]$folder){
    # Portable/manual installs need not contain the installer's marker files.
    # A marker is advisory; the pinned archive and installed core DLL hashes
    # are mandatory later, even for a marked runtime.
    $tag=Read-RuntimeMarker $folder 'version.txt'
    if($tag -and $tag -cne 'b12129'){throw "Installed runtime is $tag; this reviewed adapter bootstrap is pinned to b12129. Do not mix headers."}
    $backend=(Read-RuntimeMarker $folder 'backend.txt').ToLowerInvariant()
    $dlls=@(Get-ChildItem -LiteralPath $folder -File -Filter '*.dll' | ForEach-Object {$_.Name})
    $cuda=@($dlls|Where-Object {$_ -match '^ggml-cuda(?:[-_.].*)?\.dll$|^cudart64_|^cublas(?:Lt)?64_'}).Count -gt 0
    $other=@($dlls|Where-Object {$_ -match '^ggml-(vulkan|hip|rocm|sycl|opencl|kompute|musa|rpc|webgpu|metal)(?:[-_.].*)?\.dll$'}).Count -gt 0
    if(!$backend){
        if($other){throw "Unmarked runtime has an unsupported or mixed backend: $folder"}
        if($cuda){$backend='cuda'}
        elseif(@($dlls|Where-Object {$_ -match '^ggml-cpu(?:[-_.].*)?\.dll$'}).Count){$backend='cpu'}
        else{throw "Cannot identify backend of unmarked runtime: $folder"}
        Write-Host "Missing backend.txt; inferred candidate backend from DLL names: $backend (not yet verified)"
    }
    if($backend -notin @('cpu','cuda') -or ($backend -eq 'cpu' -and $cuda)){throw "Unsupported or inconsistent runtime backend '$backend': $folder"}
    $major=0
    if($backend -eq 'cuda'){
        $has12=@($dlls|Where-Object {$_ -match '^(cudart64_|cublas(?:Lt)?64_)12\.dll$'}).Count -gt 0
        $has13=@($dlls|Where-Object {$_ -match '^(cudart64_|cublas(?:Lt)?64_)13\.dll$'}).Count -gt 0
        if($has12 -eq $has13){throw "Cannot identify exact installed CUDA runtime (12 vs 13) in $folder; refusing guessed ABI bundle"}
        if($has12){$major=12}else{$major=13}
    }
    if(!$tag){Write-Host 'Missing version.txt; verifying actual core DLLs against pinned b12129 archive; no marker will be created'}
    [pscustomobject]@{Backend=$backend;CudaMajor=$major}
}
if(!$RuntimeDir){
    $candidates=@($roots|ForEach-Object {Join-Path $_ 'runtime'}|Where-Object {Test-Path -LiteralPath (Join-Path $_ 'llama.dll') -PathType Leaf}|Select-Object -First 1)
    if($candidates.Count){$RuntimeDir=$candidates[0]}
}
if(!$RuntimeDir){throw 'Existing native llama.dll runtime not found; supply -RuntimeDir'}
$RuntimeDir=(Resolve-Path -LiteralPath $RuntimeDir).Path
foreach($name in @('llama.dll','ggml.dll','ggml-base.dll')){$null=PlainFile (Join-Path $RuntimeDir $name)}
Write-Host "Selected existing native runtime: $RuntimeDir"
$evidence=Get-RuntimeEvidence $RuntimeDir
if(!$ModelPath){
    $models=@($roots|ForEach-Object {Join-Path $_ 'models'}|Where-Object {Test-Path -LiteralPath $_ -PathType Container}|ForEach-Object {
        Get-ChildItem -LiteralPath $_ -File -Filter '*.gguf' -ErrorAction Stop
    }|Where-Object {$_.Name -match '(?i)qwen.*14b.*q4_k_m' -and $_.Name -notmatch '(?i)mmproj|embed'}|Sort-Object FullName -Unique)
    $instruct=@($models|Where-Object {$_.Name -notmatch '(?i)coder'})
    if($instruct.Count -eq 1){$ModelPath=$instruct[0].FullName}
    elseif($models.Count -eq 1){$ModelPath=$models[0].FullName}
    else{throw 'Select one existing model using -ModelPath (absolute GGUF path)'}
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
$base=Guard-Directory (Join-Path $env:LOCALAPPDATA 'BlackChpokMigration')
if($env:BLACKCHPOK_MIGRATION_PROFILE){$profile=Guard-Directory $env:BLACKCHPOK_MIGRATION_PROFILE}else{$profile=$base}
if(Test-Path -LiteralPath (Join-Path $profile 'STOP-MIGRATION')){throw 'STOP-MIGRATION present; inspect previous run before removing it'}
$lock=[IO.File]::Open((Join-Path $base 'native-bootstrap.lock'),[IO.FileMode]::OpenOrCreate,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)
try{
    $backend=$evidence.Backend
    $assets=@()
    switch($backend){
        'cuda' {
            if($evidence.CudaMajor -eq 12){
                $assets+=@{name='llama-b12129-bin-win-cuda-12.4-x64.zip';sha='c3e157e6262f077771c13081180fd5b9e258603ceaae2477fc15a67918614cac'}
                $assets+=@{name='cudart-llama-bin-win-cuda-12.4-x64.zip';sha='8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6'}
            }else{
                $assets+=@{name='llama-b12129-bin-win-cuda-13.4-x64.zip';sha='1776834cc9346af5990274497328cdde52e459cedb8421378d825c849fc471c6'}
                $assets+=@{name='cudart-llama-bin-win-cuda-13.4-x64.zip';sha='738f8c251ac22b70c3ae6f83a10cf222725df0395246a2cf58f32bdb85fbe668'}
            }
        }
        'cpu' {$assets+=@{name='llama-b12129-bin-win-cpu-x64.zip';sha='dc0a41cba90e986652d18c41675c01d316d2df1232138421172be129cac416b5'}}
        default {throw "Backend '$backend' is not in this reviewed Windows bootstrap"}
    }
    $cache=Guard-Directory (Join-Path $base 'native-b12129-cache')
    $stage=Guard-Directory (Join-Path $base ('native-b12129-'+[guid]::NewGuid().ToString('N')))
    $include=Guard-Directory (Join-Path $stage 'include')
    $build=Guard-Directory (Join-Path $stage 'build')
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    foreach($asset in $assets){
        $zip=Join-Path $cache $asset.name
        if(!(Test-Path -LiteralPath $zip)){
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
    foreach($name in @('llama.dll','ggml.dll','ggml-base.dll')){
        $installed=PlainFile (Join-Path $RuntimeDir $name)
        $verified=PlainFile (Join-Path $stage $name)
        if((Hash $installed) -cne (Hash $verified)){throw "Installed $name differs from pinned official b12129 asset (runtime: $RuntimeDir); existing files preserved"}
    }
    Write-Host "Verified installed core DLL SHA-256 against b12129 ($backend); using only verified staged runtime DLLs"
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
        Invoke-WebRequest -UseBasicParsing -Uri ("https://raw.githubusercontent.com/ggml-org/llama.cpp/$upstream/$h") -OutFile $dest
        $blob=(& git -C $repo hash-object --no-filters -- $dest).Trim()
        Check-NativeExit 'Header blob hash'
        if($blob -cne $headers[$h]){throw "Header integrity mismatch: $h"}
    }
    # Use installed MSVC tooling, never an automatic SDK/compiler download.
    $vswhere=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if(!(Test-Path -LiteralPath $vswhere)){throw 'MSVC vswhere missing; Visual Studio C++ Build Tools required'}
    $vs=@(& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
    Check-NativeExit 'Locate MSVC'
    if($vs.Count -ne 1){throw 'No installed x64 MSVC C++ toolchain'}
    $dev=PlainFile (Join-Path $vs[0] 'Common7\Tools\VsDevCmd.bat')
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
    Write-Host 'Compiling direct Rust engine ABI V4 adapter against exact installed release headers'
    Push-Location -LiteralPath $build
    try{
        & $cl /nologo /std:c11 /LD /MD /O2 /DGGML_SHARED /DLLAMA_SHARED /DBC_ENABLE_CPU_MOE=1 "/I$include" $source /link "/OUT:$bridge" @imports
        Check-NativeExit 'Native adapter compilation'
    }finally{Pop-Location}
    $bridge=PlainFile $bridge
    # Explicit owner invocation + verified source/archives + successful native header compilation.
    # Approval applies to this fresh adapter only. It is never persisted in registry or settings.
    $env:BLACKCHPOK_NATIVE_BRIDGE=$bridge
    $env:BLACKCHPOK_NATIVE_BRIDGE_SHA256=Hash $bridge
    $env:BLACKCHPOK_NATIVE_ABI_APPROVED='1'
    $env:BLACKCHPOK_NATIVE_MODEL=$ModelPath
    $env:BLACKCHPOK_MIGRATION_PROFILE=$profile
    $env:BLACKCHPOK_MIGRATION_REVISION=(& git -C $repo rev-parse HEAD).Trim()
    Check-NativeExit 'Pin project revision'
    if(!$env:BLACKCHPOK_MIGRATION_REFRESH_SECONDS){$env:BLACKCHPOK_MIGRATION_REFRESH_SECONDS='60'}
    if($backend -eq 'cuda' -and !$env:BLACKCHPOK_NATIVE_GPU_LAYERS){$env:BLACKCHPOK_NATIVE_GPU_LAYERS='auto'}
    # Resolve dependencies from the verified staged DLL directory, not the old installation.
    $env:PATH="$stage;$env:PATH"
    Write-Host "Native runtime: native://blackchpok; profile: $profile"
    & cargo build --release --locked --offline --bin blackchpok-migration
    Check-NativeExit 'Rust Supervisor build'
    if($OpenIde){
        $env:BLACKCHPOK_MIGRATION_CLOUD_24_7='1'
        & (Join-Path $repo 'run_rust_migration.bat') --native
        Check-NativeExit 'Native IDE'
    }else{
        Write-Host 'Starting direct native migration; real generation preflight runs before the queue'
        if($env:BLACKCHPOK_MIGRATION_ROUTES){Write-Host 'For approved concurrent cloud lane use -OpenIde; this console launch is local only'}
        $exe=Join-Path $repo 'target\release\blackchpok-migration.exe'
        $log=Join-Path $profile ('native-console-'+[DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss')+'.log')
        # Preserve live output and a local log; native stderr is ordinary diagnostic text.
        $previousPreference=$ErrorActionPreference
        try{
            $ErrorActionPreference='Continue'
            & $exe --pipeline-native-watch $repo $env:BLACKCHPOK_MIGRATION_REVISION $profile 'native://blackchpok' $ModelPath 4096 1 2>&1 | Tee-Object -FilePath $log
            Check-NativeExit 'Native migration'
        }finally{$ErrorActionPreference=$previousPreference}
    }
}finally{$lock.Dispose()}
