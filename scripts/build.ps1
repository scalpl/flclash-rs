param([switch]$DebugBuild)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1"
Push-Location $projectRoot
try {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'Rust 未安装。请安装 Rust 或运行 scripts\setup.ps1。' }
    # The release profile's 16 codegen units only run in parallel with as many
    # jobs; env.ps1 keeps 2 for everyday builds.
    if (-not $DebugBuild) { $env:CARGO_BUILD_JOBS = [string][Math]::Max(2, [int]([Environment]::ProcessorCount / 2)) }
    # cargo reports progress on stderr, which Windows PowerShell 5.1 turns into
    # errors when the caller redirects it. Only the exit code tells a failure.
    $ErrorActionPreference = 'Continue'
    if ($DebugBuild) { cargo build } else { cargo build --release }
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw '编译失败' }
    $profileName = if ($DebugBuild) { 'debug' } else { 'release' }
    New-Item -ItemType Directory -Path "$projectRoot\dist" -Force | Out-Null
    $packageVersion = ([regex]::Match((Get-Content -LiteralPath "$projectRoot\Cargo.toml" -Raw), '(?m)^version\s*=\s*"([^"]+)"')).Groups[1].Value
    if (-not $packageVersion) { throw 'Cannot read package version' }
    $packageFile = "FlClash-RS-v$packageVersion.exe"
    Copy-Item -LiteralPath "$projectRoot\target\$profileName\flclash-rs.exe" -Destination "$projectRoot\dist\$packageFile" -Force
    try {
        Copy-Item -LiteralPath "$projectRoot\dist\$packageFile" -Destination "$projectRoot\dist\FlClash-RS.exe" -Force -ErrorAction Stop
    } catch { Write-Host "Previous executable is in use; use $packageFile or the launch script." }
    if (Test-Path "$projectRoot\core\mihomo.exe") {
        $coreSource = (Resolve-Path -LiteralPath "$projectRoot\core").Path
        $coreDestination = "$projectRoot\dist\core"
        foreach ($coreFile in Get-ChildItem -LiteralPath $coreSource -File -Recurse) {
            $relativeCoreFile = $coreFile.FullName.Substring($coreSource.Length).TrimStart('\')
            $targetCoreFile = Join-Path $coreDestination $relativeCoreFile
            # A running older client may use the identical core binary. Do not
            # overwrite it; unchanged hashes also avoid an unnecessary lock error.
            if ((Test-Path -LiteralPath $targetCoreFile -PathType Leaf) -and
                ((Get-FileHash -LiteralPath $coreFile.FullName -Algorithm SHA256).Hash -eq
                 (Get-FileHash -LiteralPath $targetCoreFile -Algorithm SHA256).Hash)) { continue }
            New-Item -ItemType Directory -Path (Split-Path -Parent $targetCoreFile) -Force | Out-Null
            Copy-Item -LiteralPath $coreFile.FullName -Destination $targetCoreFile -Force
        }
    }
    # The TUN helper service (helper/): its install copies it from here into
    # Program Files, so the copy in dist is never the running one.
    New-Item -ItemType Directory -Path "$projectRoot\dist\core" -Force | Out-Null
    Copy-Item -LiteralPath "$projectRoot\target\$profileName\FlClashRSHelper.exe" -Destination "$projectRoot\dist\core\FlClashRSHelper.exe" -Force
    Copy-Item -LiteralPath "$projectRoot\scripts\uninstall-helper.ps1" -Destination "$projectRoot\dist\uninstall-helper.ps1" -Force
    # windows/CMakeLists.txt installs upstream's EnableLoopback.exe beside the
    # executable for the network page's UWP loopback row.
    $loopback = "$projectRoot\.dev\flclash-reference\windows\EnableLoopback.exe"
    if (Test-Path -LiteralPath $loopback) {
        Copy-Item -LiteralPath $loopback -Destination "$projectRoot\dist\EnableLoopback.exe" -Force
    } else {
        Write-Warning "未找到 $loopback，发布目录缺少 UWP 回环解锁工具"
    }
    Copy-Item -LiteralPath "$projectRoot\README.md" -Destination "$projectRoot\dist\README.md" -Force
    Copy-Item -LiteralPath "$projectRoot\ui\flags\NOTICE.md" -Destination "$projectRoot\dist\TWEMOJI-NOTICE.md" -Force
    Copy-Item -LiteralPath "$projectRoot\LICENSE" -Destination "$projectRoot\dist\LICENSE" -Force
    Copy-Item -LiteralPath "$projectRoot\FUNCTIONAL_PARITY.md" -Destination "$projectRoot\dist\FUNCTIONAL_PARITY.md" -Force
    Copy-Item -LiteralPath "$projectRoot\UPSTREAM_SYNC.md" -Destination "$projectRoot\dist\UPSTREAM_SYNC.md" -Force
    Copy-Item -LiteralPath "$projectRoot\CONFIGURATION_PARITY.md" -Destination "$projectRoot\dist\CONFIGURATION_PARITY.md" -Force
    Copy-Item -LiteralPath "$projectRoot\REQUEST_PARITY.md" -Destination "$projectRoot\dist\REQUEST_PARITY.md" -Force
    Copy-Item -LiteralPath "$projectRoot\PROXY_PARITY.md" -Destination "$projectRoot\dist\PROXY_PARITY.md" -Force
    Copy-Item -LiteralPath "$projectRoot\UI_AUDIT.md" -Destination "$projectRoot\dist\UI_AUDIT.md" -Force
    if (Test-Path "$projectRoot\VALIDATION.md") {
        Copy-Item -LiteralPath "$projectRoot\VALIDATION.md" -Destination "$projectRoot\dist\VALIDATION.md" -Force
    }
    if (Test-Path "$projectRoot\licenses") { Copy-Item -LiteralPath "$projectRoot\licenses" -Destination "$projectRoot\dist" -Recurse -Force }
    if (Test-Path "$projectRoot\previews") {
        Copy-Item -LiteralPath "$projectRoot\previews" -Destination "$projectRoot\dist" -Recurse -Force
    }
    @{ executable = $packageFile; version = $packageVersion } | ConvertTo-Json | Set-Content -LiteralPath "$projectRoot\dist\current.json" -Encoding UTF8
    Write-Host "已生成 $projectRoot\dist\$packageFile"
} finally { Pop-Location }
