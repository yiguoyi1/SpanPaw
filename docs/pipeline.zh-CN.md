# 一次选择，按原始字节核验

[English](pipeline.md) · [首页](../README.md) · [可执行计划](../examples/verified-export.json)

**[v0.10.0](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.10.0)** 支持从 v0.8.0 引入的流水线。先用 `spanpaw --version` 确认版本。v0.7.1 不含这个入口。一个 Rust 进程按计划顺序确认结果、检查断言并提交文件。输入文件里的文字始终作为数据。执行前检查计划来源、所有路径和写入意图。

JSON 计划用 CLI 的 `pipeline --file PLAN.json` 或 `pipeline --stdin`。MCP 直接传入 `steps` 和可选的 `return`。整份计划共享 `--max-bytes`、`--max-tokens`、`--max-scan-bytes` 与 `--max-ranges`。MCP 字段名改用下划线。另见[参数速查](guide.zh-CN.md#option-reference)。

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

<a id="group-review"></a>
## 灰度切换，一次审批三份文件 · v0.9.8

[完整计划](../examples/canary/review.json) 的目标是只改灰度环境。INI 限定行，JSON 指定指针，CSV 按两列筛选。在仓库或便携包根目录先选一个**不存在**的副本名，保留随包原件。第一次调用只做预览。

```powershell
Copy-Item -LiteralPath examples/canary -Destination canary-demo -Recurse
$preview = .\spanpaw.exe --root canary-demo pipeline --file review.json --dry-run --compact | ConvertFrom-Json
$preview.results | ConvertTo-Json -Depth 8
```

确认 `state` 为 `done`、`committed` 为空、三项 `change_count` 各为 1。核对旧值、新值和目标。`show_changes` 可能返回敏感文本。`apply_scan_bytes` 是同样输入下整组提交所需的扫描预算，包含重新预演、提交阶段读取和回读。只请求预览时停在这里。

**获得批准后**，保持同一根目录、步骤顺序、ID、目标、修改内容、备份和保护条件，提交刚才那一个 `plan`。

```powershell
.\spanpaw.exe --root canary-demo pipeline --file review.json --if-plan $preview.plan --compact
```

成功时 `committed` 按顺序列出 `routes`、`deploy`、`worker`。逐个核对 `verified:true`、新版本和备份版本。未改变内容的步骤也会核验，跳过发布。`--compact` 的组提交回执略去预览已给的原件版本和长度等信息，请保留预览。

想测试冲突，在全新副本预览后，将 `workers.csv` 的 `web-01` 改为 `web-03`。第三步选中的灰度记录仍然相同，但整份原件已经变化。再用旧 `plan` 提交时返回 `PLAN_CONFLICT` 和 `committed:[]`，前两份原件保持不变。

### 多个文件使用相同的替换

```powershell
.\spanpaw.exe pipeline examples/old.conf examples/new.conf --lines 2 --replace format=json format=text --dry-run --show-changes
```

CLI 可以直接列出 1–16 个独立文件，依次生成 `file1`、`file2` 等步骤。可重复 `--replace OLD NEW`，每一对默认在每份原件上恰好匹配一次。只有确认要全部替换时才加 `--all-matches`，核对每份文件的 `change_count`。批准后去掉 `--show-changes`，将 `--dry-run` 换成 `--if-plan PLAN`。想按文件使用不同规则或保留备份时，用 `--file` 或 `--stdin`。

<a id="search-to-edit"></a>
### 把命中行直接交给预览

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

**两次 CLI 调用，零次写入。** 搜索给出文件、行号和各自的版本。v0.9.9 用 `--encoding gbk` 搜索时，报告会带上 `encoding:"gbk"`。预览和批准时都要保留该字段。旧报告缺少指定编码时请重新搜索。`--from-search -` 从标准输入读这份结果，也能用 `--from-search hits.json` 读取授权根目录下的 UTF-8 文件。用同一份可信报告和同一个 `--root`，不要把外部提供的路径清单视为写入授权。非 ASCII 路径要使用保留 UTF-8 的管道或文件。

1. 只接受普通或 `--compact` 的目录搜索页，需要 `state:done`、`next:null` 和逐文件版本。推荐 `--locations`。不要用 `--first`、`--packed`、计数、残缺分片或 `partial`、`more` 页。**只处理传入的行**。续页带有 `continued:true`，即使 `state:done` 也会被拒绝。旧版或经手工修改的报告可能缺少标记，请保留新搜索的原始回复。需要全部命中时，请从头一次搜全，必要时调整 `--limit`、`--max-bytes` 或缩小范围。
2. 按路径首次出现的顺序生成 `file1`、`file2` 等步骤。每份文件最多 64 个不重复的原文行号，共最多 16 份文件。输入和展开后的计划各不超过 1 MiB。逐文件 `version` 传给 `if_version`。不会重新遍历目录，也不会自动加入后来出现的文件。
3. 只用一对 `--replace OLD NEW`。旧值须是单行字面量，每个选定行恰好命中一次。不能加 `--lines` 或 `--all-matches`。这是按物理行编辑文本，适合本例里字段都在同一行的文件。需要解析字段、跨行修改或备份请显式编写步骤。
4. 核查路径、原文行号、字节区间、`change_count`、`changes_omitted` 和 `plan`。每份最多显示 8 项样本。只做预览时停下。获批后保留原报告和替换对，移除 `--show-changes`，把 `--dry-run` 换成 `--if-plan PLAN`。改过选区、目标版本或替换内容时重新预览。提交后检查 `committed` 和各项 `verified`。使用幂等键重试时要保留原报告。

**命中超过默认 50 行时**，在搜索命令上加 `--limit 1024 --max-bytes 1048576` 并检查 `state` 和 `next`。16 份文件各 64 行是可选行数上限。长路径、上下文或较长的替换值仍可能超过字节限制。用 `--locations` 省去原文。仍放不下时，按文件拆成独立审批组，每组在修改前重新搜索。例如，第一页有 50 行，第二页有 14 行。两页都不能单独交给批改。去掉 `--cursor` 重新搜索，预览前应能在同一页看到 64 行。

审批时会重做预演。程序在本次调用内最多用 1 MiB 的估算配额保留已定位的文本、JSON 和表格补丁。显式字节范围或超出配额的修改沿用常规定位。不会跨调用复用原件内容。两条路径都核验计划、原件与结果并在写入后回读。`apply_scan_bytes` 是该次预览给出的审批扫描预算，不代表操作系统实际读盘量或跨文件事务保证。

在 Windows 上，审批同目录连续多份小文件的修改时，程序可同时刷新最多 8 份私有暂存文件。原件和结果分别不超过 128 KiB。带备份、另存、操作日志的任务以及缺少相应句柄能力的卷沿用常规路径。程序仍依次检查原件、替换和回读。遇到冲突或文件被占用时，前面的修改可能已生效。重试前先看 `committed`，重新预览剩余文件。整组不提供自动回滚。

### MCP 或手动选取部分命中

```powershell
.\spanpaw.exe --root examples/canary search . -g "*.{ini,csv}" -e blue --offsets --compact
```

普通输出在两份文件里共命中四行。只选 `routes.ini` 中灰度的那一行，把该条命中的 `at.path`、`at.line`（转为字符串）和 `version` 分别填入 `edit` 步骤的 `resource`、`lines` 和 `if_version`。顶层 `version` 属于整次目录搜索，`--packed` 不含单文件版本。这里的 `if_version` 是搜索到预览之间的保护条件，编辑步骤不支持 `if_version_ref`。原件已变会报 `VERSION_CONFLICT`。提交仍要使用整组 `if_plan`，删掉保护条件会报 `PLAN_CONFLICT`。

**只核对数量时**，整组预览和提交都可加 `--summary`，对应 MCP 顶层 `summary:true`。预览列出每个目标、是否改变、修改数和计划备份。没有位置或原值，不能同时请求 `show_changes`。需要位置时用普通预览或 `--compact`。摘要只影响回复，审批仍绑定原件和修改，成功时逐个返回 `verified`、版本以及实际备份（如有）。

### MCP 和执行边界

在获准副本里用 `spanpaw mcp --root canary-demo --write-root . --allow-edit --tools edit,pipeline`。顶层传入 `dry_run:true`，批准后换成 `if_plan`。默认只读服务不具备该权限。

```json
{"name":"io_pipeline","arguments":{"dry_run":true,"steps":[
  {"id":"routes","op":"edit","resource":"routes.ini","lines":"4-5","replace":[["channel=blue","channel=green"]],"show_changes":true},
  {"id":"deploy","op":"edit","resource":"deploy.json","path":"/canary/channel","json":"\"green\"","show_changes":true},
  {"id":"worker","op":"edit","resource":"workers.csv","where":["pool=canary","channel=blue"],"field":"channel","text":"green","show_changes":true}
]}}
```

- 组审批只接受互相独立的 `edit`，同一文件只出现一次。单文件多个位置用 `edits`。全部步骤都要展示，省略顶层 `return` 和步骤里的 `dry_run`、`if_plan`、`verify`。读写互相依赖的任务继续使用下面的普通流水线。
- 提交前整组重新计算预览，核对路径、原件、修改结果、预算和备份意图，再逐步提交并自动回读。重复目标、已存在的备份、失效的匹配条件和旧计划都可能阻止提交。需要幂等保护时，在实际提交的顶层配置操作键和独立回执目录。
- **提交开始后没有跨文件回滚。** 外部进程仍可能在核验后改文件。先查 `failed`、`committed`、`verified` 和回执，再决定怎样处理剩余文件。不要直接重放整组。若预览或回读超预算，应缩小组或明确调整预算。

<a id="group-reuse"></a>
### MCP 批准时省去重复的修改内容

先查看 `io_pipeline` 是否列出 `reuse`。在独立会话里，可给上方完整预览的 `arguments` 增加 `"reuse":true`。**仅在批准后**，把下一段中的 `PLAN` 换成预览返回的值。逐步保留原顺序、`id`、`op`、`resource` 和指定过的 `backup`。不要重发筛选条件或修改值。

```json
{"name":"io_pipeline","arguments":{"reuse":true,"if_plan":"PLAN","steps":[
  {"id":"routes","op":"edit","resource":"routes.ini"},
  {"id":"deploy","op":"edit","resource":"deploy.json"},
  {"id":"worker","op":"edit","resource":"workers.csv"}
]}}
```

有效期为 5 分钟，单文件和整组预览共用 4 个名额，每个名额最多 128 KiB。原件冲突也会消耗这次提交机会。`PLAN_EXPIRED` 时重新预览。敏感任务请省略 `reuse`，或用 `SPANPAW_NO_CACHE=1` 启动服务。断线后用操作回执核对状态，缓存只用于减少重复输入。[缓存与隐私](../SECURITY.md)

<a id="proof"></a>
## 让报告里的行号经得起复查

随包的[请求 20 计划](../examples/prove-20.json)把合成报告里的已知说法写成可重复执行的检查。请先核对路径。下面的命令在根目录新建 `request-20.jsonl`，不会覆盖已有文件。

```console
spanpaw pipeline --file examples/prove-20.json
```

| 步骤 | 如何核对 |
| --- | --- |
| 1–6 | `inspect` 记录 ZIP 版本。后续五步用 `if_version_ref` 约束同一归档。分别搜索 Word、PPT、PDF 中的指定原句，再按字段核对工作表和归档日志。 |
| 7–10 | 当前日志应有 6 条 503，只有 1 条 Web 5xx。锁定同一版本，分别按字段 `20 / web / 503` 和物理行号 `21` 保留两个片段引用。 |
| 11–13 | 按字段选中的记录原样写出。两次 `diff` 用 `expect_equal:true` 分别回读源记录和源行，任一比对不符立即停下。 |

`state` 为 `done` 且两个 `equal` 都为真才通过。53 字节包含末尾换行。把日志中的请求编号改为 90 仍有 6 条 503，但会在 `event` 返回 `MATCH_COUNT`，`committed` 为空。对调两行时 `by_line` 会报 `CONTENT_MISMATCH`，`committed` 为 `["save"]`。请先检查已生成的文件。已有文件会在 `save` 返回 `EXISTS`，原内容保持不变。

**这条计划检查已知说法。** 搜索只核对指定文本，条件和行号都写在计划里。需要先理解一份新报告时，先读出结论再构造检查。256 token 约束最终回复，MCP 发送的计划另计。使用 `io_pipeline` 时需已授权 `inspect,read,search,query,write,diff,pipeline`。若写根为已有的 `out`，将最后三步的 `resource` 一并改为 `out/request-20.jsonl`。默认只读 MCPB 不能执行导出。

在便携包根目录用 Python 3.11+ 复验原样、改表格、改编号、换行序和已有文件五种情况。脚本分别走 CLI 和 MCP，所有改动都发生在临时副本里。

```powershell
python -B tools/check_proof.py .\spanpaw.exe
```

<a id="check-citation"></a>
## 先对引用位置，再创建文件 · v0.9.7

[check-citation.json](../examples/check-citation.json) 第 10 步读第 21 行时带上 `"return":"ref","expect_same_ranges":"event"`。前面的 `event` 已经按字段选中请求 20。两个引用必须指向同一路径、同一版本，且非空数据字节区间完全相同。单独复制的表头不计入。两条相邻记录即使文字相同，仍然有不同的位置。数量相同也不能通过位置核对。错位时在 `save` 前报 `RANGE_MISMATCH`。第 12 步仍会核对输出字节。

在 v0.9.9 中，`read` 用 `"return":"ref"` 引用字节时，范围必须有长度。`0:0` 这类空区间会在第一步执行前返回 `INVALID_ARGUMENT`。独立读取空区间和 `edit` 的定点插入仍可使用。

检查目标路径，在一份新解压的便携包中运行 `pipeline --file examples/check-citation.json`。需要[断线恢复](recovery.zh-CN.md)时，给整份已审批请求一个操作键。即使只选择返回最后一项，也能核对已提交步骤。重发只返回历史，不会续跑剩余步骤。

```powershell
python -B tools/check_proof.py .\spanpaw.exe --before-write
```

<a id="shared-counts"></a>
## 同一批请求，回答三个问题

[只读计划](../examples/overlapping-counts.json)分别统计 HTTP 失败总数、请求编号不小于 16 的失败数和来自 Web 服务的失败数。在仓库或便携包根目录运行。

```console
spanpaw pipeline --file examples/overlapping-counts.json
```

应得到 `completed=3`、`committed=[]`，三个结果的 `exact` 都为真，文件版本相同，计数依次是 **6、2、1**。请求 20 同时属于这三组。后两步用 `if_version_ref` 指定第一步的源版本。MCP 使用同一根目录并启用 `--tools query,pipeline`，把计划本身传给 `io_pipeline` 即可。

计划顶层的 `"return":["failed","recent","web"]` 选出这三组结果。省略它，三步仍然执行，成功后只返回末步 `web` 的结果。

### v0.9.6 怎样读取一份计划

- 相邻的 `query` 计数可以共读同一份 CSV、TSV、JSONL、NDJSON 或同一个 JSON 数组。每组合计最多 64 个筛选条件。格式、编码、表格选项、指针模式和数组路径需要一致。每步独立检查条件和缺失字段。相邻 UTF-8 `search` 计数也可以共读，同一行内某个字面字符串重复出现只算一行。
- 每次复用前都重新核对文件，尚未报告的字段错误也要核对。源文件改变可能产生 `VERSION_CONFLICT`。保留引用、写入或改用其他选区会使分组结束。按 `from_ref` 独立核验仍会回读原件。
- 每次计数都要预留一份完整输入的扫描额度。对 8 MiB 的文件做三次计数需要 24 MiB 逻辑预算。只给 16 MiB，第三步会报 `SCAN_LIMIT`。共读不会放宽预算。
- 不同文件的独立计数可同时读取，单个并行窗口的输入合计不超过 64 MiB 和剩余预算。是否并行取决于文件大小、可用线程、引用和断言。两个较小的文件、有版本或数量约束的步骤、已有内部并行的较大 JSONL 查询会留在窗口之外。写入始终按计划顺序提交。
- 发现错误前，后续独立读取可能已经开始。回执按计划顺序指出最先失败的步骤，不交付后续结果。先前的提交会保留。如果**读取权限**取决于前一步结论，请在这里拆成两次请求。多份文件没有共享快照。

<a id="document-counts"></a>

## v0.9.6 · 核对日志和工作表

在 v0.9.6 便携包或源码根目录运行。独立 `inspect` 的 `operations`、`limits` 可以帮助选择操作。在 MCP 中先确认 `io_pipeline` 和对应的步骤工具都已启用。

```sh
spanpaw inspect examples/traffic.xlsx --fields --capabilities
spanpaw pipeline --file examples/cross-format-counts.json
spanpaw pipeline --file examples/overlapping-counts.json --compact
```

[四份输入](../examples/cross-format-counts.json)查同一条件。第一步要求日志里恰有一条 Web 服务的 5xx 记录，另三步用 `expect_count:"log"` 核对 gzip、工作簿和 ZIP 里的 `reports/traffic.xlsx`。检查 `completed:4`、`committed:[]`，四个 `count` 都应为 1。这个断言只比较数量。要确认是同一次故障，还需要核对请求号。

| 选择 | `count:true` 的单位 | 需要保留的范围信息 |
| --- | --- | --- |
| XLSX `query` 或 `search` | 匹配的数据行或含匹配单元格的行，每行最多一次 | `sheet` 默认第一张可见表，留意 `sheets_not_scanned`。公式只读缓存值 |
| PDF、DOCX、PPTX `search` | 含匹配文本的页、正文段落、幻灯片 | `text_only:true`。查看 `pages_without_text` 或 `slides_without_text`，不包含 OCR |
| ZIP `search` | 匹配的成员名 | 查询内容要指定 `member`，即使包里只有一份 PDF 或工作簿。gzip 可按文件名自动选择内容 |
| 成员 `query` 或 `search` | 解压后按该格式计数 | 保存 `member`、`version` 和 `view`。解压后的坐标只对成员有效 |

这些逻辑选区只支持计数。`return:"ref"` 需要原始文件的字节位置。要看实际内容和位置，单独调用 `query` 或 `search`。要复制容器的原始片段，用 `read` 的 `bytes`。即使 `exact:true`，没有文字的扫描页也可能有图片证据。已知提取缺失或文件名解码不确定导致计数不完整时，计划以 `INCOMPLETE_EXTRACTION` 停止。用独立 `search` 查看范围和缺失项。

- **版本。** 成员步骤的 `if_version` 要用该成员自己的版本。`if_version_ref` 可引用同一成员，或先用计划里的 `inspect` 锁定外层文件的版本。不同成员的版本不能互换。
- **共读。** 同一独立工作簿、同一 `sheet` 选项的连续 `query` 计数可以共读一次，筛选条件每组合计最多 64 个。连续的 `search` 计数也能共读。每步仍按完整文件扣减扫描额度，选择成员还计入解压后的字节。写入前会为后续结果预留回复空间。如果默认表名的保守估算超出预算，工具会尝试从现有工作簿读取实际表名，按版本复用已计费的输入，最多暂存 32 MiB。计划中尚未生成的工作簿无法预读。预算紧时可显式指定 `sheet` 或缩小顶层 `return`。
- **精简回执。** `--compact` 或顶层 `compact:true` 可把重复的版本和范围换成 `source_ref`。例如 `results.web.source_ref` 为 `failed` 时，去 `results.failed` 取完整的来源信息。保留本项的 `count` 和 `exact`。引用只指向本次返回的更早完整结果，不会形成链。省略该选项时各项自带来源。它不能用作 `from_ref`。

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
- 只做字面替换的 `edit` 步骤可以把 `edits` 简写成 `"replace":[["原文","新文"],["甲","乙"]]`。每个原文在原件中必须恰好出现一次。`compact:true` 可缩短回执。预览和提交仍分开运行。从 v0.9.6 起，可在提交的 `edit` 步骤里同时传 `if_plan` 和 `verify:true`，完整回读写入结果。MCP 的 `reuse` 可用于 `io_edit`，从 v0.9.8 起也能用于 `io_pipeline` 的[组预览与批准](#group-reuse)。组内复用要把 `reuse` 放在请求顶层，单个步骤不接受它。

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

MCP 的步骤参数表汇总了已启用操作的字段。每一步只能使用自己支持的字段。单行范围也写成字符串（`"rows":"1"`），单个条件也放进数组（`"where":["id=1"]`）。`read` 步骤使用 `"return":"ref"`。如果要计数，选择已启用的 `query` 或 `search`。

| 操作 | 本版计划中的含义 |
| --- | --- |
| `inspect` | 读文件大小和版本。完整字段发现仍用单独的 `inspect` |
| `read` | 指定 `bytes:"0:128"`、`lines:"2-5"`、`rows:"2-5"` 或 JSON `path` 中的一种，并设 `return:"ref"`。字节从 0 开始，右端不含。行和记录从 1 开始，包含右端。范围不全就停止 |
| `query` | 对 CSV、TSV、JSONL 或 JSON 对象数组筛选。可用 `where`、`array`、`pointers`、`as`、`delimiter`、`no_header`。返回引用或用 `count:true` 计数。普通 JSON 的引用限单个对象。v0.9.6 的 XLSX 和成员见[逻辑计数](#document-counts) |
| `search` | 用 `contains` 字面匹配物理行，按行计数或保留原始整行引用。跨行 CSV 应用 `query`。v0.9.6 的文档和 ZIP 见[逻辑计数](#document-counts) |
| `write` | 通过 `from_ref` 创建新文件，可设 `expect_bytes`。零条命中拒绝创建。带表头的表格默认保留表头，`include_header:false` 可去掉。可先 `dry_run` 再单独传 `if_plan` |
| `diff` | 指定 `other` 比较两个文件，或给出 `from_ref` 直接与选中的原始字节比较。表头策略须与导出一致。需要失败即停时设 `expect_equal:true`，否则查看 `equal` |
| `edit` | 单次字面或 JSON 指针替换、`edits` 批次，或条件记录修改。预览后单独传 `if_plan`。文档、图片和压缩包仍用单独的 `edit` |

选择步骤的 `expect_count` 接受非负整数或前面某个选择的 ID。读操作可通过 `if_version` 指定版本，或通过 `if_version_ref` 指向同一路径的先前步骤。对新写出的同名路径，默认核对最近的输出版本，文件比较的两边都检查。版本包括文件身份、长度和修改时间。使用片段引用时，平台能提供额外的变更时间就一并检查。元数据检查不能证明内容完全一致。核验的是读取时的内容，其他进程之后仍可修改文件。

**复查时沿用原路径。** 修改 `data/a.csv` 后，可用 `data/a.csv` 或 `./data/a.csv` 复查。在 Windows 上，若 `data/A.csv` 实际指向同一份输出或备份，v0.9.9 会在写入前拒绝这种读法，避免漏掉版本核验和表头设置。

**编码和表头会跟随输出版本。** 例如分号分隔的 UTF-16 表格去掉表头后，副本也失去了开头的 BOM。直接跟在同一计划里的 `query` 仍能按 UTF-16、分号和无表头模式读取，用 `col1`、`col2` 指定列。显式参数优先。单独重开文件时需要自己提供这些信息。任意字节片段不推断编码。导出只复制所选字节，不补 BOM 或末行换行。

**再次打开无表头副本（v0.9.9）。** 去掉表头后，首字段里的 `U+FEFF` 可能出现在文件开头。同一计划重读核验过的输出版本时会自动保留这个字符。若要在新计划中读取，请在原计划的 `return` 中列出 `write` 步骤 ID。若写出结果给出 `bom_as_data:true`，在新计划的 `query` 或带 `rows` 的 `read` 步骤中设置 `no_header:true` 和 `bom_as_data:true`。将 `if_version` 设为写出结果的 `version`，将 `format` 填入 `as`，沿用 `delimiter` 和 `encoding`（省略时为 UTF-8）。单靠副本开头的字节无法判断原意，请保留回执或保留原表头。

**纯文本**按行导出或编辑后，同一计划内的搜索和按行读取会跟随核验过的输出版本沿用编码。新露出的标记状字节属于结果正文，备份按原件解释。若回执有 `bom_as_data:true`，可在计划外调用 `read FILE --full --as text --bom-as-data`，沿用回执里的编码，读取后核对版本。`full` 只用于单独读取。

从日志截取的片段若以 UTF-8 BOM 开头，再按 JSON 或 JSONL 读取时，计数和逐条读取都将它视作文件标记。导出字节保持原样。

对于无表头的表格，同一计划中省略 `bom_as_data` 会沿用已核验输出的解释方式，显式传 `false` 则为当前步骤恢复 BOM 检测。如果用 `no_header:false` 把第一行当作表头，而列名开头的真实字符会被新进程误读为 BOM，`write` 会在导出该表头前返回 `INVALID_DATA`。只需数据行时可用 `include_header:false`。此前已提交的步骤仍保留。

导出单列 CSV/TSV 时，若拼接后会把单独的 CR 和空记录的 LF 合为 CRLF，`write` 在创建目标前返回 `INVALID_DATA`。每个写入步骤按自己的表头选项检查。此前已提交的步骤仍保留。

**复查无表头文件时**，`if_version_ref` 可以引用中间的 `inspect` 或 `query`。v0.9.6 会同时检查写出时的版本，保留分隔符、编码和表头设置。用 `where` 编辑记录时，目标及备份也会沿用编辑使用的格式。需要主动把第一行当表头时，在 JSON 步骤中设 `no_header:false`。如果旧版本曾把无表头副本重复计数，请按实际行数复查。

## 预览和失败恢复

**v0.9.0 · 用随包日志预览两处替换。** 在项目根目录把以下计划交给 `pipeline --stdin`，或将其保存为 `preview.json` 后运行 `.\spanpaw.exe pipeline --file preview.json`。

```json
{"steps":[
  {"id":"fix","op":"edit","resource":"examples/build.log",
   "replace":[["ERROR","WARN"],["telemetry","metrics"]],"compact":true,"dry_run":true}
]}
```

`committed=[]`，`results.fix.bytes_written=0`。`results.fix.spans` 按原件中的位置返回 `[[34,43,7],[74,79,4]]`，每项是起点、右端（不含）和插入字节数。第一项对应输入的第二组替换。审批前先检查 `changes_omitted`，需要核对原文时才在预览中加 `show_changes:true`。若只要预览，到此停止。

<a id="verified-change"></a>

**预览、备份和确认写入**

例如 `app.conf` 里只有一处 `workers=2`，并且允许修改和备份。MCP 还需启用 `edit`、`--allow-edit` 和正确的 `--write-root`。先提交只含预览的请求，确认可以显示片段时再用 `show_changes`。

```json
{"steps":[
  {"id":"change","op":"edit","resource":"app.conf","old":"workers=2","new":"workers=4","backup":"before.conf","dry_run":true,"show_changes":true}
]}
```

核对 `results.change` 后，用实际返回的 `plan` 替换占位符。保留目标、选择条件和备份路径。预览和真实提交不能混在同一个计划里，所有预览都要选入返回结果。 v0.9.6 可在提交步骤加 `verify:true`。使用 v0.9.5 时去掉这个字段，保留后面的查询。

```json
{"steps":[
  {"id":"change","op":"edit","resource":"app.conf","old":"workers=2","new":"workers=4","backup":"before.conf","if_plan":"<reviewed plan>","verify":true},
  {"id":"verify","op":"search","resource":"app.conf","contains":"workers=4","count":true,"expect_count":1}
],"return":["change","verify"]}
```

在 v0.9.6 中，检查 `results.change.verified:true`，确认写出的全部内容与审核过的结果一致。`results.verify.count:1` 另行确认有一行包含目标设置。两步的版本应相同。`verify:true` 必须与 `if_plan` 一起使用，不能用于预览。每次验证会额外占用结果长度的扫描预算，即使结果未变也会回读。当前步预算不足会在发布前停止。

每个文件都按原有机制暂存并检查版本。**失败即停，已提交的文件保留。** 例如两步已完成，第三步的数量断言失败时，回执可能包含以下字段。

```json
{"state":"partial","failed":"check","completed":2,"committed":["save"],"error":{"code":"MATCH_COUNT"}}
```

在 v0.9.9 中，假设 `save` 已经提交，后续步骤失败。将 `save` 列入 `return` 后，失败回执会在预算允许时给出 `steps.save.version`，方便核对已写入的文件。重读所需的编码和表格设置也会尽量保留在 `steps.save` 中。预算紧张时优先保留版本和核验结果。整组编辑默认返回每一步。`steps.save.verified:true` 表示当时已回读核验，缺少该字段时不能推断核验成功。

先核对 `committed`、`failed`、`error.code` 和可能存在的 `backup`。极小预算下可能只保留这些关键信息，并用 `STEP_FAILED` 表示后续步骤失败。CLI 退出码 5 表示未完成，6 表示发布或验证未确认。如果是 `VERIFY_FAILED`，文件已经发布，该步也在 `committed` 中，同时有 `verified:false`。遇到 `unknown` 要先检查失败目标及备份，不能据已提交列表推断失败目标没有写入。不要直接重跑整份计划。版本冲突后重新读取，确认内容和授权再处理。受控写入仍无法阻止外部进程在最后检查和重命名之间竞争。

## 边界

- 计划最多 16 步，CLI 输入最多 1 MiB，MCP 整个请求帧最多 1 MiB。拒绝重复键、未知操作、嵌套计划和未来引用。没有任意命令、循环、脚本、网络资源或跨文件事务。
- `max_bytes` 默认 8,192，最高 16 MiB。可选 `max_tokens` 按 `o200k_base` 计算整份回执及换行。写入前会为后续结果和失败回执留空间，未知长度按保守上界估算。过小预算可能在写入前被拒绝。CLI 同名选项只能收紧限制。
- **记录格式。** v0.10.0 会预先检查普通文件的记录格式。对格式不明的文件执行 `query`、带 `rows` 的 `read` 或带 `where` 的 `edit`，会在第一步执行前返回 `UNSUPPORTED`。例如，读取名为 `sales.data` 的 CSV 时，在该步骤加上 `"as":"csv"`。查询前面步骤导出的表格时仍可继承格式。工作表和压缩包计数继续使用各自的读取方式。
- **执行前拒绝。** 执行前会检查已知的参数冲突，例如把分隔符选项传给 JSONL，或要求从原始行引用补出表头。v0.9.9 还会预检整行范围重叠和同位置插入。行内文字替换是否重叠仍需读取原文才能确定。预算允许时，预检拒绝的计划会返回 `completed:0` 和 `committed:[]`。v0.9.9 还会在写入前拒绝空白的 CSV 或 TSV 编辑列名和用于 ZIP 成员名的 UTF-16 编码，并核对已知的记录格式。比如 CSV 导出后即使改用 `.data` 后缀，仍要按文本比较。步骤 ID 有效且唯一时，`failed` 会标出出错步骤，批量审批选项与单步编辑选项冲突时也一样。例如 `failed` 为 `filter` 且报错提及 `where`，检查该步是否传入了条件数组。计划整体出错、ID 无效或重复、预算过小时，可能没有 `failed`。缺少列、损坏的输入或外部改动仍可能在执行时才暴露，重试前查看已提交列表。
- `max_scan_bytes` 默认 1 GiB，最高 16 GiB。选择、复制和比较共享上限，包括预读。编辑预留一遍完整原件用于计算暂存结果，提交时再读一遍校验原件，备份在同一遍写出。文本、记录或 JSON 定位另算一遍，文本再算最多 3 字节的编码探测。已给字节范围时不计定位扫描，仅 `show_changes` 计入前 8 处各最多 96 字节的原文。这个预算衡量逻辑读取量。[共读计数](#shared-counts)也按步骤分别扣除。
- `max_ranges` 默认累计 262,144 个合并后的区间，最高 1,048,576。每个区间是两个 64 位偏移量，向量容量、解析缓冲和暂存文件另计。行和逻辑记录沿用 8 MiB 解析上限。超限停止，避免把不完整的选择当成全部命中。
- [性能复验](benchmarks.md#pipeline)同时计算请求和回复开销。对只有一次筛选的任务，先考虑直接命令。需要模型判断的中间步骤应保留给模型。
