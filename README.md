# RustReader — 基于 Rust + Tauri 的 Windows 读书软件

一个使用 Rust + Tauri 2.0 开发的轻量 Windows 电子书阅读器，专为大量 TXT 文本阅读而设计。

## ✨ 功能特性

### 阅读体验
- **TXT 编码自动识别**：支持 UTF-8、UTF-16、GB18030、Big5、Shift-JIS、EUC-JP、EUC-KR 等编码，带 BOM 优先检测，采样检测大文件时仍能快速打开
- **滚动窗口渲染**：大文件只渲染当前窗口附近的文本，5 MB 以上文件也能流畅翻页
- **随窗口宽度自动换行**：拉大 / 全屏时每行字数自动增加，不再固定字数
- **自定义右侧滚动条**：按真实阅读位置精确显示进度，拖动可任意跳转
- **记住上次阅读**：关闭后重新打开，自动回到上次的文件、页码与精确字符位置；窗口大小和位置也会恢复

### 文件浏览
- **左侧双区文件树**：上半区显示目录结构，下半区只显示当前目录层级的 TXT 文件；可折叠、可拖拽调整宽度与上下比例
- 文件树状态（展开目录、当前目录、宽度、比例）持久保存，打开新文件不重置

### 书签与查找
- **书签**：绿色图标添加（记录视口顶部精确位置）、橙色图标查看浮窗列表，右键书签可删除
- **查找**：Ctrl+F 或点击放大镜打开搜索框，「下一个 / 上一个」按钮切换命中，F3 继续向下搜索，到达末尾提示「没有更多了」；**简繁体统一搜索**（搜简体可命中繁体文本）

### 阅读设置
- **字体**：衬线、黑体、楷体、宋体、等宽五种，支持粗体开关
- **字号 / 行距**：可调
- **文字颜色与背景色**：点击色块弹出调色面板（色相条 + 饱和度/亮度平面 + 十六进制输入 + 24 个预设色）
- **10 组配色方案**：浅色、纸黄、深色、莫兰迪、清爽、马卡龙、中性、雾色、奶油、夜蓝；自定义背景色时工具栏自动跟随变色
- **原文排版开关**：可切换是否按文件原始硬回车排版
- **按屏分页**：页数按实际一屏字符数动态计算，PageDown 精确翻一屏
- **键盘导航**：↑↓ 移动 1 行，←→ 移动 5 行，PageUp/PageDown 翻页，长按持续移动

### 书架管理（iPad 图书风格）
- 右上角「管理」菜单：**选择**模式（书目变灰 + 左下角垃圾桶批量删除、网格封面右下角 / 列表左侧圆圈、拖拽框选、按住左键滚轮跨页框选）、**格状 / 列表**显示切换、**最近 / 书名**排序；显示与排序偏好自动保存

### 目录收藏
- 收藏当前目录，顶部「收藏夹」按钮查看已收藏目录，一键跳转

## 🛠️ 技术栈

- **后端**：Rust + Tauri 2.0
- **前端**：原生 HTML / CSS / JavaScript（`src/` 目录，编译时嵌入二进制）
- **存储**：JSON（`%APPDATA%\com.reader.app\books.json`，含书架、书签、上次阅读记录）
- **编码检测**：`encoding_rs` + 启发式评分
- **打包**：NSIS 安装包（WebView2 运行时内嵌自动安装）

## 📁 项目结构

```
reader-app/
├── src/                    # 前端
│   ├── index.html          # 书架页
│   ├── reader.html         # 阅读页（文件树 / 搜索 / 书签 / 设置）
│   └── reader.css          # 样式
├── src-tauri/              # Rust 后端
│   ├── src/
│   │   ├── lib.rs          # 入口与命令注册
│   │   ├── models/         # 数据模型（Book / Bookmark / LastReading）
│   │   ├── services/       # 业务逻辑（导入、编码检测、存储、窗口状态）
│   │   └── commands/       # Tauri 命令接口
│   ├── Cargo.toml
│   └── tauri.conf.json
├── package.json            # @tauri-apps/cli
└── README.md
```

## 🚀 快速开始

### 下载使用

到 [Releases](https://github.com/joshddd/rustreader/releases) 下载 `RustReader_1.2.0_x64-setup.exe`，双击安装即可（首次安装会自动安装 WebView2 运行时）。

### 从源码构建

开发环境要求：

- [Rust](https://rustup.rs/) 工具链
- [Node.js](https://nodejs.org/)（仅用于安装 Tauri CLI）
- Visual Studio Build Tools（C++ 工具集）
- Microsoft Edge WebView2 Runtime（开发时需要）

```powershell
npm install
cargo tauri build --bundles nsis   # 生成安装包
# 或仅构建可执行文件：
cargo build --release              # 产物：src-tauri/target/release/rustreader.exe
```

开发模式：`cargo tauri dev`

> 注意：前端文件（`src/`）在构建时嵌入二进制，修改 HTML/CSS/JS 后需重新构建才能生效。

## ⌨️ 键盘导航

| 按键 | 行为 |
|---|---|
| ↑ / ↓ | 移动一行 |
| ← / → | 向文章开头 / 末尾移动 5 行 |
| PageUp / PageDown | 向文章开头 / 末尾翻页 |
| 空格 | 下一页 |
| Ctrl+F / F3 | 查找 / 继续查找 |

长按方向键或翻页键会持续移动 / 翻页，到文本开头或末尾自动停止。

## 📌 版本

- **v1.1.0**（2026-12-20）：新增键盘方向键导航（上下一行、左右 5 行、PageUp/PageDown 翻页，支持长按持续移动）。
- **v1.0.0**（2026-12-20）：首个正式版本，TXT 阅读、文件树、书签、简繁统一搜索、阅读设置、状态持久化。

## 📄 许可证

MIT License，见 [LICENSE](LICENSE)。
