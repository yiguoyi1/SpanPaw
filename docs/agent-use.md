# 让 Agent 带回可复核的结果 · Auditable file tasks

[中文首页](../README.md) · [English](../README.en.md) · [Skill](../skills/query-local-files/SKILL.md) · [Benchmark methods](benchmarks.md)

## 先试一个只读任务 · Start read-only

> 用随包的 PDF、Excel 和日志核对失败的 web 请求。只报告请求号、状态码和出处。不要写文件。
>
> Identify the failed web request in the sample PDF, spreadsheet and log. Return the ID, status and locations. Do not write files.

在便携包根目录运行以下命令。使用受信任的程序，按任务选择最小授权目录。v0.7.1、v0.8.0、v0.9.0、v0.9.6、v0.9.7 和 v0.9.8 都支持下列只读调用。

Run these commands at the kit root with a trusted executable. Use the smallest authorized directory. These read-only examples work with v0.7.1, v0.8.0, v0.9.0, v0.9.6, v0.9.7 and v0.9.8.

```powershell
.\spanpaw.exe --version
.\spanpaw.exe help --agent
.\spanpaw.exe query examples/traffic.xlsx --where "service = web" `
  --where "status >= 500" --select request,status,source_line --compact
.\spanpaw.exe read examples/incident.pdf --pages 2 --compact
.\spanpaw.exe read examples/incident.zip --member reports/traffic.xlsx --cells A22:D22 --compact
.\spanpaw.exe read examples/traffic.jsonl.gz --lines 21 --offsets --compact
```

| 应核对的证据 / Evidence | 预期结果 / Expected |
| --- | --- |
| `incident.pdf` | 第 2 页 / page 2 · web · 20 · 503 · 21 |
| `incident.zip` → `reports/traffic.xlsx` | `Requests!C22` · 503 |
| `traffic.jsonl.gz` | 第 21 行 / line 21 · request 20 · HTTP 503 · `[1074,1127)` |

日志范围基于解压后的字节。不要把表头算进请求编号。报告省略的工作表、提取范围和不确定性。

Log offsets address the expanded member. Excel includes a header row. Note skipped sheets, extraction limits and uncertainty.

## MCP 与 Skill · Connect an agent

```powershell
.\spanpaw.exe mcp --root examples --print-config --client codex
```

只打印本机设置。与已有配置合并后重启服务。MCPB 和默认服务只读。选择 `examples` 后，下列参数使用相对文件名。技能目录要保留 `agents/` 和 `references/`。技能不授予访问权限。

This prints local settings. Merge the entry into your configuration and restart the service. MCPB and the default server are read-only. With `examples` as the root, send these `tools/call` parameters. Keep `agents/` and `references/` with the skill. Skills grant no access.

```json
{"name":"io_query","arguments":{"resource":"traffic.xlsx","where":["service = web","status >= 500"],"select":["request","status","source_line"],"compact":true}}
```

| 情况 / Situation | 做法 / Action |
| --- | --- |
| 独立文件 / Independent files | 相同选项用一个 `resource` 数组，逐项检查。Batch up to 64 paths with the same inspect, read or search options. Review each result. |
| 继续 / Continue | `more` 时把 `next` 传给 `cursor`。Resume one path with unchanged selectors. For `full`, verify version and contiguous bytes. |
| 查无结果 / No matches | `done` 只涵盖选定的视图。Check omissions, skipped sheets and `exact`. A partial scan cannot establish absence. |
| 一次导出 / One export | 只需 `io_write`。A filtered copy keeps every source field. `report_fields` affects the receipt only. |
| 修改 / Edit | 授权后预览。只要求预览就停止。Review a dry run. For an approved commit remove `dry_run` and `show_changes`, send the approved `plan` as `if_plan`, then re-read. |

## 找到代码后，下一步做什么？ · From search to an approved edit

v0.9.8 中，先查工具是否列出 `glob` 和顶层审批参数。要复查来源，用普通搜索结果里的单文件版本。要改重复文本，先限定原件行号。下列命令都不会修改随包文件。

In v0.9.8 check for `glob` and group review fields first. Keep the individual file version for a follow-up. Limit repeated literals to original lines. These commands leave all fixtures intact.

```powershell
.\spanpaw.exe search examples -g "*.conf" -e "format=json" -C 1 --compact
.\spanpaw.exe edit examples/canary/routes.ini --lines 4-5 --replace channel=blue channel=green --dry-run
.\spanpaw.exe --root examples/canary pipeline --file review.json --dry-run --compact
```

如果要改的是命中行中另一个值，CLI 可以直接把行号和版本交给批改预览。下面两份文件都只选第 3 行。只处理传入的行。遇到 `more` 或 `continued:true` 时，去掉 `--cursor`，加 `--locations --limit 1024 --max-bytes 1048576` 从头搜，必要时按文件分组。[选择限制](pipeline.zh-CN.md#search-to-edit)

If the replacement targets a different word on the matched lines, pass the reported locations to a CLI preview. Both files select line 3. Only the supplied rows count. On `more` or `continued:true`, restart without `--cursor` using `--locations --limit 1024 --max-bytes 1048576`. Split by file if necessary. [Selection limits](pipeline.md#search-to-edit)

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

只有在审批后才交回 `if_plan`。同一文件优先合并 `edits`，不同文件可以[整组审批](pipeline.zh-CN.md#group-review)。某一步提交后失败时，先查 `committed` 和回执。已发布的变更会保留。

Submit `if_plan` only after approval. Use `edits` on one original and a [group review](pipeline.md#group-review) across independent files. After a failure inspect `committed` and the receipt before any retry. Previous commits remain in place.

## 先减少重复输入 · Avoid repeating arguments

**v0.9.8 正式版**。先检查程序版本与工具字段。用 v0.8.0 时可保留原来的按项读取和 `edits`。按任务启用需要的 MCP 工具。

**v0.9.8**. Check the version and listed fields. On v0.8.0 use per-item results and `edits`. Enable only the MCP tools needed for the task.

| 需求 / Goal | 调用 / Call | 如何检查 / Check |
| --- | --- | --- |
| 连续 50 行 / 50 consecutive lines | `io_read`, `lines:"1-50"`, `compact:true`, `packed:true` | `first_line + i`，下标从 0 开始。空行也算。 / Add the zero-based index and count empty lines. |
| 多条记录 / Many records | `io_query`, `select`, `packed:true`, `compact:true` | 外层按 `columns`，内层数组按 `value_fields`。缺字段保留对象。 / Decode both orders. Sparse values stay keyed. |
| 多个字串 / Unique literals | `io_edit`, `replace:[["ERROR","WARN"],["telemetry","metrics"]]`, `dry_run:true` | 核对原文每处恰好一次，先看 `changes_omitted`。 / Each must match once in the original. Check omitted changes. |
| 批准已预览的修改 / Approve a reviewed edit | `reuse:true` on both requests, `if_plan` and `verify:true` on approval | 同会话重发全部路径，核对 `committed` 与 `verified`。 / Repeat all paths in the same session. Check both fields. |

只要求预览就停止。`reuse` 会在服务进程暂存参数，敏感任务可省略它并在批准后重发修改内容。超时或冲突需要重新预览。回读核验增加一次完整文件读取。`VERIFY_FAILED` 且 `committed:true` 时目标已发布，先检查文件。详见[读取](../skills/query-local-files/references/reading.md)、[修改](../skills/query-local-files/references/writing.md)和[实测](benchmarks.md#agent-cost)。

Stop after preview if that is all the user requested. `reuse` retains arguments in server memory. For sensitive requests omit it and repeat the edit after approval. Preview again on expiry or conflict. Verification costs a full read. On `VERIFY_FAILED` with `committed:true`, inspect the published file before acting. See [reading](../skills/query-local-files/references/reading.md), [editing](../skills/query-local-files/references/writing.md) and [measurements](benchmarks.md#agent-cost).

## 先确认文件支持的操作 · Check supported operations

**v0.9.8** · 如果 `io_inspect` 列出了 `capabilities`，可与 `fields` 一起设为 `true`。例如 Excel 的 `operations.pipeline.query` 列出 `count` 和 `sheet` 时，能在计划里数指定表的记录。读具体行请单用 `io_query`。MCP 需显式启用 `pipeline` 及步骤所需的工具。可从项目根目录试跑[四种输入的计数核对](../examples/cross-format-counts.json)。`compact:true` 返回 `source_ref` 时，到 `results` 中按该 ID 取版本和覆盖范围，数量和 `exact` 取当前项。

**v0.9.8** · When `io_inspect` lists `capabilities`, request it together with `fields`. An XLSX `operations.pipeline.query` entry with `count` and `sheet` supports counting one worksheet. Use a direct `io_query` for rows. Enable both `pipeline` and the required tools in MCP. See the [four-source check](../examples/cross-format-counts.json), relative to the project root. With `compact:true`, resolve `source_ref` by ID in `results` for shared version and coverage. Keep the current result’s `count` and `exact`.

`packed_views` 会按操作列出可以打包的视图。例如 Excel 可以用 `view:"records", packed:true` 读取整行。批准编辑时，若步骤支持 `verify:true`，为回读预留结果长度的预算。`VERIFY_FAILED` 表示文件已发布，流水线用 `committed` 列出已发布的步骤 ID。先核对文件，避免盲目重试。

`packed_views` lists supported layouts per operation. Use `view:"records", packed:true` for workbook rows. On approval, when a step lists `verify:true`, reserve the output length for readback. `VERIFY_FAILED` means publication occurred. A plan lists published IDs in `committed`. Inspect the files before retrying.

## 跟进新增日志 · Poll an append-only log

在 v0.9.5 中，第一次用 `io_read` 传 `{"resource":"run.log","since":"end"}`，从当时的末尾开始。处理成功后保存 `checkpoint`，下次用它替换 `end`。核对前后 `end` 与 `start` 连续。返回 `more` 时继续用新检查点，`done` 时可以稍后再轮询。遇到 `STALE_CHECKPOINT`，先检查日志是否轮转或被截断。历史抽样最多 4 KiB。

In v0.9.5 send `{"resource":"run.log","since":"end"}` to `io_read` to start at the current end. Store `checkpoint` after processing the reply. Use it in place of `end` next time. Match each `start` to the last `end`. Keep going on `more`, poll later on `done`. Investigate rotation or truncation on `STALE_CHECKPOINT`. History checks sample up to 4 KiB.

**写入决策 / Write decision** · [默认暂存](guide.zh-CN.md#log-polling)适合预览和备份。直接追加要求版本与明确授权，中断时可能只写入一部分。回执不明时先核对原末尾处的字节。Use [staging](guide.md#log-polling) for previews or backups. Direct append needs explicit permission and a version. It may leave a partial write. Inspect bytes at the old end if the receipt is missing or uncertain.

## 在本项目里查证 · Verify this project’s own claims

在 v0.9.8 中，第一条命令在两份 README 中定位同一个单元格，第二条读取速查用量，第三条只取随包的 v0.9.5-dev.1 报告中的三个字段。在 v0.9.7 便携包中第二条用 `agent-interface-v0.9.7.json`。在 v0.9.6 或 v0.9.5 便携包中，把第二条命令的文件名换成相应的 `agent-interface-v0.9.6.json` 或 `agent-interface-v0.9.5.json`。用 v0.9.0 或 v0.8.0 便携包时，将第二条的文件名换成对应的 `agent-interface-v0.9.0.json` 或 `agent-interface-v0.8.0.json`，第三条改用 `scaling-v0.8.0-dev.1.json`。

In v0.9.8, locate a workbook reference across both homepages, read the brief’s token count and select three fields from the bundled v0.9.5-dev.1 scaling test. In v0.9.7 use `agent-interface-v0.9.7.json` in command two. For v0.9.6 or v0.9.5, use `agent-interface-v0.9.6.json` or `agent-interface-v0.9.5.json` respectively in the second command. In the v0.9.0 or v0.8.0 kit use `agent-interface-v0.9.0.json` or `agent-interface-v0.8.0.json` respectively in the second command, then `scaling-v0.8.0-dev.1.json` in the third.

```powershell
.\spanpaw.exe search README.md README.en.md --contains 'Requests!C22' --first --locations --compact
.\spanpaw.exe read examples/agent-interface-v0.9.8.json --path /costs/agent/tokens --compact
.\spanpaw.exe query examples/scaling-v0.9.5-dev.1.json --array /cases --pointers `
  --where "/job = json_edit_64" --select /rows,/changes,/milliseconds/spanpaw_cli/median `
  --offsets --compact
```

v0.9.8 速查共 20 个模板、498 token，含末尾换行。随包的 v0.9.5-dev.1 报告第 9 条记录了在 125,000 行中修改 64 处的结果，CLI 中位数为 68.0225 ms。

The v0.9.8 brief has 20 templates in 498 tokens including the final newline. Case 9 in the v0.9.5-dev.1 report records 64 changes in 125,000 rows with a CLI median of 68.0225 ms.

## 断线后的核对 · Recovery after a lost reply

在 v0.9.7 启用私有回执目录并确认工具清单列出 `io_status` 后，用 `idempotency_key` 标记一次批准写入，用同一键在 `io_status` 核对历史和当前目标。状态未知时，先检查输出和备份。[步骤示例](recovery.zh-CN.md)

On v0.9.7, configure a private receipt store. When `io_status` is listed, use one `idempotency_key` per authorized write and look it up through `io_status`. If the outcome is unknown, check both the output and its backup. [Worked example](recovery.md)

## 从 v0.8.0 起可复用原文并核验 / Verify an exact export since v0.8.0

审阅[计划](../examples/verified-export.json)并确认允许在当前目录新建 `failed.jsonl`。检查 `committed` 后再决定是否重试。[中文说明](pipeline.zh-CN.md)

Review the [plan](../examples/verified-export.json) and authorize creation of `failed.jsonl`. Check `committed` before retrying. [English guide](pipeline.md)

```powershell
.\spanpaw.exe pipeline --file examples/verified-export.json
```

预期 6 条、321 字节。Expect six records and 321 bytes with `completed=3`, `committed=["export"]` and `results.verify.equal=true`.

同一批原文有两个接收方时，将两次 `write` 紧接在筛选之后，再分别核验。[CSV 例子](../examples/verified-csv.json)只解析一次带引号和换行的错误日志，生成带表头的报告和无表头的导入文件。请先检查两个文件名及写入授权。MCPB 默认只读，需用明确列出 `pipeline` 的自定义 MCP 命令才能启用此入口。

For two recipients, put the writes immediately after the selection and verify both afterwards. The [CSV plan](../examples/verified-csv.json) sends one multiline record to a standalone report and a headerless import. Check both destinations and permissions first. The MCPB defaults to read-only. To expose `io_pipeline`, use an explicit MCP command with the required tools and grants.

要提取嵌套配置并预览修改，先核对[提取计划](../examples/verified-json.json)中的两个新文件名，获得授权后再运行。然后运行[预览](../examples/preview-edits.json)，在 `targets.json` 上核对两处 JSON 指针和 0 字节写入。计划内的普通 JSON 查询只能引用一个匹配对象。需要整个数组时按 `path` 读取。若要对同一个文件修改多处可用一个 `edits` 列表，核对预览后再单独提交。

For a nested configuration, review the two output names in the [extraction plan](../examples/verified-json.json). After an authorized run, use the [preview](../examples/preview-edits.json) to check two JSON Pointers in `targets.json` and zero bytes written. An ordinary JSON array query must match exactly one object to produce a reference. For the whole array use `read` with `path`. Group edits to one original in an `edits` list, then review before a separate commit.

同一字段分组用 `count_by`。条件有交集时，试试[三组计数](../examples/overlapping-counts.json)。v0.9.5 可合并相邻且兼容的同源计数，用 `if_version_ref` 绑定首步版本。MCP 启用 `--tools query,pipeline` 即可。核对 `exact`、版本及 6、2、1 三个结果。每步仍需预留完整扫描额度。

For groups on one field, use `count_by`. For overlapping conditions, try the [three counts](../examples/overlapping-counts.json). v0.9.5 can combine adjacent compatible counts over one file. Pin the first version with `if_version_ref`. For MCP, `--tools query,pipeline` suffices. Check `exact`, the versions and the counts of 6, 2 and 1. Budget a full scan per step.

计划可自动并行读取独立计数的输入，按顺序确认结果和提交写入。要在长任务期间另发一个独立的小读取，可在只读服务上启用 `--parallel-reads`。按请求 ID 对应回复，前后有依赖时等待上一步完成。[测量方法](benchmarks.md#v095)

Plans can read independent counts concurrently and confirm results and writes in order. For separate requests, use `--parallel-reads` on a read-only server to fetch a small file during a longer task. Match replies by request ID and wait for dependencies. [Measurements](benchmarks.md#v095)

## 复验 · Reproduce

在便携包根目录用 `python -B tools/check_skill.py .\spanpaw.exe`（Linux 和 macOS 构建用 `./spanpaw`）复核[技能](../skills/query-local-files/SKILL.md)。测试从 Markdown 读取调用参数，在临时目录中使用合成样本，不运行文档里的 shell 命令。读取时验证每页字节衔接。写入时检查 ZIP 副本中的 C22 从数字 503 变成 200，源文件保持原样。恢复时检查备份和目标的版本，并逐字节核对内容。

Run `python -B tools/check_skill.py ./spanpaw` from a portable build (use `.\spanpaw.exe` on Windows). The test reads MCP calls from the [skill](../skills/query-local-files/SKILL.md) and uses synthetic files in an isolated folder. It checks page boundaries, the numeric change from 503 to 200 in a ZIP copy, unchanged originals and a byte-exact restore guarded by both versions. The test executes tool calls only. It does not predict model adoption.

v0.9.8 的 Skill 新增目录定位和多文件审批。59 个可执行示例覆盖全部 9 个工具，包括操作键查询、能力查询、工作表打包与计数、流水线编辑验证、打包读取、查询、重叠计数、日志增量读取、直接追加和分开预览与批准的局部修改。v0.9.0 便携包有 43 个示例，v0.8.0 有 39 个。用 `python -B tools/check_reference.py .\spanpaw.exe` 对照运行中的接口，检查中英文命令表、选项表以及示例中直接使用的参数。运行 `python -B tools/check_entrypoints.py .\spanpaw.exe` 可以复验两份首页和入口成本快照。可选参数和独立复核方法见[测试说明](benchmarks.md)。

The v0.9.8 skill adds tree search and group review. Its 59 executable examples cover all nine tools, including receipt lookup, capability discovery, worksheet counts, verified edits in plans, packed reads and queries, overlapping counts, log checkpoints, direct appends and reviewed byte edits. The v0.9.0 kit has 43 examples and v0.8.0 has 39. Use `python -B tools/check_reference.py ./spanpaw` to check the bilingual tables and literal example options against live CLI and MCP interfaces. Run `python -B tools/check_entrypoints.py ./spanpaw` to check the homepages and interface snapshot. See [test instructions](benchmarks.md) for independent recounts.

<details>
<summary><strong>历史任务记录与当时的成本 · Archived tasks and original measurements</strong></summary>

### 0.6.0 · 先找证据，再读原文 / Locate evidence and verify it

下面的三次只读请求分别核对跨文件证据、常驻 MCP 耗时及工具返回的 token。这里让 SpanPaw 读取自己的原始测量文件。计时基准仍是不同工具在同一份输入上完成相同任务。

These three read-only calls use SpanPaw to check the recorded evidence, resident MCP time and output tokens. Baselines are other tools returning the requested answer on the same input.

```powershell
.\spanpaw.exe read examples/multiformat-v0.6.0.json --path /verified/failure --compact
.\spanpaw.exe read examples/compare-documents-v0.6.0.json --path /results/mixed.spanpaw_mcp/median_ms --compact
.\spanpaw.exe query examples/cli-tasks-v0.6.0.json --array /scattered/results `
  --pointers --select /tool,/median/stdout_tokens,/median/ms --compact
```

| 检查 / Check | 核验结果 / Verified result |
| --- | --- |
| 同一故障 / One incident | `request=20` · `status=503` · Excel `22` · JSONL `21` · PPTX `3` · PDF `2` |
| 五个文件定位 / 13 locations across five files | CLI 9.526 ms · MCP 2.145 ms · Python 9.573 ms |
| 250 处零散改动 / 250 scattered bytes | `spanpaw diff --packed --compact` 1,262 · `cmp -l` 1,925 · `fc /b` 2,566 tokens |
| 1,286 字节日志 / 1,286-byte log | `cat` 360 · `jq -bRs .` 386 · `read --full --compact` 438 tokens |
| 同一日志每页上限 / Same log per-page cap | 1,536 bytes + 400 tokens · 2 pages · 511 tokens total |

[材料与位置 / Source locations](../examples/multiformat-v0.6.0.json) · [计时 / Timings](../examples/compare-documents-v0.6.0.json) · [命令和输出 / CLI data](../examples/cli-tasks-v0.6.0.json) · [全文 / Full](../examples/full-read-v0.6.0.json) · [小预算 / Bounded](../examples/bounded-400-v0.6.0.json)

```powershell
python -B tools/check_multiformat.py .\spanpaw.exe --tokens --jq jq
python -B tools/check_full_read.py .\spanpaw.exe --max-bytes 1536 --max-tokens 400
python -B tools/check_record_io.py .\spanpaw.exe --dialects --rounds 3 --temp-dir $env:TEMP
python -B tools/compare_documents.py .\spanpaw.exe --office --rounds 31 `
  --pdftotext pdftotext --windows --temp-dir $env:TEMP
```

`--office` 在原有的文档测试上增加 openpyxl、标准库 ZIP/XML 和五文件对照。`--windows` 和 `--pdftotext` 可省略。跨文件测试核对的是每个命中的位置。重复访问计时单列。图像尺寸以外的准确率不从耗时推断。

`--office` adds openpyxl, standard library ZIP/XML and mixed-file readers to the document tests. `--windows` and `--pdftotext` are optional. Mixed readers are checked against each individual position. Timings for repeat reads are listed separately. Timings cannot establish OCR accuracy.

[记录格式 / Record cases](../examples/record-io-v0.6.0.json) · [扫描件 / OCR](../examples/vision-v0.6.0.json) · [工作流 / Workflows](../examples/workflow-v0.6.0.json)

### 复验大文件 / Large inputs

`baselines.py` 会生成三个约 200 MiB 的日志和两张 10 万行表格。控制台中 `before` 代表对照工具，`after` 代表 SpanPaw。用 `--samples` 保存的 JSONL 有独立的 `tool` 和 `spanpaw_ms` 字段。下面的最后一条命令需要 Python 3.11+ 和约 5 GiB 的临时空间。只复验日志对照时可省略最后一条。

`baselines.py` creates three roughly 200 MiB logs and two 100,000-row tables. Console labels `before` and `after` mean the external tool and SpanPaw. The `--samples` JSONL file names each baseline and stores separate `spanpaw_ms` arrays. The final command needs Python 3.11+ and about 5 GiB of temporary space. Omit it to run only the paired comparisons.

```powershell
.\spanpaw.exe query examples/cli-search-v0.6.0.jsonl --where "case = rg_last" `
  --select tool,tool_median_ms,spanpaw_median_ms --compact
python -B tools/baselines.py .\spanpaw.exe --rg rg --jq jq --duckdb duckdb `
  --runs 31 --rows 100000 --mib 200 --samples paired-runs.jsonl --temp-dir $env:TEMP
python -B tools/benchmark.py .\spanpaw.exe --sizes 20 200 2048 --runs 11 --transfers
```

[31 轮配对结果 / Paired results](../examples/cli-search-v0.6.0.jsonl) · [2 GiB 完整性和内存 / Integrity and memory](../examples/large-io-v0.6.0.jsonl)

### 0.5.0 · 历史记录 / Archived document reads

[逐轮耗时 / Timings](../examples/compare-documents-v0.5.0.json) · [完整读取 / Full reads](../examples/full-read-v0.5.0.json) · [MCP 和工作流 / MCP and workflow](../examples/workflow-v0.5.0.json)

从结果文件直接查出全文检索耗时、匹配页码和同一份原文的三种输出成本。以下命令可在便携包或源码根目录运行。

Inspect the search time, matching pages and full text costs directly from the measurements. Run these commands in the portable package or the repository root.

```powershell
.\spanpaw.exe read examples/compare-documents-v0.5.0.json --path /results/pdf_search.spanpaw_cli/median_ms --compact
.\spanpaw.exe read examples/compare-documents-v0.5.0.json --path /verified --compact
.\spanpaw.exe query examples/full-read-v0.5.0.json --array /results --pointers `
  --where '/file = examples/traffic.jsonl' `
  --select /file,/bytes,/spanpaw/tokens,/cat/tokens,/jq/tokens --compact
.\spanpaw.exe read examples/workflow-v0.5.0.json --path /cost/mcp_default_list/tokens/median --compact
```

- `Job 10` 出现在第 1、4、34、35、36、37 页。计数单位是页。Word 中 `record 101` 横跨两段不同格式的文字，命中 11 个段落。JPEG 的原始宽高为 640 × 360。
- The PDF search for `Job 10` matches pages 1, 4, 34, 35, 36 and 37. The Word search for `record 101` spans two formatted runs and matches 11 paragraphs. The JPEG measures 640 × 360.
- 读取全部 1,286 字节，GNU `cat`、`jq -bRs .`、`spanpaw read --full --compact` 的标准输出分别为 360、386、440 个 `o200k_base` token。三份结果都能还原原文。不同机器上的版本标识长度和分词可能略有差别。二进制文件逐页解码后验证，不将其当作普通文本计费。
- All three commands recover the 1,286 source bytes. GNU `cat` prints 360 `o200k_base` tokens, `jq -bRs .` prints 386 and `spanpaw read --full --compact` prints 440. File version identifiers can cause small token differences across systems. Compare decoded bytes for binary data. Text token counts do not measure the cost of vision input.

### 本地复测 / Reproduce locally

```powershell
python -B tools/check_full_read.py .\spanpaw.exe
python -B tools/check_full_read.py .\spanpaw.exe --tokens --cat cat --jq jq
python -B tools/compare_documents.py .\spanpaw.exe `
  --windows --pdftotext pdftotext --rounds 31 --temp-dir $env:TEMP
```

[全文检查](../tools/check_full_read.py)默认只需要 Python 标准库。它核对每个源区间、原样导出、MCP 结果和 CLI 输出。加 `--tracked` 可在 Git 仓库中遍历本地跟踪文件。可选对照需要 GNU coreutils、jq 和 tiktoken。脚本会报告文件名、大小、SHA-256 等元数据，分享前请检查。

The [full read check](../tools/check_full_read.py) uses only the Python standard library by default. It checks every byte range, raw export, MCP response and CLI result. Use `--tracked` inside a Git checkout to include tracked files. The optional references require GNU coreutils, jq and tiktoken. Review file names, sizes and SHA-256 metadata before sharing results.

[文档对照](../tools/compare_documents.py)使用 python-docx、Pillow、pypdf 和 reportlab 生成或核对样本。`--windows` 用系统 .NET Framework 编译[本机接口对照](../tools/MeasureNative.cs)，在临时目录计时。可省略此参数和可选的 Poppler `--pdftotext`。各项先预热一次，每轮打乱 CLI、MCP 和 Python 的执行顺序。Windows 接口在独立进程中重复测量，编译和首次执行不计时。MCP 计入一次本地通信，CLI 计入每次进程启动。PDF 单页对照匹配所有空白分隔的词，全文检索对照逐一匹配命中页码。所有计时均不含模型推理或 OCR。

The [document comparison](../tools/compare_documents.py) uses python-docx, Pillow, pypdf and reportlab to generate or check fixtures. `--windows` compiles the [native references](../tools/MeasureNative.cs) with the system .NET Framework in a temporary directory. Both that option and Poppler `--pdftotext` are optional. Each task gets one warmup. The script shuffles the CLI, MCP and Python calls in each round. Windows APIs run in a separate process with compilation and first-call costs excluded. The MCP timer includes one local round trip. CLI timing includes each launch. PDF reads compare all whitespace-separated words on the selected page. Searches check every matching page number. Timings exclude model inference and OCR.

### 用 SpanPaw 查对照结果 / Inspect the CLI comparisons with SpanPaw

用同一个命令查看三种工具在连续改动上的输出 token 和耗时。将 `/standard/results` 换成 `/scattered/results` 即可查分散改动。两组都核对所有 250 个偏移及两侧的字节值。

Read stdout tokens and elapsed time for all three tools on consecutive changes. Switch `/standard/results` to `/scattered/results` to inspect isolated changes. Both tests check all 250 offsets and both byte values at each one.

```powershell
.\spanpaw.exe query examples/cli-tasks-v0.6.0.json `
  --array /standard/results --pointers `
  --where '/task = byte_diff' `
  --select /tool,/median/stdout_tokens,/median/ms --compact
```

[完整记录 / Raw results](../examples/cli-tasks-v0.6.0.json) · [复测脚本 / Reproduction script](../tools/compare_tasks.py)

### 0.4.1 · 从错误数量到完整原文 / From failure counts to an exact copy

这组例子来自我们实际运行的命令。第一组在 24 行小样本里按服务统计 5xx，第二组把整个失败任务另存到新文件。命令可直接在解压目录下运行，已经存在的目标不会覆盖。

These are commands we ran. The first ranks 5xx errors in a 24-row sample. The second extracts one complete failed job. Run them in the unpacked folder with a fresh destination name.

```powershell
.\spanpaw.exe inspect examples/traffic.jsonl --fields
.\spanpaw.exe query examples/traffic.jsonl --pointers --where '/http/status >= 500' `
  --count-by service --limit 2 --compact
.\spanpaw.exe write failed.txt --from examples/jobs.csv --where 'status = failed' `
  --report-fields job,code
```

- `api` 3 次，`worker` 2 次，其余服务共 1 次，合计 6 次。`missing=0`，`exact=true`。 / 3 for `api`, 2 for `worker` and 1 other, 6 total. The grouping field is present in every matching row. The scan completed.
- `build-cli` 的 `E0308` 对应第 2 条记录的 `[46,426)`，共 380 字节。副本保留 11 行、CSV 双引号和结尾换行。 / The failed job is `build-cli` with `E0308`, row 2 at `[46,426)`. All 380 bytes, including quoting and line endings across 11 lines, survived the copy.

### 从结果反查测量 / Inspect the measurements with SpanPaw

```powershell
.\spanpaw.exe read examples/workflow-v0.4.1.json --path /cost/report_export/tokens --compact
.\spanpaw.exe query examples/workflow-v0.4.1.json --array /samples --pointers `
  --select /rank/tokens,/snippet/tokens --limit 3 --compact --max-tokens 180
.\spanpaw.exe query examples/bench-v0.1.0.jsonl --count-by size_mib --compact
```

报告摘录的九次输出为 140–143 个 token，中位数 141。历史 UTF-16LE 报告有 19 条记录，其中 12 条没有 `size_mib` 字段。不要把缺失值归入大小为零的组。

Nine report exports returned 140–143 tokens, with a median of 141. In the historical UTF-16LE report, 12 of 19 rows omit `size_mib`. Keep missing data separate from zero.

### 留下最近一次错误的原文 / Save the latest incident

在随包的 `examples/build.log` 上试一下。先从末尾搜索，确认上下文完整再按返回的范围复制。输出的 `incident.log` 有三行，共 124 字节。再次运行请使用新的目标名。

Try this with the packaged log. Search from the end and check for a complete window before copying its exact range. The three original lines in `incident.log` take 124 bytes. Choose a new destination on subsequent runs.

```powershell
$log = 'examples/build.log'
$page = .\spanpaw.exe search $log --contains ERROR --reverse --first --context 1 `
  --compact --max-scan-bytes 4096 --max-tokens 180 | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $page.state -ne 'done' -or $page.items.Count -ne 1) {
  throw 'No complete incident window'
}
$ctx = $page.items[0].context
$range = '{0}:{1}' -f $ctx.start, $ctx.end
$length = $ctx.end - $ctx.start
.\spanpaw.exe write incident.log --from $log --bytes $range `
  "--if-source-version=$($page.version)" --expect-bytes $length
```

[在临时目录复现](../tools/check_log_window.py)时，脚本把同一段日志放到 128 MiB 文件的末尾。4 KiB 是搜索的扫描上限，包含编码探测。搜索窗口外的旧错误会得到 `partial`，不能断言文件中没有该错误。若来源在复制前追加了内容，`VERSION_CONFLICT` 会阻止写入。

The [replay](../tools/check_log_window.py) appends the same sample to a generated 128 MiB file in a temporary directory. The search cap of 4 KiB includes the encoding probe. Searching for an older error outside the window returns `partial`, so absence remains unknown. Appending to the file before copying yields `VERSION_CONFLICT` and leaves no output.

```powershell
python -B tools/check_log_window.py .\spanpaw.exe
```

加 `--small` 可改用 1 MiB 样本。装有 ripgrep 时，加 `--rg rg` 可以比对全文搜索的最后一组上下文。 / Add `--small` for a 1 MiB smoke test. With ripgrep installed, add `--rg rg` to compare the final context from a full scan.

### 测量方法 / How to reproduce

在源码根目录或完整便携包中运行 [工作流检查](../tools/check_agent_workflows.py)。它在临时目录生成大样本，检查写入原文与独立取出的字节，验证 `jq` 和 `rg` 命中内容，读取 MCP 的实际标准输出。[九轮原始数据](../examples/workflow-v0.4.1.json) 记录每次的字节数和 token 数，不包含本机路径。

Run the [workflow check](../tools/check_agent_workflows.py) from the checkout or full portable package. It generates large fixtures in temporary directories, checks saved bytes independently, compares the selected values against `jq` and `rg` and reads MCP stdout. The [nine-run dataset](../examples/workflow-v0.4.1.json) stores per-run bytes and tokens without machine paths.

```powershell
python -B tools/check_agent_workflows.py .\spanpaw.exe `
  --temp-dir $env:TEMP --rounds 9 --rg rg --jq jq --tokens
```

| 任务 / Task | 工具与输出 / Tool and output | token 中位数 / Median | 范围 / Range |
| --- | --- | ---: | ---: |
| 12,000 条请求 / requests | 完整输入 / full input | 191,000 | 191,000 |
| 3,000 次错误 / errors | `jq` 前两组 / top two | 20 | 20 |
| 同一批请求 / same requests | `spanpaw query --count-by` 含总数与其余项 / with totals and remainder | 74 | 72–76 |
| 200,059 字节 / bytes | `rg -n -F` 整行 / full line | 40,019 | 40,019 |
| 同一句 / same match | `rg -n -o` 左右各 16 字符 / 16 characters per side | 15 | 15 |
| 同一句 / same match | `spanpaw search --snippet 16` 含词与行的位置 / both ranges and version | 82 | 80–85 |
| 16 条记录 / records | 完整报告 / input | 5,889 | 5,889 |
| `rg_last_buffered` | `jq` 三个字段和行号 / fields and row number | 32 | 32 |
| `rg_last_buffered` | `rg` 整行和位置 / full line and position | 378 | 378 |
| `rg_last_buffered` | `spanpaw write` 三个字段和原文交付回执 / fields and exact 689-byte copy receipt | 141 | 140–143 |
| `jobs.csv` | `spanpaw write` 两字段和回执 / two fields and exact copy receipt | 116 | 112–119 |
| MCP `tools/list` | 5 个只读工具 / five read-only tools | 2,429 | 2,429 |
| MCP `tools/list` | `--tools query` | 667 | 667 |
| MCP `io_query` | 内部 JSON / inner JSON | 75 | 74–78 |
| MCP `io_query` | 默认响应 / default RPC reply | 193 | 191–199 |
| MCP `io_query` | `--structured-only` RPC reply | 105 | 104–108 |

固定的 `o200k_base` 分词器统计每条完整输出和末尾换行。不同文件版本的标识符会改变 token 数。MCP 读取的是实际返回报文，客户端可能再做转换。数字不包括输入指令、调用参数、模型推理、工具启动和网络等待。只想看短片段时 `rg -o` 很合适，已有结构化筛选表达式时 `jq` 也很紧凑。比较时请把保留位置、版本、完整性与原文交付的需求算进去。

We count ordinary `o200k_base` tokens including each trailing newline. File version strings vary. MCP numbers cover the wire reply. A client may process it further. The counts exclude prompts, arguments, model work, startup and network latency. For a short excerpt alone, `rg -o` is concise. A prepared `jq` filter also returns very little data. Decide whether you need positions, versions, coverage or exact file delivery before choosing a tool.

### 0.1.3 历史样本 · Historical examples

这次直接用 `spanpaw` 检查[两版实测报告](../examples/compare-v0.1.3.jsonl)。先筛出慢下来的项目，避免只看最快的几项。然后把 `save_hit` 对应的完整原始行交付给下游。查询只给模型看 4 个字段，副本保留 P95 和峰值工作集等所有字段。

We used `spanpaw` to [review the 0.1.3 measurements](../examples/compare-v0.1.3.jsonl). We first looked for slower operations, then handed off the complete `save_hit` row. The model saw four fields. The byte copy retained all fields including P95 and peak working set.

```powershell
$src = 'examples/compare-v0.1.3.jsonl'
.\spanpaw.exe query $src --where 'speedup < 1' --select case,before_ms,after_ms --max-bytes 480 --max-tokens 160
$q = .\spanpaw.exe query $src --where 'case = save_hit' --select case,before_ms,after_ms,speedup --offsets --max-bytes 512 | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $q.state -ne 'done' -or $q.items.Count -ne 1) { throw 'Review the selection.' }
$at = $q.items[0].at
$dst = 'case-' + [guid]::NewGuid().ToString('N') + '.jsonl'
$range = "$($at.start):$($at.end)"
.\spanpaw.exe write $dst --from $src --bytes $range --if-source-version $q.version --expect-bytes ($at.end - $at.start)
if ($LASTEXITCODE -ne 0) { throw 'Check the write receipt.' }
.\spanpaw.exe query $dst --select case,before_ms,after_ms,speedup
```

| 检查项 / Check | 结果 / Result |
| --- | --- |
| `speedup < 1` | `cli_bytes`, `diff_bytes` |
| `save_hit` | 45.7077 ms → 23.7105 ms · 1.93× |
| 仓库里的 UTF-8 报告 / Bundled UTF-8 report | 59 条中的第 44 条 / row 44 of 59 · `[7740, 7918)` · 178 B |
| 本机原始 UTF-16LE 工作负载报告 / Original UTF-16LE workload log | 41 条中的第 26 条 / row 26 of 41 · `[9958, 10350)` · 392 B |

仓库版合并两组数据并用紧凑的 UTF-8 JSONL 保存。原始工作负载文件由 PowerShell 单独写出，保留空格和 CRLF。两份文件的字节坐标不同。我们分别按原文件取回范围、逐字节比较，再以对应编码复查同一组数值。上例验证只有一个命中，所以没有使用 `--first`。

The bundled report joins two runs as compact UTF-8 JSONL. PowerShell wrote the separate workload log with spaces and CRLF in UTF-16LE. Offsets belong to each original file. We checked the copied bytes against each original range and read back the same values with the appropriate encoding. The example omits `--first` because it checks uniqueness.

### 0.1.0 报告复核 · Earlier report review

**任务**　从 0.1.0 实测报告中找出 2 GiB 的三项 CLI 结果。只向模型返回用例名、P95 和峰值工作集。向下游交付这三行的完整原始数据。如果来源已变化，阻止交付。

**Task**　Find the three 2 GiB CLI measurements from version 0.1.0. Return just the case, P95 and peak working set with their locations. Give a downstream tool the complete original bytes of those rows. Block the transfer if the source changed.

### 真实输入 · Original input

[原始 JSONL / Raw JSONL](../examples/bench-v0.1.0.jsonl) 包含 19 条真实测量记录。PowerShell 写出的 4174 字节文件以 `FF FE` 开头。旧版把内容识别成二进制，强制指定 JSONL 时也无法解析。v0.1.1 识别文件的 UTF-16LE 标记并保持原始字节坐标。

The fixture contains the original 19 measurements. PowerShell wrote 4174 bytes beginning with `FF FE`. The earlier version classified the input as binary and failed to parse it even with a JSONL override. Version 0.1.1 recognizes the UTF-16LE marker while retaining raw byte offsets.

### 在项目根目录复验 · Replay from the project root

以下 PowerShell 命令创建一个随机命名的新文件。请保留回执，方便复查来源。<br>
These PowerShell commands create one new file with a unique name. Save the receipt with the evidence.

```powershell
$src = 'examples/bench-v0.1.0.jsonl'
$dst = 'evidence-' + [guid]::NewGuid().ToString('N') + '.jsonl'
$q = .\spanpaw.exe query $src --where 'size_mib = 2048' --select case,p95_ms,max_peak_mib --max-bytes 480 --max-tokens 180 | ConvertFrom-Json
if ($q.state -ne 'done' -or ($q.items.at.row -join ',') -ne '11,12,13') { throw 'Review the selection before copying.' }
$q.items | ForEach-Object { $_.value }
$receipt = .\spanpaw.exe write $dst --from $src --lines 11-13 --if-source-version $q.version --expect-bytes 862 | ConvertFrom-Json
if ($receipt.committed -ne $true) { throw 'No confirmed copy. Inspect the source and destination.' }
$receipt
.\spanpaw.exe query $dst --encoding $receipt.source.encoding --select case,p95_ms,max_peak_mib
```

| 原行 / Original line | 用例 / Case | P95 ms | Peak MiB |
| ---: | --- | ---: | ---: |
| 11 | cli_first20 | 11.347 | 4.742 |
| 12 | cli_last | 860.241 | 4.781 |
| 13 | cli_tokens | 107.642 | 47.379 |

这里的 JSONL 每行一条记录，三个命中也恰好连续。CSV 可以跨行，不可直接将记录号当作物理行号。复制从第 11 行开始，所以文件头的字节序标记不在片段内。回执里的 `source.encoding` 让下一次调用知道用什么编码打开。

This JSONL has one record per physical line and the three matches are contiguous. CSV records can span lines, so their row numbers cannot be used this way. A slice beginning at line 11 excludes the file's byte order mark. The receipt carries `source.encoding` for the next call.

### 成本与取舍 · Cost and trade-offs

同一份输入、相同的三条结果。用 Python tiktoken 0.14.0 的 `o200k_base` 对模型收到的文本计数。这里比较的是响应内容，未计算提问、命令、工具描述、MCP 外层封装和后续回执。原文件名为 `bench-final.jsonl`。文件名、版本号和换行变化会影响精确计数。

Same input and three selected rows. Python tiktoken 0.14.0 counted returned text with `o200k_base`. This measures output content only. Prompts, commands, tool schemas, MCP wrappers and subsequent receipts are excluded. The original filename was `bench-final.jsonl`. File names, version strings and line endings can change exact counts.

| 返回内容 / Output | UTF-8 bytes | Tokens |
| --- | ---: | ---: |
| 解码后的整份报告 / Full decoded report | 2086 | 886 |
| PowerShell 行号与三个字段 / Custom projected array with locations | 259 | 96 |
| SpanPaw 查询响应 / SpanPaw query response | 398 | 145 |

PowerShell 对照保留了同样的 `at.row` 和 `value`。可直接验证其数组与 `$q.items` 的值相同。<br>
The PowerShell baseline has the same `at.row` and `value` fields as `$q.items`.

```powershell
$i = 0
$rows = Get-Content -LiteralPath $src -Encoding Unicode | ForEach-Object {
    $i++
    $obj = $_ | ConvertFrom-Json
    if ($obj.size_mib -eq 2048) {
        [ordered]@{ at = @{row=$i}; value = [ordered]@{case=$obj.case; p95_ms=$obj.p95_ms; max_peak_mib=$obj.max_peak_mib} }
    }
}
ConvertTo-Json -InputObject @($rows) -Depth 4 -Compress
```

单独返回筛选结果时，PowerShell 数组更短。SpanPaw 多花的 49 个 Token 包含资源名、版本、视图、操作、完成状态和分页信息。需要受限读取、后续复制或版本冲突处理时，我会选择 SpanPaw。快速查代码符号时，`rg` 更直接。

The PowerShell array is shorter for this one-off selection. SpanPaw spends 49 additional tokens on the resource name, version, view, operation, completion state and pagination fields. Those fields help when a bounded read leads to a copy or a version check. For quick symbol lookups, `rg` remains a simpler choice.

### 验收 · Acceptance

`tools/check_interop.py` 通过真实 MCP 客户端查询报告、核对 862 字节、按回执重新读取，并且只修改隔离测试副本以验证旧版本交付会被拒绝。通过这条流程代表这类任务可用了。能否成为日常默认工具，还要观察智能体是否会在没有指定工具的其他任务中主动选它。

`tools/check_interop.py` queries the report through a real MCP client, checks the 862 original bytes, reopens the slice using its receipt and changes only an isolated copy to verify stale writes fail. This establishes readiness for this workflow. Broader adoption calls for observing tool choice on other tasks where the agent is free to choose.

</details>
