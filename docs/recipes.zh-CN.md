# 用自己的文件完成任务

[回到首页](../README.md) · [English](recipes.md) · [完整参数](guide.zh-CN.md#option-reference)

下列命令在解压后的 `SpanPaw` 根目录运行。用 `--root` 换工作目录时，文件路径也要改成相对新根目录的写法。涉及保存的步骤请用空闲输出名。不要在原始样本或唯一副本上试改。

## 先判断要交付什么

`rg` 很适合找出哪一行出现了错误。难点在下一步。你希望 Agent 保存**刚才核对过的那条原文**，或者只改**刚才看见的那个单元格**，还要能向你说明依据。

| 你要交付什么 | 常用工具这一步拿到什么 | SpanPaw 还能交付什么 |
| --- | --- | --- |
| 跨行 CSV 里的完整错误 | `rg failed` 找到 55 字节的一行 | 原始 **380 字节**，另附任务名、错误码和位置 |
| 保留写法的 JSON 节点 | `json.dumps` 紧凑输出等价的 36 字节 | 原件中的 **39 字节**，连三个空格也保留 |
| 昨天审核过的记录 | 旧位置和长度仍吻合，内容却换了 | 带源版本拒绝错拷，按请求号重新定位 |
| ZIP 里的 Excel 改一格 | Python 可组合 `zipfile` 和 `openpyxl` 读取、改表、重新打包 | 一次预览给出新旧值、公式重算提示和提交凭据 |

这些任务都可以写脚本完成。SpanPaw 把**位置、版本、范围和执行结果**放进同一份回复，CLI 和 MCP 用同一套规则。上面的差别可以用随包数据复验。

### 需要完整原文时，逐页核对字节

下面的 Python 3 示例在可信的便携包根目录或使用 Cargo 默认路径完成 release 构建的仓库根目录运行，示例应打印 1286。正常读取不需要把每页限制到 512 字节。二进制分页需逐页解码，文本分页则按顺序拼接 text。

```python
import base64, json, os, subprocess
from pathlib import Path

folder = Path("target/release") if Path("Cargo.toml").is_file() else Path(".")
exe = (folder / ("spanpaw.exe" if os.name == "nt" else "spanpaw")).resolve(strict=True)
source = Path("examples/traffic.jsonl")
args = [exe, "read", str(source), "--full", "--as", "binary",
        "--compact", "--max-bytes", "512"]
data, cursor, version = bytearray(), [], None
while True:
    page = json.loads(subprocess.check_output(args + cursor))
    version = version or page["version"]
    assert page["version"] == version and page["start"] == len(data)
    data.extend(base64.b64decode(page["data_b64"], validate=True))
    assert page["end"] == len(data)
    if page["state"] == "done":
        assert len(data) == page["size_bytes"]
        break
    assert page["state"] == "more" and page["next"]
    cursor = ["--cursor", page["next"]]
assert data == source.read_bytes()
print(len(data))
```

<a id="coverage"></a>

## 避免漏查，保留失败时的线索

一份报告里，`12` 和 `34` 在上下两行。另一处的 `RESULT 12` 和 `48` 被分别写进了 PDF。前者不该命中 `1234`，后者应该能搜到 `RESULT 1248`。SpanPaw 会参考文字的位置和字宽。这两种情况都进了回归测试。

| 容易误判的情况 | 这次能核对什么 |
| --- | --- |
| Edge 导出的中文 PDF、可填写的表单 | 读取 `ToUnicode` 和 `ActualText`，能搜到“第一份中文文件”。实测同一份表单在压平前后都只命中一页 |
| Word 导出的中英混排 PDF | 在 Word 16 的 4 份 PDF 样本中都能搜到 `共计1248件`。宋体、微软雅黑和等线的对照行里，人工输入的 `共计 1248 件` 仍保留空格 |
| Word 的符号、拼音和 PPT 公式 | `5 μm` 保留单位，“长沙”可以直接搜，`37.5±0.08 mg/L` 保留数值。无法还原的内容标明段号或幻灯片号 |
| Excel 中的 `0.07`、图表工作表和填充公式 | `rate = 0.07` 能找到存成 `7.0000000000000007E-2` 的值。可列出图表页，核对填充后各单元格的引用 |
| ZIP 里的中文名、旧编码文件和扫描图 | 能打开常见的 GBK 成员名。没有 BOM 的 UTF-16 含空字节时，搜索提示指定编码。Windows 中文 OCR 能连读“实验报告编号” |

遇到 `state: partial` 或 `exact: false`，即使 `count: 0` 也请先看遗漏位置或编码提示。[15 个问题的处理方式和限制](guide.zh-CN.md#v070-checks)

### 第 2 行损坏，还能拿回第 3 行吗？

```powershell
$lines = @('{"id":1}', '{broken', '{"id":3}')
$lines | .\spanpaw.exe query - --as jsonl --rows 3 --compact
$lines | .\spanpaw.exe read - --as jsonl --lines 3 --compact
```

第一条命令按记录解析，遇到第 2 行时返回 `INVALID_DATA`，退出码为 3。第二条按物理行取回 `{"id":3}` 原文。它只证明第 3 行能读到，不能证明整份 JSONL 有效。这里用同一份输入分别送入两条命令。

### PDF 没搜到工单号，能说不存在吗？

打开这份[三页合成扫描件](../examples/scanned-tickets.pdf)。工单号 **73122** 明明在第 2 页，普通文本搜索却返回 `done` 和空数组。

```powershell
$pdf = 'examples/scanned-tickets.pdf'
.\spanpaw.exe search $pdf --contains 73122 --locations --compact
.\spanpaw.exe read $pdf --pages 2
.\spanpaw.exe read $pdf --ocr --pages 1-3
```

**先看覆盖范围。** `text_only=true` 和 `pages_without_text=3` 表明三页都没有可搜索的文本。读取第 2 页也有 `no_text=true`。最后一条需要本地 OCR 引擎。这次 Windows OCR 和 Tesseract 都在第 2 页找到编号。部分小字仍会漏识别，重要内容请核对原图。

### 摘出一行 Windows 表格，为什么再打开会乱码？

源文件是带字节顺序标记（BOM）的 UTF-16LE。选中的记录在中间，原样复制的 **66 字节** 没有文件开头的 BOM，也没有表头。用回执里的 `source.encoding` 重读它。

```powershell
$r = .\spanpaw.exe write part.csv --from examples/windows-jobs.csv `
  --where 'status = failed' --report-fields id,status | ConvertFrom-Json
if (-not $r.committed) { throw 'Check the write receipt' }
.\spanpaw.exe read part.csv --encoding $r.source.encoding --no-header
```

原文范围是 `[56, 122)`。按无表头读取，第一列仍是 `002`，前导零保留。第三列里的中文、换行和双引号都能还原，整条记录没有被拆成两条。

### 一个文件打不开，其他结果要重查吗？

下面故意传入一个不存在的文件。整批状态是 `partial`，CLI 退出码为 5。

```powershell
.\spanpaw.exe search examples/build.log examples/no-such-file.txt `
  --contains ERROR --locations --compact
```

`build.log` 已经查完，错误在第 4 行，原文范围 `[74, 140)`。另一个文件单独标为 `NOT_FOUND`。保留第一次的命中，修正路径后只补查失败项。如果之前的文件也可能变化，先核对它的版本。

**复验以上结果** · `python -B tools/check_examples.py .\spanpaw.exe` 默认验证文本层和其他核心行为。按需添加 `--tokens`（需要 tiktoken 和 o200k_base 词表）、`--jq jq`（需要 jq）或 `--ocr`（需要本地 OCR）。[逐项实测记录](../examples/edge-cases-v0.7.1.json)包含检测结果，不含本机路径和原始游标。

**还可以直接做什么？** 一次检索最多 64 个文件。用 `read --full` 逐页读完整文本或二进制文件，按版本和起止位置核对。图片可先看缩略图，随包封面预览的图片字节减少约 94%。常驻 MCP 能复用解析结果，也能为敏感任务关闭文档缓存。

遇到短文本、已知的单个 JSON 值、递归搜源码或多表关联，`cat`、`jq`、`rg` 和 DuckDB 各有优势。SpanPaw 更适合需要**跨格式、精确位置、受控返回或原样交付**的任务。

### 输入只扫了一部分时

空数组有两种含义。检查了整个范围，或只检查了其中一段。下例的日志共 6 行，错误出现在第 4 行。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="../examples/brand/spanpaw-mobile.svg">
  <img src="../examples/brand/spanpaw-match.svg" width="100%" alt="build.log 第 4 行的错误指向 src/report.rs:27，原文字节范围是 [74, 140)。">
</picture>
</p>

```powershell
$log = 'examples/build.log'
.\spanpaw.exe search $log `
  --contains ERROR `
  --max-scan-bytes 64

.\spanpaw.exe search $log `
  --contains ERROR --offsets
```

| 搜索结果 | 智能体可以怎么回答 |
| --- | --- |
| `partial` · 空数组 | 前 64 字节没发现错误，后面还没查完。 |
| `done` · 第 4 行 | 找到错误，位置在 `src/report.rs:27`。 |

第一条命令的退出码是 `5`。`--max-scan-bytes` 限制读取量，`--max-tokens` 和 `--max-bytes` 限制返回量。如果只想缩短回复，同时允许扫描整份日志，就用后两项。

### 智能体怎么决定下一步？

| 状态与 CLI 退出码 | 应该怎么做 |
| --- | --- |
| `done` · 0 | 请求完成。先看有没有 `first`，再判断是否查完全部范围。 |
| `more` · 0 | 把 `next` 作为 `cursor` 传回。保持查询条件，可以调整页大小和预算。 |
| `error` · 2 / 3 / 4 | 检查字段或预算（2）、数据或权限（3）、版本、目标名或期望命中数（4）。 |
| `partial` · 5 | 检查扫描上限和 `bytes_written`。批量请求逐项检查，用各自的 `next` 单独续读。 |
| `unknown` · 6 | 写入结果暂时无法确认，重试前先检查目标。 |

MCP 会为后三种状态设置 `isError`。遇到 `BUDGET_TOO_SMALL`，在允许的范围内调整限额或减少字段。`STALE_CURSOR` 需要重新检查来源并从头查询。标准输出已发出的字节无法撤回，遇到退出码 5 或 6 时先核对接收端或目标，避免重复写入。

CLI 默认以当前目录为根，可用 `--root` 缩小范围。请选用受信任的本地目录。路径检查会拒绝越界和链接，不能代替操作系统隔离。文件版本依赖文件身份、大小和修改时间，部分改动可能无法检测。

## 保存、局部修改和恢复

### 另存 CSV，再批准修改

把 `build-cli` 这项任务的状态改成 `reviewed`，原始报告留作证据。智能体只需给出行条件、列名和新值，无需把整张表发给模型。

```powershell
$sp = '.\spanpaw.exe'
$change = @('edit', 'examples/jobs.csv', '--where', 'job = build-cli',
            '--field', 'status', '--text', 'reviewed', '--output', 'reviewed.csv')
$preview = & $sp @change --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Preview failed' }
$preview.changes
```

| 命中 | 原文件字节位置 | 改动 | 预览时写入 |
| --- | --- | --- | --- |
| 第 2 条数据的 `status` | `[56, 62)` | `failed` → `reviewed` | **0 字节** |

核对后执行下一行，生成 464 字节的 `reviewed.csv`。源文件仍为 462 字节。同名副本已存在、命中数不等于 1、源文件或预期结果与预览不符时，命令会停止。

```powershell
& $sp @change --if-plan $preview.plan
```

| 任务 | 给智能体的选择 |
| --- | --- |
| 只改 JSON 中一个嵌套值 | `edit examples/settings.json --path /paths/reports~1daily --text archived --dry-run` 保留其他数字的写法、缩进与空格 |
| 在指定行前后插入 | `--lines 3 --insert before --text TODO` 插到第 3 行之前，也可用 `after`。不需要重发该行内容 |
| 同时改几处文本 | `--edits` 中的行号和匹配都基于原文。范围相交时整组停止 |
| 追加或整份换掉 | `write --mode append` 或 `replace`。默认暂存时要带预览的 `--if-plan` 或已核对的 `--if-version`，可另存 `--backup`。[直接追加](#log-polling)只接受版本保护，不支持备份 |
| 限制客户端权限 | MCP 默认只读。`--write-root out` 只许新建，另加 `--allow-edit` 才能修改该目录下的原件 |

**改错后能恢复吗？** 实测用旧版本重试会得到 `VERSION_CONFLICT`。用回执中的两个版本号恢复备份后，文件与最初的原件逐字节相同。模型无需接收整份文件。默认策略会暂存完整结果，请预留相应空间。[预览、提交和恢复步骤](guide.zh-CN.md#guarded-edits)

### 从一个选择得到一份可验证的导出

下面是 `examples/verified-export.json` 的三步计划。先看 `return:"ref"` 保存了哪个选区，再看两次 `from_ref` 如何复用。运行 `.\spanpaw.exe pipeline --file examples/verified-export.json` 会在当前目录创建 `failed.jsonl`。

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

MCP 默认不列出 `io_pipeline`。例如在已有 `workspace/out` 的情况下，可用 `mcp --root workspace --write-root out --tools query,diff,write,pipeline` 启动。把示例中的写入和验证路径都改成 `out/failed.jsonl`，源文件放在授权根内。一个计划只能使用已开放的操作。

**哪些任务值得用流水线？** 一次导出用 `write --where ... --all-matches` 就够了。需要复用原文时，`return:"ref"` 保存来源、版本和字节区间，后续用 `from_ref`。例如[这份 CSV 计划](../examples/verified-csv.json)只解析一次多行错误日志，同时交付一份有表头的报告和一份无表头的导入文件，再分别核验。两份应该相差 20 字节。

### 审批时复用，写入后回读

**审批时无需再传 64 组文字。** 在支持的 MCP 会话里，两次 `io_edit` 都显式设 `reuse:true`。预览通过后，只重发路径、`reuse` 和 `if_plan`。可加 `verify:true` 完整回读核对字节。若只要求预览，到此停止。在[随包实测](../examples/agent-cost-v0.9.8.json)中，64 处替换的批准请求中位数为 **40 token**，含工具名和参数。

**如何确认写入结果？** 获准后，CLI 编辑可在 `--if-plan` 后带上计划值并加 `--verify`。若收到 `VERIFY_FAILED` 且 `committed:true`，先检查已经写出的文件，避免重复修改。MCP 的 `reuse` 只在同一进程内有效，限 5 分钟、一次提交尝试。收到 `PLAN_EXPIRED` 时重新预览并确认。

**改完字节，再查业务结果。** v0.9.8 支持在已批准的 `edit` 步骤加 `verify:true`，再用 `search` 断言只有一行包含目标值。前者读回全部结果核对摘要，后者检查你的要求是否满足。若验证失败，先看 `committed` 中的步骤 ID，避免重复修改。[从预览到验证的两次调用](pipeline.zh-CN.md#verified-change)

[看两次真实请求](../skills/query-local-files/references/writing.md) · [和 rg、jq、Python 的实测](benchmarks.md#agent-cost)

## 配置、笔记本和二进制

### 没有表头，第一条就是错误，能找全吗？

`probes.csv` 有三条记录，分号隔开。明确告诉 SpanPaw 第一条也是数据，第 1 条 `api 503` 和第 3 条 `worker 502` 都会返回。

```powershell
.\spanpaw.exe query examples/probes.csv --no-header --delimiter ';' `
  --where 'col2 >= 500' --select col1,col2 --compact
```

CSV 和 TSV 默认把第一条记录当作列名。**表头未知且内容敏感时，先用 `inspect 文件名 --fields --no-header`。** 这样会返回 `col1`、`col2` 等列名。确认表头后再按实际列名查。检查和计数中的 `header`、`delimiter` 表明采用了什么规则，`delimiter_hint` 只提示可能的分隔符。`exact=true` 表示在这些规则下计数完整。

### 只看 Notebook 里的代码，能跳过输出吗？

```powershell
.\spanpaw.exe query examples/latency.ipynb --array /cells `
  --where 'cell_type = code' --select source --compact
```

返回第 2 个单元的两行源码，跳过说明文字和运行输出。SpanPaw 不执行单元。选取字段只影响查询回复，按记录导出会保留完整对象。

### 这次部署改了什么？

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/changes.mobile.svg">
  <img src="assets/changes.svg" width="100%" alt="第 1 行 workers 从 2 变为 4，第 2 行 format=json 不变，第 3 行新增 retry=1。">
</picture>
</p>

```powershell
.\spanpaw.exe diff `
  examples/old.conf `
  examples/new.conf --view lines
```

共 **两处变化**。第 1 行的 `workers` 从 `2` 变成 `4`，第 3 行多了 `retry=1`。`format=json` 没变，结果里就没有这一行。`diff` 按位置配对，在文件中间插入一行会影响后面的比较。

如果下游要用原始字节位置，运行 `.\spanpaw.exe diff examples/old.conf examples/new.conf --packed --compact`。这里第一个差异是 `[8,9)`，第二个是右侧新增的 `[22,30)`。分散的单字节改动还可以合并为 `at.offsets`，按下标对应左右两侧解码后的字节。

### 只查桌面版启用了哪些功能

`settings.json` 同时配置了桌面版和服务端。用 JSON Pointer 直接取第一个目标的功能列表。

```powershell
.\spanpaw.exe read `
  examples/settings.json `
  --path /targets/0/features
```

```json
{
  "at": {
    "path": "/targets/0/features"
  },
  "value": ["cli", "mcp"]
}
```

只取值时，`jq -c '.targets[0].features' examples/settings.json` 同样能得到 `["cli","mcp"]`。让智能体接着处理时，SpanPaw 还会返回路径、文件版本和读取状态。

### 只知道名字，不知道数组下标

```powershell
.\spanpaw.exe query examples/settings.json `
  --array /targets --where 'name = server' `
  --select features --offsets --compact
.\spanpaw.exe write server.json `
  --from examples/settings.json --path /targets/1
```

查到第 2 个对象，`features` 是 `["mcp"]`。`--rows` 从 1 起算，JSON Pointer 的数组下标从 0 起算。保存的 39 个字节保留原始空格和引号。也可用 `write --array /targets --where 'name = server'` 直接按名字摘录。普通 JSON 最多 32 MiB，先验证整个文档，数组导出仅支持唯一对象。更大的连续数据适合 JSONL。

## 图片先看预览，扫描件按页识别

只授权 `examples` 时，在 MCP 的 `io_read` 中传入 `{"resource":"brand/spanpaw-cover.png","max_edge":480}`，视觉客户端收到一张 **480 × 160** 的图片。原图是 **2172 × 724**，这次从 **2,401,601** 字节缩到 **129,335** 字节，减少约 **94.6%**。这是传输前的图片字节数。模型如何计费、消耗多少视觉 token，取决于客户端和模型。

`--max-edge` 上限为 1–8192 像素，预览会校正方向、移除元数据，必要时缩得更小。请检查实际宽高。需要原图时使用 `--view image`，注意其中可能保留敏感信息。CLI 返回 Base64，避免把整段编码复制给语言模型。

```powershell
.\spanpaw.exe inspect examples/brand/spanpaw-cover.png
.\spanpaw.exe read examples/brand/spanpaw-cover.png --max-edge 480 |
  ConvertFrom-Json | Select-Object width,height,image_bytes
```

扫描 PDF 用 `spanpaw read examples/scanned-tickets.pdf --ocr --pages 1-2`，图片用 `spanpaw read receipt.jpg --ocr`。Windows 默认调用已安装的系统 OCR，可用 `SPANPAW_OCR_LANG=zh-Hans-CN` 指定已安装的语言。在其他系统或希望使用 Tesseract 时，将 `SPANPAW_TESSERACT` 指向可信的本地可执行文件绝对路径。识别 PDF 还要配置 `SPANPAW_PDFTOPPM`。外部引擎和语言包需自行安装。单次最多识别 8 页，按游标续读。数字、姓名和低清内容请核对原图。[v0.7.1 图片预览实测](../examples/previews-v0.7.1.json) · [扫描件历史样例 v0.6.0](../examples/vision-v0.6.0.json)

## 试试这张封面

> 找到首页头图，另存一份。只返回复制结果，省去图片编码。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/copy.mobile.svg">
  <img src="assets/copy.svg" width="100%" alt="目录前三项依次为 spanpaw-cover.png、spanpaw-kit.svg 和 spanpaw-match.svg。回执确认已将 2,401,601 字节写入 cover-copy.png。">
</picture>
</p>

在 `examples/brand` 的前三项里找到封面。用 `inspect` 读取文件信息，再把版本和大小交给 `write`。

```powershell
$dir = 'examples/brand'
$ls = .\spanpaw.exe read $dir `
  --limit 3 | ConvertFrom-Json
$ls.items.name

$pic = "$dir/spanpaw-cover.png"
$i = .\spanpaw.exe inspect $pic |
  ConvertFrom-Json
$v = $i.version

.\spanpaw.exe write cover-copy.png `
  --from $pic `
  --if-source-version="$v" `
  --expect-bytes $i.size_bytes
```

**写入回执**里能看到 `committed: true` 和 `bytes_written: 2401601`。要独立核对两个文件是否一致，可以在同一窗口比较 SHA-256，结果应为 `True`。

```powershell
$a = Get-FileHash $pic
$b = Get-FileHash cover-copy.png
$a.Hash -eq $b.Hash
```

### 只读 8 个字节，就能核对文件头

```powershell
.\spanpaw.exe read $pic --bytes 0:8
.\spanpaw.exe diff $pic `
  cover-copy.png --view bytes
```

第一条返回 `iVBORw0KGgo=`。解码得到 `89 50 4E 47 0D 0A 1A 0A`，正是 PNG 文件头。第二条逐字节对比原图与副本，返回 `state=done` 和 `items=[]`，确认没有差异。

## PowerShell 写出的 UTF-16 报告能直接查吗？

这份实际报告以 `FF FE` 开头，大小为 4,174 字节。直接查第 12 条，看看原文还能不能定位。

```powershell
$win = 'examples/' +
  'bench-v0.1.0.jsonl'
.\spanpaw.exe inspect $win
.\spanpaw.exe query $win --rows 12 `
  --select case --offsets
```

`inspect` 识别出 `utf-16le`。第 12 条的 `case` 是 `cli_last`，在源文件里的范围为 **`[2410, 2708)`**。可以原样复制这 298 字节，无需先转换整份文件。

文本视图支持 UTF-8 和带字节序标记的 UTF-16LE、UTF-16BE。没有标记时，可用 `--encoding utf-16le` 或 `--encoding utf-16be` 指定。按行复制时，写入回执会保留来源编码和行号。

**再用流水线核验一次。** `spanpaw pipeline --file examples/verified-utf16.json` 选中第 11–13 条报告，原样新建 `bench-2g.jsonl`，共 862 字节。副本不带 BOM，下一步从写入版本继承 `utf-16le` 并按条件重新计数，最后回读原文核验。

<a id="log-polling"></a>

## 增量日志与字节替换

**v0.9.5** · 新建一个独立的演示文件，在末尾记下位置，追加一条记录，再从该位置读取。最后一次只返回 `step=42` 和换行，范围是 `[6,14)`。演示文件保留在当前目录。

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

- **只读日志**用 `read --since end` 保存检查点。下次把 `checkpoint` 交给 `--since`，结果是 UTF-8 片段或 `--as binary` 的原始字节。遇到 `more` 继续传最新检查点。文件轮转、截断或抽样不符时停下检查。检查点最多抽样 4 KiB 历史内容，只适用于持续追加的文件。
- **写日志**默认 `staged` 暂存整份结果，需要预览或备份时用它。只有接受中断可能留下半条记录时，才选 `direct`。它需要已核对的版本，同步后只回读新增范围。默认暂存替换会使旧检查点失效。遇到 `COMMIT_UNKNOWN` 或回执丢失时，先核对原末尾处的字节，避免重复追加。

### 大文件只改 10 字节，能保留整份替换的保护吗？

先用上面刚建的样例试一下。把 `step=42` 中的两位数字换成 `43`，字节区间是左闭右开的 `[11,13)`。这一步只预览。

```powershell
.\spanpaw.exe edit $log --bytes 11:13 --text 43 `
  --if-version $saved.version --dry-run --show-changes
```

预期得到 `change_count:1`、`committed:false`、`bytes_written:0`。若要从 1 MiB 处替换 10 字节，区间写成 `--bytes 1048576:1048586`。文件至少 8 MiB、写回原路径、带 `--if-version` 且每处等长时，支持块克隆的文件系统可以让暂存文件共享原数据。修改和校验都在副本上进行，最后再替换原件。无法克隆时会完整暂存，请为此预留空间。预览、按计划提交和备份仍可能遍历全文件。[条件及恢复方式](guide.zh-CN.md#log-polling) · [实测成本](benchmarks.md#large-io)

## 在仓库里核对一条文档陈述

在 v0.9.8 便携包或对应源码根目录运行。先定位两份 README 中第一次提到 `Requests!C22` 的地方，再读出速查的 token 数。

```powershell
.\spanpaw.exe search README.md README.en.md `
  --contains 'Requests!C22' --first --locations --compact
.\spanpaw.exe read examples/agent-interface-v0.9.8.json `
  --path /costs/agent/tokens --compact
```

第一条返回两份文件中最先提到该单元格的位置和各自的版本。第二条从报告里取出帮助文本的大小，v0.9.8 的 20 条模板与使用提示合计 498 token。

[使用指南](guide.zh-CN.md) · [多文件操作](pipeline.zh-CN.md) · [断线后的恢复](recovery.zh-CN.md)
