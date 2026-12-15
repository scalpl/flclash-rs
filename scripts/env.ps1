$projectRoot = Split-Path -Parent $PSScriptRoot
$localCargo = Join-Path $projectRoot '.dev\cargo'
$localRustup = Join-Path $projectRoot '.dev\rustup'
if (Test-Path (Join-Path $localCargo 'bin\cargo.exe')) {
    $env:CARGO_HOME = $localCargo
    $env:RUSTUP_HOME = $localRustup
    $env:PATH = (Join-Path $localCargo 'bin') + ';' + $env:PATH
    $toolchainBin = Join-Path $localRustup 'toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained'
    if ($env:GITHUB_ACTIONS) {
        # The runner ships other MinGW and Strawberry Perl toolchains whose DLLs
        # break the linker of the self-contained one.
        $env:PATH = ($env:PATH -split ';' | Where-Object { $_ -and $_ -notmatch '(?i)mingw|strawberry|msys' }) -join ';'
    }
    $env:PATH = $toolchainBin + ';' + $env:PATH
    $mingwBin = Join-Path $projectRoot '.dev\mingw-tools\mingw64\bin'
    if (Test-Path $mingwBin) { $env:PATH = $mingwBin + ';' + $env:PATH }
    $gitCommand = Get-Command git -ErrorAction SilentlyContinue
    if ($gitCommand) {
        $gitDependencies = Join-Path (Split-Path -Parent (Split-Path -Parent $gitCommand.Source)) 'mingw64\bin'
        if (Test-Path $gitDependencies) { $env:PATH = $env:PATH + ';' + $gitDependencies }
    }
    $env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-gnu'
}
$env:FLCLASH_RS_HOME = Join-Path $projectRoot 'data'
$env:SLINT_BACKEND = 'winit-software'
$env:CARGO_BUILD_JOBS = '2'
$env:CARGO_HTTP_MULTIPLEXING = 'false'
$env:CARGO_HTTP_TIMEOUT = '30'
if (Test-Path (Join-Path $projectRoot '.dev\zig\zig-windows-x86_64-0.13.0\zig.exe')) {
    $env:CC = Join-Path $PSScriptRoot 'zig-cc.cmd'
    $env:ZIG_GLOBAL_CACHE_DIR = Join-Path $projectRoot '.dev\zig-cache'
    $env:ZIG_LOCAL_CACHE_DIR = Join-Path $projectRoot '.dev\zig-local-cache'
}
