# SpanPaw 版本计划 / Roadmap

| 版本 / Version | 目标 / Goal | 验证方式 / Evidence |
| --- | --- | --- |
| v0.9.6 | 操作一致性、能力发现、错误提示 / Consistent operations, discovery and diagnostics | 同一请求在 CLI、MCP 和流水线中有明确的能力边界和错误原因。Check supported options and error results across all three entry points. |
| v0.9.7 | 幂等保护、操作回执、异常恢复 / Idempotency, receipts and recovery | 测试丢回复、同键竞争、回执损坏和流水线中断。Check file bytes and recorded versions after disconnects, concurrent claims, corruption and interruption. |
| v0.9.8 | 源码定位、批量修改与联合审批 / Source search, scoped edits and group review | 用独立脚本核对行号、输出字节、冲突后的原件和已提交步骤。Compare checked outcomes with ripgrep and Python. |
| v1.0 RC | 接口冻结、兼容性及全面回归 / Interface freeze, compatibility and full regression | 核对已发布调用、文档、安装包和客户端兼容性。Replay supported calls, documentation, packages and client integrations. |

[异常恢复设计与操作说明](recovery.zh-CN.md) · [Recovery guide](recovery.md)

v0.9.8 先用可复现的开发任务做专项修正。真实 Agent 自主选择、端到端成功率与完整对话成本评测暂缓。脚本结果只说明这些输入下的行为与开销。

v0.9.8 focuses on reproducible developer tasks. Live agent trials are deferred. The scripts measure specific operations and replies. Tool adoption, end-to-end task success and entire conversations remain unmeasured.
