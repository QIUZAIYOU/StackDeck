# StackDeck（栈台）· 产品设计方案

> 状态：方案与界面设计稿阶段，尚未开始编码。
> 界面设计稿在 `design/stackdeck/`，可在 DSH 右侧「设计工作台」里逐屏查看。
> 对标软件的逆向分析在 `D:\Github\REA\uninstalltool\`（笔记 `notes\逆向笔记.md`，脚本 `tools\`，证据 `evidence\`）。

---

## 1. 一句话定位

一个 Windows 上的 Rust 桌面程序：把「装了什么、从哪来的、怎么装进去的、能不能挪个地方、该不该升级、怎么卸干净」这六件事放进同一个窗口。

界面名字叫 StackDeck，中文名栈台。取这个名字是因为所有信息最终都按栈来组织：安装包是一个栈，追踪记录是一份栈，卸载和回滚都按后进先出把改动退回去。

---

## 2. 市面软件调研（本轮联网查过）

检索工具：本会话没有挂搜索工具，改用本机 `dsh-free-search` 插件的 DuckDuckGo HTML / Lite 引擎直连检索（脚本 `tools/search.mjs`）。Bing 在本机出口 IP 上返回空结果，DuckDuckGo 有频率限制，分三次查询取到下列来源。

| 产品 | 做得好 | 缺什么 | 我们怎么取舍 |
| :--- | :--- | :--- | :--- |
| **Total Uninstall** | 「快照对比」路线的代表：安装前拍 A、安装后拍 B，比对出改动；卸载时再拍 C，对比 B 找出残留 | 需要手动来回切换快照，实时性差 | 把 A/B 两次快照做成一条流水线，由安装追踪页自动跑 |
| **Revo Uninstaller / Pro** | 卸载耗尽化：先跑官方卸载器，再按规则扫残留，可勾选逐项删；有「猎人模式」拖窗口定位程序 | 残留判定靠静态规则；商业版 | 用**安装前后快照比对**替代静态规则，规则只作兜底 |
| **Uninstall Tool**（本机对标软件） | 安装追踪（Install Tracker）用**内核过滤驱动**实时记改动；文件与注册表两棵树并排；强制删除、批量删除；中文文案完整 | 只解决卸载，不管升级与安装；Win32 传统界面；追踪必须安装时开启 | 保留追踪思路，把「检查更新 → 下载 → 升级」放进同一套追踪，升级也能回滚 |
| **HiBit Uninstaller** | 有安装监视器（Installation Monitor）、还原点、启动项清理；官网文档说明了监视器的工作方式 | 仍是驱动/服务式监视，需要常驻 | 借它的「还原点 + 监视」组合，但把常驻放到后面阶段 |
| **BCUninstaller** | 批量与静默卸载成熟，识别商店、Steam、UWP 条目，开源 | 残留清除深度不如 Revo；WinForms 界面 | 借来源分类与批量队列 |
| **Geek / IObit Uninstaller** | 一键卸载后清残留的流程短 | 规则黑盒，说不清删了什么 | 删前列清单，每条给出来源 |
| **Winget / Chocolatey / Scoop / UniGetUI** | 包索引、批量升级、架构识别；UniGetUI 把多个包管理器统一到一个界面 | 只认识自己的清单，本地老 exe 看不到；不处理残留 | 把 winget 当来源之一，不当基础 |
| **Windows「已安装应用 → 移动」** | 系统自带，能把部分商店应用直接移到别的盘 | 只支持 MSIX/商店应用，传统 Win32 程序完全不支持 | 这正是我们要补的空白 |
| **Application Mover / Steam Mover 一类** | 早就有「移动已安装程序」的工具，思路是搬目录 + 改注册表 | 只处理注册表字符串替换，不校验、不回滚，遇服务/COM/驱动就废 | 做**带校验与回滚**的迁移，并把不可迁移的情况提前说清 |

结论有三条：

1. **卸载的护城河不在规则库，在追踪记录**：只有知道安装那一步改了哪些文件、写入了哪些注册表键，卸载和迁移才说得清。
2. **升级、卸载、迁移是同一件事的三个方向**：都是「改动一组文件与注册表项，并留下可逆的记录」。所以三者共用一份追踪模型。
3. **移动已安装程序是市场空白**：系统只搬商店应用，老工具只改注册表字符串。这是我们可以做得比现有工具强的地方。

---

## 3. 逆向分析：Uninstall Tool 3.8.2 便携版

完整笔记见 `D:\Github\REA\uninstalltool\notes\逆向笔记.md`。方法：PE 结构扫描、导入表枚举、字符串提取、按 MZ/PE 头切分内嵌 PE。**没有运行样本，也没有反汇编主程序逻辑**。

### 3.1 文件组成

| 文件 | 架构 | 发现 |
| :--- | :--- | :--- |
| `UninstallToolPortable.exe` | x86 | 便携启动壳，只导入 KERNEL32/USER32/SHELL32，字符串里有 `UninstallTool_x64.dat` / `UninstallTool_x86.dat` 与 `name="CRYSTALIDEA.UNINSTALLTOOL"` |
| `UninstallTool_x64.dat` | — | **内嵌真实程序**：6.45 MB，开头就是一枚 PE |
| `UninstallToolHelper.exe` | x86 | 区段名被混淆（`z0tyg8go` / `oc7esfle` / `0.jibmbs`），导入 ADVAPI32 的注册表写接口 |
| `msimg32.dll` | x64 | 导出仍是原版 `AlphaBlend/GradientFill/TransparentBlt`，是**代理 DLL**（DLL 劫持/转发），时间戳 2026-10 晚于主程序 |
| `x64\CisUtMonitor.sys` | x64 | 内核过滤驱动 |

`.dat` 里切出两枚 PE：

1. 偏移 0，6.42 MB —— 主程序，x64 GUI，时间戳 2026-09。
2. 偏移 0x611530，20 KB —— **内核驱动 CisUtMonitor**，native subsystem，导入表全是 ntoskrnl 与 FLTMGR。

### 3.2 驱动 CisUtMonitor：机制已经确认

导入表直接给出了实现方式：

- `FltRegisterFilter` / `FltStartFiltering` / `FltGetFileNameInformation` / `FltGetDestinationFileNameInformation` / `FltParseFileNameInformation` / `FltCloseCommunicationPort` → **文件系统微过滤（minifilter）**，挂 Filter Manager，不是老的 FileSystemFilter。
- `CmRegisterCallback` + `ZwOpenKey` / `ZwQueryValueKey` → **注册表回调**，拦 Registry 操作。
- `PsSetCreateProcessNotifyRoutine` → **进程创建通知**，用来把改动归属到具体安装进程。
- `IoCreateDevice` / `IoCreateSymbolicLink` → 设备名硬编码 `\Device\CiSUToolMonFlt` 与 `\DosDevices\CiSUToolMonFlt`，用户态走符号链接通信。
- 启停模型：调试串 `CisStartMonitor: ObReferenceObjectByHandle FAILED` / `CisStopMonitor: Invalid call`，即「打开句柄 → 启停监视」。
- 驱动自述用途：`CisUtMonitor driver is a part of Uninstall Tool Install Tracker module. It's responsible for tracking of newly created files and Windows Registry items during installation of a tra[cked program]`。

服务名 `CisUtMonitor`，`RemoveService.cmd` 用 `net stop` → `sc delete` → 删 `System32\drivers\CisUtMonitor.sys` → 删注册表，说明它按内核服务方式常驻。

### 3.3 安装追踪的事件模型（可直接对齐）

主程序资源键给出了追踪器的事件类型，与语言文件交叉验证：

| 事件 | 资源键 |
| :--- | :--- |
| 新建文件 | `logEventCreateFile` |
| 新建目录 | `logEventCreateFolder` |
| 重命名文件 | `logEventRenameFile` |
| 重命名目录 | `logEventRenameFolder` |
| 创建注册表键 | `logEventCreateKey` |
| 删除注册表键 | `logEventDeleteKey` |
| 写注册表值 | `logEventSetValue` |
| 进程创建 / 被杀 | `logEventProcessCreated` / `logEventProcessKilled` |
| 删除操作 | `logEventDeleteOperation` |

界面与流程：`InstallTracker/Title`、`TitleAppend`、`btnInstall`、`btnStop`、`btnSave`、`btnSaveLog`、`staticInstallProgress`、`checkMinimize`、`trayIconTitle` + `trayIconMenuProgress` / `trayIconMenuStop`（跟踪时最小化到托盘，托盘菜单里停）、`InstallTrackerMultipleEntries/btnSelect`（一次装多个包让用户挑）、`InstallTrackerCustomEntryDialog`（自定义条目）。

对外入口：`InstallWithInstallTracker` / `InstallWithInstallTrackerShort` / `InstallWithInstallTrackerTip`。

追踪结果的使用：`mnuTracedData` / `mnuTracedDataAsXML` / `mnuTracedDataUndoTracing` / `mnuTracedDataAppend`，列表列 `ListCtrl/columnTraced`，消息 `msgTracedItem`、`msgTracedItemAppended`、`msgForceRemovalDescriptionTraced`。
**追踪数据可导出 XML、可撤销、可追加**——是结构化数据，且允许事后补录。

### 3.4 命令行开关

```
/skip_uac  /cleanup_all  /add_control_panel_icon  /msix_register  /init
/install_service_silent  /uninstall_service  /install  /install_log  /uninstall
/install_from_task_bar  /startup_from_task_bar  /startup  /store_apps  /store_apps_from_task_bar
/dbg_log  /admin  /tasksch  /smbios_dump  /restart
```

对应产品动作：自更新（`/install`、`/install_log`、`/restart`）、服务安装与卸载、清理（`/cleanup_all`）、任务栏启动、商店应用通道、计划任务、硬件指纹（多半用于授权）。
**文件里没有「静默卸载某程序」的开关**，卸载动作走界面或被卸载程序自己的 `UninstallString`。

### 3.5 对我们的要求

1. 追踪必须覆盖上面十类事件，**升级和迁移复用同一条事件流**。
2. 追踪结果要能导出可读 XML、能撤销、能追加；界面要显示「什么时候录的、录了多久、装的哪个包」。
3. 追踪时要有独立进度窗口 + 托盘常驻 + 托盘菜单停止，不挡用户操作。
4. 必须有「没有追踪时怎么办」的路径：强制删除按规则推测，推测部分默认不勾。
5. 实时监视需要 minifilter + 注册表回调；首版走「安装前后快照比对」，实时监视放后续阶段。两条路都产出同一套事件模型的记录，界面上看不出差别。
6. 不学它常驻管理员（`/skip_uac`），提权按需触发并写日志。

---

## 4. 功能矩阵

### 4.1 卸载（对齐 Uninstall Tool，并补强）

| 能力 | 说明 |
| :--- | :--- |
| 官方卸载优先 | 有 `QuietUninstallString` 走静默，否则调 `UninstallString`；记录退出码 |
| 注册表枚举 | `HKLM/HKCU` 的 `Uninstall` 三处视图（含 `WOW6432Node`），标注 64/32 位 |
| 商店与 UWP | 走包管理通道卸载 |
| 安装追踪 | 见 4.5 |
| 残留判定三级 | ①追踪记录命中 ②卸载器路径与发布者一致 ③静态规则推测。规则推测那一级**默认不勾** |
| 强制删除 | 无卸载程序时按追踪清单删：先停服务、卸驱动、结束占用进程；删前可选创建还原点 |
| 批量队列 | 多项串行执行，中途失败停下来问；卸载阶段与清理阶段分开报告 |
| 待删区 | 删除的文件先进 7 天保留区，可从历史恢复 |
| 启动项与进程 | 独立启动项管理页 + 卸载前占用进程检测 |
| 报告导出 | 单程序或整机清单导出 HTML / JSON |
| 删除条目 | 只清注册表 Uninstall 键，供「孤儿条目」用 |

### 4.2 GitHub 更新源自动发现（特色功能）

**线索来源（可信度从高到低）**：

1. 程序自身元数据：`winver` 资源的 CompanyName / ProductName / FileVersion、内嵌 URL、`app-update.yml`（Electron 常见，本机 DSH 就带一份）。
2. 安装目录里的文件：`package.json`、`.git` remote、`LICENSE` 里的仓库链接、更新器配置。
3. 安装包签名主体 + 文件名：与 GitHub 组织名模糊匹配。
4. 卸载登记项里的 `Contact` / `Publisher` / `URLInfoAbout`。
5. 已知清单：维护一份「程序名 → 仓库」的静态映射兜底。

**匹配之后要过三道校验**：仓库存在且能读 Release；本地版本与 Release 的 tag 能比大小；候选资产的结构（`.exe` / `.msi` / `.zip`、x64 还是 arm64、安装包还是便携包）与本机安装形态一致。全过才算「高置信」，界面直说理由；只过一两道标低置信，人工确认。

**额度与节奏**：匿名每小时 60 次，带令牌 5,000 次。默认 6 小时一轮，按「久未核对」与「最近有 release」排队；额度快用完时停在已完成进度，剩下排到下一轮，界面写清「41 / 58，剩下排队」。

**版本与资产**：`prerelease` 不默认选中，`draft` 直接忽略。下载后校验 SHA-256 与代码签名主体是否与仓库发布者一致。

**不自动装**：发现阶段的产物是「待确认的候选源」，用户没点「加入」就不下载、不升级。

### 4.3 升级

「下载 → 校验 → 静默安装 → 比对 → 记录」。升级也写追踪，因此可回滚；旧版安装包留在本地仓库，回滚不联网。需要重启的升级单独标记，装完停在「等待重启」，不擅自重启。

### 4.4 驱动与固件

单独分页：提示 WHQL 签名、问是否创建还原点、可能重启。固件更新走设备自己的通道，只做提醒与记录。

### 4.5 安装追踪（本轮新增，重点）

**目标**：任何一次安装都留下一份能看、能查、能用来删干净、也能用来回滚的记录。

**两条实现路线**（共用同一份事件模型，界面上一致）：

| 路线 | 做法 | 优点 | 代价 |
| :--- | :--- | :--- | :--- |
| A. 快照比对（首版） | 安装前拍快照 A，安装后拍快照 B，diff | 不需要内核驱动；装完离线也能做 | 看不见「装了又删掉」的临时文件；安装耗时 + 30~40 秒 |
| B. 实时监视（后续） | minifilter + `CmRegisterCallback` + 进程通知，逐事件落盘 | 与 Uninstall Tool 同水平，能归因到进程 | 要签名驱动；提权与兼容性成本高 |

**事件模型**（与 3.3 对齐）：`create_file` / `create_dir` / `rename_file` / `rename_dir` / `create_key` / `delete_key` / `set_value` / `delete_key_value` / `process_created` / `process_killed` / `delete_path`。另加我们需要的：`create_service`、`create_scheduled_task`、`create_shortcut`、`env_changed`、`file_association`。

**录制流程**：

1. 选一个安装包（本地 exe/msi，或仓库里的包）。
2. 前置拍快照：6 个目录根 + 4 个注册表根 + 服务 + 计划任务 + 启动项 + 环境变量 + 文件关联。
3. 以子进程方式启动安装程序，附加 `UAC` 提升，记录进程树。
4. 安装程序退出（或用户点停止）。
5. 再拍快照，diff 出改动，写入追踪记录。
6. 展示结果：这份记录就是以后卸载、升级、迁移的依据。

**追踪记录的内容**：安装包（路径、大小、SHA-256、签名主体、版本）、时间戳、耗时、事件列表（类型、路径、属主进程）、初始注册表项值（用于回滚）、事件总数与净增占用。

**使用方式**：卸载时作为「要删什么」的清单；升级/迁移后作为「改了什么」的依据；导出为 XML 供人工检查；可撤销（把这条记录标记为无效）；可追加（把另一次安装的改动并进来）。

**边界**：安装程序自己清理掉的临时文件看不见（路线 A）。UI 直接写清这点，不含糊。

### 4.6 无损迁移（本轮新增，核心难点）

**要解决什么**：把一个已安装的 Win32 程序从 `C:\Program Files\Foo` 搬到 `D:\Apps\Foo`，程序照常启动，卸载照常工作，快捷方式、服务、文件关联、环境变量全都跟着走。

**迁移管线（8 步，每一步都能失败可回滚）**：

| 步骤 | 做什么 | 失败会怎样 |
| :--- | :--- | :--- |
| 1. 可行性评估 | 扫这个程序：是否在跑、是否有服务的 `ImagePath` 指向它、是否装了内核驱动、是否 MSI 安装、是否有 COM 注册、目标盘空间是否够、文件是否被占用 | 评估不过就**不给搬**，并说明原因 |
| 2. 拍快照 | 文件与注册表前后对照用 | 与前一步共用快照引擎 |
| 3. 停相关进程与服务 | 记下原状态，之后按原样拉起来 | 回滚时重启 |
| 4. 搬文件 | 同卷用 `MoveFileEx` 原子改名；跨卷用复制 → 校验哈希 → 删源。保留 ACL、时间戳、属性 | 校验不过就删目标、恢复源 |
| 5. 改引用 | 重写：Uninstall 键（`InstallLocation` / `DisplayIcon` / `UninstallString`）、`App Paths`、`Services\ImagePath`、`Run` / `RunOnce`、COM `InprocServer32` / `LocalServer32`、Shell 扩展、文件关联、计划任务 XML、`.lnk` 快捷方式目标、`PATH` 里的条目 | 任何一条写失败就整体回滚 |
| 6. 重新注册 | 需要 `regsvr32` 重新注册的 DLL、重建服务（`sc config` 改路径）、重建快捷方式 | 同上 |
| 7. 校验 | 目标 exe 存在且签名一致；启动一次目标程序看是否能起来（可关）；读回关键注册表；查服务状态；跑一次 `--version` 类探测 | 校验不过回滚 |
| 8. 写历史 | 记成一次「迁移」操作，含前后路径与改动清单，可一键回滚 | 不影响程序本身 |

**风险与对策**：

- **硬编码路径的程序**（不读注册表、把路径写死在配置或代码里）：这类搬了会崩。对策：迁移后自动试启动；提供「旧路径留一个目录联结（junction）指向新路径」的选项，兼容那些还找旧路径的组件。
- **MSI 安装的程序**：不能简单搬。要么走 `msiexec /fvomus` 改安装源重装，要么直接拒绝并解释。
- **带驱动的程序**：驱动的 `ImagePath` 在注册表里，但驱动加载时按路径找；迁移需要停驱动、改路径、重启。列为「高风险，需重启」，默认不建议。
- **带服务且开机启动**：要改服务路径并验证服务能启动，否则用户下次开机才发现坏了。
- **自动更新器**：某些程序的更新器会把路径写回旧位置，迁移后更新可能失败。记录里标注这类程序。

**与卸载的关系**：迁移之后，卸载清单里所有路径都要跟着变；追踪记录里追加一条「路径迁移」，以后卸载按新路径来。

---

## 5. 技术方案（Rust）

**形态**：Windows 桌面单机程序，一个提权主进程 + 一个常驻托盘的后台进程。实时安装监视需要内核级驱动，属于后续阶段的可选组件。

**界面**：前端 Web 技术栈渲染，后端全 Rust，IPC 传结构化数据。备选 egui（快但排版做不到设计稿密度）与 Flutter/Qt（多一套运行时）。

**关键 crate 候选**（编码阶段逐个实测锁定）：

| 用途 | 候选 | 备注 |
| :--- | :--- | :--- |
| Win32 调用 | `windows` / `windows-sys` | 注册表、服务、进程、任务计划、签名校验 |
| 界面壳层 | `cpui` | CPU 渲染原生界面，单 exe，不依赖 WebView2 |
| 注册表 | `winreg` | 或 `windows` 里的 Reg* |
| HTTP / JSON | `reqwest` + `serde` | GitHub REST |
| 异步运行时 | `tokio` | 核对更新与下载是天然并发 |
| 本地存储 | `rusqlite` | 清单、追踪、历史 |
| 哈希 | `sha2` | 安装包与快照校验 |
| 压缩 | `zip`、`sevenz-rust` | 便携包解包 |
| 日志 | `tracing` | 可导出的操作日志 |
| 错误处理 | `thiserror` + `anyhow` | 错误要变成界面上能读懂的那句话 |
| 文件移动 | `MoveFileExW`（同卷原子） | 跨卷靠复制 + 校验 + 删除 |

**核心模块**：

1. **清单引擎**：枚举注册表、商店包、追踪记录里登记但无注册表项的程序，归并去重。
2. **快照引擎**：给定根集合拍带哈希快照；增量 + 并行。
3. **追踪器**：产出统一事件流；支持快照比对（首版）与实时监视（后续）。
4. **引用改写器**（迁移用）：扫描一个程序涉及的所有「路径引用」位置，做替换并记录旧值。
5. **卸载引擎**：状态机，步骤可中断、可重试、可逆。
6. **更新核对器**：源队列、额度管理、版本比较、资产匹配、下载校验。
7. **发现器**：线索提取 + 仓库匹配 + 置信度打分，要有评测集。
8. **仓库**：安装包存储与索引。
9. **任务队列**：所有有副作用的操作进队列，同一时刻只允许一个写操作。

**数据放在哪**：`%LOCALAPPDATA%\StackDeck\`（可改），内含 `db.sqlite3`、`traces/`、`snapshots/`、`logs/`、`repo/`（默认 `D:\StackDeck\repo`）。令牌进系统凭据管理器，配置文件里只留占位。

---

## 6. 界面设计

### 6.1 设计主张

- **给谁用**：装了几百个程序、又不敢乱删的 Windows 用户。他最想确认的是「这条东西是不是该删」「这个程序能不能挪」。
- **最值得记住的画面**：左边程序清单，右边这份程序的追踪树——被划掉的条目原样留着，因为默认保留。
- **配色与字族**：机柜深绿做左栏（`#0D1A16`），浅灰纸面做内容底（`#ECEFEF`），信号绿只给存活状态和主操作（`#0F9B6E`）。版本号一律等宽字体。Windows 平台用 Segoe UI Variable，圆角 6–13px，两层轻影。
- **深色主题**：内容底 `#0B1310`，面板 `#111B17`，次级面 `#16221D`，正文 `#EAF2EE`，弱化文字 `#94A79D`，描边 `#23352D`。信号绿在深色下换成适配暗底的文字色 `#5FDFB3`，主操作按钮用 `#4AD3A2` 配深色字，警告和危险状态分别换成 `#E2AB55` 与 `#F08B7F`。左栏保持机柜深绿并压暗到 `#070E0C`。设置 → 外观可选跟随系统、浅色、深色，默认跟随系统；选择写入本机设置，首帧前套用，安装与卸载小窗跟随系统主题。

### 6.2 界面清单

设计稿在 `design/stackdeck/`，共 **24 屏**，共用 `tokens.css` / `app.css` / `icons.svg`，左栏与顶栏抽成组件（`components/rail.html`、`components/topbar.html`），屏与屏之间是真实跳转。`scripts/build-ui.mjs` 会把它们展开到 `ui/`；`notify.html` 是独立提醒窗口，自带内联样式与脚本，不注入主界面 runtime。

| 屏 | 作用 | 覆盖的关键状态 |
| :--- | :--- | :--- |
| `all.html` 全部软件 | 主界面：统计条、五类筛选、程序列表、右侧详情 | 有更新 / 已最新 / 未追踪；详情含更新与卸载入口 |
| `updates.html` 可更新 | 更新队列，跨来源去重与排序 | 稳定版 / 预发布 / 已下载 / 未下载；行内下载进度、批量更新与结果弹窗 |
| `install.html` 安装中心 | 从本地仓库或本地安装包带追踪安装 | 仓库待装清单、搜索、安装计划、捕获安装与追踪记录 |
| `uninstall.html` 卸载与残留 | 卸载与残留扫描主界面 | 有卸载器 / 已追踪 / 未追踪；登记信息与残留检查 |
| `capture.html` 已合并 | 跳转到安装中心 | 兼容旧入口 |
| `migrate.html` 无损迁移 | 可行性评估 → 迁移计划 → 执行 | 原安装目录名开关（默认开启）、旧路径目录联结（默认关闭）、跨卷迁移与回滚 |
| `migrate-progress.html` 迁移进度与结果 | 迁移弹窗四态 | 进行中 / 完成摘要卡片 + 步骤时间线 / 失败复制日志 / 保留联结与警告 |
| `installers.html` 安装包仓库 | 本地安装包的存放、校验与重装 | 仓库就绪 / 签名状态 / SHA-256 / 带追踪重装 |
| `sources.html` 更新源 | GitHub / Winget / Chocolatey / Scoop / 网页五类更新源 | 全部面板搜索、核对状态、网页源绑定与下载进度 |
| `discover.html` 已合并 | 跳转到更新源 | 兼容旧入口 |
| `drivers.html` 驱动与固件 | 风险更高的一层 | 可升 / 缺驱动 / 无 WHQL 签名 / 固件 |
| `activity.html` 活动记录 | 操作流水 | 全部 / 升级 / 卸载 / 录制 / 失败 + 搜索 |
| `history.html` 历史与回滚 | 操作存根与还原点 | 可回滚 / 已回滚 / 不可回滚 + 搜索 |
| `settings.html` 设置 | 分组设置，含外观主题、真实可保存设置项与设置搜索 | 更新源核对、Winget 预发布、提醒位置与停留时间、更新检查 |
| `update-progress.html` 更新进度与结果 | 设置页与更新列表的更新状态 | 下载（有/无总大小）/ 已下载待安装 / 失败重试 / 结果弹窗 |
| `notify.html` 桌面更新提醒 | 独立无边框提醒窗口（372×118） | 标题、正文、来源计数、点击查看可更新列表、悬停暂停自动关闭 |
| `release.html` 发布说明 | 单个版本详情 | 版本差异、资产表、升级步骤 |
| `dialogs.html` 对话框集 | 关键弹层 | 卸载确认 / 残留确认 / 强制删除 / 批量升级 / 添加源 / 迁移确认与未完成 / 更新结果等 14 个 |
| `states.html` 空态与异常 | 边界情况 | 全部最新 / 没发现源 / 无权限 / 额度用完 / 卸载被拒 / 迁移不可行 / 更新失败 / 迁移回滚 / 桌面提醒 |
| `tasks.html` 当前任务 | 标题栏任务面板叠加示例 | 进行中 / 已完成 / 步骤进度 |

**StackDeck 自己的安装程序**（640×440，独立窗口，走 `installer.css`，不套主界面的左栏）：

| 屏 | 作用 |
| :--- | :--- |
| `installer-welcome.html` | 第一步：安装位置输入、选择文件夹（自动补 `\StackDeck` 并创建）、覆盖安装说明与四种模式提示 |
| `installer-progress.html` | 安装进行中：四步清单、进度条、阶段与「关闭窗口不会停止安装」提示 |
| `installer-finish.html` | 装好了：版本与路径、三条说明、「启动 StackDeck」与「关闭」（不再自动启动） |
| `installer-error.html` | 没装成：失败原因、「重试」与「关闭」；旧安装不被替换 |

安装程序使用当前的 `installer-ui/ui/index.html` 四视图实现；不再有独立的安装选项页和独立卸载界面。卸载 StackDeck 走系统卸载，卸载其他程序在应用的「卸载与残留」页面完成。

头栏用 `desktop windows 640x440`，右侧留出 120px 给系统窗口按钮。

### 6.3 五条界面规则

1. **删之前必须列清单**。任何会删文件、写注册表、装内核驱动的操作，先给一个能看清后果的确认框，并说明每条来源。
2. **可信度可见**。追踪过的和靠规则猜的，用不同标签、不同默认勾选，不混在一起。
3. **不可行就说不可行**。迁移评估不过、卸载没有卸载程序、源匹配不到，界面直说原因，不给一个点了会坏的按钮。
4. **失败给退路**。错误态必须带可复制的错误码和至少一个能走通的按钮。
5. **改动可逆**。升级、卸载、迁移都进历史，都能按当时的清单退回去。

---

## 7. 分期路线

| 阶段 | 目标 | 产出 |
| :--- | :--- | :--- |
| M0 骨架 | 清单枚举 + 来源分类 + 详情页 | 能把本机 412 个程序读出来并分类 |
| M1 卸载 | 官方卸载 + 快照比对 + 残留确认 + 待删区 | 卸载能力对齐 Uninstall Tool 的日常路径 |
| M2 追踪 | 捕获安装、追踪记录、XML 视图、强制删除 | 覆盖 Uninstall Tool 的全部卸载能力 |
| M3 更新 | GitHub 源、版本比较、资产下载与校验、升级队列 | 特色功能可用 |
| M4 自动发现 | 线索提取、置信度打分、评测集 | 特色功能完整 |
| M5 迁移 | 可行性评估、引用改写器、校验与回滚、目录联结 | 无损迁移可用 |
| M6 回滚与仓库 | 本地仓库、历史回滚、系统还原点 | 升级、卸载、迁移都可逆 |
| M7 驱动与外壳集成 | minifilter 实时监视、驱动分页、资源管理器扩展 | 对标其 ShellExtension 与实时追踪 |

---

## 8. 已知风险与待定项

- **GitHub API 额度**：源多了必然撞匿名上限，令牌是必选项不是选配。
- **发现准确率**：模糊匹配会误判，需要本机实测数据定期回归，低置信必须人工确认。
- **追踪路线 A 的盲区**：装完就删的临时文件看不见。要在 M2 用真实安装包验证，并把盲区写进界面。
- **迁移的风险面最大**：硬编码路径、MSI、驱动、COM、更新器都是坑。对策是「评估不过就不给搬」+「迁移后试启动」+「旧路径目录联结」+「全流程可回滚」，并且首版只对**评估通过的白名单形态**放行。
- **系统还原点与待删区**：额外占磁盘，设置里要给占用显示与清理入口，默认保留 7 天。
- **更新源被投毒**：只校仓库名不够，必须校签名主体与仓库发布者一致，不一致拒绝自动升级。
- **未决**：自动检查默认间隔 6 还是 12 小时；是否接 winget 作为升级通道；实时监视驱动是否值得做（签名成本）。

---

## 9. 本阶段的交付物

- 本方案文档（本轮更新：联网调研、逆向分析、安装追踪、无损迁移、安装程序界面）。
- `D:\Github\REA\uninstalltool\`：逆向分析证据与笔记。
- `design/stackdeck/` 里的 24 屏界面设计稿：20 屏主界面与弹层、4 屏安装程序。
- 没有写任何开发代码。
