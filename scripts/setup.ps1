$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$devRoot = Join-Path $projectRoot '.dev'
New-Item -ItemType Directory -Path $devRoot -Force | Out-Null
$installer = Join-Path $devRoot 'rustup-init.exe'
if (-not (Test-Path $installer)) {
    Invoke-WebRequest 'https://win.rustup.rs/x86_64' -OutFile $installer
}
$env:CARGO_HOME = Join-Path $devRoot 'cargo'
$env:RUSTUP_HOME = Join-Path $devRoot 'rustup'
& $installer -y --no-modify-path --profile minimal --default-toolchain stable-x86_64-pc-windows-gnu
if ($LASTEXITCODE -ne 0) { throw 'Rust 工具链安装失败' }
$binutilsArchive = Join-Path $devRoot 'binutils.tar.zst'
$binutilsHash = 'e36c52a7fe1d104c2efd97dc74162386eabf8323f6aeb9b83aeb574b291a7da0'
if (-not (Test-Path $binutilsArchive)) {
    Invoke-WebRequest 'https://repo.msys2.org/mingw/mingw64/mingw-w64-x86_64-binutils-2.47-4-any.pkg.tar.zst' -OutFile $binutilsArchive
}
if ((Get-FileHash -LiteralPath $binutilsArchive -Algorithm SHA256).Hash -ne $binutilsHash) {
    throw 'MSYS2 binutils SHA-256 校验失败'
}
$mingwTools = Join-Path $devRoot 'mingw-tools'
New-Item -ItemType Directory -Path $mingwTools -Force | Out-Null
tar.exe -xf $binutilsArchive -C $mingwTools
if ($LASTEXITCODE -ne 0) { throw 'binutils 解压失败' }
& "$PSScriptRoot\setup-c.ps1"
Write-Host 'Rust、binutils 和 QuickJS C 编译器已安装在项目 .dev 目录。接下来运行 scripts\build.ps1。'
