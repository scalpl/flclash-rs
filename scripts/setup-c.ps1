$ErrorActionPreference = 'Stop'
$taskProjectRoot = Split-Path -Parent $PSScriptRoot
$taskArchive = Join-Path $taskProjectRoot '.dev\downloads\zig-0.13.0.zip'
$taskCompiler = Join-Path $taskProjectRoot '.dev\zig\zig-windows-x86_64-0.13.0\zig.exe'
if (Test-Path -LiteralPath $taskCompiler) { return }
New-Item -ItemType Directory -Path (Split-Path -Parent $taskArchive) -Force | Out-Null
if (-not (Test-Path -LiteralPath $taskArchive)) {
    Invoke-WebRequest 'https://ziglang.org/download/0.13.0/zig-windows-x86_64-0.13.0.zip' -OutFile $taskArchive
}
# Official https://ziglang.org/download/index.json, 0.13.0 x86_64-windows.
if ((Get-FileHash -LiteralPath $taskArchive -Algorithm SHA256).Hash.ToLowerInvariant() -ne 'd859994725ef9402381e557c60bb57497215682e355204d754ee3df75ee3c158') {
    throw 'Zig SHA-256 校验失败，未解压编译器。'
}
Expand-Archive -LiteralPath $taskArchive -DestinationPath (Join-Path $taskProjectRoot '.dev\zig') -Force
Write-Host 'QuickJS 的 C 编译器已安装到项目 .dev 目录。'
