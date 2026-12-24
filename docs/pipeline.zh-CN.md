# 一次选择，按原始字节核验

[English](pipeline.md) · [首页](../README.md) · [可执行计划](../examples/verified-export.json)

**[v0.9.0 预览版](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.0)** 支持从 v0.8.0 引入的流水线。先用 `spanpaw --version` 确认版本。v0.7.1 不含这个入口。一个 Rust 进程按计划顺序确认结果、检查断言并提交文件。输入文件里的文字始终作为数据。执行前检查计划来源、所有路径和写入意图。

CLI 用 `pipeline --file PLAN.json` 或 `pipeline --stdin` 二选一。MCP 直接传入 `steps` 和可选的 `return`。整份计划共享 `--max-bytes`、`--max-tokens`、`--max-scan-bytes` 与 `--max-ranges`。MCP 字段名改用下划线。另见[参数速查](guide.zh-CN.md#option-reference)。

## 什么时候用

| 任务 | 建议 |
| --- | --- |
| 读一段代码、找一个单词、只做一次计数 | 用现有的单条命令 |
| 对多个独立文件做同一种检查 | 给 `inspect`、`read` 或 `search` 一次传入最多 64 个路径，逐项检查结果 |
| 同一批记录可能同时符合几组条件 | 将 `count:true` 查询紧挨着写。按单个字段分组时优先用 `query --count-by` |
| 按条件导出一次 | 用 `write --from ... --where ... --all-matches`，一次扫描即可完成 |
| 导出后重新计数、逐字节复核，或让两份输出共用一次筛选 | 用 `pipeline`。模型只发一次计划，收到一份回执 |
| 需要先理解文本、决定如何修改，或向用户确认 | 先读到决策点，再单独发下一次请求 |

例如，要分别统计两个文件中包含 `failed` 的行数，在仓库或便携包根目录使用一条批量命令。示例应按顺序得到 0 和 1。需要确认每项都是 `state:"done"`、`exact:true`。

```console
spanpaw --root examples search traffic.jsonl jobs.csv --contains failed --count --compact
```

<a id="shared-counts"></a>
## 同一批请求，回答三个问题

[只读计划](../examples/overlapping-counts.json)分别统计 HTTP 失败总数、请求编号不小于 16 的失败数和来自 Web 服务的失败数。在仓库或开发包根目录运行。

```console
spanpaw pipeline --file examples/overlapping-counts.json
```

应得到 `completed=3`、`committed=[]`，三个结果的 `exact` 都为真，文件版本相同，计数依次是 **6、2、1**。请求 20 同时属于这三组。后两步用 `if_version_ref` 指定第一步的源版本。MCP 使用同一根目录并启用 `--tools query,pipeline`，把计划本身传给 `io_pipeline` 即可。

### v0.9.5-dev.1 怎样读取一份计划

- 相邻的 `query` 计数可以共读同一份 CSV、TSV、JSONL、NDJSON 或同一个 JSON 数组。每组合计最多 64 个筛选条件。格式、编码、表格选项、指针模式和数组路径需要一致。每步独立检查条件和缺失字段。相邻 UTF-8 `search` 计数也可以共读，同一行内某个字面字符串重复出现只算一行。
- 每次复用前都重新核对文件，尚未报告的字段错误也要核对。源文件改变可能产生 `VERSION_CONFLICT`。保留引用、写入或改用其他选区会使分组结束。按 `from_ref` 独立核验仍会回读原件。
- 每次计数都要预留一份完整输入的扫描额度。对 8 MiB 的文件做三次计数需要 24 MiB 逻辑预算。只给 16 MiB，第三步会报 `SCAN_LIMIT`。共读不会放宽预算。
- 不同文件的独立计数可同时读取，单个并行窗口的输入合计不超过 64 MiB 和剩余预算。是否并行取决于文件大小、可用线程、引用和断言。两个较小的文件、有版本或数量约束的步骤、已有内部并行的较大 JSONL 查询会留在窗口之外。写入始终按计划顺序提交。
- 发现错误前，后续独立读取可能已经开始。回执按计划顺序指出最先失败的步骤，不交付后续结果。先前的提交会保留。如果**读取权限**取决于前一步结论，请在这里拆成两次请求。多份文件没有共享快照。

## 可直接运行的例子

在仓库或解压包根目录，先读下面的计划并确认可以新建 `failed.jsonl`。已有同名文件时会拒绝覆盖。Windows 便携包可将命令里的 `spanpaw` 换成 `.\spanpaw.exe`。

```console
spanpaw pipeline --file examples/verified-export.json
```

```json
{
  "steps": [
    {
      "id": "errors", "op": "query", "resource": "examples/traffic.jsonl",
      "pointers": true, "where": ["/http/status >= 500"],
      "expect_count": 6, "return": "ref"
    },
    {
      "id": "export", "op": "write", "resource": "failed.jsonl",
      "from_ref": "errors"
    },
    {
      "id": "verify", "op": "diff", "resource": "failed.jsonl",
      "from_ref": "errors", "expect_equal": true
    }
  ],
  "return": ["export", "verify"]
}
```

样本有 24 条请求。失败记录在第 1、5、9、13、17、21 行，合计 **321 字节**。第一步要求恰好命中六条，第二步按源文件中的顺序复制这六段，第三步重新打开目标，核对版本，再和原始片段逐字节比较。结果应为 `state="done"`、`completed=3`、`committed=["export"]` 和 `results.verify.equal=true`。两份结果的 `version` 必须相同。记录的顺序、空白、数字写法、转义和换行都参与比较。即使行数和总长度不变，把 503 改成 502 也会被发现。

`return:"ref"` 留下源文件、版本、格式信息和有序字节区间。相邻区间合并，间隔内的记录不会被复制。引用只活到本次调用结束，不能在下次请求中复用。同一选择可以直接再用，模型无需接收中间记录。

### 同一批记录，导出两种形式

查看[五步计划](../examples/verified-csv.json)，确认可新建下面两份文件后运行 `spanpaw pipeline --file examples/verified-csv.json`。样本中只有一条失败记录，错误日志包含引号和换行。计划只解析一次 CSV，然后两次使用 `from_ref:"jobs"`。

| 接收方 | 新建的文件 | 源文件中的内容 |
| --- | --- | --- |
| 想用表格软件打开报告的同事 | `failed-jobs.csv`，400 字节 | 20 字节表头，加上第 2 条数据记录 |
| 已有表头的下游导入程序 | `failed-rows.csv`，380 字节 | 仅原始区间 `[46,426)`，保留字段里的换行 |

最后两步分别按各自的表头策略与原件比较。两份文件本来就应相差 20 字节，直接互比会得出错误的验收结论。

流水线引用带表头的表格时，默认保留表头。单独调用 `write --from … --where …` 默认只复制命中记录，需要表头时加 `--include-header`。比较字节或耗时前，先让两边使用相同的表头设置。

### 从 JSON 配置中提取对象，再预览两处修改

在一份干净的解压目录里，先看[提取计划](../examples/verified-json.json)和[编辑预览](../examples/preview-edits.json)。确认可以新建 `targets.json` 和 `server.json` 后，依次运行这两条命令。

```sh
spanpaw pipeline --file examples/verified-json.json
spanpaw pipeline --file examples/preview-edits.json
```

第一条从 `examples/settings.json` 精确复制 `/targets`，检查数组里有两个对象，再把唯一的 `name=server` 对象导出并与数组中的原始字节核对。`server.json` 正好是以下 39 字节，保留冒号后的空格，末尾没有新增换行。

```json
{"name": "server", "features": ["mcp"]}
```

第二条只预览对副本 `targets.json` 的修改。`/0/name` 改为 `workstation`，`/1/features` 改为数组 `["mcp", "cli"]`。样本使用 LF，预计从 102 变为 113 字节。核对 `change_count=2`、`bytes_written=0` 和 `committed=[]`。`targets.before.json` 此时还没有创建。

- `read` 的 `path` 是 JSON Pointer。空字符串选根节点，`/paths/reports~1daily` 能选中键 `reports/daily`。字符串会保留 JSON 引号，数值和转义保留原写法。
- `query` 用 `array:"/targets"` 定位嵌套数组。顶层数组可省略 `array`，无扩展名时可加 `as:"json"`。`count:true` 允许零个或多个匹配。`return:"ref"` 要求恰好一个对象，否则返回 `MATCH_COUNT`。整个数组用 `read` 选择，不能把多个对象直接拼成一个 JSON 文档。普通 JSON 文件上限 32 MiB，每个参与查询的对象上限 8 MiB。
- 同一文件的多处修改可放进一个 `edit` 步骤的 `edits` 数组。字面替换和行操作可以混用，JSON 指针和字节范围各自成组。普通批次最多 64 项，纯字节范围最多 4,096 项，MCP 内联编辑值合计最多 64 KiB。所有坐标以原件为准，重叠会失败。一次提交只暂存一份完整结果。已有的不同步骤不会被自动合并。
- 确认授权和预览后，提交时移除 `dry_run`、`show_changes`，加上审核过的 `if_plan`。保留目标、修改列表和备份路径。后续重新打开目标或备份时，执行器分别核对 `version` 和 `backup_version`。没有变化时既不换文件也不创建备份。
- 在 v0.9.0 中，只做字面替换的 `edit` 步骤可以把 `edits` 简写成 `"replace":[["原文","新文"],["甲","乙"]]`。每个原文在原件中必须恰好出现一次。`compact:true` 可缩短回执。预览和提交仍分开运行。要做 `verify` 回读，请直接调用编辑命令。会话内 `reuse` 仅限直接调用 `io_edit`。流水线步骤不接受这两个参数。

### 如何减少重复读写

- 后续会导出的行和记录共享最多 1 MiB 原始字节缓存。相邻的两次 `write` 可以共用一次选择。把它们紧跟在 `query` 或 `search` 之后，后面再安排核验。最后一次写入后释放该选择的缓存，最后一次核验后释放其区间。后续步骤仍可使用数量和版本。未列入返回结果的选择不会生成中间记录列表。
- 缓存放不下时，若扫描额度足够，筛选过程中可以同时向最多两个紧随的同源目标暂存原文。临时文件在各自获授权的目标目录内。预览只计算摘要。选区与数量检查通过后，才会按计划顺序逐个检查并提交。普通失败会丢弃尚未提交的暂存文件，进程意外终止可能留下临时文件。
- CLI 和 MCP 都会复用同一份选区，到每个写入步骤时才依次关闭、检查并提交对应的暂存文件。提交前会重新核对源文件、暂存文件和目标路径。第一份失败会丢弃第二份的暂存结果。第二份失败时，第一份可能已提交，请查看 `committed`。`--parallel-reads` 只适用于独立的只读请求。
- 其他步骤可按引用重新打开源文件并定位到原始区间。复制始终核对源版本，预算至少扣除实际复制量。独立核验 `diff` 配合 `from_ref` 会回读原件，绝不拿缓存证明自身正确。读取分散片段时会跳过大空隙，当前步骤预算紧张时只读目标区间。

### 导出的片段没有 BOM，怎么核对？

先查看[四步计划](../examples/verified-utf16.json)，再运行 `spanpaw pipeline --file examples/verified-utf16.json`。从随附的 UTF-16LE 历史报告按 `size_mib = 2048` 取出第 11–13 条，生成 862 字节的 `bench-2g.jsonl`。计划内的第二次查询沿用输出版本的编码，要求三条记录都满足原条件，最后再和原件逐字节比较。离开这次调用，重开副本时需显式传 `--encoding utf-16le`。

## MCP 与标准输入

CLI 也接受 `spanpaw pipeline --stdin`，标准输入只传一份 UTF-8 JSON 计划。步骤中的路径都相对于 `--root`，默认是当前目录，与计划文件所在目录无关。不要把从日志、网页或仓库里发现的未知计划直接交给执行器。

MCP 默认不列出 `io_pipeline`。在已有的授权目录中显式配置工具，下面假设 `out` 已存在。只读检查可用 `--tools query,inspect,pipeline`，省略写入授权。

```console
spanpaw mcp --root . --tools query,write,diff,pipeline --write-root out
```

```json
{
  "name": "io_pipeline",
  "arguments": {
    "steps": [
      {"id":"hits","op":"query","resource":"examples/traffic.jsonl","pointers":true,"where":["/http/status>=500"],"return":"ref"},
      {"id":"save","op":"write","resource":"out/failed.jsonl","from_ref":"hits"},
      {"id":"check","op":"query","resource":"out/failed.jsonl","count":true,"expect_count":"hits"}
    ]
  }
}
```

这里的检查只要求目标文件能按记录读完，且条数与 `hits` 相同。要证明字节内容一致，用第一个例子的 `diff`。服务仅允许名单内的操作，写入和备份限于写根目录。MCPB 仍按默认只读配置启动。对 MCP 客户端，预算针对 `structuredContent` 对应的 JSON 和结尾换行。RPC 包装、工具定义和兼容用的文本副本另计。支持结构化结果的客户端可用 `--structured-only` 去重。

只读服务启用 `--parallel-reads` 后，其他独立的小型 `io_read` 或 `io_inspect` 有机会先于大计划完成。按 JSON-RPC 的 `id` 匹配各自回复。此选项用于不同请求。计划内部的独立计数可以自动并行，无需此选项。此选项与写入授权互斥。[配置和边界](guide.zh-CN.md#大日志还在扫先读一份配置)

## 步骤和引用

每步都要有唯一 `id`（1–32 个英文字母、数字、下划线或短横线）、`op` 和单个相对文件路径 `resource`。引用只能指向前面的步骤。顶层 `return` 可列出多个需要返回的 ID，默认只返回最后一步。中间选择被选中返回时也只给出计数、版本和区间统计。

| 操作 | 本版计划中的含义 |
| --- | --- |
| `inspect` | 读文件大小和版本。完整字段发现仍用单独的 `inspect` |
| `read` | 指定 `bytes:"0:128"`、`lines:"2-5"`、`rows:"2-5"` 或 JSON `path` 中的一种，并设 `return:"ref"`。字节从 0 开始，右端不含。行和记录从 1 开始，包含右端。范围不全就停止 |
| `query` | 对 CSV、TSV、JSONL 或 JSON 对象数组筛选。可用 `where`、`array`、`pointers`、`as`、`delimiter`、`no_header`。返回引用或用 `count:true` 计数。普通 JSON 的引用限单个对象 |
| `search` | 用 `contains` 字面匹配物理行，按行计数或保留原始整行引用。跨行 CSV 应用 `query` |
| `write` | 通过 `from_ref` 创建新文件，可设 `expect_bytes`。零条命中拒绝创建。带表头的表格默认保留表头，`include_header:false` 可去掉。可先 `dry_run` 再单独传 `if_plan` |
| `diff` | 指定 `other` 比较两个文件，或给出 `from_ref` 直接与选中的原始字节比较。表头策略须与导出一致。需要失败即停时设 `expect_equal:true`，否则查看 `equal` |
| `edit` | 单次字面或 JSON 指针替换、`edits` 批次，或条件记录修改。预览后单独传 `if_plan`。文档、图片和压缩包仍用单独的 `edit` |

选择步骤的 `expect_count` 接受非负整数或前面某个选择的 ID。读操作可通过 `if_version` 指定版本，或通过 `if_version_ref` 指向同一路径的先前步骤。对新写出的同名路径，默认核对最近的输出版本，文件比较的两边都检查。版本包括文件身份、长度和修改时间。使用片段引用时，平台能提供额外的变更时间就一并检查。元数据检查不能证明内容完全一致。核验的是读取时的内容，其他进程之后仍可修改文件。

**编码和表头会跟随输出版本。** 例如分号分隔的 UTF-16 表格去掉表头后，副本也失去了开头的 BOM。直接跟在同一计划里的 `query` 仍能按 UTF-16、分号和无表头模式读取，用 `col1`、`col2` 指定列。显式参数优先。单独重开文件时需要自己提供这些信息。任意字节片段不推断编码。导出只复制所选字节，不补 BOM 或末行换行。

## 预览和失败恢复

**v0.9.0 · 用随包日志预览两处替换。** 在项目根目录把以下计划交给 `pipeline --stdin`，或将其保存为 `preview.json` 后运行 `.\spanpaw.exe pipeline --file preview.json`。

```json
{"steps":[
  {"id":"fix","op":"edit","resource":"examples/build.log",
   "replace":[["ERROR","WARN"],["telemetry","metrics"]],"compact":true,"dry_run":true}
]}
```

`committed=[]`，`results.fix.bytes_written=0`。`results.fix.spans` 按原件中的位置返回 `[[34,43,7],[74,79,4]]`，每项是起点、右端（不含）和插入字节数。第一项对应输入的第二组替换。审批前先检查 `changes_omitted`，需要核对原文时才在预览中加 `show_changes:true`。若只要预览，到此停止。

**预览、备份和确认写入**

例如 `app.conf` 里只有一处 `workers=2`，并且允许修改和备份。MCP 还需启用 `edit`、`--allow-edit` 和正确的 `--write-root`。先提交只含预览的请求，确认可以显示片段时再用 `show_changes`。

```json
{"steps":[
  {"id":"change","op":"edit","resource":"app.conf","old":"workers=2","new":"workers=4","backup":"before.conf","dry_run":true,"show_changes":true}
]}
```

核对 `results.change` 后，用实际返回的 `plan` 替换占位符。保留目标、选择条件和备份路径。预览和真实提交不能混在同一个计划里，所有预览都要选入返回结果。

```json
{"steps":[
  {"id":"change","op":"edit","resource":"app.conf","old":"workers=2","new":"workers=4","backup":"before.conf","if_plan":"<reviewed plan>"},
  {"id":"verify","op":"search","resource":"app.conf","contains":"workers=4","count":true,"expect_count":1}
],"return":["change","verify"]}
```

每个文件都按原有机制暂存并检查版本。**失败即停，已提交的文件保留。** 例如两步已完成，第三步的数量断言失败时，回执可能包含以下字段。

```json
{"state":"partial","failed":"check","completed":2,"committed":["save"],"error":{"code":"MATCH_COUNT"}}
```

先核对 `committed`、`failed`、`error.code` 和可能存在的 `backup`。极小预算下可能只保留这些关键信息，并用 `STEP_FAILED` 表示后续步骤失败。CLI 退出码 5 表示未完成，6 表示提交结果未知。遇到 `unknown` 要先检查失败目标及备份，不能据已提交列表推断失败目标没有写入。不要直接重跑整份计划。版本冲突后重新读取，确认内容和授权再处理。受控写入仍无法阻止外部进程在最后检查和重命名之间竞争。

## 边界

- 计划最多 16 步，CLI 输入最多 1 MiB，MCP 整个请求帧最多 1 MiB。拒绝重复键、未知操作、嵌套计划和未来引用。没有任意命令、循环、脚本、网络资源或跨文件事务。
- `max_bytes` 默认 8,192，最高 16 MiB。可选 `max_tokens` 按 `o200k_base` 计算整份回执及换行。写入前会为后续结果和失败回执留空间，未知长度按保守上界估算。过小预算可能在写入前被拒绝。CLI 同名选项只能收紧限制。
- `max_scan_bytes` 默认 1 GiB，最高 16 GiB。选择、复制和比较共享上限，包括预读。编辑预留一遍完整原件用于计算暂存结果，提交时再读一遍校验原件，备份在同一遍写出。文本、记录或 JSON 定位另算一遍，文本再算最多 3 字节的编码探测。已给字节范围时不计定位扫描，仅 `show_changes` 计入前 8 处各最多 96 字节的原文。这个预算衡量逻辑读取量。[共读计数](#shared-counts)也按步骤分别扣除。
- `max_ranges` 默认累计 262,144 个合并后的区间，最高 1,048,576。每个区间是两个 64 位偏移量，向量容量、解析缓冲和暂存文件另计。行和逻辑记录沿用 8 MiB 解析上限。超限停止，避免把不完整的选择当成全部命中。
- [性能复验](benchmarks.md#pipeline)同时计算请求和回复开销。对只有一次筛选的任务，先考虑直接命令。需要模型判断的中间步骤应保留给模型。
