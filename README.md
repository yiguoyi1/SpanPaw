<p align="center">
  <img src="examples/brand/spanpaw-cover.png" width="100%" alt="SpanPaw · 小熊猫用放大镜定位文件中标出的一行">
</p>

<p align="center">
  <strong>中文</strong> · <a href="README.en.md">English</a> · <strong><a href="https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.10.0">v0.10.0</a></strong> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SHA256SUMS">SHA-256</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-source.zip">源码</a>
</p>

# SpanPaw 使用说明

SpanPaw 让你和 AI 助手在本地读写文件、目录和标准流。可以**只改搜索命中的行**，也可以从 **ZIP 里的 Excel** 查到日志原文，带着位置和版本继续核对。一个 Rust 程序提供 CLI 和 MCP，基础读写无需 Python 或 API 密钥。

**Windows x64** · [便携 ZIP，含样例](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-windows-x86_64.zip) · [只读 MCPB](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-windows-x86_64.mcpb) · [校验值](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SHA256SUMS)

Windows 程序未提供发布者签名。核对下载来源和校验值后，将 ZIP 解压到新目录，在 `SpanPaw` 文件夹打开 PowerShell。命令行可离线运行。

**v0.10.0** · [流水线](docs/pipeline.zh-CN.md)会在写入前检查后续步骤能否识别记录格式。回复太短看不到具体错误时，可用原操作键查询[回执](docs/recovery.zh-CN.md)，确认哪些步骤已经写入。

<a name="快速上手"></a>

**快速上手**　命令格式是 **程序 → 命令 → 文件 → 选项**。复制下面两行，试读随包日志。

```powershell
.\spanpaw.exe read examples/build.log --lines 1-3
.\spanpaw.exe search examples/build.log --contains ERROR --first
```

- **读取**　`--lines 1-3` 取前 3 行，第一行是 `INFO build started`。
- **搜索**　`--contains ERROR` 查找包含 `ERROR` 的行，`--first` 找到第一处就停。这里命中**第 4 行**，错误码是 `E0308`。

搜索结果里，`items[0]` 的 `at` 给出位置，`value` 给出原文。这一行指出了两处不同的位置。错误在**日志第 4 行**，涉及**源码第 27 行**。

```json
{"at":{"line":4},"value":"ERROR error[E0308] expected u64, found String at src/report.rs:27"}
```

<details>
<summary><strong>只想看正文，或者换成自己的文件？</strong></summary>

在 PowerShell 中，先把结果转成对象，再取正文。下面会直接显示日志的前三行。

```powershell
$r = .\spanpaw.exe read examples/build.log --lines 1-3 | ConvertFrom-Json
$r.items.value
```

```text
INFO build started
INFO compiling telemetry
WARN using the default target
```

默认从当前文件夹找文件。把 `examples/build.log` 换成自己的相对路径，有空格时加引号。文件在其他目录时，用 `--root` 指定起点。下面两种写法读取同一个文件。

```powershell
.\spanpaw.exe read examples/build.log --lines 4
.\spanpaw.exe --root examples read build.log --lines 4
```

</details>

## 基础命令

这些示例都可以直接试。`write` 和 `edit` 带有 `--dry-run`，只预览，不写入。

| 命令 | 用途和示例（PowerShell） |
| --- | --- |
| `read` | **读指定行**　第 3 到 5 行，包含首尾。<br>`.\spanpaw.exe read examples/build.log --lines 3-5` |
| `search` | **统计匹配行**　有 1 行包含 `ERROR`。<br>`.\spanpaw.exe search examples/build.log --contains ERROR --count` |
| `inspect` | **查格式和编码**　这是一份 UTF-8 文本文件。<br>`.\spanpaw.exe inspect examples/build.log` |
| `sample` | **预览表格**　只取第一条记录，任务名为 `fmt`。<br>`.\spanpaw.exe sample examples/jobs.csv --limit 1` |
| `query` | **按条件筛选**　只看失败任务的名称和错误码，得到 `build-cli` 和 `E0308`。<br>`.\spanpaw.exe query examples/jobs.csv --where "status = failed" --select job,code` |
| `diff` | **逐行比较**　`workers` 从 2 改为 4，新增一行 `retry=1`。<br>`.\spanpaw.exe diff examples/old.conf examples/new.conf --view lines` |
| `write` | **导出原文**　选取日志第 4 行，目标文件为 `error.txt`。<br>`.\spanpaw.exe write error.txt --from examples/build.log --lines 4 --dry-run` |
| `edit` | **替换文字**　把 `workers=2` 改为 `workers=4`，查看前后差异。<br>`.\spanpaw.exe edit examples/old.conf --old "workers=2" --new "workers=4" --dry-run --show-changes` |
| `help` | **查参数**　查看 `read` 的可用选项和示例。<br>`.\spanpaw.exe help read` |

<details>
<summary><strong>单个文件预览通过后，怎么保存？</strong></summary>

1. 核对目标文件和预览内容，记下返回的 `plan` 值。
2. 确认要保存后，保留路径和修改参数，去掉 `--dry-run` 和 `--show-changes`（如有），加上 `--if-plan=预览返回的值`。
3. 检查 `committed` 是否为 `true`，再用 `read` 读回核对。若文件已经变化，重新预览。

[试一次可以撤销的编辑](#restore) · [整组编辑的审批规则](docs/pipeline.zh-CN.md#group-review)

</details>

<details>
<summary><strong>下载、校验和源码编译步骤</strong></summary>

**Windows 快速试用** · 把 [ZIP](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-windows-x86_64.zip) 和[对应校验文件](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-windows-x86_64.zip.sha256) 下载到同一个空文件夹，在该文件夹打开 PowerShell。请确认下载来源。以下命令校验后再解压并跑五步只读演示。普通读取可离线运行，无需 Python、模型或密钥。

```powershell
$zip = 'SpanPaw-v0.10.0-windows-x86_64.zip'
$expected = ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -split '\s+')[0]
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
    throw 'SHA-256 mismatch'
}
Expand-Archive -LiteralPath $zip -DestinationPath .
Set-Location .\SpanPaw
.\spanpaw.exe --version
.\demo.cmd --no-pause
```

**用现有客户端试一遍。** 在可信的便携目录打开 Codex，允许使用包中的程序或已授权的只读 MCP。

> `$query-local-files` 请在随包样例里找出失败的 web 请求。用 PDF、工作簿和压缩日志核对结果，给我页码、单元格和行号。不要写入文件。

**源码构建。** 安装 Rust 工具链后，在仓库根目录运行下列命令。Windows 示例使用默认构建目录。

```powershell
cargo build --release --locked
.\target\release\spanpaw.exe help --agent
```

macOS 和 Linux 使用 `./target/release/spanpaw`。Windows 从源码构建后，请把下文的 `.\spanpaw.exe` 换成 `.\target\release\spanpaw.exe`。升级便携包时解压到新目录，运行 `.\spanpaw.exe --version` 核对版本。本版应显示 `spanpaw 0.9.9`。

</details>

**按任务跳转**　[只改命中行](#selective-edit) · [追查 ZIP 里的 Excel](#trace) · [写前核验](#proof) · [按格式读](#formats) · [保存和恢复](#save) · [流水线](#combine) · [接入 AI](#assistant)

## 有了位置，接下来能做什么？

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/strengths.mobile.zh-CN.svg">
  <img src="docs/assets/strengths.zh-CN.svg" width="100%" alt="五种方式按位置读取，字节与 token 双重限额，长记录分片续读，精确复制原文，首条命中即返回，MCP 按目录开放新建。">
</picture>
</p>

<a id="selective-edit"></a>

### 只改搜到的行，保留同名的其他值

`deploy.json` 和 `workers.csv` 里，稳定环境和灰度环境都写着 `blue`。现在只想把灰度环境改成 `green`。**搜的是 `canary`，改的是同一行的 `blue`。**

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

| 文件 | 预览选中 | 保持原样 |
| --- | --- | --- |
| `deploy.json` | 第 3 行的 `"blue"` → `"green"` | 第 2 行的 `stable` |
| `workers.csv` | 第 3 行的 `web-02,blue` → `web-02,green` | 第 2 行的 `web-01,blue` |

两项预览各改一处，`committed=[]`。命中自带路径、行号和每个文件的版本。版本变化时需重新预览。

**要连 INI、JSON 字段和 CSV 记录一起改？** 让三种选择方式共用一份审批。

```powershell
.\spanpaw.exe --root examples/canary pipeline --file review.json --dry-run --compact
```

| 文件 | 选中的位置和预览 |
| --- | --- |
| `routes.ini` | 只看第 4–5 行，`channel=blue` → `channel=green` |
| `deploy.json` | JSON 指针 `/canary/channel` → `"green"` |
| `workers.csv` | 同时满足 `pool=canary` 和 `channel=blue`，第 2 条数据的 `channel` 变为 `green` |

审批前核对各项位置和旧值。提交前先检查全部原件，随后按顺序写入、回读。中途失败时，`committed` 列出已写入的步骤，这些修改会保留。[查看计划](examples/canary/review.json) · [在副本上完成审批](docs/pipeline.zh-CN.md#group-review)

<details>
<summary>什么样的搜索结果可以交给修改？同一个改动如何批量预览？</summary>

`--from-search` 是 CLI 功能。给它同一根目录下可信、完整的第一页，每行须恰好包含一次旧值。`--locations` 保留逐文件版本，目录搜索的 `--packed` 会省略它。遇到 `more` 或 `continued:true`，从头调大 `--limit` 和 `--max-bytes`，或缩小 `--glob` 范围。不要拼接续页。

两份配置都在第 2 行指定了 `format=json`。先看相邻行，确认一份有 2 个 worker，另一份有 4 个。然后只把这两份文件中第 2 行的输出格式改成 `text`。

```powershell
.\spanpaw.exe search examples --glob "*.conf" --contains "format=json" --context 1 --compact
.\spanpaw.exe pipeline examples/old.conf examples/new.conf --lines 2 --replace format=json format=text --dry-run --show-changes --compact
```

| 你要确认什么 | 这次的结果 |
| --- | --- |
| 搜到了哪些文件？ | `new.conf` 和 `old.conf` 各命中一行。普通输出里的 `at.path`、`at.line` 和逐文件 `version` 可以接着用于核查。 |
| 会改动哪些字节？ | 两份原件都只替换 `[10,21)`。`workers`、`retry` 和行尾保持原样。`committed` 为空，整组只返回一个 `plan`。 |
| 预览后有人改了第二份呢？ | 提交前先复核全部原件。若第二份已变，第一份也不会写入。写入开始后按顺序提交和回读，遇错停下，已完成的步骤保留在 `committed`。 |

批量换同一个地址时，若只需逐文件核对命中数，可在整组预览和提交时加 `--summary`。它会省略预览位置与样本，保留路径、修改数、是否变化和备份意图。需要逐处复核时请保留普通预览或使用 `--show-changes`。

</details>

<a id="trace"></a>

### 在 ZIP 里查 Excel，追到原始日志

> **哪次 web 请求失败了？** 帮我核对报告、表格和日志，给我能回去查的页码、单元格和行号。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/evidence.mobile.zh-CN.svg">
  <img src="docs/assets/evidence.zh-CN.svg" width="100%" alt="web 命中 Word 第 14 段、PDF 第 1–2 页、幻灯片第 2–3 页、Excel 第 22–25 行和日志第 21–24 行。筛选 5xx 后，唯一的失败是请求 20，状态码 503。">
</picture>
</p>

**请求 20，HTTP 503。** PDF 第 2 页、幻灯片第 3 页、Excel `Requests!C22` 和日志第 21 行说的是同一次故障。工作表首行有表头，所以数据行号差一。

**拿到 `Requests!C22`，可以直接读吗？** 在 v0.10.0 便携包里试试这两条命令。第一条按坐标取值，第二条从 ZIP 里筛出所有失败的 web 请求。

```powershell
.\spanpaw.exe read examples/incident.zip --cells Requests!C22
.\spanpaw.exe query examples/incident.zip --sheet Requests --where service=web --where "status>=500" --select request,status
```

第一条读到 `503`，第二条只返回第 22 行的 `request=20` 和 `status=503`。两条回复都给出 `reports/traffic.xlsx`、工作表和同一个版本号。包内有多份 Excel 或准备编辑时，用 `--member` 指定成员。

**只知道筛选条件，想先找出行号？** 也可以查随包提供的独立工作簿。

```powershell
.\spanpaw.exe query examples/traffic.xlsx `
  --where "service = web" --where "status >= 500" `
  --select request,status,source_line --compact
```

Excel 返回 `at.row=22`，这一行的 `source_line=21` 才是日志里的行号。按这两个位置打开压缩包和日志，无需手动解压。

```powershell
.\spanpaw.exe read examples/incident.zip `
  --member reports/traffic.xlsx --cells A22:D22 --compact
.\spanpaw.exe read examples/traffic.jsonl.gz `
  --lines 21 --offsets --compact
```

最后一条回复中的 `[1074,1127)` 是解压后第 21 行的 53 个字节，含行尾。

<details>
<summary>只有一个关键词？同时查 Word、PDF、幻灯片、工作簿和日志</summary>

```powershell
.\spanpaw.exe search examples/incident.docx examples/incident.pdf `
  examples/incident.pptx examples/traffic.xlsx examples/traffic.jsonl `
  --contains web --locations --compact
```

这是一条批量搜索，按文件返回 13 个位置。`--locations` 省去正文。再按页、段落、幻灯片和记录核对命中。

```powershell
.\spanpaw.exe read examples/incident.docx --paragraphs 14 --compact
.\spanpaw.exe read examples/incident.pdf --pages 2 --compact
.\spanpaw.exe read examples/incident.pptx --slides 3 --compact
.\spanpaw.exe read examples/traffic.jsonl --rows 21 --compact
```

五份文件分别带有状态和版本。即使其中一份打不开，也能保留其他四份的结果，单独重试失败项。

</details>

### 改一格，另存为新的 ZIP

给同事准备一份演示副本，把 `Requests!C22` 从 `503` 改成数字 `200`。先看预览。此时原 ZIP 和磁盘上的文件都没有变化。

```powershell
$sp = '.\spanpaw.exe'
$patch = @('edit', 'examples/incident.zip', '--member', 'reports/traffic.xlsx',
           '--sheet', 'Requests', '--cells', 'C22', '--json', '200',
           '--output', 'review.zip')
$preview = & $sp @patch --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Preview failed' }
$preview.changes
$preview | Select-Object committed, bytes_written, formula_cells, recalculation_required
```

**预览结果**　`503 → 200` · `committed=false` · 写入 `0 B` · `formula_cells=9`。只要求预览时，停在这里。

<details>
<summary><strong>确认后另存为 review.zip，再独立核对副本</strong></summary>

在同一 PowerShell 窗口中运行。仅在批准写入后提交，保留全部原参数。`review.zip` 必须是未占用的文件名。

```powershell
& $sp @patch --if-plan $preview.plan
if ($LASTEXITCODE -ne 0) { throw 'Commit failed' }
& $sp read review.zip --member reports/traffic.xlsx --sheet Requests --cells C22
```

再读 `review.zip` 应看到数值 `200`，原包仍是 `503`。旧的公式缓存已清除，引用合计前请让电子表格软件重算。`--output` 写新副本，`--backup` 用于原地修改时保留旧版本。

</details>

<a id="proof"></a>

## 写入前核验 · 错误总数没变，第 21 行还对吗？

事故报告称，唯一返回 5xx 的 Web 请求是 **20 号**，原文在日志**第 21 行**。如果有人调换了两行，错误总数仍是 6。只检查总数会漏掉这处变化。

在新解压的便携包根目录运行。成功时会新建 `request-20.jsonl`，已有同名文件时停止。

```powershell
.\spanpaw.exe pipeline --file examples/check-citation.json
```

前 9 步核对 ZIP 内的 Word、幻灯片、PDF、Excel 和归档日志，再从当前日志按字段找出请求 20。第 10 步用 `expect_same_ranges` 确认第 21 行和请求 20 指向同一版本的同一段原始字节。核对通过后才导出，并逐字节验证。**12 步只返回一份回执**，中间记录留在本地。

| 你可能遇到的变化 | 这份计划的结果 |
| --- | --- |
| 样例未改动 | 导出 53 字节，`equal=true` |
| 归档中 Excel 的 `C22` 变成 200 | 第 5 步发现与报告不符，尚未写入 |
| 日志中的请求编号从 20 变成 90 | 第 9 步找不到指定记录，尚未写入 |
| 对调日志第 21、22 行，错误总数没变 | 写入前以 `RANGE_MISMATCH` 停止 |
| 目标文件已经存在 | 报 `EXISTS`，已有文件不被覆盖 |

随包的另一份计划 `pipeline --file examples/prove-20.json` 在写入后核对行号。对调两行时，它到第 13 步才发现问题。看到 `state: partial` 和 `committed: ["save"]`，先检查已经保存的文件。比较两份计划时请使用不同的解压目录。

[逐步看写前核验](examples/check-citation.json) · [对照先保存再核验的计划](examples/prove-20.json) · [错误处理](docs/pipeline.zh-CN.md#check-citation)

<a id="formats"></a>

## 按文件和任务选读法

下面的命令接在 `.\spanpaw.exe` 后面。行、记录、页、段落和幻灯片从 1 开始，字节区间从 0 开始且不含右端。

| 任务 | 命令和结果 |
| --- | --- |
| 看目录内容 | `read examples/brand --limit 2`<br>先列一层，按 `next` 续读 |
| 源码查找 | `search examples -g "*.conf" -e format=json --context 1`<br>两份配置，第 2 行和上下文 |
| 看文件头 | `read examples/diagnostic.bin --bytes 0:8`<br>解码后是 `00 FF 01 80 41 41 42 43` |
| Office / PDF | `read examples/incident.docx --paragraphs 14`<br>此段是 `web`。PDF 用 `--pages 2`，PPTX 用 `--slides 3` |
| 列出工作表 | `read examples/traffic.xlsx --view sheets`<br>`Requests` 和 `Services`。用 `--sheet` 选表 |
| JSON 键名 | `read examples/settings.json --path /paths/reports~1daily`<br>`~1` 表示键名中的 `/`，结果是 `artifacts` |
| JSONL | `read examples/traffic.jsonl --rows 21 --offsets`<br>`--rows` 给字段，`--lines` 看物理行 |
| 只看图片预览 | `read examples/brand/spanpaw-cover.png --max-edge 480`<br>480 × 160，移除元数据。MCP 可返回图像块 |
| 识别扫描页 | `read examples/scanned-tickets.pdf --pages 2 --ocr`<br>需本地 OCR。复核原图，尤其是数字、单位和中文空格 |
| 列出压缩包成员 | `read examples/incident.zip`<br>用 `--member` 选一层成员。gzip 的偏移按展开内容计算 |

<a id="inspect-capabilities"></a>

**拿到陌生的表格？** 用 `inspect --fields --capabilities` 查类型、列、可用操作和限制。要修改时，再看 `--edit-hints` 给出的预览模板。`A1` 和 `<text>` 是待替换的示例值。

```powershell
.\spanpaw.exe inspect examples/traffic.xlsx --fields --capabilities
.\spanpaw.exe inspect examples/incident.zip --member reports/traffic.xlsx --edit-hints
```

<details>
<summary>格式边界、旧版 Office 和大文件限制</summary>

- **PDF** `--pages 2-4` 取文字层，`search --locations` 找页码。扫描件可用 `read --ocr`。 空白文字层可能是图片。阅读顺序与排版可能不同。
- **Word `.docx`** 按段取主文档、表格单元格的文字。 不读页眉、脚注、批注或文本框。
- **Excel `.xlsx`** `--view sheets` 列工作表，`--cells A22:D22` 读单元格，`query` 过滤、选列、分组。 默认第一张可见的数据工作表。字段名需在第 1 行且唯一。只取公式缓存值，日期可能显示为序列号。
- **PowerPoint `.pptx`** `--slides 2-3` 按放映顺序取幻灯片正文和表格，搜索返回页序号。 隐藏页带标记，不还原图表、版式或演讲者备注。
- **ZIP、JAR、WHL、EPUB** `read` 列成员，`search` 查名称，`--member` 选择一项后再读或查。 只读单层普通成员，支持存储和 Deflate。EPUB 只查看容器。
- **`.gz`** 直接查 `.jsonl.gz`、`.csv.gz` 或压缩日志。 成员位置按解压后的数据计算。无成员选择的 `--full` 读取原压缩文件。
- **JPG、PNG、GIF、WebP、BMP** `inspect` 看宽高，`--max-edge` 给视觉模型预览，`--view image` 传原图。 静态预览不保留动画。原图可能带位置等元数据。
- **CSV、TSV、分号或竖线分隔表格** 筛行、分组、无表头定位、复制跨行记录。 用记录号定位，带引号的换行不拆行。
- **JSON、JSONL、NDJSON** JSON Pointer 取嵌套值，搜索数组、选字段、计数。 单份 JSON 以 32 MiB 为限。连续记录优先用 JSONL。
- **Jupyter、GeoJSON、HAR** 按 JSON 选择代码单元、要素属性或请求。 只读数据，笔记本代码不会执行。
- **日志、源码、Markdown、TOML、YAML、JSONC** 按行搜索、上下文、倒序读取、对比和原样复制。 不解析这些语言的语法。除 Unicode 外，可显式指定 GBK、GB18030 或 Windows-1252。
- **旧版 DOC、XLS、PPT、SQLite、Parquet、其他二进制** 读字节范围、对比、完整读取、复制。 内部结构仍要交给专用工具。

`read --full` 用于原始文件，二进制用 Base64。要读完整正文，省略页码或段落范围，按 `next` 续读到 `done`。PDF 页的 `no_text:true` 代表没提取到文字，搜不到时先看 `pages_without_text`。Word 返回 `math_omissions` 时，请按提示的段号核对原公式。

MCP 不接受标准流 `-`。暂不支持远程地址。结构化解析时，PDF、Office 文件、图片、JSON 文档和归档输入各上限 32 MiB。Office 单个 XML 部件 32 MiB，XLSX/PPTX 请求累计 XML 64 MiB。ZIP 最多 32,768 项，展开的单个成员限 32 MiB。单行、记录、页、段落或单元格最多 8 MiB。读取超长原文可用 `read --full`。

</details>

### 同一处变化，按行看还是按字节看？

```powershell
.\spanpaw.exe diff examples/old.conf examples/new.conf --view lines --compact
.\spanpaw.exe diff examples/old.conf examples/new.conf --packed --compact
```

- **看配置改了什么**　按行比较，第 1 行的 `workers=2` 改为 `workers=4`，第 3 行只在右侧有 `retry=1`。
- **定位原始差异**　默认按相同偏移比较字节。`[8,9)` 是 `2 → 4`，`[22,30)` 只有右侧有数据。`left_b64` 和 `right_b64` 可分别解码。若中间插入内容，后面的差异也可能只是位置移了。
- **确认一致**　单独调用 `diff` 或 `io_diff` 时，每一页的 `items` 都为空，且末页 `state` 为 `done`，才说明所选范围在这个视图下一致。`partial` 不能证明一致。

### 按字段筛选、分组、排名

哪两个服务的 5xx 错误最多？一次完成筛选、分组和排名。

```powershell
.\spanpaw.exe query examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' `
  --count-by service --limit 2 `
  --compact
```

6 条失败请求里，`api` 有 3 条，`worker` 有 2 条，`other=1`。`--limit 2` 限制显示的组数，仍然统计全部命中。要判断数据是否齐全，还要看 `exact` 和 `missing`。

<a id="shared-counts"></a>

**同一条记录能算进三组吗？** 一次查询按一个字段分组。要同时统计全部失败、最近失败和 web 失败，使用有重叠条件的只读计划。

<a id="cross-format-counts"></a>

```powershell
.\spanpaw.exe pipeline --file examples/overlapping-counts.json
.\spanpaw.exe pipeline --file examples/cross-format-counts.json --compact
```

第一份计划给出 **6、2、1**。第二份把 JSONL、gzip、Excel、ZIP 内工作簿对齐，四处都应有 **1** 次 web 故障。这只能证明数量一致。要验证同一条原文，用[写前核验](#proof)。

第一份计划里，顶层的 `"return":["failed","recent","web"]` 选出这三组结果。省略它，三步仍然执行，成功后只返回末步 `web` 的结果。

<details>
<summary>没有表头的 CSV、Notebook 代码和未知下标的 JSON</summary>

### 没有表头，第一条就是错误，能找全吗？

`probes.csv` 有三条记录，分号隔开。明确告诉 SpanPaw 第一条也是数据，第 1 条 `api 503` 和第 3 条 `worker 502` 都会返回。

```powershell
.\spanpaw.exe query examples/probes.csv --no-header --delimiter ';' `
  --where 'col2 >= 500' --select col1,col2 --compact
```

CSV 和 TSV 默认把第一条记录当作列名。**表头未知且内容敏感时，先用 `inspect 文件名 --fields --no-header`。** 这样会返回 `col1`、`col2` 等列名。确认表头后再按实际列名查。检查和计数中的 `header`、`delimiter` 表明采用了什么规则，`delimiter_hint` 只提示可能的分隔符。`exact=true` 表示在这些规则下计数完整。

按记录导出 CSV/TSV 后，副本可用 `.dat` 等普通扩展名，按回执的 `format`、`delimiter` 和 `encoding`（默认 UTF-8）重读。`.gz` 会触发解压。`header:false` 时用 `--no-header`，若还有 `bom_as_data:true`，再加 `--bom-as-data` 保留首字符。核对副本的 `version`。

### 只看 Notebook 里的代码，能跳过输出吗？

```powershell
.\spanpaw.exe query examples/latency.ipynb --array /cells `
  --where 'cell_type = code' --select source --compact
```

返回第 2 个单元的两行源码，跳过说明文字和运行输出。SpanPaw 不执行单元。选取字段只影响查询回复，按记录导出会保留完整对象。

**不知道要找的对象在数组的哪一项？** 按 `name` 选，`at.row=2` 表示第二个对象。直接访问同一对象时用 `--path /targets/1`，JSON 指针下标从 0 起。

```powershell
.\spanpaw.exe query examples/settings.json --array /targets --where "name = server" --select features --offsets --compact
```

</details>

### 读完整文件、分页续读，还是只取最近一次错误？

| 我需要 | 建议用法 | 如何检查 |
| --- | --- | --- |
| 一份文件的全部原始内容 | `read 文件 --full --compact` | 从 `start=0` 读到 `end=size_bytes`。每页版本相同，前一页终点等于下一页起点。 |
| Word 或 PDF 的整篇正文 | `read 文件`，省略页码与段落范围 | 遇到 `more` 继续翻页。留意 `no_text` 和提取范围。 |
| 保存同样的文件给下游 | `write 新文件 --from 原文件` | 核对 `committed` 和 `bytes_written`。对话只收到回执。 |
| 回答一个具体问题 | `search --locations`、`query --select` 或 `--count-by` | 先看 `state`，计数核对 `exact`。第一条命中不能证明唯一。 |

普通分页时，沿用文件版本和选区，把 `next` 作为 `--cursor` 传回。完整读取二进制文件时，逐页解码 `data_b64`。

```powershell
.\spanpaw.exe read examples/build.log --full --compact
.\spanpaw.exe search examples/build.log --contains ERROR --reverse --first --context 1
.\spanpaw.exe search examples/build.log --contains E0308 --snippet 6
.\spanpaw.exe inspect examples/traffic.jsonl --fields --sample-rows 3
```

`--context` 保留相邻行，`--snippet` 截取命中两侧的字符。`--sample-rows 3` 只看前三条记录，不能用来断言后面没有其他字段。

<details>
<summary><strong>结果没显示完，怎么继续读？</strong></summary>

`state` 为 `more` 时，保留原命令，把 `next` 的值传给 `--cursor`。下面每次读两行，第二次从第 3 行接着读。

```powershell
$p = .\spanpaw.exe read examples/build.log --limit 2 | ConvertFrom-Json
$p.items.value
$q = .\spanpaw.exe read examples/build.log --limit 2 --cursor $p.next | ConvertFrom-Json
$q.items.value
```

读取整个文件用 `read 文件名 --full`。长文件仍会分页。`done` 表示本次选择已完成，`partial` 表示只检查了部分内容。

</details>

<details>
<summary>关掉终端后继续读，或在小预算下读完一条长记录</summary>

**关掉终端后还想接着读？** 书签 `build-p2.spanpaw` 保存路径和筛选参数。请使用未占用的文件名。示例只在成功保存后才读第 3、4 行。想稍后继续，可以关掉终端，在同一根目录单独运行 `next` 那一行。请只打开自己信任的书签。

```powershell
$page = .\spanpaw.exe read examples/build.log --limit 2 --save-next build-p2.spanpaw | ConvertFrom-Json
$page
if ($LASTEXITCODE -eq 0 -and $page.state -eq 'more') {
    .\spanpaw.exe next build-p2.spanpaw
}
```

同一条 CSV 记录有两种位置。`fragment.at` 指向源文件里的 **380 字节**。`fragment.offset` 指向序列化后的 **471 字节 JSON 项**。逐页解码 `fragment.data_b64`，按偏移拼好再解析。用 `--max-bytes` 或 `--max-tokens` 限制每页回复。

```powershell
.\spanpaw.exe read examples/jobs.csv --rows 2 --offsets --max-bytes 512
```

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/fragments.mobile.zh-CN.svg">
  <img src="docs/assets/fragments.zh-CN.svg" width="100%" alt="三次响应分别为 510、512、417 字节。解码后，按 0、165、330 的偏移拼接三个片段，恰好还原 471 字节的完整 JSON 项。">
</picture>
</p>

</details>

### 结果是零，能说明没找到吗？

```powershell
.\spanpaw.exe search examples/traffic.xlsx --contains error_rate --count --compact
.\spanpaw.exe search examples/traffic.xlsx --sheet Services --contains error_rate --locations --compact
```

第一条返回 `state=done`、`exact=true`、`count=0`，还有 **`sheets_not_scanned=1`**。结论只适用于 `Requests`。第二条在 `Services` 第 1 行命中。回答整本工作簿的问题前，先用 `read examples/traffic.xlsx --view sheets` 列出工作表。

**要省上下文，先选返回内容。** 只要数量用 `--count`，只要位置用 `--locations`，只要部分字段用 `--select`。`--max-tokens` 和 `--max-bytes` 限制单次回复，翻页后每页分别计量。

`--max-scan-bytes` 限制输入扫描量。例如请求日志只扫前 1,024 字节会得到 `count=5`、`exact=false`、`state=partial`。完整扫描才看到第 6 条。

<details>
<summary>亲手试一次不完整扫描，再检查 PDF、损坏记录和批量失败</summary>

```powershell
$filter = @('query', 'examples/traffic.jsonl', '--pointers',
  '--where', '/http/status >= 500', '--count-by', 'service', '--compact')
.\spanpaw.exe @filter --max-scan-bytes 1024
.\spanpaw.exe @filter
```

| 查询范围 | 返回值 | 可以下的结论 |
| --- | --- | --- |
| 前 1,024 字节 | `partial` · `exact=false` · `count=5` | 暂时看到 api 3 次、worker 2 次，不能排除其他服务。 |
| 整份文件 | `done` · `exact=true` · `count=6` | 后面还有 web 1 次。漏掉的正是开头追查的请求 20。 |

第一条命令按预期以退出码 5 结束。要缩短回答又不漏掉后面的记录，用 `--max-bytes` 或 `--max-tokens` 限制输出，保留完整扫描。

- 查看 `pages_without_text`、`no_text` 和 `math_omissions`，必要时核对原件。
- 解析失败时，`--lines` 可定位物理行。CSV 带换行的字段会跨行。
- 批量调用逐项看 `state` 和 `error.code`，只续读或重试需要处理的文件。

[复查覆盖范围和处理错误](docs/recipes.zh-CN.md#coverage)

</details>

<a id="save"></a>

## 从预览到保存

`write` 用于新建、复制、追加或整份替换，`edit` 只改选中的部分。**默认新建遇到同名文件会停止。** 可以先用 `--dry-run` 查看结果，再保留原参数，用 `--if-plan` 提交已批准的文件计划。

### 写文档、改字段、插一行

下面都是预览，不写入。表格的 `001` 会保留前导零，CSV 只选中一条失败记录，插入操作会保留原来的第 2 行。

```powershell
.\spanpaw.exe write notes.docx --text "Launch notes" --dry-run
.\spanpaw.exe write tasks.xlsx --sheet Tasks --text "ID`tStatus`n001`tDone" --dry-run
.\spanpaw.exe edit examples/jobs.csv --where status=failed --field status --text reviewed --dry-run --show-changes
.\spanpaw.exe edit examples/old.conf --lines 2 --insert before --text "log=true" --dry-run --show-changes
```

**传值时区分文本和类型。** `--text 200` 写入字符串。JSON 和 Excel 要写数字时用 `--json 200`。JSONL 中同一个编号可能存为字符串或数字，`--where 'request === 20'` 只匹配数字。

<details>
<summary>Word、PPT、PDF、Excel、图片和 gzip 分别能改什么？</summary>

| 文件 | 可以做什么 | 需要复查 |
| --- | --- | --- |
| 文本、配置、二进制 | 按行插入、按原文替换、按字节改多处 | YAML、TOML 按文本处理。修改后用对应解析器检查语法 |
| JSON、JSONL、CSV、TSV | 按路径改值，按条件改某条记录的字段 | 先核对命中数。编号有前导零时写成字符串 |
| Word、PPT、PDF | 新建、追加，或按段落、幻灯片、页码替换文字 | 复查版式。PDF 只改能映射的文字层，扫描图上的字无法直接改 |
| Excel | 新建表、追加行，按单元格或矩形写入 | 受保护区域和公式格会被拒绝。修改数据后按提示重算 |
| 静态图片 | 裁剪、旋转、缩放、覆盖矩形、另存格式 | 核对方向和尺寸。重新编码会移除元数据 |
| ZIP、gzip | 指定一个 ZIP 成员，或直接修改 gzip 里的内容 | 只处理一层归档。用同一选择器回读副本 |

以下示例使用 `$sp = '.\spanpaw.exe'`。即使预览也要先确认有权查看原值。

| 目标 | 先试一次 |
| --- | --- |
| Word 表格里的服务名 | `& $sp edit examples/incident.docx --paragraphs 14 --old web --new frontend --dry-run` |
| PPT 第 2 页中的表格 | `& $sp edit examples/incident.pptx --slides 2 --old web --new frontend --dry-run` |
| PDF 第 1 页的真实文字层 | `& $sp edit examples/incident.pdf --pages 1 --old OVERVIEW --new REVIEWED --dry-run` |
| 只改 gzip 日志里第 20 号请求 | `& $sp edit examples/traffic.jsonl.gz --where 'request === 20' --path /http/status --json 200 --dry-run` |
| 新建并保留 Excel 里的前导零 | `` & $sp write tasks.xlsx --sheet Tasks --text "ID`tStatus`n001`tDone" --dry-run `` |
| 不知道该用哪个参数 | `& $sp inspect examples/incident.docx --edit-hints` 给出一份带当前版本的 `io_edit` 预览模板 |

静态图片也可以按像素裁剪、旋转、缩放和填色。例如把下面的参数交给 `io_edit`，即可预览一份最长边 480 像素的 WebP 副本。需要先授权 `out` 目录并启用 `--allow-edit`。

```json
{"resource":"examples/brand/spanpaw-cover.png","json":"{\"max_edge\":480}","output":"out/preview.webp","dry_run":true}
```

Word 用换行分段，PPTX 和 PDF 用换页符分隔幻灯片或页。可以用 `write --mode append` 添加段落、页或工作表行。追加行后请核对表格范围与公式。

</details>

<details>
<summary><strong>预览建目录、写入字节、指定编码、带表头导出和删行</strong></summary>

这些命令均保留原件。请选未占用的目标名。

```powershell
.\spanpaw.exe write reports --kind directory --dry-run
.\spanpaw.exe write sample.bin --base64 QUJD --max-input-bytes 3 --dry-run
.\spanpaw.exe write note.txt --text OK --encoding utf-16le --bom --dry-run
.\spanpaw.exe write failed.csv --from examples/jobs.csv --where status=failed `
  --expect-matches 1 --include-header --dry-run
.\spanpaw.exe edit examples/build.log --lines 4 --delete --dry-run
```

- 建目录的预览只检查目标，不返回文件编辑用的 `plan`。
- `QUJD` 解码为 `ABC`，刚好是输入上限 3 字节。`OK` 用 UTF-16LE 编码后占 4 字节，加上 BOM 共 6 字节。
- 要求恰好一条失败记录。复制它的 380 字节原文，再带上 20 字节表头，共 400 字节。记录里的换行原样保留。
- 删掉日志第 4 行会连同行尾一起移除 66 字节。当前预览显示剩余 120 字节。

</details>

<a id="restore"></a>

### 改完配置，如何撤销又不盖掉别人的新修改？

给 `edit` 加上 `--backup`，保留修改前的文件。回执里的 `version` 标识改后的文件，`backup_version` 标识备份。恢复时同时检查两者。如果其中一份的版本变了，先停下来比较差异。

<details>
<summary>在配置副本上试一次预览、审批、恢复与逐字节核验</summary>

以下步骤在便携包根目录的同一个 PowerShell 窗口运行。它们会新建 `scratch.json` 和 `scratch.bak`，保留随包原件。先复制，再预览把 `reports/daily` 的值从 `artifacts` 改成 `archived`。

```powershell
$sp = '.\spanpaw.exe'
$copy = & $sp write scratch.json --from examples/settings.json | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$copy.committed) { throw 'Choose an unused name' }
$change = @('edit', 'scratch.json', '--path', '/paths/reports~1daily',
            '--text', 'archived', '--backup', 'scratch.bak', '--if-version', $copy.version)
$preview = & $sp @change --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Inspect source and backup' }
$preview.changes
```

确认只改这一个值后执行。修改完成时，`verified` 应为 `true`。

```powershell
$done = & $sp @change --if-plan $preview.plan --verify | ConvertFrom-Json
if (!$done.committed -or !$done.verified) { throw 'Inspect both files' }
& $sp read scratch.json --path /paths/reports~1daily
```

需要撤销时再执行最后一步。恢复成功后，逐字节比较应返回空的 `items` 和 `state=done`。文件版本基于文件身份、长度和修改时间，无法发现保留这些信息的所有改动。

```powershell
$undo = @('write', 'scratch.json', '--mode', 'replace', '--from', $done.backup,
          '--if-version', $done.version, '--if-source-version', $done.backup_version)
$restored = & $sp @undo | ConvertFrom-Json
if (!$restored.committed) { throw 'Check target and backup versions' }
& $sp diff examples/settings.json scratch.json --compact
```

</details>

### 只把两个字段交给 AI，把 11 行原文留在本地

失败任务的编译器提示跨了多行，但在 CSV 中只占**一条记录**。第一条命令查询任务和错误码。第二条会新建 `failed.txt`，请确认可以保存整条记录再运行。

```powershell
.\spanpaw.exe query examples/jobs.csv `
  --where "status = failed" --select job,code --offsets

.\spanpaw.exe write failed.txt --from examples/jobs.csv `
  --where "status = failed" --report-fields job,code `
  --max-tokens 160
```

回执里是 `build-cli` 和 `E0308`，文件里是 **380 字节**原始记录。`--report-fields` 限制回执，**导出文件仍含其他字段**。多条记录请指定 `--expect-matches N`，或确认后使用 `--all-matches`。

<details>
<summary>如果中途插入了一行，旧位置还能用吗？</summary>

还记得第 21 行的请求 20 吗？在样本副本里，往它前面插入请求 99。两条记录都是合法 JSON，都是 **53 字节**。按上次的起点和长度读取会成功，却会拿到请求 99。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/moving.mobile.zh-CN.svg">
  <img src="docs/assets/moving.zh-CN.svg" width="100%" alt="第 21 行的请求 20 变成了同样大小的请求 99。带版本写入被拒绝，按编号重新查到第 22 行。">
</picture>
</p>

带上 `--if-source-version`，这次写入会以 `VERSION_CONFLICT` 停止。旧游标会返回 `STALE_CURSOR`。按编号重新查询才能在第 22 行找到请求 20。

复制时同时保留来源版本和范围。下面最后一条命令会新建 `approved.jsonl`。`--if-source-version` 保护来源，`--if-version` 保护待修改目标，`--expect-bytes` 检查长度。

```powershell
$src = 'examples/traffic.jsonl'
$q = .\spanpaw.exe query $src --where 'request = 20' `
  --select request --offsets --compact | ConvertFrom-Json
if ($q.state -ne 'done' -or $q.items.Count -ne 1) { throw 'Verify selection' }
$at = $q.items[0].at
.\spanpaw.exe write approved.jsonl --from $src `
  --bytes "$($at.start):$($at.end)" --expect-bytes ($at.end - $at.start) `
  --if-source-version="$($q.version)"
```

版本标识无法还原历史内容。要保留当时的确切内容，请当场保存原件或副本。

</details>

### 同样的 JSON 值，为什么要保留原文？

如果审计要求交付配置里的原始片段，下面这条命令会新建 `server-copy.json`，连同原来的空格一起复制。

```powershell
.\spanpaw.exe write server-copy.json --from examples/settings.json --path /targets/1
```

```text
39 B   {"name": "server", "features": ["mcp"]}
36 B   {"name":"server","features":["mcp"]}
```

两行解析后的值相同。第一行直接复制 `[74,113)`，可和原件逐字节比对。第二行是 Python 去掉空格后的紧凑写法。做局部 JSON 修改时，选区外的空格、换行和 `1.00` 这类数字写法也能保留。

<a id="log-polling"></a>

### 持续增长的日志，只读新增内容

先在末尾取得 `checkpoint`。下一次传回它，仅读取之后追加的内容。没有新增时，正文为空。处理完这一批再保存新的检查点。文件轮转或截断可能使检查点失效。

```powershell
$mark = .\spanpaw.exe read examples/build.log --since end | ConvertFrom-Json
.\spanpaw.exe read examples/build.log --since $mark.checkpoint --compact
```

<a id="range-edit"></a>

<details>
<summary>试一次快速追加，再预览只改两个字节</summary>

默认 `staged` 在同目录暂存完整结果，支持预览和备份。`direct` 仅供明确允许部分写入风险的追加操作，必须带版本，只回读新增区间。以下示例会创建一个独立日志并追加一行。

```powershell
$log = 'demo-' + [guid]::NewGuid().ToString('N') + '.log'
$created = .\spanpaw.exe write $log --text "ready`n" | ConvertFrom-Json
if (-not $created.committed) { throw 'Could not create sample' }
$mark = .\spanpaw.exe read $log --since end | ConvertFrom-Json
$saved = .\spanpaw.exe write $log --mode append --strategy direct `
  --if-version $mark.version --text "step=42`n" | ConvertFrom-Json
if (-not ($saved.committed -and $saved.range_verified)) { throw 'Inspect the file before retrying' }
.\spanpaw.exe read $log --since $mark.checkpoint --compact
```

先用上面刚建的样例试一下。把 `step=42` 中的两位数字换成 `43`，字节区间是左闭右开的 `[11,13)`。这一步只预览。

```powershell
.\spanpaw.exe edit $log --bytes 11:13 --text 43 `
  --if-version $saved.version --dry-run --show-changes
```

[增量读取与大文件局部修改](docs/guide.zh-CN.md#log-polling)

</details>

### 追加成功，却没收到回复，怎么避免再写一次？

在第一次提交前指定独立的 `--receipt-dir` 和唯一的 `--idempotency-key`。断线后用 `status` 查询原操作，用 `--check` 查看文件现在的状态。`replayed` 是历史回执，`unknown` 表示还不能确认。保留原键，先查目标和备份。[恢复步骤](docs/recovery.zh-CN.md)

<details>
<summary>演示丢弃一次回复，再查询同一操作键</summary>

**v0.10.0** · 在空目录放一份 `spanpaw.exe`。这段 PowerShell 把追加时的回复丢掉，再用同一个操作键查询并重发。两个目录都是这次演示新建的。

```powershell
New-Item -ItemType Directory -Path work,receipts -ErrorAction Stop | Out-Null
$before = .\spanpaw.exe --root work write events.log --text "start`n" | ConvertFrom-Json
$append = @('write','events.log','--mode','append','--if-version',$before.version,
            '--text',"done`n",'--receipt-dir','receipts','--idempotency-key','job-42')
.\spanpaw.exe --root work @append | Out-Null
.\spanpaw.exe --root work status job-42 --receipt-dir receipts --check events.log
.\spanpaw.exe --root work @append
.\spanpaw.exe --root work read events.log --full
```

`status` 返回两条不同的证据。`receipt.committed:true` 是上次提交的记录。`observed.state: version_matches` 表示此刻目标仍与暂存版本相符。重发后看到 `replayed:true`，文件里只有一行 `done`。

</details>

### 标准流也能接在一起

```powershell
'{"id":"001","ok":true}', '{"id":"002","ok":false}' |
  .\spanpaw.exe query - --as jsonl --where 'ok = false' --select id --first
```

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/streams.mobile.zh-CN.svg">
  <img src="docs/assets/streams.zh-CN.svg" width="100%" alt="query - 在输入端未关闭时即可返回 002。另一次原文传输中，标准输出收到 66 字节数据，标准错误收到 JSON 回执。">
</picture>
</p>

输入端仍在持续发送日志时，读到第二条就能返回 **`002`** 并退出。适合只等一次告警。`first=true` 表示已找到首个匹配，后续内容尚未检查。

如果要把原文交给另一个程序，运行 `.\spanpaw.exe write - --from examples/build.log --lines 4-4 --receipt`。标准输出只有 **66 字节原文**，JSON 回执走标准错误。接收方应分开读取这两个流。

完整示例还包括[多处编辑与撤销、二进制校验、UTF-16 和图片处理](docs/recipes.zh-CN.md)。

<a id="combine"></a>

## 用一次调用串起几步工作

| 你准备做什么 | 最短的做法 |
| --- | --- |
| 查一项、做一次统计或导出一份 | 直接用 `read`、`query` 或 `write --where`。导出多条需明确指定匹配数量或 `--all-matches` |
| 同样的操作查一组文件 | `inspect`、`read`、`search` 一次给出 1–64 个路径。MCP 用 `resource` 数组。检查每项状态，单独续读未完成的文件 |
| 同一文件要统计多组重叠条件 | [只读计数计划](#shared-counts)能复用一次扫描。对不同文件的独立计数，程序可自动并行读取 |
| 导出后要核验，或同一选区要用两次 | `pipeline` 或 `io_pipeline` 在内存中传递来源、版本和范围，按顺序确认结果和提交写入 |
| 中途需要人或模型判断 | 先返回证据或预览。批准后再发起下一次调用 |

**试试只传位置，不返回日志正文。** 这里用 `--stdin` 传入只有一步的计划。`return:"ref"` 留下原文范围，`--max-ranges 1` 限制最多一段。

```powershell
$plan = '{"steps":[{"id":"hits","op":"search","resource":"examples/build.log","contains":"ERROR","return":"ref","expect_count":1}]}'
$plan | .\spanpaw.exe pipeline --stdin --max-ranges 1
```

`results.hits` 应有 `count=1`、`ranges=1` 和 `bytes=66`。`committed=[]` 表示没有提交写入。引用随本次调用结束而失效。

**导出后还要验证？** 审阅[三步计划](examples/verified-export.json)，确认可以在当前目录新建 `failed.jsonl` 后再运行。

```powershell
.\spanpaw.exe pipeline --file examples/verified-export.json
```

`query` 选中 6 条记录 → `write` 通过 `from_ref` 导出 321 个原始字节 → `diff` 拿同一个引用和文件逐字节比较。检查 `results.verify.equal=true`、`committed=["export"]`。单个计划最多 16 步。引用只在本次调用内有效。

[流水线写法、限制和回执](docs/pipeline.zh-CN.md) · [用版本固定同一来源](docs/pipeline.zh-CN.md#shared-counts)

<a id="assistant"></a>

## 让 AI 助手使用 SpanPaw

**先试一个只读任务。** 把随包的 `examples` 目录授权给助手，直接告诉它你要的结果。

> 哪次 web 请求失败了？请核对报告、压缩包里的工作簿和日志，给我能复查的页码、单元格、行号和原始字节范围。不要创建或修改文件。

- **CLI**　`.\spanpaw.exe help --agent` 给出可直接套用的命令。`.\spanpaw.exe query --help` 列出所有查询选项。只想查一个选项时，用 `.\spanpaw.exe help --agent query --where` 查看筛选语法。
- **Skill**　复制整个 [`query-local-files`](skills/query-local-files/SKILL.md) 目录到项目的 `.agents/skills/`。保留 `agents`、`references`，提供可信程序或 MCP 连接。便携包已经带有项目副本。
- **MCP**　只要读文件可安装只读 MCPB，或打印客户端配置。根目录是 `examples` 时，工具调用里的路径直接写 `traffic.xlsx`。

```powershell
.\spanpaw.exe mcp --root examples --print-config --client codex
```

这条命令只打印配置，内含本机路径，分享前请脱敏。`--client` 也支持 `vscode` 和 `claude`。默认公开 `io_inspect`、`io_read`、`io_search`、`io_query` 和 `io_diff`。**只读也能读取子目录，客户端可能把返回内容发给模型。**

<details>
<summary>一次 MCP 查询的完整参数，以及如何只开放需要的工具</summary>

同一个“查出 web 故障”任务，发给 MCP 的 `tools/call` 参数如下。此处已授权 `examples`，路径从 `traffic.xlsx` 开始。

```json
{
  "name": "io_query",
  "arguments": {
    "resource": "traffic.xlsx",
    "where": ["service = web", "status >= 500"],
    "select": ["request", "status", "source_line"],
    "compact": true
  }
}
```

查看 `structuredContent`，应该与 CLI 一样命中请求 20。客户端能直接消费这个字段时，服务端可加 `--structured-only`，省去重复的 JSON 文本。

客户端能按请求 ID 对应乱序回复时，可以在只读服务里启用 `--parallel-reads`。这样，大日志还在扫描时，另一份小文件有机会先返回。下面的命令只打印配置。

```powershell
.\spanpaw.exe mcp --root examples --tools read,search --parallel-reads --print-config
```

**使用 `io_pipeline` 时，把步骤用到的工具也列出来。** 下面只开放查询和流水线，可以做重叠计数。随包的 [JSON 计划](examples/overlapping-counts.json)从便携包根目录出发。此处授权的是 `examples`，传给 MCP 时应把每个 `resource` 改为 `traffic.jsonl`。

```powershell
.\spanpaw.exe mcp --root examples --tools query,pipeline --print-config --client codex
```

以下命令假定 `workspace` 下已有 `out` 子目录。它们只打印配置。已有服务需要在客户端更新配置并重启。

```powershell
.\spanpaw.exe mcp --root workspace --tools read,search --print-config
.\spanpaw.exe mcp --root workspace --write-root out --print-config
.\spanpaw.exe mcp --root workspace --write-root out --allow-edit --print-config
```

1. 上面三条命令中，第一个配置只提供读取和搜索。第二个在默认五个只读工具上增加 `io_write`，只允许新建。第三个再开放 `io_edit` 和受保护的追加、替换。需要限制工具时，在 `--tools` 里列全所需操作。
2. 预览传 `dry_run:true`。只有允许展示值时才加 `show_changes:true`。核对位置、数量和副本路径。如果只要求预览，到此停止。
3. 获准提交后保持原参数，移除 `dry_run` 与 `show_changes`，把 `plan` 作为 `if_plan` 传回。检查 `committed`、目标版本和实际内容。遇到冲突或中断先复查文件。

</details>

### 少传重复内容，保留能复查的位置

```powershell
.\spanpaw.exe read examples/build.log --lines 2-4 --packed --compact
.\spanpaw.exe search examples/build.log --contains ERROR --offsets --packed --compact
.\spanpaw.exe query examples/traffic.jsonl --pointers --select request,/http/status,service --packed --compact
.\spanpaw.exe edit examples/build.log --replace ERROR WARN --replace telemetry metrics --compact --dry-run
```

第一条返回 `first_line=2` 和三段文本。数组下标从 0 开始，`items[2]` 对应第 4 行。第三条用列名说明数组里的值，字段省略时要看返回的对象。

- `--locations` 只取位置，`--offsets` 尽可能附原文字节范围，`--compact` 精简元数据。`--packed` 的连续行按 `first_line` 编号，表格按 `columns` 和 `value_fields` 解码。
- 多个 `--replace` 同时作用于原文。想改不同类型的位置，用 `--edits`。单文件获批后可加 `--verify` 重新打开并核对结果。
- 在支持复用的私有 MCP 会话里，整组预览和批准都选 `reuse:true`。64 处替换的样例中，两次请求参数合计从 **1,940 降到 1,043 token**。这只统计请求参数。[批准时还要传什么](docs/pipeline.zh-CN.md#group-reuse)

[给 Agent 的任务指南](docs/agent-use.md) · [`llms.txt`](llms.txt) · [读取与证据](skills/query-local-files/references/reading.md) · [修改与恢复](skills/query-local-files/references/writing.md)

<details>
<summary>CLI 与 MCP 命令对照、退出码和下一步</summary>

**按任务选命令。** MCP 默认只读。`io_write` 需要授权新建，`io_edit` 还需要修改权限，`io_pipeline` 需在 `--tools` 中显式启用。

<!-- spanpaw:commands -->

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

<!-- /spanpaw:commands -->

| 状态与 CLI 退出码 | 应该怎么做 |
| --- | --- |
| `done` · 0 | 请求完成。先看有没有 `first`，再判断是否查完全部范围。 |
| `more` · 0 | 把 `next` 作为 `cursor` 传回。保持查询条件，可以调整页大小和预算。 |
| `error` · 2 / 3 / 4 | 检查字段或预算（2）、数据或权限（3）、版本、目标名或期望命中数（4）。 |
| `partial` · 5 | 检查扫描上限和 `bytes_written`。批量请求逐项检查，用各自的 `next` 单独续读。 |
| `unknown` · 6 | 写入结果暂时无法确认，重试前先检查目标。 |

MCP 会为后三种状态设置 `isError`。遇到 `BUDGET_TOO_SMALL`，在允许的范围内调整限额或减少字段。`STALE_CURSOR` 需要重新检查来源并从头查询。标准输出已发出的字节无法撤回，遇到退出码 5 或 6 时先核对接收端或目标，避免重复写入。

CLI 默认以当前目录为根，可用 `--root` 缩小范围。请选用受信任的本地目录。路径检查会拒绝越界和链接，不能代替操作系统隔离。文件版本依赖文件身份、大小和修改时间，部分改动可能无法检测。

[完整选项表](docs/guide.zh-CN.md#option-reference) · [59 个 Skill 示例](tools/check_skill.py)

</details>

## 实测对照

Windows x64，v0.9.8，31 轮中位数。命令行包含进程启动，MCP 使用已连接的服务。Python 对照在同一进程内运行。修改包含预览、批准提交和回读，不计人工审核。

| 任务 | 对照 | CLI | MCP |
| --- | ---: | ---: | ---: |
| 122 份 Rust 源码，定位 3 行 | `rg -n` 15.06 ms | 21.51 ms | 10.63 ms |
| 512 份文件，定位 16 行 | `rg -n` 19.46 ms | 38.73 ms | 26.66 ms |
| 8 份文件修改 44 处 | Python 73.17 ms | 72.85 ms | 45.14 ms |

单次查源码，两组都是 `rg` 比重新启动 CLI 更快。有现成脚本时，Python 也很合适。如果你要带着位置继续读、审批一组编辑或核验导出，SpanPaw 可以一路复用这些信息。

[完整对照与历次测量](docs/results.zh-CN.md) · [方法与 P95](docs/benchmarks.md#developer-workflows) · [逐轮数据](examples/developer-workflows-v0.9.8.json)

## 试用和反馈

解压后双击 `demo.cmd` 跑只读示例，或用浏览器打开 [showcase.html](showcase.html) 对照 CLI 与 MCP 的预录结果。遇到问题，请提供 `.\spanpaw.exe --version`、命令和已脱敏的最小样例。[使用手册](docs/guide.zh-CN.md) · [反馈问题](https://github.com/yiguoyi1/SpanPaw/issues) · [安全报告](SECURITY.md)

## 许可

从 0.3.1 起，SpanPaw 的源代码和原创文档采用 [MIT + NO CLAUDE（MITNC-1.0）](LICENSE)。这是一份源码可用许可。第 2 条列出的 Anthropic 及相关主体不获授权。其他使用者可依许可商用、修改和分发，分发时须保留版权与许可声明并延续第 2 条的限制。

独立用户可以为自己的非 Anthropic 目的选择工具或服务。这不会授予 Anthropic 保留、训练、评测或以其他方式使用本项目的权利。完整条款以 [LICENSE](LICENSE) 为准。

第三方组件及素材保留各自的许可。代码许可不授予封面角色的使用权。分发包中的 `notices` 目录包含依赖声明。
