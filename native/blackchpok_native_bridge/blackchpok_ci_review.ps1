# First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-BRIDGE; STATE=REVIEW_CANDIDATE
# PURPOSE: isolated public CI build, static checks and synthetic regression only.
# HANDOFF: docs/blackchpok_handoff.md
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ARCH -ne 'X64') { throw 'Requires isolated Windows x64 CI' }
$root = Join-Path $env:RUNNER_TEMP 'blackchpok_v5_review'
$evidence = Join-Path $env:RUNNER_TEMP 'blackchpok_v5_evidence'
if ((Test-Path $root) -or (Test-Path $evidence)) { throw 'Review paths already exist' }
New-Item -ItemType Directory -Path $root,$evidence | Out-Null
$source = Join-Path $root 'llama'
$build = Join-Path $root 'llama-build'
$bridgeBuild = Join-Path $root 'bridge-build'
$upstream = '3259ab6e5dd86fad1931962d784702cb53c7877b'
$bridge = Join-Path $env:GITHUB_WORKSPACE 'native/blackchpok_native_bridge'
if ((git -C $env:GITHUB_WORKSPACE rev-parse HEAD) -ne $env:GITHUB_SHA) { throw 'Wrong BlackChpok revision' }
git init $source
git -C $source config core.autocrlf false
git -C $source remote add origin 'https://github.com/ggml-org/llama.cpp.git'
git -C $source fetch --no-tags --depth=1 origin $upstream
git -C $source checkout --detach FETCH_HEAD
if ((git -C $source rev-parse HEAD) -ne $upstream) { throw 'Wrong upstream revision' }
if (git -C $source status --porcelain) { throw 'Dirty upstream checkout' }
$headers = [ordered]@{
    'include/llama.h' = '3877b69e2d1e8559e4614ba61a7dcc0e4dc2343e'
    'ggml/include/ggml.h' = '3ed4181408fbc6d409a470e1a8ee9b4db379daea'
    'ggml/include/ggml-backend.h' = 'afb86338aac80da7c663b23bb5faf585f61a46b8'
    'ggml/include/ggml-cpu.h' = 'dc6453c6eaa16667f720f987659ad42d03a403a2'
}
foreach ($item in $headers.GetEnumerator()) {
    if ((git hash-object --no-filters -- (Join-Path $source $item.Key)) -ne $item.Value) { throw "Header mismatch: $($item.Key)" }
}
@("Status: REVIEW ONLY - NOT ADMITTED","BlackChpok: $env:GITHUB_SHA","llama.cpp: $upstream","Runner: $env:RUNNER_OS $env:RUNNER_ARCH") | Set-Content -Encoding utf8 (Join-Path $evidence 'blackchpok_provenance.txt')
cmake --version | Tee-Object -FilePath (Join-Path $evidence 'blackchpok_cmake_version.txt')
# The hosted Windows image changed from VS 2022 to VS 2026. Discover
# the installed complete C++ instance, allow only reviewed generator families,
# and use that same explicit instance for both builds.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
if (-not (Test-Path -LiteralPath $vswhere -PathType Leaf)) { throw 'Missing Visual Studio instance locator' }
$instances = @((& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -format json -utf8 | Out-String | ConvertFrom-Json))
if ($instances.Count -ne 1 -or -not $instances[0].isComplete -or -not $instances[0].isLaunchable) { throw 'Expected one complete C++ Visual Studio instance' }
$instance = $instances[0]
$generator = switch (([version]$instance.installationVersion).Major) {
    17 { 'Visual Studio 17 2022' }
    18 { 'Visual Studio 18 2026' }
    default { throw 'Unreviewed Visual Studio generator family' }
}
$capabilities = cmake -E capabilities | Out-String | ConvertFrom-Json
if ($generator -cnotin @($capabilities.generators | ForEach-Object { $_.name })) { throw "CMake does not support $generator" }
$generatorArgs = @('-G',$generator,'-A','x64','-T','host=x64',"-DCMAKE_GENERATOR_INSTANCE=$($instance.installationPath)")
@("Generator: $generator","Instance: $($instance.installationPath)","Version: $($instance.installationVersion)") | Tee-Object -FilePath (Join-Path $evidence 'blackchpok_visual_studio.txt')
# Validate structured CTest output instead of version-specific summary text.
function blackchpok_check_gate_report([xml]$report) {
    # XPath avoids PowerShell's XML adapter shadowing XmlElement.Name
    # with the real CTest testsuite's "name" attribute.
    $suite = $report.SelectSingleNode('/testsuite')
    if ($null -eq $suite) { throw 'Missing CTest suite' }
    foreach ($key in @('tests','failures','disabled','skipped')) {
        $expectedCount = if ($key -eq 'tests') { '1' } else { '0' }
        if ($suite.GetAttribute($key) -cne $expectedCount) { throw "Unexpected CTest count: $key" }
    }
    if ($suite.HasAttribute('errors') -and $suite.GetAttribute('errors') -cne '0') { throw 'CTest errors' }
    $cases = @($suite.SelectNodes('testcase'))
    if ($cases.Count -ne 1) { throw 'Expected exactly one native gate test' }
    $case = $cases[0]
    if ($case.GetAttribute('name') -cne 'blackchpok_native_bridge_static_gate' -or $case.GetAttribute('status') -cne 'run' -or $case.SelectNodes('failure|error|skipped').Count -ne 0) { throw 'Unexpected native gate result' }
    $out = @($case.SelectNodes('system-out'))
    if ($out.Count -ne 1 -or [regex]::Matches($out[0].InnerText,'(?m)^BLACKCHPOK_V5_STATIC_BACKEND_NEGATIVE_GATE_OK\r?$').Count -ne 1) { throw 'Missing or duplicate native gate marker' }
}
# Exercise the report validator before upstream compilation.
$goodReport = '<testsuite name="blackchpok-review" tests="1" failures="0" disabled="0" skipped="0"><testcase name="blackchpok_native_bridge_static_gate" status="run"><system-out>BLACKCHPOK_V5_STATIC_BACKEND_NEGATIVE_GATE_OK</system-out></testcase></testsuite>'
blackchpok_check_gate_report ([xml]$goodReport)
foreach ($bad in @(
    $goodReport.Replace('tests="1"','tests="0"'),
    $goodReport.Replace('failures="0"','failures="1"'),
    $goodReport.Replace('disabled="0"','disabled="1"'),
    $goodReport.Replace('skipped="0"','skipped="1"'),
    $goodReport.Replace('status="run"','status="notrun"'),
    $goodReport.Replace('blackchpok_native_bridge_static_gate','wrong_test'),
    $goodReport.Replace('</testcase>','<failure/></testcase>'),
    $goodReport.Replace('BLACKCHPOK_V5_STATIC_BACKEND_NEGATIVE_GATE_OK','wrong marker'),
    $goodReport.Replace('BLACKCHPOK_V5_STATIC_BACKEND_NEGATIVE_GATE_OK',('BLACKCHPOK_V5_STATIC_BACKEND_NEGATIVE_GATE_OK'+[char]10+'BLACKCHPOK_V5_STATIC_BACKEND_NEGATIVE_GATE_OK'))
)) {
    $rejected = $false
    try { blackchpok_check_gate_report ([xml]$bad) } catch { $rejected = $true }
    if (-not $rejected) { throw 'CTest report validator accepted a negative fixture' }
}
Write-Output 'BLACKCHPOK_V5_REPORT_VALIDATOR_OK'
# Enable CFG at both compilation and final linking, retaining the existing
# release flags. A report alone is not independent runtime admission.
$cfgCompile = @('-DCMAKE_C_FLAGS_INIT=/guard:cf','-DCMAKE_CXX_FLAGS_INIT=/guard:cf')
function blackchpok_check_cfg_cache([string]$path) {
    $lines = @(Get-Content -LiteralPath $path)
    foreach ($language in @('C','CXX')) {
        $record = @($lines | Where-Object { $_ -match "^CMAKE_${language}_FLAGS:STRING=" })
        if ($record.Count -ne 1 -or $record[0] -notmatch '(?i)(?:^|[=\s])/guard:cf(?:\s|$)' -or $record[0] -match '(?i)/guard:cf-') { throw "Missing CFG compile flag: $language" }
    }
}
# Accept the precise old and new dumpbin labels, but also verify the
# independent numeric PE flags, function table address and positive count.
# Microsoft PE format: GUARD_CF = 0x4000, CF_INSTRUMENTED = 0x100,
# CF_FUNCTION_TABLE_PRESENT = 0x400.
function blackchpok_read_hex_field([string[]]$lines,[string]$field) {
    $pattern = '^\s*([0-9A-Fa-f]{1,16})\s+' + [regex]::Escape($field) + '\s*$'
    $records = @($lines | Where-Object { $_ -match $pattern })
    if ($records.Count -ne 1 -or $records[0] -notmatch $pattern) { throw "Missing or duplicate PE field: $field" }
    return [Convert]::ToUInt64($Matches[1],16)
}
function blackchpok_check_cfg_image([string[]]$headers,[string[]]$loadconfig) {
    $characteristics = blackchpok_read_hex_field $headers 'DLL characteristics'
    $guardFlags = blackchpok_read_hex_field $loadconfig 'Guard Flags'
    $table = blackchpok_read_hex_field $loadconfig 'Guard CF function table'
    $count = blackchpok_read_hex_field $loadconfig 'Guard CF function count'
    if (($characteristics -band 0x4000) -ne 0x4000 -or ($guardFlags -band 0x500) -ne 0x500 -or $table -eq 0 -or $count -eq 0) { throw 'Missing numeric CFG evidence' }
    if (-not ($headers -match '^\s+(?:Control Flow Guard|Guard)\s*$') -or
        -not ($loadconfig -match '^\s+CF instrumented\s*$') -or
        -not ($loadconfig -match '^\s+FID table present\s*$')) { throw 'Missing linked CFG evidence' }
}
# Actual VS 18 / dumpbin 14.52 report from artifact 18246564686;
# retain older exact label compatibility without accepting weaker flags.
$cfgHeaders = @(' 4160 DLL characteristics',' Control Flow Guard')
$cfgLoad = @(' 00000001803B3A30 Guard CF function table',' 60C Guard CF function count',' 10017500 Guard Flags',' CF instrumented',' FID table present')
blackchpok_check_cfg_image $cfgHeaders $cfgLoad
blackchpok_check_cfg_image @(' 4160 DLL characteristics',' Guard') $cfgLoad
foreach ($bad in @(
    @{headers=@(' 0160 DLL characteristics',' Control Flow Guard');load=$cfgLoad},
    @{headers=@(' 4160 DLL characteristics',' Dynamic base');load=$cfgLoad},
    @{headers=$cfgHeaders;load=@(' 00000001803B3A30 Guard CF function table',' 60C Guard CF function count',' 10017100 Guard Flags',' CF instrumented',' FID table present')},
    @{headers=$cfgHeaders;load=@(' 0 Guard CF function table',' 60C Guard CF function count',' 10017500 Guard Flags',' CF instrumented',' FID table present')},
    @{headers=$cfgHeaders;load=@(' 00000001803B3A30 Guard CF function table',' 0 Guard CF function count',' 10017500 Guard Flags',' CF instrumented',' FID table present')},
    @{headers=$cfgHeaders;load=@($cfgLoad | Where-Object { $_ -notmatch 'FID table present' })},
    @{headers=$cfgHeaders;load=@($cfgLoad + ' 0 Guard CF function count')}
)) {
    $rejected = $false
    try { blackchpok_check_cfg_image $bad.headers $bad.load } catch { $rejected = $true }
    if (-not $rejected) { throw 'CFG evidence validator accepted a negative fixture' }
}
Write-Output 'BLACKCHPOK_V5_CFG_REPORT_VALIDATOR_OK'
$flags = @(
    '-DBUILD_SHARED_LIBS=OFF','-DGGML_BACKEND_DL=OFF','-DGGML_CPU=ON',
    '-DGGML_NATIVE=OFF','-DGGML_CPU_ALL_VARIANTS=OFF','-DGGML_STATIC=OFF',
    '-DGGML_AVX=ON','-DGGML_AVX2=ON','-DGGML_BMI2=ON','-DGGML_SSE42=ON',
    '-DGGML_AVX512=OFF','-DGGML_AVX512_BF16=OFF','-DGGML_AVX512_VBMI=OFF',
    '-DGGML_AVX512_VNNI=OFF','-DGGML_AVX_VNNI=OFF','-DGGML_LTO=OFF',
    '-DGGML_LLAMAFILE=ON','-DGGML_CPU_REPACK=ON',
    '-DGGML_CUDA=OFF','-DGGML_VULKAN=OFF','-DGGML_RPC=OFF','-DGGML_HIP=OFF',
    '-DGGML_METAL=OFF','-DGGML_OPENCL=OFF','-DGGML_OPENVINO=OFF','-DGGML_SYCL=OFF',
    '-DGGML_MUSA=OFF','-DGGML_WEBGPU=OFF','-DGGML_VIRTGPU=OFF','-DGGML_HEXAGON=OFF',
    '-DGGML_BLAS=OFF','-DGGML_OPENMP=OFF','-DGGML_OPENMP_FETCH=OFF','-DGGML_CCACHE=OFF',
    '-DGGML_BUILD_TESTS=OFF','-DGGML_BUILD_EXAMPLES=OFF',
    '-DLLAMA_USE_SYSTEM_GGML=OFF','-DLLAMA_BUILD_COMMON=OFF','-DLLAMA_BUILD_TESTS=OFF',
    '-DLLAMA_BUILD_TOOLS=OFF','-DLLAMA_BUILD_EXAMPLES=OFF','-DLLAMA_BUILD_SERVER=OFF',
    '-DLLAMA_BUILD_APP=OFF','-DLLAMA_BUILD_UI=OFF','-DLLAMA_USE_PREBUILT_UI=OFF',
    '-DLLAMA_CONNECT=OFF','-DLLAMA_OPENSSL=OFF','-DLLAMA_LLGUIDANCE=OFF','-DLLAMA_BUILD_MTMD=OFF',
    '-DFETCHCONTENT_FULLY_DISCONNECTED=ON'
)
cmake -S $source -B $build @generatorArgs @cfgCompile @flags
blackchpok_check_cfg_cache (Join-Path $build 'CMakeCache.txt')
Copy-Item (Join-Path $build 'CMakeCache.txt') (Join-Path $evidence 'blackchpok_upstream_cache.txt')
$cache = Get-Content -LiteralPath (Join-Path $build 'CMakeCache.txt')
foreach ($required in @('BUILD_SHARED_LIBS:BOOL=OFF','GGML_BACKEND_DL:BOOL=OFF','GGML_CPU:BOOL=ON','GGML_AVX2:BOOL=ON','GGML_AVX512:BOOL=OFF','GGML_AVAILABLE_BACKENDS:INTERNAL=ggml-cpu')) {
    if ($cache -cnotcontains $required) { throw "Missing required setting: $required" }
}
cmake --build $build --config Release --target llama --parallel 2
$archives = @('src/Release/llama.lib','ggml/src/Release/ggml.lib','ggml/src/Release/ggml-cpu.lib','ggml/src/Release/ggml-base.lib') | ForEach-Object { Join-Path $build $_ }
foreach ($file in $archives) { if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing static archive: $file" } }
$archiveArg = ($archives -join ';').Replace('\','/')
cmake -S $bridge -B $bridgeBuild @generatorArgs @cfgCompile "-DBLACKCHPOK_LLAMA_INCLUDE=$source/include" "-DBLACKCHPOK_GGML_INCLUDE=$source/ggml/include" "-DBLACKCHPOK_STATIC_ARCHIVES=$archiveArg" -DBLACKCHPOK_ENABLE_CPU_MOE=OFF -DBLACKCHPOK_BUILD_GATE_TESTS=ON '-DCMAKE_SHARED_LINKER_FLAGS_INIT=/MAP /GUARD:CF /DYNAMICBASE /NXCOMPAT' '-DCMAKE_EXE_LINKER_FLAGS_INIT=/GUARD:CF /DYNAMICBASE /NXCOMPAT'
blackchpok_check_cfg_cache (Join-Path $bridgeBuild 'CMakeCache.txt')
Copy-Item (Join-Path $bridgeBuild 'CMakeCache.txt') (Join-Path $evidence 'blackchpok_bridge_cache.txt')
cmake --build $bridgeBuild --config Release --target blackchpok_native_bridge blackchpok_native_bridge_gate_test --parallel 2
$dll = Join-Path $bridgeBuild 'Release/blackchpok_native_bridge.dll'
$exe = Join-Path $bridgeBuild 'Release/blackchpok_native_bridge_gate_test.exe'
$map = Join-Path $bridgeBuild 'Release/blackchpok_native_bridge.map'
Copy-Item -LiteralPath $map -Destination $evidence
foreach ($file in ($archives + @($dll,$exe,$map))) {
    $item = Get-Item -LiteralPath $file
    "$($item.Name) $($item.Length) $((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash)" | Add-Content -Encoding utf8 (Join-Path $evidence 'blackchpok_observed_sha256.txt')
}
# Resolve dumpbin from the exact compiler selected by CMake, not PATH.
$compilerFiles = @(Get-ChildItem -LiteralPath (Join-Path $bridgeBuild 'CMakeFiles') -Recurse -File -Filter CMakeCCompiler.cmake)
if ($compilerFiles.Count -ne 1) { throw 'Ambiguous C compiler record' }
$line = @(Get-Content -LiteralPath $compilerFiles[0].FullName | Where-Object { $_ -match '^set\(CMAKE_C_COMPILER "([^"]+)"\)$' })
if ($line.Count -ne 1 -or $line[0] -notmatch '^set\(CMAKE_C_COMPILER "([^"]+)"\)$') { throw 'Missing exact C compiler' }
$dumpbin = Join-Path (Split-Path $Matches[1] -Parent) 'dumpbin.exe'
if (-not (Test-Path -LiteralPath $dumpbin -PathType Leaf)) { throw 'Missing exact dumpbin' }
$expected = @('bc_capabilities','bc_clear','bc_close','bc_context','bc_decode','bc_embed','bc_engine_abi','bc_eog','bc_gpu_free','bc_open','bc_piece','bc_pos_max','bc_sample','bc_sampler','bc_sampler_free','bc_template','bc_tokenize','bc_trim')
foreach ($file in @($dll,$exe)) {
    $name = [IO.Path]::GetFileName($file)
    $pe = @(& $dumpbin /headers $file)
    $pe | Set-Content -Encoding utf8 (Join-Path $evidence "$name.headers.txt")
    if (-not ($pe -match '8664 machine \(x64\)') -or -not ($pe -match 'Dynamic base') -or -not ($pe -match 'NX compatible')) { throw "Unexpected PE configuration: $name" }
    $deps = @(& $dumpbin /dependents $file)
    $deps | Set-Content -Encoding utf8 (Join-Path $evidence "$name.dependents.txt")
    $imports = @($deps | ForEach-Object { if ($_ -match '^\s+([a-zA-Z0-9_.-]+\.dll)\s*$') { $Matches[1].ToLowerInvariant() } })
    $allow = @('kernel32.dll','advapi32.dll','msvcp140.dll','vcruntime140.dll','vcruntime140_1.dll')
    if ($imports.Count -eq 0 -or @($imports | Where-Object { $_ -notin $allow -and $_ -notmatch '^api-ms-win-crt-(heap|runtime|stdio|convert|string|math|environment|utility|locale)-l1-1-0\.dll$' }).Count) { throw "Unexpected direct dependency: $name" }
    & $dumpbin /imports $file | Set-Content -Encoding utf8 (Join-Path $evidence "$name.imports.txt")
    $loadconfig = @(& $dumpbin /loadconfig $file)
    $loadconfig | Set-Content -Encoding utf8 (Join-Path $evidence "$name.loadconfig.txt")
    blackchpok_check_cfg_image $pe $loadconfig
    $exports = @(& $dumpbin /exports $file)
    $exports | Set-Content -Encoding utf8 (Join-Path $evidence "$name.exports.txt")
    $names = @($exports | ForEach-Object { if ($_ -match '^\s+\d+\s+[0-9A-Fa-f]+\s+[0-9A-Fa-f]+\s+(bc_[a-z_]+)\s*$') { $Matches[1] } })
    if ($names.Count -ne $expected.Count -or (Compare-Object ($expected | Sort-Object) ($names | Sort-Object))) { throw "Unexpected bridge exports: $name" }
}
$mapLines = Get-Content -LiteralPath $map
foreach ($pattern in @('ggml_backend_reg_count.*ggml:ggml-backend-reg.obj','ggml_backend_cpu_reg.*ggml-cpu:ggml-cpu.cpp.obj','bc_open.*blackchpok_native_bridge.obj')) {
    if (-not ($mapLines -match $pattern)) { throw "Missing static linkage evidence: $pattern" }
}
# Keep records, not executable review binaries or local/user data.
foreach ($dir in @($build,$bridgeBuild)) {
    Get-ChildItem -LiteralPath $dir -Recurse -File -Filter '*.tlog' | Where-Object { $_.Name -match '^(CL|link|Lib)\.command\.\d+\.tlog$' } | ForEach-Object {
        $relative = [IO.Path]::GetRelativePath($root,$_.FullName)
        $target = Join-Path $evidence $relative
        New-Item -ItemType Directory -Force -Path (Split-Path $target -Parent) | Out-Null
        Copy-Item -LiteralPath $_.FullName -Destination $target
    }
}
# The official public hosted runner is disposable and contains no user model,
# keys, project secrets or deployment authority. This only exercises synthetic
# rejected calls, not the product DLL or the admitted physical rehearsal.
$testLog = Join-Path $evidence 'blackchpok_gate_test.txt'
$junit = Join-Path $evidence 'blackchpok_gate_test.xml'
ctest --test-dir $bridgeBuild -C Release -R '^blackchpok_native_bridge_static_gate$' --no-tests=error --timeout 30 --output-junit $junit --verbose | Tee-Object -FilePath $testLog
if ($LASTEXITCODE -ne 0) { throw 'Native gate CTest process failed' }
if (-not (Test-Path -LiteralPath $junit -PathType Leaf)) { throw 'Missing CTest report' }
$settings = [System.Xml.XmlReaderSettings]::new()
$settings.DtdProcessing = [System.Xml.DtdProcessing]::Prohibit
$settings.XmlResolver = $null
$settings.MaxCharactersInDocument = 65536
$reader = [System.Xml.XmlReader]::Create($junit,$settings)
try {
    $report = [System.Xml.XmlDocument]::new()
    $report.XmlResolver = $null
    $report.Load($reader)
} finally { $reader.Dispose() }
blackchpok_check_gate_report $report
Write-Output 'BLACKCHPOK_V5_CFG_IMAGE_REVIEW_OK'
Write-Output 'BLACKCHPOK_V5_CI_REVIEW_ONLY_OK'


# Actual hosted inference (not product admission). Use one fixed public
# Apache-2.0 fixture; never a private model or a mutable download source.
# Qwen2.5-0.5B is a stronger structured-action fixture and matches the target
# Qwen2.5 model family. Pin immutable revision, exact size and SHA-256.
$modelUri = 'https://huggingface.co/bartowski/Qwen2.5-0.5B-Instruct-GGUF/resolve/41ba88dbac95fed2528c92514c131d73eb5a174b/Qwen2.5-0.5B-Instruct-Q4_K_M.gguf'
$modelPin = '6eb923e7d26e9cea28811e1a8e852009b21242fb157b26149d3b188f3a8c8653'
$modelBytes = 397808192
$model = Join-Path $root 'blackchpok_review_model.gguf'
& curl.exe --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --max-time 600 --max-filesize 536870912 --retry 1 --output $model $modelUri
if ((Get-Item -LiteralPath $model).Length -ne $modelBytes) { throw 'Public review model size mismatch' }
if ((Get-FileHash -LiteralPath $model -Algorithm SHA256).Hash.ToLowerInvariant() -cne $modelPin) { throw 'Public review model digest mismatch' }
$env:BLACKCHPOK_REVIEW_MODEL_SHA256 = $modelPin
$runtime = Join-Path $root 'runtime-bundle'
New-Item -ItemType Directory -Path $runtime | Out-Null
Copy-Item -LiteralPath $dll -Destination $runtime
$manifest = Join-Path $runtime 'blackchpok_runtime.sha256'
$runtimeDll = Join-Path $runtime 'blackchpok_native_bridge.dll'
$runtimePin = (Get-FileHash -LiteralPath $runtimeDll -Algorithm SHA256).Hash.ToLowerInvariant()
if ($runtimePin -cne (Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash.ToLowerInvariant()) { throw 'Review DLL copy differs' }
[IO.File]::WriteAllText($manifest,($runtimePin+'  blackchpok_native_bridge.dll'+[char]10),[Text.UTF8Encoding]::new($false))
$env:BLACKCHPOK_REVIEW_BUNDLE_SHA256 = (Get-FileHash -LiteralPath $manifest -Algorithm SHA256).Hash.ToLowerInvariant()
@("Model source: $modelUri","Model SHA256: $modelPin","License metadata: Apache-2.0","Bundle SHA256: $env:BLACKCHPOK_REVIEW_BUNDLE_SHA256","Status: isolated hosted review only; not independent admission") | Set-Content -Encoding utf8 (Join-Path $evidence 'blackchpok_inference_provenance.txt')
rustup toolchain install 1.88.0-x86_64-pc-windows-msvc --profile minimal
$reviewLog = Join-Path $evidence 'blackchpok_hosted_inference.txt'
try {
    cargo +1.88.0-x86_64-pc-windows-msvc test --locked --target x86_64-pc-windows-msvc --bin blackchpok --target-dir (Join-Path $root 'rust-target') blackchpok_native_bridge::blackchpok_acceptance_tests::blackchpok_v5_hosted_cpu_inference_review -- --ignored --exact --nocapture --test-threads=1 2>&1 | Tee-Object -FilePath $reviewLog
    if ($LASTEXITCODE -ne 0) { throw 'Actual hosted inference failed' }
    $lines = Get-Content -LiteralPath $reviewLog
    if (@($lines | Where-Object { $_ -match 'BLACKCHPOK_V5_HOSTED_CPU_INFERENCE_REVIEW_OK tokens=[1-8] bytes=[1-9][0-9]* elapsed_ms=[0-9]+ embedding_dim=[1-9][0-9]*' }).Count -ne 1 -or -not ($lines -match 'test result: ok\. 1 passed; 0 failed; 0 ignored;')) { throw 'Missing exact real inference result' }
    $env:BLACKCHPOK_REVIEW_RUSTC_SYSROOT = (rustc +1.88.0-x86_64-pc-windows-msvc --print sysroot).Trim()
    $gates = @(
        @('blackchpok_windows_compiler::blackchpok_tests::blackchpok_windows_lpac_hosted_rehearsal','BLACKCHPOK_LPAC_HOSTED_REAL_COMPILER_AND_WORKER_OK','blackchpok_hosted_lpac.txt'),
        @('blackchpok_native_bridge::blackchpok_acceptance_tests::blackchpok_v5_hosted_guardian_integration','BLACKCHPOK_HOSTED_REAL_MODEL_GUARDIAN_DURABLE_EDIT_OK','blackchpok_hosted_joint.txt')
    )
    foreach ($gate in $gates) {
        $log = Join-Path $evidence $gate[2]
        cargo +1.88.0-x86_64-pc-windows-msvc test --locked --target x86_64-pc-windows-msvc --bin blackchpok --target-dir (Join-Path $root 'rust-target') $gate[0] -- --ignored --exact --nocapture --test-threads=1 2>&1 | Tee-Object -FilePath $log
        if ($LASTEXITCODE -ne 0) {
            if ($gate[0] -like '*windows_lpac_hosted_rehearsal') {
                # STATUS_DLL_INIT_FAILED can occur before rustc emits any
                # diagnostics. Capture only safe Windows loader event fields;
                # never include executable paths, user data or raw messages.
                try {
                    $since = (Get-Date).AddMinutes(-15)
                    $queries = @(
                        @{ LogName = 'Application'; Id = @(1000,1001,33); StartTime = $since },
                        @{ LogName = 'Microsoft-Windows-CodeIntegrity/Operational'; Id = @(3033,3077,3089); StartTime = $since },
                        @{ LogName = 'Microsoft-Windows-SideBySide/Operational'; Id = @(33,59,35); StartTime = $since }
                    )
                    foreach ($query in $queries) {
                        try {
                            $events = Get-WinEvent -FilterHashtable $query -ErrorAction Stop
                            foreach ($event in $events) {
                                $xml = [xml]$event.ToXml()
                                $data = @($xml.Event.EventData.Data)
                                $values = @($data | ForEach-Object { [string]$_.InnerText })
                                if (($values -join '|') -notmatch '(?i)rustc\.exe') { continue }
                                $fields = [ordered]@{}
                                foreach ($item in $data) {
                                    $name = [string]$item.Name
                                    if ($name -in @('AppName','ModuleName','FileName')) {
                                        $fields[$name] = [System.IO.Path]::GetFileName([string]$item.InnerText)
                                    } elseif ($name -in @('ExceptionCode','Status','ProcessId','PolicyName')) {
                                        $fields[$name] = [string]$item.InnerText
                                    }
                                }
                                [ordered]@{ EventId = $event.Id; Provider = $event.ProviderName; Fields = $fields } |
                                    ConvertTo-Json -Compress -Depth 3 | Add-Content -LiteralPath $log
                            }
                        } catch {}
                    }
                } catch {}
            }
            throw "Hosted gate failed: $($gate[0])"
        }
        $lines = Get-Content -LiteralPath $log
        if (@($lines | Where-Object { $_ -match [regex]::Escape($gate[1]) }).Count -ne 1 -or -not ($lines -match 'test result: ok\. 1 passed; 0 failed; 0 ignored;')) { throw "Missing exact hosted gate result: $($gate[0])" }
        if ($gate[0] -like '*windows_lpac_hosted_rehearsal' -and @($lines | Where-Object { $_ -ceq 'BLACKCHPOK_LPAC_RUSTC_STARTUP_OK' }).Count -ne 1) {
            throw 'Missing restricted rustc loader-startup proof'
        }
    }
} finally {
    Remove-Item Env:BLACKCHPOK_REVIEW_RUSTC_SYSROOT -ErrorAction SilentlyContinue
    Remove-Item Env:BLACKCHPOK_REVIEW_BUNDLE_SHA256 -ErrorAction SilentlyContinue
}
Write-Output 'BLACKCHPOK_V5_HOSTED_REVIEW_ONLY_OK'
