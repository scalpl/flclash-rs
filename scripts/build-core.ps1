# Builds core/FlClashCore.exe from FlClash's `core` (the Go wrapper) and its
# Clash.Meta submodule (chen08209/Clash.Meta, FlClash branch), with the flags
# of upstream's setup hook (plugins/setup/setup_hooks/lib/src/go_builder.dart)
# and build_config.yaml. Everything stays under .dev; the reference checkout
# is only read.
param(
    # The FlClash commit the port follows (AGENTS.md).
    [string]$FlClashCommit = '89791d7c11978bf9b580ba71bffcb00506a17659',
    [string]$GoVersion = '1.27.4',
    [string]$GoSha256 = '178ab98950ac69ab25069307dc6ade79f3816e414cce95b4da166a115cde1e7e'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dev = Join-Path $root '.dev'
$reference = Join-Path $dev 'flclash-reference'
$goRoot = Join-Path $dev 'go'
$go = Join-Path $goRoot 'bin\go.exe'

if (-not (Test-Path $go) -or -not ((& $go version) -match "go$([regex]::Escape($GoVersion)) ")) {
    $download = Join-Path $dev 'go-download'
    New-Item -ItemType Directory -Force $download | Out-Null
    $zip = Join-Path $download "go$GoVersion.windows-amd64.zip"
    if (-not (Test-Path $zip)) {
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest "https://go.dev/dl/go$GoVersion.windows-amd64.zip" -OutFile $zip
    }
    if ((Get-FileHash $zip -Algorithm SHA256).Hash.ToLower() -ne $GoSha256) {
        throw "Go archive hash mismatch: $zip"
    }
    if (Test-Path $goRoot) { Remove-Item $goRoot -Recurse -Force -Confirm:$false }
    Expand-Archive $zip -DestinationPath $dev -Force
}

# build_config.yaml: tags, ldflags and the version linked into mihomo.
$config = git -C $reference show "${FlClashCommit}:build_config.yaml"
function Get-ConfigValue([string]$key) {
    $line = $config | Where-Object { $_ -match "^${key}:\s*(.*)$" } | Select-Object -First 1
    if (-not $line) { throw "build_config.yaml has no $key" }
    ($line -replace "^${key}:\s*", '').Trim().Trim('"')
}
$tags = Get-ConfigValue 'tags'
$ldflags = Get-ConfigValue 'go_ldflags'
$coreVersion = Get-ConfigValue 'core_version'

$meta = (git -C $reference ls-tree $FlClashCommit core/Clash.Meta) -split '\s+'
if ($meta[1] -ne 'commit') { throw 'core/Clash.Meta is not a submodule at this commit' }
$metaCommit = $meta[2]

$build = Join-Path $dev 'core-build'
if (Test-Path $build) { Remove-Item $build -Recurse -Force -Confirm:$false }
New-Item -ItemType Directory -Force $build | Out-Null
# Upstream's tree as committed: no CRLF conversion from local settings.
git -c core.autocrlf=false -C $reference archive --format=zip -o (Join-Path $build 'core.zip') $FlClashCommit core
Expand-Archive (Join-Path $build 'core.zip') -DestinationPath $build -Force
$coreDir = Join-Path $build 'core'
$metaDir = Join-Path $coreDir 'Clash.Meta'
if (Test-Path $metaDir) { Remove-Item $metaDir -Recurse -Force -Confirm:$false }
git -c core.autocrlf=false init -q $metaDir
git -C $metaDir config core.autocrlf false
git -C $metaDir remote add origin https://github.com/chen08209/Clash.Meta.git
git -C $metaDir fetch -q --depth 1 origin $metaCommit
git -C $metaDir checkout -q FETCH_HEAD

$env:GOROOT = $goRoot
$env:GOPATH = Join-Path $dev 'gopath'
$env:GOMODCACHE = Join-Path $dev 'gopath\pkg\mod'
$env:GOCACHE = Join-Path $dev 'gopath\cache'
$env:GOTOOLCHAIN = 'local'
$env:CGO_ENABLED = '0'
$env:GOOS = 'windows'
$env:GOARCH = 'amd64'
$output = Join-Path $build 'FlClashCore.exe'
Push-Location $coreDir
try {
    & $go build -trimpath "-ldflags=$ldflags -X github.com/metacubex/mihomo/constant.Version=$coreVersion" "-tags=$tags" -o $output ./cmd/core
    if ($LASTEXITCODE -ne 0) { throw 'go build failed' }
} finally {
    Pop-Location
}
Copy-Item $output (Join-Path $root 'core\FlClashCore.exe') -Force
$hash = (Get-FileHash $output -Algorithm SHA256).Hash.ToLower()
"FlClash $FlClashCommit, Clash.Meta $metaCommit, mihomo $coreVersion, Go $GoVersion"
"core\FlClashCore.exe SHA-256 $hash"
