# 更新日志

本文件记录 **ORIS Desktop** 的重要版本变更。发版前在顶部新增 `## <版本号>` 小节，GitHub Release 工作流会自动提取对应版本说明。

## [Unreleased]

### ⚡ 优化
- 新增 Windows / macOS / Linux 三平台 CI 检查工作流（前端校验 + Rust 核心单测与 Clippy）。
- 新增三平台自动化 GitHub Release 发布流与清爽表格版发布说明（含 `SHA256SUMS.txt` 校验）。

## 0.1.0 - 2026-11-29

### ✨ 新增
- **单一 Rust 后台服务架构**：独立 `oris-service` 统一接管 IMAP 邮件、系统通知与外部 Webhook；内部 GUI/CLI 走 Unix Socket / Named Pipe + `owner.token` JSON-RPC 鉴权通道，外部集成走 Axum 0.8 本地 HTTP API（含并发槽位限流、15s 全链路超时、禁浏览器 `Origin` 与优雅停机屏障）。
- **SQLite 持久化任务队列与安全迁移**：消息入队、摘要生成、语音播报全链路持久化，数据库升级前自动通过 SQLite Online Backup API 备份。
- **AI 摘要、验证码定向弹窗与 MiniMax TTS**：支持多渠道消息结构化摘要与语音播报；内置防 Prompt 注入约束与原文子串 `evidence` 核验，验证码自动弹窗提醒且不在语音中直接播报；模型解析失败时保留原文降级兜底。
- **在位感知与定时提醒**：结合键鼠活跃度、静音时段、可选本地摄像头在位检测控制播报时机（离开暂存、回来汇总）。
- **工程质量保障**：前端 Vitest/ESLint/TypeScript/i18n 统一门禁，Rust 后端累计 440+ 单元测试并通过严格 Clippy 检查。
