<div align="center">

# oaic

**自用 Windows 聚合音乐客户端，当前处于开发阶段**

基于 Tauri 2 + React 19 + Rust，聚合网易云音乐与 QQ 音乐。播放、账号凭据、业务存储和网络协议由 Rust 承担。

M1 已完成验收，M2 编码完成并等待里程碑复验。M3 播放核心计划内编码已完成，真实混合队列连续播放仍待验收；M4 已接入网易云账号资料、个人歌单、收藏、最近播放和账号隔离的本地镜像，账号卡片、音量、本地歌单、最近播放、显式跨来源关联、账号受限状态及未登录默认本地歌单已验收。M5 下载、缓存、限速、目录定位与个人库导入导出已验收。M6 的 SMTC 元数据、进度、系统按钮和封面已验收；媒体面板应用名显示留待打包或 AUMID 注册阶段复验。

| 项目信息 | 值                |
| -------- | ----------------- |
| 应用名称 | `oaic`            |
| 应用标识 | `io.ncs.oaic`     |
| 当前版本 | `0.2.0`           |
| 构建平台 | Tauri 2 / Windows |
| 开源许可 | MIT               |

[![Tauri](https://img.shields.io/badge/Tauri-2-blue?style=flat-round&logo=tauri&logoColor=white)](https://tauri.app)
[![React](https://img.shields.io/badge/React-19-61DAFB?style=flat-round&logo=react&logoColor=black)](https://react.dev)
[![TypeScript](https://img.shields.io/badge/TypeScript-5.6-3178C6?style=flat-round&logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![Tailwind CSS](https://img.shields.io/badge/Tailwind-4-06B6D4?style=flat-round&logo=tailwindcss&logoColor=white)](https://tailwindcss.com)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow?style=flat-round)](LICENSE)

</div>

---

## 特性

|                  |                                                                                |
| ---------------- | ------------------------------------------------------------------------------ |
| **双窗口架构**   | 主窗口 + 托盘弹窗，同一 bundle 按窗口标签分流                                  |
| **音乐工作区**   | 聚合搜索、可用性与 VIP 标记、四类详情、虚拟列表、Rust 播放队列与持久化音量     |
| **个人音乐库**   | 标题栏账号与 VIP 信息、云端/本地歌单、收藏与最近播放、跨来源队列保存与显式关联 |
| **下载与缓存**   | 持久化任务、断点续传、任务管理、全局限速、文件定位、缓存用量统计与安全清理     |
| **系统媒体控制** | Windows 媒体面板显示标题/歌手/专辑/封面/进度，并支持播放、暂停、上一首、下一首 |
| **歌词视图**     | 翻译与罗马音开关、时间偏移、虚拟列表和 Rust 播放进度同步                       |
| **无边框标题栏** | Windows 风格原生菜单（转到 / 编辑 / 帮助），标题栏可拖拽                       |
| **系统托盘**     | 托盘图标 + 自绘弹出菜单，左键显隐主窗口、右键唤出菜单                          |
| **命令面板**     | `⌘K` / `Ctrl+K` 唤起，支持模糊搜索与快捷键提示                                 |
| **设置中心**     | 按通用、外观、播放、下载、系统、账号、诊断、数据分类，支持搜索、记录与设置迁移 |
| **主题切换**     | 系统 / 亮色 / 暗色，独立支持中性、暖红、青绿、蓝紫配色                         |
| **账号与诊断**   | 网易云二维码/短信命令式登录、DPAPI 会话、日志级别与只读日志查看                |
| **业务存储**     | `rusqlite` 版本化事务迁移、迁移校验、外键与 WAL                                |
| **国际化**       | 中英双语，语言可运行时切换                                                     |
| **生命周期钩子** | 阶段化的启动 / 挂载 / 就绪钩子，业务初始化有明确落点                           |
| **跨窗口通信**   | Rust ↔ 前端双向事件通道，托盘可直接唤起主窗口功能                              |

技术底座：**Tauri 2** · **React 19** · **TypeScript** · **Tailwind CSS 4** · **shadcn/ui** · **Radix UI** · **Rust**

---

## 快速开始

### 环境要求

- Node.js ≥ 18
- pnpm ≥ 9
- Rust（stable）
- Tauri 平台依赖（Linux 需 `webkit2gtk` 等，详见[官方文档](https://tauri.app/start/prerequisites/)）

### 安装与启动

```bash
# 安装前端依赖
pnpm install

# 启动开发环境（自动编译 Rust，首次较慢）
pnpm tauri dev
```

### 构建

```bash
pnpm tauri build     # 生成当前用户 NSIS 安装包
pnpm build           # 仅构建前端
```

### 其他命令

| 命令           | 说明                            |
| -------------- | ------------------------------- |
| `pnpm dev`     | 启动前端开发服务器（端口 8888） |
| `pnpm preview` | 预览前端构建产物                |
| `pnpm lint`    | ESLint 检查                     |
| `pnpm format`  | Prettier 格式化                 |

> 浏览器环境下界面可渲染，但托盘、跨窗口、原生能力不可用 —— 这些需 `pnpm tauri dev` 验证。

---

## 项目结构

```
src/
├── main.tsx              # 入口
├── App.tsx               # 根组件：路由装配、Context、跨窗口事件、生命周期触发
├── App.css               # 设计令牌 + 组件类
│
├── components/
│   ├── framework/        # 框架组件
│   │   ├── Titlebar*     # 无边框标题栏
│   │   ├── CommandDialog # 命令面板
│   │   ├── SettingsDialog# 设置弹窗
│   │   ├── AboutDialog   # 关于弹窗
│   │   └── Tooltip
│   ├── music/            # 音乐导航、播放器、队列和搜索控件
│   ├── accounts/         # 账号登录与状态
│   ├── diagnostics/      # 日志设置和只读诊断
│   └── ui/               # shadcn/ui 组件库
│
├── views/                # 页面
│   ├── music/            # 首页、正在播放、曲库、歌单、队列、下载、设置
│   ├── Software / Framework
│   └── TrayMenu          # 托盘菜单
│
├── composables/          # 业务 Hook
│   ├── useTheme          # 主题
│   ├── useI18n           # 国际化
│   ├── useToast          # 轻提示
│   └── useSuperCommand   # 命令注册表
│
├── contexts/             # 全局 Context
├── lifecycle/            # 生命周期总线（阶段：mount / ready）
├── lib/                  # 工具与资源
│   ├── i18n.resource.ts  # 中英文案表
│   ├── window.utils.ts   # 窗口工具
│   ├── editor.actions.ts # 编辑命令
│   ├── logger.ts         # 日志模块
│   └── utils.ts          # cn()
└── shared/               # 共享类型

src-tauri/
├── tauri.conf.json       # 窗口与打包配置
├── capabilities/         # 权限白名单
└── src/
    ├── lib.rs            # 托盘、应用装配与 Rust 命令
    ├── commands/         # 窄命令边界与结构化错误
    ├── domain/           # 统一音乐模型和事件 DTO
    ├── diagnostics/      # 结构化日志与脱敏
    ├── downloads.rs      # 持久化下载调度与断点续传
    ├── providers/        # 网易云音乐、QQ 音乐协议
    ├── security/         # DPAPI 会话库
    └── storage/          # SQLite 连接与版本化迁移
```

---

## 架构说明

### 双窗口模型

配置了两个窗口，**同一份前端代码按窗口标签分流**：

| 窗口   | 用途                                   |
| ------ | -------------------------------------- |
| `main` | 主界面：无边框、可拖拽标题栏、路由内容 |
| `tray` | 托盘弹出菜单：独立小窗、失焦自动隐藏   |

托盘右键 → Rust 侧发出定位事件 → 主窗口计算坐标后弹出托盘菜单；托盘菜单中的操作通过事件反向通知主窗口。

### 生命周期系统

提供阶段化钩子，让初始化逻辑有明确落点：

```
mount（React 挂载完成） → ready（应用就绪）
```

钩子支持优先级排序、一次性执行、卸载函数。同阶段按优先级顺序 `await` 执行，行为可预测。

内置两个阶段对应两个真实触发点（均在 `App.tsx` 的挂载 effect 内按序触发）：

| 阶段    | 时机           | 典型用途                                 |
| ------- | -------------- | ---------------------------------------- |
| `mount` | React 挂载完成 | 注册全局事件监听、启动定时任务           |
| `ready` | 挂载完成后     | 需要窗口就绪才能执行的动作（聚焦、置前） |

需要扩展时，在 `src/lifecycle/types.ts` 的 `LifecycleStage` 联合类型里加阶段，并在合适位置补上 `lifecycle.fire(...)`，`register` / `fire` 的实现无需改动。

### 状态与持久化

- 全局状态用 React Context，value 统一经 `useMemo` 固定引用，避免无关状态引发全量重渲染
- 轻量界面偏好（主题、语言、歌词样式、播放器显示等）持久化到 `localStorage`；账号、本地歌单、跨来源关联、播放队列和后端设置由 Rust 管理
- 弹窗开关状态集中在根组件，通过 Context 下发
- 配置、SQLite、缓存、日志、账号会话、诊断证据、WebView 存储和默认下载目录统一位于可执行文件旁的 `app-data/`

应用从可执行文件位置解析 Rust 数据目录，并通过 `WebviewWindowBuilder::data_directory` 将主窗口与托盘窗口的 WebView 存储固定到安装目录下的 `app-data/webview/`。开发构建也遵循同一规则。安装包限定为当前用户 NSIS，避免数据目录落入不可写的系统安装位置。

默认下载目录会随便携安装位置重新解析；用户手动选择的外部目录和已创建下载任务仍保留各自记录的绝对路径。从旧系统数据目录切换时不会自动复制账号会话、数据库或 WebView 存储，可通过设置导入导出迁移支持的偏好。DPAPI 会话仍绑定当前 Windows 用户，移动到其他用户或其他电脑后不能直接解密。

### 设置与迁移

设置中心统一收录应用级偏好，并按通用、外观、播放、下载、系统、账号、诊断和数据分区。搜索页可定位设置项并查看近期搜索与修改记录。

“设置 → 数据”可导出或导入版本化 `oaic-settings` JSON。文件包含受支持的前端偏好、下载目录与限速、音频效果、全局快捷键和日志级别；不包含账号会话、Cookie、令牌、缓存、队列、歌单或播放历史。导入会校验格式、版本、字段类型和数值范围，后端写入失败时回滚已应用项，成功后重载界面。

### 主题机制

- CSS 变量驱动，所有颜色集中在 `App.css` 定义
- 模式与配色独立：模式可跟随系统，四种配色均提供亮暗令牌
- 切换无闪烁，状态与 DOM 始终一致

### 国际化

- 文案集中在 `src/lib/i18n.resource.ts`，新增文案改一处即可
- 运行时可切换语言，无需重启
- 未命中的 key 会回退为 key 本身，不会崩溃

### 命令系统

命令面板提供两种模式：

- **普通模式** —— 页面跳转、设置打开、重载等常用操作
- **高级模式** —— 输入 `@super` 前缀后执行扩展命令，支持前端动作与 Rust 命令两种执行方式

命令以注册表形式管理，新增命令即插即用。

### 日志

`src/lib/logger.ts` 提供带级别过滤的日志模块：

```ts
import { createLogger } from "@/lib/logger";

const log = createLogger("MyModule");
log.debug("detail", { some: "data" });
log.info("something happened");
log.warn("recoverable problem");
log.error("failed", error);
```

- 输出格式统一为 `[模块:级别]`，带颜色高亮，可按模块检索
- **开发环境**输出全部级别；**生产构建**默认只保留 `warn` / `error`
- 支持子 logger：`log.child("Sub")` → `[MyModule/Sub:info]`

运行时级别可在“设置 → 诊断”修改，会同步到前端控制台和 Rust 文件日志。同页提供只读日志过滤与刷新；账号 Cookie、手机号、验证码和签名 URL 不得进入日志。

---

## 开发约定

### 样式

- **shadcn 组件的样式覆盖请平铺写进 `className`**，由组件内的 `cn()`（`twMerge`）自动合并
- `@layer components` 只用于纯自有元素；该层优先级低于 Tailwind 工具类，覆盖 shadcn 组件会静默失效
- 重复出现 3 次以上的样式组合可收纳为组件类，统一维护在 `App.css`

### shadcn 组件

`src/components/ui/` 由 shadcn CLI 生成，请勿手动修改 —— 会被 `shadcn add/update` 覆盖。全局定制请改 `App.css` 中的设计令牌。

### 权限

Tauri 采用权限白名单机制。新增原生能力时，在 `src-tauri/capabilities/default.json` 中显式声明后前端才能调用。

---

## 许可

[MIT](LICENSE)

界面默认字体为华为 **HarmonyOS Sans SC**，使用官方未修改的 Regular、Medium、Bold 字体文件。来源：
<https://developer.huawei.com/images/download/general/HarmonyOS-Sans.zip>；字体许可证保留在
`public/fonts/harmonyos-sans-sc/LICENSE.txt`，应用“关于”弹窗中包含使用声明。
