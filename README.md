# SenWork

[![Release](https://github.com/senweaver/SenWork/actions/workflows/release.yml/badge.svg)](https://github.com/senweaver/SenWork/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

**SenWork** 是一款**面向软硬件综合开发的智能助手工作台**，提供桌面应用与命令行入口。它将 Rust 编写的 agent runtime 与 Tauri、React 桌面界面结合，帮助开发者围绕当前工作区与 AI 协作完成代码理解、任务执行和日常开发工作。

[English](#english)

## 功能概览

- **产品定位**：面向软硬件综合开发的智能助手工作台。
- **桌面端与 CLI**：通过 SenWork 桌面应用或 `senwork` 命令行在项目中工作。
- **智能助手协作**：围绕当前工作区进行代码问答、任务执行和会话管理。
- **模型与服务配置**：配置兼容的模型服务，并管理 MCP 服务及其他集成。
- **可扩展工作流**：支持技能、工具和后台任务等 agent 工作能力。
- **多平台发行**：GitHub Actions 可为 Windows、macOS 和 Linux 构建桌面安装包及 CLI 发行档案。

## 下载

前往 [GitHub Releases](https://github.com/senweaver/SenWork/releases) 下载最新发行版。发行包按平台提供，具体格式以对应 Release 中的附件为准。

## 快速开始

### 使用 CLI

首次运行时完成服务与模型配置：

```bash
senwork onboard
```

进入交互式会话：

```bash
senwork
```

也可以直接传入问题，或使用单次输出模式：

```bash
senwork "解释当前项目的主要模块"
senwork --print "总结这个工作区"
```

运行 `senwork --help` 查看全部命令和选项。

### 使用桌面应用

从 [GitHub Releases](https://github.com/senweaver/SenWork/releases) 下载与你的操作系统对应的安装包并安装。安装后的产品名称为 `senwork`。首次启动后，在应用设置中配置模型服务。

## 从源码构建

### 环境要求

- Rust 工具链（最低版本见根目录 `Cargo.toml` 的 `rust-version`）
- Bun（桌面前端依赖与脚本）
- 桌面构建所需的系统工具链：Windows 需要 MSVC C++ build tools 和 WebView2；macOS 需要 Xcode Command Line Tools；Linux 需要 Tauri 所需的 GTK、WebKitGTK 及系统开发库

### 构建 CLI

在仓库根目录执行：

```bash
cargo build --release --bin senwork
```

构建产物位于 `target/release/`（Windows 为 `target/release/senwork.exe`）。

### 启动桌面开发环境

```bash
cd desktop
bun install --frozen-lockfile
bun run tauri dev
```

## GitHub Actions 发布

仓库中的 `.github/workflows/release.yml` 是现有跨平台发行工作流。创建并推送符合 `vX.Y.Z` 格式的新版本标签后，GitHub Actions 会为 Windows、macOS 和 Linux 构建 CLI 与桌面发行包，并将产物附加到对应的 GitHub Release。

```bash
git tag vX.Y.Z
git push origin vX.Y.Z
```

请使用尚未发布过的新版本号。也可以在 GitHub 仓库的 **Actions** 页面手动运行 `Release` 工作流并填写版本标签。

## 技术栈

- Rust、Tokio
- Tauri 2、React、TypeScript
- Bun、Vite

## 版权与许可

SenWork 的部分源码及其版权标识来源于 SenWeaver 自有的 **SenWeaverCoding** 仓库；相关作品版权归 SenWeaver 所有。本项目的许可信息以仓库根目录的 [`LICENSE`](LICENSE) 为准。第三方依赖和组件仍遵循其各自的许可证。

---

<a id="english"></a>

## English

**SenWork** is an **intelligent assistant workbench for integrated hardware and software development**, available as a desktop app and command-line interface. It combines a Rust-based agent runtime with a Tauri and React desktop experience to help developers collaborate with AI around their workspace for code understanding, task execution, and day-to-day development.

### Highlights

- **Positioning**: An intelligent assistant workbench for integrated hardware and software development.
- **Desktop and CLI**: Work in a project through the SenWork desktop app or the `senwork` command.
- **Intelligent assistant collaboration**: Ask questions about a workspace, run tasks, and manage assistant sessions.
- **Model and service configuration**: Configure compatible model providers, MCP servers, and integrations.
- **Extensible workflows**: Use agent capabilities such as skills, tools, and background tasks.
- **Cross-platform releases**: GitHub Actions can build desktop installers and CLI archives for Windows, macOS, and Linux.

### Download

Get the latest build from [GitHub Releases](https://github.com/senweaver/SenWork/releases). Available assets are listed on each release page.

### Quick start

Configure a model service on first use:

```bash
senwork onboard
```

Start an interactive session or send a prompt directly:

```bash
senwork
senwork "Explain the main modules in this project"
senwork --print "Summarize this workspace"
```

Run `senwork --help` to see all available commands and options. For the desktop app, download and install the package for your operating system from [GitHub Releases](https://github.com/senweaver/SenWork/releases); the installed product name is `senwork`. Then configure a model provider in the app settings.

### Build from source

Requirements: the Rust toolchain (see `rust-version` in the root `Cargo.toml`), Bun, and the native toolchain required by Tauri. Windows requires the MSVC C++ build tools and WebView2; macOS requires Xcode Command Line Tools; Linux requires GTK, WebKitGTK, and the related development libraries.

Build the CLI from the repository root:

```bash
cargo build --release --bin senwork
```

Run the desktop app in development mode:

```bash
cd desktop
bun install --frozen-lockfile
bun run tauri dev
```

### GitHub Actions releases

The existing workflow at `.github/workflows/release.yml` builds CLI and desktop release assets for Windows, macOS, and Linux when a new `vX.Y.Z` tag is pushed. Use a version tag that has not already been published:

```bash
git tag vX.Y.Z
git push origin vX.Y.Z
```

You can also run the `Release` workflow manually from the repository's **Actions** page and provide a version tag.

### Copyright and license

Some source code and retained copyright notices in SenWork originate from SenWeaver's own **SenWeaverCoding** repository. The relevant works are copyrighted by SenWeaver. See the root [`LICENSE`](LICENSE) for this project's license; third-party dependencies and components remain subject to their respective licenses.
