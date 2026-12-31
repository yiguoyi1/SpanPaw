# SpanPaw 版本计划 / Roadmap

| 版本 / Version | 目标 / Goal | 验证方式 / Evidence |
| --- | --- | --- |
| v0.9.6 | 操作一致性、能力发现、错误提示 / Consistent operations, discovery and diagnostics | 同一请求在 CLI、MCP 和流水线中有明确的能力边界和错误原因。Check supported options and error results across all three entry points. |
| v0.9.7 | 幂等保护、操作回执、异常恢复 / Idempotency, receipts and recovery | 测试丢回复、同键竞争、回执损坏和流水线中断。Check file bytes and recorded versions after disconnects, concurrent claims, corruption and interruption. |
| v0.9.8 | 源码定位、批量修改与联合审批 / Source search, scoped edits and group review | 用独立脚本核对行号、输出字节、冲突后的原件和已提交步骤。Compare checked outcomes with ripgrep and Python. |
| v0.9.9 | 首次调用、原文交付与文档编辑 / First calls, exact exports and document edits | 用 CLI 与 MCP 交叉检查选区、回执、分页与审批，独立解析输出文件。Check the same selections, receipts, pages and approvals through both interfaces and verify the saved files with independent readers. |
| v0.10.0 | 流水线预检、参数纠错与回执保真 / Pipeline checks, argument hints and reliable receipts | 检查预检失败时的文件内容，并在缩小回复预算后用原键核对错误码和已提交步骤。Verify that preflight failures leave files unchanged and a small reply budget preserves the error and committed steps in the receipt. |
| v1.0 RC | 接口冻结、兼容性及全面回归 / Interface freeze, compatibility and full regression | 核对已发布调用、文档、安装包和客户端兼容性。Replay supported calls, documentation, packages and client integrations. |

[异常恢复设计与操作说明](recovery.zh-CN.md) · [Recovery guide](recovery.md)

v0.9.8 至 v0.10.0 用可复现的任务验证文件结果和调用开销。尚未系统测量 Agent 的自主选择率、端到端成功率或完整对话成本。

The checks from v0.9.8 through v0.10.0 use reproducible tasks to validate file results and measure request and response costs. We have yet to measure how often agents choose the tool, how often they finish a task, or how much a full conversation costs.
