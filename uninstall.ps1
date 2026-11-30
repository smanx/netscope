# NetScope 卸载脚本：删除计划任务和桌面快捷方式
$ErrorActionPreference = 'Stop'
$taskName = 'NetScope'

Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue

$desktop = [Environment]::GetFolderPath('Desktop')
$lnk = Join-Path $desktop 'NetScope.lnk'
Remove-Item $lnk -Force -ErrorAction SilentlyContinue

Write-Host '已删除 NetScope 计划任务和桌面快捷方式。' -ForegroundColor Green
