@echo off
setlocal EnableDelayedExpansion
chcp 65001 >nul
title Daedalus RoboMaster 模拟器一键启动

pushd "%~dp0" || exit /b 1
set "BEVY_ASSET_ROOT=%CD%"
set "BIN_DIR=%CD%\target\windows"
set "BIN_EXE=%BIN_DIR%\daedalus.exe"

REM 如果仅请求帮助或版本信息，直接透传给程序并退出
if /i "%~1"=="-h" goto do_help_passthru
if /i "%~1"=="--help" goto do_help_passthru
if /i "%~1"=="-V" goto do_help_passthru
if /i "%~1"=="--version" goto do_help_passthru

set "DO_BUILD=0"
if /i "%~1"=="--build" set "DO_BUILD=1"
if /i "%~1"=="-b" set "DO_BUILD=1"
if /i "%~1"=="build" set "DO_BUILD=1"

if "%DO_BUILD%"=="1" shift

REM 收集剩余参数透传给 daedalus.exe
set "APP_ARGS="
:collect_args
if "%~1"=="" goto args_done
set "APP_ARGS=!APP_ARGS! %1"
shift
goto collect_args
:args_done

echo ========================================================
echo          Daedalus - RoboMaster 自瞄仿真训练场
echo ========================================================
echo.

if "%DO_BUILD%"=="1" goto do_build
if not exist "%BIN_EXE%" (
    echo [*] 未检测到可执行文件: %BIN_EXE%
    echo [*] 正在通过 WSL 进行首次构建...
    goto do_build
)
goto do_start

:do_build
echo [*] 正在通过 WSL 编译 Windows 目标...
wsl bash -lc "cd /mnt/e/bevy_robomaster_simulator && bash target/build-windows-local.sh"
if errorlevel 1 (
    echo.
    echo [错误] 编译失败，请检查编译日志。
    popd
    pause
    exit /b 1
)
echo [OK] 编译成功完成。
echo.

:do_start
REM 关闭旧实例防止资源冲突
taskkill /F /IM daedalus.exe >nul 2>&1

echo [OK] 环境准备完成
echo.
echo ----------------------- 快捷键提示 -----------------------
echo   [ ~ ] 或 [ F1 ] : 展开 / 收起右侧测试任务抽屉面板
echo   [ F3 ]          : 切换视角 (自由漫游 / 第一人称 / 第三人称)
echo   [ Tab ]         : 切换活动控制机器人 (己方 / 敌方假人)
echo   [ W / A / S / D]: 机器人底盘移动
echo   [ 鼠标移动 ]    : 云台瞄准控制
echo   [ 鼠标左键 ]    : 发射 17mm 弹丸
echo ----------------------------------------------------------
echo.
echo 正在启动模拟器，请稍候...
echo.

"%BIN_EXE%" !APP_ARGS!
set "EXIT_CODE=%ERRORLEVEL%"

popd
if not "%EXIT_CODE%"=="0" (
    echo.
    echo [提示] 模拟器退出，退出码: %EXIT_CODE%
    pause
)
exit /b %EXIT_CODE%

:do_help_passthru
if not exist "%BIN_EXE%" (
    echo [错误] 未检测到可执行文件: %BIN_EXE%，请先运行 "%~nx0 --build" 编译。
    popd
    exit /b 1
)
"%BIN_EXE%" %*
set "EXIT_CODE=%ERRORLEVEL%"
popd
exit /b %EXIT_CODE%
