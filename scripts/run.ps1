$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1"
$executable = Join-Path $projectRoot 'dist\FlClash-RS.exe'
if (-not (Test-Path (Join-Path $projectRoot 'dist\current.json'))) { & "$PSScriptRoot\build.ps1" }
$manifest = Get-Content -LiteralPath (Join-Path $projectRoot 'dist\current.json') -Raw | ConvertFrom-Json
if ([IO.Path]::GetFileName($manifest.executable) -ne $manifest.executable -or -not $manifest.executable.EndsWith('.exe')) { throw 'Invalid application manifest' }
$executable = Join-Path $projectRoot ('dist\' + $manifest.executable)
Start-Process -FilePath $executable -WorkingDirectory $projectRoot
