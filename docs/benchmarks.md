# SpanPaw · 性能复验 / Reproduce the benchmarks

[中文首页](../README.md#实测对照) · [English results](../README.en.md#benchmarks) · [Developer workflows](#developer-workflows) · [Excel counts](#sheet-counts) · [Growing logs](#large-io) · [v0.9.5-dev.1](#v095) · [Pipeline](#pipeline) · [Paging & batches](#pages) · [Parallel reads](#overlap) · [Editing](#edits) · [Routes](#routes) · [Scaling](#scaling) · [Previews](#preview-cost)

## 当前接入开销 / Current interface costs

[当前中文数据](results.zh-CN.md) · [Full results](results.md) · [归档任务 / Archived tasks](agent-history.md)

本表使用 [v0.10.0](../examples/agent-interface-v0.10.0.json) 实测，涵盖 CLI 速查、Skill 和不同授权下的 MCP 工具清单。

The [v0.10.0 measurements](../examples/agent-interface-v0.10.0.json) cover the CLI brief, the Skill and the MCP tool list for each set of permissions.

历史快照见 [v0.9.9](../examples/agent-interface-v0.9.9.json)、[v0.9.8](../examples/agent-interface-v0.9.8.json)、 [v0.9.7](../examples/agent-interface-v0.9.7.json)、[v0.9.6](../examples/agent-interface-v0.9.6.json)、[v0.9.5](../examples/agent-interface-v0.9.5.json) 和 [v0.9.0](../examples/agent-interface-v0.9.0.json)。后文各组历史测试保留原始版本和程序摘要。

See [v0.9.9](../examples/agent-interface-v0.9.9.json), [v0.9.8](../examples/agent-interface-v0.9.8.json), [v0.9.7](../examples/agent-interface-v0.9.7.json), [v0.9.6](../examples/agent-interface-v0.9.6.json), [v0.9.5](../examples/agent-interface-v0.9.5.json) and [v0.9.0](../examples/agent-interface-v0.9.0.json) for previous snapshots. Historical reports retain their build identifiers.

| 入口 / Entry point | o200k_base | 单独的会话说明 / Separate instructions |
| --- | ---: | ---: |
| `help --agent` | 500 | — |
| `skills/query-local-files/SKILL.md` | 682 | — |
| `llms.txt` | 1021 | — |
| `--tools read` | 633 | 190 |
| `--tools query` | 576 | 150 |
| `--tools read,search --structured-only` | 1185 | 208 |
| 默认只读 / Default read-only | 2379 | 240 |
| `--write-root out` | 3013 | 271 |
| `--write-root out --allow-edit --tools edit --structured-only` | 969 | 137 |
| `--write-root out --allow-edit` | 4065 | 301 |
| `--write-root out --tools query,diff,write,pipeline` | 2218 | 212 |
| `--write-root out --tools write,status --receipt-dir receipts` | 857 | 157 |

MCP 各行统计 `tools/list` 的紧凑 UTF-8 JSON `tools` 数组。会话说明另计。未包含协议封装、调用结果或客户端添加的内容。前三行分别统计完整文本，包括末尾换行。

Each MCP row counts the compact UTF-8 JSON array in `tools/list`. Instructions have their own column. The protocol envelope, calls, results and client-side formatting are excluded. The first three rows count the entire text, including the final line ending.

同一快照另测了两种配置中单个 `io_pipeline` 定义的大小，下面只统计该工具对象。它包含在完整工具清单中，不要重复相加。实际是否重复发送取决于客户端。

The same snapshot also measures the single `io_pipeline` object under two profiles. It is already included when counting the entire tool array. How often it is transmitted depends on the client.

| 启动选项 / Server options | 字节 / Bytes | o200k_base |
| --- | ---: | ---: |
| `--tools search,pipeline --structured-only` | 1907 | 507 |
| `--write-root out --tools query,search,write,diff,pipeline --structured-only` | 2766 | 726 |

```sh
python -B tools/check_entrypoints.py ./target/release/spanpaw --tokens
```

默认模式用字节数和 SHA-256 检查文本与清单。加 `--tokens` 时用 tiktoken 重新计数，`--measure` 仅把新测量打印到标准输出。请先审核差异再更新快照。

By default the script checks lengths and SHA-256 fingerprints. Use `--tokens` to recount with tiktoken or `--measure` to print a candidate snapshot for review.

<a id="agent-cost"></a>

## v0.10.0 · 任务用量复测 / Task payloads

[v0.10.0](../examples/agent-cost-v0.10.0.json) · [脚本 / Script](../tools/check_agent_cost.py) · Windows x64 · `o200k_base` · ripgrep 15.2.0 · jq-1.8.2 · Python 3.13.14

本组按下方 v0.9.6 的同一方法核对输出值，再统计完整调用与回复。仅对比相同任务。编辑为 9 轮中位数。版本标记和续读游标会影响用量。工具发现、模型推理和断线重试另计。

This run checks the underlying values using the method documented below for v0.9.6. Counts include calls and replies. Edits use the median of nine runs. Version tags and cursors affect counts. Discovery, inference and lost-reply recovery are separate.

| 样本 / Input | 条目 / Items | 对象 / Objects | 打包 / Packed | 标准工具 / Baseline |
| --- | ---: | ---: | ---: | ---: |
| `tools/check_examples.py` | 50 | 1038 | 621 | `rg` 616 |
| `src/read.rs` | 50 | 907 | 503 | `rg` 511 |
| `examples/traffic.jsonl` | 24 | 631 | 293 | `jq` 262 |

| 350 token 每页 / per page | 对象 / Calls and tokens | 打包 / Calls and tokens |
| --- | ---: | ---: |
| `tools/check_examples.py` | 4 / 1339 | 2 / 730 |
| `src/read.rs` | 3 / 1103 | 2 / 607 |

| MCP | 输入 / Input | 结构化结果 / Structured | 完整回复字节 / Reply bytes | 完整回复 token / Reply tokens |
| --- | ---: | ---: | ---: | ---: |
| `objects` | 36 | 610 | 4301 | 1308 |
| `objects_structured` | 36 | 610 | 2018 | 640 |
| `packed` | 40 | 270 | 1495 | 586 |
| `packed_structured` | 40 | 270 | 752 | 300 |

| 处数 / Pairs | Python | `edits` | `replace` | + `reuse` | + `compact` | 批准输入 / Approval input |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 277 | 331 | 320 | 299 | 278 | 40 |
| 8 | 570 | 921 | 868 | 616 | 549 | 40 |
| 24 | 1128 | 2141 | 1993 | 1186 | 1121 | 41 |
| 64 | 2552 | 5234 | 4840 | 2617 | 2543 | 40 |

```sh
python -B tools/check_agent_cost.py ./target/release/spanpaw --rg rg --jq jq --rounds 9
```

## v0.9.9 · 任务用量复测 / Task payloads

[v0.9.9](../examples/agent-cost-v0.9.9.json)

本组按下方 v0.9.6 的同一方法核对输出值，再统计完整调用与回复。仅对比相同任务。编辑为 9 轮中位数。版本标记和续读游标会影响用量。工具发现、模型推理和断线重试另计。

This run checks the underlying values using the method documented below for v0.9.6. Counts include calls and replies. Edits use the median of nine runs. Version tags and cursors affect counts. Discovery, inference and lost-reply recovery are separate.

| 样本 / Input | 条目 / Items | 对象 / Objects | 打包 / Packed | 标准工具 / Baseline |
| --- | ---: | ---: | ---: | ---: |
| `tools/check_examples.py` | 50 | 1038 | 621 | `rg` 616 |
| `src/read.rs` | 50 | 907 | 503 | `rg` 511 |
| `examples/traffic.jsonl` | 24 | 628 | 290 | `jq` 262 |

| 350 token 每页 / per page | 对象 / Calls and tokens | 打包 / Calls and tokens |
| --- | ---: | ---: |
| `tools/check_examples.py` | 4 / 1335 | 2 / 730 |
| `src/read.rs` | 3 / 1099 | 2 / 609 |

| MCP | 输入 / Input | 结构化结果 / Structured | 完整回复字节 / Reply bytes | 完整回复 token / Reply tokens |
| --- | ---: | ---: | ---: | ---: |
| `objects` | 36 | 607 | 4301 | 1302 |
| `objects_structured` | 36 | 607 | 2018 | 637 |
| `packed` | 40 | 267 | 1495 | 580 |
| `packed_structured` | 40 | 267 | 752 | 297 |

| 处数 / Pairs | Python | `edits` | `replace` | + `reuse` | + `compact` | 批准输入 / Approval input |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 277 | 331 | 319 | 299 | 281 | 40 |
| 8 | 570 | 923 | 867 | 619 | 551 | 40 |
| 24 | 1128 | 2140 | 1995 | 1187 | 1121 | 41 |
| 64 | 2552 | 5229 | 4841 | 2612 | 2543 | 40 |

```sh
python -B tools/check_agent_cost.py ./target/release/spanpaw --rg rg --jq jq --rounds 9
```

## v0.9.8 · 任务用量复测 / Task payloads

[v0.9.8](../examples/agent-cost-v0.9.8.json) · [v0.9.7](../examples/agent-cost-v0.9.7.json) · [脚本 / Script](../tools/check_agent_cost.py) · Windows x64 · `o200k_base` · ripgrep 15.2.0 · jq-1.8.2 · Python 3.13.14

本组按下方 v0.9.6 的同一方法核对输出值，再统计完整调用与回复。仅对比相同任务。编辑为 9 轮中位数。版本标记和续读游标会影响用量。工具发现、模型推理和断线重试另计。

This run checks the underlying values using the method documented below for v0.9.6. Counts include calls and replies. Edits use the median of nine runs. Version tags and cursors affect counts. Discovery, inference and lost-reply recovery are separate.

| 样本 / Input | 条目 / Items | 对象 / Objects | 打包 / Packed | 标准工具 / Baseline |
| --- | ---: | ---: | ---: | ---: |
| `tools/check_examples.py` | 50 | 1037 | 620 | `rg` 616 |
| `src/read.rs` | 50 | 960 | 560 | `rg` 558 |
| `examples/traffic.jsonl` | 24 | 632 | 294 | `jq` 262 |

| 350 token 每页 / per page | 对象 / Calls and tokens | 打包 / Calls and tokens |
| --- | ---: | ---: |
| `tools/check_examples.py` | 4 / 1329 | 2 / 730 |
| `src/read.rs` | 4 / 1248 | 2 / 668 |

| MCP | 输入 / Input | 结构化结果 / Structured | 完整回复字节 / Reply bytes | 完整回复 token / Reply tokens |
| --- | ---: | ---: | ---: | ---: |
| `objects` | 36 | 611 | 4301 | 1310 |
| `objects_structured` | 36 | 611 | 2018 | 641 |
| `packed` | 40 | 271 | 1495 | 588 |
| `packed_structured` | 40 | 271 | 752 | 301 |

| 处数 / Pairs | Python | `edits` | `replace` | + `reuse` | + `compact` | 批准输入 / Approval input |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 277 | 329 | 315 | 300 | 280 | 41 |
| 8 | 570 | 922 | 868 | 618 | 552 | 40 |
| 24 | 1049 | 1982 | 1836 | 1109 | 1039 | 39 |
| 64 | 2371 | 4867 | 4476 | 2432 | 2362 | 40 |

```sh
python -B tools/check_agent_cost.py ./target/release/spanpaw --rg rg --jq jq --rounds 9
```

<a id="developer-workflows"></a>
## v0.9.8 · 源码定位和批量修改 / Developer workflows

[逐轮记录 / Raw timings](../examples/developer-workflows-v0.9.8.json) · [对照脚本 / Runner](../tools/compare_developer_workflows.py) · [结果核验 / Checks](../tools/check_developer_workflows.py)

Windows AMD64 · ripgrep 15.2.0 · Python 3.13.14 · 2 次预热，每项 31 轮。每轮以固定种子打乱工具次序。下表列出墙钟时间中位数、第 30 个有序样本与回复 token 中位数。小样本的 P95 只描述本次运行。准备文件与独立判题在计时外。CLI 包含进程启动，MCP 使用已连接的标准流服务。`o200k_base` 统计 CLI 标准输出或重新紧凑序列化的 MCP 结构化结果，两阶段分别计数后相加。未计算请求、会话说明、模型决策、人工审核或完整协议流量。未调用模型。

Two warmups, then 31 rounds per variant in seeded random order. The table shows median wall time, the 30th sorted observation and median reply tokens. P95 describes this run only. Fixture setup and independent checks are outside the timer. CLI includes process startup. MCP uses a connected stdio server. `o200k_base` counts CLI stdout or compact re-encoded MCP structured content, summed across both edit phases. Requests, session setup, model decisions, human review and transport framing are excluded. No model was used.

| 任务 / Task | 方式 / Method | Median ms | P95 ms | Reply tokens |
| --- | --- | ---: | ---: | ---: |
| 源码 / Rust search | `rg -n` | 15.06 | 16.89 | 43 |
| 源码 / Rust search | `rg --json` | 14.87 | 16.85 | 376 |
| 源码 / Rust search | CLI · hits + file versions | 21.13 | 25.04 | 167 |
| 源码 / Rust search | CLI · packed | 21.51 | 26.85 | 97 |
| 源码 / Rust search | MCP · packed | 10.63 | 13.99 | 97 |
| 计数 / Count | `rg -I -c` + sum in caller | 15.68 | 18.75 | 1 |
| 计数 / Count | `rg -c` by file | 15.78 | 17.85 | 418 |
| 计数 / Count | CLI · count | 20.58 | 23.85 | 45 |
| 计数 / Count | MCP · count | 9.18 | 11.74 | 45 |
| 512 files | `rg -n` | 19.46 | 22.13 | 240 |
| 512 files | `rg --json` | 19.87 | 21.35 | 2,889 |
| 512 files | CLI · hits + file versions | 37.96 | 42.33 | 733 |
| 512 files | CLI · packed | 38.73 | 42.89 | 321 |
| 512 files | MCP · packed | 26.66 | 32.11 | 321 |
| 1,347 B · 32 edits | CLI · compact | 27.89 | 39.13 | 240 |
| 1,347 B · 32 edits | Python · fresh process per phase | 146.71 | 163.82 | 92 |
| 1,347 B · 32 edits | MCP · compact | 6.48 | 7.96 | 238 |
| 1,347 B · 32 edits | Python · in process | 5.27 | 7.16 | 92 |
| ~2 MiB · 32 edits | CLI · compact | 56.32 | 67.72 | 258 |
| ~2 MiB · 32 edits | Python · fresh process per phase | 185.19 | 198.85 | 104 |
| ~2 MiB · 32 edits | MCP · compact | 22.81 | 26.53 | 258 |
| ~2 MiB · 32 edits | Python · in process | 32.13 | 72.56 | 104 |
| 8 files · 44 edits | CLI · compact | 71.82 | 83.42 | 1,224 |
| 8 files · 44 edits | Python · fresh process per phase | 218.34 | 238.03 | 122 |
| 8 files · 44 edits | MCP · compact | 46.19 | 57.03 | 1,224 |
| 8 files · 44 edits | Python · in process | 73.17 | 88.73 | 122 |
| 8 files · 44 edits | CLI · summary | 72.85 | 83.76 | 582 |
| 8 files · 44 edits | MCP · summary | 45.14 | 53.70 | 580 |
| 9 files · 64 selected lines | CLI · search + summary | 83.67 | 92.25 | 581 |
| 9 files · 64 selected lines | Python · fresh process per phase | 215.75 | 273.68 | 126 |
| 9 files · 64 selected lines | Python · in process | 69.17 | 83.02 | 126 |

- **源码。** 复制检出目录中 122 份 `src/**/*.rs`，共 1,374,352 字节。固定字符串 `validate_key(` 命中 3 行，`Fault::arg` 命中 287 行。另生成 16 个子目录、512 份文件，合计 8,388,848 字节，`fn marker(` 命中 16 行。比较全部路径、行号、行文本或精确计数。`rg -n` 的纯文本开销最低。`rg --json` 还有子匹配与统计事件。SpanPaw 普通命中携带文件版本，打包结果仅有整组版本。`rg -c` 分文件输出，调用端合计可进一步缩短回复。
- **编辑。** 小文件和带注释的大文件均含 UTF-8 BOM、CRLF 与 64 个相同值，只改指定 32 行。八文件在混合行尾、不同 BOM 的配置中分别替换 2–9 次。两次调用分别预览和批准，提交前复核、逐文件暂存替换并回读。每轮独立检查最终字节、文件集合、计数和核验结果。Python 的两种运行方式使用同一段任务专用函数，逐份执行内容摘要、`fsync`、`os.replace` 与完整回读。进程内调用省去脚本启动和 RPC。Python 回传的字段较少，也未实现 SpanPaw 的目录授权、备份和恢复接口。组审批不保证跨文件回滚。
- **先选行，再修改。** 9 份 INI 配置中 8 份含灰度行，1 份只含稳定行。每份都含 `blue`，只把 64 个 `canary_` 行中的 `blue` 换为 `green`。CLI 顺序启动一次搜索、一次预览和一次批准。搜索输出以原始字节送入后两次 `--from-search -`，计入时间，只统计调用方看到的两次 `--summary` 回复。Python 每个阶段都按文件名列出同一平面目录，筛选并处理原文行。全部 9 份文件的最终字节和目录内容都要符合独立预期。
- **Source.** Copy 122 Rust files from `src`, locate `validate_key(` (3 matching lines) and count `Fault::arg` (287). A generated 16-directory tree has 512 files and 16 matching lines. Check every path, line number and value, or the exact total. Plain `rg -n` is lean. Its JSON stream adds submatches and events. Ordinary SpanPaw hits include file versions. Packed rows carry a tree version only. A resident caller can reduce per-file `rg -c` results to one number.
- **Edits.** Change 32 of 64 identical values in BOM/CRLF files, with or without padding. The group replaces 2–9 occurrences per file across eight files with different BOMs and line endings. Both phases include guard checks. Approval stages and verifies each file. Check final bytes, file sets, counts and verification after each timed round. The same task-specific Python function runs fresh or in process, with digests, `fsync`, `os.replace` and full readback. In-process Python avoids launch and RPC. Its replies contain fewer fields and it omits directory grants, backup and recovery interfaces. Group review has no cross-file rollback.
- **Search and replace selected lines.** All nine INI files contain `blue`. Eight also have canary settings. Change only the 64 lines containing `canary_` to `green`. The CLI runs search, preview and approval sequentially. Its raw search reply feeds both `--from-search -` calls. Timing includes search, while reply tokens count only the two visible `--summary` results. Each Python phase lists the same flat directory and selects lines. Verify the entire file set and all nine final byte strings.

**怎么选工具。** 一次性源码定位时，两组 `rg -n` 都比启动 CLI 快。常驻 MCP 在 122 份源码上占优，在 512 份文件上仍慢于 `rg`。已有 Python 脚本时应单独看进程内结果。八文件审批中，普通顺序 Python 的中位数为 73.17 ms，CLI 摘要为 72.85 ms，常驻 MCP 摘要为 45.14 ms。Windows 上符合条件的多份文件可同时刷新各自的暂存数据，仍按顺序替换、回读。所有 31 轮均纳入统计。文件系统和机器负载会影响耗时。

**Choosing a tool.** Fresh `rg -n` beat a fresh CLI on both source trees. Connected MCP was faster on 122 files and slower than `rg` on 512. For an existing Python script, see the in-process timings. For the eight-file group the medians were 73.17 ms for sequential in-process Python, 72.85 ms for CLI summary and 45.14 ms for connected MCP summary. On Windows, eligible edits can flush separate staged files concurrently. Installation and readback stay ordered. All 31 rounds are included. Filesystem and machine load affect timings.

**验证搜索选区。** 另有一组不计时的回归。9 份配置中先取得 50 行再续读 14 行，CLI 和 MCP 的回复必须一致。给 `--from-search` 单独传其中任何一页都应被拒绝。一次取全 64 行后，模拟有人在预览后修改最后一份目标。旧计划必须在写入前停止。重新搜索和审批后逐字节核对 8 份改动、9 条稳定配置和他人新增的内容。

**Selection check.** An untimed regression reads two pages of 50 and 14 hits from nine configs. CLI and MCP replies must match. Neither page can be used alone with `--from-search`. After fetching all 64 lines together, modify the last target after preview. The old plan must stop before writing. Repeat the search and review, then check all bytes in the eight edited files, the nine stable settings and the intervening change.

从源码根目录运行。请准备 Python 3.11+、ripgrep 和 `tiktoken`。Windows 可替换末尾程序名为 `spanpaw.exe`。`--matrix` 的固定样本另外检查连续翻页、混合编码、位置保护、过期计划和重复提交。耗时对照使用临时副本，不会改工作树。

Run at the checkout root with Python 3.11+, ripgrep and `tiktoken`. Use `spanpaw.exe` on Windows. The separate deterministic checks exercise pagination, mixed encodings, version guards, stale plans and retries. Benchmarks work on disposable copies.

```console
python -B tools/compare_developer_workflows.py ./target/release/spanpaw --rg rg --rounds 31 --warm 2 --tokens --stress
python -B tools/check_developer_workflows.py ./target/release/spanpaw --matrix --limits
```

`--limits` 在临时目录中用 4,096 份源码检查分页、过期游标和扫描预算，再加一份确认超限会停止。另一组在 16 份配置里每份改 64 行，同时核对未选择的 1,024 行。把 `apply_scan_bytes` 减 1 再批准时，必须返回 `SCAN_LIMIT`，所有原件不变。按原预算批准后，核对每份输出的全部字节。

`--limits` creates 4,096 temporary source files to check pagination, stale cursors and scan budgets, then adds one file to verify refusal. A second fixture changes 64 lines in each of 16 files and checks all 1,024 unselected lines. Approval one byte below `apply_scan_bytes` must return `SCAN_LIMIT` without changing any file. With the stated budget, the check compares every output byte.

### 只传一次替换内容 / Send the edit text once

另做一次独立的 MCP 输入核对。两份 UTF-8 BOM、CRLF 配置各有 64 行，分别选择偶数和奇数位置，各改 32 行。两种提交方式都检查 64 处修改、未选中行和最终字节。只统计两次 `tools/call` 的 `params` 对象，包括工具名和参数。下表不包含结果、JSON-RPC 外层和工具定义。计划值随原件版本变化，分词数也可能变化。

A separate, untimed MCP input check uses two 64-line BOM/CRLF files and changes 32 alternating lines per file. Both runs verify all 64 changes and every other byte. Count the compact `tools/call` params (name and arguments) only. Results, JSON-RPC framing and tool definitions are excluded. File versions affect plan values and tokenization.

| 批准方式 / Approval | 预览 / Preview | 批准 / Commit | 合计 / Total | 批准请求 / Commit bytes |
| --- | ---: | ---: | ---: | ---: |
| 重发修改 / Repeat edits | 963 | 977 | 1,940 | 2,841 |
| 同会话 `reuse:true` / Reuse | 967 | 76 | 1,043 | 219 |

[复用条件](pipeline.zh-CN.md#group-reuse) · [Reuse conditions](pipeline.md#group-reuse)

## v0.9.6 · 完成一次任务要传多少文字？ / Tokens per task

[原始结果 / Raw measurements](../examples/agent-cost-v0.9.6.json) · [脚本 / Script](../tools/check_agent_cost.py) · Windows x64 · `o200k_base` · ripgrep 15.2.0 · jq-1.8.2 · Python 3.12.14

### 带行号的源码与带记录号的查询 / Numbered lines and records

先独立核对行号、空行、行内容或投影字段，再统计命令和完整标准输出（含末尾换行）。两种 SpanPaw 用法都有 `--compact`，打包列另加 `--packed`。`rg -n -m 50 '^'` 和 `jq -c '[input_line_number,[.request,.http.status,.service]]'` 都更短。需要版本、分页或明确位置时再权衡这些额外字段。

The replay checks line numbers, blank lines, text and projected values before counting the CLI command and complete stdout including LF. Both SpanPaw columns use `--compact`. The packed one adds `--packed`. The standard commands above use fewer tokens here. SpanPaw includes a version, page status and position information.

| 样本 / Input | 条目 / Items | 对象 / Objects | 打包 / Packed | 标准工具 / Baseline |
| --- | ---: | ---: | ---: | ---: |
| `tools/check_examples.py` | 50 | 1037 | 620 | `rg` 616 |
| `src/read.rs` | 50 | 958 | 558 | `rg` 551 |
| `examples/traffic.jsonl` | 24 | 631 | 293 | `jq` 262 |

将单页上限设为 350 token，下面每格按 **调用次数 / 任务总 token** 记录。续读时重发的命令和游标也计入。以 `src/read.rs` 为例，打包后不限页时只需 558，限制每页反而累计到 666。

With a 350-token reply cap, each cell shows **calls / total tokens** including follow-up commands and cursors. A cap limits a single reply. The packed Rust example costs 558 without the cap and 666 with it.

| 样本 / Input | 对象 / Objects | 打包 / Packed |
| --- | ---: | ---: |
| `tools/check_examples.py` | 4 / 1327 | 2 / 724 |
| `src/read.rs` | 4 / 1256 | 2 / 666 |

### 同一查询在 MCP 中的两份内容 / One query over MCP

查询同一份 24 行日志的编号、状态与服务。输入只计工具名与参数。结构化结果只计一次 `structuredContent`。最后两列是完整 JSON-RPC 回包的字节数与分词数，包含前述结果，不要相加。`_structured` 表示客户端可以读取结构化内容，服务启动时用了 `--structured-only`。

The same query returns request, status and service for 24 rows. Input counts the tool name and arguments. Structured tokens count one `structuredContent`. The final two columns count the whole JSON-RPC reply including that content. Avoid adding these columns. `_structured` means the client accepts structured results and the server uses `--structured-only`.

| 模式 / Mode | 输入 / Input | 结构化 / Structured | 完整回包字节 / Reply bytes | 完整回包 token / Reply tokens |
| --- | ---: | ---: | ---: | ---: |
| `objects` | 36 | 610 | 4301 | 1308 |
| `objects_structured` | 36 | 610 | 2018 | 640 |
| `packed` | 40 | 270 | 1495 | 586 |
| `packed_structured` | 40 | 270 | 752 | 300 |

### 预览、批准、回读 / Preview, approve and verify

合成的双语指南按 `tools/reference_notes.tsv` 前 N 项生成。把英文说明替换为已有的中文说明。两次调用分开，先核对改动数、结果长度和前 8 个位置，再提交并逐字节检查。表中为两次输入与输出合计，`o200k_base`，11 轮中位数。最后一列仅展示精简方案的第二次输入，已计入总量。

A synthetic guide uses the first N English descriptions and their existing Chinese translations in `tools/reference_notes.tsv`. Two calls separate preview and approval. The harness checks counts, size and up to eight spans, then verifies the saved bytes. Cells show the median total input and output over eleven runs. The last column is the second input alone, already counted in the compact total.

| 处数 / Pairs | Python | `edits` | `replace` | + `reuse` | + `compact` | 批准输入 / Approval input |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 277 | 327 | 319 | 298 | 279 | 40 |
| 8 | 552 | 884 | 833 | 600 | 533 | 41 |
| 24 | 1011 | 1909 | 1760 | 1069 | 1003 | 40 |
| 64 | 2204 | 4534 | 4144 | 2262 | 2196 | 39 |

- Python 保留解释器状态，计两段代码和标准输出。它在同目录暂存、同步并替换，核对原件与结果字节。SpanPaw 计两次 `io_edit` 的名称、参数和各一次结构化结果，全部在批准时加 `verify:true`。64 处任务两者相差 8 个 token。已有可复用脚本时，Python 的输入成本还能更低。
- Python retains state across two code cells. We count code and stdout. It stages, syncs, replaces and checks bytes. SpanPaw counts two `io_edit` requests and one structured answer each, with `verify:true` on approval. The two compact approaches differ by 8 tokens at 64 pairs. A preinstalled Python script can reduce input further.
- `reuse` 只在同一 MCP 会话显式启用。节约来自无需重发修改内容。计划标识与文件版本会影响计数。真实工具发现、客户端封装、模型推理、重试、计费和磁盘耗时另计。
- `reuse` is opt-in within one MCP session. It removes the repeated edit text. Plan IDs and versions affect counts. Discovery, client framing, inference, retries, billing and disk time are outside the task totals.

```sh
python -B tools/check_agent_cost.py ./target/release/spanpaw --rg rg --jq jq --rounds 11
```

在源码目录可复验全部样本。便携包不含 `src/read.rs`，脚本会跳过这项。需要 Python 和 tiktoken，省略 `--rg` 或 `--jq` 即可跳过对应工具。

Use a checkout for all samples. The kit omits `src/read.rs` and skips that case. The script needs Python and tiktoken. Omit `--rg` or `--jq` to skip either comparison.

<a id="sheet-counts"></a>

## v0.9.6 · Excel 一次读取，三组计数 / Three counts on one worksheet

[逐轮结果 / Samples](../examples/sheet-counts-v0.9.6.json) · [脚本 / Reproduction](../tools/compare_sheet_counts.py) · Windows x64 · Python 3.12.14 · openpyxl 3.1.5

工作簿有 381,456 字节，`Events` 表含 25,000 行数据。分别统计 `status >= 500`、其中 `id >= 24000`、其中 `service = web`。按生成规则独立计算预期值，每次都必须得到 **3,573、144、1,190**。每个读法预热一轮，再打乱顺序跑 31 轮。每轮重新打开工作簿，系统缓存已热，答案复核另计。

The 381,456-byte workbook has 25,000 data rows on `Events`. Count `status >= 500`, then two overlapping subsets with `id >= 24000` or `service = web`. Each answer must match the generator-derived totals **3,573, 144 and 1,190**. Each reader has one warm-up followed by 31 shuffled rounds, a fresh workbook open and a warm OS cache. Validation runs outside the timer.

| 方法 / Method | P50 ms | P95 ms |
| --- | ---: | ---: |
| SpanPaw MCP · 1 plan | 40.36 | 45.59 |
| SpanPaw MCP · 3 queries | 118.70 | 131.94 |
| SpanPaw CLI · 1 plan | 50.43 | 54.83 |
| SpanPaw CLI · 3 queries | 143.96 | 150.88 |
| Python zipfile + ElementTree | 127.34 | 137.42 |
| Python openpyxl · read_only, data_only | 331.44 | 360.33 |

CLI 每次调用启动一个进程。MCP 始终用同一条 stdio 会话，关闭提取缓存。计划用 `if_version_ref` 关联后两项，单查逐项返回版本。两种 Python 读法都在常驻解释器里一次遍历算完。`zipfile` 与 ElementTree 的组合仅适用于该样本的固定列序、内联字符串和无缺失值的结构。不能把这组结果外推到任意工作簿。

Each CLI call starts a process. MCP keeps one stdio session with extraction caching disabled. The plan pins two steps with `if_version_ref`. Individual queries report versions separately. Both Python baselines traverse once in a warm interpreter. The ZIP/XML reader relies on this fixture’s column order, inline strings and complete rows. Results apply to this workload.

| MCP · `o200k_base` | 调用 / Calls | 输入 / Input | 返回 / Output | 合计 / Total |
| --- | ---: | ---: | ---: | ---: |
| io_query × 3 · compact | 3 | 97 | 179 | 276 |
| io_pipeline | 1 | 118 | 175 | 293 |
| io_pipeline · compact | 1 | 122 | 107 | 229 |

只计算工具名、参数和一次 `structuredContent`。不含工具清单、协议封装与模型决策。三种调用都返回全部三项，展开 `source_ref` 后与普通计划逐项比较。版本字符串会影响分词。耗时表里的计划使用默认回执，精简计划单独测传输量。

Count only tool names, arguments and one copy of each `structuredContent`. Exclude discovery, protocol frames and model time. All forms return all three totals. Expanding `source_ref` must reproduce the full plan results. File versions affect tokenization. Timings cover the standard plan. The compact plan is measured separately for payload size.

```sh
python -B tools/compare_sheet_counts.py ./target/release/spanpaw --rounds 31 --tokens
```

### 先核对结果 / Check the answers independently

[组合测试](../tools/check_contract.py)在隔离目录按固定种子生成数据，覆盖 9 种输入和每种 6 个筛选条件。对照 Python 计算的答案，分别检查单查、插入 `inspect` 隔开步骤、相邻共读、精简回执和隐藏首项。再用已审核的计划修改一条请求，核对原件备份、结果摘要和导出的原始字节。此处只测正确性。

The [contract check](../tools/check_contract.py) uses deterministic fixtures in an isolated directory. It compares six counts on nine inputs with a Python oracle, using direct calls, separated steps, adjacent counts, compact replies and a hidden first result. Then it checks an approved edit, its original backup and a byte-exact export. This test does not measure speed.

```sh
python -B tools/check_contract.py ./target/release/spanpaw --seed 96
```

<a id="large-io"></a>

## v0.9.5 · 日志追加和增量读取 / Growing logs

[原始记录 / Samples](../examples/large-io-v0.9.5.json) · [脚本 / Script](../tools/compare_large_io.py) · [限制 / Limits](guide.md#log-polling) · [使用指南](guide.zh-CN.md#log-polling)

Windows x64 · Python 3.12.14 · 本地热缓存 / warm local cache · 毫秒 / ms · **P50 / P95**

| 操作 / Task | 32 MiB | 1 GiB |
| --- | ---: | ---: |
| 记录末尾和版本 / Establish checkpoint (MCP) | 4.235 / 8.096 | 4.381 / 7.653 |
| 已知版本追加 / Guarded append (MCP) | 5.880 / 6.696 | 6.235 / 8.328 |
| 已知版本追加 / Guarded append (CLI) | 22.126 / 29.348 | 23.448 / 30.096 |
| Python append + fsync | 4.247 / 5.024 | 4.262 / 4.714 |
| 读取新增内容 / Poll (MCP) | 1.173 / 1.574 | 1.240 / 1.512 |
| Python seek + read | 0.193 / 0.279 | 0.224 / 0.330 |

- 每次追加前用同一条 `io_read` 记录当前末尾与版本。第一行单计这次调用。已有版本的追加耗时不含该步骤。每种方式先预热两轮，再随机交换顺序测 21 轮。首行每个文件有 63 次观测。
- 每次都打开、追加 100 字节、同步、关闭。Python 用无缓冲 `ab` 和 `os.fsync`。SpanPaw 另核对版本和文件身份，回读追加范围。两者都可能留下部分写入。需要预览、备份或整份替换时请用默认暂存策略。
- 另在原文件末尾增加 12 KiB，从同一检查点重复读取。SpanPaw 扫描上限 16 KiB，含最多 4 KiB 历史抽样。Python 已知位置，直接读到末尾。抽样只能用于持续追加的日志，不能保证发现任意位置的改写。
- MCP 含常驻进程的本地标准流往返和客户端 JSON 处理，使用 `--structured-only`。CLI 含进程启动。测试程序在计时外核对大小、增量字节、版本，分阶段校验整文件摘要。未调用模型。

Each append starts after an identical end-of-file read for all contenders. The first row measures this separately, with 63 samples per size. The rest use 21 shuffled runs after two warmups. Each appender opens, appends 100 bytes, syncs and closes. Python uses unbuffered append and `os.fsync`. SpanPaw also checks the file identity and version and reads back the new range. Either path can leave an incomplete write. Choose default staging for previews, backups or whole-file replacement.

The poll test repeatedly reads the same new 12 KiB from a checkpoint under a 16 KiB scan cap including up to 4 KiB of history. Python already knows the offset and reads raw bytes to EOF. Sampling assumes append-only history and can miss rewrites. MCP includes one local structured-only round trip and client JSON. CLI includes startup. The harness checks lengths, bytes and versions outside the timer and verifies full-file digests between phases. No model calls.

### 文件中间改 10 字节 / Ten bytes in the middle

| 操作 / Task | 32 MiB · P50 (ms) | 1 GiB · P50 (ms) |
| --- | ---: | ---: |
| SpanPaw MCP + staged | 53.015 | 1356.397 |
| Python + staged | 55.656 | 1517.245 |
| SpanPaw MCP, already equal | 0.861 | 1.035 |
| Python, already equal | 0.133 | 0.168 |

同一台 Windows 机器上的 NTFS 临时目录。单独预热一轮，随机顺序测五轮，表中仅报中位数。每次都先读取当前版本，计时不含这一步。前两行都在同目录暂存、同步、替换，Python 每次复制 1 MiB。后两行测试目标位置已有相同内容，Python 只读取该区间，SpanPaw 另检查版本和返回回执。每次实际替换后都在计时外整文件校验、还原并复验。这组数据不含备份、预览或块克隆。

The edit test used a local NTFS directory on the same Windows machine. One warmup and five shuffled rounds, medians only. Version lookup is outside each timed call. The first two rows stage a sibling, sync it and replace the original. Python copies 1 MiB at a time. The last two rows request bytes already present. Python only reads that range. SpanPaw also guards the version and returns a receipt. Every replacement is checked by a full file digest, then reset and checked again outside the timer. These results exclude backups, reviewed plans and native block cloning.

**Linux XFS 块克隆验证 / Linux XFS copy-on-write check**

在 [v0.9.5-dev.2 的 XFS 验证](https://github.com/yiguoyi1/SpanPaw/actions/runs/51570278835/job/159387032673)中，[检查脚本](../tools/check_reflink.py)用 `strace` 确认 `FICLONE` 成功。对含非对齐尾部的 16,777,233 字节文件，替换中间 10 字节后逐字节核对新文件和仍打开的原件。要在已启用 reflink 的 Linux 文件系统上复验，请将下方的 `.` 替换为该卷上的可写目录。这个用例验证克隆与内容隔离。实际延迟和物理写入量取决于文件系统。

The [v0.9.5-dev.2 Linux check](https://github.com/yiguoyi1/SpanPaw/actions/runs/51570278835/job/159387032673) traces a successful `FICLONE` on XFS. It compares every byte of the published file and the still-open original after changing 10 bytes in a 16,777,233-byte file with an unaligned tail. Run the check with `strace` on Linux and point `--temp-dir` at a writable reflink-capable volume. The test verifies cloning and isolation. Filesystem behavior determines latency and physical writes.

```sh
python -B tools/check_reflink.py ./target/release/spanpaw --temp-dir .
```

```sh
python -B tools/check_large_io.py ./target/release/spanpaw
python -B tools/compare_large_io.py ./target/release/spanpaw --mib 32 1024 --rounds 21 --edit-rounds 5
```

<a id="v095"></a>

## v0.9.5-dev.1 · 同一次任务里少读几遍 / Reusing work within a task

Windows x64 · SpanPaw v0.9.5-dev.1 · Python 3.12.14 · ripgrep 15.2.0 · jq 1.8.2 · DuckDB 2.0.1 · tiktoken 0.14.0

SHA-256 `7d5db27d4e0870cf1cc7c972a21e25a25099f715dd68c9c9fdea22babee24ad2`

所有新计时来自同一个本地构建。合成数据，文件缓存已预热，CLI 含启动，常驻 MCP 含本地传输和解析。耗时以毫秒计，除单轮记录外报告中位数。先检查答案和文件内容，再收录结果。测试没有调用模型，不能由此推算模型决策耗时、实际计费或任务成功率。历史样例中的图片和 256 MiB 演示另有版本标记。

One local build produced the following measurements on synthetic data. Warm file cache, fresh CLI processes, resident MCP with local transport and decoding. Times are medians in milliseconds except the single observation. Results and output files are checked. No model participated, so latency, billing and end-to-end success for a particular agent remain unmeasured. Earlier image and 256 MiB examples retain their own version labels.

### 先选问题，再选命令 / Choosing the operation

| 任务 / Task | 输入 / Input | 分次 MCP / Separate | 同一计划 MCP / Plan | 计划 CLI / Plan CLI | 常用做法 / Alternative |
| --- | ---: | ---: | ---: | ---: | --- |
| CSV · 8 服务 / services | 32 MiB | 182.65 | 26.51 | 43.31 | `count_by` MCP 22.29 · DuckDB CLI 202.33 |
| JSONL · 8 服务 / services | 8 MiB | 73.94 | 15.64 | 29.99 | `count_by` MCP 9.58 · DuckDB CLI 94.49 |
| JSON 数组 / array · 8 服务 / services | 8 MiB | 291.99 | 45.72 | 58.35 | `count_by` MCP 34.47 · DuckDB CLI 99.42 |
| JSONL · 4 组重叠条件 / overlapping filters | 8 MiB | 43.29 | 13.42 | 28.17 | DuckDB CLI 100.63 · jq CLI 836.30 |
| 日志 / log · 4 个字面量 / literals | 16 MiB | 32.29 | 16.05 | 30.85 | 4 × ripgrep CLI 共 / total 105.57 |

[计数与编辑原始记录 / Scaling](../examples/scaling-v0.9.5-dev.1.json) · [三组计数示例 / Small plan](../examples/overlapping-counts.json) · [扫描规则](pipeline.zh-CN.md#shared-counts) · [Scan rules](pipeline.md#shared-counts)

前 3 行都统计 65,536 条记录中 8 个已知服务的失败数，按一列分组直接用 `count_by` 更省。第 4 行按状态和时延统计失败、Web 失败、慢请求、既慢又失败四组，预期分别为 **16,384 / 5,462 / 11,144 / 2,786**。每七条有一条缺少时延。DuckDB 使用一条声明列类型的 SQL，jq 使用一次流式归约。第 5 行分别统计包含 `ERROR`、`ERR`、`INFO` 和 `WARN` 的行，允许交集，零命中也要报告。单个模式用一次 `rg -Fc` 就能完成。

The first three tasks group 65,536 rows by eight known services. A single `count_by` is cheaper for that shape. The fourth counts failures, web failures, slow requests and slow failures. Every seventh row lacks latency. The expected totals are **16,384 / 5,462 / 11,144 / 2,786**. DuckDB uses one statement with explicit column types and jq one streaming reduction. The last task counts matching lines independently for four literals, including overlaps and zero hits. For one term, a single `rg -Fc` suffices.

每项预热 2 轮、计时 11 轮。Windows 进程读取字节另取一次已核对的样本，含文件缓存和管道。四组嵌套条件的分次调用为 33,555,183 B，合并后为 8,389,245 B。两者都需预留 32 MiB 逻辑扫描预算。计数器无法衡量物理磁盘流量。

Two warmups and 11 timed rounds. The Windows read counter uses a separate checked observation, including cached I/O and pipes. Four nested counts consumed 33,555,183 B in separate calls and 8,389,245 B in one plan. Both need a 32 MiB logical scan allowance. Process counters cannot measure physical traffic.

### 多文件与排队 / Multiple files and request latency

- [逐文件、批量与计划 / Routes](../examples/routes-v0.9.5-dev.1.json) · [CLI 与常驻对照 / File groups](../examples/file-groups-v0.9.5-dev.1.json) · [翻页 / JSON pages](../examples/json-pages-v0.9.5-dev.1.json)
- [打包行 / Packed lines](../examples/overlap-v0.9.5-dev.1.json) · [整份配置 / Full config](../examples/overlap-full-v0.9.5-dev.1.json) · [导出与回读 / Pipelines](../examples/pipelines-v0.9.5-dev.1.json)

16 个 4 MiB 文件查同一个词，批量 CLI 为 20.44，流水线 CLI 为 23.77，ripgrep CLI 为 18.24。常驻 MCP 批量为 6.52，计划为 8.41。简单任务优先用批量。另用两个服务交换测试顺序，分别测量只开启搜索和额外开启流水线的差异。短请求测试在 32 MiB 日志扫描后立即请求 1 KiB 配置，核对内容与命中行数。串行和并行均测量 101 轮。并行时打包读取的配置先返回 101 次，中位数 0.72，P95 为 0.92，P99 为 1.13。

On the same 16 files of 4 MiB each, batch CLI took 20.44, pipeline CLI 23.77 and ripgrep CLI 18.24. Resident MCP took 6.52 for a batch and 8.41 for a plan. Prefer a batch for this job. A separate test reversed server and workload order to check the cost of enabling the extra tool. The latency test requested a 1 KiB config immediately after starting a 32 MiB log count. It checked the config and line counts in 101 rounds per mode. With parallel reads the packed config arrived first 101 times, with median 0.72, p95 0.92 and p99 1.13.

### 写入和替换 / Writes and replacements

[32 MiB 传输与文档 / Transfers and documents](../examples/edits-v0.9.5-dev.1.json) · [1 GiB 单轮记录 / Single 1 GiB observation](../examples/edits-1g-v0.9.5-dev.1.json)

| 32 MiB · 11 轮 / rounds | MCP 已有目标版本 / Known target version | Python 逐块比较再暂存 / Compare then stage | 进程读取 MiB / MCP vs Python |
| --- | ---: | ---: | ---: |
| 完全相同 / Identical | 20.21 | 35.90 | 64.00 / 64.00 |
| 开头不同 / First | 53.68 | 60.89 | 32.06 / 34.00 |
| 中间不同 / Middle | 63.04 | 73.37 | 64.25 / 66.00 |
| 末尾不同 / Last | 54.95 | 96.73 | 32.25 / 96.00 |

两端探测只用于尽快发现差异。判定相同之前仍比较所有字节。Python 用 1 MiB 块比较，发现差异后回到开头，完整暂存、同步、替换。每轮都核对最终摘要、源文件以及不应变化的目标身份和修改时间。GNU `cmp -s` 只参加完全相同的比较。15 字节复制、空追加、已知长度不符另测。1 GiB 日志只跑一次，用于核对写入量，不用于估计尾延迟。

Checking the ends can find a mismatch sooner. Equality still requires every byte. Python compares 1 MiB blocks and, on a mismatch, rewinds, stages, flushes and replaces. The harness checks digests, the source and, where unchanged, the destination identity and modification time. GNU `cmp -s` only runs on identical files. A 15-byte copy, an empty append and a known length mismatch have separate cases. The 1 GiB log ran once to check write volume. No latency distribution is inferred.

### 复验命令 / Reproduction

先在源码目录编译发行模式的程序。可按环境把 `./target/release/spanpaw` 换成实际程序位置。文档对照需要 openpyxl、XlsxWriter 和 python-docx。分词需要 tiktoken。测试临时目录可通过 `--temp-dir` 指定。1 GiB 测试需预留至少 3.5 GiB 和多次完整写入的空间与时间。

Run from a checkout after a release build. Replace `./target/release/spanpaw` with the actual executable path as needed. Document comparisons need openpyxl, XlsxWriter and python-docx. Token counts need tiktoken. Choose a scratch folder with `--temp-dir`. The 1 GiB test needs over 3.5 GiB free and writes multiple full copies.

```sh
python -B tools/compare_scaling.py ./target/release/spanpaw --rows 65536 --json-rows 125000 --rounds 11 --warm 2 --counts --rg rg --jq jq --duckdb duckdb
python -B tools/compare_routes.py ./target/release/spanpaw --rounds 101 --warm 5 --tokens --rg rg
python -B tools/compare_overlap.py ./target/release/spanpaw --mib 32 --rounds 101 --warm 4 --packed-lines --rg rg
python -B tools/compare_overlap.py ./target/release/spanpaw --mib 32 --rounds 101 --warm 4 --rg rg
python -B tools/compare_file_groups.py ./target/release/spanpaw --mib 4 --rounds 21 --warm 3 --pipeline --rg rg
python -B tools/compare_json_pages.py ./target/release/spanpaw --mib 24 --rounds 9 --warm 2
python -B tools/compare_pipelines.py ./target/release/spanpaw --rows 64 32768 --rounds 11 --warm 3 --tokens --bulk-mib 8 --large-mib 8 --large-runs 5 --rg rg --jq jq
python -B tools/compare_edits.py ./target/release/spanpaw --mib 32 --runs 11 --pipeline --transfers --documents --rounds 7 --dd dd --cmp cmp --sed sed --jq jq
python -B tools/compare_edits.py ./target/release/spanpaw --mib 1024 --runs 1 --dd dd
```

## v0.8.0-dev.1 · 开发版 / Development build

以下八组数据来自同一份 Windows x64 程序，SHA-256 为 `d9af2d062776b564d1578ab61cbd3a221818be4d6d66a00411ad7778d5329083`。合成样例与项目封面、文件系统热缓存、本地磁盘。每轮校验通过才收录。CLI 含进程启动，已初始化的 MCP 含本地往返。除非另有说明，时间为毫秒中位数，1 MiB = 1,048,576 字节。逻辑 I/O 含文件缓存、标准流和运行库，不能推算物理磁盘流量。工作集是整个进程的峰值，CPU 时间会受系统时钟粒度影响。

All eight reports use the same Windows x64 executable. Synthetic fixtures and the project cover, warm filesystem cache, local storage. Each method must pass independent checks. CLI includes process launch. Resident MCP includes local request and response handling after initialization. Unless noted, time is median elapsed milliseconds. Peak working set covers the process lifetime. Windows process counters include pipes, cached I/O and runtime activity. CPU time has coarse resolution. Treat the raw samples as observations on one host.

Python 3.12.14 · jq 1.8.2 · ripgrep 15.2.0 · tiktoken 0.14.0 (`o200k_base`) · openpyxl 3.1.5 · python-docx 1.2.0 · XlsxWriter 3.2.9.

<a id="pipeline"></a>

### 筛选、交付和核验 / Selection, delivery and verification

[完整测量 / Raw measurements](../examples/pipelines-v0.8.0-dev.1.json) · [计算脚本 / Harness](../tools/compare_pipelines.py) · [运行示例](pipeline.zh-CN.md) · [Run a plan](pipeline.md)

每行 256 字节，16 条命中 1 条。JSONL 保留空格和超过双精度连续整数范围的 ID。文本为 LF 日志。小样本 64 行，8 MiB 为 32,768 行。每组预热 3 轮，固定种子交错 21 轮。每次在计时外把全部输出逐字节跟独立生成的期望结果比较。各方法交付相同字节，写入保护、同步和附带元数据的成本有所不同。

Each 256-byte row has a one-in-16 match rate. The JSONL contains whitespace and IDs above 2^53. The log fixture uses LF. Three warmups, then 21 interleaved rounds per case. The harness compares every output byte with an independently built answer outside the timer. The same output bytes can involve different validation, synchronization and publication guarantees.

- `single` 仅导出。 `checked` 再从输出计数。 `nested` 通过 `/http/status` 筛选再计数。 `log` 筛选 `ERROR` 再计数。 `two` 和 `log_two` 导出两份并互比。后两项要证明两份相同。原文核验另见下方 256 MiB 组。
- `single` exports once. `checked` also reopens the export and counts rows. `nested` uses `/http/status` and recounts. `log` matches `ERROR` and recounts. `two` and `log_two` compare two outputs with each other. The 256 MiB case below verifies the original spans.
- 直接调用先执行一次 `write --all-matches`。需要两份时用 `if_source_version` 复制小文件，再做差异比较。MCP 两列均用同一常驻进程。Python 常驻组直接在进程内执行，无 RPC。rg + Python 由 rg 选行，已载入的 Python 复制并核对。jq 使用 `-bRr` 和 `fromjson`，保留命中行的原始写法。
- Direct calls use a single filtered write. A second copy uses the first output’s version as a guard and then compares the files. Both MCP variants share a server. Warm Python runs in process. The rg + Python row uses rg to filter and resident Python to copy and compare. jq selects raw LF lines using `-bRr` and `fromjson`.

| Input | Task | CLI plan | CLI direct | Python CLI | Warm Python | External CLI | MCP direct → plan (ms) | Tokens direct → plan |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 16 KiB | `single` | 9.9 | 9.8 | 31.2 | 0.4 | jq 8.2 | 1.1 → 1.4 | 124 → 158 |
| 16 KiB | `checked` | 9.9 | 18.0 | 31.4 | 1.2 | jq 16.2 | 1.4 → 1.5 | 191 → 136 |
| 16 KiB | `two` | 10.9 | 28.2 | 39.5 | 2.4 | — | 2.4 → 2.6 | 328 → 175 |
| 16 KiB | `log` | 9.8 | 17.4 | 32.0 | 1.1 | rg 14.0 | 1.3 → 1.5 | 184 → 134 |
| 16 KiB | `nested` | 9.8 | 17.7 | 30.5 | 1.1 | jq 16.1 | 1.3 → 1.5 | 194 → 142 |
| 8 MiB | `single` | 15.4 | 14.7 | 94.2 | 62.8 | jq 241.4 | 5.5 → 6.1 | 123 → 157 |
| 8 MiB | `checked` | 61.4 | 62.0 | 144.5 | 115.7 | jq 296.0 | 18.8 → 19.0 | 189 → 136 |
| 8 MiB | `two` | 67.8 | 107.9 | 196.8 | 156.3 | — | 32.0 → 20.7 | 325 → 175 |
| 8 MiB | `log` | 21.7 | 21.5 | 55.1 | 19.4 | rg 17.6 | 7.4 → 7.9 | 186 → 136 |
| 8 MiB | `nested` | 33.4 | 32.0 | 118.5 | 88.8 | jq 277.4 | 12.9 → 12.8 | 198 → 144 |
| 64 MiB | `log_two` | 36.9 | 48.3 | 164.7 | 127.7 | rg + Python 57.3 | 25.8 → 23.9 | 313 → 166 |

#### 模型可见内容 / Model-facing payload

8 MiB 输入，最后一行 64 MiB。下表各栏取各自中位数。每轮先将所有调用的 `{name, arguments}` 紧凑 JSON 与 `structuredContent` 紧凑 JSON（含末尾换行）分开分词，再汇总。版本字符串会变，故两列中位数之和偶尔相差一个 token。未计入 JSON-RPC 信封、模型推理、提示和客户端包装。每个真实客户端的总费用和耗时仍待独立测量。

8 MiB inputs, with 64 MiB on the last row. Count compact tool names and arguments, plus compact structured results with a trailing newline. Columns are independent medians. Varying version strings can make the sum of the medians differ from the median total. These figures exclude JSON-RPC envelopes, client wrappers, prompts, inference and billing. They measure fixed tool sequences. They cannot establish model task success rates.

| Task | Calls | Request tokens | Reply tokens | Total tokens | Process read MiB | Process write MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `single` | 1 → 1 | 33 → 58 | 90 → 99 | 123 → 157 | 8.0 → 8.0 | 0.5 → 0.5 |
| `checked` | 2 → 1 | 56 → 82 | 133 → 54 | 189 → 136 | 8.5 → 8.5 | 0.5 → 0.5 |
| `two` | 3 → 1 | 101 → 104 | 224 → 71 | 325 → 175 | 9.5 → 9.0 | 1.0 → 1.0 |
| `log` | 2 → 1 | 54 → 80 | 132 → 56 | 186 → 136 | 8.5 → 8.5 | 0.5 → 0.5 |
| `nested` | 2 → 1 | 63 → 89 | 135 → 55 | 198 → 144 | 8.5 → 8.5 | 0.5 → 0.5 |
| `log_two` | 3 → 1 | 92 → 96 | 222 → 70 | 313 → 166 | 76.0 → 72.0 | 8.0 → 8.0 |

在这次 v0.8.0-dev.1 测试中，`--tools query,search,write,diff,pipeline --write-root out --structured-only` 下，额外的 `io_pipeline` 定义为 592 token。若整个会话只发一次，按每个 `two` 省 150 token 计算，需要 4 次。若每轮重发定义，应重新计算。该计时快照保留了当时的帮助文本计数。当前入口成本见本文开头。

In the v0.8.0-dev.1 run, the extra `io_pipeline` schema costs 592 tokens under those grants. At 150 tokens saved per `two` task, 4 uses cover a single schema transmission. Repeated schema transmission changes the economics.

#### 回读原件 / Verify against the original

256 MiB JSONL，16 KiB 一行，CRLF，隔行命中。三种命令都要交付 128 MiB，逐段与原件比对。共 6 轮，轮换顺序。程序内版本与字节核对计时，外部 SHA-256 复验另计。SpanPaw 记录 8,192 段，在首次筛选时暂存结果，核验时再读源文件。Python 分别重做筛选和保留紧凑整数偏移。CLI 回复上限 256 token，实测 184–194，中位数 189。

Each fresh process selects every other 16 KiB CRLF record, writes 128 MiB and verifies bytes against the 256 MiB source. Six runs with rotating order. Source checks and byte comparison are timed. The harness verifies SHA-256 separately. SpanPaw stages during selection and reopens 8,192 original ranges. Python either repeats the predicate or reuses packed integer offsets. Receipt tokens include the final newline.

| Method | ms | Min–max ms | CPU ms | Peak MiB | Read MiB | Write MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `pipeline` | 175.7 | 170.7–177.6 | 164.1 | 9.9 | 512.0 | 128.0 |
| `python` | 948.2 | 931.6–969.1 | 906.3 | 11.9 | 640.4 | 128.0 |
| `python_offsets` | 550.1 | 542.6–554.5 | 523.4 | 12.2 | 640.4 | 128.0 |

<a id="pages"></a>

### 分页和多文件 / Paging and file groups

[分页数据 / Pages](../examples/json-pages-v0.8.0-dev.1.json) · [分页脚本](../tools/compare_json_pages.py) · [批量数据 / File groups](../examples/file-groups-v0.8.0-dev.1.json) · [批量脚本](../tools/compare_file_groups.py)

**普通 JSON。** 30 MiB 文件有 30,720 条记录。令 `array:"/rows"`，只取 `id,status`。每条分页序列新开一个已初始化的服务，含首页首次读入。预热 2 组，交错 15 组。每一页核对字段、行号、游标终止情况和版本，偏移组另核对左闭右开区间。Python 首次加载后保留解析对象，每次核对文件状态。SpanPaw 首次完整验证，之后按本会话签发的游标和文件版本从对应位置继续。续页统计合并了 1,485 或 1,785 次调用。

**Ordinary JSON.** Project `id,status` from `/rows` in a 30 MiB document with 30,720 entries. Each sequence starts with a freshly initialized server. Timing includes first load. Two warmup sequences and 15 interleaved trials. Check every value, row, cursor termination, version and requested half-open byte range. Python retains the full parsed tree and checks file metadata per call. SpanPaw validates once and resumes at a server-issued cursor after checking the file. Later page percentiles pool the individual calls after page one.

| Pages × rows | Method | Total ms | First ms | Later p50 | Later p95 | Later p99 | Peak MiB | Read MiB | Write MiB | CPU ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100 × 1 | `python_cached` | 75.75 | 70.83 | 0.04 | 0.11 | 0.20 | 101.9 | 30.0 | 0.02 | 78.13 |
| 100 × 1 | `spanpaw` | 45.04 | 22.89 | 0.20 | 0.42 | 0.56 | 37.9 | 30.4 | 0.02 | 46.88 |
| 100 × 1 | `spanpaw_offsets` | 42.10 | 20.77 | 0.19 | 0.39 | 0.56 | 37.9 | 30.4 | 0.03 | 31.25 |
| 100 × 20 | `python_cached` | 81.13 | 73.44 | 0.06 | 0.14 | 0.25 | 101.9 | 30.0 | 0.11 | 78.13 |
| 100 × 20 | `spanpaw` | 49.07 | 22.42 | 0.23 | 0.44 | 0.56 | 37.9 | 32.3 | 0.12 | 46.88 |
| 100 × 20 | `spanpaw_offsets` | 45.99 | 20.71 | 0.23 | 0.48 | 0.72 | 37.9 | 32.3 | 0.17 | 46.88 |
| 120 × 256 | `python_cached` | 123.95 | 74.10 | 0.41 | 0.55 | 0.73 | 101.9 | 30.0 | 1.61 | 109.38 |
| 120 × 256 | `spanpaw` | 103.20 | 21.12 | 0.67 | 0.86 | 1.06 | 37.9 | 60.2 | 1.61 | 78.13 |
| 120 × 256 | `spanpaw_offsets` | 111.44 | 21.52 | 0.74 | 0.91 | 1.14 | 37.9 | 60.2 | 2.53 | 93.75 |

读取完整数组时，首轮验证和后续窗口都计入 I/O。若应用反复访问同一个小对象且内存充足，保留 Python 对象的续页开销更低。新进程、未知游标、版本不符、显式扫描限制等均不会直接使用快速续页。

The full pass includes initial validation and subsequent window reads. Retaining a Python object pays off on repeated access if memory allows. A different server, unknown cursor, stale version or explicit scan cap prevents direct resumption from the cached boundary.

**一次请求多个路径。** 一组读完 64 份带 CRLF 和 Unicode 的 1 KiB 文件，另一组在 16 份 4 MiB 日志逐份数包含 `ERROR` 的行，共 7,680 行。预热 3 轮，正式 101 轮。核对所有文件的文本或计数，含零命中。Python 直接返回路径和值。SpanPaw 同时返回每个文件的状态和版本。rg 使用 `-F -c --include-zero`。读取和写入列单位为 MiB，四舍五入为 0.00 时请查原始字节。

**One request, many paths.** Read 64 complete 1 KiB Unicode/CRLF files or count matching lines in 16 logs of 4 MiB each. Three warmups and 101 shuffled trials. Verify each path, including zero counts and lines containing two hits. Python returns names and values, SpanPaw includes file state and version metadata. rg uses fixed-string line counts. CPU is the mean per task to reduce timer quantization. Rounded 0.00 MiB entries may include small transfers.

| Task | Method | p50 ms | p95 ms | p99 ms | Peak MiB | Read MiB | Write MiB | Mean CPU ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| read | `python_cli` | 35.25 | 39.09 | 41.21 | 12.5 | 0.45 | 0.06 | 26.9 |
| read | `spanpaw_cli` | 13.57 | 15.32 | 15.82 | 8.7 | 0.06 | 0.07 | 24.6 |
| read | `spanpaw_mcp` | 4.70 | 5.91 | 6.22 | 9.3 | 0.06 | 0.07 | 16.1 |
| read | `python_stdio` | 3.76 | 4.47 | 5.38 | 12.3 | 0.06 | 0.06 | 4.5 |
| search | `python_cli` | 118.43 | 129.10 | 135.36 | 11.4 | 64.39 | 0.00 | 109.2 |
| search | `spanpaw_cli` | 12.74 | 14.43 | 14.73 | 10.2 | 64.00 | 0.00 | 27.7 |
| search | `rg_cli` | 12.82 | 14.59 | 15.26 | 7.1 | 64.00 | 0.00 | 31.6 |
| search | `spanpaw_mcp` | 4.15 | 4.78 | 5.23 | 10.8 | 64.00 | 0.00 | 27.2 |
| search | `python_stdio` | 89.91 | 102.20 | 114.15 | 11.5 | 64.00 | 0.00 | 89.9 |

<a id="overlap"></a>

### 扫描期间的第二个请求 / Independent reads during a scan

[逐次计时 / Timings](../examples/overlap-v0.8.0-dev.1.json) · [脚本 / Harness](../tools/compare_overlap.py)

**测试内容。** 客户端把两条请求连续写入同一条管道，先对 128 MiB 日志精确计数，再读一份 1 KiB 的 UTF-8 配置。两条消息发完才开始收回复。计时从发送前开始，到客户端逐条解析完回复为止。每个客户端预热 3 轮，正式 101 轮，固定种子打乱方法顺序。逐次核对请求 ID、配置中的中文和 CRLF，以及 524,288 行中 32,768 行包含 `ERROR`。一行出现两次仍只算一行。

**Method.** A client writes two requests together, scan first and config second. Time runs from before sending through parsing each response. Three warmups and 101 measured pairs per method, in seeded shuffled order. Verify both IDs, the full 1 KiB UTF-8 config including CRLF, and 32,768 matching lines out of 524,288 in the 128 MiB log. Each matching line contains `ERROR` twice. All times are milliseconds. “First” counts trials where the config arrived before the count.

| Method | First | Config p50 | p95 | p99 | Scan p50 | p95 | p99 | Both p50 | p95 | p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `spanpaw_serial` | 0/101 | 23.88 | 26.02 | 26.51 | 23.69 | 25.83 | 26.34 | 23.88 | 26.02 | 26.51 |
| `spanpaw_parallel` | 101/101 | 0.42 | 0.62 | 0.76 | 24.06 | 26.10 | 28.17 | 24.06 | 26.10 | 28.17 |
| `python_thread` | 101/101 | 0.28 | 0.90 | 1.16 | 179.59 | 194.65 | 202.40 | 179.59 | 194.65 | 202.40 |
| `python_rg` | 101/101 | 0.35 | 0.52 | 0.56 | 59.65 | 63.38 | 64.18 | 59.65 | 63.38 | 64.18 |

**边界。** SpanPaw 使用 `--structured-only`，另校验版本、完成状态和计数精确性。常驻 Python 程序用线程池执行计数，主线程读配置。其一按行扫描，其二每次启动一次 `rg -F -c`。Python 只回传请求值。两条请求相互独立，结果顺序可以变化。默认串行列仅供解释等待时间。若客户端每次都等待回复才发送下一条，无法利用重叠执行。

**Scope.** SpanPaw uses `--structured-only` and also checks versions, completion and exactness. Both resident Python peers return only requested values. They read the config in the main thread while one worker either iterates lines or starts a new ripgrep process per scan. The sequential default illustrates queueing. This experiment measures independent calls already in flight. It says nothing about model inference time or clients that issue calls one at a time.

<a id="edits"></a>

### 写入和修改 / Editing and publication

[逐轮数据 / Raw samples](../examples/edits-v0.8.0-dev.1.json) · [脚本 / Harness](../tools/compare_edits.py)

**1 GiB 日志。** 中间覆盖 10 字节或末尾追加一行 100 字节。3 轮交错，重置和全文件哈希检查在计时外。Win32 原位写，`_sync` 含刷新。Python 另测刷新临时结果再替换。SpanPaw 采用完整暂存。版本提交不含另行查询版本的时间，预览加提交用独立调用，备份也校验原文。最后一次源内容核对与备份复制可共用读流。整个文件仍需写入。进程读写字节含回执。

**1 GiB log.** Overwrite 10 bytes in the middle or append a 100-byte line. Three shuffled rounds. Reset and hash verification outside the timer. Win32 writes directly, with a flush for `_sync`. Python also has a staged, flushed variant. SpanPaw stages a full file. Known-version calls exclude version lookup. Plans use a separate preview and commit. The final source check can share the read pass that makes the backup. A backup still writes another copy. Process transfer bytes include receipts.

| Operation | Strategy | Median ms | Read B | Write B |
| --- | --- | ---: | ---: | ---: |
| edit | `win32` | 0.09 | 0 | 10 |
| edit | `win32_sync` | 3.67 | 0 | 10 |
| edit | `py_sync` | 13.56 | 0 | 10 |
| edit | `py_stage_sync` | 1202.93 | 1073741824 | 1073741824 |
| edit | `sp_version` | 1298.97 | 1073742165 | 1073742540 |
| edit | `sp_plan` | 3108.88 | 3221226108 | 1073743460 |
| edit | `sp_backup` | 1849.49 | 2147484028 | 2147484534 |
| edit | `sp_backup_plan` | 3524.74 | 3221226186 | 2147485552 |
| edit | `sp_output` | 404.41 | 1073742155 | 1073742540 |
| append | `win32` | 0.24 | 0 | 100 |
| append | `win32_sync` | 3.47 | 0 | 100 |
| append | `py_sync` | 3.51 | 0 | 100 |
| append | `py_stage_sync` | 1206.46 | 1073741824 | 1073741924 |
| append | `sp_version` | 1032.39 | 1073742236 | 1073742748 |
| append | `sp_plan` | 2501.21 | 3221226270 | 1073743668 |
| append | `sp_backup` | 1871.22 | 2147484099 | 2147484742 |
| append | `sp_backup_plan` | 2948.82 | 3221226348 | 2147485760 |
| append | `sp_raw` | 959.39 | 1073742270 | 1073742706 |

**文档。** 每项预热 1 轮，正式 7 轮。相同输入。核对 1,000 处定位替换和 1,000 个文本标记、125,000 条 JSON 中最后一项、Excel 单元格、Word 段落和 ZIP 单一成员。独立检查覆盖样例中的公式、指定样式和其他成员。Python 侧按类型选用标准库、openpyxl 或 python-docx。JSON 的 jq 另测为 812.48 毫秒，含进程启动、刷盘和替换。

**Documents.** One warmup and seven shuffled runs per task. The same fixtures test 1,000 positional changes, 1,000 literal replacements, the last of 125,000 JSON records, a spreadsheet cell, a Word paragraph and a ZIP member. Independent checks cover the selected formulas, styles and other members. Python uses the standard library, openpyxl or python-docx as appropriate. jq on JSON took 812.48 ms including launch, flush and replacement.

| Task | Known version | Inspect + commit | Preview + commit | Python staged | CLI commit | New file MCP | New file Python |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `offsets` | 10.19 | 13.84 | 25.51 | 16.65 | — | — | — |
| `literal` | 8.81 | 12.25 | 24.18 | 16.72 | 19.12 | 6.40 | 7.76 |
| `json` | 58.95 | 63.04 | 124.37 | 189.43 | 65.77 | 50.06 | 161.87 |
| `xlsx` | 84.17 | 90.77 | 157.30 | 403.40 | 92.40 | 77.36 | 388.68 |
| `docx` | 11.49 | 16.94 | 23.13 | 51.60 | 20.48 | 11.87 | 30.23 |
| `zip` | 14.52 | 18.95 | 27.80 | 114.40 | 23.93 | 9.25 | 94.62 |

`offsets/sp_pipeline` 额外创建备份并确认内容有差异，共 37.68 毫秒，含预览和按计划提交两次请求。测试程序再独立比较完整内容与原备份。Python 原位写这 1,000 处用 11.71 毫秒，失败处理和发布保证不同。

`offsets/sp_pipeline` includes a separate preview followed by a guarded commit with a backup and a difference assertion, 37.68 ms across both calls. The harness independently checks the complete edited file and original backup. In-place Python took 11.71 ms for 1,000 writes, with different failure and publication semantics.

<a id="routes"></a>

### 流水线入口和批量搜索 / Pipeline availability and batch search

[原始记录 / Samples](../examples/routes-v0.8.0-dev.1.json) · [脚本 / Harness](../tools/compare_routes.py)

| Count matching lines | Direct, off | Direct, on | Plan | Batch, off / on | ripgrep CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 KiB · A | 0.290 | 0.277 | 0.340 | — | 6.727 |
| 4 MiB · A | 0.961 | 0.934 | 0.994 | — | 8.998 |
| 16 × 4 MiB · A | 16.301 | 16.098 | 15.662 | 4.019 / 4.097 | 12.683 |
| 16 × 4 MiB · B | 15.749 | 15.436 | 15.306 | 3.969 / 3.988 | 12.775 |
| 4 MiB · B | 0.951 | 0.813 | 0.898 | — | 8.390 |
| 1 KiB · B | 0.298 | 0.226 | 0.319 | — | 6.753 |

这份 v0.8.0-dev.1 快照中，A 先启动开放流水线的服务。B 改为先启动仅搜索的服务，并把三种输入的顺序倒过来。每项预热 4 轮，交错执行 101 轮，毫秒中位数。两个服务的搜索工具定义、文件版本、命中数和同类调用 token 一致。16 份日志共命中 7,680 行，包含一个零命中文件。ripgrep 含启动，仅核对数量。MCP 只读，启用 `--structured-only`。只开放搜索时增加流水线需 386 token。这个定义比可写配置短。表中的启用只改变工具清单，直调和批量没有经过计划解释。

In this v0.8.0-dev.1 run, A starts the pipeline-enabled server first. B reverses server and fixture order. Four warmups and 101 interleaved runs per input. Check the search descriptor, counts, versions and direct request plus response cost across servers. Count 7,680 matching lines over 16 logs, including a zero-hit file. ripgrep includes startup and returns counts. Read-only MCP uses structured results. The additional search-only plan descriptor costs 386 tokens. Direct and batch calls use their original handlers in both profiles. The plan requests all step results and runs in order.

<a id="scaling"></a>

### 接收文件、分组和多处修改 / Delivery, grouping and bulk edits

[规模测试原始记录 / Scaling samples](../examples/scaling-v0.8.0-dev.1.json) · [生成及核验脚本 / Harness](../tools/compare_scaling.py) · [交付原始记录 / Delivery samples](../examples/pipelines-v0.8.0-dev.1.json)

**回执之后还要等多久？** 每格是从同一起点量到回执及测试端读完所有输出的两个中位数。8 MiB JSONL，21 轮。测试端不在两次计时之间读取进程计数器。最后才比较字节并清理临时输出。时间包含缓存和系统调度的影响，不能解释为物理磁盘落盘时长。

**Time to reply / time through consumption.** Both clocks start together. Over 21 rounds the harness reopens and reads every output before collecting process counters or comparing bytes. The second time includes the first independent read, even for jobs with their own internal checks. Neither measure establishes power-loss durability.

| 8 MiB JSONL | Separate CLI | CLI plan | Separate MCP | MCP plan | Warm Python |
| --- | ---: | ---: | ---: | ---: | ---: |
| Export | 14.71 / 56.56 | 15.43 / 59.70 | 5.54 / 18.67 | 6.14 / 18.77 | 62.78 / 110.55 |
| Export and recount | 61.97 / 62.14 | 61.36 / 61.51 | 18.81 / 18.97 | 19.03 / 19.15 | 115.71 / 115.87 |
| Export twice and compare | 107.89 / 108.16 | 67.80 / 68.05 | 32.00 / 32.23 | 20.75 / 20.98 | 156.29 / 156.52 |

**另一组工作负载。** 以下使用独立的固定种子，预热 2 轮，交错 11 轮。DuckDB 版本为 `v2.0.1 (Cyanoptera) 8d78114e90`。启动 CLI 的时间计入耗时，常驻 Python 直接执行标准库操作，MCP 包含调用及本机往返。脚本对照独立生成的计数或原始字节。全程保留原件，临时输出在计时后核验。

**Scaling.** These cases use two warmups and 11 rounds in seeded random order. CLI includes startup. Warm Python runs in process. MCP includes a local round trip. Each implementation must match independently computed counts or an exact byte sequence.

| Group by service | SpanPaw CLI | SpanPaw MCP | Warm Python | DuckDB CLI | jq CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| 128-column CSV | 14.70 | 6.06 | 192.21 | 107.94 | — |
| JSONL | 12.14 | 3.58 | 49.62 | 54.27 | 187.94 |
| JSON array | 18.83 | 10.30 | 19.30 | 54.66 | 183.28 |

32,768 条请求，状态码为 503 或 200。按服务汇总所有 5xx。CSV 为 128 列，首尾字段参与计算，中间有带引号的 CRLF。DuckDB 明确指定首行和字符串类型或 JSON 列，jq 使用一次 reduce，Python 使用 csv 或 json。CSV、JSONL 和数组编码大小不同，仅同一行横向比较。

The group tests select 16,384 of 32,768 records and count eight service names. The 128-column CSV contains quoted CRLFs in unused fields. DuckDB receives the schema. jq reduces the JSON stream. Python uses csv and json. Compare methods within each row because input sizes differ across formats.

| 8 MiB log | SpanPaw CLI | rg CLI | Warm Python | Direct MCP | MCP plan |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 in 2 lines | 11.63 | 12.91 | 59.11 | 3.12 | 3.53 |
| 1 in 256 lines | 10.85 | 11.00 | 54.99 | 1.89 | 2.23 |

每条 32 字节，含 CRLF，所有命中行均有两个 ERROR。核验命中行数 131,072 和 1,024。ripgrep 使用固定字符串计数，Python 逐行判断。最后一列就是一条搜索计划，用于隔离单步调用开销。

Each of 262,144 CRLF lines occupies 32 bytes. A match contains ERROR twice but counts once. Verify 131,072 and 1,024 matching lines. The last column wraps just one count in a plan.

| New JSON copy | SpanPaw CLI | SpanPaw MCP | Warm Python | jq CLI |
| --- | ---: | ---: | ---: | ---: |
| 1 change | 40.39 / 50.63 | 30.23 / 37.95 | 143.84 / 158.18 | 711.43 / 724.94 |
| 64 changes | 40.30 / 56.27 | 32.02 / 39.28 | 139.48 / 155.56 | 712.73 / 726.61 |

在 15,750,010 字节的紧凑数组外层对象中，选择 1 或 64 处状态值并一次写入新文件。输入均有 125,000 条记录，数值等长，输出无末尾换行。表中为回执 / 测试端读完。Python 在一次解析后统一序列化，jq 使用一次赋值。SpanPaw 使用多个原文区间，保留未选字节。对照工具直接写独占的新文件，不能从这一组数据推断就地覆盖或崩溃恢复时的表现。

One or 64 changes target the same 125,000-record compact object containing an array. Each output is a new file with no final newline. Python parses once, jq assigns all paths together, and SpanPaw splices the original ranges. All must keep the input hash and deliver identical bytes. Pairs show reply / consumption. The comparison tools write directly to exclusive new files. Staging, failure recovery and durability differ.

<a id="preview-cost"></a>

### 图片预览和尺寸 / Previews and dimensions

[原始计时、像素及摘要 / Timings, pixels and digests](../examples/previews-v0.8.0-dev.1.json) · [图像测试脚本 / Image harness](../tools/compare_previews.py)

| 480 px preview | MCP, cache off | WIC | Pillow | MCP, same request |
| --- | ---: | ---: | ---: | ---: |
| 2 MP JPEG | 11.64 | 4.17 | 12.67 | 0.44 |
| 12 MP JPEG | 25.66 | 13.81 | 27.63 | 0.78 |
| 12 MP JPEG 4∶4∶4 | 91.16 | 74.49 | 82.44 | 86.22 |
| 2 MP PNG | 21.47 | 36.38 | 33.81 | 1.86 |
| Cover PNG | 15.23 | 24.23 | 29.86 | 1.11 |

| Dimensions only | SpanPaw MCP | WIC |
| --- | ---: | ---: |
| 1 JPEG | 0.30 | 0.16 |
| 64 JPEGs | 4.52 | 3.00 |

480 px 是最长边。无应用缓存时，21 轮，各自以 JPEG 或 PNG 返回。Windows WIC 与 SpanPaw 用常驻进程，包含 Base64 和管道。Pillow 为进程内计时。重复预览为 19 轮，使用相同输入和参数，超过 4 MiB 的原图不进入内容缓存。尺寸读取为 81 轮，WIC 只传回尺寸，SpanPaw 还包含状态和版本。

At a 480 px maximum edge, the first three columns measure 21 rounds without an application preview cache. WIC and SpanPaw include Base64 and pipes. Pillow runs in process. A separate 19-round repeat profile uses identical inputs and settings. The content cache bypasses sources above 4 MiB. Dimensions alone use 81 rounds. WIC returns just sizes while SpanPaw includes version and status.

质量检查使用 Pillow 的定向校正与 Lanczos 参考图，记录平均绝对误差和峰值信噪比。每个实现还需保持自身输出摘要稳定。不同编码器和滤镜带来的画质差异不等于原文丢失，预览是派生图。需要原始文件字节时使用 `read --full --as binary`。

For each encoder, compare dimensions, metadata removal, mean absolute error and PSNR against an oriented Pillow Lanczos reference. Check each encoder's digest across runs. Encoders and filters differ. Use `read --full --as binary` for the source bytes.

### 本地复验 / Local reproduction

在可信目录执行，先用 `--mib 8 --runs 1` 试验再决定是否运行完整日志组。**整套日志测试累计写入数十 GiB**。用 `--temp-dir DIR` 给脚本指定临时目录。保留 Python 断言。下列命令使用便携包，jq 和 ripgrep 在 PATH 中。规模测试还需要 DuckDB，图片测试需 Pillow、NumPy 和 Windows .NET Framework C# 编译器。分词需要 tiktoken 和 o200k_base，文档需要以上三个文档库。

Use a trusted directory, Python 3.11+ with assertions, the Windows portable kit, jq and ripgrep on PATH and the libraries listed above. For the scaling suite put DuckDB on PATH. The preview suite uses Pillow 13.0.0, NumPy 2.3.5 and the Windows .NET Framework C# compiler. Specify a scratch directory with `--temp-dir DIR`. Try the small edit case first. **The full log suite writes tens of GiB** across all runs. Capture stdout from the edit harness for its JSON report.

```powershell
$sp = '.\spanpaw.exe'
python -B tools/compare_pipelines.py $sp --rg rg --jq jq --tokens --rows 64 32768 --bulk-mib 64 --large-mib 256 --large-runs 6 --rounds 21 --warm 3 --output pipelines-local.json
python -B tools/compare_json_pages.py $sp --mib 30 --rounds 15 --warm 2 --output pages-local.json
python -B tools/compare_file_groups.py $sp --rg rg --mib 4 --rounds 101 --warm 3 --output groups-local.json
python -B tools/compare_overlap.py $sp --mib 128 --warm 3 --rounds 101 --rg rg --output overlap-local.json
python -B tools/compare_routes.py $sp --rg rg --tokens --rounds 101 --warm 4 --output routes-local.json
python -B tools/compare_scaling.py $sp --rg rg --duckdb duckdb --jq jq --rounds 11 --output scaling-local.json
python -B tools/compare_previews.py $sp --rounds 21
python -B tools/compare_edits.py $sp --mib 8 --runs 1 --pipeline
# Optional large run
python -B tools/compare_edits.py $sp --mib 1024 --runs 3 --documents --pipeline --rounds 7 --jq jq
```

---

## v0.7.1 · 历史预览版 / Earlier preview

[中文首页](../README.md#实测对照) · [English results](../README.en.md#benchmarks) · [Edit data](../examples/edits-v0.7.1.json) · [Preview data](../examples/previews-v0.7.1.json)

在可信的本地工作目录执行。脚本只在独立临时目录生成和改动合成文件。完整 1 GiB 组累计写入数十 GiB。先用 8 MiB 确认本地环境。`--temp-dir DIR` 可指定有足够可用空间的本地目录。结果验证依赖 Python 断言，请保留断言。

Run in a trusted local directory. Scripts generate synthetic files in a temporary workspace. Use `--temp-dir DIR` to select a suitable drive. The full 1 GiB suite writes tens of GiB across all rounds. Start with the 8 MiB trial. Keep assertions enabled. Python 3.11+ is required. The examples below use the extracted Windows kit. Omit optional external tools you do not have.

```powershell
$sp = '.\spanpaw.exe'
python -B tools/compare_edits.py $sp --mib 8 --runs 1
python -B tools/compare_edits.py $sp --mib 1024 --runs 3 --dd dd
python -B tools/compare_edits.py $sp --mib 64 --runs 7 --dd dd
python -B tools/compare_edits.py $sp --mib 0 --documents --rounds 11 --jq jq --sed sed
python -B tools/compare_previews.py $sp
python -B tools/compare_documents.py $sp --windows --office --pdftotext pdftotext --rounds 31
python -B tools/check_handoff.py $sp --tokens --rounds 31
python -B tools/check_full_read.py $sp --tokens --max-tokens 400
```

### 读数方法 / Interpreting the results

- `--documents` 使用 python-docx、openpyxl 和 XlsxWriter。基准按固定随机种子交错执行。每轮重新准备输入，计时后核对完整文件哈希或独立解析的内容。文档保真只覆盖样例中检查的属性。比较工具另含 GNU sed、GNU dd 和 jq。
- `sp_version` 表示已有版本号时的一次 MCP 提交。`including_inspect` 使用同一轮的版本查询加提交时间。`sp_plan` 为预览加提交，`sp_cli` 仅计算新进程提交。`py_stage` 和 `py_stage_sync` 写临时文件、刷新并替换。Win32 原位操作、Python 原位写入、GNU dd 和另存输出分别报告。进程 I/O 统计含管道、缓存与运行时流量，不能据此估计 SSD 磨损。
- The document suite needs python-docx, openpyxl and XlsxWriter. Use the same inputs and paired, shuffled rounds. Setup, restoration and validation are outside the timer. Exact bytes or independent readers verify results. Fidelity claims cover the properties tested on these fixtures.
- `total` is in milliseconds. Compare `sp_version` with a known version, `including_inspect` with version lookup included and `sp_plan` for dry run plus commit. `sp_cli` measures a fresh commit process. `py_stage` and `py_stage_sync` include a flushed temporary file and replacement. Direct overwrite, append and new output have separate rows. Windows logical process I/O includes pipe and cache traffic. For three rounds use the median and inspect all samples. The nearest-rank P95 equals the maximum.
- 图片预览使用 NumPy、Pillow 和 Windows x64 .NET Framework 自带 C# 编译器。首次查看关闭 SpanPaw 缓存，重访组单独测量。画质参考使用完整解码、方向校正和 Lanczos 缩放。/ Preview testing needs NumPy, Pillow and the Windows x64 .NET Framework C# compiler. It compares 480 px output to a full decode with orientation and Lanczos resize. The revisit test alternates 240 and 480 px, timing only the return to 480 px. Scan and workflow data also include their sample sizes in [the examples](../examples/cli-search-v0.7.1.jsonl).

---

## AgentIO v0.1.0 · 性能实测 / Benchmarks

> 历史记录，保留当时的名称和测量值。当前工具使用 `spanpaw`。[新版实测](../README.md) · Archived measurements under the original project name. Run `spanpaw` for the [current release](../README.en.md).

[首页 / Home](../README.md) · [测试脚本 / Script](../tools/benchmark.py) · [互操作检查 / Interoperability](../tools/check_interop.py)

**2026-12-22 · Windows x64 · Rust 1.100.1 · x86_64-pc-windows-gnu · release**

本机热缓存下，2 GiB 合成日志前 20 行的 CLI P95 为 **11.35 ms**。搜索到末行时，进程峰值工作集最高为 **4.78 MiB**。启用精确分词后，词表初始化会增加启动成本。高频调用可复用常驻 MCP 进程。

On this machine with a warm file cache, the CLI returned the first 20 lines of a 2 GiB synthetic log in **11.35 ms at P95**. Peak working set during the full scan reached **4.78 MiB**. Token counting adds vocabulary initialization work on each CLI launch. Repeated calls can share the tokenizer in a resident MCP process.

## 热缓存 · Warm cache

| 输入 / Input | 操作 / Operation | Token cap | P50 ms | P95 ms | 峰值 / Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| 20 MiB | CLI · 前 20 行 / first 20 | — | 11.553 | 13.380 | 4.738 |
| 20 MiB | CLI · 末行搜索 / last match | — | 25.358 | 28.412 | 4.777 |
| 200 MiB | CLI · 前 20 行 / first 20 | — | 11.194 | 14.037 | 4.742 |
| 200 MiB | CLI · 末行搜索 / last match | — | 143.886 | 155.029 | 4.777 |
| 2 GiB | CLI · 前 20 行 / first 20 | — | 7.837 | 11.347 | 4.742 |
| 2 GiB | CLI · 末行搜索 / last match | — | 798.996 | 860.241 | 4.781 |
| 2 GiB | CLI · 前 20 行 / first 20 | 1024 | 98.494 | 107.642 | 47.379 |
| 2 GiB | MCP · 前 20 行 / first 20 | — | 0.876 | 1.000 | 4.910 |
| 2 GiB | MCP · 前 20 行 / first 20 | 1024 | 0.867 | 1.007 | 47.641 |
| 10,000 rows | CLI · CSV 查询 / query | — | 11.853 | 24.860 | 4.773 |

每组预热 1 次，测量 30 次。取中位数和最近秩 P95。CLI 每次启动一个进程，计时包含启动、读取、输出和 Python 解析。MCP 在同一已初始化进程中测量本地标准流往返，包含调用端解析。峰值为各组所见最大的 Windows 工作集，包含可执行映像和共享页。MCP 峰值按进程累计。

One warm-up preceded 30 runs per group. P50 is the median and P95 is the nearest rank. CLI runs include process launch, I/O, response collection and Python parsing. MCP uses local stdio round trips in one initialized process, including client parsing. Peak is the largest observed Windows process peak working set, including mapped and shared pages. MCP peaks are cumulative for that process.

每行 128 字节，只有最后一行包含 `FINAL_MARKER`。前 20 行可在一个 64 KiB 读取块中获得，末行搜索需要扫描全部输入。CSV 测试的唯一命中位于第 10000 条数据。脚本中的 `source_bytes_read` 根据固定输入和块大小计算。未测冷磁盘、网络存储或实际生产数据。

Each log line occupies 128 bytes. Only the last line contains `FINAL_MARKER`. The head fits in one 64 KiB read block. The search visits the entire input. The CSV query has one match at data row 10000. The script derives `source_bytes_read` from this fixture and block size. Cold disk, network storage and production workloads were outside this measurement.

## 完整传输 · Full-payload checks

| 输入 / Input | 文件到文件 / File to file ms | 管道到文件 / Stdin to file ms | 文件到管道 / File to stdout ms |
| --- | ---: | ---: | ---: |
| 20 MiB | 161.004 | 76.723 | 33.070 |
| 200 MiB | 743.301 | 776.074 | 210.977 |
| 2 GiB | 1555.481 | 1239.436 | 1613.114 |

每种组合完整传输一次，9 次回执长度和 SHA-256 校验全部匹配。管道时间包括 Python 端的输送或消费，标准输出在消费时计算摘要。文件目标的摘要在计时后计算。这些单次结果只供复现实验参考。

All nine transfers matched the expected receipt byte count and SHA-256 digest. Each combination ran once. Pipeline times include the Python producer or consumer. Stdout was hashed while being consumed. File destinations were hashed after timing. Treat the single-run times as reproducibility notes.

## 复现 · Reproduce

在项目根目录中用 Python 3.11+ 运行。基准测试仅使用标准库。运行完整传输测试时请为临时目录预留至少 5 GiB 空间。<br>
Run from the source root with Python 3.11+. The benchmark uses the standard library. Reserve at least 5 GiB of scratch space for the full transfer checks.

```powershell
cargo build --release --locked
python tools/benchmark.py .\target\release\spanpaw.exe --runs 30 --sizes 20 200 2048 --transfers
```

单独的互操作测试使用 Python MCP SDK 1.30.0 和 tiktoken 0.14.0。用独立的 o200k_base 实现检查 33 组响应，含尾部 LF。覆盖普通行、字节范围和超长行分片，并验证 CLI 内容一致性及 MCP 写入边界。脚本首次运行可能需要下载词表。

The optional interoperability test uses Python MCP SDK 1.30.0 and tiktoken 0.14.0. An independent o200k_base implementation checks 33 responses including the trailing LF. It covers lines, byte intervals and oversized fragments, plus CLI parity and MCP write permissions. The test script may fetch the vocabulary on first use.

```powershell
python -m pip install mcp==1.30.0 tiktoken==0.14.0
python tools/check_interop.py .\target\release\spanpaw.exe
```
