# Komi Store 借鉴与 StackDeck「发现」板块方案

> 参考仓库：`https://github.com/komi-store/komi-store`（本地浅克隆 `D:/Github/komi-store-ref`，提交 `2870275f5f8b134035e01f9a43738dbe7f14ca57`，2026-12-29）  
> 目标仓库：`D:/Github/SoftwareManager`（StackDeck v1.29.9）  
> 性质：方案与设计稿，不含 Komi 源码拷贝；后续实现独立写在 Rust/Tauri 与现有 UI 体系内。

## 1. 结论先行

Komi Store 值得借鉴的不是它的 Kotlin/Compose 界面，而是三套机制：

1. **发现货架**：把 GitHub Release 变成可逛的上新、热门、主题和合集，而不是只围绕本机已装软件找更新。
2. **版本与资产选择**：同一仓库多版本、多平台、多架构、多安装包时，先选版本再选资产，默认选中与本机匹配的安装包。
3. **镜像优先、直连回退、断点续传、校验后安装的下载链路**：镜像只是加速，不能成为新的信任根。

StackDeck 已有本机软件清单、GitHub/Winget/Chocolatey/Scoop/网页更新源、安装包仓库、安装追踪、卸载残留、安装向导和更新队列。因此新增板块应定位为：

**「软件发现」= 发现页 + 软件详情页 + 收进更新源/合集 + 复用现有下载与安装链路。**

不另起一套安装器，不引入云端账号，不做应用内评论/翻译/社交。

## 2. Komi Store 源码审阅笔记

### 2.1 发现与浏览

- `feature/home`：`HomeCategory` 只有 `TRENDING / HOT_RELEASE / MOST_POPULAR`，首页按三个榜单切换，支持平台筛选、网格/列表切换、分页加载、下拉刷新、隐藏已看仓库、长按操作和收藏/星标状态叠加。
- `feature/feed`：`FeedCategory` 用 topic 归类（AI、Privacy/Security、Networking、Media、Social、Reading、Tools），支持 `All`、主题筛选、平台筛选、分页、离线缓存和旧缓存兜底（`FeedRepositoryImpl` 在首页请求失败时先读 stale cache，再读随包离线 feed）。
- `core/domain/.../DiscoveryPlatform`：`All / Android / Macos / Windows / Linux / Ios`，允许只展示某个平台的发布。
- 结论：Komi 的“发现”不是搜索框，而是**有状态的货架**：榜单 + 主题 + 平台 + 已看/已装/收藏过滤。

### 2.2 版本、资产与详情

- `feature/details`：`DetailsState` 同时保存 `selectedRelease`、`selectedReleaseCategory`（默认 STABLE）、`filteredReleases`、`latestStableRelease`、`installableAssets`、`allReleases`、`platformReleases`、`releaseLines`、`mergedChangelog` 等；详情页把发布亮点、README、版本选择、资产、安装日志、签名警告、降级警告和安装进度放在同一状态机里。
- `docs/agents/releases-and-assets.md`：资产匹配先按所有权过滤，再按 glob、stem，再按主版本；同一仓库有多个应用时用 `ReleaseLines` 区分；安装包选择由“本机平台优先”的最新发布驱动。
- 结论：资产不是“release 里的第一个附件”，而是**带平台/架构/版本语义的候选列表**。StackDeck 当前 `GithubSource` 只存单个 `asset / asset_url / asset_sha256`，发现板块需要额外的候选资产列表，但最终仍落到更新源的单个选中资产。

### 2.3 下载镜像系统

- `core/data/.../mirror/BundledMirrors.kt`：内置直连 + `fastly.jsdelivr.net`（仅 raw 文件）+ 多个社区代理模板；每个镜像声明 `trafficKinds`，即哪些流量可以走镜像。
- `MirrorRepositoryImpl`：镜像目录有 1 小时缓存，偏好支持“直连 / 选中某个 / 自定义模板”，并可测速。
- `MirrorRewriter`：只处理 GitHub 域名；把 `{url}` 直接替换，或把 `{owner}/{repo}/{ref}/{path}` 拆开代入；区分 `RELEASE_ASSET` 与 `RAW_FILE`。
- `MultiSourceDownloaderImpl`：先走当前镜像，失败后回落直连（`bypassMirror = true`）；若当前镜像不支持该流量类型则直接直连。
- 结论：镜像机制本身可借鉴，但**社区镜像默认不启用**。StackDeck 应提供“官方直连 + 可选社区模板 + 用户自定义模板”，并坚持校验。

### 2.4 下载与安装编排

- `DefaultDownloadOrchestrator`：默认最多 3 个并发下载，队列轮询；有失败/暂停/取消/完成等阶段；负责登记安装追踪、资产来源过期重取（`AssetSourceRefetcher`）、digest 校验和孤儿 `.part` 回收。
- `PartialDownload`：`.part` 与 `.part.meta` 成对；meta 记录 `assetId / digest / size`，决定能否复用断点；支持 `Content-Range` 解析。
- `MultiSourceDownloaderImpl` 在镜像失败时不会把第三方镜像错误当成最终失败，而是直接回直连再试。
- 结论：StackDeck 现有 `updates::download_asset_with_progress` 只有单镜像前缀 + 单次下载，没有候选镜像切换、没有 `.part.meta`；这部分是最值得升级的底层能力。

### 2.5 其他可借鉴点

- `feature/apps`：更新检查的“已存匹配”优先（`latestReleaseId`、`latestAsset*`），只有存储匹配缺失或下载失败时才重新查 release；减少 API 消耗。
- `feature/favourites` + 收藏/已看/隐藏：本地集合与浏览状态，能让发现页越用越像自己的货架。
- `TweaksRepository`：把主题、安装器类型、更新周期、是否包含预发布、发现平台、翻译、外部导入等做成细粒度开关；StackDeck 只取与发现/下载相关的少数字段，不扩成第二个设置中心。
- `core/data/network` 的 rate limit / fallback / proxy / cache：与现有 StackDeck 的 GitHub 令牌、代理设置和本地数据目录相容，后续复用现有下载代理即可。

## 3. StackDeck 适配蓝图

### 3.1 导航与页面

- 侧栏新增分组 **「逛一逛」**，唯一入口 **「软件发现」**，路由 `discover.html`；原来的 `discover.html` 是“已合并至更新源”的跳转页，直接替换为新页面。
- 软件详情页路由 `discover-app.html`，作为设计稿样例；实现时可以扩展现有 `release.html` 的“版本差异 + 资产表 + 来源”结构，或让新页面复用同一套组件，避免重复维护两套发布详情。
- 现有「猜仓库」继续留在更新源页，服务已安装软件；发现页服务“还没装的软件”，两者不合并、不抢语义。

### 3.2 页面信息架构（与设计稿一致）

**软件发现页**：

1. 顶栏下方是榜单切换：`最近发布 / 本周热门 / 冷门好物`；右侧是搜索和本机平台标记 `Windows x64`。
2. 主题筛选 chips：全部 / 效率 / 系统 / 文件 / 网络 / 影音 / 开发；另有 `隐藏已安装`。
3. 主栏首屏是“本周精选”Hero（PowerToys 样例）：应用图标、仓库、一句描述、三个亮点、stars/版本/日期、`查看发布与安装包` 和 `收进合集`。
4. 下方是 2 列软件卡片：名称、仓库、描述、主题标签、stars、版本与日期、本机状态、`看发布`、`收进合集`。
5. 右侧栏：`我的合集`（装机必备/效率工具/开发环境/影音转码 + 最近看过）与 `下载镜像`（官方直连、jsDelivr、社区模板、自定义模板、测速、当前选择）。
6. 底部强调“先校验再安装”，镜像只加速。

**软件详情页（样例 PowerToys）**：

1. Hero：图标、名称、仓库、许可证、平台、stars、版本、安装包大小、发布日期。
2. 左侧：`本版更新`（版本对比 + 发布说明要点）、`选择安装包`（x64/ARM64/MSI/便携包，默认推荐本机匹配项）、`README`（仓库原文节选）、`历史版本`。
3. 右侧：`这个发布`（仓库/许可证/标签/平台/合集）、`下载与校验`（当前资产、下载源、镜像策略、断点续传、SHA-256、代码签名）、`下载并安装会做什么` 五步追踪。

### 3.3 数据来源与刷新策略

- **首批目录**：内置一份 `discovery_catalog.json`（仓库、显示名、简介、主题、图标/配色、推荐标签），避免首次打开空白，也避免全站 GitHub Search API 配额压力。目录内容由维护者审核，仓库地址必须是 `owner/repo` 白名单格式。
- **发布刷新**：复用现有 GitHub 请求能力与令牌（`updates::fetch_releases` / `features::github_token_status` 等），按仓库拉最新 release；默认 6 小时 TTL，可手动 `换一批/刷新` 强制刷新；请求带 ETag/If-None-Match，403/限流时保留旧缓存并显示“上次核对时间”。
- **不改写原文**：release body 与 README 保存原文；UI 只做 Markdown 渲染与安全清洗，不在本地“翻译摘要”。
- **缓存分两层**：`discovery.json` 存目录、release 摘要、资产列表、README 片段、`fetched_at`；`Db` 只存用户状态（合集、已看、隐藏、收藏、已加入更新源的绑定）。避免每次刷新都重写大 JSON。
- **不新起后端**：在 `crates/stackcore/src/discovery.rs` 实现纯逻辑与抓取，在 `src-tauri/src/lib.rs` 暴露命令；沿用 `util::quiet_command` 与现有 GitHub 网络实现。

### 3.4 排序与榜单（第一版可解释规则）

不引入黑盒推荐模型，规则公开、可在设置里调整：

- **最近发布**：`published_at` 降序；同日按仓库名升序。
- **本周热门**：近 14 天内发布、stars 达到门槛（例如 ≥40k）且版本可安装，按“发布日期新鲜度 + stars 分段”排；第一版用目录里的 stars 快照，后续再做每日 star 增量。
- **冷门好物**：近 30 天发布、stars 在 5k–40k 之间、且存在 Windows 资产；按发布日期降序。
- 过滤：隐藏已看/已安装（可选）、主题、合集、平台、预发布（默认排除）、已加入更新源的仓库不再在卡片里重复主推，但保留“已在更新源”状态。

### 3.5 后端数据模型（拟新增）

在独立缓存 `discovery.json` 中：

```rust
pub struct DiscoveryCatalog {
    pub repos: Vec<DiscoveryRepo>,          // repo、display_name、description、topics、stars、tone/icon、featured
    pub fetched_at: u64,
    pub etag: String,
}
pub struct DiscoveryRepo {
    pub repo: String, pub display_name: String, pub description: String,
    pub topics: Vec<String>, pub stars: u64, pub license: String,
    pub icon: String, pub tone: String, pub collections_hint: Vec<String>,
}
pub struct DiscoveryRelease {
    pub repo: String, pub tag: String, pub name: String, pub body: String,
    pub prerelease: bool, pub published_at: String,
    pub assets: Vec<DiscoveryAsset>,
}
pub struct DiscoveryAsset {
    pub id: u64, pub name: String, pub size: u64, pub download_url: String,
    pub content_type: String, pub sha256: String,
    pub platform: String,   // windows | macos | linux | android | unknown
    pub arch: String,       // x64 | arm64 | x86 | any
    pub recommended: bool,
}
```

在 `Db` 中（带 `#[serde(default)]`，保持旧数据可读）：

```rust
// 用户状态，体积小，随现有 store 保存
pub struct DiscoveryState {
    pub collections: Vec<Collection>,      // id, name, item_repos
    pub seen: BTreeMap<String, u64>,       // repo -> last_seen_at
    pub hidden: Vec<String>,
    pub saved: Vec<String>,
    pub last_feed_refresh: u64,
}
```

`Collection { id, name, repos }`；首次启动给 3–4 个示例合集（可为空），不强行写入用户数据。

### 3.6 后端命令（拟新增，命名与现有一致）

| 命令 | 作用 | 复用/注意 |
| --- | --- | --- |
| `discovery_feed(query, limit, cursor)` | 返回榜单、主题、合集过滤后的卡片 | 先用缓存，必要时异步刷新 |
| `discovery_refresh(force)` | 拉目录/最新 release/资产 | 复用现有 GitHub 令牌与限流策略 |
| `discovery_detail(repo, tag)` | 返回 release 列表、当前版本、README、资产 | 带 15 分钟内存缓存；失败保留上次 |
| `discovery_save_item(repo)` / `discovery_hide_item(repo)` / `discovery_mark_seen(repo)` | 收藏/隐藏/已看 | 写 `Db`，不触碰安装状态 |
| `discovery_collection_upsert(id?, name, repos)` / `discovery_collection_delete(id)` | 合集管理 | 本地集合，不做云同步 |
| `discovery_add_to_source(repo, program, asset_id?)` | 把发现项写入 GitHub 更新源并选好资产 | 复用 `updates::upsert_source` / `add_source` 逻辑，不新增来源类型 |
| `discovery_install(repo, tag, asset_id)` | 下载并安装选中资产 | 复用现有下载、校验、安装器、追踪与历史 |
| `mirror_list` / `mirror_probe` / `mirror_set` | 镜像列表、测速、选择 | 升级 `settings.mirror_url` 为镜像数组并兼容旧值 |

> 现有 `updates.rs` 的 `GithubSource` 已包含 `asset_sha256`、`release_notes`、`asset`、`asset_url`；发现页选中资产后可直接构造一条 `GithubSource`（`local_version` 可为空表示尚未安装），再走 `download_update` / `run_upgrade` 的既有分支。不要在发现页另写一套安装器。

### 3.7 下载链路的升级点（最关键）

当前 `download_asset_with_progress` 只有一个 `settings.mirror_url` 前缀，且没有失败切换。建议：

1. 将 `mirror_url: String` 兼容迁移为 `mirrors: Vec<MirrorConfig>`；旧值非空时视为一个自定义镜像，优先级低于官方直连。
2. `MirrorConfig { id, name, template, kind: Official|Community|Custom, traffic: ReleaseAsset|RawFile, enabled, priority }`；模板支持 `{url}` 与 `{owner}/{repo}/{ref}/{path}`。
3. 下载流程：按优先级尝试启用的镜像（只对 GitHub 资产域名），失败或 4xx/5xx 时换下一个，最后回直连；**第三方镜像不附带 GitHub Authorization**（沿用现有注释里的安全约束）。
4. 断点：`<safe-name>.part` + `<safe-name>.part.meta`，meta 至少包含 `asset_id`、`sha256`、`size`；只有 digest/assetId/size 对得上才复用，否则丢弃重下；解析 `Content-Range`。
5. 校验：下载完成后用 `GithubSource.asset_sha256` 或新资产的 `sha256` 对照；失败则丢弃 `.part` 并回直连重试一次，再做 Authenticode 校验（沿用现有 `verify_signature` 设置）。
6. 并发：沿用现有任务模型加最多 3 个下载槽；暂停/取消/重启恢复在安装中心的 `tasks` 界面展示。

### 3.8 安全与信任边界

- 镜像只做传输加速，不获得 GitHub 令牌，不改写 `release_notes`，不发布更新源元数据。
- 资产 URL、文件名、digest 只来自 GitHub Release 响应；文件名做路径分隔符清理，禁止 `..` 与绝对路径。
- 任何镜像响应在 `sha256` 不匹配时丢弃，不进入安装器；`unsigned_policy` / `verify_signature` 继续生效。
- README / release body 渲染用现有 Markdown 安全策略，禁止脚本与外部表单；链接打开前走 `open_external_url`。
- 目录中的仓库白名单校验 `owner/repo` 格式；不把用户输入的任意 URL 当目录源。

### 3.9 设置项映射

只在现有设置页增加一个小节“发现与下载”，不复制 Komi 的全部 Tweaks：

- `discovery.show_prerelease`（默认关）
- `discovery.hide_seen`（默认关）
- `discovery.hide_installed`（默认关）
- `discovery.refresh_hours`（默认 6，可选 6/12/24/关闭）
- `download.mirror_preference`（直连 / 指定镜像 / 自定义模板）
- `download.concurrency`（默认 3，范围 1–4）
- 复用现有 `proxy_url`、`verify_signature`、`unsigned_policy`、`prerelease_policy`；发现页不再单独造一套。

## 4. 与现有功能的关系

- **更新源页**：发现页点“收进合集/加入更新源”后写回 `GithubSource`；更新源页继续负责已绑定源的核对、资产替换和定时检查。
- **安装中心 / 任务**：`discovery_install` 走同一任务通道，显示在安装中心与任务面板；不新建进度协议。
- **安装包仓库**：下载完成的文件继续进本地仓库，保留现有 `repo` 索引、SHA-256、签名显示和容量上限。
- **更新队列 / 历史**：`GithubSource` 的 `download_ready`、`HistoryEntry` 和追踪记录继续复用；发现页只是新的入口。
- **卸载/迁移/驱动**：不受影响，不读写这些数据。
- **设置页**：新增发现与下载小节；旧 `mirror_url` 自动迁移，不破坏已有用户配置。

## 5. 实施阶段

| 阶段 | 内容 | 产出与验收 |
| --- | --- | --- |
| P0 设计与方案（本轮） | 方案文档 + `discover.html` + `discover-app.html` + 侧栏入口 | `node scripts/build-ui.mjs`、`check-ui`、`check-no-flash` 通过；浏览器可打开两页，筛选/合集/镜像/资产选择可交互 |
| P1 发现数据层 | 内置目录、`discovery.json`、抓取与缓存、`discovery_feed/detail/refresh` | 断网时展示缓存与“上次核对”；GitHub 403 不崩；同一仓库不重复展示 |
| P2 发现到安装 | `discovery_add_to_source`、`discovery_install`、资产选择、追踪 | 从发现页成功加入更新源并安装；`HistoryEntry` 与任务记录可见；失败可回滚/重试 |
| P3 镜像与断点 | 多镜像数组、探测、失败回退、`.part.meta`、digest 校验 | 模拟镜像 500/超时自动回直连；中断后续传不重复下载；digest 不匹配丢弃 |
| P4 合集与设置 | 收藏/合集/已看/隐藏、设置小节、i18n、空态/限流态 | 刷新/重启后用户状态保留；英文界面文案可翻译；现有 24 屏回归通过 |

## 6. 风险与取舍

- **GitHub API 配额**：发现目录不能每次打开都全量抓 100 个仓库；用内置目录 + 分页刷新 + ETag + 6 小时 TTL，首次只抓可见页，必要时用令牌。
- **社区镜像安全**：不默认启用；只作为用户可选项，且校验与签名不变。
- **同名/同仓库多应用**：第一版按“一个仓库一个主软件”处理；后续如遇 monorepo 再引入 Komi 的 release line/asset ownership 逻辑，不提前复杂化。
- **README 渲染**：先做纯文本/Markdown 基础渲染；图片只允许 https 且走现有缓存/代理，避免页面打开时无界请求外部资源。
- **信息架构**：发现页是“还没装的软件”，更新源页是“已跟踪的软件”；两者边界要在文案和空态里说清楚，避免用户以为重复检查。

## 7. 本轮设计稿文件

- `design/stackdeck/discover.html`：软件发现主屏（替换旧跳转页）。
- `design/stackdeck/discover-app.html`：PowerToys 软件详情样例。
- `design/stackdeck/components/rail.html`：新增「逛一逛 / 软件发现」侧栏入口。
- `design/stackdeck/app.css`：新增 `.disc-*` 样式，全部使用现有主题变量，支持浅色/深色。
- `design/stackdeck/page-settings.json`：登记 `discover-app.html` 画布。

## 8. 参考源码清单（Komi Store）

- `feature/home/.../HomeState.kt`、`HomeViewModel.kt`、`HomeCategory.kt`
- `feature/feed/.../FeedState.kt`、`FeedViewModel.kt`、`FeedRepositoryImpl.kt`、`core/domain/.../FeedCategory.kt`
- `feature/details/.../DetailsState.kt`、`feature/details/data/repository/DetailsRepositoryImpl.kt`
- `core/data/src/commonMain/kotlin/zed/rainxch/core/data/mirror/BundledMirrors.kt`、`MirrorRepositoryImpl.kt`
- `core/data/src/commonMain/kotlin/zed/rainxch/core/data/network/MirrorRewriter.kt`
- `core/data/src/commonMain/kotlin/zed/rainxch/core/data/download/MultiSourceDownloaderImpl.kt`、`PartialDownload.kt`
- `core/data/src/commonMain/kotlin/zed/rainxch/core/data/services/DefaultDownloadOrchestrator.kt`
- `docs/agents/releases-and-assets.md`

## 9. 本轮已实现（2026-12-29）

- 合并「安装中心」与「安装包仓库」为「安装与仓库」：单一侧栏入口，内部「安装 / 仓库管理」页签；旧 `installers.html` 跳到 `install.html#repo`。
- 新增 `crates/stackcore/src/discovery.rs`：内置 11 个候选仓库的摘要与主题信息，缓存 `discovery.json`，提供 `discovery_feed / discovery_refresh / discovery_detail / discovery_add_source`。
- 发现页前端接入真实数据：榜单、主题、合集、搜索、隐藏已装、收藏标记、镜像状态展示、手动刷新；详情页展示真实版本、发布说明、资产、README 与 SHA-256，并可把选中资产写入 GitHub 更新源。
- 尚未实现：多候选镜像与延迟探测、`.part.meta` 断点续传、发现页直接下载并安装、合集的云端/复杂分类管理；继续按 P2–P4 推进。
