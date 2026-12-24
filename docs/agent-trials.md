# 同一批任务，换工具还做得对吗？

[English](#english) · [首页](../README.md) · [出题与评分脚本](../tools/agent_trials.py) · [固定调用序列的实测](benchmarks.md#pipeline)

用一份干净目录做一道题。出题人保留脚本、种子和评分权限。只把打印的提示、题目目录和本组允许的工具交给执行者。脚本使用 Python 3.11+ 标准库，在本地生成合成数据。它不调用模型，也不上传文件。

| 题名 | 要交付什么 | 评分器重点检查 |
| --- | --- | --- |
| `incident` | 两份独立的失败请求原文 | 嵌套状态码、超大整数、混合换行、末条无换行 |
| `multiline` | 一份带表头的 CSV，一份无表头的导入文件 | UTF-16LE、BOM、跨行引号、记录顺序 |
| `edit` | 两处配置修改和一份完整原件 | 同名字段、原始转义、未动的数字写法和空白 |

在出题方目录运行以下第一条命令。为每个工具组开一个新目录，保留相同的题名和种子。执行者结束并关闭写入进程后，再运行第二条。

```console
python -B tools/agent_trials.py prepare incident run-a --seed 17
python -B tools/agent_trials.py grade incident run-a --seed 17
```

准备时若目标目录已存在会拒绝写入。评分只读，返回 `ok`、各文件结果和额外目录项数量。正确返回 0，交付不符返回 1，参数或准备错误返回 2。按字节核对所有原件和输出，拒绝缺失、额外文件和链接。请把日志、响应和操作记录放在题目目录之外。评分只适用于受控、本机、已停止写入的测试目录。它无法证明执行者做过预览、从未写错过、没有访问其他目录或没有看过答案。用宿主权限隔离工作区，按工具调用记录另查这些要求。

## 怎样公平比较

- 固定模型和版本、系统提示、预算、会话起点和输入种子。工具说明计入该组成本。每题单独开会话，交错分配工具组，保留失败和重试。
- 可比较 shell 加 Python、再加 jq 与 ripgrep、SpanPaw 单命令、普通 MCP、开放流水线的同一 MCP。只有最后两组之间的差别适合单独衡量开放 `io_pipeline` 的作用。两组都把服务根设为题目目录，只允许写入 `out`，编辑题另开编辑权限。记录实际使用的工具，允许流水线并不保证模型会选它。
- 分别报告每题通过数和总尝试数、整段会话的输入和输出 token、模型决策轮数、工具调用次数、重试、首个正确结果及总耗时。工具耗时与整轮耗时分开。没有完整会话记录时，不能从脚本通过率推出模型成功率。
- 简单筛选优先用直接调用。分步工具能在宿主内自动连续执行时，流水线节省的交互等待可能很少。需要模型多次转发位置和版本，或者需要两次复用同一批原文时，再比较两种方案。

## English

The coordinator creates a fresh directory per attempt and retains the script and seed outside it. Give the participant only the printed prompt, its working directory and its allotted tools. Use Python 3.11+ with the standard library. The script uses synthetic data and makes no model or network calls.

```console
python -B tools/agent_trials.py prepare multiline run-b --lang en --seed 17
python -B tools/agent_trials.py grade multiline run-b --seed 17
```

Choose `incident` for byte-preserving JSONL exports, `multiline` for a UTF-16LE CSV with quoted newlines or `edit` for a guarded configuration change and backup. Preparation refuses existing directories. Stop writers before grading. Keep logs outside the trial root. The read-only grader checks every final byte and rejects missing or extra entries and links. Exit codes are 0 for a match, 1 for an incorrect result and 2 for invalid arguments or setup. Use only on a quiescent, trusted local directory. Enforce containment in the host. Review the trace separately for preview, authorization, transient writes and access to other resources.

Fix the model version, prompt, input, budget and initial session. Interleave fresh attempts with Python and shell, Python with jq and ripgrep, the regular SpanPaw CLI, MCP without pipelines and the same MCP with `io_pipeline` available. Use the same grants and confine writes to `out`. Grant edits only for the edit task. Record the tools actually chosen. Count failed trials and retries. Report successes per attempt, model turns, all tool calls, total input and output tokens including definitions, time to first correct result, tool time and wall time. Scripted replay verifies the grader and the tool contract. A model success rate requires independent model sessions.

Prefer direct calls for a single export. A host that chains tools without waiting on the model may gain little from a pipeline. Measure both paths when a model would otherwise relay versions and ranges between calls.
