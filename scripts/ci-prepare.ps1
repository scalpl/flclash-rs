# Gets a clean Windows machine (GitHub Actions) ready for scripts\package.ps1:
# the toolchain of scripts\setup.ps1, the upstream checkout the event core
# and EnableLoopback.exe come from, mihomo as core\NOTICE.md names it, the
# event core of scripts\build-core.ps1, and Inno Setup in .dev\inno. Every
# download is checked against a pinned SHA-256.
param(
    [string]$FlClashCommit = 'deba70d80d2af509171f9c6465de9d14719f0399',
    [string]$MihomoVersion = 'v1.19.33',
    [string]$MihomoSha256 = '7aaf636a4f2172dcd8ec34ac4f52797b059195e5afd6409508c963e545f8864d',
    [string]$InnoVersion = '6.7.4',
    [string]$InnoSha256 = 'a549929319f9120716677c685535ca4671e4b937b5fdc87e2585f32d8eb30e8c'
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path -Parent $PSScriptRoot
$dev = Join-Path $root '.dev'
$downloads = Join-Path $dev 'downloads'
New-Item -ItemType Directory -Force $downloads | Out-Null

function Get-Verified([string]$url, [string]$file, [string]$sha256) {
    $path = Join-Path $downloads $file
    if (-not (Test-Path $path)) { Invoke-WebRequest $url -OutFile $path }
    if ((Get-FileHash $path -Algorithm SHA256).Hash.ToLowerInvariant() -ne $sha256) {
        Remove-Item $path -Force
        throw "$file 的 SHA-256 不符"
    }
    $path
}

& "$PSScriptRoot\setup.ps1"

# git reports progress on stderr, which PowerShell 5.1 would turn into errors.
$ErrorActionPreference = 'Continue'
$reference = Join-Path $dev 'flclash-reference'
if (-not (Test-Path (Join-Path $reference '.git'))) {
    git -c core.autocrlf=false clone -q --filter=blob:none --no-checkout https://github.com/chen08209/FlClash.git $reference
    if ($LASTEXITCODE -ne 0) { throw '无法获取原版 FlClash 源码' }
}
git -C $reference -c core.autocrlf=false checkout -q $FlClashCommit
if ($LASTEXITCODE -ne 0) { throw "无法检出原版提交 $FlClashCommit" }
$ErrorActionPreference = 'Stop'

$mihomo = "mihomo-windows-amd64-compatible-$MihomoVersion.zip"
$archive = Get-Verified "https://github.com/MetaCubeX/mihomo/releases/download/$MihomoVersion/$mihomo" $mihomo $MihomoSha256
$unpacked = Join-Path $downloads 'mihomo'
Expand-Archive $archive -DestinationPath $unpacked -Force
Copy-Item (Get-ChildItem $unpacked -Filter *.exe | Select-Object -First 1).FullName (Join-Path $root 'core\mihomo.exe') -Force

& "$PSScriptRoot\build-core.ps1" -FlClashCommit $FlClashCommit

$inno = Join-Path $dev 'inno'
if (-not (Test-Path (Join-Path $inno 'ISCC.exe'))) {
    $setup = Get-Verified "https://github.com/jrsoftware/issrc/releases/download/is-$($InnoVersion -replace '\.', '_')/innosetup-$InnoVersion.exe" "innosetup-$InnoVersion.exe" $InnoSha256
    $process = Start-Process $setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', '/CURRENTUSER', '/PORTABLE=1', "/DIR=`"$inno`"", '/NOICONS' -PassThru -Wait
    if ($process.ExitCode -ne 0 -or -not (Test-Path (Join-Path $inno 'ISCC.exe'))) { throw 'Inno Setup 安装失败' }
}
Write-Host '编译环境已就绪。'
