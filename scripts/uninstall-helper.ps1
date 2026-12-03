# Removes the FlClash-RS TUN helper service and its copy in Program Files,
# as upstream's uninstaller runs `FlClashHelperService.exe uninstall`.
# Windows asks for administrator approval once. Original FlClash's own
# FlClashHelperService is a different service and is left alone.
$ErrorActionPreference = 'Stop'
$programFiles = [Environment]::GetFolderPath('ProgramFiles')
$installed = Join-Path $programFiles 'FlClash-RS\Helper\FlClashRSHelper.exe'
$bundled = Join-Path $PSScriptRoot 'core\FlClashRSHelper.exe'
$helper = if (Test-Path -LiteralPath $bundled) { $bundled } elseif (Test-Path -LiteralPath $installed) { $installed } else { $null }
if (-not $helper) {
    Write-Host 'FlClash-RS 助手服务未安装。'
    exit 0
}
$process = Start-Process -FilePath $helper -ArgumentList 'uninstall' -Verb RunAs -WindowStyle Hidden -Wait -PassThru
if ($process.ExitCode -ne 0) {
    throw "卸载助手服务失败（退出码 $($process.ExitCode)）"
}
Write-Host '已卸载 FlClash-RS 助手服务。'
