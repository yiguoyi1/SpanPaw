# SpanPaw 版本计划 / Roadmap

| 版本 / Version | 目标 / Goal | 验证方式 / Evidence |
| --- | --- | --- |
| v0.9.6 | 操作一致性、能力发现、错误提示 / Consistent operations, discovery and diagnostics | 同一请求在 CLI、MCP 和流水线中有明确的能力边界和错误原因。Check supported options and error results across all three entry points. |
| v0.9.7 | 幂等保护、操作回执、异常恢复 / Idempotency, receipts and recovery | 测试丢回复、同键竞争、回执损坏和流水线中断。Check file bytes and recorded versions after disconnects, concurrent claims, corruption and interruption. |
| v0.9.8 | 真实 Agent 任务评测与专项修正 / Real agent tasks and targeted fixes | 用独立判题记录成功率、非预期写入、恢复、调用次数与完整 token 成本。Score task completion, unintended changes, recovery, calls and total tokens independently. |
| v1.0 RC | 接口冻结、兼容性及全面回归 / Interface freeze, compatibility and full regression | 核对已发布调用、文档、安装包和客户端兼容性。Replay supported calls, documentation, packages and client integrations. |

[异常恢复设计与操作说明](recovery.zh-CN.md) · [Recovery guide](recovery.md)

v0.9.7 的故障实验使用可重复的程序输入。真实 Agent 自主选用工具和完成任务的评测属于 v0.9.8。

The v0.9.7 checks use deterministic inputs. Measuring whether agents select the tool and complete tasks independently belongs to v0.9.8.
