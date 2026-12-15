# Uploads the files scripts\package.ps1 made in dist to a DRAFT release of
# the tag on the Gitea site, for its owner to read over and publish. The tag
# must already be on the site: a release never makes a tag of its own there,
# since Gitea would cut it from the default branch.
# GITEA_TOKEN needs write access to the repository.
param(
    [Parameter(Mandatory)][string]$Tag,
    [string]$Site = 'https://git.eula.uk',
    [string]$Repository = 'scalp/flclash-rs'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $env:GITEA_TOKEN) { throw '缺少 GITEA_TOKEN' }
$api = "$Site/api/v1/repos/$Repository"
$headers = @{ Authorization = "token $env:GITEA_TOKEN"; Accept = 'application/json' }
$version = $Tag.TrimStart('v').Replace('+', '.')
$files = "FlClash-RS-$version-windows-amd64-setup.exe", "FlClash-RS-v$version-windows-x64.zip", "FlClash-RS-$version-SHA256SUMS" |
    ForEach-Object { Join-Path $root "dist\$_" }
foreach ($file in $files) { if (-not (Test-Path $file)) { throw "缺少 $file" } }

function Invoke-Gitea([string]$method, [string]$path, $body) {
    $arguments = @{ Method = $method; Uri = "$api$path"; Headers = $headers }
    if ($null -ne $body) {
        $arguments.Body = [Text.Encoding]::UTF8.GetBytes(($body | ConvertTo-Json))
        $arguments.ContentType = 'application/json; charset=utf-8'
    }
    Invoke-RestMethod @arguments
}

try { Invoke-Gitea GET "/tags/$Tag" $null | Out-Null } catch { throw "站点上没有标签 $Tag，请先推送它" }
$release = $null
try { $release = Invoke-Gitea GET "/releases/tags/$Tag" $null } catch {}
if (-not $release) {
    $notes = Join-Path $root "packaging\release-notes\$Tag.md"
    $body = if (Test-Path $notes) { [IO.File]::ReadAllText($notes) } else { '' }
    $release = Invoke-Gitea POST '/releases' @{ tag_name = $Tag; name = "FlClash RS $version"; body = $body; draft = $true; prerelease = ($version -match '-') }
    Write-Host "已创建草稿发布 $Tag"
}
foreach ($file in $files) {
    $name = Split-Path $file -Leaf
    $existing = @($release.assets) | Where-Object { $_.name -eq $name }
    if ($existing) {
        # A published release keeps what its readers downloaded.
        if (-not $release.draft) { throw "已发布的 $Tag 已有 $name，未覆盖" }
        Invoke-Gitea DELETE "/releases/$($release.id)/assets/$($existing.id)" $null | Out-Null
    }
    # Windows PowerShell 5.1 has no -Form: the multipart body is written here.
    $boundary = [guid]::NewGuid().ToString()
    $head = [Text.Encoding]::UTF8.GetBytes("--$boundary`r`nContent-Disposition: form-data; name=`"attachment`"; filename=`"$name`"`r`nContent-Type: application/octet-stream`r`n`r`n")
    $tail = [Text.Encoding]::UTF8.GetBytes("`r`n--$boundary--`r`n")
    $content = [IO.File]::ReadAllBytes($file)
    $stream = New-Object IO.MemoryStream
    $stream.Write($head, 0, $head.Length); $stream.Write($content, 0, $content.Length); $stream.Write($tail, 0, $tail.Length)
    Invoke-RestMethod -Method POST -Uri "$api/releases/$($release.id)/assets?name=$([uri]::EscapeDataString($name))" -Headers $headers `
        -ContentType "multipart/form-data; boundary=$boundary" -Body $stream.ToArray() | Out-Null
    Write-Host "已上传 $name"
}
Write-Host "完成：$Site/$Repository/releases（草稿，请检查后发布）"
