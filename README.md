<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.webp" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-light.webp" />
  <img alt="LumaView — Windows x64 原生单进程多窗口看图与按需 GPU 标注工作室" src="docs/assets/hero-light.webp" width="100%" />
</picture>

<br />

<p>
  <a href="https://github.com/hokaii6990-boop/LumaView/releases/latest"><img alt="Version" src="https://img.shields.io/badge/Release-v0.11.0-3F5FBF?style=flat-square" /></a>
  <a href="https://github.com/hokaii6990-boop/LumaView/actions/workflows/windows.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/hokaii6990-boop/LumaView/windows.yml?branch=main&style=flat-square&label=Windows%20checks" /></a>
  <img alt="Platform" src="https://img.shields.io/badge/Platform-Windows%20x64-0F172A?style=flat-square&logo=windows11&logoColor=white" />
  <img alt="Stack" src="https://img.shields.io/badge/Built%20with-Rust%202024%20%2B%20Direct2D-E11D48?style=flat-square&logo=rust&logoColor=white" />
  <img alt="Installer" src="https://img.shields.io/badge/Installer-5.5%20MB-059669?style=flat-square" />
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/badge/License-MIT-6366F1?style=flat-square" /></a>
</p>

<p>
  <b>用原生 GPU 速度还原每一帧光影，需要时按 <code>E</code> 秒变轻量标注工作室。</b><br />
  <sub>单进程多窗口 · 零后台常驻 · Display P3 ICC 色彩管理 · 14 套专属文件类型图标</sub>
</p>

<p>
  <a href="#下载与安装">下载与安装</a> ·
  <a href="#核心优势">核心优势</a> ·
  <a href="#界面预览">界面预览</a> ·
  <a href="#全格式与专属图标">格式与图标</a> ·
  <a href="#性能基准">性能基准</a> ·
  <a href="#快捷操作与工作流">快捷操作</a> ·
  <a href="#架构与本地构建">架构与构建</a>
</p>

</div>

---

## 下载与安装

前往 [**GitHub Releases**](https://github.com/hokaii6990-boop/LumaView/releases/latest) 下载最新版本安装包 **`LumaView-Setup-0.11.0-x64.exe`**（`5.5 MB`，SHA-256 见对应 Release 说明）：

- **轻量用户级安装**：免管理员权限（Zero UAC），零后台常驻服务，零遥测；支持注册 JPG / PNG / WebP / GIF / SVG / HEIC / AVIF / DNG 等 14 套专属文件图标。
- **自动验签更新**：公开版内置 **GitHub Releases 自动检查更新**（仅内嵌 Ed25519 **公钥**，不含任何私有网关地址或密钥）；点击「设置 → 关于」即可检查、下载、校验 SHA-256 + Ed25519 签名并平滑重启升级。
- **SmartScreen 提示**：由于开源构建暂未购买商业代码签名证书，首次运行可能触发 Windows SmartScreen 提示，可先核对 Release 页面的 SHA-256 校验和后点击「仍要运行」。

---

## 核心优势

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/bento-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/bento-light.png" />
  <img alt="LumaView 核心优势一览" src="docs/assets/bento-light.png" width="100%" />
</picture>

---

## 界面预览

### 日夜双主题 · 照片永远是主角

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/showcase-viewer-dark.webp" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/showcase-viewer-light.webp" />
  <img alt="LumaView 日夜双主题看图界面" src="docs/assets/showcase-viewer-light.webp" width="100%" />
</picture>

<p align="center">
  <sub>左侧浅色模式开启胶片栏 (<code>G</code>) 与 EXIF 抽屉 (<code>I</code>)，右侧深色模式保持极简低干扰沉浸画布。按 <code>Tab</code> 可进入无边框极简模式。</sub>
</p>

<br />

### 按需 GPU 标注与调色工作室

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/showcase-editor-dark.webp" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/showcase-editor-light.webp" />
  <img alt="LumaView Direct2D 标注工作室与深色调色面板" src="docs/assets/showcase-editor-light.webp" width="100%" />
</picture>

<p align="center">
  <sub>平时纯看图<b>零编辑器开销</b>；按 <code>E</code> 瞬时切换 13 款 Direct2D 工具（箭头 / 矩形 / 椭圆 / 画笔 / 荧光笔 / 文字 / 序号 / 马赛克 / 模糊 / 裁剪 / 调色）。支持标注列表悬停定位、副本序号顺延与底图效果排序。</sub>
</p>

<br />

### 细节打磨 · 每个弹窗都克制而清晰

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/showcase-panels-dark.webp" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/showcase-panels-light.webp" />
  <img alt="LumaView 设置界面、批量导出副本与大图快速预览" src="docs/assets/showcase-panels-light.webp" width="100%" />
</picture>

---

## 全格式与专属图标

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/formats-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/formats-light.png" />
  <img alt="LumaView 14 种极简斜切微彩文件类型图标" src="docs/assets/formats-light.png" width="100%" />
</picture>

- **内置零依赖解码（11 种）**：JPEG、PNG、WebP、GIF、BMP、ICO、TIFF、TGA、QOI、SVG、SVGZ（`resvg` 矢量渲染 + 系统字体回退）。
- **本机 WIC 编解码器扩展**：HEIC、HEIF、AVIF、DNG、JPEG XR 等格式视系统已安装的 WIC 解码器自动启用。
- **色彩与动图**：`moxcms` 将内嵌 Display P3 / Adobe RGB 等 ICC 配置精准转换至 sRGB；GIF、动画 WebP、APNG 支持播放 / 暂停（`K`），大于 8 MiB 的动图按帧流式解码（首次循环结束前可能暂未统计总帧数）。
- **保存与一致性保护**：翻页命中缓存时在后台核对文件大小、修改时间与创建时间（外部工具保留属性时可用 `F5` 强制刷新）；覆盖原图前再次核对版本，发生冲突时引导另存。

---

## 性能基准

产物大小取自公开构建 `v0.11.0`（GitHub Releases 验签通道）；耗时基准使用 `--release` 配置于本机实测（`v0.10.2`）：

| 指标 | 实测结果 | 说明 |
|---|---:|---|
| 安装包体积 | **5.5 MB** | `LumaView-Setup-0.11.0-x64.exe`（`5,452,604 B`），免管理员权限 |
| 主程序单文件 | **8.0 MB** | `LumaView.exe`（`8,005,632 B`），LTO + strip |
| 连续打开 100 张 JPEG（首张） | **21.81 ms** | `1056×594` 样图，提交加载至渲染完成 |
| 连续打开 100 张 JPEG（中位数 / P95） | **7.14 ms / 7.77 ms** | 不含进程与 GPU 初始化 |
| 胶片栏首图 / 首屏缩略图就绪 | **35.0 ms / 43.7 ms** | 含可见缩略图与相邻预读调度 |
| 连续 8 张胶片栏翻页总耗时 | **107.0 ms** | 后续单张渲染 **3.8–4.9 ms** |

<details>
<summary><b>复现基准测试命令</b></summary>

```powershell
# 连续打开 100 个本地 JPEG 文件（1056 × 594 样图）
cargo test --release --locked -p lumaview-app native_navigation -- --ignored --nocapture

# 胶片栏首图、首屏缩略图与 8 次翻页耗时（可选指定本机大图）
$env:LUMAVIEW_BENCH_JPEG = 'D:\Photos\sample.jpg'
cargo test --release --locked -p lumaview-app native_filmstrip_navigation -- --ignored --nocapture
Remove-Item Env:LUMAVIEW_BENCH_JPEG
```

</details>

---

## 快捷操作与工作流

| 精选工作流 | 触发方式 | 体验亮点 |
|---|---|---|
| **双图并排对比** | `Ctrl+B` | 两个独立窗口按图像相对位置双向同步缩放与平移；进入编辑暂停联动，关任一窗口自动解绑 |
| **胶片栏选图** | `G` | 点击栏顶选择排序方式，点箭头切换升降序。拖动右边缘调宽，拉宽后显示文件名，双击边缘恢复默认宽度 |
| **剪贴板即开即标** | `Ctrl+V` | 直读 Windows 24/32 位 DIB 位图；当前窗口有图时自动新建内存窗口，按 `E` 标注后可另存 |
| **大图秒开预览** | 自动触发 | 针对 ≥1200 万像素、≤64 MiB 且编解码器支持的 JPEG 先显低清预览，原图就绪后无感替换 |
| **安全批量导出** | `Ctrl+E` | PNG / JPEG / WebP / BMP 转换与等比缩放，自动追加 `_export` 永不覆盖原图 |

<details>
<summary><b>展开全部快捷键速查</b></summary>

| 操作 | 快捷键 |
|---|---|
| 打开图片、粘贴位图、新建窗口 | `Ctrl+O`、`Ctrl+V`、`Ctrl+N` |
| 并排对比（双向同步缩放和平移） | `Ctrl+B` 选第二张图，再按一次解除同步 |
| 极简模式、全屏、置顶 | `Tab`、`F11`、`T` |
| 翻页、胶片栏、图片信息 | `←` / `→`、`G`、`I` |
| 适配窗口、原始尺寸、取显示色 | `0`、`1`、按住 `Alt` 移动鼠标 |
| 旋转、水平翻转、播放或暂停动图 | `R` / `L`、`H`、`K` |
| 刷新、重命名、回收 | `F5`、`F2`、`Delete` |
| 设置、快捷键速查 | `,`（逗号）、`F1` |
| 开始标注、退出编辑 | `E`、`Esc` |
| 标注时临时平移画布 | 按住 `Space` 并用鼠标左键拖动 |
| 打开标注列表、切换选中标注 | `Ctrl+L`、`Tab` / `Shift+Tab` |
| 创建标注副本、删除选中标注 | `Ctrl+D`、`Delete` |
| 上移一层、下移一层 | `Ctrl+]`、`Ctrl+[` |
| 编辑选中的文字、换行、完成输入 | `Enter`、`Shift+Enter`、`Enter` |
| 复制当前图像或编辑结果 | `Ctrl+C` |
| 复制并返回看图，不保存标注 | 编辑模式下 `Ctrl+Shift+C`，或顶部更多菜单 |
| 看图时复制文件路径 | 看图模式下 `Ctrl+Shift+C` |
| 覆盖原图、另存为 | `Ctrl+S`、`Ctrl+Shift+S` |
| 调整尺寸、转换格式、批量导出副本 | `Ctrl+E` |

<sub>交互细节：图片上滚轮以鼠标位置为缩放中心，胶片栏上滚轮前后翻页；设置为滚轮翻页时按住 `Ctrl` 仍可缩放；触控板小幅滚动会累积至一格再翻页。输入文字时空格仍用于打字。</sub>

<sub>标注细节：点击顶部「标注」可按从前到后查看对象，悬停定位、单击选中；小窗口自动改为画布浮层。马赛克与模糊先作用于底图并支持在底图效果间排序；创建副本保留样式且序号自动顺延。</sub>

</details>

<details>
<summary><b>展开批量调整尺寸与导出副本说明</b></summary>

在看图或标注时按 `Ctrl+E`，或在看图窗口右键选择「调整尺寸与批量导出」（空窗口也可直接选图）：

1. **输入范围**：默认导出当前图片（含旋转、翻转与已完成编辑）；动图需先按 `K` 暂停后导出当前帧。多选批处理从磁盘逐张读取，忽略窗口内临时编辑并跳过识别出的动图。
2. **输出格式**：PNG、JPEG、WebP 或 BMP；点击 JPEG 旁百分比可切换 `70%`、`80%`、`92%`、`100%`。标注会合并进像素，不保留原始 EXIF，JPEG 透明区域铺白。
3. **等比缩放**：原图、长边（仅缩小）、宽度、高度（可放大）或比例（`1%`–`400%`）。单边上限 `32768 px`，输出与中间图像各限 `6400 万`像素。
4. **安全输出**：默认保存至第一张源图同目录的 `LumaView 导出` 文件夹（剪贴板图片需指定目录）。自动追加 `_export`，重名从 `_export_2` 递增，永不覆盖已有文件，也不清除编辑历史或未保存状态。
5. **容错与中断**：单张异常自动继续；按 `Esc` 或点击「停止」会在当前文件处理完毕后停止并保留已完成副本，结果页可查看失败原因或定位最后一个导出文件。

</details>

---

## 架构与本地构建

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/architecture-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/architecture-light.png" />
  <img alt="LumaView 4-Crate 模块化 Rust 架构与渲染管线" src="docs/assets/architecture-light.png" width="100%" />
</picture>

- **工程边界**：工作区拆分为 `lumaview-core`、`lumaview-image`、`lumaview-editor`、`lumaview-app` 四个 crate，另含独立签名工具 `tools/lumaview-sign` 与可选自建更新网关 `server/lumaview-update-gateway`。
- **更新与回滚**：发布包经 `verify-package.ps1` 核对版本、哈希、压缩内容与签名格式；客户端安装时验证 Ed25519 签名与 SHA-256。升级/卸载不强杀运行中窗口；若新版在创建窗口前异常退出，请保留安装目录下的 `LumaView.exe.old.<pid>` 并使用已验证的旧版安装包恢复。网关通过 systemd `StateDirectory` 持久化当日流量，清单在上传完成后切换。
- **状态保护**：误关编辑窗口可取消退出；升级前请完成编辑与导出，并先保存或关闭剪贴板内存图片。

### 环境要求

Windows x64 · Rust stable MSVC 工具链 · Visual Studio C++ Build Tools · Windows SDK（含 `rc.exe`）· PowerShell 7 · Python 3.10+ · Inno Setup 6（打包）

### 常用命令

```powershell
# 构建主程序
cargo build --locked -p lumaview-app

# 常规检查（工作区与签名工具格式、严格 Clippy、Rust 测试、Python 网关测试；CI 同款）
pwsh -NoProfile -File scripts/check.ps1

# 桌面检查（额外运行隐藏窗口 Direct2D 用例；设置 LUMAVIEW_TEST_SHOTS 可保存布局截图）
pwsh -NoProfile -File scripts/check.ps1 -Desktop

# 本地预览构建（关闭联网更新，产物位于 dist/preview/<版本号>/stage/LumaView.exe）
pwsh -NoProfile -File scripts/build-release.ps1 -LocalOnly

# 构建 GitHub Releases 公开验签包（仅内嵌公钥与仓库名，含泄露拦截检查）
pwsh -NoProfile -File scripts/build-release.ps1 -Channel github -RequireUpdate

# 预览发布流程（需 git-cliff 与发布签名环境，-DryRun 不推送不发布；-PublishGitHub 同步发布 GitHub Release）
pwsh -NoProfile -File scripts/release.ps1 minor -DryRun
```

> <sub>预览版与安装版共用单实例锁和用户偏好，试用前请先保存并退出已运行的 LumaView 实例。真实发布会在桌面检查、构建与打包完成后才提交、打标签并默认推送/上传（可用 `-SkipPush` / `-SkipPublish` 分别控制），正式产物输出至 `dist/release/`。</sub>

---

<div align="center">

<img src="assets/lumaview.svg" width="32" height="32" alt="LumaView" />

<br />

<sub><b>LumaView</b> · 基于 <a href="LICENSE">MIT 协议</a>开源 · <a href="CHANGELOG.md">更新日志</a> · <a href="CONTRIBUTING.md">参与贡献</a> · <a href="SECURITY.md">安全政策</a></sub>

</div>
