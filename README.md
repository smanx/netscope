# NetScope — Windows 应用网络行为分析

个人项目：分析 Windows 上每个进程连接了哪些服务器、多少连接、传输多少数据。

## 技术路线（已实现）

- **采集**：`Microsoft-Windows-Kernel-Network` ETW Provider（与资源监视器同源），**用户态消费，无需自研内核驱动、无需购买签名证书**，字节级精确。
- **域名**：`Microsoft-Windows-DNS-Client` ETW（事件 3008）。
- **归属地**：ip2region v4/v6 xdb 离线库（设置页手动导入，不打包；支持 IPv6）。
- **阻断**：Windows Firewall（netsh），用户态即可，无需驱动。
- **前端**：Tauri 2 + React + TypeScript + ECharts（按需引入）。
- **存储**：SQLite（rusqlite），明细 + 时间桶聚合。
- **集成**：系统托盘、开机自启、单实例、窗口状态持久化、免 UAC 计划任务。

## 目录结构

```
netscope/
├── src/                 # 前端 (React + TS)
│   ├── App.tsx          # 主界面：进程列表 + 详情面板
│   └── styles.css       # 暗色主题
├── src-tauri/           # Rust 后端
│   ├── src/
│   │   ├── etw.rs       # Kernel-Network ETW 采集
│   │   ├── process.rs   # PID → 进程名/路径
│   │   ├── store.rs     # SQLite 存储
│   │   └── lib.rs       # Tauri 命令 + 实时推送
│   ├── tauri.conf.json
│   └── Cargo.toml
├── collector/           # 早期 PoC（独立 ETW 验证程序）
│   └── src/etw.rs       # 最小采集器，已验证精度
├── package.json
└── README.md
```

## 运行状态

- [x] PoC 验证：ETW 采集精度对账通过（curl 下载 64KB，捕获 68.65KB 含协议开销）
- [x] 前端：暗色主题、进程列表、详情面板（事件推送 + 2s 轮询兜底）
- [x] Rust 后端：ETW 采集 + 进程名解析 + SQLite + Tauri IPC
- [x] 编译通过（Release 构建成功）
- [x] 端到端联调：自动 UAC 提权 → 采集 → 实时显示 → SQLite 落库，全部验证通过
- [x] DNS 域名关联（DNS-Client ETW 事件 3008，VERBOSE 级别 + 16 字节字段偏移）
- [x] GeoIP 归属地（**ip2region v4 xdb** 离线库，11MB，国内精确到城市+ISP）
  - 实测正确：223.5.5.5→中国–浙江省–杭州市、36.152.44.95→中国–江苏省–南京市、8.8.8.8→United States–California–Mountain View Google LLC
  - 之前用的 qqwry.dat 解析有 bug（部分 IP 错成德国/爱尔兰等），已完全替换为 ip2region 并自写正确的 xdb 解析器
- [x] 界面截图验证：`edge.microsoft.com → 美国–俄亥俄州`、`i1.hdslb.com → 中国–北京` 等域名+归属地正确显示
- [x] 流量流向三列节点图（进程 → IP 分组圈 → 归属地）
  - 中间列**按归属地分组**：同一归属地的所有 IP 收进一个圆角圈，圈与右侧归属地一一对应、水平对齐、直线连接（不弯曲）
  - 进程到每个组用贝塞尔曲线连接；圈内 IP 按流量排序，超过 8 个显示 +N
  - 部分阈值/截断逻辑：组数按可用高度自适应（多的按流量优先）
  - 点击左侧进程切换并高亮，右侧详情面板显示流量、服务器连接、归属地分布
- [x] 连接地图（ECharts 中国地图 + 城市坐标散点，内置 150+ 城市经纬度表）
- [x] 视图切换：应用详情 / 流量流向 / 连接地图
- [x] 中英文切换（顶部导航旁"中文 | EN"，选择持久化到 localStorage）
- [x] 默认窗口物理尺寸 1200×800，**运行时动态适配 DPI 缩放**
  - 应用启动时读取主显示器 `scale_factor`，计算 `logical = physical / scale` 再设置窗口
  - 无论系统缩放是 100% / 125% / 150%，窗口物理尺寸都保持约 1200×800；改缩放后重启应用即自动生效
  - 代码中 `TARGET_PHYSICAL_W/H` 常量为目标物理尺寸，修改它即可调整
  - 实测（125% 缩放）：物理 1218×847（含窗口边框）
- [x] 深色/浅色主题切换（默认浅色，顶栏"☀ 浅色 / ☾ 深色"顺序，持久化，ECharts 图表同步适配）
  - 原生 Windows 标题栏通过 DWM API 跟随主题变色（深色主题→深色标题栏，浅色→浅色）
  - 实测：切深色后标题栏由白变深灰，切浅色恢复白色
- [x] 进程列表排序：名称 / 流量 / 下载 / 上传 / 总流量，支持升/降序切换
- [x] 连接明细表：采集时间列 + **连接状态列**（仅绿点/灰点，悬浮显示"连接中"/"已断开"）+ **协议类型标签**（HTTPS/HTTP/TCP/UDP/QUIC/DNS/SSH 等，按端口与 UDP 状态推断）
  - 每列（名称、状态、时间、归属地、上行、下行、总流量）可独立点击排序
  - 后端从 ETW 生命周期事件（connect 12 / established 15 / close 13 / reconnect 16）跟踪状态；UDP 标记为 udp
- [x] 设置界面：顶栏"⚙ 设置"进入，IP 库的安装/更新/移除集中于此
  - 支持"安装更新（自动下载，优先 jsDelivr 默认源）"和"手动更新（选择本地文件）"
  - 流式下载 + 实时进度百分比
  - 成功/失败提示结构化，随中英文切换即时重译；后端返回 `错误码|详情`，前端按码本地化（文件不存在/格式错误/网络/HTTP/文件不完整/IO/加载失败等）
- [x] 修复：切换进程时不再弹出终端窗口（netsh/schtasks 加 CREATE_NO_WINDOW，防火墙状态加内存缓存避免重复查询）
- [x] Windows Firewall 阻断（用户态 netsh，按程序路径阻止/解除，入站+出站）
  - 详情页"阻止联网/解除阻止"按钮 + 确认对话框 + 已阻止横幅
  - 实测：QQ.exe 阻断后规则生效（netsh 确认操作=阻止），解除后规则删除
- [x] NSIS 安装包（约 3MB，**不含 IP 库**，中英文安装界面）
  - 静默安装实测：三个文件齐全（netscope.exe / uninstall.exe）
  - IP 库由用户在设置页手动导入

## 第二轮迭代（全部完成）

- [x] **历史流量趋势 + 时间范围切换**（今天/近3天/近7天）
  - SQLite `traffic_sample` 按时间桶聚合（5分钟/1小时/4小时自适应），ECharts 折线图
  - 后端 `get_traffic_series` / `get_totals_range` 命令
- [x] **连接时长**：连接明细时间列显示持续时长（首次/末次），悬浮显示详情
- [x] **真实进程图标**：SHGetFileInfo → HICON → DIB → PNG → base64，进程列表显示真实 exe 图标
- [x] **防火墙规则管理**：设置页列出已阻止程序，支持逐条解除
- [x] **系统托盘 + 开机自启**：托盘图标（显示/退出菜单）、关闭窗口隐藏到托盘、开机自启开关
- [x] **工程质量**：ECharts 按需引入（1.8MB→1.3MB）、单实例检测、窗口状态持久化
- [x] GitHub Actions：tag 触发正式发布、手动触发预发布；已推送 `smanx/netscope`

## 第三轮迭代（全部完成）

### 第一梯队：数据可见性
- [x] **实时网速显示**：汇总区上行/下行速度卡 + **每个进程列表中独立显示自己的 ↑上/↓下速度**（相邻快照字节差÷时间间隔，按 PID 计算，事件与轮询紧密到达时沿用上次速度避免闪烁）；详情面板也显示所选进程速度
- [x] **单进程流量趋势**：详情面板显示所选进程自己的折线图（`get_process_series` 按 pid 聚合），复用时间范围切换
- [x] **进程/连接搜索**：进程列表加搜索框；连接明细加域名/IP/归属地搜索框，均即时过滤

### 第二梯队：数据完整性
- [x] **DNS 缓存域名补全**：`DnsGetCacheDataTable` 枚举系统 DNS 缓存域名列表，再用 `DnsQueryW`（`DNS_QUERY_NO_WIRE_QUERY`，只查缓存不发网络包）反查 A/AAAA 记录，建立 IP→域名映射
  - 解决"DNS 缓存命中时 ETW 3008 事件不触发、连接只显示 IP"的问题
  - 启动时刷新一次，之后每 30 秒刷新；不覆盖 ETW 实时采集的新鲜条目
  - 实测一次补全 46 条缓存映射
  - 说明：这是**用户态 DNS 缓存补全**而非 TLS SNI 抓包——NDIS PacketCapture 抓包无进程上下文且全流量开销大，ECH 普及后 SNI 也在失效；DNS 缓存补全以零抓包开销覆盖了主要痛点
- [x] **IPv6 归属地支持**：重写 geo.rs 同时支持 v4/v6 xdb（header 偏移16 的 IPVersion 区分，段索引 14 vs 38 字节，IP 字节序比较），IPv4-mapped 兼容
  - 设置页 IPv4/IPv6 双库独立管理（安装更新/手动加载/移除），手动导入自动按 header 版本归档
  - v6 库 `ip2region_v6.xdb`（约 37MB）从官方源下载，不打包
- [x] **数据保留策略**：设置页可设保留天数（0=永久），启动时和运行时每小时自动 `purge_before` 清理过期流量明细，配置持久化到 `retention.txt`
- [x] **重启后总量/各进程流量不清零**：修复"今天"总上行/总下行**及每个进程的单项流量**重启归零的问题——改用 `max(数据库 24h 累计, 实时内存累计)` 合并到每个进程，数据库每 10 秒刷新；重启后显示持久值、运行中实时值继续推进；速度仍用实时值计算；对 PID 复用做进程名校验避免张冠李戴
  - 注：进程列表现支持"在线/历史"切换，历史视图（`get_historical_processes`）列出所有曾联网进程（含已退出），带累计流量和最后活跃时间

## 第四轮迭代（全部完成）

### 第一梯队
- [x] **历史进程视图**：侧边栏"在线进程/历史进程"切换，历史视图从数据库 `process` 表列出所有曾联网进程（含已退出），带累计流量、最后活跃日期
- [x] **单进程连接历史**：`connection` 表落盘（每 10 秒快照，按 pid+ip+端口+起始时间去重），详情面板"当前连接/历史连接"标签切换；历史连接带域名、归属地反查、时长、流量

### 第二梯队
- [x] **连接时长统计增强**：详情面板显示所选进程的平均连接时长、最长连接时长（`connection_stats` 基于 started_at/ended_at）
- [x] **hosts 文件域名补全**：启动时 + 每 30 秒读取 `%WINDIR%\System32\drivers\etc\hosts`，建立 IP→域名映射，补充 DNS 缓存/ETW 未覆盖的解析

### UI 优化
- [x] 右键禁用浏览器默认菜单（`index.html` + `main.tsx` 全局 `contextmenu` 拦截）

## 第五轮迭代：资源统计页面（全部完成）

新页面"资源统计"（顶部导航第 4 个 tab），统计所有进程的 CPU/内存资源占用。**不含能耗估算**——用户态无驱动无法精确测单进程功耗，因此按约定移除。

- [x] **采集指标**（`power.rs`，每 2 秒采样所有进程，无需驱动/管理员）：
  - CPU 总时长：`GetProcessTimes` kernel+user 累计（100ns 精度，自进程启动）
  - 当前核心数：两次采样 CPU 时间差 ÷ 真实间隔 ÷ 1e7（等效核心数）
  - 当前内存：`GetProcessMemoryInfo` WorkingSetSize
  - 内存占用积分：梯形法 `(上次内存+本次内存)/2 × 间隔`，单位 MB·秒
- [x] **持久化**：SQLite `power_sample` 表（ts/pid/cpu_time_ms/cpu_cores/mem_bytes/mem_integral），随数据保留策略一起清理；实测一次运行 4.3 万条 / 397 进程
- [x] **前端页面**（`PowerView.tsx`）：进程列表（按内存积分/核心数/内存/CPU时长排序）+ 详情面板（三项统计卡）+ 三条曲线（CPU核心数/内存/内存积分）可切换，曲线走数据库、重启后保留
- [x] **资源页时间区间浏览**：顶栏"今天/近3天/近7天"同时作用于网络和资源两页；今天用实时快照，近3天/近7天走 `get_power_totals_range` 数据库聚合（CPU时长/内存积分取区间增量，核心数/内存取区间均值），已退出进程也纳入统计；曲线随区间切换
- [x] 中英文文案、暗/浅主题适配
- [x] **设置页显示数据库信息**：文件大小(含 WAL)、流量记录数、时间跨度、文件路径（`get_db_info` + SQLite 统计）

## 安装包

构建：`npm run tauri build`
产物：`src-tauri/target/release/bundle/nsis/NetScope_0.1.0_x64-setup.exe`（约 3MB）

安装模式 perMachine（装到 Program Files，需管理员），支持中英文安装界面。
**不内置 IP 库**——安装后在设置页手动导入 xdb（见下节）。

## IP 数据库（不打包，可自动下载）

**安装包不包含 IP 库**。所有管理操作都在**设置页**（顶栏"⚙ 设置"按钮进入）：

1. **安装更新（自动下载）**：点击按钮 → 自动从官方 GitHub 下载最新版 `ip2region_v4.xdb` → 校验后安装到 app data 目录并立即加载（需联网；下载失败会显示错误，可改用手动更新）
2. **手动更新（选择文件）**：弹文件对话框选择本地 `ip2region_v4.xdb` → 复制到 app data 目录并立即加载（无需联网）
3. **手动加载**：从 app data 目录重新加载（不弹文件对话框，用于替换文件后重载）
4. **移除**：删除 app data 中的 xdb 并卸载内存中的库

自动下载源（依次尝试，取第一个成功的）：官方 `https://raw.githubusercontent.com/lionsoul2014/ip2region/master/data/ip2region_v4.xdb`，失败时回退到 jsDelivr 镜像 `https://cdn.jsdelivr.net/gh/lionsoul2014/ip2region@master/data/ip2region_v4.xdb`。两者都是同一份官方数据（约 11MB）。
设置页实时显示：加载状态、文件是否存在、文件大小、完整路径。
库文件路径：`%APPDATA%\com.netscope.app\ip2region_v4.xdb`。
格式 `国家|省份|城市|ISP|国家码`，国内城市级精度、含运营商信息。应用启动时自动加载已导入的库。

## 已知限制

- DNS 缓存命中时 ETW 3008 事件不触发，但已通过 DNS 缓存补全（`dns_cache.rs`）缓解——极少数特殊解析（如 DoH、hosts 文件）仍可能只显示 IP。
- IPv6 归属地需用户在设置页手动导入 `ip2region_v6.xdb`（约 37MB，不打包）后才能显示。
- 部分进程已退出时无法反查进程名，显示为 "PID xxxxx"。

## 运行方式（免 UAC）

ETW 内核采集需要管理员权限。为避免每次启动都弹 UAC，采用**计划任务**方案：

### 首次安装（只需授权一次）

```powershell
# 右键"以管理员身份运行"，或普通运行后按提示授权一次
.\install.ps1
```

脚本会：
1. 注册一个"以最高权限运行"的计划任务 `NetScope`
2. 在桌面创建 `NetScope.lnk` 快捷方式（内部调用 `schtasks /run`）

卸载：`.\uninstall.ps1`

### 日常启动（不再弹 UAC）

- **方式一**：双击桌面 `NetScope.lnk` 快捷方式 → 直接以最高权限启动，无 UAC
- **方式二**：双击 `netscope.exe` → 应用检测到已安装任务，自动通过计划任务启动，无 UAC
- **方式三**：未安装任务时双击 exe → 才弹一次 UAC 自我提权（兜底）

### 构建

```bash
npm run tauri build -- --no-bundle
```

> 说明：UAC 是 Windows 安全边界，普通 exe 无法"记住授权"静默提权。计划任务把"需要管理员权限"的部分只授权一次，之后通过已提权的任务启动，这是官方支持且安全的做法。若程序异常退出残留 ETW 会话 `NetScopeEtwSession`，下次启动会自动清理。
