# ORIS Desktop

<p align="center">
  <strong>中文</strong> | <a href="./README.en.md">English</a>
</p>

<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows-lightgrey.svg" alt="Platform: macOS | Windows" />
  <a href="https://github.com/c-jayden/oris-desktop/releases"><img src="https://img.shields.io/github/v/release/c-jayden/oris-desktop?include_prereleases&label=Release" alt="Release" /></a>
</p>

本地优先的桌面 AI 消息简报与语音播报助手，由单一独立 Rust 后台服务（`oris-service`）、命令行工具（`oris`）与 Tauri 2 桌面端构成。

## 核心特性

- **多源消息聚合**：统一接入本地 HTTP API / Webhook、只读 IMAP 邮件与系统通知，通过 SQLite 持久化队列可靠调度。
- **AI 摘要与验证码弹窗**：自动将零散消息汇总为语音简报；识别到验证码时通过独立悬浮窗展示，不在语音中直接读出。
- **在位感知与免打扰**：结合键鼠活跃度与可选本地摄像头检测（YuNet / SFace）判断在位状态，配合静音、会议检测与免打扰时段，实现「离开暂存、回来汇总」。
- **自然语言定时提醒**：支持单次、每日与间隔提醒计划，可手动配置或通过 AI 解析自然语言生成预览并创建。
- **语音播报与悬浮字幕**：内置 MiniMax TTS 语音合成、自定义发音词典与非抢焦悬浮字幕。

## 支持平台

- **macOS**（Apple Silicon）
- **Windows 10 / 11**（x64）

> Linux 暂不提供官方桌面打包，但 Rust 核心服务架构保持跨平台兼容。

## 快速开始

### 1. 下载安装

前往 [GitHub Releases](https://github.com/c-jayden/oris-desktop/releases) 下载对应平台的最新构建包（当前为 Beta 阶段）。

### 2. 基础配置

- **语音播报**：在应用设置中填入 MiniMax API Key 即可使用原文播报与手动播放。
- **AI 摘要与提醒解析**：在设置中配置兼容 OpenAI 接口的摘要模型（`/v1` 或 `/chat/completions`）。
- **邮件与通知**：IMAP 邮箱与系统通知均为可选功能，按需开启与授权。开发环境变量可参考 [`.env.example`](./.env.example)。

## 本地 HTTP API

默认监听 `http://127.0.0.1:17653`（实际地址以应用内 **连接 → 外部请求** 为准）。在应用内新增来源获取 Bearer Token 后即可推送消息：

```sh
curl --fail-with-body "http://127.0.0.1:17653/v1/speak" \
  -H "Authorization: Bearer $ORIS_HTTP_TOKEN" \
  -H "Idempotency-Key: $(uuidgen)" \
  -H "Content-Type: application/json" \
  --data '{"text":"构建已完成。","ttl_seconds":3600}'
```

- `/v1/speak`：按原文直接播报，不经过事件摘要合并。
- `/v1/events`：提交结构化事件，按来源策略进行 AI 摘要与合并。

## 本地开发

技术栈：Tauri 2 · Rust (Axum + SQLite) · React 19 · TypeScript · Tailwind CSS v4

```bash
pnpm install --frozen-lockfile
pnpm check            # 前端类型、Lint、i18n、格式与单测检查
pnpm lint:rust        # Rust Clippy 检查
pnpm tauri dev        # 启动桌面开发环境
pnpm tauri build      # 构建桌面安装包
```

## 相关文档

- [产品行为规范](./PRODUCT.md)
- [代码架构说明](./docs/ARCHITECTURE.md)
- [开发与校验指南](./docs/DEVELOPMENT.md)
- [macOS 独立发布指南](./docs/MAC_RELEASE.md)
- [Windows 打包与原生依赖](./scripts/windows/README.md)
- [更新日志](./CHANGELOG.md)

## 开源协议

本项目基于 [MIT License](./LICENSE) 开源。内置本地人脸模型与原生依赖的第三方许可信息见 [MODEL_LICENSES.md](./src-tauri/resources/MODEL_LICENSES.md)。
