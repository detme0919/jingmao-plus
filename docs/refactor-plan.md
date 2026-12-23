# 经贸+ · 完全重构方案（v2.0）

> 目标：**功能不变**，把「能跑」的项目重构成「可维护」的项目。
> 前提（已确认）：架构可维护性优先 · 允许升级关键依赖版本 · 数据与接口契约可完全重写、不做旧数据迁移。

---

## 0. 摘要

当前项目**功能是完整的**，不是烂摊子：Tauri 2 + Rust 承担全部学校接口访问、HTML 解析、登录态、定位与本机存储，前端只管界面；Rust 侧已有 33 个通过的单测；`types.ts` 与 Rust 的 serde 结构**逐字段对齐**；全项目 **`any` 使用次数为 0**；`tsconfig` 已开 `strict` + `noUnusedLocals`。

问题不在「写得糙」，而在**没有架构**：

| 现象 | 量化 |
| --- | --- |
| 前端 21 个页面各写各的取数逻辑 | 16 个页面 16 种实现；3 套竞态方案并存；11 个页面卸载后仍 setState |
| 跨页状态不同步 | `person` 被 Toolkit / Profile 各存一份，登录退出互不同步 |
| 重复代码 | **17 组**（课程详情弹窗、日期工具、Picker 块各 8 处…） |
| 接口契约无保护 | 38 个命令名是**裸字符串**；`invoke() as Promise<T>` 裸断言；错误一律 String，前端靠**正则匹配中文**判类型（`__cancelled__` / `结果不确定`） |
| 工程质量为零 | 前端 **0 测试、0 lint、0 CI**；3 份重复 Vite 配置；2 条僵尸 eslint-disable 注释；DebugBoundary 调试代码仍在生产 |
| 样式失控 | 170 处内联 style；33 处硬编码色；**10 组死 CSS（约 90 行）**；`--jm-success` 变量不存在却一直在用 |
| 存储层两套账 | Rust `KNOWN_KEYS` 15 个 vs TS `KEYS` 12 个，`remember_unified`、`kq_last_pos` 两边对不上 |

**这次重构的判断**：问题**不在业务逻辑**（Rust 侧的接口复刻、DES 加密、CAS 登录链路都写得相当细致），而在**缺少分层、契约与工程底座**。所以方案重心是：给 Rust 立分层、给前端立状态层与 API 层、把「字符串即契约」换成结构化契约、把测试与 lint 从 0 做到能用。

**工期**：单人约 **9–10 周**，分 6 个阶段，每阶段可独立验收、可独立发布。

---

## 1. 现状体检

### 1.1 规模

| 层 | 行数 | 文件 | 测试 |
| --- | --- | --- | --- |
| Rust（src-tauri/src） | 3,508 | 17 | 33 个单测 通过 |
| TypeScript / TSX | 4,210 | 34 | **0** |
| CSS | 982 | 5 | — |
| Android 原生（Kotlin） | 约 450 | 2 | — |
| **合计** | **约 9,150** | 58 | — |

最大文件：`ehall.rs` 1,351 行 · `QjApplyPage.tsx` 383 行 · `KqPage.tsx` 333 行 · `commands.rs` 529 行 · `cas.rs` 561 行。

### 1.2 架构性问题（按严重度）

**P0 — 会出故障**

1. **Android 物理返回键未处理**。`src-tauri/src/` 中没有任何 `on_window_event` / `popstate` 处理，硬件返回键在 WebView 中直接退出应用而非回上一页。`SubPage.tsx:20` 的 `window.history.length > 1 ? navigate(-1) : navigate('/')` 在 Tauri WebView 下也不可靠——history 里含初始页，`navigate(-1)` 可能退回已被 replace 掉的路由。
2. **KqPage 把「网络失败」当「未登录」**。`KqPage.tsx:28-40` 的 catch 吞掉全部异常并 setAuthed(false)，用户看到登录框而不是错误提示。打卡是核心功能，网络抖动时用户会反复输密码。
3. **链接导入的课表缓存形同虚设**。`HomePage.tsx:44` 的 cacheMatches 用 `cached.classValue === sel?.classValue`，而链接导入分支下 sel 为 null，恒为 false，每次冷启动都重新拉取。
4. **useMemo 里做副作用**。`QjApplyPage.tsx:47-56` 在渲染阶段 setStartDate/setStartTime/...，StrictMode 下双跑必然产生不一致。
5. **CSS 变量不存在**。`QjApplyPage.tsx:351` 用 `var(--jm-success, #198754)`，但 global.css 里只有 `--jm-ok`，永远走 fallback，且 `#198754` 与 `--jm-ok: #30a46c` 也不一致。
6. **index.html 的 theme-color 是 `#4f46e5`（indigo）**，而品牌色是 `#005dac`（经贸蓝），系统 UI 与 App 对不上。

**P1 — 架构骨架**

7. **命令层不是适配层**。`commands.rs` 529 行里混着业务编排（如 `kq_punch` 里手写 BLE/GPS 并发与降级策略 40 行）、存储写入、token 过期判断、URL 白名单校验、以及一堆 `json!({...})` 手工 DTO 拼装。业务改动必须动命令层。
8. **HTTP 客户端每请求新建**。`util.rs:10` 的 client() 每次调用都 `reqwest::Client::builder()...`，而 `course.rs:19`、`kq.rs:55`、`leave.rs:47`、`person.rs:27` 各自调用，等于每个请求重建 TLS 上下文与连接池。
9. **正则每次调用重新编译**。`util.rs` 的 text_of 单次调用要编译 3 个 Regex；`course_parse.rs` 编译 10 个。全部 `Regex::new(...).unwrap()`，无预编译、无 LazyLock。
10. **错误是字符串**。Rust 侧 `Result<_, String>`，前端只能靠 `msg.includes('__cancelled__')`、`/尚未保存|账号或密码|验证码/` 这类正则分类。Rust 侧同样返回魔法字符串 `__cancelled__` / `__denied__` / `__timeout__` / `结果不确定`。
11. **存储层两个真源**。Rust `store.rs:22` 的 KNOWN_KEYS 白名单 15 项，TS `api/store.ts:7` 的 KEYS 12 项；`SettingsPage.tsx:14`、`DataManagePage.tsx:46-48`、`KqPage.tsx:198` 绕过常量表直接写裸字符串键，其中 `remember_unified`、`kq_last_pos` **不在 TS KEYS 表里**，且 `kq_last_pos` 在 Rust 侧从未写入（`DataManagePage.tsx:48` 统计恒为 0）。
12. **登录态三处各自读**。`ToolkitPage.tsx:16-30`、`ProfilePage.tsx:16-19`、`LeaveListPage.tsx:88-90` 各自 getLoginToken() + getPerson()。Profile 登录时还多一次纯浪费的 personDetail 往返（Rust 侧 `commands.rs:361-362` 已写回 store）。
13. **无全局状态管理**。zustand 只有 1 个 store 且只存 accent，而 `theme/accents.ts` 的 ACCENTS **只有一项**，全 App 无主题切换入口——这是一个只有一条数据的「主题机制」。

**P2 — 工程化底座**

14. 前端 **0 测试、0 ESLint、0 Prettier、0 CI**；3 份等价 Vite 配置（.ts / .mjs / build-dist.mjs），其中 **.mjs 优先级高于 .ts**，改 .ts 会静默不生效。
15. 170 处内联 style={{}}（KqPage 独占 27 处），33 处硬编码色（`course-model.ts:109-114` 的 6 组课程色与 `--jm-brand` 完全脱钩）。
16. 安全区两套机制并存：`--inset-top/--inset-bottom`（JS 注入）与 `env(safe-area-inset-bottom)`（`day-view.css:245`），在有手势条的机型上不一致；且 `main.tsx:9-14` 只在页面加载时读一次 localStorage，旋转屏幕后不更新。
17. 触控热区普遍不足 44px（`.wk-bar-arrow` 32×32px、`.wk-bar-icon` 34×34px）；用 a 标签冒充按钮且无 role/tabIndex/onKeyDown；表单 label 是普通 div，读屏读不到标签。
18. `--jm-ink-3: #9aa2b1` 对白底对比度约 **2.4:1**，远低于 WCAG AA 的 4.5:1，而它被用于大量次要文字。

### 1.3 做得好的地方（重构时要保住）

- `types.ts` 与 Rust serde **13 个类型逐字段对齐**，any 为 0 —— 这是全项目最大的资产。
- Rust 侧 `ehall.rs` 完整复刻了学校前端的 DES-ECB + MD5 + 时间戳窗口协议，还有 4 个针对性单测。
- `config.rs` 的域名白名单 is_allowed_host 挡住了 `henetc.edu.cn.evil.com` 这类绕过，CAS 凭证捕获严格限定在 CAS 登录页。
- `store.rs` 有 migrate_legacy_credentials：未显式开启「记住凭据」就主动删除旧的明文密码。
- `LeaveDetailPage.tsx:8` 复用 LeaveListPage 导出的状态映射——全项目唯一的正确跨页复用。

---

## 2. 目标架构

### 2.1 分层原则

Rust 侧采用 **core（无业务）→ features（业务域）→ commands（适配）→ platform（平台）** 四层；前端采用 **api（契约）→ stores（状态）→ hooks（取数）→ features（页面）→ components/lib（通用）** 五层。

两条硬规则：

1. **依赖只能向下**。features 之间禁止互相 import（当前 commands.rs 直接调用 6 个 feature 是允许的；feature 之间必须通过 core 或新 features/*/service.rs 编排）。
2. **契约在边界上定义一次**。Rust 的 DTO 就是契约本体，前端类型由脚本生成/校验，不允许两边各写一份。

### 2.2 Rust 目标结构

```
src-tauri/src/
├── main.rs                 # 6 行入口
├── lib.rs                  # 只做组装：插件注册、状态注册、invoke_handler
├── error.rs                # AppError 枚举 + 结构化序列化 {code, message}
├── core/
│   ├── mod.rs
│   ├── http.rs             # 全局共享 reqwest::Client（OnceLock）+ 超时/UA/重试策略
│   ├── storage.rs          # TypedStore：按域强类型读写 + 原子写（tmp + rename）
│   ├── config.rs           # 端点常量 + 域名白名单（保留并扩充）
│   └── html.rs             # HTML 解析工具，Regex 全部 LazyLock 预编译
├── features/
│   ├── auth/               # CAS 统一认证 + token 生命周期 + 凭证捕获
│   │   ├── mod.rs  model.rs  client.rs  service.rs  session.rs
│   ├── course/             # 课表：WebForms 查询 + HTML 解析
│   │   ├── mod.rs  model.rs  client.rs  service.rs  parse.rs
│   ├── kq/                 # 考勤：登录/个人信息/今日记录/打卡
│   │   ├── mod.rs  model.rs  client.rs  service.rs
│   ├── leave/              # 出校登记
│   │   ├── mod.rs  model.rs  client.rs  service.rs
│   ├── qj/                 # ehall 学生请假（含学校加密复刻）
│   │   ├── mod.rs  model.rs  client.rs  service.rs  crypto.rs  parse.rs
│   └── person/             # 个人信息
│       ├── mod.rs  model.rs  client.rs  service.rs
├── platform/
│   ├── location.rs         # WGS-84 → GCJ-02 纯算法（跨平台可测）
│   └── android/            # 仅 Android：ble / geo_device / history
│       ├── mod.rs  ble.rs  geo_device.rs  history.rs
└── commands/
├── mod.rs              # 薄适配层：命令 → service 调用 → DTO
├── auth.rs  course.rs  kq.rs  leave.rs  qj.rs  person.rs  system.rs
```

**每个 feature 的四层职责**：

| 文件 | 职责 | 约束 |
| --- | --- | --- |
| model.rs | 领域模型 + 请求/响应 DTO（serde） | 纯数据，无 I/O |
| client.rs | HTTP 调用 | 只用 core::http::client()，不写业务判断 |
| service.rs | 业务编排 + 错误映射 | 返回 Result<T, AppError> |
| parse.rs | HTML/响应解析 | 纯函数，**必须有 fixture 单测** |

**ehall.rs（1,351 行）的拆分目标**：crypto.rs（DES/MD5/密钥派生，约 120 行，已有 4 个单测）、session.rs（CAS 引导 + Cookie 会话，约 300 行）、api.rs（请假接口，约 400 行）、parse.rs（字典/记录解析，约 250 行）、model.rs（DTO，约 200 行）。

### 2.3 前端目标结构

```
src/
├── main.tsx
├── app/
│   ├── App.tsx             # 布局 + TabBar（无业务）
│   ├── routes.tsx          # 路由表（React.lazy 懒加载）
│   └── guards.tsx          # 需登录路由的守卫
├── api/
│   ├── commands.ts         # 命令名常量表（唯一真源，无裸字符串）
│   ├── rpc.ts              # invoke 封装 + 错误码映射 + mock 分流
│   ├── errors.ts           # AppErrorCode 联合类型 + isErrorCode() 判定
│   ├── mock/               # dev-only mock（动态 import，生产构建摇树）
│   │   ├── index.ts  course.ts  kq.ts  leave.ts  qj.ts  auth.ts
│   └── domains/            # 按域的 API 函数
│       ├── auth.ts  course.ts  kq.ts  leave.ts  qj.ts  person.ts  system.ts
├── stores/                 # zustand（按域拆分）
│   ├── auth.ts             # loginToken / person / loggedIn / expire
│   ├── course.ts           # selection / table / manual / week 状态
│   ├── kq.ts               # profile / records / bleState / cred
│   ├── qj.ts               # records / dicts / canApply / captcha
│   └── leave.ts            # records / totalPage / config
├── hooks/
│   ├── useAsync.ts         # 统一 loading/error/empty/取消 + 竞态保护
│   ├── usePaginated.ts     # 分页 + 下拉刷新
│   └── useAsyncAction.ts   # 提交类操作（pending / 幂等 / 错误分类）
├── components/
│   ├── layout/             # AppShell / PageShell / SubPage / TabBar
│   ├── form/               # FormField / DateField / TimeField / TextArea / PickerField
│   ├── feedback/           # ErrorState / EmptyState / LoadingState / StatusTag
│   └── ui/                 # IconButton / Donut / Card
├── features/               # 页面按业务域组织（页面只做编排）
│   ├── course/  kq/  leave/  qj/  profile/  settings/  home/  toolkit/
├── lib/
│   ├── date.ts             # addDays / sameDay / mondayOf / hm 格式化（唯一实现）
│   ├── format.ts
│   ├── status.ts           # 状态 → 标签/颜色映射（唯一实现）
│   └── palette.ts          # 课程配色（基于 --jm-brand 派生，稳定哈希）
├── styles/
│   ├── tokens.css          # 颜色/间距/字号/圆角/elevation
│   ├── base.css            # reset + 排版 + 滚动容器
│   └── components.css      # 通用组件类
└── types/
└── index.ts            # 与 Rust DTO 对齐（脚本校验）
```

### 2.4 契约与错误模型（本次重构的核心）

**错误契约**——Rust 侧统一：

```rust
// error.rs
pub enum AppError {
NotLoggedIn,                 // NOT_LOGGED_IN
Network(String),             // NETWORK
Timeout,                     // TIMEOUT
Parse(String),               // PARSE
AuthFailed,                  // AUTH_FAILED
CaptchaRequired,             // CAPTCHA_REQUIRED
Cancelled,                   // CANCELLED
SubmitUncertain,             // SUBMIT_UNCERTAIN
Business { code: String, message: String },  // BUSINESS
Internal(String),            // INTERNAL
}
```

序列化给前端时统一为：

```json
{ "code": "NOT_LOGGED_IN", "message": "尚未登录，请先在「我的」完成统一认证登录" }
```

前端新增 AppErrorCode 联合类型后，**所有字符串匹配全部删除**：`QjPage.tsx:18-19` 的 `msg.includes('__cancelled__')`、`LeaveApplyPage.tsx:110` 的 `msg.includes('结果不确定')`、`QjPage.tsx:57` 的中文正则，全部改为 `err.code === 'CANCELLED'`。这同时解决了「Rust 改文案 → 前端静默失效」这个类问题。

**命令契约**——`api/commands.ts`：

```ts
export const CMD = {
appInfo: 'app_info',
storeGet: 'store_get',
// …38 个命令逐一登记，禁止字面量出现在业务代码
} as const
export type Cmd = (typeof CMD)[keyof typeof CMD]
```

**类型契约**——Rust DTO 是唯一真源。两种实现路径：

| 方案 | 做法 | 依赖 | 评价 |
| --- | --- | --- | --- |
| A（零新增依赖，推荐先做） | scripts/check-contract.mjs 解析 Rust model.rs 的 derive(Serialize) 结构 + serde(rename)，生成 src/types/generated.ts 并在 CI 校验一致性 | 无 | 立即可做，覆盖 90% 漂移风险 |
| B（需授权） | ts-rs 在 Rust 侧 derive(TS) 直接导出 TS 类型 | 新增 crate | 更精确，但引入宏依赖 |

主方案走 **A**，B 作为可选增强。

**存储契约**——TypedStore：Rust 侧按域强类型（AuthState、CourseState、KqState…），前端**不再直接读写任意 key**，只通过 api/domains/* 的领域函数访问。由于已确认不做旧数据迁移，jm_store.json 直接换格式，升级后用户需重新登录并重新绑定班级。
---

## 3. 关键设计决策

| # | 决策 | 理由 | 代价 |
| --- | --- | --- | --- |
| D1 | 错误改为结构化 {code,message} | 当前前端靠正则匹配中文判类型，改文案即静默失效 | Rust 侧所有 Result<_,String> 都要改 |
| D2 | 命令名进常量表 + 类型化 RPC | 38 个裸字符串，靠人工搜索维护，改名必漏 | 一次性改造 38 处调用 |
| D3 | 共享单个 reqwest::Client | 现在每个请求重建 TLS 与连接池 | 需引入 OnceLock；注意 Client 需 Sync |
| D4 | Regex 全部 LazyLock 预编译 | text_of 单次编译 3 个、course_parse 编译 10 个 | Rust 1.80+ 才稳定，无需新依赖 |
| D5 | 存储改 TypedStore + 原子写 | 两个真源、set 每次全量重写 JSON、无原子性 | 不做迁移，用户需重新登录（已确认） |
| D6 | 前端状态上移 5 个 zustand store | 三页各自读 person、跨页不同步 | 需处理订阅粒度，避免过度渲染 |
| D7 | 统一 useAsync / usePaginated / useAsyncAction | 16 页 16 种取数写法、3 套竞态方案 | 页面改造量最大的一块 |
| D8 | 17 组重复块抽到 lib/ 与 components/ | 改一处漏三处的高风险 | 需逐组比对语义差异，不能盲抽 |
| D9 | 路由懒加载 + 统一返回策略 + Android 物理返回键 | 单 chunk 452.9 KB；返回键直接退出应用 | 需 Rust 侧加 on_window_event |
| D10 | 保留 HashRouter | Tauri 无服务端重写 | 不动 |
| D11 | 课程配色改为 --jm-brand 派生 + 稳定哈希 | 现按插入顺序分配，跨会话不稳定，首字相同即同色 | 视觉会有细微变化 |
| D12 | 行高 58px 单一来源（CSS 变量） | 同一数字写在 CSS 与 JS 两处，改一处即错位 | — |

---

## 4. 实施路线

> 每个阶段独立 PR、独立验收、可独立发布。阶段 0 与 1 是地基，**不要跳过**。
> 分支策略：main 保持可发布；重构在 refactor/v2；每阶段末打 tag。

### 阶段 0 — 地基与依赖升级（1 周）

**0.1 冻结与基线**
- 给当前 HEAD 打 tag `v1.0.4-baseline`；新建分支 `refactor/v2`
- 写《功能不变清单》：16 个路由页面 + 38 个命令 + 每个命令的输入输出与用户可见行为，逐条列明，作为验收基线
- 记录**接口快照**：把 `docs/api-notes.md` 里 4 个系统的请求/响应样例整理成 fixture（HTML/JSON 样例各若干），作为解析层单测输入

**0.2 建 CI**（GitHub Actions，Windows + Ubuntu）
```yaml
jobs:
rust:
- run: cargo fmt --all -- --check
- run: cargo clippy --all-targets -- -D warnings
- run: cargo test --all
web:
- run: npm ci
- run: npm run typecheck     # tsc --noEmit
- run: npm run build
```

**0.3 依赖升级**（单独 PR，一个一个升，每步保持绿）

| 依赖 | 当前 | 目标 | 风险 |
| --- | --- | --- | --- |
| TypeScript | 5.6 | 5.7+ | 低 |
| Vite | 5.4 | 6.x | 中——需同步 @vitejs/plugin-react；注意 build.target chrome105 与 envPrefix |
| React / ReactDOM | 18.3 | 19.x | 中——antd-mobile 5.43 对 React 19 的兼容性需先验证；若不兼容则保留 React 18（**不为升级而升级**） |
| Rust edition | 2021 | 2024 | 中——gen 成为保留字；if let 临时值 drop 时机变化；需处理 unsafe_op_in_unsafe_fn |
| Tauri | 2.9 / CLI 2.12 | 2.x 最新 | 中——capabilities 与插件 API 有变动，需真机验证 |

**验收**：CI 全绿；桌面 `npm run tauri:dev` 可启动；Android 产出可安装 APK。

### 阶段 1 — Rust 核心层（1.5 周）

1. 新建 `core/error.rs`：AppError 枚举 + Serialize + Display，所有 Result<_,String> 逐步迁移（先迁 core，再迁 features）
2. 新建 `core/http.rs`：全局 Client（OnceLock<Client>）+ 统一 UA / 连接超时 / 请求超时 / 连接池上限；为**幂等 GET** 提供有限重试（指数退避，仅对超时与 5xx）
3. 新建 `core/html.rs`：把 util.rs 的正则全部改 LazyLock<Regex> 预编译；补 html_entity_decode 的数值实体
4. 新建 `core/storage.rs`：TypedStore<T: Serialize + DeserializeOwned>，按域一个 struct；写入改**临时文件 + rename 原子替换**；密码类字段单独文件并加权限位
5. `core/config.rs`：保留并扩充 is_allowed_host，补备用域名白名单

**验收**：cargo clippy -D warnings 通过；新增核心层单测 ≥ 20 个；HTTP 客户端只创建 1 个实例（可用计数器断言）。

### 阶段 2 — Rust 业务域拆分（2 周）

按 features/<domain>/{model,client,service,parse}.rs 重排。**保持函数签名与行为完全不变**，只搬位置、改错误类型、去重复。

| 现有文件 | 拆到哪里 | 重点 |
| --- | --- | --- |
| ehall.rs (1351) | features/qj/{model,crypto,session,client,parse}.rs | crypto.rs 保持 4 个单测；session.rs 理清 CAS 引导与 Cookie 会话 |
| cas.rs (561) | features/auth/{model,client,session}.rs | 凭证捕获的安全边界（限 CAS 登录页）保持不变并补测 |
| kq.rs (254) | features/kq/{model,client,service}.rs | expect_token 过期判断统一走 AppError::NotLoggedIn |
| leave.rs (233) | features/leave/{model,client,service}.rs | — |
| course.rs + course_parse.rs (488) | features/course/{model,client,parse,service}.rs | 解析层补 fixture 单测 |
| person.rs (57) | features/person/ | — |
| ble.rs / geo_device.rs / history.rs | platform/android/ | 加 cfg(target_os="android") 隔离，保证桌面端可编译 |
| geo.rs | platform/location.rs | 纯算法，保留 3 个单测 |
| commands.rs (529) | commands/{auth,course,kq,leave,qj,person,system}.rs | **每个命令 ≤ 15 行**：参数校验 → 调 service → 转 DTO |

**commands.rs 瘦身的关键动作**：把 kq_punch 里那段 BLE/GPS 并发降级（约 40 行）移进 features/kq/service.rs 或独立的 platform/location/strategy.rs，命令层只做编排。

**验收**：commands.rs 总量 ≤ 200 行；单命令 ≤ 15 行（用脚本断言）；feature 之间零 import（用脚本断言）；Rust 单测 ≥ 80 个。

### 阶段 3 — 前端 API 与状态层（2 周）

1. **api/commands.ts**：38 个命令名登记为常量表，业务代码禁止出现字面量
2. **api/errors.ts**：AppErrorCode 联合类型 + isCode(err, code)；删除全部字符串匹配
3. **api/rpc.ts**：invoke 封装统一走错误码映射；mock 分流改为**动态 import**（import.meta.env.DEV 时才加载），生产包不再包含 133 行 mock
4. **api/mock/ 拆分**：按域拆文件，**补齐当前缺失的 course_parse_link_text、cas_open_login**；写操作不再一律返回 null，而是模拟真实失败路径
5. **api/domains/**：按域组织 API 函数，参数与返回类型全部显式
6. **stores/**：5 个 zustand store
- auth：loginToken / person / loggedIn / expire，统一过期判断（前端不再各算各的）
- course：selection / table / manual / currentWeek / realWeek / viewMode；**首页、绑定页、加课页真正联动**，不再靠路由卸载侥幸刷新
- kq、qj、leave：同构
- 修 HomePage.load() 的 5 次**串行 IPC** → 并行
- 修 HomePage 重复写 course_cache（写两次）
7. **hooks/**
- useAsync(fn, deps) → {data, loading, error, reload}，内置 AbortController 与竞态保护，**取代 3 套并存的竞态方案**
- usePaginated：分页 + 下拉刷新（消除 LeaveListPage:72 与 :111 的重复调用）
- useAsyncAction：提交类（pending / 幂等 / 错误分类 / CANCELLED 与 SUBMIT_UNCERTAIN 分流）
8. **types/index.ts + scripts/check-contract.mjs**：从 Rust model.rs 生成/校验 TS 类型

**验收**：`grep -rn "invoke('" src/` 为 0（只允许 rpc.ts 一处）；字符串匹配 `__cancelled__` / `结果不确定` 为 0；mock 不进生产包（检查 dist/assets 体积）；5 个 store 覆盖全部跨页状态。

### 阶段 4 — 前端组件与样式（1.5 周）

1. **抽 17 组重复块**（逐组比对语义，不能盲抽）
- lib/date.ts：addDays/sameDay/mondayOf（DayView + WeekGrid 逐字符重复）
- lib/status.ts：状态 → 标签/颜色（LeaveList 的 statusColor 与 QjPage 的 auditColor 语义相同写法不同）
- components/form/PickerField：8 处同构 Picker JSX
- components/feedback/：错误/空/加载三态渲染（4 处）
- 课程详情弹窗（HomePage + DayView 两份完整复制）
- pad（4 份）、分钟→HH:mm（3 份）、NavBar 内联样式（2 份）、错误哨兵判断（3 处）、登录并保存 token（3 处）
2. **页面瘦身**
- QjApplyPage（383 行）拆为 dictLoader / LeaveForm / MaterialUpload / SubmitConfirm 四个子组件
- KqPage（333 行）拆为 KqLogin / PunchButton / BleDiagnostic / RecordList
- 目标：**所有页面组件 ≤ 200 行**
3. **设计 token**（styles/tokens.css）
- 间距刻度：2/4/6/8/10/12/14/16/18/20/24 → --sp-1..--sp-7
- 字号刻度、圆角刻度（10/12/14/16/20/22/999 → 4 档）、elevation 阶梯
- 修 --jm-success → --jm-ok；修 index.html 的 theme-color → #005dac
4. **删死代码**：widgets.css:2-61（60 行零引用）、global.css 中 4 组零引用规则 → 共 **10 组约 90 行**
5. **内联样式收敛**：170 处 → 目标 **≤ 20 处**（仅保留确需动态计算且带注释的）
6. **硬编码色收敛**：33 处 → 0；课程色改为 --jm-brand 派生 + 稳定哈希
7. **行高单一来源**：week-grid.css:128 与 WeekGrid.tsx:44 的 58 改为 CSS 变量
8. **安全区统一**：全部改用 --inset-*，删掉 env(safe-area-inset-bottom)；加 resize / visualViewport 监听
9. **路由与返回**：React.lazy 懒加载；统一 back 策略（所有子页显式声明 backTo）；**Rust 侧加 on_window_event 处理 Android 物理返回键**；404 改为独立「页面不存在」而非静默跳首页

**验收**：页面组件 ≤ 200 行；内联 style ≤ 20；硬编码色 0；死 CSS 0；重复代码组 17 → ≤ 3；产物单 chunk 拆分后首屏 JS ≤ 200 KB。

### 阶段 5 — 测试与质量门禁（1.5 周）

| 层次 | 目标 | 说明 |
| --- | --- | --- |
| Rust 单元测试 | ≥ 120 个，核心域覆盖率 ≥ 70% | 解析层必须用 fixture；ehall 加密、过期判断、错误映射是重点 |
| Rust 契约测试 | DTO 序列化结果与 fixture 快照一致 | 防止学校接口改版无声破坏 |
| 前端单测 | 关键纯逻辑 100% 覆盖 | 需要 Vitest——**超出当前授权范围，需单独确认** |
| 前端集成 | 5 个 store + 3 个 hook | 同上需确认 |
| 端到端 | 30 条手工回归清单 | 无需新框架 |
| 静态检查 | clippy -D warnings + tsc + ESLint | ESLint / Prettier 同属需确认范围 |

**若不新增测试依赖**，用以下零依赖手段兜底：
- Rust：cargo test + cargo clippy + cargo fmt（已有工具链）
- 前端：tsc --noEmit（已有）+ scripts/check-contract.mjs 契约校验脚本（自写，零依赖）
- 手工：30 条回归清单逐条签字

**优先级建议**：check-contract.mjs（零依赖、收益最高）→ Rust 单测补齐 → 前端测试框架（若获授权）。

### 阶段 6 — 收尾（0.5 周）

- 删除 DebugBoundary.tsx（其注释自写「随后移除」，至今仍在 HomePage.tsx:239 生效，且把完整 stack 渲染到屏幕）
- 删除 2 条僵尸 eslint-disable 注释（ToolkitPage.tsx:38、QjApplyPage.tsx:55）
- 删除重复的 vite.config.mjs（保留 .ts）与未接脚本的 build-dist.mjs
- 清理 theme/accents.ts：只有一项的「主题机制」要么补齐多主题，要么降级为常量
- 文档：README 架构图重画；docs/api-notes.md 增补「新架构与扩展点」章节
- 版本号 → 2.0.0，versionCode 递增

---

## 5. 重构中必须修掉的真实缺陷

| # | 缺陷 | 位置 | 阶段 |
| --- | --- | --- | --- |
| B1 | Android 物理返回键直接退出应用 | src-tauri/src 无 on_window_event | 4 |
| B2 | KqPage 把网络失败当未登录 | KqPage.tsx:28-40 | 3 |
| B3 | 链接导入课表缓存失效 | HomePage.tsx:44 | 3 |
| B4 | useMemo 中执行副作用 | QjApplyPage.tsx:47-56 | 3 |
| B5 | --jm-success 变量不存在 | QjApplyPage.tsx:351 | 4 |
| B6 | theme-color 与品牌色不符 | index.html:8 | 4 |
| B7 | 存储键两套真源、kq_last_pos 恒 0 | store.rs:22 vs api/store.ts:7 | 1/3 |
| B8 | Profile 登录的冗余 personDetail 往返 | ProfilePage.tsx:41 | 3 |
| B9 | Profile 未校验 token 即写入 | ProfilePage.tsx:34 | 3 |
| B10 | 退出登录后其他页状态陈旧 | ProfilePage.tsx:52-73 | 3 |
| B11 | 行高 58px 双写 | week-grid.css:128 / WeekGrid.tsx:44 | 4 |
| B12 | 安全区两套机制并存 | day-view.css:245 vs main.tsx:10-13 | 4 |
| B13 | 课程配色跨会话不稳定 | course-model.ts:119-121 | 4 |
| B14 | HTTP 客户端每请求新建 | util.rs:10 等 4 处 | 1 |
| B15 | 正则每次调用重新编译 | util.rs、course_parse.rs | 1 |
| B16 | vite.config.mjs 覆盖 .ts 导致改配置不生效 | 根目录两份配置 | 0/6 |
| B17 | 空依赖数组捕获陈旧闭包 | QjPage.tsx:66 | 3 |
| B18 | noUncheckedIndexedAccess 未开，数组越界被 TS 放过 | tsconfig.json | 0 |

### 5.1 补充缺陷（Rust 侧深审新增）

| # | 缺陷 | 位置 | 阶段 |
| --- | --- | --- | --- |
| B19 | **远程学校页面可读取本机明文凭据（P0 安全）** | commands.rs:23-30 + cas.rs:432 + tauri.conf.json csp:null | 1（见 §5.2） |
| B20 | 密码明文落盘（纯 JSON，无加密/无系统钥匙串） | commands.rs:145-149、cas.rs:345-348、cas.rs:371-374、store.rs:69 | 1 |
| B21 | Mutex 中毒导致崩溃循环：一次 panic 后所有 store 访问永久 panic | store.rs:63/77/84/94、cas.rs:206/211/292 | 1 |
| B22 | TLS 初始化失败即 panic（首个请求即崩） | util.rs:16 expect("reqwest client") | 1 |
| B23 | 存储文件损坏时静默清空，用户凭据与课表全丢且无日志 | store.rs:55 unwrap_or_default() | 1 |
| B24 | 不检查 HTTP 状态码：502 的 HTML 错误页被报成「响应解析失败」 | kq.rs:65-67、leave.rs:56-58、person.rs:31、course.rs:28 | 1 |
| B25 | 无字符集处理：课表页若以 GBK/GB2312 响应且无 charset 头 → 中文乱码且**静默失败** | course.rs:29、ehall.rs:324/241/456 均用 resp.text() | 1 |
| B26 | 过期判断散落 4 处、3 套规则；kq 缺 expiresAt 时视为永不过期 | commands.rs:283-296、commands.rs:443-451、kq.rs:123-131、api/store.ts:60-63 | 1/3 |
| B27 | 统一认证 token 硬编码 86400s，忽略 URL 里的真实 expire 参数 | cas.rs:299 | 1 |
| B28 | token 被复制进 person 缓存并下发前端 | commands.rs:363-364 | 1 |
| B29 | KNOWN_KEYS 有 6 个死键（只写不读或从不使用） | store.rs:19-35 | 1 |
| B30 | capabilities 未授予 clipboard-manager / geolocation 权限；并声明了不存在的 login 窗口 | capabilities/default.json | 1 |
| B31 | spawn_blocking 不可取消 → GPS 请求泄漏，持续占用 Android 定位服务 | geo_device.rs:64-77 + commands.rs:239/243 | 2 |
| B32 | JNI 异常被丢弃（exception_clear 后不读取），蓝牙问题无法定位 | ble.rs:71/94/166/271/300/346 | 2 |
| B33 | JNI 契约硬编码 6 处（类名/方法名/签名），改包名静默失效 | ble.rs:56/82/165/265/295/341 | 2 |
| B34 | 硬编码窗口名 main 出现在 4 处 | cas.rs:233/398、ble.rs:35、ehall.rs:207 | 2 |
| B35 | 中文字符串固定字节偏移切片，可 panic | ehall.rs:1277 p.start_date[..4]、course_parse.rs:142 &day_name[6..] | 2 |
| B36 | 三个语义不同的 query 参数提取器 + 实体解码写两遍 | course_parse.rs:288、commands.rs:423、config.rs:118、util.rs:24-29 vs 83-90 | 2 |
| B37 | 全后端只有 2 条 eprintln 日志，无日志框架、无 request id | cas.rs:378、cas.rs:447 | 1/2 |
| B38 | clean_api_error 剥掉机器可读前缀后才返回前端，前端无法区分网络与业务错误 | ehall.rs:703-705 | 1 |
| B39 | ehall.rs 的测试模块位于文件正中间，把业务代码劈成两半 | ehall.rs:829-953 | 2 |
| B40 | reqwest 启用了 cookies feature，但 util::client 从不调 cookie_store(true) —— 该 feature 对 4 个模块无效 | Cargo.toml、util.rs:10-18 | 1 |

### 5.2 P0 安全专项：远程页面可读取本机明文凭据

**这是本次审计发现的最严重问题，优先级高于一切架构工作。**

**成因链**：

1. `store_get` / `store_set` 是注册在全局 `invoke_handler` 里的裸命令（`commands.rs:23-30`），隔离手段只有 `store.rs:19-35` 的 `KNOWN_KEYS` 字符串白名单。
2. CAS 登录时**主窗口会被导航到学校站点**：`cas.rs:432` `window.navigate(entry_url)` 指向 `auth.henetc.edu.cn`。
3. `cas.rs:25-176` 的 `INIT_SCRIPT` 会**注入到这个远程页面**。
4. `tauri.conf.json` 的 `"csp": null` —— 没有任何 CSP 约束。
5. Tauri v2 中**应用自定义的 `#[tauri::command]` 不受插件 ACL 约束**，远程 origin 的 JS 同样可以调用。

**后果**：学校站点（或其被入侵 / 被中间人 / 被 DNS 劫持）页面内的任意 JS 都可以执行 `invoke('store_get', { key: 'cas_cred' })`，读走用户**明文保存的学号与密码**（`cas.rs:345-348` 写入的 `{username, pwd}` 是纯文本 JSON，见 B20）。`kq_cred` 同理。

**修复动作（阶段 1 内必须完成）**：

| 动作 | 说明 |
| --- | --- |
| 拆分凭据通道 | 新建 `core/secret.rs`，密码类字段走**专用命令**（`secret_get`/`secret_set`），**不注册进公开的 invoke_handler**，只由 Rust 内部 service 调用 |
| 移除敏感键 | `cas_cred` / `kq_cred` 从 `KNOWN_KEYS` 移除，不再经过通用 store |
| 加密落盘 | 密码用 Android Keystore / Windows DPAPI 封装（新增 `keyring` 或自实现），至少做到「文件被拷走也拿不到明文」 |
| 收紧来源 | 命令内校验调用来源窗口/origin，非应用自身前端拒绝 |
| 加 CSP | `tauri.conf.json` 配置严格 CSP（至少 default-src 'self'），并按需给学校域名开白名单 |
| 收紧能力声明 | capabilities/default.json 补齐 clipboard-manager / geolocation 权限，删除不存在的 login 窗口 |

**验收**：构造一个指向学校域名的测试页面，证明它无法再取到任何凭据；`cas_cred` 在 `jm_store.json` 中不再以明文出现。

---

## 6. 风险登记

| 风险 | 概率 | 影响 | 对策 |
| --- | --- | --- | --- |
| **远程页面窃取本机凭据** | 中 | 极高 | §5.2 专项；**阶段 1 最优先**，不等其他工作 |
| **学校接口改版**（ehall / 考勤最易变） | 高 | 高 | 解析层全部 fixture 化；阶段 0 冻结接口快照；CI 加契约快照比对；接口变更与重构解耦，分开提交 |
| **GBK/GB2312 编码的课表页静默乱码** | 中 | 中 | 阶段 1 引入 charset 嗅探（`encoding_rs` 或自实现 GBK 解码兜底）+ 乱码检测，解析结果含乱码时显式报错而非静默返回 |
| React 19 与 antd-mobile 5.43 不兼容 | 中 | 中 | 阶段 0 先验证；不兼容就保留 React 18，**不为升级而升级** |
| Rust edition 2024 迁移踩坑 | 中 | 中 | 单独 PR；gen 保留字、if let 临时值 drop 时机、unsafe_op_in_unsafe_fn 三处重点自查 |
| **JNI 崩溃**（git log 有两次「修复打卡闪退」） | 中 | 高 | platform/android 独立目录 + 真机回归前置；JNI 异常改为**读取并上报**而非丢弃；契约常量集中 |
| 大爆炸重写导致功能丢失 | 中 | 高 | 严格分阶段；每阶段可发布；《功能不变清单》逐条验收 |
| 竞态 / 缓存类缺陷难以复现 | 中 | 中 | 改之前先补测试，再改 |
| 用户数据不迁移导致体验断裂 | 已确认 | 低 | 发布说明明确「升级后需重新登录并重新绑定班级」 |
| 单人 9–10 周工期 | 中 | 中 | 每阶段可独立中止；阶段 1 + 2 完成后已具备约 80% 架构收益 |

---

## 7. 明确不做

- 不改功能、不改界面、不改交互（本次是架构重构，不是产品改版）
- 不引入 TanStack Query / MSW / Playwright（超出「仅升级关键依赖」的授权）
- 不做暗色模式（`global.css:3` 注释已说明本期先浅色）
- 不做 iOS / 桌面正式发布（保持 Android 为主 + Windows 开发调试）
- 不做水电缴费模块（`api-notes.md` §7 显示是历史 App 已移除的功能）
- 不做旧数据迁移（已确认）
- 不新增「批量请求 / 自动打卡 / 自动提交」能力（README 已声明的边界，重构不越界）

---

## 8. 验收标准

**必须全绿**
- `cargo fmt --check` / `cargo clippy --all-targets -- -D warnings` / `cargo test --all` 通过
- `tsc --noEmit` 0 error、`npm run build` 成功
- CI 全绿
- Android 真机：安装、登录、课表、打卡、请假、出校登记全流程通过
- **安全验收**：远程 origin 页面无法读取任何本机凭据；`jm_store.json` 中无明文密码

**量化指标**

| 指标 | 现状 | 目标 |
| --- | --- | --- |
| 单个 Rust 文件行数 | 1,351（ehall.rs） | ≤ 400 |
| 单个前端页面组件行数 | 383 | ≤ 200 |
| 单条命令函数行数 | 40+（kq_punch） | ≤ 15 |
| 重复代码组 | 17 | ≤ 3 |
| 硬编码颜色 | 33 | 0 |
| 内联 style={{}} | 170 | ≤ 20 |
| 死 CSS | 约 90 行 / 10 组 | 0 |
| 前端取数实现方式 | 16 种 | 1 套 hook |
| 跨页状态副本 | person 3 份 | 1 份（store） |
| 裸字符串命令名 | 38 | 0 |
| 错误类型判别 | 中文正则匹配 | 结构化 code |
| 魔法字符串前缀 | 7 个（__network__ / __session__ / __denied__ / __timeout__ / __cancelled__ / __active__ / CAPTCHA_REQUIRED） | 0 |
| HTTP Client 实例数 | 每请求 1 个 | 全局 1 个 |
| 无超时覆盖的 HTTP 请求 | 11 / 14 | 0 |
| 检查 HTTP 状态码的请求 | 0 / 14 | 14 / 14 |
| 生产路径 unwrap / expect | 61 + 2 | 0（Mutex 中毒与 TLS panic 必须清零） |
| 明文密码落盘 | 是 | 否 |
| Rust 单测数 | 33 | ≥ 120 |
| 前端测试 | 0 | 见 §5 授权说明 |
| 前端首个 chunk | 452.9 KB | ≤ 200 KB |

---

## 9. 附录 A：模块迁移映射表

| 旧路径 | 新路径 | 备注 |
| --- | --- | --- |
| src-tauri/src/util.rs | core/html.rs + core/http.rs | 拆分 + Regex 预编译 + 共享 Client |
| src-tauri/src/config.rs | core/config.rs（常量）+ core/urls.rs（纯函数） | 拆开端点常量与 URL 工具 |
| src-tauri/src/store.rs | core/storage.rs + core/secret.rs | TypedStore + 原子写 + 加密凭据通道 |
| src-tauri/src/commands.rs | commands/*.rs | 529 → ≤ 200 行 |
| src-tauri/src/cas.rs | features/auth/{model,client,session}.rs | 凭证捕获安全边界保持并补测 |
| src-tauri/src/course.rs + course_parse.rs | features/course/{model,client,parse,service}.rs | 解析层补 fixture；修字节切片 |
| src-tauri/src/kq.rs | features/kq/{model,client,service}.rs | 过期判断统一 |
| src-tauri/src/leave.rs | features/leave/{model,client,service}.rs | 与 ehall 的信封协议合并为共用 |
| src-tauri/src/ehall.rs | features/qj/{model,crypto,session,client,parse}.rs | 1351 → 5 个文件；测试模块移到文件末尾 |
| src-tauri/src/person.rs | features/person/ | — |
| src-tauri/src/geo.rs | platform/location.rs | 纯算法 |
| src-tauri/src/ble.rs + geo_device.rs + history.rs | platform/android/ | cfg 隔离 + JNI 契约常量集中 + 异常上报 |
| src/api/index.ts | api/{commands,rpc,errors}.ts + api/domains/* + api/mock/* | mock 移出并动态加载 |
| src/api/store.ts | api/domains/*（领域函数） | 前端不再直接碰 key |
| src/types.ts | src/types/index.ts + src/types/generated.ts | 契约脚本校验 |
| src/store/theme.ts | src/stores/theme.ts 或降级为常量 | 见阶段 6 |
| src/components/* | components/{layout,form,feedback,ui}/ | — |
| src/pages/* | features/*/ | 按域组织 |
| src/pages/home/course-model.ts | features/course/model.ts + lib/palette.ts | 配色派生 + 稳定哈希 |
| src/styles/* + day-view.css + week-grid.css | styles/{tokens,base,components}.css + 各 feature 局部样式 | 死 CSS 清零 |
| src/App.tsx | app/{App,routes}.tsx | 懒加载 |
| vite.config.mjs | 删除 | 保留 vite.config.ts（当前 .mjs 优先级更高，改 .ts 静默不生效） |
| build-dist.mjs | 删除或并入主配置 | 当前未接入 scripts |
| src/pages/home/DebugBoundary.tsx | 删除 | 生产调试代码 |
| src-tauri/capabilities/default.json | 补权限 + 删 login 窗口 | 见 B30 |

---

## 10. 立刻可做的 5 件事（不依赖任何决策）

1. `git tag v1.0.4-baseline` + 建 `refactor/v2` 分支
2. 加 CI（fmt / clippy / test / typecheck / build）
3. **切断远程页面 → 凭据存储的通路**（§5.2）：移除 `cas_cred`/`kq_cred` 的通用 store 通道 + 配 CSP。这是唯一需要抢在所有其他工作之前的动作
4. 修 B5 / B6 / B16 三个一分钟的 bug（`--jm-success`、`theme-color`、删 `vite.config.mjs`）
5. 写 `scripts/check-contract.mjs`：从 Rust model.rs 提取 DTO，生成 TS 类型并校验；同时把 `ehall.rs` 的加密部分（crypto.rs 那约 120 行）先拆出来——它已有 4 个单测，是最容易验证拆分正确性的模块，可作为整个阶段 2 的样板

---

## 11. 附录 B：Rust 侧深审补充清单

阶段 1/2 执行时可直接对照的细项。

**B.1 命令层里不该有的业务逻辑**
- `commands.rs:116-171` kq_login：openid 生成、token 过期计算、是否落盘密码、JSON 拼装 → 下沉到 features/kq
- `commands.rs:225-276` kq_punch：BLE 优先 / GPS 兜底的定位编排算法（约 40 行）→ features/kq/service.rs 或 platform/location/strategy.rs
- `commands.rs:283-296` leave_token：token 选源 + 过期算术 → core/session.rs
- `commands.rs:329-355` leave_submit：领域校验（事由 ≤30 字、地址 ≤20 字写在命令层）→ features/leave
- `commands.rs:397-421` parse_register_link：正则解析 URL/token → core/urls.rs
- `commands.rs:439-473` official_url：URL 拼装 + 第三份过期判断 → features/*/service.rs
- `commands.rs:33-47`：store_clear_all 与 auth_logout 是同一段清理逻辑的两份拷贝 → 统一 `SessionManager::clear()`

**B.2 模块间依赖**
- `ehall.rs:276` → `crate::cas::session_creds()`（ehall 依赖 cas）
- `cas.rs:362` → `crate::kq::login(...)`（cas 依赖 kq，统一认证成功后自动登录考勤）
- 结论：cas → kq 单向无环，但「统一认证」横跨 3 个模块 → 目标结构里把「统一认证 + 会话」收成 features/auth，ehall 与 kq 只消费其结果
- `leave.rs`（出校登记）与 `ehall.rs`（学生请假）是**两套完全不同的请假系统**，命名极易混淆 → 目标结构已用 features/leave 与 features/qj 明确区分，并在前端同步改名
- `person.rs:26-40` 与 `leave.rs:59-72` 各自实现几乎相同的信封协议（status==0 / errmsg 提取）→ 提到 core/envelope.rs 共用
- `util.rs` 同时是 HTTP 客户端工厂和 HTML 工具箱（典型 junk drawer）→ 拆为 core/http.rs 与 core/html.rs

**B.3 HTML 解析的脆弱点**
- `util.rs:35-52` hidden_field：只认双引号 name、要求 name 在 value 之前；value 内含 `>` 会被截断
- `util.rs:74-81` select_block：非贪婪匹配到第一个 `</select>`，不支持嵌套
- `util.rs:54-70` parse_options：`<option([^>]*)>` 遇属性值含 `>` 即断
- `util.rs:20-33` text_of：不剥离 `<script>`/`<style>` 内容，CSS/JS 文本会混入单元格
- `util.rs:83-90` html_entity_decode：仅 6 个具名实体，不支持 `&#NNN;` 数字实体
- `course_parse.rs:142` `&day_name[6..]`：对中文字符串做固定字节偏移
- `course_parse.rs:117` 班级名提取依赖字面量 `[星期` 标记

**B.4 测试补齐清单（按优先级）**
- `ehall.rs` 未测但**每次登录必走**：`decrypt_response`（解密 + 签名校验）、`derive_pwd`、`check_login`（业务码 4001/2001/2003/3001 映射）、`cas_fm1`、`open_cas_page`、`read_creds`（三级凭据回退）、`get_client`/`refresh_client`（25 分钟 TTL）、`api_post`（非 JSON → __session__ 分类）、`material_token`、`upload_material`（multipart 组装）

- `store.rs:146-165` 测试用固定 temp_dir 路径（按进程 id），并行/重复运行互相污染；测试 panic 会残留目录 → 改用随机临时目录

**B.5 可观测性补齐**
- 引入 `tracing` + `tauri-plugin-log`（或最小化自实现日志文件），替代当前仅有的 2 条 eprintln
- 每次用户动作生成 request id，贯穿「命令 → service → HTTP → 解析」，可还原「用户点打卡时到底发了哪几个包」
- 所有 HTTP 发送点记录 method / url / status / 耗时（**当前 0 条日志**）
- 打卡等关键路径把定位模式、BLE 设备数、GPS 错误分类等结构化字段落盘，供远程诊断

**B.6 平台层**
- JNI 类名/方法名/签名提取为 `platform/android/jni_consts.rs` 单一常量源（当前散落 6 处）
- `env.exception_clear()` 之前必须 `env.exception_check()` 并读取描述 → 写日志（当前 6 处直接丢弃，是「蓝牙扫不到信标」最难排查的直接原因）
- 窗口名 "main" 提取为常量（当前 4 处硬编码，改名会同时打断 BLE / CAS 登录 / ehall 会话导入三条链路）
- `spawn_blocking` 包装的定位请求改为可取消（或至少在 abort 后主动丢弃结果并停止轮询），消除 GPS 请求泄漏
- `history.rs` 的桌面端死代码分支（`#[cfg(not(target_os))]`）改为显式 `compile_error!` 或删除，避免「桌面上根本没编译过」的误解
