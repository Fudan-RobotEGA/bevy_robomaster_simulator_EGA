# Daedalus Simulator Launcher
[CmdletBinding(PositionalBinding = $false)]
param(
    [switch]$Build,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$PassthroughArgs
)

$ErrorActionPreference = "Stop"
$rootDir = $PSScriptRoot
$binDir = Join-Path $rootDir "target\windows"
$binExe = Join-Path $binDir "daedalus.exe"
$env:BEVY_ASSET_ROOT = $rootDir
Set-Location $rootDir

# 如果仅请求 -h / --help / -V / --version，直接透传给可执行文件
if ($PassthroughArgs -and ($PassthroughArgs[0] -in @("-h", "--help", "-V", "--version"))) {
    if (-not (Test-Path $binExe)) {
        Write-Error "未检测到可执行文件: $binExe，请先运行 -Build 构建。"
        exit 1
    }
    & $binExe @PassthroughArgs
    exit $LASTEXITCODE
}

Write-Host "========================================================" -ForegroundColor Cyan
Write-Host "         Daedalus - RoboMaster 自瞄仿真训练场" -ForegroundColor Cyan
Write-Host "========================================================" -ForegroundColor Cyan
Write-Host ""

if ($Build -or (-not (Test-Path $binExe))) {
    Write-Host "[*] 正在通过 WSL 构建 Windows 目标可执行文件..." -ForegroundColor Yellow
    wsl bash -lc "cd /mnt/e/bevy_robomaster_simulator && bash target/build-windows-local.sh"
    if ($LASTEXITCODE -ne 0) {
        Write-Error "构建失败，请检查 WSL 构建日志。"
        exit $LASTEXITCODE
    }
    Write-Host "[✓] 构建完成！" -ForegroundColor Green
    Write-Host ""
}

# 检查是否有正在运行的旧实例
$existing = Get-Process daedalus -ErrorAction SilentlyContinue
if ($existing) {
    Write-Host "[*] 检测到已存在运行中的模拟器 (PID: $($existing.Id))，正在关闭..." -ForegroundColor Yellow
    Stop-Process -Name daedalus -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 800
}

Write-Host "[✓] 环境准备完成" -ForegroundColor Green
Write-Host ""
Write-Host "----------------------- 快捷键提示 -----------------------" -ForegroundColor DarkGray
Write-Host "  [ ~ ] 或 [ F1 ] : 展开 / 收起右侧测试任务抽屉面板" -ForegroundColor White
Write-Host "  [ F3 ]          : 切换视角 (自由漫游 / 第一人称 / 第三人称)" -ForegroundColor White
Write-Host "  [ Tab ]         : 切换活动控制机器人 (己方 / 敌方假人)" -ForegroundColor White
Write-Host "  [ W / A / S / D]: 机器人底盘移动" -ForegroundColor White
Write-Host "  [ 鼠标移动 ]    : 云台瞄准控制" -ForegroundColor White
Write-Host "  [ 鼠标左键 ]    : 发射 17mm 弹丸" -ForegroundColor White
Write-Host "----------------------------------------------------------" -ForegroundColor DarkGray
Write-Host ""
Write-Host "正在启动模拟器..." -ForegroundColor Cyan

& $binExe @PassthroughArgs
$code = $LASTEXITCODE
if ($code -ne 0) {
    Write-Warning "模拟器退出，退出码: $code"
}
exit $code
