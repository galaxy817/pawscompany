# 🐾 PawLink — 双人跨公网实时互联桌面小狗（Antigravity & 网页版 Gemini 双源协同版）

专为一对分别运行 **macOS（Apple Silicon / Intel）** 与 **Windows（Win10 / Win11）** 的伙伴打造的超轻量桌面陪伴宠物：
- **极致轻量与零打扰**：安装包约 **6 MB**，常驻内存 **25–42 MB**，离线睡眠自动降至 **2 FPS**（CPU 占用 `< 0.3%`）；无边框全透明、**128×128 Alpha 像素级鼠标穿透**、全局置顶且**绝不抢占当前窗口输入焦点**（macOS `ActivationPolicy::Accessory` + 非激活窗口 / Windows `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`）。
- **Antigravity + 网页版 Gemini 双源深度联动**：
  - **免插件开箱即用（Level 1 + Level 2）**：无需安装任何插件，自动识别桌面端 `Google Antigravity` 进程/前台窗口与浏览器前台 `Google Gemini` 网页标签页（内置 1.5s 升温滤波 + 15s 防闪烁冷却 + **默认开启工程名/对话标题隐私脱敏**）。
  - **网页版 Gemini 双向完整版扩展（Level 3，`probes/gemini-web-extension/`）**：支持后台标签页捕获「输入提问中 → Gemini 流式生成 / Canvas / Deep Research 运行中 → 回答生成完毕（双端小狗同步欢跳提醒）」，并支持点击小狗呼出迷你输入框一键 **`@Gemini`（或 `@g 内容`）直接投递提问至网页版 Gemini**！
  - **Antigravity 极简遥测探针（Level 3，`probes/antigravity-vsix/`）**：不足 4 KB 的无 UI 插件，精准捕获敲代码与 Antigravity Agent 任务运行/完成事件。
- **全局 VPN（TUN Fake-IP 模式）与手机热点 100% 兼容**：
  - 公网严格走标准 **`TCP:443` `WSS`**（默认直连免服务端代码的 **Supabase Realtime**，同时附带可一键部署自定义域名的 **Cloudflare Workers + Durable Objects 休眠中继**），内置网卡路由指纹秒级监听，开关全局 TUN 或切换热点 **2 秒内静默自愈重连**。
  - 本机通信采用 **Chrome Native Messaging (`stdio` 管道)** + **macOS Unix Domain Socket (`/tmp/pawlink-<user>.sock`) / Windows Named Pipe (`\\.\pipe\pawlink-<user>`)** + 纯 IPv4 字面量 **`127.0.0.1:47921`** 兜底，严禁使用 `localhost` 域名，彻底杜绝 TUN 模式 `Fake-IP` 劫持与 `gemini.google.com` CSP 拦截。
- **精致双皮肤 + 自定义序列帧**：内置程序化像素风 **🐕 柴犬** 与 **🐩 白修勾（马尔济斯）** 双皮肤，随时在系统托盘或设置面板一键切换，亦支持直接上传任意横向 PNG Sprite Sheet 自定义皮肤。

## 目录结构

```text
pawlink/
├── .github/workflows/release.yml     # GitHub Actions 免费云端双系统自动编译打包流水线
├── desktop-pet/                      # Tauri v2 跨平台桌宠主工程（Rust 核心后端 + TS Canvas 前端）
│   ├── src/                          # 柴犬/白修勾像素引擎、抢占式 FSM、气泡与 @Gemini 迷你输入框
│   └── src-tauri/                    # 双系统底层穿透/无焦点 API、WSS:443 自愈引擎、多源仲裁与 IPC 中枢
├── probes/
│   ├── gemini-web-extension/         # 网页版 Gemini 双向联动 Chrome/Edge/Arc/Brave MV3 扩展源码
│   └── antigravity-vsix/             # Google Antigravity / VS Code 极简状态探针源码
├── dist-addons/                      # 已预打包好、解压即可直接安装的扩展包（.vsix 与 MV3 扩展 .zip）
├── relay-server/                     # 可选：Cloudflare Workers + Durable Objects (WSS:443) 服务端源码
└── scripts/
    └── macos-allow-unsigned.command  # macOS 免 $99 证书一键绕过 Gatekeeper 放行脚本
```

## 快速开始指南

### 第一步：使用 GitHub Actions 免费一键云端编译双系统安装包
1. 在 GitHub 新建一个私有或公开仓库，将解压后的全部文件推送上去：
   ```bash
   git init && git add . && git commit -m "feat: init PawLink dual desktop pet"
   git branch -M main
   git remote add origin https://github.com/<你的用户名>/<仓库名>.git
   git push -u origin main
   ```
2. 打开 GitHub 仓库顶部的 **Actions** 标签页 → 点击左侧 **Build & Package PawLink** → 点击右侧 **Run workflow**（或推送标签 `git tag v0.1.0 && git push origin v0.1.0` 自动创建 Release）。
3. 约 4–6 分钟编译完成后，直接下载产物：
   - **macOS 端**：下载 `PawLink-macOS-Universal.dmg`（同时原生支持 Apple Silicon M1–M4 与 Intel），将 `PawLink.app` 拖入 `/Applications` 后，双击随附的 `macos-allow-unsigned.command`（或在终端执行 `xattr -cr /Applications/PawLink.app`）即可免签名永久顺畅打开。
   - **Windows 端**：下载单文件免安装便携版 `PawLink-Windows-x64-Portable.exe`（Win10 1803+ / Win11 内置 WebView2 双击即用；首次若弹出 SmartScreen 蓝框，点击「更多信息 → 仍要运行」即可）。

### 第二步：30 秒配置免费 `WSS:443` 公网互联中继
#### 方式 A：Supabase Realtime 零代码方案（推荐）
1. 登录 [Supabase](https://supabase.com/) 免费创建一个新项目（Region 推荐选 **Northeast Asia (Tokyo)** 或 **Southeast Asia (Singapore)**，国内外直连与全局 VPN 双端延迟均极低），**无需创建任何数据库表**。
2. 在项目的 **Project Settings → API** 复制 `Project URL`（形如 `https://xxxx.supabase.co`）与 `anon / publishable` Key。
3. 双方右键桌面小狗 → 点击 **⚙️ 设置**（或点击系统托盘/菜单栏小狗图标 → **配对房间与 WSS:443 设置**）：
   - 填入相同的 **6 位房间暗号**（例如 `paw-520888`）；
   - 选择 `Supabase Realtime`，填入上述 URL 与 Key，点击 **保存并重连**，状态灯变为绿色 `● WSS:443 已加密互联` 即配对成功！

#### 方式 B：自建 Cloudflare Durable Objects（自有域名 `WSS:443`）
若你有托管在 Cloudflare 的自定义域名，进入 `relay-server/` 执行 `npx wrangler deploy`，绑定自定义域名路由（如 `relay.example.com`），随后在桌宠设置切换为 `自定义 WSS:443 端点` 并填入 `wss://relay.example.com/ws` 即可（空闲期间自动休眠零计费）。

### 第三步：按需启用网页版 Gemini 与 Antigravity 深度探针（Level 3）
- **网页版 Gemini 用户（强烈推荐）**：
  1. 先启动一次 `PawLink` 桌宠客户端（会自动在当前用户目录注册免管理员权限的浏览器 Native Messaging 管道清单）。
  2. 打开 Chrome / Edge / Arc / Brave 访问 `chrome://extensions`，开启右上角 **开发者模式**，点击 **加载已解压的扩展程序**，选择本项目的 `probes/gemini-web-extension` 文件夹（或解压 `dist-addons/pawlink-gemini-web-extension.zip`）。
  3. 现在打开 `https://gemini.google.com` 提问或运行 Deep Research，对方桌面的小狗会实时同步你的创作与 AI 思考节奏；点击本机小狗打开 `💬 传信/@G`，切换到 `✨ @Gemini 网页`（或直接输入 `@g 你的问题`）即可从桌面任意角落一键向网页版 Gemini 发起提问！
- **Google Antigravity 用户（可选升级）**：
  1. 打开桌面版 Google Antigravity，按 `Cmd+Shift+P` / `Ctrl+Shift+P` 输入 `Extensions: Install from VSIX...`。
  2. 选择 `dist-addons/pawlink-antigravity-probe-0.1.0.vsix` 安装即可开启毫秒级编码与 Agent 任务联动。
