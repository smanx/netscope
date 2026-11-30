# NetScope 安装脚本
# 作用：注册一个"以最高权限运行"的计划任务，之后通过桌面快捷方式启动不再弹 UAC。
# 只需要在安装时授权一次（如果当前终端不是管理员）。

param(
    [string]$ExePath = (Join-Path $PSScriptRoot "src-tauri\target\release\netscope.exe")
)

$ErrorActionPreference = 'Stop'
$taskName = 'NetScope'

# ---- 1. 自我提权（仅安装这一次）----
$isAdmin = ([Security.Principal.WindowsPrincipal] `
    [Security.Principal.WindowsIdentity]::GetCurrent()
).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

if (-not $isAdmin) {
    Write-Host '需要管理员权限安装计划任务，正在请求授权（仅此一次）...' -ForegroundColor Yellow
    $args = '-NoProfile -ExecutionPolicy Bypass -File "{0}" -ExePath "{1}"' -f $PSCommandPath, $ExePath
    Start-Process -FilePath 'powershell.exe' -ArgumentList $args -Verb RunAs -Wait
    exit
}

if (-not (Test-Path $ExePath)) {
    Write-Host "找不到 exe: $ExePath" -ForegroundColor Red
    Write-Host '请先运行: npm run tauri build -- --no-bundle' -ForegroundColor Yellow
    exit 1
}

# ---- 2. 注册计划任务（当前用户 + 交互式 + 最高权限）----
Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue

$principal = New-ScheduledTaskPrincipal `
    -UserId "$env:USERDOMAIN\$env:USERNAME" `
    -LogonType Interactive `
    -RunLevel Highest

$action = New-ScheduledTaskAction -Execute $ExePath

$settings = New-ScheduledTaskSettingsSet `
    -AllowStartIfOnBatteries `
    -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit 0 `
    -MultipleInstances IgnoreNew `
    -Hidden:$false

Register-ScheduledTask `
    -TaskName $taskName `
    -Principal $principal `
    -Action $action `
    -Settings $settings `
    -Description 'NetScope - 应用网络行为分析（最高权限）' | Out-Null

# ---- 3. 创建桌面快捷方式（调用 schtasks，无需 UAC）----
$WshShell = New-Object -ComObject WScript.Shell
$desktop = [Environment]::GetFolderPath('Desktop')
$shortcut = $WshShell.CreateShortcut((Join-Path $desktop 'NetScope.lnk'))
$shortcut.TargetPath = Join-Path $env:WINDIR 'System32\schtasks.exe'
$shortcut.Arguments = '/run /tn "{0}"' -f $taskName
$shortcut.IconLocation = "$ExePath,0"
$shortcut.Description = '启动 NetScope（已提权，无需 UAC）'
$shortcut.WorkingDirectory = Split-Path $ExePath
$shortcut.Save()

Write-Host ''
Write-Host '安装完成！' -ForegroundColor Green
Write-Host "  计划任务: $taskName (最高权限)"
Write-Host "  桌面快捷方式: $desktop\NetScope.lnk"
Write-Host ''
Write-Host '以后从桌面快捷方式启动，不会再弹 UAC。' -ForegroundColor Cyan
Write-Host '也可以双击 netscope.exe：已安装任务时会自动走计划任务启动。'
