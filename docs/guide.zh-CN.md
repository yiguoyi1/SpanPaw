# SpanPaw 使用指南

[English](guide.md) · [项目首页](../README.md) · [常用工具实测](tool-comparison.zh-CN.md)

SpanPaw 用同一套选择器读取本地文件、目录和标准流。CLI 按命令运行，MCP 复用常驻进程。基础读写无需模型密钥、外部服务或 Python。

## 从手上的任务开始

已知文件和位置时，直接给出选区。表格列名或文件能力不确定时，先问 `inspect`。如果只想照着跑一遍，下面的[五分钟试用](#first-run)从一份六行日志开始。

| 你手上有什么 | 先做什么 |
| --- | --- |
| 路径、页码、单元格或一组文件 | [按位置读](#positions)。原始内容和文档正文见[完整读取](#whole)。 |
| 报错关键词或一组源码 | [查目录](#tree)，记录每条命中的文件版本。需要改动时[只改命中行](#matched-lines)。 |
| 归档、工作簿、配置或表格 | [选成员与工作表](#documents)，再[看字段、筛选、分组](#fields)或[复制原文](#copy-records)。 |
| 输出放不下，或文件还在增长 | [普通分页与预算](#paging)用 `next`。轮询[新增日志](#log-polling)用 `checkpoint`。 |
| 需要修改、另存或恢复 | [预览到恢复](#guarded-edits) · [文档和图片编辑](#document-edits) · [整组审批](pipeline.zh-CN.md#group-review) · [断线后核验](recovery.zh-CN.md) |
| 接入 AI 助手 | [最小授权](#mcp) · [交付示例](agent-use.md) · [错误和恢复](#states) · [命令与参数速查](#option-reference) |

更多[按任务组织的完整命令](recipes.zh-CN.md)包括无表头 CSV、Notebook、扫描 PDF、乱码、部分结果和二进制校验。

<details>
<summary>使用旧版本时，怎样判断某个功能是否可用？</summary>

| 先检查 `spanpaw --version` | 可用入口 |
| --- | --- |
| [v0.7.1 旧预览版](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.7.1) | CLI、只读 MCP、可授权的写入和编辑。Agent 帮助有 15 个模板 |
| [v0.8.0](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.8.0) | 新增[流水线与原文核验](pipeline.zh-CN.md)和可选的只读并发 |
| [v0.9.0 预览版](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.0) | 新增打包读取和查询、多处字面替换、MCP 审批参数复用和编辑回读核验。Agent 速查有 16 个模板 |
| [v0.9.5 正式版](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.5) | [日志增量读取与可选的直接追加](#log-polling)、支持时用块克隆暂存等长修改、[多组计数共读](pipeline.zh-CN.md#shared-counts)。Agent 速查有 18 个模板 |
| [v0.9.6 正式版](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.6) | 用 `inspect --capabilities` 查可用操作，跨日志、文档和压缩包[核对计数](pipeline.zh-CN.md#document-counts)，编辑后回读验证，保留无表头副本的格式 |
| [v0.9.7](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.7) | [写入前核对引用位置](pipeline.zh-CN.md#check-citation)，[断线后查回执](recovery.zh-CN.md)，用 `status` 或 `io_status` 核对目标 |
| [v0.9.8](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.8) | 用 `search --glob` 在目录中定位源码，按原件行号批量替换，用[一份计划审批多文件修改](pipeline.zh-CN.md#group-review)并自动回读 |
| [v0.9.9](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.9) | 用坐标读取 ZIP 中的文档，按原始字节导出记录后凭回执重读。用 `help --agent query --where` 单独查询筛选语法。 |
| [v0.10.0](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.10.0) | 流水线先检查记录格式，再执行写入。回复受限时，用原操作键查询[回执](recovery.zh-CN.md)中的错误原因和提交状态。 |

</details>

## Agent 首次使用

便携包里用 PowerShell 执行。需要了解用法时先看前两条。接入客户端时只需运行最后一条，它会打印含本机路径的配置。

```powershell
.\spanpaw.exe help --agent
.\spanpaw.exe help read
.\spanpaw.exe mcp --root examples --print-config --client codex
```

CLI 从当前目录解析路径，可用 `--root DIR` 限定范围。MCP 从授权目录解析路径。上面的配置中，`examples/traffic.xlsx` 对应 `traffic.xlsx`。配置更新后请重启服务。请先阅读[修改和恢复](#guarded-edits)，再授权写入。

先看 `state`。普通页面返回 `more` 时，保持选区不变，把 `next` 原样传给 `--cursor`。轮询追加日志时，即使返回 `more` 也用 `checkpoint` 继续。报告零命中前，核对所选范围、遗漏和 `exact`。`partial` 只能说明已检查的部分。更多[实操示例](agent-use.md)。

**同一个版本号该用在哪？** 目录搜索的顶层 `version` 表示整组候选文件。编辑一份文件时，用该命中项的 `version`。从位置复制原文时用 `--if-source-version`，替换目标时用 `--if-version`。需要防止源文件在审批期间变化时，保留原参数并提交 `--if-plan`。

按参数查命令可跳到[命令与参数速查](#option-reference)。

<a id="first-run"></a>

## 五分钟试用

在包含 `spanpaw.exe` 和 `examples` 的目录打开 PowerShell。下文所有路径默认相对于当前目录。

在 Windows 源码仓库中，先用 `cargo build --release --locked` 构建，将示例里的 `.\spanpaw.exe` 换成 `.\target\release\spanpaw.exe`。macOS 和 Linux 默认的构建路径为 `./target/release/spanpaw`。直接使用 `spanpaw` 命令需要在 `PATH` 上有可信的程序。

```powershell
.\spanpaw.exe --version
.\spanpaw.exe inspect examples/build.log
.\spanpaw.exe search examples/build.log --contains 'error[E0308]'
.\spanpaw.exe read examples/build.log --lines 3-5 --max-bytes 512
```

<p align="center">
<picture>
  <source media="(max-width: 760px)" srcset="../examples/brand/spanpaw-mobile.svg">
  <img src="../examples/brand/spanpaw-match.svg" width="100%" alt="示例日志第 4 行出现 ERROR，原文字节范围为 [74, 140)，共 66 字节。">
</picture>
</p>

命中项的 `at.line` 为 4。查看 `items` 中的 `value` 即可获取上下文。需要将这些行交给另一个程序时，可直接从源文件复制，保留原始换行。

以下操作会新建目录和文件。只读试用到此即可。

```powershell
$src = .\spanpaw.exe inspect examples/build.log | ConvertFrom-Json
.\spanpaw.exe write incident --kind directory
.\spanpaw.exe write incident/context.log --from examples/build.log --lines 3-5 --if-source-version $src.version
.\spanpaw.exe write incident/diagnostic.bin --from examples/diagnostic.bin --expect-bytes 20
```

每次新建独立提交。请使用新目录名重复试验。同名目标会返回 `EXISTS`。如果日志在检查和复制之间发生了可检测的变化，写入 `incident/context.log` 时就会报告版本冲突。

<a id="positions"></a>

## 选择资源和位置

用 `--root DIR` 指定根目录。路径中不能含有 `..` 这一层，请直接填写解析后的本地路径。CLI 也接受根目录内的绝对路径。`-` 表示标准流，`./-` 表示名为短横线的文件。`inspect -` 只报告能力，不读取输入。

**第一次调用怎么选？** 知道位置就直接读。读一个 JSON 值用 `read examples/settings.json --path /targets/0/name`，得到 `desktop`。统计同一数组的记录用 `query examples/settings.json --array /targets --count`，得到 `2`。MCP 用 `resource` 传文件名，`path` 和 `array` 都指向文件内部。未知表头才需要先查 `inspect --fields`。

<details>
<summary>v0.10.0 的简写和重试方式</summary>

- `search examples/build.log -e ERROR --first` 返回第 4 行。位置参数都表示输入路径。搜索文字用 `-e` 或 `--contains` 指定，即使文字恰好与文件同名也一样。搜索目录还要加 `--glob`。查找形似选项的文字用等号连接。比如 `--contains=--line=4` 查找字面量 `--line=4`。单独的 `--line=4` 则指定第 4 行。
- 只读命令中，支持的 `--lines`、`--rows`、`--pages`、`--paragraphs`、`--slides`、`--cells` 可用单数形式，例如 `read examples/incident.pdf --page 2`。`inspect --compact` 保留版本与覆盖信息，批量调用仍保留各项路径。
- 直接调用 MCP 只读工具时，单个行、记录、页、段落或幻灯片可用正整数。`4` 和 `4.0` 指向同一位置，非整数会被拒绝。范围仍用字符串。`io_query` 可传 `{"resource":"examples/jobs.csv","where":"status=failed","select":["job","code"]}`，第 2 条记录是 `build-cli`、`E0308`。多个条件用数组。`select` 始终用数组，列名里的空格和逗号原样保留，例如 `["cost,usd"]`。写入、编辑和流水线仍按原接口传参。
- 直接读取或搜索时，`--cells Requests!C22` 可原样使用 Excel 坐标，也支持 `$C$22` 和 `'O''Brien Q1'!$A$1:$D$8`。给命令行传含 `$` 的位置时用单引号保护，例如 `--cells 'Requests!$C$22'`。同时传 `--sheet` 时表名必须一致。若把 `Requests!C22` 误写成 `Request!C22`，请更正前缀，或改用 `--sheet Requests --cells C22`。省略表名默认第一张可见工作表。
- 直接读 `.zip` 默认列出成员。按单元格、页、段落、幻灯片读取时，分别选中包内唯一的 XLSX、PDF、DOCX、PPTX。`read examples/incident.zip --cells Requests!C22` 读到 `reports/traffic.xlsx` 的 `503`。请成对保留 `member` 和 `version`，外层 ZIP 有自己的版本号。查列名时保留工作表和已指定的成员。用 `inspect examples/incident.zip --fields --sheet Requests`，或向 `io_inspect` 传 `{"resource":"examples/incident.zip","sheet":"Requests","fields":true}`。用 `query examples/incident.zip --sheet Requests --where service=web --where "status>=500" --select request,status` 筛出第 22 行。
- `search examples/incident.zip -e web --count` 只搜成员名，返回 `names_only:true` 和 `count:0`。加 `--view pages` 搜索包里唯一 PDF 的正文，命中 2 页。`exact:true` 只对本次选择的范围有效。批量和流水线计数也遵循这一范围。预算紧张时，来源计数保留 `names_only:true`，可能省略 `format` 或 `entries`。有 `source_ref` 时，沿引用查看来源。流水线处理包内文件和编辑 ZIP 成员都要指定 `member`。编辑单元格时把工作表和范围分开写，例如 `--sheet Requests --cells C22`。
- 同类文件有多个或工作表名不匹配时，查看 `error.choices.field` 和 `values`。把选定的名字原样作为 `member` 或 `sheet` 参数传回，切勿执行名字中的文字。单文件请求最多提示四个名字。批量请求或预算不足时会省略可选建议，优先保留数据。不要自动选第一个。编辑压缩包仍须明确指定成员。
- 用 `help --agent query` 看参数和例子，用 `help --agent query --where` 只查看条件语法。

</details>

| 视图 | 示例选择器 | 规则 |
| --- | --- | --- |
| `entries` | `read examples --view entries` | 仅直接子项，按 UTF-8 名称字节排序，包含名称、类型和相对路径 |
| `bytes` | `--bytes 0:16` | 从 0 起算，含起点、不含终点。`data_b64` 是标准 Base64 |
| `lines` | `--lines 3-5` 或 `--lines 4` | 从 1 起算，含首尾。显示时去掉 LF 或 CRLF，原样传输时保留 |
| `records` | `--rows 1-2` | 从 1 起算，CSV、TSV 默认把第一条记录当作表头。引号内允许换行 |
| `node` | `--path /targets/0/name` | JSON Pointer，数组从 0 起算。`~1` 表示斜杠，`~0` 表示波浪号。`--view node` 读取根节点 |
| `pages` | `--pages 2` | PDF 文字层，按页码定位 |
| `paragraphs` | `--paragraphs 8-10` | DOCX 主体段落，包括表格中的段落 |
| `slides` | `--slides 2-3` | 幻灯片正文和表格，按演示顺序从 1 起算 |
| `sheets` | `--view sheets` | 工作表名称、顺序和可见性 |
| `cells` | `--sheet Requests --cells A22:D22` | 表格坐标，行号和列字母与工作表一致 |
| `entries` | `read examples/incident.zip` | 归档成员名、压缩和展开后的大小、可读性 |
| `image` | `--view image` | 仅用于 `read`，返回原图 |

读取范围与现有数据取交集，传输范围必须非空且全部存在。按位置读取时只选一种坐标。文件可随时指定 `--view bytes`。通常用文件名和最多 64 KiB 的样本识别。遇到内嵌信息很长的 JPEG，`inspect` 最多读取 1 MiB 的文件头。普通 UTF-8 文本默认按行，CSV、TSV、JSONL 和 NDJSON 默认按记录。普通 JSON 默认按行，选择 `--path` 时解析文档。`--as text|binary|json|jsonl|csv|tsv` 可以指定格式。标准输入默认按字节。

文本视图支持 UTF-8 和带字节序标记的 UTF-16LE、UTF-16BE。`inspect` 会报告文件编码。没有标记的 UTF-16 可指定 `--encoding utf-16le` 或 `--encoding utf-16be`。显式指定的编码与文件标记冲突时会报错。文本视图省略开头的标记，字节视图、扫描上限和传输位置仍以原文件字节为准。按行复制的回执会附带 `source.lines` 和 `source.encoding`，从中间截取的片段可用回执里的编码重新打开。参见[真实报告复验](agent-use.md)。 旧编码请明确传 `--encoding gbk`、`--encoding gb18030` 或 `--encoding windows-1252`。不猜测本地代码页。不可无损解码时，改用字节视图。

**文件开头也可能是正文。** 例如“锘考”的 GBK 编码以 `EF BB BF` 开头，与 UTF-8 的 BOM 相同。若纯文本写入、编辑或按行导出的回执有 `bom_as_data:true`，这个 GBK 例子可用 `spanpaw read output.txt --full --as text --bom-as-data --encoding gbk` 重读。实际以回执的 `encoding` 或 `source.encoding` 为准，省略时用 UTF-8。翻页时保留这些选项。读取普通文件后，核对返回的 `version` 与写出回执一致。读取压缩包里的原文还要指定 `--member`。缺少回执且来源不明时，先查看原始字节。此选项不会改变后续 `edit` 对文件开头的解释。

```powershell
.\spanpaw.exe read examples/settings.json --path /paths/reports~1daily
.\spanpaw.exe sample examples/traces.jsonl --limit 2
.\spanpaw.exe query examples/metrics.csv --where 'p95_ms >= 200' --where 'region = ap' --select name,p95_ms
.\spanpaw.exe search examples/metrics.csv --view records --contains 'index, compact'
.\spanpaw.exe diff examples/old.conf examples/new.conf --view lines
```

- `sample` 从起点顺序取样。对普通文本，`search` 默认逐行查找区分大小写的字面字符串。记录搜索匹配解码后的字段值。
- `query` 支持 XLSX、CSV、TSV、JSONL 对象和普通 JSON 对象数组。先判断全部 `--where` 条件，再由 `--select` 决定返回哪些字段。有表头时，CSV 和 TSV 的列名须非空且唯一。每条 JSONL 记录须为有效 JSON。
- 字符串条件会去掉字段名和比较值两端的空白。`--where 'tag= ok '` 匹配 `ok`，外层引号只负责把参数交给命令行。要匹配前后各带一个空格的值，在 MCP 或 Pipeline 的 `query` 中用 `"where":[{"field":"tag","op":"=","value":" ok "}]`。
- `diff` 默认按字节比较，也支持按行比较。按位置配对，插入一行可能影响后续所有结果。行比较忽略 LF 和 CRLF 的差异。二进制差异使用 `left_b64` 和 `right_b64`。比较一个双方都有的字节需要 2 字节扫描额度。跨页分片保持同一范围。若新扫描上限不足以重读原差异段，会返回 `partial`。0.3.0 的字节差异分片游标缺少长度，请从头比较。
- 单独调用 `diff` 或 `io_diff`，从第一页开始核对。只有各页 `items` 均为空且末页 `state` 为 `done`，才能判定所选范围在当前视图下一致。`partial` 表示检查未完成。流水线的 `diff` 步骤直接给出 `equal`。
- 对比零散的字节差异时用 `diff a.bin b.bin --packed --compact`。`at.offsets` 给出从 0 起算的绝对位置。两侧 Base64 解码后按同一索引逐一对应。例如偏移 `[0,2,4]` 只代表三个字节。遇到连续变化或单侧文件先结束时仍返回 `at.start`、`at.end` 的半开区间。先重组 `fragment` 再解释差异。续读时保留 `--packed`。

### 读很多行，行号只写一次 · v0.9.0

```powershell
.\spanpaw.exe read examples/build.log --lines 2-4 --packed --compact
.\spanpaw.exe search examples/build.log --contains ERROR --offsets --packed --compact
.\spanpaw.exe query examples/traffic.jsonl --pointers --select request,/http/status,service --packed --compact
```

- 正向读行且未要求字节位置时，第一页从 `first_line` 开始。这里是 2，加上从零开始的数组下标，`items[2]` 的编译错误就在第 4 行。空行也占一个位置。读取结束且没有结果时 `first_line:null`。
- 其他布局按 `columns` 解读。搜索结果可以跳行，逆序行带 `from_end` 和字节范围。查询首项 `[1,[0,503,"api"]]` 对应源数据第 1 行，内层数组按 `value_fields` 排列。缺字段时保留带键的对象，能分清字段缺失和显式的 JSON `null`。
- 续读时保持 `packed` 和 `compact` 不变。分片的 JSON 字符串或数组要拼完整再解析。若翻页时遇到 `BUDGET_TOO_SMALL`，保留已有片段。在允许提高预算时，沿用本次请求的游标和选取条件重试。更换输出字段后要从头读取。只需要总数用 `--count`。只读一条短记录、片段、上下文、完整文件或文档位置时，省去打包。字节差异的 `--packed` 有自己的布局。

搜索也可将多次命中的行和字节位置一起打包。上例的 `columns` 为 `["line","start","end","value"]`。首项的前三个值是 `[4,74,140]`。区间 `[74,140)` 覆盖第 4 行和行尾，`value` 仅含正文。要看命中附近的几个字符或上下文，去掉 `--packed` 后用 `--snippet` 或 `--first --context`。

<a id="whole"></a>

### 读完整原文，还是提取文档里的文字？

| 想得到的结果 | 命令 | 检查结果 |
| --- | --- | --- |
| 还原小文件，包括空格和结尾换行 | `spanpaw read examples/traffic.jsonl --full --compact` | 一次读完 1,286 字节，`text` 包含全部 24 条记录 |
| 读 Word 表格中连续三格 | `spanpaw read examples/incident.docx --paragraphs 8-10` | 三段原文分别为 `api`、`3`、`0, 4, 8` |
| 核实 PDF 的第 2 页 | `spanpaw read examples/incident.pdf --pages 2` | `at.page` 为 2，正文提到第 21 行的请求 20 |
| 只找页码 | `spanpaw search examples/incident.pdf --contains 'Request 20' --locations` | 只返回命中的逻辑位置 |
| 查看图片信息 | `spanpaw inspect examples/brand/spanpaw-cover.png` | `image/png`，2172 × 724，回复不含像素 |

**从头读到尾。** `read --full` 和 `io_read` 的 `full:true` 从文件起点开始，保留空行、引号、制表符和原有换行。每页只有一个 `text` 或 `data_b64`，没有逐行的 `items`。`start`、`end` 表示原文件的字节区间，前闭后开。`size_bytes` 是原始总长度。先检查 `state`，再处理结果。

1. 文本直接按顺序拼接 `text`。开头的字节序标记会单独报告 `bom:true`，不混入文字。若要还原字节，只在第一页按 `encoding` 补回标记，并以原编码保存各段。二进制逐页解码 `data_b64` 后拼接字节。
2. 遇到 `more`，保持 `--full` 与其他选项，将 `next` 作为 `--cursor` 传回。核对相邻 `end` 和 `start` 相等、版本一致。本地文件应从 0 读到 `size_bytes`，并且最后一页为 `done`。`partial` 表示未读完。标准流不能续读，若需要重试请先在授权目录保存一份。
3. 默认每页 32 KiB，可用 `--max-bytes` 和 `--max-tokens` 改小或放大。此模式不受单行 8 MiB 限制，不与范围、条数、视图或记录选项混用。需要强制格式时用 `--as text` 或 `--as binary`。只需完整原始字节时，`spanpaw write - --from FILE` 直接写标准输出，或指定新文件名在本地保存。

**按页或段落读取。** `read`、`sample` 和 `search` 对 `.pdf` 默认用 `pages`，对 `.docx` 默认用 `paragraphs`。读取时可以显式选 `--view pages` 或 `--view paragraphs`，也可用上表的范围。编号从 1 开始，两端都包含。MCP 的 `io_search` 仅在 `lines`、`records`、`slides` 视图支持 `range`。要限定 PDF 页码或 Word 段落号，用 `io_read` 的 `pages` 或 `paragraphs`。`search --count` 统计命中的页数或段落数，同一页内的多次出现计一次。文档位置不对应容器内的字节区间，不能用 `--offsets` 定位。读取全部可提取文字时省略范围并续读到 `done`。对 PDF 或 DOCX 使用 `--full` 得到原始二进制文件。

- `text_only:true` 标明提取范围。PDF 的 `page_count` 是文件页数。`no_text:true` 表示本页未提取到文字。计数或无匹配结果中的 `pages_without_text` 会提示有多少页没有文字可供检索。扫描件、字体映射和多栏排版都会影响结果。没有命中时仍可能需要 OCR 或人工看图。
- **PDF 上下标**（v0.9.5）。如果原文用普通数字 `3` 抬高排在 `m` 右侧，可以连续读取和搜索 `m3/h`。原字符为 `³` 时仍用 `m³/h` 搜索。跨栏或回到行首时仍按较严格的规则判断换行。重要单位和公式请对照原页。
- Word 读取 `word/document.xml` 中的主文档，包含按顺序出现的表格单元格段落和空段落。`story:"main"` 和 `paragraph_count` 说明范围。页眉页脚、批注、文本框和删除内容不在其中。标为删除的行和单元格不计入段落号，搜索也会跳过。待确认的插入内容仍可见。不会打开 Word 或执行宏。
- 单个 PDF、DOCX 及解压后的主 XML 上限各为 32 MiB，单页或单段文字上限 8 MiB，最多 10,000 页或 200,000 段。加密文档、旧版 `.doc` 和精确排版请用专用工具。选一页也需要解析容器。处理来历不明的文档时使用操作系统隔离。

**按需发送原图。** `inspect` 读取 JPEG、PNG、GIF、WebP 或 BMP 的文件头，报告格式、MIME 类型及存储的宽高。它不校验完整像素，也不应用 EXIF 旋转。只在需要看图且允许共享时用 `read FILE --view image`。CLI 返回一次 `data_b64`，MCP 在 `content` 中传一个图像块，`structuredContent` 只含元数据。客户端和模型需要支持该格式。原图可能包含定位信息，此模式保留原始字节。上限为 6,400 万像素，默认 4 MiB 按含 Base64 的 CLI JSON 加换行计算，超限会报错，不发送半张图。显式 token 限额也以此 JSON 为准，和视觉模型实际计费的图像 token 无对应关系。

**控制视觉输入。** `read photo.jpg --max-edge 480` 校正方向、移除元数据，返回最长边不超过 480 像素的静态预览。参数范围 1–8192，不放大，预算不足时可进一步缩小。`width`、`height`、`image_bytes` 指最终结果，`source_width`、`source_height`、`size_bytes` 指原图。输入上限 32 MiB。预览出错时先看尺寸和回复上限。不要自动升级为原图。

**识别图片和扫描件。** 显式使用 `read photo.jpg --ocr` 或 `read scan.pdf --ocr --pages 2-4`。识别结果会标注 `engine`、`language` 和页码。一次最多处理 8 页，使用原来的范围和 `next` 继续。OCR 可能漏字、误读或影响阅读顺序，空结果不能证明原图没有文字。

- Windows 默认使用系统 OCR 和 PDF 渲染。可设置 `SPANPAW_OCR_LANG` 为已安装的语言，如 `zh-Hans-CN`。语言包缺失时请先安装或选择其他语言。
- 也可以使用本机 Tesseract。把 `SPANPAW_TESSERACT` 设为可信的本地程序绝对路径。PDF 还需将 `SPANPAW_PDFTOPPM` 指向 Poppler 的 pdftoppm。按已安装的语言包设置 `SPANPAW_OCR_LANG`，如 `chi_sim+eng`，必要时设置 `TESSDATA_PREFIX`。这些程序与数据不随包分发。请在启动服务之前配置。MCP 请求不能选择本地可执行文件。

### 用 MCP 读同一批样例

以下沿用开头的 `--root examples` 配置。每个代码块是一组独立的 `tools/call` 参数，按任务选用。如果客户端授权的是整个便携目录，给各个文件路径加上 `examples/` 前缀。ZIP 成员名保持不变。

<details>
<summary><strong>展开 8 个请求和预期结果</strong></summary>

只找位置。在五个文件里一共命中 13 处，先逐项检查状态。

```json
{
  "name": "io_search",
  "arguments": {
    "resource": [
      "incident.docx",
      "incident.pdf",
      "incident.pptx",
      "traffic.xlsx",
      "traffic.jsonl"
    ],
    "contains": "web",
    "locations": true,
    "compact": true
  }
}
```

读完整日志。核对 1,286 字节和 24 条记录。

```json
{"name":"io_read","arguments":{"resource":"traffic.jsonl","full":true,"compact":true}}
```

读 PDF 第 2 页，检查请求 20。

```json
{"name":"io_read","arguments":{"resource":"incident.pdf","pages":"2"}}
```

读 Word 表格中的三个段落。预期为 `api`、`3`、`0, 4, 8`。

```json
{"name":"io_read","arguments":{"resource":"incident.docx","paragraphs":"8-10"}}
```

读幻灯片第 3 页，核对原日志行号。

```json
{"name":"io_read","arguments":{"resource":"incident.pptx","slides":"3"}}
```

在 ZIP 中核对第 22 行。`member` 从压缩包内部开始计路径。

```json
{"name":"io_read","arguments":{"resource":"incident.zip","member":"reports/traffic.xlsx","cells":"A22:D22"}}
```

需要看图时先取预览。检查 480 × 160 的图片块。

```json
{"name":"io_read","arguments":{"resource":"brand/spanpaw-cover.png","max_edge":480}}
```

只有在获准发送原图时才用这一项。图像块保留原始文件字节。

```json
{"name":"io_read","arguments":{"resource":"brand/spanpaw-cover.png","view":"image"}}
```

</details>

### 跨文件定位，再读取原文

`inspect`、`read`、`search` 接收 1–64 个本地路径。MCP 使用 `resource` 数组。结果与输入同序，所有子项共用回复限额，默认 32 KiB。普通选项相同，每项单独检查。批量读取没有跨文件快照。若任一项未完成，顶层返回 `partial`。保留已成功的子项，对带 `next` 的项按原条件单独续读，错误项单独处理。协议或整体预算错误可能使整个请求失败。游标、书签、扫描限额、标准流、原图、预览和 OCR 用单文件请求。

<a id="tree"></a>

### 目录里找代码，保留可复查的位置 · v0.9.8

```powershell
.\spanpaw.exe search examples -g "*.conf" -e "format=json" -C 1 --compact
.\spanpaw.exe search examples --glob "*.conf" --contains "format=json" --locations --packed --compact
```

第一条命令返回两个文件第 2 行的命中和相邻行。第二条只返回位置，按 `columns` 解释数组。`-e` 是字面量搜索，`.[]()` 都是普通字符。只读源码树时可以用 `search src -g "*.rs" -e "validate_key("`。

- 选一个本地目录和一个带引号的文件名模式。`*.rs` 递归匹配任意深度，`sub/**/*.rs` 指定子树。用 `/` 分隔。通配符按 UTF-8 字节匹配，`?` 只匹配一个字节。查找 `树.rs` 时直接写文件名或使用 `*.rs`。跳过以点开头的条目、链接和 Windows 重解析点。从获准的根目录向下应用 `.gitignore` 和 `.ignore`，较深的规则优先，同一目录中 `.ignore` 优先。不会读取根外规则或全局 Git 配置。
- 只搜索正向文本行。不能叠加文件列表、选择范围、`--reverse`、压缩包成员或文档视图。请用模式选出文本文件。读到无效文本时，若预算允许，可从 `error.path` 找到出错文件相对授权根目录的路径。先单独核对该文件的编码，`--encoding` 会作用于整次搜索。`--context N` 为每个命中分别返回前后 1–50 行，连续命中的窗口可以重叠。`--first` 会先枚举候选及其版本，再按路径顺序读取到首个命中所需的位置。
- 文件按根目录相对路径排序，文件内按原始行号排序。`files` 是候选文件数，`--count` 是命中行总数。`at.path` 相对于授权根目录。普通命中的 `version` 用于该文件的 `--if-version`，顶层 `version` 绑定整份候选清单和各自版本。`--packed` 省略逐文件版本，后续若需按版本修改请使用普通结果。
- 翻页要保留全部选择条件并传回 `--cursor`。候选清单或版本改变时重新搜索。扫描上限由所有目录规则与选中文件共享。`partial` 或 `exact:false` 不能证明没有其他命中。每次最多 4,096 份候选文件、50,000 个目录条目、16 MiB 名称、64 层目录、1 MiB 和 4,096 行忽略规则。超限时缩小目录或模式。

<a id="matched-lines"></a>

### 只在搜到的行里替换

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

这是 CLI 的行级文本预览。输入是可信的目录搜索结果，`-` 表示读标准输入，也可用授权根目录中的 UTF-8 JSON 文件。它按路径归并，保留各文件版本。v0.9.9 会把目录搜索时指定的 `--encoding` 传给编辑步骤。批准前可在预览里核对 `encoding`。这两份样例都只选中第 3 行，第 2 行的稳定环境不受影响。普通字面量预览加 `--show-changes` 后，`changes[].line` 给出原文起始行，`start` 和 `end` 给出原文半开字节区间。样本可能含敏感数据。

只接受从头搜索的一张完整结果页。带 `continued:true` 的续页即使为 `state:done` 也不含此前的命中。请去掉 `--cursor`，调大 `--limit` 或缩小搜索范围。只会修改报告中列出的行。目标是 JSON 节点或 CSV 条件时，用[结构化计划](pipeline.zh-CN.md#group-review)。[查看限制和批准方式](pipeline.zh-CN.md#search-to-edit)

**改函数名要再检查引用。** 例如搜索 Rust 的 `unknown()` 可以找到带括号的调用，却会漏掉 `.ok_or_else(Fault::unknown)` 这样的函数引用。回执中的 `verified` 表示落盘字节和预览结果相符。要确认符号引用完整，请用语言服务改名，或补查引用并运行编译和测试。

<a id="documents"></a>

### Excel、幻灯片和压缩包

```powershell
.\spanpaw.exe read examples/traffic.xlsx --view sheets
.\spanpaw.exe inspect examples/traffic.xlsx --fields --sheet Requests
.\spanpaw.exe read examples/traffic.xlsx --cells A22:D22 --sheet Requests
.\spanpaw.exe query examples/traffic.xlsx --where "status >= 500" --count-by service
.\spanpaw.exe read examples/incident.pptx --slides 3
.\spanpaw.exe read examples/incident.zip --member reports/traffic.xlsx --cells A22:D22
.\spanpaw.exe inspect examples/traffic.jsonl.gz --member traffic.jsonl
.\spanpaw.exe query examples/traffic.jsonl.gz --pointers --where "/http/status >= 500" --count
```

- **XLSX** 默认读取第一张可见的数据工作表。即使状态为 `done`，也要检查 `sheet` 和 `sheets_not_scanned`。要查整本工作簿，先列工作表，用 `--sheet` 对需要的表分别发起检索。示例里的 `error_rate` 只在 `Services` 第 1 行，`Requests` 表中没有该列。带 `--sheet` 的调用请单独发给工作簿。`--cells` 使用 A1 坐标，省略空白单元格，保留列字母。使用字段名查询时，第 1 行需要唯一的非空文本表头。`at.row` 和 `--rows` 按实际工作表行号计数，含表头占用的行。`--first` 只表示找到第一条，不能证明后面没有其他匹配。当 `formula_mode:"cached"` 时，`exact:true` 只保证按已保存的值统计匹配数。公式结果缺失时读作 `null`，已保存的结果也可能过期。修改后请先用表格软件重算并保存，再核对汇总值。日期可表示为序列号。单张表上限 500,000 个单元格、32 MiB 值和每格 8 MiB。
- **Excel 共享公式**（v0.9.5）。填充区域里可以夹有独立公式或文字。相对引用从实际存放共享公式的单元格开始平移，即使它位于目标格右侧或下方。例如 `F1:G10` 的主公式在 `G1`，内容是 `D1+$E1`，单独读取同组的 `F2` 可得到 `C2+$E2`。若先遇到引用它的单元格，读取器会额外扫描一次公式定义。数值仍取自工作簿保存的缓存。在 v0.9.9 中，向右平移一列会把 `SUM(A:B)` 改为 `SUM(B:C)`，而 `SUM(ID:Price)` 中的名称保持原样。整行、整列引用请紧挨冒号书写。
- **PPTX** 使用演示文稿中的顺序，页码包含隐藏页。`--slides` 选择一页或连续区间。只取幻灯片文字及表格，不复原视觉布局、图表和备注。逻辑位置不提供原始字节范围。XLSX 和 PPTX 源文件及单个 XML 部件各限 32 MiB，累计 XML 最多 64 MiB。
- **ZIP** 先列出成员，查看 `readable`。搜索归档本身时匹配名称，指定 `--member` 后只解析该项。支持未加密、非链接的普通存储或 Deflate 成员。JAR、WHL、EPUB 只作为 ZIP 容器。只展开一层，不将路径写到磁盘。`.gz` 的 `inspect` 返回成员名，`query` 或 `search` 自动选择内容。查询成员内部的格式、读取展开后的原始字节时，请显式带上该名称。
- **坐标和限额** 指定成员后，位置以该成员的解压字节为准。不能用作外层文件偏移。无 `--member` 的 `--full` 或 `--bytes` 读取原压缩文件。ZIP 最多 32,768 项。压缩文件和单个展开成员各限 32 MiB。扫描限额计入外层读取和成员展开。直接复制整个归档请用 `write --from`。
- **重复提取文档** 常驻 MCP 会重新打开文件，逐字节确认源内容后才复用文档解析结果。会话最多保留 8 项，共 4 MiB 源字节和估计 8 MiB 解析数据。启动前设置 `SPANPAW_NO_CACHE=1` 可关闭解析缓存。它与日志的定位索引分开。

### 无表头表格和分隔符

先确认第一条记录是不是列名。CSV 默认用逗号，TSV 默认用制表符。`--delimiter ';'`、`--delimiter '|'` 或 `--delimiter tab` 可覆盖默认值。支持单个 ASCII 标点，双引号保留给引号规则。其他扩展名和标准输入需要加 `--as csv` 或 `--as tsv`。`search` 使用 `--view records` 时按记录查找。

```powershell
.\spanpaw.exe inspect examples/probes.csv --fields --no-header --delimiter ';'
.\spanpaw.exe query examples/probes.csv --count --no-header --delimiter ';'
.\spanpaw.exe write first-probe.csv --from examples/probes.csv --rows 1 --no-header --delimiter ';'
```

示例返回 `col1` 到 `col3`，总数为 3。复制结果以 `api;503;edge-a` 开头并保留换行。`--no-header` 根据首条记录确定列数，`coverage=first_row`，空表为 `empty`。指定的列数必须与后续数据一致。`--include-header` 与 `--no-header` 互斥。续读必须保留分隔符和表头设置。

```json
{"name":"io_query","arguments":{"resource":"probes.csv","no_header":true,"delimiter":";","where":["col2 >= 500"],"select":["col1","col2"]}}
```

MCP 示例以 `examples` 为根目录。默认读取表头会把第一条记录当作字段名返回。无法确定表头且首条可能含敏感数据时，先用 `no_header:true`。`header` 和 `delimiter` 是实际采用的规则。首条只解析出一个未加引号的字段时，`delimiter_hint` 可能提示另一个分隔符。程序不会自动切换。`exact=true` 只保证按当前规则完整计数。

**保留每条记录原有的换行（v0.9.9）。** CSV 和 TSV 的记录可用 CR、LF 或 CRLF 分隔，同一文件可以混用。引号内的换行属于字段。假设输入是 `001,30\r002,50\r`，`write first.csv --from in.csv --no-header --rows 1` 只复制前 7 个字节，含末尾的回车。换成 `--lines 1` 则复制全部 14 个字节，因为普通文本按 LF 分行。

用 `write --rows` 或 `write --where` 导出表格时，回执会说明副本的格式。`header:false` 表示重读时要加 `--no-header`。例如从分号分隔的 CSV 复制一条记录到 `out.dat`，再用 `query out.dat --as csv --delimiter ';' --no-header --count`，应得到一条记录。导出时加 `--include-header` 则可保留列名。

未压缩的记录可使用 `.dat` 等普通扩展名。`.gz` 会触发解压，即便指定了 `--as csv`。

单列表格中，如果表头或上一条选中记录以单独的 CR 结尾，跳过中间记录后紧接一条只有 LF 的空记录，拼接会把两者合成一个 CRLF，导致少一行。此时预览和写入都会在发布目标前返回 `INVALID_DATA`。需要保留原始字节时，请分开导出这两段。

**换个进程重读时，保留第一个字符（v0.9.9）。** 无表头 CSV 或 TSV 的首字段可能以看起来像字节顺序标记（BOM）的内容开头。按记录导出后，若回执给出 `bom_as_data:true`，请保存输出 `version`。重读时用 `--no-header --bom-as-data`，MCP 中设置 `no_header:true` 和 `bom_as_data:true`。假设 `bare.csv` 第一行的首字段是 `U+FEFF` 加 `foo`，第二行是普通的 `foo`，执行 `query bare.csv --no-header --bom-as-data --where col1=foo --count` 只会计入第二行。

按回执的 `format` 设置 `--as`，沿用 `delimiter` 和 `encoding`（省略时为 UTF-8）。核对读取结果的 `version` 与写出版本一致，勿用 `source.version`。翻页时保留这些选项。预览中若有 `bom_as_data:true`，即使输出字节相同，`--if-plan` 也会核对这组设置。缺少回执且来源不明时，这些字节也可能是真正的 BOM，默认仍按 BOM 处理。用于表格时，此选项适用于读取和按记录导出，保持原始字节不变，不适用于 `edit`。

### JSON 文档和省略原因

`.ipynb`、`.geojson` 和 `.har` 使用标准 JSON 视图，支持 `--path`、`--array` 和字段发现。不会执行 Notebook、渲染地图或回放网络请求。32 MiB 上限按原文档字节计算，改用 `--view lines` 或 `--view bytes` 可分段读取。JSON 解析不接受注释和尾随逗号。YAML、TOML、JSONC 可按行查看。

若 `truncated=true`，`truncation_reasons` 可能包含 `budget`、`array_limit`、`field_limit`、`path_limit` 或 `depth_limit`。只有 `budget` 可能因增加回复额度而缓解。极小的预算下原因列表可能省略，仍应检查 `truncated`。`coverage=document` 表示检查了这份文档，不保证列出每条路径。

<a id="fields"></a>

## 先看字段，再决定要传回多少数据

**v0.9.6 可先询问工具能做什么。** 运行 `.\spanpaw.exe inspect examples/traffic.xlsx --fields --capabilities`，或在已列出这些参数的 `io_inspect` 里传 `fields:true` 和 `capabilities:true`。`coverage:"sheet"` 表示只检查选中的工作表。`operations` 按识别出的格式、当前接口和工具授权列出候选操作，`limits` 提醒你留意公式缓存、未查工作表或成员坐标。选了 `member` 就看该成员。MCP 默认没有 `pipeline`，开启时还要允许相应步骤。候选操作仍受路径权限、参数和运行时检查约束。只需版本时省略这两个选项。

`packed_views` 按操作列出能与 `packed` 配合的视图。例如 Excel 默认读取单元格，打包行时显式指定 `--view records --packed`。计数、分组、上下文和片段不能打包。`compact` 可以独立使用，默认仍按对象返回。

```powershell
.\spanpaw.exe inspect examples/traffic.jsonl --fields --sample-rows 12
.\spanpaw.exe query examples/traffic.jsonl --pointers `
  --where '/http/status >= 500' --count-by service --limit 2 --compact
.\spanpaw.exe query examples/settings.json --array /targets `
  --where 'name = server' --select name,features --offsets
```

`inspect --fields` 按选定的表头规则展示名称和类型。键名仍可能含敏感信息。`coverage` 表示检查了表头（`header`）、JSON 文档（`document`）、部分或全部 JSONL 行（`sample` 或 `all`）。默认抽看前 32 条 JSONL 记录，`--sample-rows` 可设置 1 至 1,000。扫描上限可能使结果为 `partial`。最多列出 256 条路径，每条 512 个 UTF-8 字节，最多深入 12 层，每个数组看前 3 项。结构或输出预算造成的省略会标记 `truncated=true`。未列出的字段仍有可能存在。

| 需要的结果 | 参数与含义 |
| --- | --- |
| 只确认是否存在 | `--first` 在找到一条时停止 |
| 知道总数 | `--count` 返回匹配数，无需翻页。此时 `items` 为空 |
| 只定位 | `--locations` 返回原文坐标，不含记录值，仍可分页 |
| 谁出现最多 | `query --count-by FIELD` 按出现次数降序排列，同频时先出现的值排在前面 |
| 找最新一次报错 | `search examples/build.log --contains ERROR --reverse --first --snippet 20` |

分组结果的 `count` 等于展示项的计数之和加上 `other` 和 `missing`。`distinct` 表示不同值的个数。`missing` 是缺少该字段的匹配行数，JSON 的 `null` 自成一组。`other` 包括因 `--limit` 或预算没有展示的行。排名没有续页。最多支持 4,096 个不同标量值，每个值的 JSON 编码最多 1,024 字节。完整统计返回 `exact=true`。扫描触顶时，`exact=false`、`state=partial`，此时只能报告已观察到的下界，排名也可能改变。`--count` 和 `--count-by` 均不能与选列、位置、首条或翻页选项混用。

### JSON 字段和类型

- `=`、`==`、`!=` 比较文本，保留编号 `001` 与 `1` 的区别。`<`、`<=`、`>`、`>=` 按十进制数值比较，支持科学计数法。缺字段或非数值无法通过数值条件。JSON 数字用 `=` 比较时采用解析后的文本，例如 `1e1` 可能显示为 `1e+1`。要按数值匹配可用 `n===10`。按记录复制仍保留原始字节。
- JSON、JSONL 和 XLSX 可用 `===`、`!==` 区分类型。CSV、TSV 按文本比较时用 `=`、`!=`。`--where 'ok === false'` 只匹配布尔值。支持字符串、数字、布尔值和 `null`，数字按十进制比较。
- 在 v0.9.9 中，数值比较和分组支持有符号 32 位指数。JSON 或 JSONL 数字的指数超出范围时，用它参与数值比较（包括和数字进行 `!==` 比较）或作为分组键会返回 `INVALID_DATA`。若条件里给出的数字指数超出范围，则返回 `INVALID_ARGUMENT`。
- `io_query` 的条件对象要放进 `where` 数组，即使只有一项。例如传 `{"resource":"examples/traffic.xlsx","sheet":"Requests","where":[{"field":"status","op":"===","value":503}],"count":true}` 得到 6 行。把 `503` 换成字符串 `"503"`，匹配数为 0。
- Windows PowerShell 5.1 可能把 `--where 'x === "true"'` 传成 `x === true`，从而选中布尔值。在这个版本里匹配字符串可用 `--where 'x === \"true\"'`。跨终端使用时，可在 MCP 请求或 JSON 计划文件里写 `"where":[{"field":"x","op":"===","value":"true"}]`。写入前请核对选中的记录 ID。
- 默认按字面键名查找，包括点号和斜杠。使用 `--pointers` 后，以 `/` 开头的条件、选列、分组和回执字段按 JSON Pointer 解释。`/a~1b/0/~0ok` 依次取键 `a/b`、下标 0 和键 `~ok`。选列结果以请求的字段名为键。
- 完整的首次扫描在所选非空范围里找不到筛选字段，或匹配行里始终没有请求的输出字段时，返回 `FIELD_NOT_FOUND`。空范围和不完整的扫描无法证明字段不存在。对 JSON 或 JSONL 分页选择字段时，要合并各页实际出现的键。`done` 表示范围已读完，游标不记录前几页出现的键。值为 `null` 的键也算存在。用 v0.9.9 运行 `query examples/latency.ipynb --array /cells --select id,execution_count --first`，第一格是 Markdown，只返回 `id`。后面的代码单元格仍可有 `execution_count`。加上 `--rows 1` 后，选择范围只有第一格，读完即可确认缺列，即便指定 `--first` 也会返回 `FIELD_NOT_FOUND`。
- `query file.json` 默认查询根数组。`--array /targets` 指定数组位置并自动选择 JSON 格式。`--rows` 从 1 起算，指向原数组中筛选前的位置。普通 JSON 先完整验证，文档上限 32 MiB，单个查询对象上限 8 MiB。CLI 翻页和未命中缓存的 MCP 请求会重新解析文档。同一 MCP 会话签发且仍有效的续读标记可复用已校验的数组边界。流式大数据可使用 JSONL。
- `read --path /targets/1 --offsets` 给出节点在原编码中的字节范围，含字符串引号，不含外围空白、字节序标记或数组分隔符。重复键以最后一个为准。

<a id="log-polling"></a>

### 增量读取和直接追加

适用于 **v0.9.5+** 的本地普通文件。CLI 和 MCP 共享参数，MCP 使用下划线。单次调用处理一个文件。无需常驻监控进程。

**读取**　用 `read run.log --since end` 从当前末尾开始，或用 `--since start` 从第一个字节开始。只有内容处理成功后才保存 `checkpoint`。之后用同一路径和模式传给 `--since`。每次都检查上次 `end` 与本次 `start` 是否相等。这个位置以原始字节为单位。普通的 `--cursor` 仍要求文件版本完全相同。

- `state=more` 时用返回的 `checkpoint` 继续传给 `--since`。`done` 表示当前可交付的部分已读完，之后可再次轮询。没有新增内容时文本为空。重复使用旧检查点会重新读取同一区间。
- 文本保留 UTF-8 原始换行和 BOM，可能拆开一行。拼接后再解析 JSONL。写入者尚未写完最后一个字符时，`pending_bytes` 报告等候的字节，检查点停在字符之前。在半个字符处首次执行 `--since end` 会拒绝建立文本检查点。任意字节用 `--as binary`，每次分别解码 `data_b64`。切换模式请重新开始。
- 检查点绑定路径、文件身份、模式、读到的位置及当时的长度，并抽查已读部分的前 256 字节和末尾 3,840 字节。每次最多重读 4 KiB 历史，计入 `--max-scan-bytes`。文件变短、身份变化、同长版本变化或抽样不符会得到 `STALE_CHECKPOINT`。轮转后先检查旧文件的未读部分，确认后再决定从新文件的 `start` 还是 `end` 开始。读的过程中版本变化可能返回 `VERSION_CONFLICT`，保留上次成功的检查点。
- 只用于约定持续追加的数据源。若旧内容中段被改写后又增长，或截断后迅速长回且采样仍相同，检查点可能察觉不到。需要核验整份文件时使用同一版本的 `--full`，并独立比对原始字节。

**追加**　默认 `write --mode append` 使用 `staged`，可预览和备份。向文档、ZIP 或 gzip 追加时也用这一策略。完整替换后文件身份改变。确认允许部分写入风险后，才对已有普通文件用 `--strategy direct --if-version VERSION`。MCP 仍需 `--write-root` 与 `--allow-edit`。

- 只接受至多 64 KiB 的内联 `--text` 或解码后的 `--base64`。文本按 UTF-8 写入，不补换行。只检查 BOM 和文件尾的字符边界，旧内容应当已知为 UTF-8。字节模式按原样追加。不能搭配 `--from`、预览计划、备份或格式转换。若需整文件保证，继续使用默认策略。
- 可用 `--expect-bytes` 约束最终大小。版本、长度、授权和回执预算都在写入前检查。为尚未生成的新版本号保留保守的 token 余量，预算太小会在写入前拒绝。直接追加的 `bytes_written` 仅指新增字节。成功时检查 `committed`、`range_verified`、`previous_bytes`、`result_bytes` 和新版本。空输入不提交。
- 直接追加不回滚。写入中断、同步或校验失败可能返回 `COMMIT_UNKNOWN` 和 `committed:null`。回执丢失也要先检查原长度后的字节和当前文件身份。使用同一版本重复提交会遇到冲突，不能自动换新版本重试。普通日志程序仍应自行协调多个写入者。

### 大文件局部修改

已有文件版本且确定修改位置时，`edit --bytes 1048576:1048586 --text 0123456789` 表示从偏移 1048576 开始替换 10 字节。实际调用要带文件名和 `--if-version`。未知文件请先预览，并用原计划提交。

- 大小至少 8 MiB、每个区间各自等长、已有版本保护且修改原路径时，SpanPaw 会在支持的文件系统上尝试把数据克隆到同目录的新文件，只在副本上改动对应范围。适用接口包括 [Linux FICLONE](https://man7.org/linux/man-pages/man2/ioctl_ficlone.2.html) 和 [Windows ReFS 块克隆](https://learn.microsoft.com/en-us/windows-server/storage/refs/block-cloning)。不支持时继续流式暂存完整结果。回执中的 `bytes_written` 仍指发布文件的逻辑大小，不能据此推算物理磁盘写入量。
- 在 Windows 上，v0.9.9 的暂存替换和备份保留原文件的内容索引设置，即使目录设置不同也一样。新建文件继承目标目录设置。隐藏文件、只读文件和多硬链接等保护仍然生效。
- 全部等长区间都与现有字节相同时，按版本提交会保留原文件。文本和记录选择器定位内容仍可能扫描整个文件。预览和 `--if-plan` 会计算完整摘要，遇到原本就匹配的前置区间可以继续共用校验计算。备份仍复制原件。
- `edit` 始终走暂存替换。调小回复预算不会将修改切换为原地覆写。`--strategy direct` 仅适用于 `write --mode append`。

### 从文件尾找日志

`read --reverse` 和 `search --reverse` 只处理可定位文件的物理行。`at.from_end` 从末行的 1 开始，`at.start` 与 `at.end` 仍从文件开头计字节。`--snippet N` 保留每行第一次命中及左右各至多 N 个 Unicode 标量值。`hit` 是词的位置，`at` 是整行的位置。`truncated` 表示片段省略了正文。与 `--max-scan-bytes` 同用时，开头的编码探测也计入预算。

文件搜索用 `--context 1` 可返回每个命中前后各一行。只看一处时加 `--first`，倒序搜索时也按原文件顺序展示。每侧可选 1 至 50 行，不能与范围或管道同用，上下文最多 8 MiB 解码文本。`context.start` 和 `context.end` 覆盖整段原文，`at` 对应命中行。`--snippet` 只缩短中间一行。扫描预算不足以取得完整窗口时，返回部分结果。

## 只找第一条

```powershell
.\spanpaw.exe search examples/build.log --contains 'error[E0308]' --first --offsets
.\spanpaw.exe query examples/metrics.csv --where 'p95_ms >= 200' --select name,p95_ms --first
```

需要一条例子或确认存在时，用 `--first`。MCP 在 `io_search` 或 `io_query` 中传 `"first":true`。逐行或逐条读取时，匹配后即可停止。管道收到完整且带终止符的命中记录即可返回，缓冲区可能已经预读。普通 JSON 仍会验证整个文档。

响应会带上 `first:true`。此时 `state=done` 且有命中，说明已找到一条，后面仍可能有其他命中或错误。完整查询返回空数组，才能确认指定范围内没有命中。`partial` 无法证明没有命中。首条超长时可能分成多页，续读时保留 `--first`。若还想逐条翻页，请用 `--limit 1`。若要检查唯一性，去掉这两个选项并核对完成状态与项目数。分页为了确认有无下一条，可能扫描到文件末尾。

<a id="copy-records"></a>

## 一次调用，保存完整记录并只返回几个字段

```powershell
.\spanpaw.exe write failed.txt --from examples/jobs.csv `
  --where 'status = failed' --report-fields job,code
.\spanpaw.exe write errors.jsonl --from examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' --expect-matches 6
.\spanpaw.exe write incidents.csv --from examples/jobs.csv --rows 2-3 --include-header
.\spanpaw.exe write server.json --from examples/settings.json --path /targets/1
```

- `--where` 按记录、`--contains` 按物理行筛选。默认要求恰好一次命中。`--expect-matches N` 需要正整数，`--all-matches` 要求至少一次。命中数不符返回 `MATCH_COUNT` 和退出码 4，目标不存在。多条命中按原始顺序逐条写出，保留原始行尾，中间未命中的行会被跳过。
- `--report-fields` 只用于恰好一条记录的 `--where` 筛选，限制回执中的业务字段。保存的原文保留所有字段。只有目标位置适合接收全部内容时才执行。CSV、TSV 可加 `--include-header`。`at` 指向单条命中本身，`bytes_written` 包含另加的表头。
- 已知位置时，`--rows 2-3` 复制 CSV、TSV 或 JSONL 的完整逻辑记录。读取 Excel 行值用 `read --rows` 或 `query`。复制整个工作簿时省略行选择器。`--path` 复制任意 JSON 节点，保留缩进、数字和转义写法。也可用 `--array /targets --where 'name = server'` 复制唯一的 JSON 数组对象。
- 这些选择器均要求本地文件来源和新文件目标。`--if-source-version` 约束来源，`--expect-bytes` 校验输出长度，`--max-input-bytes` 限制复制的字节数，`--max-scan-bytes` 限制扫描工作量。检查 `committed` 和 `bytes_written`。条件不满足、扫描触顶或回执放不进预算时，不会提交副本。

**复核原文交付。** 在 Windows 便携包根目录运行 `python -B tools/check_handoff.py .\spanpaw.exe`。源码仓库中请将程序路径换为实际构建的文件。脚本会在临时目录生成一条 1 MiB、多行、含中文和引号的 CSV 记录。它分别用 CLI、已授权的 MCP 和 Python 保存原始字节，检查回执未包含日志标记，并验证零条命中、多条命中、来源变化、已有目标和回执预算不足。加 `--tokens --rounds 31` 可复测 [参数与回执成本](../examples/handoff-v0.6.0.json)，需要 tiktoken。该测试只检查合成样例中的标记。`--report-fields` 不对文件做脱敏。

## 直接复制命中的原文

给 `read`、`sample`、`search` 或 `query` 加上 `--offsets`，就能在行或记录的 `at.start` 和 `at.end` 里拿到源文件的字节范围。再把范围交给 `write --bytes`，可以跳过从文件开头重新数行的步骤。[events.csv](../examples/events.csv) 的第 2 条数据跨越物理第 3、4 行。下面只查询两个字段，再将 `[34, 91)` 内的 57 字节原样交付。新文件只含这一条记录，不含表头。

```powershell
$src = 'examples/events.csv'
$q = .\spanpaw.exe query $src --where 'stage = build' --select run,stage --offsets --max-bytes 512 | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $q.state -ne 'done' -or $q.items.Count -ne 1) { throw 'Check the selection.' }
$at = $q.items[0].at
$range = "$($at.start):$($at.end)"
$length = $at.end - $at.start
.\spanpaw.exe write selected-record.csv --from $src --bytes $range --if-source-version $q.version --expect-bytes $length
```

**交付前要确认完整记录可以共享。** 字段投影限制模型看到的内容，无法给源文件脱敏。上面的副本仍含未显示的 `message` 字段。

- 坐标按源文件字节从 0 计算，含起点、不含终点。保留行尾、引号和字段内部的换行。文件开头的字节序标记归入首个物理行或首条 JSONL 记录。CSV 和 TSV 数据记录不含表头。
- 分片响应的 `fragment.at` 表示完整原文位置，`fragment.offset` 是序列化项目内部的字节。字节视图本身已有位置，目录项没有原文字节范围。JSON 节点支持 `--offsets`。
- 续读时保持 `--offsets` 不变。分散的命中可用同一筛选条件整批保存，或按各自范围分别复制。纯字节复制回执记录来源、版本和范围。对于没有字节序标记的 UTF-16 片段，重读时显式传原编码。

<a id="paging"></a>

## 分页和预算

```powershell
$page = .\spanpaw.exe read examples/build.log --limit 2 | ConvertFrom-Json
while ($true) {
    $page.items
    if ($page.state -ne 'more') { break }
    $page = .\spanpaw.exe read examples/build.log --limit 2 --cursor $page.next | ConvertFrom-Json
}
```

此循环适用于示例中的短行。处理长记录时，先取出顶层 `fragment`，再判断是否 `done`。最后一片也可能与 `items:[]`、`next:null` 一同返回。

先确定需要哪些数据。只要数量用 `--count`，只要位置用 `--locations`，只要几列用 `--select`。要完整副本时直接用 `write`。模型要读完整原文时用 `read --full`，先用该模式的默认页大小。每页都会重复状态和位置，频繁分片会增加调用次数和总 token。

- 按条目分页时，`--limit` 默认 50，范围 1 到 100000。`--max-bytes` 通常默认 8192，`--full` 与批量请求默认 32768，`--view image` 默认 4 MiB，最大均为 16 MiB，包含完整 JSON 和结尾 LF。`--max-tokens` 可选，用内置 o200k_base 对同一响应计数。两项限制同时生效。编译时生成词表索引，运行时无需下载或缓存。只关心返回大小时用字节限额即可。上下文余量紧张时再加 Token 限额。计数采用 `o200k_base` 的普通文本规则，使用其他分词器的模型可能得出不同结果。
- `--max-scan-bytes` 单独限制读取工作量。预读也计入，比较两个文件时共用上限。目录按名称的 UTF-8 字节计量。稀疏匹配可能需要扫描到末尾才能确定是否还有结果。
- 将 `next` 原样作为 `--cursor` 传回，保持操作、来源、选择器和条件一致。可以改变页大小和预算。目录成员变化、文件版本或查询变化会使旧游标失效。
- 超出一页的单个项目按该项目完整 JSON 的 UTF-8 字节拆分。逐页解码 `fragment.data_b64`，按 `offset` 拼接，`last=true` 后一次性解码 UTF-8 并解析 JSON。字节视图直接缩短区间。一次性流无法跨调用续读，需重读时先保存文件。
- 单行或逻辑记录最多 8 MiB，整份 JSON 最多 32 MiB。目录最多 50000 项或 16 MiB 名称。MCP 请求行最多 1 MiB。超限时可缩小输入或改用字节视图。

### 缩短回复与跨会话续读

`--compact` 省去操作名、资源路径和视图等重复信息，仍保留状态、版本、位置和游标。遇到文本分片时，按 `fragment.offset` 拼接 `fragment.text` 的 UTF-8 字节，`last=true` 后解析完整项目的 JSON。二进制内容仍按 Base64 处理。续读时保持 `compact` 不变。

```powershell
.\spanpaw.exe query examples/gallery.jsonl --where 'done === false' `
  --select zh --compact --limit 2 --save-next page2.spanpaw
.\spanpaw.exe next page2.spanpaw --max-tokens 160
```

CLI 在 `state=more` 时才会创建书签，已有路径不会被覆盖。递归搜索时把书签放在搜索目录外，或使用不会被匹配的文件名。例如搜索 `*.rs` 时可用 `page2.spanpaw`，避免新增匹配文件使游标失效。`next` 可显式传 `--save-next page3.spanpaw`，也可调整条数和预算。书签上限 64 KiB，包含路径、筛选条件、限额和游标，可能含敏感信息。v0.9.9 统一写入原始 JSON，即使文件名以 `.gz` 结尾也不会压缩。只打开受信任的文件并复用原来的读取根目录。标准流不支持书签。MCP 继续使用 `cursor`。

## 写入和管道

`write` 默认只新建文件，`--from`、`--text`、`--base64` 三选一。`--kind directory` 要求父目录存在且无需内容。文件在目标目录暂存，校验后独占发布。已存在的文件需明确选择追加或替换，并核对版本或预览。

```powershell
.\spanpaw.exe write note.txt --text 'hello'
.\spanpaw.exe write sample.bin --base64 'AP8='
.\spanpaw.exe write prefix.bin --from examples/diagnostic.bin --bytes 0:8
```

二进制管道要使用能保留原始字节的环境。下面用 Python 演示标准输入和输出，命令行工具本身不依赖 Python。

```python
import subprocess
data = bytes(range(256))
subprocess.run(["./spanpaw.exe", "write", "capture.bin", "--from", "-",
                "--expect-bytes", "256"], input=data, check=True)
assert subprocess.check_output(["./spanpaw.exe", "write", "-", "--from", "capture.bin"]) == data
```

标准输入写入默认最多 64 MiB，可指定 `--max-input-bytes`。若已知长度，使用 `--expect-bytes`。目标为 `-` 时，标准输出只承载原始数据，失败回执写入标准错误，`--receipt` 可增加成功回执。保存文本或按行导出结果时，记下回执里的 `encoding` 或 `source.encoding` 以及 `bom_as_data`，供重读时使用。流式输出回执没有目标文件版本。已发出的字节无法撤回，因此拒绝对标准输出指定来源版本或预期长度。成功回执在发送前检查预算。按行复制时，单独的 BOM 不算一行，带换行的空行会保留 BOM 和原始换行。

<a id="guarded-edits"></a>

## 改一处配置，再用同一张回执恢复

使用便携包，或在采用 Cargo 默认构建目录的源码仓库中先执行 `cargo build --release --locked`。每次试验使用新的 `scratch.json` 和 `scratch.bak` 文件名。

### 1. 用副本预览

键名 `reports/daily` 中的斜杠在 JSON Pointer 里写成 `~1`。这次只把它的字符串值从 `"artifacts"` 改成 `"archived"`。复制步骤会新建试验文件，预览步骤不会生成备份或改动副本。

```powershell
$sp = if (Test-Path -LiteralPath '.\Cargo.toml') { '.\target\release\spanpaw.exe' } else { '.\spanpaw.exe' }
$copy = & $sp write scratch.json --from examples/settings.json | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$copy.committed) { throw 'Choose an unused file name' }

$change = @('edit', 'scratch.json', '--path', '/paths/reports~1daily',
            '--text', 'archived', '--backup', 'scratch.bak', '--if-version', $copy.version)
$preview = & $sp @change --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Inspect the source again' }
$preview.changes
```

### 2. 核对后提交

`--dry-run` 默认仅给出位置和字节数。`--show-changes` 会把原值与新值片段带入回执，仅在允许分享时启用。预览不创建暂存文件，提交时仍可能因写入权限、磁盘空间或文件系统限制失败。样例命中原始字节区间 `[148, 159)`，替换后整个文件从 163 字节变成 162 字节。

```powershell
$done = & $sp @change --if-plan $preview.plan | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$done.committed) { throw 'Check the receipt and both files' }
& $sp read scratch.json --path /paths/reports~1daily
```

### 3. 恢复并核对

`version` 标记修改后的文件，`backup_version` 标记实际保存的备份。用这两个值同时约束恢复操作。如果任一方后来又有可检测的改动，先检查差异。不要直接取最新版本号重试。

```powershell
$undo = @('write', 'scratch.json', '--mode', 'replace', '--from', $done.backup,
          '--if-version', $done.version, '--if-source-version', $done.backup_version)
$restored = & $sp @undo | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$restored.committed) { throw 'Inspect both versions' }
(Get-FileHash scratch.json).Hash -eq (Get-FileHash examples/settings.json).Hash
```

输出应为 `True`。恢复会保留备份，文件内容恢复到原始字节，文件身份和时间戳可能改变。只想交付修改后的新文件时，第一次 `edit` 就可用 `--output candidate.json`，省去复制和恢复步骤。`--output` 拒绝覆盖，也不与 `--backup` 同用。

### 同一个值出现两次，只改灰度配置 · v0.9.8

```powershell
.\spanpaw.exe edit examples/canary/routes.ini --lines 4-5 --old channel=blue --new channel=green --dry-run --show-changes
.\spanpaw.exe edit examples/canary/routes.ini --replace channel=blue channel=green --all-matches --dry-run --compact
```

第一条只匹配 `[canary]` 下的 `channel=blue`，`change_count` 为 1。第二条故意覆盖稳定组和灰度组，返回 2。两条都不写入。`--lines` 从 1 开始，包含两端和所选行的行尾。匹配必须完整落在选区内。选区缺行或匹配重叠时拒绝写入。替换只改变字面量本身。

- 每个旧值默认恰好出现一次。知道总数时可用 `--old`、`--new` 和 `--expect-matches N`。同一行可以出现多次，不能直接拿 `search --count` 的行数作为替换次数。
- 确认需要所有出现位置时，在文本的 `--old/--new` 或 `--replace` 上加 `--all-matches`。每个旧值至少命中一次，合计最多 4,096 处。必须先预览，核对 `change_count`、`changes_omitted` 和目标范围，获准后用同一请求和 `--if-plan` 提交。仅有版本号不够。不要与 `--expect-matches`、`--edits`、文档或成员编辑混用。
- 同一文件不同区域要改成不同值，可以给 `--edits -` 传 `[{"lines":"2","old":"blue","new":"red"},{"lines":"5","old":"blue","new":"green"}]`。每项针对原件定位。不同文件可以[整组预览](pipeline.zh-CN.md#group-review)。

### 预览两处替换，核验新副本 · v0.9.0

选择尚不存在的输出名。可给 1–64 组 `--replace 旧文本 新文本`，每段旧文本默认在原件中恰好出现一次，各处不能重叠。新文本不会参与下一组匹配。同一字串出现多次时，改用 `--old`、`--new` 和 `--expect-matches`。需要混用选择器或传复杂引号时用 `--edits -`。

```powershell
$review = .\spanpaw.exe edit examples/build.log --output reviewed.log `
  --replace ERROR WARN --replace telemetry metrics --compact --dry-run | ConvertFrom-Json
$review
```

随包 LF 样例应有 `change_count=2`、`committed=false`、`result_bytes=183`。`spans` 按原文件位置排序，这里是 `[[34,43,7],[74,79,4]]`，每项表示起始字节、结束字节（不含）和插入字节数。检查 `changes_omitted`。要看原文和新文片段，预览时加 `--show-changes`。报错若含 `error.edit_index`，它是输入列表中从 1 开始的序号。**只要求预览时到此为止。**

确认授权后，保持路径和替换内容一致，单独运行下面的命令创建副本。

```powershell
.\spanpaw.exe edit examples/build.log --output reviewed.log `
  --replace ERROR WARN --replace telemetry metrics --compact --if-plan $review.plan --verify
```

`--verify` 会额外完整读取一次结果。`verified:true` 表示文件身份和字节摘要已核对。内容是否符合业务预期仍需判断。无变化时可以同时得到 `verified:true`、`committed:false`。如果发布后回读失败，`VERIFY_FAILED` 且 `committed:true`，先检查目标文件。

v0.9.6 在流水线的编辑提交中也支持 `verify:true`。为回读额外预留结果长度的扫描额度。流水线的 `committed` 是步骤 ID 数组。若发布后验证失败，会保留当前 ID 及 `verified:false`。[带备份的示例](pipeline.zh-CN.md#verified-change)

在独立 MCP 会话中，`io_edit` 的预览与提交都可以显式设置 `reuse:true`。审核通过后只重发全部原路径（`resource` 和用过的 `output`、`member`、`backup`）、`reuse:true` 和 `if_plan`，可另带 `verify`、`compact` 和回复预算。每份暂存请求只能用一次，提交冲突也会消耗它。`PLAN_EXPIRED` 时重新预览。参见[两次调用示例](../skills/query-local-files/references/writing.md)和[内存保留限制](../SECURITY.md)。

### 选择修改方式

| 意图 | 参数与行为 |
| --- | --- |
| 追加或整体替换 | `write --mode append` 或 `--mode replace` 只操作已有文件。`--text` 不自动补换行，保留原 BOM。无标记的非 UTF-8 文本可指定 `--encoding`。`--bom` 适用于新建或替换 UTF-8、UTF-16 文本。`--from` 和 `--base64` 保留原始字节，筛选导出只支持新建 |
| 精确替换 | `edit --old TEXT --new TEXT` 按字面值定位。默认恰好一次。允许多处时给出确切的 `--expect-matches N`。空的新值删除命中的文字，重叠命中会被拒绝 |
| 行和字节 | `--lines 3-5 --text BODY` 从 1 开始，含两端，保留末行原有的行尾。加 `--insert before` 或 `--insert after` 可在所选行前后插入，不改原行。`--bytes 4:8` 从 0 开始，不含末端，等起止位置表示插入。字节模式用 `--base64` 或原始 UTF-8 `--text`。用 `--delete` 删除所选行及行尾或所选字节 |
| JSON 节点 | `--path /a/0 --json 45` 写数字，`--text 45` 写字符串。只修改已存在的节点。保留范围之外的空格、数字字面量和编码，拒绝有歧义的路径 |
| 记录 | 重复 `--where` 表示同时满足。CSV、TSV 用 `--field` 和 `--text`，自动处理分隔符、双引号和跨行内容。无表头用 `--no-header` 与 `col1` 等列名。如果文件开头的替换值编码后容易被误读为 BOM，编辑器会给这个字段加引号。JSONL 或对象数组用相对行的 `--path`。嵌套数组用 `--array`。`===` 区分数字和字符串。匹配数不符或后续记录损坏时不保存 |
| 同一文件多处修改 | `--edits -` 从标准输入读 UTF-8 JSON 数组，也接受内联数组。所有位置基于原文件。可组合字面值和行，另两类分别为纯字节、纯 JSON。记录条件单独调用。纯字节批次最多 4,096 步，其他批次最多 64 步。所有模式总计最多 4,096 个范围。相交或同起点会整组拒绝 |

以下示例都只预览。跨平台脚本可直接以 UTF-8 字节传入 `--edits -`，避免终端改写引号或非 ASCII 字符。

```powershell
& $sp write scratch.json --mode append --text "`n" --dry-run
& $sp edit examples/build.log --lines 3 --insert before --text 'review here' --dry-run
& $sp edit examples/build.log --lines 3-5 --delete --dry-run
& $sp edit examples/diagnostic.bin --bytes 4:4 --base64 AP8= --dry-run
& $sp edit examples/traffic.jsonl --where 'request === 20' --path /http/status --json 200 --dry-run
$steps = '[{"path":"/targets/0/name","text":"local"},{"path":"/targets/1/features","json":"[]"}]'
$steps | & $sp edit examples/settings.json --edits - --dry-run --show-changes
```

### 写入后断线 · v0.9.7

批准写入后，一起传入 `--idempotency-key KEY` 和 `--receipt-dir DIR`。私有回执目录必须与工作根目录分开。保留原来的根和回执目录，用 `status KEY` 查历史。加 `--check DEST` 可单独核对当前目标。先确认 `receipt.committed` 或中断记录里的 `confirmed`，再决定下一步。[断线复现实例、MCP 和恢复限制](recovery.zh-CN.md)

### 版本、回执与限制

- 已核对当前文件时可用 `--if-version`。它比较文件身份、长度和修改时间。需要核对内容时，用 `--dry-run` 取得 `plan`，去掉预览参数，保留同一目标、内容和备份路径，再加 `--if-plan`。两种条件可以一起使用。计划会校验目标、原始内容和预期结果，不能代替权限控制。使用标准输入时须重新提供相同内容。
- 预览最多列 8 处。`changes_omitted` 表示省略的数量。每侧最多 96 个字符或 96 个原始字节，二进制片段用 Base64 表示。`truncated` 标记片段截短。回执放不下时先减少展示，必要时返回 `BUDGET_TOO_SMALL`，不会只执行一部分修改。
- 成功时检查 `committed`。原地结果相同会返回 `changed:false`、`committed:false`，不新建备份。`bytes_written` 指完整落盘文件大小，`--expect-bytes` 约束结果总长度。`--max-input-bytes` 约束本次传入的写入内容或编码后的替换量。`edit --max-scan-bytes` 可限制原文件大小。
- 收到 `VERSION_CONFLICT`、`PLAN_CONFLICT`、`MATCH_COUNT` 或 `OVERLAP` 时重新读取并核对选择。`COMMIT_UNKNOWN` 或中断后必须检查目标和备份。备份一经创建就会保留，即使最后发布失败。
- 只在可信本地目录操作。使用默认策略修改时需在目标目录暂存完整结果，非空追加也一样。另存备份还需要原文件大小的空间。更新会检查文件版本并协调并发的 SpanPaw 写入。其他进程仍可在最后检查与改名之间替换路径。不提供跨文件事务、断电持久性或整文件删除。多硬链接、只读或特殊属性文件可能拒绝原地更新，可选择写新副本。
- 在 v0.9.5 中，使用版本保护的 `write --mode replace` 可以直接比较已知长度的输入。两端不同就能确认有变化，两端相同仍会检查完整中段。完全一致时跳过暂存和备份。中段出现差异时可能重读前缀。追加零字节原始数据也可以跳过暂存，追加空文本仍要检查原文件编码。预览和 `--if-plan` 继续核验内容。`--expect-bytes` 指最终文件长度，追加时包含原有部分。
- 结构化编辑的 JSON 原件和结果各限 32 MiB，单次替换内容合计也限 32 MiB，结构化记录最多 8 MiB。`--edits -` 输入最多 1 MiB。PDF、Office、图片和归档的提取位置不能用作原文件写入位置。
- 随包提供 [端到端检查](../tools/check_edits.py)。执行 `python -B tools/check_edits.py .\spanpaw.exe --stress` 可在临时目录验证恢复、编码、跨块和二进制修改。

**怎样减少大文件写入量**

| 已知条件 | 建议操作 | 需要的空间与保证 |
| --- | --- | --- |
| 已授权修改且手里有当前版本 | 用 `--edits -` 合并所有不重叠的字节范围，带 `--if-version` 一次提交 | 等长替换先比对目标字节。全部相同时跳过暂存，发生变化时暂存一份完整结果 |
| 需要先审查 | `--dry-run` 后保持参数，改用 `--if-plan` | 预览不写盘，但要处理完整内容。提交时重新核验内容，再发布结果 |
| 需要原件和新件 | 选择新路径 `--output`，或在原地更新时加 `--backup` | 前者保留原件，后者还要写出一份原件大小的备份 |
| 日志追加 | `write --mode append` 默认完整暂存。获准接受部分写入风险时，内联内容可加 `--strategy direct` 与 `--if-version` | 直接追加只核对新增范围，中途失败可能只写了一部分。见[增量读取和直接追加](#log-polling) |

批量坐标都相对于同一原件，字节范围从零开始、右端不含。示例 `[{"bytes":"0:2","text":"OK"},{"bytes":"8:9","text":"1"}]`。只对已确认的原始字节使用这些坐标。现有输入上限仍有效。不要把不同版本的坐标合并。

<a id="document-edits"></a>

### 文档、图片和压缩文件

先读目标范围。对某个路径执行 `inspect PATH --edit-hints`，或在授权的 `io_inspect` 传 `edit_hints:true`，得到不含文件正文的预览模板。v0.9.9 的文本和 JSON 模板会沿用显式指定的 `encoding`。模板里的坐标和值只是示例，需要用读到的目标替换。请分开请求 `fields` 和 `edit_hints`。对于 ZIP 内的工作簿，用选中的 `member` 取模板，再把 `sheet` 放到编辑预览中。没有模板时看 `edit_hint.next`。例如，编辑无法沿用 `bom_as_data` 的读取方式。先用 `--dry-run`，允许披露原文时才加 `--show-changes`。确认后去掉两个预览选项，把回执中的 `plan` 作为 `--if-plan`，其他选择和路径保持不变。模板无法判断每个文件的字体、保护状态或权限。

**原件在可写目录外时**，v0.9.6 的 MCP 会返回 `edit_hint.next` 和 `edit_hint.write_root`，省略 `preview`。例如，服务只允许写入 `out`，而原件是 `incident.zip`。要修改里面的工作表，请保留 `resource` 和 `member`，用返回的成员 `version` 作为 `if_version`，指定 `output` 为 `out/fixed.zip`，再用 `dry_run:true` 预览。确认后原件保持不变。

#### 新建和追加

```powershell
& $sp write brief.docx --text "复盘`n旧结论"
& $sp write summary.pdf --text "交付清单`n状态 200`f附录"
& $sp write plan.pptx --text "本周计划`n确定范围`f验收`n整理结果"
'[[ "id","ok","cost" ],[ "001",true,12.5 ]]' | & $sp write tasks.xlsx --sheet Tasks --json -
```

- `--text` 根据目标扩展名生成文件。想从 UTF-8 文本文件或标准输入转换，显式指定 `--as docx`、`xlsx`、`pptx` 或 `pdf`，例如 `write brief.docx --as docx --from brief.txt`。`--from` 省略 `--as` 表示原样复制，适合恢复备份。`--mode replace` 换掉整个文件，旧排版和元数据不会并入新文件。
- `--mode append` 追加到现有文件，DOCX 加正文段落，PPTX 接在最后一页后，PDF 增加新页，XLSX 从工作表最后一个已定义行的下一行开始写，空白行和隐藏行也计入。用 `first_row` 核对起始行。原地更新需通过版本或预览计划校验。PowerShell 双引号里 `` `n `` 是换行，`` `t `` 是制表符，`` `f `` 是换页符。换页符可分隔幻灯片和 PDF 页。
- XLSX 的 `--text` 按换行和制表符分隔，各格都作为文字。`--json` 支持由字符串、数值、布尔值或 `null` 组成的二维数组。长编号和超过 15 位有效数字的数用字符串。CLI 的 `--json -` 从 stdin 读一份 UTF-8 JSON，最多 8 MiB，允许 BOM。MCP 把 JSON 源码放进 `json` 字符串，内联请求内容上限 64 KiB，不能传标准流。
- 新建或追加 PDF 页面时，排版会按 Helvetica 的字宽为宽字母换行，并为中英文混排预留空间。每一行的字符都要能由同一种受支持的字体编码。例如 `应付 2300 元` 可写入，`应付 ¥2,300 元` 混排时会失败。可按提示检查自动换行后的页码和行号。需要保留这些字符时可改用 DOCX。
- 支持原生创建 DOCX、XLSX、PPTX 和 PDF，未实现旧式 DOC、XLS、PPT、启用宏的文档或 OpenDocument 转换。不要靠换后缀转换格式。

#### 定位与修改

```powershell
& $sp edit examples/incident.docx --paragraphs 14 --old web --new frontend --output review.docx --dry-run
& $sp edit examples/incident.pptx --slides 2 --old web --new frontend --output review.pptx --dry-run
& $sp edit examples/incident.pdf --pages 1 --old OVERVIEW --new REVIEWED --output review.pdf --dry-run
'[[200,21]]' | & $sp edit examples/traffic.xlsx --sheet Requests --cells C22:D22 --json - --output review.xlsx --dry-run
```

| 格式 | 选择和保留规则 |
| --- | --- |
| Word | `--paragraphs` 与 `read` 的正文段落号一致，包含表格内段落。`--old/--new` 可跨同一段的普通文字片段。整段替换用 `--paragraphs 2 --text ...`，插入另加 `--insert before` 或 `after`。保留未改的 XML 部件。含分页符或分栏符的段落不支持整段替换。开启修订跟踪或文档受保护时拒绝写入。关闭跟踪后，如目标段落有待确认的文字插入、删除、移动，或所在行、单元格有待确认的插入或合并，须先处理这些修订。若只有加粗、段落对齐等格式修订，可以修改普通文字，原格式修订会保留。域、公式、页眉页脚和文本框不作为普通正文编辑。 |
| PowerPoint | `--slides` 使用实际页序，提取文字时保留开头的空段。可替换形状或表格中同一段内的文字。不会重排元素或修改图片里的字。新增页使用独立文本框，追加到旧演示文稿时需要可识别的内部版式。 |
| Excel | 默认选第一个可见工作表。`--cells` 选单格或 A1 矩形。`--text` 把 `=1+1` 当原文，`--json 200` 写数字，`--delete` 清空选区，`--old/--new` 在选区字符串里定位。矩阵形状必须精确匹配。保留单元格样式，合并区域只改左上角。不能覆盖公式或受保护区域。结构化表的表头和已声明的汇总行请用电子表格软件修改，以便同步更新列定义、标签和公式。区域外的普通单元格仍可编辑。 |
| PDF | `--pages` 限制页码，`--old/--new` 仅处理可映射的文字指令。支持部分标准西文字体、生成的常用中文及可往返映射的部分内嵌字体。扫描页、签名、加密、线性化、共享表单内文字或无法表示的新字形会被拒绝。不会自动重排原页，替换后请用 PDF 阅读器复核。新建中文 PDF 使用阅读器的中文字体支持。 |

`--old` 默认要求在整个选择内恰好命中一次。`--expect-matches N` 可指定确切次数。一个文档可用 `--edits` 同时提交最多 64 项，以原件为准。位置重叠、命中数错误或任一项失败时整组不落盘。Word、PPT、PDF 坐标从 1 起，`text_byte` 是提取文字里的 UTF-8 偏移。Word XML 中实际的 CRLF 或 CR 都按一个 LF 计算，显式写入的 `&#13;` 保留为 CR。

Word 和 PowerPoint 的 `AlternateContent` 可包含同一内容的多个兼容版本。读取、搜索和编辑都采用第一个分支，其余分支保留原文。选择其他分支的阅读器可能显示不同文字。

普通 Excel 公式保留，修改数据后会清除公式缓存，跨工作表也一样。若 `recalculation_required:true`，请用 Excel 等表格软件重算并保存，期间没有缓存的值会读成空值。遇到无法安全清除结果的数组公式或模拟运算表时停止。编辑每批最多 4,096 个目标格，新建或追加每批最多 100,000 格。追加行不会自动扩展命名区域、表格或公式范围。

v0.9.9 对非公式错误格或 ISO 日期格显式写入文本时，即便新旧值看起来相同，也会改成文本类型。用 `--old/--new` 局部替换时，只有文字实际改变才会转换类型。用 `--dry-run --show-changes` 查看 `before_type` 和 `after_type`。例如将错误值 `#N/A` 写为字符串后，Excel 可按普通文字处理它。

v0.9.9 写入类似 `_x0030_x0031_` 的 Excel 编号时会保留字面文本。旧文件中如果连续的 `_x005F_` 让两种编号对应同一段 XML，读取沿用原有的不重叠解释。处理这类编号时，先用 `read book.xlsx --cells A1` 读取整格，与来源核对后再修改。

#### 静态图片

```powershell
'{"size":[320,180],"background":"#f5f4fb"}' | & $sp write tile.png --json -
'{"crop":[10,10,200,120],"rotate":90,"max_edge":160,"rects":[[0,0,30,16,"#2c416a"]]}' |
  & $sp edit tile.png --json - --output crop.webp --dry-run
```

支持 PNG、JPEG、WebP、BMP 和静态 GIF。以应用 EXIF 方向后的左上角为零点，依次裁剪 `[x,y,宽,高]`、顺时针旋转 `90/180/270` 度、翻转 `horizontal/vertical`、缩放、覆盖矩形。`resize:[宽,高]` 会指定精确尺寸，`max_edge` 等比缩小，两者只能选一个。`rects` 按顺序覆盖，颜色使用 `#RRGGBB` 或 `#RRGGBBAA`。新建时默认白色背景。

由输出扩展名决定编码。JPEG 的 `quality` 为 1 到 100，默认 90。JPEG 会损失精度，GIF 会限制颜色。拒绝透明像素直接转 JPEG、半透明转 GIF、动画和超过 8 位的通道。重新编码不会保留原始 EXIF、缩略图或色彩配置。每边最多 16,384 像素，总计最多 16,777,216 像素，最多 1,024 个矩形。图片指令最多 64 KiB。

#### 压缩包

```powershell
& $sp inspect examples/incident.zip --member reports/traffic.xlsx --edit-hints
& $sp edit examples/incident.zip --member reports/traffic.xlsx --cells C22 --json 200 --output checked.zip --dry-run
& $sp edit examples/traffic.jsonl.gz --where 'request === 20' --path /http/status --json 200 --output checked.jsonl.gz --dry-run
```

- ZIP 使用 `--member` 精确指定相对名称，子目录用正斜杠。`write --member` 指定**目标成员**，配合 `--from` 时把源文件的字节写入该成员。要读取源压缩包中的成员，用 `read ARCHIVE --member NAME`。新建的 ZIP 只有一个成员。`--mode append` 只加入新名称，`--mode replace` 配合 `--member` 只替换已有成员。`edit` 可以定位成员内的文字、JSON、表格字段、Office 内容或静态图片，支持一级归档。拒绝不安全名称、重复项、符号链接和加密成员。
- 重写 ZIP 成员或 Office 内部部件时，保留注释文本、原压缩方式、有效的 ZIP 修改时间，以及普通文件和目录的来源平台、目录标志和常规权限位。Unix 特殊权限位会清除。旧编码名称可能转为 UTF-8，自定义扩展字段可能丢失。依赖原始容器字节时请另存副本并保留原件。
- `.gz` 的文字写入和逻辑编辑默认以解压内容为目标。`write --from` 直接复制源字节，要压缩输入请同时给出解压后的文件名，例如 `write report.txt.gz --member report.txt --from report.txt`。追加后重建为一个 gzip 流，不保留原 gzip 头信息。编辑 `a.txt.gz` 并另存为 `b.txt.gz` 时，预览和提交结果都会保留源文件的 `member:"a.txt"`，并返回 `output_member:"b.txt"`。重读副本时可以省略 `--member`，也可以传新的成员名。直接按 `--bytes` 操作外层文件时不要传 `--member`。
- `offset_basis:"member"` 表示成员内坐标。编辑时可使用原包版本，或同一成员的最新读取版本。`backup` 和提交回执的 `version` 指向整个压缩包。其他成员内容不变，压缩包本身会重新生成。`--max-scan-bytes` 计入原包和所读取成员的展开字节。
- 若扫描预算在读取 ZIP 或 gzip 成员之前或期间耗尽，且无法确定成员版本，计数会返回 `state:"partial"` 和 `version:null`。搜索 ZIP 成员名时，版本号始终指向整个压缩包。
- 以上文档、图片和压缩容器的输入与结果各限 32 MiB，单个展开成员限 32 MiB。Office 单个 XML 部件最多 32 MiB，累计最多 64 MiB。替换操作不能用于安全抹除，文件中可能仍有历史内容、共享字符串、批注或其他可恢复数据。
- 在便携包中运行 `python -B tools/check_document_edits.py $sp` 即可复验。安装 python-docx、openpyxl、python-pptx、pypdf、pypdfium2 和 Pillow 后加 `--independent`，还会核对解析、公式、目标像素和未改页的渲染结果。

<a id="mcp"></a>

## MCP 接入

### MCP 客户端先看什么

- 首次连接先读取服务器说明和工具列表。按启用的工具操作，路径均相对于授权目录。普通调用优先。只读 MCP 默认有五个工具，`sample` 和 `next` 由 CLI 提供。
- 同一组独立文件用 `io_inspect`、`io_read` 或 `io_search` 的 `resource` 数组。核对每项状态。请求后续页时传单个文件和相应的 `cursor`。
- `io_pipeline` 只在明确列入 `--tools` 后出现。还要列出计划需要的操作并满足各自的授权条件。失败时先看 `failed` 和 `committed`，已提交的文件仍保留。

**已经用桌面包接入？** 它只读取安装时选择的目录。如果客户端使用 `mcpServers` 配置，可以让 SpanPaw 在本地生成。在包含 `spanpaw.exe` 和 `examples` 的目录运行下面这条命令。

```powershell
.\spanpaw.exe mcp --root examples --print-config
```

把输出中的 `spanpaw` 条目合并进客户端的 `mcpServers`，保留原有服务。命令会检查目录并自动填入程序和目录的绝对路径，仅打印 JSON。客户端可能从其他工作目录启动。绝对路径能定位此程序和获准读取的目录，避免同名相对路径指向别处。生成的配置留在本机，公开示例请写成相对路径命令。移动安装位置后请重新生成。macOS 和 Linux 可用 `./target/release/spanpaw mcp --root examples --print-config`。

默认提供五个只读工具。只选择愿意交给客户端的文件夹和字段。已用官方 Python 客户端验证 MCP `2026-07-28` 的直接发现和 `2025-11-25` 的旧版握手。

`--print-config --client codex` 输出 [Codex TOML](https://developers.openai.com/codex/config-reference)，`--client vscode` 输出 [VS Code 的 servers](https://code.visualstudio.com/docs/agents/reference/mcp-configuration)，`--client claude` 输出 [Claude 的 mcpServers](https://code.claude.com/docs/en/mcp)。只打印，不改配置。

便携包内的 `.agents/skills/query-local-files` 供 Codex 在当前项目内发现，普通 `skills` 目录供手动安装。初次打开时请确认信任该副本。命令 `python -B tools/check_codex.py .` 用隔离的临时项目和客户端配置验证发现结果，需要 Python 3.11+ 和本机 Codex CLI，不发起模型对话。

手动安装或升级时，请将 `skills/query-local-files/` **整个目录**复制到项目的 `.agents/skills/` 下，保留 `agents/` 和 `references/`。只更新程序不会更新已复制的技能。入口按需加载[读取与取证](../skills/query-local-files/references/reading.md)和[修改与恢复](../skills/query-local-files/references/writing.md)。技能本身不授予写权限。

可从便携包运行 `python -B tools/check_skill.py .\spanpaw.exe`。脚本在一次性工作目录中，通过实际 MCP 调用执行技能里的 JSON 示例，核对分页、修改副本和恢复结果。只想预览时可以说“`$query-local-files` 在 examples 的 incident.zip 里预览把 Requests!C22 改成数字 200，告诉我原值和需要重算的公式数，先别保存”。需要编辑授权才能运行预览。

**在便携包中检查编辑。** 在解压目录执行 `python -B tools/check_codex.py . --exercise-edits`。本机 Codex CLI 会在临时项目中创建日志副本，预览并修改第 21 条记录，核对越界、计划不符和旧版本三种拒绝结果，最后恢复 1,286 字节的原文。测试只给临时输出目录授权，不改日常客户端配置，也不调用模型。

加 `--exercise` 后，脚本会通过 Codex 显式调用全部五个只读工具。在临时只读会话里，核对全文、PDF、Word、图片原图和预览、工作表、幻灯片、压缩包、13 个跨文件命中位置和 3 个字节差异。24 条请求应有 6 次 5xx。该测试不发起模型对话，不能据此判断模型是否会主动选用工具。

在 v0.10.0 便携包中运行 `python -B tools/check_codex.py . --exercise --exercise-edits --structured-only`，还会核对行号起点、24 条打包记录、免重发两处替换内容的审批、完整回读和重复提交时的 `PLAN_EXPIRED`。这个配置用 `structuredContent` 读取数据，仍可接收图像块。测试在独立临时项目里完成。

**只读计数与预算。** 在 v0.10.0 便携包的解压目录运行 `python -B tools/check_codex.py . --exercise-counts --structured-only`。这项独立检查只开放 `query,pipeline`。Codex 先直接查询，再运行[重叠计数计划](../examples/overlapping-counts.json)，核对同一版本上的三个精确计数 6、2、1。扫描额度仅够两步时，第三步必须返回 `SCAN_LIMIT`、`state:partial`、`completed:2` 和空的 `committed`。全程使用临时项目，未调用模型。

同一检查还会通过 Codex 解析 `source_ref`，并对照 JSONL、gzip、XLSX 和 ZIP 内工作表的计数。单独的 `--exercise` 会读取 `packed_views`，再按返回的视图获取 Excel 第 22 行。

`--tools inspect,query` 同时限制工具列表和允许的调用。指定工具名单时，`--write-root` 需配合 `write` 或 `edit`。启用 `edit` 还要指定 `--allow-edit`。仅当客户端已能直接读取 `structuredContent` 时启用 `--structured-only`，它会省去兼容文本，原图仍通过 `content` 的图像块交付。默认保留[兼容文本](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)。

```json
{"name":"io_query","arguments":{"resource":"traffic.jsonl","where":["/http/status >= 500"],"pointers":true,"count_by":"service","limit":2,"compact":true}}
```

只读配置即可运行以上查询。预期 6 次错误，`api` 3 次，`worker` 2 次，另 1 次在 `other` 中。下面的 `io_read` 用 `range` 指定第 3–5 行。

```json
{"name":"io_read","arguments":{"resource":"build.log","view":"lines","range":{"first":3,"last":5},"max_bytes":512}}
```

这三行应包含第 4 行的 `error[E0308]`。MCP 要求路径相对于读取根，不能用 `-`。

优先读取 `structuredContent`。兼容文本块包含同样的紧凑 JSON。预算只计算一份 SpanPaw 响应，MCP 包装和重复文本会另外占用上下文。`io_query` 接受 `"where":[{"field":"ms","op":">=","value":200}],"select":["service","ms"]`。

### 按任务加载工具

下面两种配置选一条。第一条只读。第二条只启用 `io_edit`，需事先得到授权并备好 `examples/out` 目录。两条命令都只打印配置。实际接入时换成自己的工作目录。如果客户端只读文本块，省去 `--structured-only`。

```powershell
.\spanpaw.exe mcp --root examples --tools read,search --structured-only --print-config --client codex
.\spanpaw.exe mcp --root examples --write-root out --allow-edit --tools edit --structured-only --print-config --client codex
```

`--tools` 限定客户端能看到和调用的工具。支持 `structuredContent` 的客户端可用 `--structured-only` 省去重复的 JSON 文本块，工具列表保持不变。[查看测量结果](benchmarks.md)。客户端应先检查 `isError`。当预算连结构化错误都容不下时，回复可能仅用 `content[0].text` 给出 `BUDGET_TOO_SMALL` 等错误码。

### 在指定目录新建副本

下面是独立的配置示例。确认允许写入后，先准备一个空的 `examples/out` 目录。命令只打印配置。将它合并到客户端，重启服务并确认列出了 `io_query` 和 `io_write`。当前配置只能在 `out` 下新建。

```powershell
.\spanpaw.exe mcp --root examples --write-root out --tools query,write --print-config
```

只交付失败记录时，一次调用就够。回执应有 `matches=1`、`committed=true`、`bytes_written=380`。副本保留所有字段。

```json
{"name":"io_write","arguments":{"resource":"out/failed.txt","from":"jobs.csv","where":["status = failed"],"report_fields":["job","code"]}}
```

如果需要先审阅再导出，可用 `offsets:true` 只查编号和原始位置。下面的样例命中 `run=a18`，第 2 条记录跨两行，范围 `[34, 91)`。

```json
{"name":"io_query","arguments":{"resource":"events.csv","where":["stage = build"],"select":["run"],"offsets":true,"max_bytes":512}}
```

批准保存这条完整记录后，把 `<query.version>` 换成刚才 `structuredContent.version` 的值。区间和长度也应从当次结果取得。以下数字只适用于随包的 `events.csv`。

```json
{"name":"io_write","arguments":{"resource":"out/selected.csv","from":"events.csv","bytes":"34:91","if_source_version":"<query.version>","expect_bytes":57}}
```

预期保存 57 字节，不含表头。若收到 `VERSION_CONFLICT`，重新查询并核对选区，不能只更新版本号。

内联输入解码后最多 64 KiB。较大的文件用 `from` 在本地复制。

### 仅在指定目录允许修改

未指定写入根时 MCP 只读。只加 `--write-root out` 时，`io_write` 仅能新建。额外启用 `--allow-edit` 后，`io_write` 可追加和替换，`io_edit` 可修改文件。下面假设 `examples/out` 已存在。只开放检查和编辑两个工具，配置只打印到终端。

```powershell
.\spanpaw.exe mcp --root examples --write-root out --allow-edit --tools inspect,edit --print-config
```

这是一套单独的编辑配置。启用后只能调用 `io_inspect` 和 `io_edit`。前面的导出流程需要使用上面的新建配置。预览样例会显示原值，请先确认可以查看。

```json
{"name":"io_edit","arguments":{"resource":"jobs.csv","where":["job = build-cli"],"field":"status","text":"reviewed","output":"out/reviewed.csv","dry_run":true,"show_changes":true}}
```

应看到第 2 条记录的 `failed` 改为 `reviewed`，`bytes_written=0`。此时没有创建 `out/reviewed.csv`。只要求预览时，到此停止。

在客户端核对预览后，保留 `resource`、`output`、条件和新值，移除 `dry_run`、`show_changes`，将回执的 `plan` 原样传入 `if_plan`。`resource` 可以在读根内，另存路径和备份路径必须在写根内。要改原件，原件也必须在写根内。一次请求仅编辑一个文件。批量修改在 `edits` 中直接传数组。内联编辑参数的字符串合计最多 64 KiB，记录更新限制替换值。MCPB 仍默认只读。

**重复读取。** 对至少 1 MiB 的文件，常驻服务可以在内存中记住已验证的行或记录位置。后续按范围读取时，可直接跳到附近。索引只存坐标，不保存原文。每次操作仍重新打开来源并检查版本。物理行、CSV、TSV、JSONL 和不同编码分别记录。最多保留 8 份索引，每份最多 2048 个位置，坐标合计上限 256 KiB。退出服务后清空。

首次扫描仍要读数据。再次搜索也可能需要扫描整个文件。单次 CLI、标准流、游标续读和指定 `max_scan_bytes` 的读取不使用这份索引。按行传输需提供 `if_source_version` 才能复用。已知字节范围时，可以直接使用 `bytes`。

[命令与参数速查](#option-reference) 同时列出 CLI、MCP 和授权条件。

### 大日志还在扫，先读一份配置

从 v0.8.0 起，只读服务可启用 `--parallel-reads`。客户端需要能按 JSON-RPC 的 `id` 对应回复。在便携目录运行下面的命令。

```powershell
.\spanpaw.exe mcp --root examples --tools inspect,read,search,query,pipeline --parallel-reads --print-config
```

命令会打印启动配置。去掉 `--print-config` 就会启动标准流服务。客户端可以先对 `build.log` 发出精确计数的 `io_search`，随即给 `io_read` 发送 `{"resource":"settings.json","full":true}`。两条回复谁先到都可以。有依赖关系的调用请先等到前一步结果。

- 普通任务运行期间，可额外执行一个单路径的简单 `io_inspect` 或 `io_read`。读取使用 `full`、`lines` 或 `bytes`，回复上限不超过 64 KiB。小回复也可能需要长时间扫描，无法保证一定先返回。 v0.9.5 也支持符合条件的打包行选择，例如 `{"resource":"build.log","lines":"2-4","packed":true,"compact":true}`。
- 查询、搜索、多文件批次、文档解析、流水线仍由原来的工作线程依次执行。该线程处理一条请求时最多再排队一条，排满会暂停接收后续输入。回复按完整 JSON 行写出。输入正常结束时，会处理完已接收的请求。
- 默认配置保留顺序。这个选项不能与 `--write-root` 或 `--allow-edit` 同用。[计划内的独立计数](pipeline.zh-CN.md#shared-counts)无需这个开关就可能同时读取。结果、错误和提交仍依照计划顺序确认。没有额外的取消接口，也不提供多个请求共用的文件快照。[实测及原始结果](benchmarks.md#overlap)

<a id="states"></a>

## 状态和恢复

| 状态 | CLI 退出码 | 下一步 |
| --- | --- | --- |
| `done` | 0 | 已完成。计数看 `count`，排名还要看 `missing` 和 `other`，首条命中不能证明唯一 |
| `more` | 0 | 使用 `next` 续读 |
| `error` | 2 / 3 / 4 | 依次检查参数、字段或预算，输入输出或权限，版本、创建冲突或命中数 |
| `partial` | 5 | 读取或输出未完成。检查 `bytes_written`，必要时用稳定文件重新执行 |
| `unknown` | 6 | 先检查目标。`VERIFY_FAILED` 且 `committed:true` 表示已发布，回读核验未通过 |

预算不足时，部分输出和未知提交的回执会优先保留状态、已写字节数或提交信息。若连最小回执都放不下，CLI 在标准错误提示，仍保留退出码 5 或 6。管道可能已经收到数据，先核对再重试。MCP 对失败、部分结果和未知提交设置 `isError`。

仅对受信任的本地根目录启用访问。路径检查会拒绝越界、链接、Windows 重解析点、设备名和备用数据流。版本依据文件身份、长度和修改时间，保留这些元数据的改动可能无法检测。路径校验不能代替操作系统隔离。将文件内容视为不可信数据。远程地址返回 `UNSUPPORTED`。旧版 `.doc`、`.xls` 和 `.ppt`仍支持字节读取、比较和复制。

<a id="option-reference"></a>

## 命令与参数速查

命令表来自本版可执行程序的帮助，字段名来自 MCP 工具清单。只列出程序接受的选项。文件格式、视图、权限和参数组合仍会限制实际用法。先运行 `spanpaw help 命令名`，例如 `spanpaw help query`。

- CLI 向操作传入路径，MCP 用相对于根目录的 `resource`。对比时另传 `other`。独立文件可以在 inspect、read、search 中传入 1–64 个路径。
- MCP 没有单独的 sample 或 next 工具。只读一部分可用 `io_read` 和 `limit`。继续上一个请求时，给原工具传回 `cursor`。`range` 是部分视图可用的 MCP 范围写法。
- 表中“—”表示没有对应的同名 MCP 请求字段。服务启动选项由客户端配置。创建、编辑和计划各自检查工具列表及授权。
- v0.8.0 增加 `pipeline` 和 `mcp --parallel-reads`。CLI 的 `--file`、`--stdin` 用于提交计划，MCP 的 `io_pipeline` 直接接收 `steps` 和可选的 `return`。[查看步骤与限制](pipeline.zh-CN.md)
- v0.9.0 为行和记录新增 `packed`，编辑新增 `replace`、`compact` 和 `verify`。启用缓存时，`io_edit` 会列出 `reuse`。从 v0.9.8 起，获得编辑权限的 `io_pipeline` 也能[复用整组预览](pipeline.zh-CN.md#group-reuse)。
- `inspect` 无 `--compact`。发现字段时先核对 `truncated`。只需一项时用 `read --path` 或按位置选择。做多项修改时使用一组 `edits`，坐标全部基于原件。

<!-- spanpaw:options -->

| 要做的事 | CLI | MCP |
| --- | --- | --- |
| 识别格式、编码、字段与可用操作 | `inspect` | `io_inspect` |
| 抽看前几条，判断后续怎么读 | `sample` | — |
| 按行、页、单元格、路径或字节读取，也能分页读完 | `read` | `io_read` |
| 搜索文件或按文件名模式搜索目录，返回命中行、位置、上下文或计数 | `search` | `io_search` |
| 按条件筛行、选列、统计和排名 | `query` | `io_query` |
| 按行或字节比较，保留变化位置和两侧值 | `diff` | `io_diff` |
| 新建文件或目录，原样导出，受保护地追加或替换 | `write` | `io_write` |
| 预览、按行限定替换范围、局部修改、另存和备份 | `edit` | `io_edit` |
| 从书签继续。MCP 用原调用的 cursor | `next` | — |
| 复用片段、核验导出、合并计数或一起审批多文件修改 | `pipeline` | `io_pipeline` |
| 查询操作键的历史回执，按需核对目标或备份（v0.9.7） | `status` | `io_status` |
| 以指定权限启动本地服务或打印客户端配置 | `mcp` | — |
| 用 help --agent 速查，追加命令名或参数名可单独查询 | `help` | — |

### 发现与读取

| CLI 参数 | 适用命令 | MCP 字段 | 用法 |
| --- | --- | --- | --- |
| `--root` | 全局 | — | 限制本地路径范围。MCP 启动时必填 |
| `--as` | inspect, sample, read, search, query, write, edit | `as` | 显式指定格式。query 只接受 csv、tsv、jsonl、json |
| `--encoding` | inspect, sample, read, search, query, diff, write, edit | `encoding` | 指定文本编码。无 BOM 的 UTF-16 需要指定字节序 |
| `--delimiter` | inspect, sample, read, search, query, write, edit | `delimiter` | CSV 或 TSV 的单字符分隔符 |
| `--no-header` | inspect, sample, read, search, query, write, edit | `no_header` | 把第一行当作数据，字段名从 col1 开始 |
| `--bom-as-data` | inspect, sample, read, search, query, write | `bom_as_data` | 按回执保留正文开头的 BOM 字节。表格配 no_header，纯文本用 read --full --as text |
| `--member` | inspect, sample, read, search, query, write, edit | `member` | ZIP 成员或 gzip 名称。write 指定目标成员。读取和编辑成员时，偏移从解压内容起算 |
| `--sheet` | inspect, sample, read, search, query, write, edit | `sheet` | 工作表名。默认读第一张可见表。直接查询 ZIP 内唯一工作簿可用 --sheet |
| `--fields` | inspect | `fields` | 发现列名、JSON 路径和类型。核对覆盖范围 |
| `--sample-rows` | inspect | `sample_rows` | JSONL 字段发现抽样 1–1000 行，默认 32 |
| `--capabilities` | inspect | `capabilities` | 按格式和当前授权列出候选操作与限制 |
| `--edit-hints` | inspect | `edit_hints` | 在允许编辑时查看适用的修改预览模板 |
| `--view` | sample, read, search, query, diff | `view` | 切换视图，例如 entries、sheets 或 bytes。取值随操作变化 |
| `--since` | read | `since` | 按 start、end 或检查点增量读取只追加的文件。下次把 checkpoint 传给 since |
| `--full` | read | `full` | 按页读完整原文。文本拼接，二进制逐页解码 Base64 |
| `--max-edge` | read | `max_edge` | 预览图长边上限 1–8192 像素，移除元数据 |
| `--ocr` | read | `ocr` | 显式启用本地图片或 PDF 识别。每次最多 8 页 |

### 位置与筛选

| CLI 参数 | 适用命令 | MCP 字段 | 用法 |
| --- | --- | --- | --- |
| `--bytes` | sample, read, diff, write, edit | `bytes` | 字节区间从 0 起，START:END 不含终点 |
| `--lines` | sample, read, search, diff, write, edit, pipeline | `lines` | 行号从 1 起，包含两端。搭配 old/new 或 replace 时只在所选行内匹配 |
| `--rows` | sample, read, search, query, write | `rows` | 按记录号选择。表头、嵌入换行和工作表行号会影响位置 |
| `--pages` | read, edit | `pages` | 按 PDF 页选择，页码从 1 起 |
| `--paragraphs` | read, edit | `paragraphs` | 按 Word 正文段落选择，段号从 1 起 |
| `--slides` | read, search, edit | `slides` | 按演示顺序选择幻灯片，从 1 起 |
| `--cells` | read, search, edit | `cells` | 读取、搜索支持 Requests!C22 或 A1:D8。编辑时用 A1 范围，表名单独传入 |
| `--path` | sample, read, write, edit | `path` | 用 JSON Pointer 定位值。键名里的斜杠写成 ~1 |
| `--array` | query, write, edit | `array` | 指向要筛选的对象数组，默认根数组 |
| `--pointers` | query, write, edit | `pointers` | 将 JSON 字段名按指针解释，点号仍是字面字符 |
| `--contains` | search, write | `contains` | 字面查找。搜索词用 -e 或 --contains 指定。ZIP 默认只搜成员名，names_only 为 true |
| `--glob` | search | `glob` | 用 -g 递归搜索一个目录内的文本文件。模式用 / 分隔，跳过点开头的条目、链接和本地忽略项 |
| `--where` | query, write, edit | `where` | 所有条件须同时成立。=== 和 !== 在 JSON、JSONL 和 XLSX 查询中区分类型。io_query 接受单条字符串或条件数组 |
| `--select` | query | `select` | 指定列。CLI 用逗号分隔，MCP 用列名数组。保留列名中的空格 |
| `--count` | search, query | `count` | 只统计命中行或记录。同一行多次出现只计一次。先核对 exact |
| `--count-by` | query | `count_by` | 按出现次数排名。核对 missing 和 other |
| `--first` | search, query | `first` | 首个匹配即返回，不能证明唯一 |
| `--reverse` | read, search | `reverse` | 按物理行倒序，从末尾第 1 行开始 |
| `--snippet` | search | `snippet` | 保留首个命中附近的指定字符数 |
| `--context` | search | `context` | 用 -C 取每个命中前后各 1–50 行，按原文顺序返回。可加 first 只看一处 |

### 回应、分页与预算

| CLI 参数 | 适用命令 | MCP 字段 | 用法 |
| --- | --- | --- | --- |
| `--offsets` | sample, read, search, query | `offsets` | 可用时附原文区间，行和记录包含结束符 |
| `--locations` | search, query | `locations` | 只要位置，省略值 |
| `--packed` | read, search, query, diff | `packed` | 顺序读行从 first_line 起逐行返回字符串。搜索、记录、反向或带偏移时按 columns 返回数组。字节 diff 按绝对偏移合并稀疏差异 |
| `--compact` | inspect, sample, read, search, query, diff, edit, pipeline | `compact` | 保留位置与续读信息。inspect 保留版本。流水线计数可用 source_ref 共用来源说明 |
| `--limit` | sample, read, search, query, diff, next | `limit` | 限制每页条数或显示组数。默认值取决于操作 |
| `--max-bytes` | inspect, sample, read, search, query, diff, write, edit, next, pipeline, status | `max_bytes` | 限制单份 JSON 回复的 UTF-8 字节，包含末尾换行 |
| `--max-tokens` | inspect, sample, read, search, query, diff, write, edit, next, pipeline, status | `max_tokens` | 按 o200k_base 限制一份回复。协议封装另计 |
| `--max-scan-bytes` | inspect, sample, read, search, query, diff, write, edit, next, pipeline | `max_scan_bytes` | 限制扫描量。检查 partial 或操作错误 |
| `--cursor` | sample, read, search, query, diff | `cursor` | 沿用相同选择条件，把上次的 next 传回 |
| `--save-next` | sample, read, search, query, diff, next | — | 将续读信息写入受信任的书签文件 |

### 保存与修改

| CLI 参数 | 适用命令 | MCP 字段 | 用法 |
| --- | --- | --- | --- |
| `--kind` | write | `kind` | 新建文件或目录，默认文件 |
| `--strategy` | write | `strategy` | 追加默认 staged。direct 要求版本，只读回新增范围，中断可留下部分内容 |
| `--mode` | write | `mode` | 默认 create。append 和 replace 需要修改授权及保护条件 |
| `--from` | write | `from` | 指定复制来源。可选择原文范围或完整匹配记录 |
| `--include-header` | write | `include_header` | 导出 CSV 或 TSV 记录时带原表头 |
| `--report-fields` | write | `report_fields` | 唯一命中时限制回执字段，副本仍含全部字段 |
| `--all-matches` | write, edit, pipeline | `all_matches` | 复制所有匹配项或预览全部字面量替换。每个旧值至少命中一次，修改须凭计划提交 |
| `--text` | write, edit | `text` | 按字面值提供文本，包括字符串单元格 |
| `--json` | write, edit | `json` | JSON 源文本，可表示数字、矩阵或图片操作。MCP 传字符串 |
| `--base64` | write, edit | `base64` | 提供标准带填充 Base64 编码的原始字节 |
| `--bom` | write | `bom` | 新建或替换文本文件时添加 Unicode 字节序标记 |
| `--field` | edit | `field` | 配合 where 修改 CSV 或 TSV 的一列，列名不可全为空白 |
| `--replace` | edit, pipeline | `replace` | 重复传入 1–64 对 OLD NEW，默认每对在每份原文中恰好命中一处，不能重叠。MCP 传二元数组列表 |
| `--old` | edit | `old` | 指定非空原文，默认只允许一处 |
| `--new` | edit | `new` | 替换 old 的内容。空字符串移除匹配文本 |
| `--insert` | edit | `insert` | 在行区间或 Word 段落之前或之后插入 |
| `--delete` | edit | `delete` | 删除行、字节或清空单元格 |
| `--edits` | edit | `edits` | 同一原件的多处变更。通常最多 64 项，纯字节区间最多 4096 项 |
| `--output` | edit | `output` | 另存到未占用的新路径，保留原件 |
| `--receipt` | write | — | 原始字节写向标准输出时，成功回执发到标准错误 |

### 写入保护

| CLI 参数 | 适用命令 | MCP 字段 | 用法 |
| --- | --- | --- | --- |
| `--dry-run` | write, edit, pipeline | `dry_run` | 预览并保留 plan。用于流水线顶层时预览一组独立修改 |
| `--summary` | pipeline | `summary` | 仅整组审批。预览保留文件、次数、是否变化和备份意图，省略位置和样本。提交返回核验与版本 |
| `--show-changes` | edit, pipeline | `show_changes` | 仅预览时返回前后值片段，可能含敏感信息 |
| `--if-plan` | write, edit, pipeline | `if_plan` | 按已审批的 plan 提交，保持路径、选择和保护条件不变。整组提交前先复核所有原件 |
| — | io_edit | `reuse` | 仅 MCP。预览时明确启用，在同一进程内保留参数 5 分钟。获批后用相同路径、reuse 和 if_plan 提交一次 |
| — | io_pipeline | `reuse` | 仅 MCP 整组审批。两次都启用，批准时按原序逐步重发 id、op、resource 和原有的 backup，省略修改内容 |
| `--verify` | edit | `verify` | 与 if-plan 一起使用，重新打开完整结果并核对字节。另查 committed 与 verified |
| `--if-version` | write, edit | `if_version` | 要求被改文件仍符合已知版本 |
| `--if-source-version` | write | `if_source_version` | 复制前核对来源版本，防止复用过期位置 |
| `--expect-bytes` | write, edit | `expect_bytes` | 要求最终字节数与预期一致 |
| `--expect-matches` | write, edit | `expect_matches` | 限定匹配总数，默认为 1。编辑接受 1 至 4,096，筛选导出可在扫描限制内指定更大的正数 |
| `--backup` | write, edit | `backup` | 修改前把原件保存在未占用的路径 |
| `--max-input-bytes` | write, edit | `max_input_bytes` | 限制写入输入或编码后的修改内容，区别于回执上限 |

### 断线与重试（v0.9.7）

| CLI 参数 | 适用命令 | MCP 字段 | 用法 |
| --- | --- | --- | --- |
| `--receipt-dir` | write, edit, pipeline, status, mcp | — | 已有的私有回执目录，必须和 root 分开。MCP 仅在启动时配置 |
| `--idempotency-key` | write, edit, pipeline | `idempotency_key` | 一次文件写入使用一个唯一键。原请求重发返回历史摘要。status 把键作为位置参数 |
| `--check` | status | `check` | 按写入时的路径核对目标或备份。观察结果和历史回执分开报告 |

### 流水线与 MCP 服务

| CLI 参数 | 适用命令 | MCP 字段 | 用法 |
| --- | --- | --- | --- |
| `--file` | pipeline | — | 从授权根内的文件读取流水线计划，也可以直接列出待替换的文件路径 |
| `--stdin` | pipeline | — | 从标准输入读取计划。与 file、from-search 和路径列表互斥 |
| `--from-search` | pipeline | — | 从文件或 - 读取一张完整的目录搜索页，须有逐文件版本，不接受续页。先预览一对替换值，每行须命中一次 |
| `--max-ranges` | pipeline | `max_ranges` | 计划内不连续区间总数，默认 262144，上限 1048576 |
| `--write-root` | mcp | — | 允许在已存在的授权子目录中创建文件 |
| `--allow-edit` | mcp | — | 配合 write-root 启用受保护的修改 |
| `--tools` | mcp | — | 仅公开逗号分隔的工具名单，流水线需显式选择 |
| `--structured-only` | mcp | — | 客户端能读取 structuredContent 时省去重复 JSON 文本 |
| `--parallel-reads` | mcp | — | 只读服务允许独立的小型读取并发返回。按请求 ID 匹配 |
| `--print-config` | mcp | — | 打印含本机路径的配置，不修改客户端 |
| `--client` | mcp | — | 选择配置格式，支持 codex、vscode、claude |

### 帮助

| CLI 参数 | 适用命令 | MCP 字段 | 用法 |
| --- | --- | --- | --- |
| `--help` | 全局 | — | 显示所选命令的完整帮助 |
| `--version` | spanpaw | — | 打印当前程序版本 |
| `--agent` | help | — | 放在 help 后。help --agent query --where 只查筛选语法 |

<!-- /spanpaw:options -->

## 性能与缓存

**JSON 数组翻页。** 读取普通 JSON 数组的后续页时，复用原来的 MCP 会话和返回的 `next`。对 128 KiB 至 32 MiB 的本地 UTF-8 JSON，第一页校验完整文档。服务最多记住 64 个已发出的续读标记及其数组边界、文件版本和系统变更时间，不保留数组内容。续读时重新打开文件并核对请求。无筛选的小页会参考前面记录的大小预读，遇到长记录再按需扩展。标记未知或被淘汰、换进程、其他编码、压缩包成员、聚合查询、带 `max_scan_bytes` 或无法获取变更时间时，仍走常规读取和游标校验。`SPANPAW_NO_CACHE=1` 可关闭这项优化。版本过期会导致游标失效。

批量读取可提交 1 至 64 个路径。满足条件且至少 8 个文件的批次使用最多 8 个工作线程准备有限大小的结果，再按请求顺序组装。注意总预算和每个文件的状态。密集的 UTF-8 JSONL 计数和导出可用最多 4 个线程，在 4 MiB 窗口中处理完整记录。标准流、提前返回和不确定的记录走常规读取。MCP 默认按顺序处理各次请求。[只读服务可同时接收一项独立的小读取](#大日志还在扫先读一份配置)。

同一文件有多处变更时，把互不重叠的操作放进 `edits` 或 `--edits -`。审核后按计划提交会暂存完整结果。备份可以在最终内容复核时同步写出。使用 `if_version` 时，如果每处替换都保持原来的字节宽度，程序会核对这些区间，全部相同就跳过暂存。默认 `staged` 在目标目录暂存完整结果，非空追加也一样。符合条件的区间修改可以在支持的文件系统上克隆未变的数据块，仍应按完整文件预留空间。只有明确选择 `--strategy direct` 的追加才会直接写文件尾，中断时可能只写入一部分。

<a id="v070-checks"></a>

## v0.7.0 的 15 个修复怎么核对

先看 `state` 和 `exact`。遗漏信息描述的是当前选择中需要人工复查的位置。`partial` 的计数只表示已确认的命中，CLI 返回 5。搜索得到 0 条时也要检查这些字段。

| 报告 | 读取或写入时的变化 |
| --- | --- |
| [#6](https://github.com/yiguoyi1/SpanPaw/issues/6) | **PDF 编码**　优先使用 `ToUnicode`。遇到带 `ActualText` 的标记内容时采用替代文字，避免把同一批字形重复拼入。替代文字不能直接当作可编辑的绘制指令。 |
| [#7](https://github.com/yiguoyi1/SpanPaw/issues/7) | **PDF 位置**　根据文字位置、方向和字宽处理跨文字块的空格与换行。上下行的 `12` 和 `34` 保持分开，同一行的 `RESULT 12` 和 `48` 能连续搜索。Word 在汉字和英文或数字之间加入的小幅排版间距不会自动变成空格，真实空格仍保留。间距判断依赖字体和坐标，复杂分栏仍应对照页面。 |
| [#8](https://github.com/yiguoyi1/SpanPaw/issues/8) | **PDF 表单**　读取可见字段的文本、选项和支持的勾选状态，缺值时尝试外观流。`form_fields` 记录读到的字段数。密码字段不输出明文。遇到不能解释的可见域，检查 `form_omissions.pages`。暂不填写表单。 |
| [#9](https://github.com/yiguoyi1/SpanPaw/issues/9) | **Word 符号**　识别常见 Symbol、Wingdings 系列符号。无法映射的符号保留 U+FFFC 占位，段号见 `symbol_omissions.paragraphs`。 |
| [#10](https://github.com/yiguoyi1/SpanPaw/issues/10) | **Word 拼音**　保留注音的底字，跳过读音。“长沙”可以按原词检索。 |
| [#11](https://github.com/yiguoyi1/SpanPaw/issues/11) | **Excel 数字**　对保存为冗长小数或科学计数法的浮点值使用可还原的短十进制表示。`rate = 0.07` 和 `rate <= 0.07` 都能匹配 `7.0000000000000007E-2`。纯整数字面值和 CSV、JSON 的十进制比较规则保留。 |
| [#12](https://github.com/yiguoyi1/SpanPaw/issues/12) | **Excel 图表页**　`read book.xlsx --view sheets` 区分 `kind: worksheet` 和 `kind: chartsheet`。默认读写第一张可见的数据工作表。图表页只能列出，不能选单元格。 |
| [#13](https://github.com/yiguoyi1/SpanPaw/issues/13) | **Excel 共享公式**　按目标单元格平移相对引用，保留绝对引用。只读填充区域中的一格也能取到公式。计算结果仍取自保存的缓存，改动后在表格软件中重算。 |
| [#14](https://github.com/yiguoyi1/SpanPaw/issues/14) | **PPT 公式**　读取受支持的 Office 数学公式，跳过重复的兼容图层。`math_omissions.slides` 列出需要查看原式的幻灯片号。 |
| [#15](https://github.com/yiguoyi1/SpanPaw/issues/15) | **ZIP 成员名**　无明确标记时尝试解码旧版中文成员名。`name_encoding_inferred: true` 表示存在推断。已确认 GBK 时，用 `search pack.zip --view entries --encoding gbk --contains 报告 --count` 核对。成员名不支持 UTF-16。配合 `--member` 时，`--encoding` 针对成员内容，可以读取 UTF-16 文本。 |
| [#16](https://github.com/yiguoyi1/SpanPaw/issues/16) | **无 BOM 的 UTF-16**　默认文本搜索遇到空字节会提示核对编码。已知字节序时加 `--encoding utf-16le` 或 `utf-16be`。若原件确为含空字节的 UTF-8，可明确指定 `--encoding utf-8`。 |
| [#17](https://github.com/yiguoyi1/SpanPaw/issues/17) | **GBK 表格**　CSV、TSV 字段解码失败时提示检查编码。确认后加 `--encoding gbk`，`--as csv` 只指定格式。 |
| [#18](https://github.com/yiguoyi1/SpanPaw/issues/18) | **短横线**　`--contains "--- FAIL"` 和 `--text "-5"` 可直接传值。字面文本与开关同名时，用 `--text=--dry-run`，另传 `--dry-run` 才会预览。 查找负数可写 `-e -1.5`，替换负数可写 `--replace -1.5 -20`。其他像开关的字面量请用 `--old=… --new=…` 或显式 JSON 步骤。 |
| [#19](https://github.com/yiguoyi1/SpanPaw/issues/19) | **标准输出**　`write - --from input.txt --lines 1 --encoding gbk --receipt` 先检查回执预算。预算不足时不会输出数据字节。管道已接收的数据无法撤回，遇到其他错误先检查接收端。 |
| [#20](https://github.com/yiguoyi1/SpanPaw/issues/20) | **Windows OCR**　根据识别框距离拼接相邻汉字，保留英文单词间隔和较宽的栏间距。`实验报告编号 73122` 中的汉字可以连读。结果仍受图像清晰度和已安装语言影响。 |

## 核对文档里的单位、编号和公式

v0.9.6 保留了 v0.6.1 的以下修复。请重新读取此前受影响的文件。

- **PDF** · 标准 Type 1 Symbol 字体缺少编码、Unicode 映射和字体描述符时，按内置字符表提取。示例中的 `5 µm` 与普通字体的 `5 mm` 分别命中自己的页。默认映射用 `µ`（U+00B5）。文档显式指定的 `μ`（U+03BC）会保留，两种写法在精确搜索时有区别。`exact` 说明命中页统计已完成，关键数值仍应与原页面核对。
- **PDF 内嵌文字块** · 按 `Do` 指令的绘制顺序读取 Form XObject，支持嵌套和重复绘制。第 1 页直接写 `RESULT 1248`，第 2 页通过文字块绘制相同内容时，搜 `1248` 会命中两页。同页重复绘制仍按一页计数。未调用的资源和图片像素不参与文字搜索。每页最多嵌套 32 层、调用 16,384 次，按调用累计的文字块内容上限为 32 MiB。循环引用或超限会返回错误和页号。
- **Excel** · 以工作表中看到的 `A_x0001_B` 查询。共享字符串、内联字符串和缓存的字符串公式结果按文本元素还原一次。`_x005F_x0001_` 表示字面文本 `_x0001_`。公式表达式原样保留。
- **Word** · 排版制表位不产生正文字符。正文里的 Tab、行首 Tab 和定位制表符会保留。搜索 Tab 只匹配实际包含该字符的段落。
- **Word 公式** · 正文中的原生公式（OMML）保留 `37.5±0.08 mg/L`、`p<0.001` 等文字。普通分式和上下标按 `(12)/(34)`、`(x)^(2)`、`(A)_(9)` 展开，不求值。矩阵、无分数线的堆叠等暂不支持的结构会让该条公式显示为占位符 U+FFFC，避免把两边的数字拼起来。

正文项的 `math_omitted:true` 提醒你核对原公式。`math_omissions.total` 统计当前选区从续读起点往后受影响的段落数，`math_omissions.paragraphs` 最多列出前 8 个段号。同段多处遗漏只计一次。搜索没有命中时也要看这个字段。受影响的搜索计数返回 `state=partial`、`exact=false`（CLI 退出码 5），只能报告已匹配的段数。用 `read 文件.docx --paragraphs 4` 核对第 4 段的上下文，公式本身请在原文中查看。

## 从 AgentIO 0.3.1 迁移

程序名由 `aio` 改为 `spanpaw`，Windows 使用 `spanpaw.exe`。在新程序所在目录执行 `.\spanpaw.exe mcp --root examples --print-config --client codex`，把 `examples` 换成获准读取的目录。用生成的 `spanpaw` 配置替换该项目原来的 `agentio` 条目，保留其他服务。若原来限制了工具范围，生成配置时也要传入相同的 `--tools` 参数。重新检查写入权限后再重启客户端。`io_read`、`io_query` 等工具名保持不变。

同一根目录下，源文件和选择未变化时，`.\spanpaw.exe next page2.aio` 仍可读取 0.3.1 的书签。新书签使用 `spanpaw_page` 标识，建议保存为 `page2.spanpaw`。旧版程序无法读取新格式。遇到 `STALE_CURSOR` 时从原选择重新开始。
