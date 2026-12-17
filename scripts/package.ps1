# Makes the files of a release in dist: the setup the program updates itself
# with, the portable zip, and the checksums both updates and readers need.
# Upload all three. Names: setup_name and checksums_name in src/app_update.rs.
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (-not $SkipBuild) { & "$PSScriptRoot\build.ps1" }
$dist = "$projectRoot\dist"
$version = ([regex]::Match((Get-Content -LiteralPath "$projectRoot\Cargo.toml" -Raw), '(?m)^version\s*=\s*"([^"]+)"')).Groups[1].Value
$executable = "$dist\FlClash-RS-v$version.exe"
if (-not (Test-Path -LiteralPath $executable)) { throw "未找到 $executable，请先运行 scripts\build.ps1" }

$iscc = @($env:INNO_SETUP_PATH, "$projectRoot\.dev\inno", "${env:ProgramFiles(x86)}\Inno Setup 6", "$env:ProgramFiles\Inno Setup 6", "$env:LOCALAPPDATA\Programs\Inno Setup 6") |
    Where-Object { $_ } | ForEach-Object { Join-Path $_ 'ISCC.exe' } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $iscc) { throw '未找到 Inno Setup 6（ISCC.exe）。请安装它，或用 INNO_SETUP_PATH 指定所在目录。' }

$work = "$dist\package"
if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
$folder = "$work\FlClash-RS-v$version"
New-Item -ItemType Directory -Path $folder -Force | Out-Null
try {
    Copy-Item -LiteralPath $executable -Destination "$folder\FlClash-RS.exe"
    Copy-Item -LiteralPath "$dist\core" -Destination $folder -Recurse
    Copy-Item -LiteralPath "$dist\licenses" -Destination $folder -Recurse
    foreach ($file in 'EnableLoopback.exe', 'uninstall-helper.ps1', 'README.md', 'CHANGELOG.md', 'LICENSE', 'TWEMOJI-NOTICE.md', 'FUNCTIONAL_PARITY.md', 'CONFIGURATION_PARITY.md', 'REQUEST_PARITY.md', 'PROXY_PARITY.md', 'UPSTREAM_SYNC.md') {
        Copy-Item -LiteralPath "$dist\$file" -Destination $folder
    }
    $setup = "FlClash-RS-$version-windows-amd64-setup"
    $zip = "FlClash-RS-v$version-windows-x64.zip"
    # ISCC may warn on stderr; only its exit code tells a failure.
    $ErrorActionPreference = 'Continue'
    & $iscc /Qp "/DAppVersion=$version" "/DSourceDir=$folder" "/DOutputName=$setup" "/O$dist" "$projectRoot\packaging\setup.iss"
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw '制作安装程序失败' }
    Compress-Archive -LiteralPath $folder -DestinationPath "$dist\$zip" -Force
    $lines = foreach ($name in "$setup.exe", $zip) {
        "$((Get-FileHash -LiteralPath "$dist\$name" -Algorithm SHA256).Hash.ToLowerInvariant())  $name"
    }
    [IO.File]::WriteAllText("$dist\FlClash-RS-$version-SHA256SUMS", ($lines -join "`n") + "`n")
} finally { Remove-Item -LiteralPath $work -Recurse -Force }
Write-Host "已生成发布文件，请全部上传：$setup.exe、$zip、FlClash-RS-$version-SHA256SUMS"
