<div align="center">

# 🧪 Daedalus

**RoboMaster 视觉算法验证模拟器**

*为算法而生的实验场，让自瞄在上场前就经历真实考验*

[![Rust](https://img.shields.io/badge/Rust-Stable-orange.svg?style=for-the-badge&logo=rust)](https://www.rust-lang.org/)
[![Bevy](https://img.shields.io/badge/Bevy-Engine-3A3A3A.svg?style=for-the-badge&logo=bevy)](https://bevyengine.org/)
[![ROS2](https://img.shields.io/badge/ROS2-Integrated-22314E.svg?style=for-the-badge&logo=ros)](https://www.ros.org/)

</div>

## 🚀 功能亮点

* 🎯 **全要素战场环境仿真**
  覆盖能量机关、前哨站、大/小装甲模块等 RoboMaster 核心视觉目标，提供高保真的外观与状态模拟。

* 🤖 **多机器人模型与行为**
  支持步兵（Infantry）与英雄（Hero）机器人的移动、底盘旋转、云台控制与弹丸发射。

* 🔄 **算法-数据-控制完整闭环**
  原生打通 **图像采集 → 目标标注 → ROS2/Talos 推理 → 云台反馈**，实现“看-算-打”全流程验证。

* ⚔️ **多主体动态对抗模拟**
  己方与多个假人独立控制，支持 Tab 键实时切换，真实构造遮挡、对抗与复杂战场场景。

* 🚀 **双通道实时通信接口**
    - **ROS2 原生集成**：直接发布图像、TF 与位姿话题，零成本接入现有自瞄系统
    - **Talos 零拷贝 IPC**：与 [talos](https://github.com/Blackjack200/talos) 通过共享内存通信，支持实时姿势发布与云台命令订阅

* ⚡️ **高性能实时渲染管线**
  基于 Bevy 引擎，支持 CPU/GPU 渲染，保证高帧率与严格的时间一致性。

---

## 🎨 功能覆盖与开发路线

### ✅ 已实现

#### 🏟️ 战场环境仿真

* **能量机关完整仿真** - 大/小能量机关的激活流程与视觉状态模拟
* **前哨站完整仿真** - 前哨站外观与装甲模块状态模拟
* **装甲模块建模与渲染** - 支持 2026 旧装甲板（双侧灯条 + 白色贴纸）与 2027 新装甲板（V1.1.0 规范点阵 LED 屏幕，红/蓝全图案），可通过 `config.toml` 的 `[armor].style` 直接切换并支持热重载

#### 🤖 机器人模型与行为

* **步兵机器人（Infantry）** - 移动、底盘旋转、云台控制、17mm弹丸发射
* **英雄机器人（Hero）** - 大装甲模块专属配置、移动与发射行为
* **物理动力学模拟** - 基于物理的移动、旋转与碰撞响应

#### 🔌 通信接口集成

* **ROS2 原生集成** - 发布 `/image_raw`、`/camera_info`、`/tf` 等话题，订阅 `/armor_solver/cmd_gimbal`
* **Talos 共享内存 IPC** - 与 C++ talos-cpp 零拷贝通信，发布 odom/gimbal/muzzle/camera 姿势，订阅云台控制命令

#### 📊 工具与接口

* **控制指令订阅** - 支持 ROS2 与 Talos 双通道控制指令接入
* **假人控制切换** - Tab 键实时切换活动假人，支持多机器人测试场景

#### ⚡️ 渲染与性能

* **高性能实时渲染管线** - 基于 Bevy 引擎，CPU/GPU 渲染支持，保证高帧率与时间一致性
* **多视角观测系统** - 自由视角、第一人称、第三人称视角切换（F3键）

---

### 🔄 近期计划

* **ROS2 自定义相机外参支持**

---

### 🚀 规划中功能

* **多机器人协同仿真**（步兵 / 英雄 / 哨兵）
* **弹道模拟与落点校准验证**
* **相机成像参数模拟**（曝光、白平衡、畸变）
* **多光照条件与环境变化模拟**

---

## 💡 使用说明

### ROS2 接口

**发布话题**

* `/camera_info`
* `/image_raw` / `image_compressed`
* `/tf`
* `/gimbal_pose`
* `/chassis_velocity`（`geometry_msgs/msg/TwistStamped`）：底盘质心的 Avian 物理线速度和角速度，使用 `map` 坐标系，单位 m/s 和 rad/s。
* `/gimbal_origin_velocity`（`geometry_msgs/msg/TwistStamped`）：将底盘线速度换算到云台原点，包含质心偏置产生的 `ω × r` 项。两路速度与 `/gimbal_pose` 同时间戳。
* `/odom_pose`
* `/camera_pose`
* `/simulator/capture_pose`：机器人视角下与彩色帧同时间戳的相机位姿（`map` 坐标系）

**订阅话题**

* `/rm_gimbal/cmd`
* `/simulator/gimbal_cmd`：仿真连接器专用云台命令，只驱动转向
* `/simulator/gimbal_setpoint`：EGAIM 仿真入口使用的 `sensor_msgs/msg/JointState`。`frame_id=map`，`yaw` 和 `pitch` 为绝对角，单位为弧度。空关节数组释放控制。

### AGX Orin 上启动 Bevy 与 EGAIM

AGX 上的两个程序通过 Talos 共享内存传输 1440×1080 RGB8 图像，通过本机 ROS 2 Jazzy 传输云台状态、控制和开火建议。打开两个终端，按顺序运行下面的命令。每行都是一条独立命令，粘贴时不要在行尾添加反斜杠。

在第一个终端启动 Bevy：

```bash
cd "$HOME/ega-agx-simulator/bevy-6795e43"
source /opt/ros/jazzy/setup.bash
source ros-install/local_setup.bash
export PATH="$HOME/.cargo/bin:$PATH"
export ROS_DOMAIN_ID=43 ROS_AUTOMATIC_DISCOVERY_RANGE=LOCALHOST RMW_IMPLEMENTATION=rmw_fastrtps_cpp TALOS_SHM_DIR=/dev/shm/daedalus-agx
unset ROS_LOCALHOST_ONLY
mkdir -p "$TALOS_SHM_DIR"
export DAEDALUS_TALOS_LOCAL=1 WGPU_BACKEND=vulkan
bevy_dylib="$(find target/release -type f -name 'libbevy_dylib*.so' -print -quit)"
runtime_dir="${bevy_dylib%/*}"
export LD_LIBRARY_PATH="target/release${runtime_dir:+:$runtime_dir}:$(rustc --print target-libdir)${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec ./target/release/daedalus
```

等待 Bevy 窗口和 Talos 图像采集就绪后，在第二个终端启动 EGAIM：

```bash
cd "$HOME/ega-agx-simulator/egaim-7f94c99"
source /opt/ros/jazzy/setup.bash
export PATH="$HOME/.cargo/bin:$PATH"
export ROS_DOMAIN_ID=43 ROS_AUTOMATIC_DISCOVERY_RANGE=LOCALHOST RMW_IMPLEMENTATION=rmw_fastrtps_cpp TALOS_SHM_DIR=/dev/shm/daedalus-agx
unset ROS_LOCALHOST_ONLY
exec ./build/ega_aim_simulation --config next/configs/auto_aim_simulation.yaml --talos-dir "$TALOS_SHM_DIR"
```

按 `Ctrl+C` 分别停止两个程序。两者都退出后，可清理 Talos 共享内存文件：

```bash
rm -f "$TALOS_SHM_DIR/talos_ipc_meta" "$TALOS_SHM_DIR/talos_ipc_image_pool"
rmdir "$TALOS_SHM_DIR"
```

进入 Bevy 机器人视角后按 F5 启用 EGAIM 云台控制；开火建议为真时，仍需按住空格键才会发射。

### 快速启动与命令行测试

#### 1. 一键启动（Windows）

仓库根目录提供了开箱即用的启动脚本（自动配置 `BEVY_ASSET_ROOT` 与运行库环境）：

* **图形界面直接启动**：双击 `启动模拟器.bat` 或运行 `start_simulator.bat`（PowerShell 可用 `.\start_simulator.ps1`）。
* **重新编译后启动**：
  ```bat
  start_simulator.bat --build
  ```
  或 PowerShell：
  ```powershell
  .\start_simulator.ps1 -Build
  ```

#### 2. 命令行固定测试参数

启动器（`start_simulator.bat` / `start_simulator.ps1`）及可执行文件 `target\windows\daedalus.exe` 均支持直接在命令行后追加参数，开局即自动进入指定测试场景（传入 `-h` 或 `--help` 可随时查看完整帮助与示例）：

```bat
REM 查看完整命令行参数说明与示例
start_simulator.bat -h

REM 一键启动 5 米匀速小陀螺（平坦测试场）
start_simulator.bat --preset 5m-spin

REM 一键启动 5 米直线往返
start_simulator.bat --preset 5m-patrol

REM 一键启动 5 米往返 + 匀速小陀螺，并将转速覆盖为 8 rad/s 顺时针
start_simulator.bat --preset 5m-patrol-spin -w 8 --cw

REM 完全自定义：7 米距离、4 米跨度往返(2 m/s)、三角函数变速旋转、自动开启 10 秒评测
start_simulator.bat -m flat -d 7 -t patrol --patrol-span 4 --patrol-speed 2 -r harmonic -w 6 --harmonic-amp 3 --benchmark 10
```

**常用选项速查：**

| 参数 | 说明 | 可选值 / 示例 |
|---|---|---|
| `--armor-style <STYLE>` | 装甲板样式覆写（未指定时读取 `config.toml` 的 `[armor].style`） | `legacy`（2026 旧装甲板）/ `2027`（2027 新点阵装甲板） |
| `-p, --preset <PRESET>` | 快捷测试预设（可被后续单参数覆盖） | `5m-spin` / `5m-patrol` / `5m-patrol-spin` / `5m-swing` / `5m-composite` / `5m-static` |
| `-m, --map <MAP>` | 地图选择（普通启动默认 `match`；传测试参数时默认 `flat`） | `match`（比赛地图）/ `flat`（平坦标定靶场） |
| `-d, --distance <米>` | 目标与发射车的初始距离（`> 0`） | 例如 `-d 5`、`-d 7.5` |
| `-t, --translation <模式>` | 目标平移模式 | `static`（静止）/ `patrol`（直线往返） |
| `--patrol-span <米>` | 往返平移总跨度（单传此项自动启用 `patrol`） | 例如 `--patrol-span 5` |
| `--patrol-speed <m/s>` | 往返平移速度（默认 `1.5`） | 例如 `--patrol-speed 2.0` |
| `-r, --rotation <类型>` | 底盘旋转类型 | `off` / `constant`（匀速）/ `wobble`（左右反复晃）/ `harmonic`（三角变速） |
| `-w, --rot-speed <rad/s>` | 旋转角速度（用于 `constant` 或 `harmonic` 基准转速，默认 `6.0`） | 例如 `-w 8` |
| `--cw` | 顺时针方向旋转（不传默认逆时针 CCW） | 开关参数 |
| `--harmonic-amp <rad/s>` | 三角变速幅值（默认 `3.0`） | 例如 `--harmonic-amp 3` |
| `--harmonic-period <秒>` | 三角变速周期（默认 `2.0`） | 例如 `--harmonic-period 2.5` |
| `--harmonic-reverse <秒>` | 三角变速周期性正反转切换间隔 | 例如 `--harmonic-reverse 3` |
| `--wobble-angle <度>` | 左右反复晃最大摆角（默认 `30`°） | 例如 `--wobble-angle 35` |
| `--wobble-period <秒>` | 左右反复晃周期（默认 `1.2`s） | 例如 `--wobble-period 2.0` |
| `--hide-ui` | 启动时默认收起右侧测试抽屉面板 | 按 `~` 或 `F1` 可随时重新打开 |
| `--benchmark <秒>` | 场景加载完成后自动开启定时命中率评测 | 例如 `--benchmark 10` |

---

### 右侧自瞄测试控制台（UI 操作）

模拟器内置右侧抽屉式 **Auto-Aim Test Console**，所有修改**即时生效**，按 **`~`**（反引号）或 **`F1`** 键可随时展开或收起：

1. **地图选择（Map Selection）**
   * **Flat Arena**：全平坦无障碍标定靶场，地面绘有 3m / 5m / 7m / 10m 距离标定线与中心线；切换地图时会自动禁用另一张地图的物理碰撞体并贴合地面高度。
   * **Match Arena**：标准比赛赛场地图。
2. **目标距离（Target Distance）**
   * 一键切换 `3m` / `5m (Ref)` / `7m` / `10m`，并在右侧实时显示 `[Cur: x.xm]`。
3. **一键测试任务（Quick Test Tasks）**
   * `> 5m Continuous Spin`：平坦场 5m 匀速小陀螺。
   * `> 5m Sinusoidal Swing`：平坦场 5m 左右反复晃动（正弦摆动，非整圈持续旋转）。
   * `> 5m Linear Patrol`：平坦场 5m 直线往返运动。
   * `> 5m Combined Maneuver`：平坦场 5m 复合机动（往返平移 + 左右反复晃）。
   * `Reset to 5m Stationary`：红键一键复位目标至 5m 静止并回正底盘角度。
4. **运动与转速细调（Kinematics & Speed Control）**
   * **旋转模式**：`Rot: OFF`（静止）、`Constant`（匀速）、`Swing`（左右反复晃，中心自动对准发射车）、`Harmonic`（三角函数变速）。
   * **平移模式与速度**：`Move: Static`（原地）、`Patrol`（X 轴往返巡逻），右侧 `-` / `+` 可调节平移线速度（`0.2 ~ 6.0 m/s`，每次步进 `0.5 m/s`）。
   * **基准转速与方向**：`- Dec` / `+ Inc`（以 1 rad/s 步进调节，范围 `0.5 ~ 20.0 rad/s`，同时作用于匀速旋转与三角变速基准转速 `w0`）、`CW/CCW` 实时反转旋转方向。
   * **变速与摇摆参数面板**（调整时自动激活对应模式并即时生效）：
     * **三角函数变速（`Harmonic`）**：`Amp-` / `Amp+` 调节变速幅度 $A$（`0.0 ~ 15.0 rad/s`，步进 `0.5`）；`T-` / `T+` 调节变速周期 $T$（`0.4 ~ 10.0s`，步进 `0.2s`）；`AutoRev` 开关周期性自动正反转，`RevT-` / `RevT+` 调节换向间隔（`0.5 ~ 15.0s`，步进 `0.5s`）。
     * **左右反复晃（`Swing`）**：`Ang-` / `Ang+` 调节最大摆角（`5 ~ 90 deg`，步进 `5 deg`）；`SwT-` / `SwT+` 调节晃动周期（`0.4 ~ 10.0s`，步进 `0.2s`）。
5. **自动化命中精度评测（Hit Accuracy Benchmark）**
   * 点击 `> 10s Test` 或 `> 30s Stress` 开启倒计时评测，实时统计本轮评测与全局累计的**命中数 / 发射数 / 命中率**；点击 `Reset` 清零计数。

### 固定场景预设

画面左上角的 **Start patrol** 按钮也可单独控制蓝方步兵沿场地 X 轴左右往返（以当前位置为中心，默认总行程 5 米，速度 1 米/秒，可在 `config.toml` 的 `[patrol]` 下配置 `span_m` 与 `speed_mps`），点击 **Stop patrol** 停止。使用右侧测试控制台修改平移模式或重置时会自动接管控制。

### Talos 共享内存接口

**发布姿势**（零拷贝共享内存）

* `odom` - 底盘里程计姿势
* `gimbal` - 云台旋转姿势
* `muzzle` - 枪口偏移姿势
* `camera` - 相机外参姿势

**订阅命令**

* `gimbal_cmd` - 云台控制命令（含开火建议）

---

### 控制方式

#### 己方 Infantry

| 功能   | 按键              |
|------|-----------------|
| 移动   | `W` `A` `S` `D` |
| 底盘旋转 | `Q` `E`         |
| 发射弹丸 | `Space`         |
| 云台旋转 | `↑` `↓` `←` `→` |

#### 假人 Infantry

| 功能   | 按键              |
|------|-----------------|
| 移动   | `I` `J` `K` `L` |
| 底盘旋转 | `U` 切换陀螺     |
| 云台旋转 | `F` `V` `C` `B` |

#### RustDesk 键盘兼容

通过 RustDesk 控制 AGX 时，可在启动 Bevy 前设置 `export DAEDALUS_RUSTDESK_KEYBOARD=1`。兼容模式会识别己方底盘、云台和空格，以及假人底盘和云台的重复短按。假人底盘在此模式下使用 `U` 和 `O` 按住向两个方向旋转。停止收到重复事件约 80 ms 后结束按住状态，窗口失焦时立即清除。

#### 假人切换

* **Tab**：切换活动假人控制权（在多个假人之间循环切换）

#### 自由视角

| 功能   | 操作                        |
|------|---------------------------|
| 移动   | `W` `A` `S` `D` + `N` `J` |
| 视角旋转 | 鼠标拖动                      |

---

### 视角切换

* **F3**：切换视角模式

    * 自由视角：全局观察，适合算法调试
    * 第一人称：操作手视角
    * 第三人称：机器人行为分析

---

### 实用功能

* **~ / F1**：展开 / 收起右侧自瞄测试控制台面板
* **F2**：截图
* **F4**：调试信息开关
* **F5**：自瞄订阅开关

---

## 📝 项目信息

* **作者**：Blackjack200
* **团队**：Actor&Thinker 战队
* **技术栈**：Rust · Bevy · ROS2(r2r) · Talos IPC
* **交流方式**：GitHub Issues / Pull Requests
* **开源协议**：AGPL v3

---

## 🌄 演示

<div align="center">
    <img src="demo.png" width="75%">
</div>

---

## 📜 开源协议说明

本项目采用 **AGPL v3** 协议。

我们选择开放仿真基础设施，是因为 RoboMaster 视觉算法的发展依赖于**可复现的实验环境**。
通过开放核心能力，希望为社区提供一个可靠的起点，让更多战队能够在此基础上进行验证、扩展与创新。
