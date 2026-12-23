<p align="center">
  <img src="examples/brand/spanpaw-cover.png" width="100%" alt="SpanPaw · 给 AI 智能体使用的本地文件工具">
</p>
<p align="center"><sub>Chiikawa © nagano. 本演示文稿中的相关角色插图由 AI 辅助生成，仅用于非商业开源项目展示，与原作及其版权方无关联。</sub></p>

<p align="center">
  <strong>让 AI 找到出处，改对位置，保留原件。</strong><br>
  SpanPaw 是智能体的本地文件工具。<br>
  跨格式检索、按预算读完全文，也能直接改 ZIP 里的 Excel。
</p>

<p align="center">
  <strong><a href="https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.7.1">v0.7.1 预览版</a></strong> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-windows-x86_64.zip">Windows x64 ZIP</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-windows-x86_64.mcpb">MCPB</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-source.zip">源码</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SHA256SUMS">SHA-256</a><br>
  <img src="examples/brand/spanpaw-kit.svg" width="300" alt="Rust 编写，支持 CLI 和 MCP，可离线运行"><br>
  <strong>中文</strong> · <a href="README.en.md">English</a><br>
  <a href="#快速上手">快速上手</a> · <a href="#六种用法与实测结果">六个示例</a> · <a href="#接入-mcp">MCP</a> · <a href="#实测对照">实测对照</a>
</p>

> **第一次交给 Agent？** 让它先运行 `spanpaw help --agent`。一屏给出 15 条可执行模板、续读方法和写入前的检查，共 359 token（`o200k_base`）。Windows 便携包在解压后的 `SpanPaw` 目录运行 `.\spanpaw.exe help --agent`。

**要改表格？** 在 1 万行 Excel 里改一个单元格，连同检查版本实测 104 毫秒，openpyxl 为 430 毫秒。高频追加日志仍建议用原生接口。[在本页看 8 项写入对照](#实测对照)。

## 在五种文件中追查一个请求

> 报告说网页请求失败了。请核对 Word、PDF、幻灯片、Excel 和原始日志。哪次请求出了错，依据在哪里？

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/evidence.mobile.zh-CN.svg">
  <img src="docs/assets/evidence.zh-CN.svg" width="100%" alt="web 命中 Word 第 14 段、PDF 第 1–2 页、幻灯片第 2–3 页、Excel 第 22–25 行和日志第 21–24 行。筛选 5xx 后，唯一的失败是请求 20，状态码 503。">
</picture>
</p>

按默认范围搜索 `web`，在五个文件中定位 13 处命中。Word 正文第 14 段提到服务名。再筛选 Excel `Requests` 表中的 5xx，**请求 20，HTTP 503** 是唯一符合的记录。PDF 第 2 页、幻灯片第 3 页、工作表第 22 行和日志第 21 行可以互相核对。

```powershell
.\spanpaw.exe search examples/incident.docx examples/incident.pdf `
  examples/incident.pptx examples/traffic.xlsx examples/traffic.jsonl `
  --contains web --locations --compact
```

`--locations` 只返回命中位置及必要的文件信息，省去匹配的正文。下面两条命令先取出三列，再从 ZIP 里读到同一行，压缩包无需解压到磁盘。

```powershell
.\spanpaw.exe query examples/traffic.xlsx --where "service = web" `
  --where "status >= 500" --select request,status,source_line --compact
.\spanpaw.exe read examples/incident.zip --member reports/traffic.xlsx --cells A22:D22
```

```json
{"at":{"row":22},"value":{"request":20,"source_line":21,"status":503}}
```

上面摘录了查询返回的一项。[合成样本和逐项核对结果](examples/multiformat-v0.7.1.json)随包提供。Windows 解压后双击 **`demo.cmd`** 可跑五步只读演示。打开 **`showcase.html`** 可离线查看图表，切换中英文，复制 CLI 命令或 MCP 参数。复制 MCP 参数前，选好授权目录。默认只需授权 `examples`。

<details>
<summary><strong>沿着位置核对报告、幻灯片和原始日志</strong></summary>

```powershell
.\spanpaw.exe read examples/incident.docx --paragraphs 14 --compact
.\spanpaw.exe read examples/incident.pdf --pages 2 --compact
.\spanpaw.exe read examples/incident.pptx --slides 3 --compact
.\spanpaw.exe read examples/traffic.jsonl --rows 21 --compact
```

同一条日志在 Excel 里位于第 22 行。工作表首行是表头，日志首行就是数据。

</details>

## 只改一个单元格，先看它会改哪一格

**用 v0.7.1 试一次** · 在解压后的 `SpanPaw` 文件夹打开 PowerShell。下面的预览只返回改动和计划，确认后再生成副本。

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
| 追加或整份换掉 | `write --mode append` 或 `replace`。原地修改要带预览的 `--if-plan` 或已核对的 `--if-version`，可另存 `--backup` |
| 限制客户端权限 | MCP 默认只读。`--write-root out` 只许新建，另加 `--allow-edit` 才能修改该目录下的原件 |

**同样的数据，文件里会改几处？** [可复现实验](tools/check_edits.py)用 1,048,658 字节的 JSON。目标是把数字 ID `2` 的 `ms` 从 `1.00` 改为 `45`，另有一条 ID 为字符串 `"2"` 的记录。

| 核对项 | Python 标准库 `json.loads` → 赋值 → 默认 `json.dumps` | SpanPaw `--array /jobs --where 'id === 2' --path /ms --json 45` |
| --- | --- | --- |
| 重新解析后的数据 | 一致 | 一致 |
| 另一条记录的 `ms` 写法 | `1.0` | `1.00` |
| 修改范围外的原始字节 | 整份重新序列化，空格和行尾也会变化 | 逐字节相同，保留 BOM 和 CRLF |

**改错后能恢复吗？** 实测用旧版本重试会得到 `VERSION_CONFLICT`。用回执中的两个版本号恢复备份后，文件与最初的原件逐字节相同。模型无需接收整份文件。本地提交仍需暂存完整结果，预留相应磁盘空间。[预览、提交和恢复步骤](docs/guide.zh-CN.md#guarded-edits)

## 直接改 ZIP 里的 Excel，原包留着核对

假设请求 20 已复测成功，想做一份状态码改为 200 的演示副本。告诉 Agent 改 `reports/traffic.xlsx` 里的 `Requests!C22` 即可。SpanPaw 在内存中处理这个成员，其他文件无需解压到目录。

```powershell
$patch = @('edit', 'examples/incident.zip', '--member', 'reports/traffic.xlsx',
           '--sheet', 'Requests', '--cells', 'C22', '--json', '200',
           '--output', 'review.zip')
$preview = & $sp @patch --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Preview failed' }
$preview.changes
```

| 写入前能核对什么 | 这次预览的结果 |
| --- | --- |
| 谁会变 | `Requests!C22` 的数值 **503 → 200**。数字不会变成文本 |
| 谁需要重算 | `Services` 表的 **9 个公式**保留。副本会清除旧缓存，并返回 `recalculation_required: true` |
| 谁不受影响 | 不写预览文件。提交后保留源 ZIP 和其他成员的内容 |

确认后运行下面的命令。`review.zip` 必须是未占用的新文件名。基于相同工作簿的独立实测中，Excel 重新计算后，三项服务的错误数合计从 6 变为 5。

```powershell
& $sp @patch --if-plan $preview.plan
if ($LASTEXITCODE -ne 0) { throw 'Commit failed' }
& $sp read review.zip --member reports/traffic.xlsx --sheet Requests --cells C22
```

### 同一套预览和提交，换成其他文件也能用

下面各行均可在上文的 PowerShell 会话中运行。去掉 `--dry-run` 前先确认目标，新建副本可用 `--output`，原地改动可带 `--backup`。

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

**复验**　运行 `python -B tools/check_document_edits.py $sp`。本机六个示例的预览回执为 **337–491 字节**，默认不带原文片段。三份 Office 样例中，76 个无需改动的内部部件逐字节相同。加 `--independent` 后，还会检查其他程序能否打开结果，比较未选中 PDF 页的渲染像素。

**边界**　按提取位置编辑可识别的内容。PDF 无法改扫描图上的字，替换后要复核排版。Excel 公式由表格软件重算。图片重新编码会移除原有元数据。保留原件、备份和未使用的字符串可能留下旧内容，请勿把这些操作当成安全脱敏。

## 搜到 0 条，能不能直接下结论？

一份报告里，`12` 和 `34` 在上下两行。另一处的 `RESULT 12` 和 `48` 被分别写进了 PDF。前者不该命中 `1234`，后者应该能搜到 `RESULT 1248`。v0.7.1 会参考文字的位置和字宽。这两种情况都进了回归测试。

| 容易误判的情况 | 这次能核对什么 |
| --- | --- |
| Edge 导出的中文 PDF、可填写的表单 | 读取 `ToUnicode` 和 `ActualText`，能搜到“第一份中文文件”。实测同一份表单在压平前后都只命中一页 |
| Word 导出的中英混排 PDF | 在 Word 16 的 4 份 PDF 样本中都能搜到 `共计1248件`。宋体、微软雅黑和等线的对照行里，人工输入的 `共计 1248 件` 仍保留空格 |
| Word 的符号、拼音和 PPT 公式 | `5 μm` 保留单位，“长沙”可以直接搜，`37.5±0.08 mg/L` 保留数值。无法还原的内容标明段号或幻灯片号 |
| Excel 中的 `0.07`、图表工作表和填充公式 | `rate = 0.07` 能找到存成 `7.0000000000000007E-2` 的值。可列出图表页，核对填充后各单元格的引用 |
| ZIP 里的中文名、旧编码文件和扫描图 | 能打开常见的 GBK 成员名。没有 BOM 的 UTF-16 含空字节时，搜索提示指定编码。Windows 中文 OCR 能连读“实验报告编号” |

遇到 `state: partial` 或 `exact: false`，即使 `count: 0` 也请先看遗漏位置或编码提示。[15 个问题的处理方式和限制](docs/guide.zh-CN.md#v070-checks)

## 同样是 53 字节，旧位置已经指向另一个请求

> 昨天让智能体找出失败请求，今天才批准保存。期间有人补了一条记录。旧的行号还可信吗？

我们复制了这份日志，在第 21 行前插入请求 99。它和原来的请求 20 一样长，都是合法 JSON。旧行号、旧字节范围、预期长度**全部对得上，却指向另一个请求**。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/moving.mobile.zh-CN.svg">
  <img src="docs/assets/moving.zh-CN.svg" width="100%" alt="第 21 行的请求 20 变成了同样大小的请求 99。带版本写入被拒绝，按编号重新查到第 22 行。">
</picture>
</p>

| 交给下一步的信息 | 实际发生了什么 |
| --- | --- |
| 只给 `[1074, 1127)` 和 `--expect-bytes 53` | 长度校验通过，保存了请求 **99**。 |
| 再带上查询返回的 `version` | `--if-source-version` 检测到变化，返回 `VERSION_CONFLICT`，没有新建错误副本。 |
| 拿旧书签接着读 | 返回 `STALE_CURSOR`，提示需要重新查询。 |
| 保留业务编号 `request = 20` | 在第 **22** 行重新命中，范围 `[1127, 1180)`，副本与之前确认的 53 字节完全一致。 |

**跨轮协作时，留下来源、版本、位置和业务编号。** 位置用于直达，版本用于判断还能否沿用旧位置，编号用于重新查找。版本依据文件身份、大小和修改时间等信息，无法识别所有改动。需要证明字节一致时，另行保留并比对摘要。

**按已审阅的版本保存。** 下例从查询结果读取版本和位置，用相对路径保存。字节区间含起点，不含终点。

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

上面演示了正常保存。只在确认需要最新内容时重新按编号查询。若必须拿到**当时那份原文**，应保留当时的副本，旧版本标识无法恢复历史内容。运行 `python -B tools/check_examples.py .\spanpaw.exe` 可以重现插行和拒写过程。脚本只改动临时副本。

## 本地保存 1 MiB，AI 只取两个字段和回执

> 找出失败的构建任务。告诉我任务名和错误码，完整记录另存一份，日志正文别贴进对话。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/delivery.mobile.zh-CN.svg">
  <img src="docs/assets/delivery.zh-CN.svg" width="100%" alt="CLI 回执中位数 116 个 token，含 build-cli 和 E0308。failed.csv 完整保留 15,421 行、1 MiB 原始记录。">
</picture>
</p>

`--report-fields` 控制回执里的业务字段。它还会返回来源范围、版本、字节数和写入状态。落盘的是整条原始 CSV 记录，保留引号、中文和换行。**回执精简，副本仍含全部字段。** 分享副本前请检查内容。

随包的 `jobs.csv` 可以马上试。目标文件需为新文件，这条命令应当保存 **11 行、380 字节**。

```powershell
.\spanpaw.exe write failed.txt --from examples/jobs.csv `
  --where "status = failed" --report-fields job,code --max-tokens 160
```

图中的 `failed.csv` 来自一份更大的合成样例。单条记录共 **1 MiB，跨 15,421 行**。原记录直接分词为 308,400 个 token。我们用独立的 Python `csv` 脚本完成相同的筛选、唯一性检查、原样保存和双字段返回。两边保存的内容逐字节一致。

| 新进程执行一次 | 参数 token | 输出 token | 合计 | 耗时中位数 |
| --- | ---: | ---: | ---: | ---: |
| SpanPaw CLI | 34 | 116 | **150** | **21.15 ms** |
| 内联 Python | 172 | **13** | 185 | 40.27 ms |

Python 只打印两个字段，可复用已有脚本时也省去传入脚本的开销。SpanPaw 的回执包含额外的校验信息。测试用的私有标记保留在文件中，没出现在 CLI 输出或 MCP 响应里。MCP 外层另计，这次完整响应为 280 个 token。

<sub>Windows x64，预热文件缓存，随机交错 31 轮。参数按不含程序路径的紧凑 JSON 数组计，输出含末尾换行，分词器为 o200k_base。完整原文计数仅描述把原文送入上下文的成本。</sub> [每轮记录](examples/handoff-v0.7.1.json) · [生成与复测](tools/check_handoff.py)

**如果选错了呢？** 默认只接受唯一命中。零条或多条会停止。目标重名、回执预算不足，或指定的来源版本已变化，也会拒绝写入。五种情况都用同一份合成数据验证过。

<details>
<summary><strong>先审核再保存，逐字核对随包的 11 行样例</strong></summary>

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/jobs.mobile.zh-CN.svg">
  <img src="docs/assets/jobs.zh-CN.svg" width="100%" alt="jobs.csv 中的 build-cli 任务失败。对话里只显示 build-cli 和 E0308，failed.txt 在本地保留完整的 11 行。">
</picture>
</p>

### ① 需要先审核时，只读两个字段

从构建记录里筛出失败的任务。`--select` 选择要读的字段，`--offsets` 让结果带上原文的位置。

```powershell
$src = 'examples/jobs.csv'
$q = .\spanpaw.exe query $src `
  --where 'status = failed' `
  --select job,code --offsets |
  ConvertFrom-Json
$q.items[0] | ConvertTo-Json
```

**查询结果**里有任务名 `build-cli` 和错误码 `E0308`。`at.row` 表示表头后的第 2 条数据。

```json
{
  "at": {
    "row": 2,
    "start": 46,
    "end": 426
  },
  "value": {
    "code": "E0308",
    "job": "build-cli"
  }
}
```

### ② 按刚才看到的版本保存

在同一个 PowerShell 窗口继续。确认查询已完成且只命中一条，再把字节范围 `[46, 426)` 和源文件版本交给 `write`。模型不用读完日志再把它写回去。

```powershell
if ($q.state -ne 'done' -or
    $q.items.Count -ne 1) {
  throw 'Check the selection'
}

$at = $q.items[0].at
$n = $at.end - $at.start
$span = "$($at.start):$($at.end)"
$v = $q.version

.\spanpaw.exe write reviewed.txt `
  --from $src --bytes $span `
  --if-source-version="$v" `
  --expect-bytes $n
```

`reviewed.txt` 和单步保存的 `failed.txt` 内容相同。这段示例故意触发了一次 Rust 编译错误。原始记录的 380 字节全部保留，包括 CSV 中的双引号和换行。

```text
build-cli,failed,E0308,"error[E0308]: mismatched types
 --> src/report.rs:2:5
  |
1 | pub fn report_id() -> u64 {
  |                       --- expected `u64` because of return type
2 |     String::from(""42"")
  |     ^^^^^^^^^^^^^^^^^^ expected `u64`, found `String`

error: aborting due to 1 previous error

For more information about this error, try `rustc --explain E0308`."
```

副本不含表头，但包含查询时省略的字段，分享前请检查。目标已存在会返回 `EXISTS`，检测到源版本变化会返回 `VERSION_CONFLICT`。两种情况都不会覆盖已有文件。

</details>

<details>
<summary><strong>在本机复现 1 MiB 对照与拒写测试</strong></summary>

Python 3.10 及以上可以直接用标准库运行第一条。第二条还需要 tiktoken 和 o200k_base 词表。脚本只在临时目录生成样本。

```powershell
python -B tools/check_handoff.py .\spanpaw.exe
python -B tools/check_handoff.py .\spanpaw.exe --tokens --rounds 31
```

</details>

## 快速上手

**0.7.1 预览版** · Windows x64 单个程序约 9.40 MiB，内含分词器 · [MITNC-1.0](LICENSE)

> **从 v0.6 升级** · 替换程序或重新安装 MCPB，再重启 MCP 服务。请重新读取受编码、表单或公式问题影响的文件。MCPB 仍默认只读，启用编辑需要单独授权。

**Windows 快速试用** · 把 [ZIP](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-windows-x86_64.zip) 和[对应校验文件](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-windows-x86_64.zip.sha256) 下载到同一个空文件夹，在该文件夹打开 PowerShell。预览程序未签名，请确认下载来源。以下命令校验后再解压并跑五步只读演示。普通读取可离线运行，无需 Python、模型或密钥。

```powershell
$zip = 'SpanPaw-v0.7.1-windows-x86_64.zip'
$expected = ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -split '\s+')[0]
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
    throw 'SHA-256 mismatch'
}
Expand-Archive -LiteralPath $zip -DestinationPath .
Set-Location .\SpanPaw
.\spanpaw.exe --version
.\demo.cmd --no-pause
```

**让 Agent 试一次** · 在可信的解压目录打开 Codex，允许使用包内的 `spanpaw.exe` 或已配置的只读 MCP。[随包技能](skills/query-local-files/SKILL.md)可以直接用下面这句话触发。

> `$query-local-files` 从 examples 里的汇报幻灯片找到失败的 web 请求，再去压缩日志和 ZIP 里的工作簿核对。给我页码、日志行和单元格，不写文件。

预期能定位到请求 20、状态 503、幻灯片第 3 页、日志第 21 行和 `Requests!C22`。

**从源码开始**，在仓库根目录用 Rust 构建。Windows 可将生成的程序复制到根目录再试上面的例子。

```powershell
cargo build --release --locked
Copy-Item .\target\release\spanpaw.exe .
.\spanpaw.exe read examples/incident.pdf --pages 2
```

macOS 和 Linux 在构建完成后可直接运行下面的命令。本版的原生运行数据来自 Windows x64。

```sh
./target/release/spanpaw query examples/traffic.xlsx \
  --where 'service = web' --where 'status >= 500' \
  --select request,status,source_line --compact
```

**让智能体试用**时，可在兼容的客户端加载同平台的 `.mcpb`，选择解压出来的 `examples` 文件夹。也可以用下面的命令生成 Codex 只读配置。它只打印配置，不改动客户端设置。客户端可能从其他目录启动，生成的配置会使用本机程序和授权目录的绝对路径。分享前请移除这些路径。

```powershell
.\spanpaw.exe mcp --root examples --client codex --print-config
```

## 六种用法与实测结果

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/strengths.mobile.zh-CN.svg">
  <img src="docs/assets/strengths.zh-CN.svg" width="100%" alt="五种方式按位置读取，字节与 token 双重限额，长记录分片续读，精确复制原文，首条命中即返回，MCP 按目录开放新建。">
</picture>
</p>

以下命令在仓库或便携包根目录执行。读取只用随包样例，写入只会新建文件。需要一次跑完全部案例时，执行 `python -B tools/check_examples.py .\spanpaw.exe`。默认只需 Python 3.10+ 标准库，所有测试写入都在临时目录。[本次实测结果](examples/edge-cases-v0.7.1.json)

### ① 按位置取数据

“只告诉我第 4 行哪里报错，别贴整份日志。” 同一个 `read` 可以读目录、字节、物理行、逻辑记录和嵌套值。下表每行直接接在 `.\spanpaw.exe` 后面。

| 命令 | 返回的内容 |
| --- | --- |
| `read examples/brand --limit 2` | 第一项是封面 `spanpaw-cover.png`。 |
| `read examples/diagnostic.bin --bytes 0:8` | 解码后为 `00 FF 01 80 41 41 42 43`。 |
| `read examples/build.log --lines 4-4` | 错误码 `E0308`，源位置 `src/report.rs:27`。 |
| `read examples/traffic.jsonl --rows 21` | 请求 20，HTTP 503。 |
| `read examples/settings.json --path /paths/reports~1daily` | 键名包含斜杠，取到的值是 `artifacts`。 |

### ② 同时限制字节和 token

“客户端一页最多 512 字节，模型每次还能接收 130 个 token。能把六条记录读全吗？” 三次读取相同的六条记录，不指定每页条数。

```powershell
.\spanpaw.exe read examples/traffic.jsonl --rows 1-6
.\spanpaw.exe read examples/traffic.jsonl --rows 1-6 --max-bytes 512
.\spanpaw.exe read examples/traffic.jsonl --rows 1-6 --max-bytes 512 --max-tokens 130
```

| 每页限制 | 首次回复 | 每页记录数 | 读完共用 |
| --- | --- | --- | ---: |
| 默认 | 607 字节 · 185 token | 6 | 185 token |
| 512 字节 | 438 字节 · 138 token | 3 + 3 | 254 token |
| 512 字节和 130 token | 361 字节 · 115 token | 2 + 2 + 2 | 324 token |

第二种结果能通过客户端，却超过模型的单次额度。第三种连读三页，**每页都满足两个限制，最终六条记录逐项一致**。遇到 `more`，保留原参数并加 `--cursor` 传回 `next`，直到 `done`。

**小页控制单次开销，读完全文时可能更贵。** 每页都要携带状态、版本等信息。如果只要结论，优先筛选、选列或统计。上表按 `o200k_base` 计算完整 CLI 输出，含换行。版本和游标可能影响计数，客户端外层另计。

### ③ 一条记录超过一页，也能接着读

一条失败记录跨了 11 行，原文 380 字节。带字段和位置的 JSON 项有 471 字节，再加外层信息就超过一页。

```powershell
.\spanpaw.exe read examples/jobs.csv --rows 2 --offsets --max-bytes 512
```

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/fragments.mobile.zh-CN.svg">
  <img src="docs/assets/fragments.zh-CN.svg" width="100%" alt="三次响应分别为 510、512、417 字节。解码后，按 0、165、330 的偏移拼接三个片段，恰好还原 471 字节的完整 JSON 项。">
</picture>
</p>

实际三次输出分别为 **510、512、417 字节**。每次把 `next` 作为 `--cursor` 传回，逐页解码 `fragment.data_b64`。按 `fragment.offset` 的 0、165、330 拼接，得到与一次读完相同的 471 字节 JSON 项。`fragment.at` 的 `[46, 426)` 才是原 CSV 的字节范围。

### ④ 保存原始证据，保留空格和引号

“配置项的值一样，为什么校验值不同？” 直接摘录 JSON 节点，随后对比常见的紧凑输出。

```powershell
.\spanpaw.exe write server-copy.json --from examples/settings.json --path /targets/1
jq -bcj '.targets[1]' examples/settings.json
```

```text
39 B   {"name": "server", "features": ["mcp"]}
36 B   {"name":"server","features":["mcp"]}
```

`jq` 返回语义相同的 36 字节 JSON。SpanPaw 保留源文件 `[74, 113)` 的 **39 字节**，包括三个空格。原始片段和副本的 SHA-256 都以 `f289a5e60d50` 开头，紧凑结果为 `c92c2777ddbd`。只想知道值时用 `jq` 很合适，复现原始输入时要保留字节。

### ⑤ 上游还没关闭，先返回第一条失败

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

复测脚本只送入这两行并保持写入端打开，读端已经返回 **`002`** 并退出。适合实时告警。`first=true` 只确认首个命中，不能说明后面没有别的故障。

如果要把原文交给另一个程序，运行 `.\spanpaw.exe write - --from examples/build.log --lines 4-4 --receipt`。标准输出只有 **66 字节原文**，JSON 回执走标准错误。接收方应分开读取这两个流。

### ⑥ 只允许在指定目录新建文件

MCP 默认提供五个只读工具。需要交付时才授权新建。以下示例假设 `examples/out` 已存在。可以先用 `.\spanpaw.exe write examples/out --kind directory` 创建它。

```powershell
.\spanpaw.exe mcp --root examples --write-root out --print-config
```

通过客户端用这份配置启动服务，向 `io_write` 传入以下参数。

```json
{
  "resource": "out/failed.txt",
  "from": "jobs.csv",
  "where": ["status = failed"],
  "report_fields": ["job", "code"]
}
```

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/scope.mobile.svg">
  <img src="docs/assets/scope.svg" width="100%" alt="第一次新建 out/failed.txt 成功，重复写入返回 EXISTS。写到 out 之外的 blocked.txt 返回 ACCESS_DENIED。">
</picture>
</p>

第一次写 `out/failed.txt`，从唯一一条失败记录中保存了 **380 字节**，同名再写返回 `EXISTS`，只把 `resource` 改成授权范围外的 `blocked.txt` 返回 `ACCESS_DENIED`。这项限制只适用于该 MCP 服务，其他工具和系统权限需要分别控制。

## 六个容易答错的问题

### Excel 返回 `done`，整本工作簿都查过了吗？

`Requests` 表查不到 `error_rate`，`Services` 表的第 1 行就有。两次搜索都返回 `done`。

```powershell
.\spanpaw.exe search examples/traffic.xlsx --contains error_rate --locations --compact
.\spanpaw.exe read examples/traffic.xlsx --view sheets --compact
.\spanpaw.exe search examples/traffic.xlsx --sheet Services --contains error_rate --locations --compact
```

`sheet` 会告诉你查的是哪张表。这里 `sheets_not_scanned: 1` 表示还有一张表没查。默认只查第一张可见的数据工作表。要回答整本工作簿的问题，先列出工作表，再对需要的表逐张搜索。把带 `--sheet` 的请求单独发给 Excel 文件。

### 第 2 行损坏，还能拿回第 3 行吗？

```powershell
$lines = @('{"id":1}', '{broken', '{"id":3}')
$lines | .\spanpaw.exe query - --as jsonl --rows 3 --compact
$lines | .\spanpaw.exe read - --as jsonl --lines 3 --compact
```

第一条命令按记录解析，遇到第 2 行时返回 `INVALID_DATA`，退出码为 3。第二条按物理行取回 `{"id":3}` 原文。它只证明第 3 行能读到，不能证明整份 JSONL 有效。这里用同一份输入分别送入两条命令。

### 日志里只有 5 次错误吗？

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

### PDF 没搜到工单号，能说不存在吗？

打开这份[三页合成扫描件](examples/scanned-tickets.pdf)。工单号 **73122** 明明在第 2 页，普通文本搜索却返回 `done` 和空数组。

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

**复验以上结果** · `python -B tools/check_examples.py .\spanpaw.exe` 默认验证文本层和其他核心行为。按需添加 `--tokens`（需要 tiktoken 和 o200k_base 词表）、`--jq jq`（需要 jq）或 `--ocr`（需要本地 OCR）。[逐项实测记录](examples/edge-cases-v0.7.1.json)包含检测结果，不含本机路径和原始游标。

**还可以直接做什么？** 一次检索最多 64 个文件。用 `read --full` 逐页读完整文本或二进制文件，按版本和起止位置核对。图片可先看缩略图，随包封面预览的图片字节减少约 94%。常驻 MCP 能复用解析结果，也能为敏感任务关闭文档缓存。

遇到短文本、已知的单个 JSON 值、递归搜源码或多表关联，`cat`、`jq`、`rg` 和 DuckDB 各有优势。SpanPaw 更适合需要**跨格式、精确位置、受控返回或原样交付**的任务。

## 实测对照

本页重新测量了 **v0.7.1 Windows x64**。读写和搜索都与标准工具交叉核对。每组只比较相同输入与目标，直接修改和完整暂存分开列出。

### 一次改 1,000 处，要付几次写入成本？

在一份 4,096,000 字节的文件里，1,000 处各改 14 字节。用一组 `--edits -`，**一次校验、一次提交**。提交只发布一个完整结果。若等长字节替换的内容本来就相同，带 `--if-version` 时会跳过暂存，回执为 `changed:false` 和 `committed:false`。

| 同一项任务 | 已有版本号 | 先查版本再提交 | 预览后按计划提交 | 标准工具完整暂存 |
| --- | ---: | ---: | ---: | ---: |
| 1 GiB 日志中间等长改 10 B | 1,372 | 1,377 | 4,095 | Python 1,552 |
| 1 GiB 日志追加一行 100 B | 1,456 | 1,461 | 2,831 | Python 1,524 |
| 一批覆盖 1,000 个独立位置 | 14.37 | 18.50 | 36.42 | Python 15.35 |
| 精确替换 1,000 个同名标记 | 17.25 | 21.10 | 33.09 | Python 16.65 |
| 125,000 条 JSON 中改最后一条的状态 | 106.50 | 110.75 | 184.50 | Python 224.66 · jq 826.79 |
| Excel 第 9,001 行改一格，另表保留公式 | 97.33 | 104.03 | 185.00 | openpyxl 430.18 |
| Word 第 1,801 段改一个标记 | 15.78 | 21.85 | 27.11 | python-docx 49.91 |
| ZIP 中改一个成员，另 16 个内容不变 | 20.20 | 26.16 | 43.75 | zipfile 135.03 |

**单位为毫秒，越小越快。** Windows x64，文件缓存已预热。SpanPaw 用常驻 MCP，含请求与 JSON 回复。Python 库已载入，jq 含进程启动。对照组刷新临时文件再替换。1 GiB 各 3 轮，其余各 11 轮，中位数，逐轮重置和验结果的时间另计。JSON 同时核对值和原始字节，SpanPaw 保留了其他位置的空格和 `1.2300` 的写法。Office 用独立阅读器检查单元格、公式、段落和指定样式。

**持续写日志选原生追加。** Win32 直接写入并刷新只用 3.02 ms，原位覆盖 10 B 用 3.52 ms。SpanPaw 改变内容时仍要暂存整份结果，备份还要再复制一次。需要审查时，`--dry-run` 和 `--if-plan` 会核对源内容和结果。对高频日志写入，原生接口避免整文件复制，但中断可能留下部分写入。

### 一张大图，第一次看和回头核对各要多久？

| 长边缩到 480 像素 | SpanPaw MCP | Windows WIC | Pillow |
| --- | ---: | ---: | ---: |
| 4,000 × 3,000 JPEG | 31.37 ms | **13.74 ms** | 27.14 ms |
| 1,920 × 1,080 PNG | **21.92 ms** | 37.81 ms | 32.49 ms |

第一次查看按关闭缓存的 21 轮中位数计。SpanPaw 和 WIC 含进程间往返，Pillow 在进程内。三者均返回 Base64，编码参数、文件大小和画质有差异。上述 JPEG 以完整解码后 Lanczos 缩放为参考，PSNR 分别为 43.31、39.24、40.46 dB。只查尺寸或追求最快首次 JPEG 预览，原生 WIC 更合适。

同一次 MCP 会话中，以 240 和 480 像素交替查看这张 JPEG，重新取 480 的 19 轮中位数为 **0.94 ms**。复用前仍核对源字节。Windows 只对符合条件的大幅基线 JPEG 做原生降采样，图片编辑和 OCR 保留完整解码路径。

[编辑原始数据](examples/edits-v0.7.1.json) · [预览、质量与缓存记录](examples/previews-v0.7.1.json) · [编辑脚本](tools/compare_edits.py) · [图片脚本](tools/compare_previews.py) · [复测步骤](docs/benchmarks.md)


**各组独立读数，数值越小越好。** 表格取值、工作集和输出长度是三种不同指标。对比时使用相同输入，独立核对交付结果。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/comparisons.mobile.zh-CN.svg">
  <img src="docs/assets/comparisons.zh-CN.svg" width="100%" alt="Excel 末行 30.78 对 345.31 毫秒，JSON 峰值工作集 10.89 对 61.65 MiB，分散差异 1,262 对 1,925 个 token，短日志全文 436 对 360 个 token。">
</picture>
</p>

- **查表和检索。** 取 Excel 末行时，CLI 用时约为 openpyxl 的 1/11。五文件搜索用常驻 MCP 为 2.20 毫秒，常驻 Python 为 10.04 毫秒，新启动 CLI 为 13.70 毫秒。
- **内存。** 10 万项 JSON 中查末项，峰值工作集为 10.89 MiB，`jq` 为 61.65 MiB。只看返回的值时，`jq` 输出更短。
- **上下文。** 保留 250 处分散改动的全部偏移与两侧字节，`diff --packed --compact` 比 `cmp -l` 少约 34% 的输出 token。读完 1,286 字节的短日志，`cat` 少用 76 个 token。

Windows x64，热文件缓存，时间与工作集为 31 轮中位数。CLI 含进程启动，openpyxl 在常驻 Python 中运行。差异输出按 31 轮中位数计，短日志按一次完整读取计。使用 `o200k_base` 计算包含换行的标准输出。[文档数据](examples/compare-documents-v0.7.1.json) · [CLI 数据](examples/cli-tasks-v0.7.1.json) · [全文数据](examples/full-read-v0.7.1.json)

### 常用文档任务的耗时

Windows x64，文件缓存已预热。每组 31 轮，逐轮核对同一答案。下表为各组中位数，单位是 **毫秒**。

| 任务 | SpanPaw CLI | 常驻 MCP | 对照工具 |
| --- | ---: | ---: | --- |
| 按默认范围定位 5 个文件中的 13 处 `web` | 13.70 | **2.20** | 常驻 Python 组合读取 10.04 |
| 25,000 行 Excel，取工作表第 25,001 行 | 30.78 | **19.57** | openpyxl 345.31，Python ZIP + XML 129.28 |
| 同表按服务统计 5xx | 53.98 | **39.78** | openpyxl 354.34 |
| 同表取第一条失败的网页请求 | 11.68 | **0.93** | openpyxl 2.40 |
| 160 页 PDF 中取第 90 页，核对 274 个词 | 13.38 | **2.49** | `pdftotext` 13.98，pypdf 14.64 |
| 搜全书，返回命中的 6 个页码 | 23.64 | **10.92** | `pdftotext` + Python 筛页 63.57 |
| 在 1,024 个 Word 段落中找 11 个匹配段 | 11.88 | **2.29** | .NET ZIP + XML 2.56，python-docx 79.74 |
| 取第 3 张幻灯片的 45 个词 | 11.38 | **0.81** | Python ZIP + XML 0.96 |
| 查一张 JPEG 宽高 | 11.28 | 0.55 | Windows WIC **0.10**，Pillow 0.18 |
| 一次查 40 张 JPEG 的宽高 | 16.34 | 4.60 | WIC 最多 8 线程 **2.64**，Pillow 3.02 |

**如何选。** 只取图片尺寸，系统接口占优。查大表后部或搜索整份 PDF，算上进程启动后 CLI 仍有收益。五文件搜索中，复用 MCP 比逐次启动 CLI 更划算。

CLI 和 `pdftotext` 每次启动新进程。MCP 含本地通信和 JSON 解析，**本表关闭文档解析缓存**。Python 库与系统接口在已启动的进程中调用。五文件对照组合了 ZIP/XML、pypdf、openpyxl 和逐行读取。PDF 按词序核对。文件内容、机器负载和工具参数都会影响耗时。

[31 轮耗时和 P95](examples/compare-documents-v0.7.1.json) · [6 份文件的全文成本](examples/full-read-v0.7.1.json) · [400 token 限额下的 119 对 CLI/MCP 回复](examples/bounded-400-v0.7.1.json)

**2 GiB 的文件也能核对原件。** 单文件末行定位在 11 轮中位耗时 295.40 毫秒，最高峰值工作集 9.13 MiB。文件到文件、标准输入到文件、文件到标准输出各完整传输一次，SHA-256 均相符。[大文件实测](examples/large-io-v0.7.1.jsonl)

<details>
<summary><strong>大日志与常驻 MCP 复用，查看开头命中、末尾命中和无匹配</strong></summary>

## 大日志要读多少，才能给出确定的回答？

在约 200 MiB 的单个日志中，用同一个字面量搜索，逐轮核对行号、偏移和内容。两边都启动新进程，各预热一次后交替测 31 轮。表中是 Windows x64 热文件缓存下的中位毫秒数。

| 交付结果 | SpanPaw | ripgrep 默认 | SpanPaw | ripgrep `--no-mmap` |
| --- | ---: | ---: | ---: | ---: |
| 开头 3 个匹配行 | 12.30 | **9.98** | 13.23 | **11.05** |
| 位于末尾的唯一命中 | **41.18** | 114.50 | **28.29** | 51.99 |
| 扫完整个文件确认无匹配 | **30.15** | 102.74 | **37.33** | 61.42 |
| 在变长多语言日志中找到末尾中文短语 | **51.24** | 162.09 | **50.74** | 83.43 |

两组对照独立计时。末尾命中时，SpanPaw 峰值工作集约 9.2 MiB。默认 `rg` 的文件映射也计入工作集，`--no-mmap` 下约 6.4 MiB。目录递归、正则匹配和冷盘读取不在本次测试范围。

[逐轮对照](examples/cli-search-v0.7.1.jsonl) · [大文件记录](examples/large-io-v0.7.1.jsonl) · [生成和复测](docs/agent-use.md)

## 🗂️ 同一份材料，第二次还要重新解析吗？

在同一个 MCP 会话中，SpanPaw 会重新打开并核对文件。符合条件的文档可以复用解析结果。31 轮重复访问相同输入的中位数如下，**不含首次解析**。

| 再次请求 | 毫秒 |
| --- | ---: |
| 在 5 种文件中找 `web` | 1.05 |
| 取 Excel 的最后一行 | 0.40 |
| 取 PDF 第 90 页 | 0.37 |
| 查 Word 中的 11 个匹配段 | 0.35 |

内存最多缓存 8 项，合计最多 4 MiB 源字节和估算 8 MiB 解析结果。只有源字节完全一致才复用。退出即清空。敏感任务可在启动 MCP 前设置 `SPANPAW_NO_CACHE=1` 关闭解析缓存。

日志和表格的定位索引独立于文档缓存。索引只保存位置。文件至少 1 MiB 时可用，最多保留 8 份索引，坐标合计最多 256 KiB，退出服务即清空。首次搜索仍需扫描。单次 CLI 调用、标准流、游标续读，以及指定 `--max-scan-bytes` 的读取都不使用这个索引。

</details>

<details>
<summary><strong>逐项查看 jq、rg、DuckDB、Python、cmp 和 fc 的参数、内存和耗时</strong></summary>

## 📊 用同一份文件，交付同一个答案

**每格按「SpanPaw / 对照工具」排列。** 两边都要交出任务要求的结果。每次命令结束后，脚本独立核验选中的字段、排名、片段或每一个变动字节。导出 CSV 还要逐字节比对保存的文件。

| 任务 | 对照工具 | 参数 token | 输出 token | 峰值 MiB | 毫秒 |
| --- | --- | ---: | ---: | ---: | ---: |
| 小配置取功能列表 | `jq` | 21 / 15 | 50 / 4 | 8.21 / 6.14 | 13.90 / 10.51 |
| 10 万项 JSON，查第 732 项 | `jq` | 28 / 25 | 57 / 9 | 10.89 / 61.66 | 23.88 / 132.47 |
| 10 万项 JSON，查第 732 项 | Python | 28 / 83 | 57 / 10 | 10.89 / 42.59 | 23.88 / 96.97 |
| 10 万项 JSON，查末项 | `jq` | 29 / 26 | 57 / 8 | 10.89 / 61.65 | 47.09 / 201.62 |
| 10 万项 JSON，查末项 | Python | 29 / 84 | 57 / 9 | 10.89 / 42.60 | 47.09 / 107.03 |
| 10 万条 CSV 含跨行字段，查末条 | DuckDB | 26 / 51 | 58 / 14 | 8.32 / 44.93 | 24.82 / 95.05 |
| 12,000 条请求，5xx 前两名 | `jq` | 38 / 66 | 76 / 20 | 8.34 / 6.17 | 30.58 / 56.08 |
| 长行中的片段和行号 | `rg -no` | 22 / 21 | 82 / 15 | 8.25 / 6.78 | 13.63 / 21.83 |
| 连续改动 250 字节 | `cmp -l` | 15 / 12 | 562 / 1,889 | 8.14 / 9.36 | 13.02 / 86.76 |
| 连续改动 250 字节 | `fc /b` | 15 / 12 | 562 / 2,514 | 8.14 / 4.36 | 13.02 / 10.71 |
| 分散改动 250 字节 | `cmp -l` | 18 / 12 | 1,262 / 1,925 | 8.15 / 9.36 | 9.16 / 48.95 |
| 分散改动 250 字节 | `fc /b` | 18 / 12 | 1,262 / 2,566 | 8.15 / 4.36 | 9.16 / 6.77 |
| 保存 11 行原文并报两个字段 | Python | 30 / 157 | 112 / 13 | 8.36 / 11.88 | 16.00 / 48.63 |

**看一个需要写文件的例子。** 保存 `jobs.csv` 中唯一失败的整条记录，同时报告任务名和错误码。SpanPaw 的参数与输出合计 **142** 个 token，内联 Python 脚本是 **170** 个。两边各启动一次，保存的 380 字节完全一致。Python 只打印两个字段，SpanPaw 还报告匹配数、来源版本和提交状态。若已有能复用的脚本，就不必每次传入这 157 个参数 token。

**复测条件。** Windows x64，SpanPaw 0.7.1、jq 1.8.1、ripgrep 15.2.0、Python 3.12.14、DuckDB CLI 2.0.1、Git for Windows 附带的 GNU cmp 3.12 和系统 `fc.exe`。每条命令预热一次，再随机交错跑 31 轮。上表列出中位数。耗时从新进程启动算到收完输出，内存为该进程的峰值工作集。计时不含造数据、验答案和分词。文件缓存已预热，常驻服务、复杂 SQL 和冷启动磁盘读取需要另测。

- 参数用去除本机路径的紧凑 JSON 数组计数。输出按完整 stdout 计数，含换行。两者均用 tiktoken 0.14.0 的 `o200k_base`，不含提示词、平台封装、模型调用和网络开销。
- JSON 是 100,000 项的数组。CSV 中有 1,000 个字段含引号内换行。排名用 `jq reduce inputs` 流式计数，日志用 `rg -no` 只取相同片段和行号。
- 两份二进制文件各 65,700 字节。连续组修改 `[65400,65650)`，分散组从偏移 131 开始，每隔 262 字节修改一处。分散组用 `diff --packed --compact`。验证程序逐一核对 250 个偏移和两侧的原始值。

[输入摘要、完整命令参数、每轮数据和 P95](examples/cli-tasks-v0.7.1.json) · [生成器和结果校验](tools/compare_tasks.py)

</details>

## 可以处理哪些文件？

| 文件 | 可以直接做什么 | 需要注意 |
| --- | --- | --- |
| PDF | `--pages 2-4` 取文字层，`search --locations` 找页码。扫描件可用 `read --ocr`。 | 空白文字层可能是图片。阅读顺序与排版可能不同。 |
| Word `.docx` | 按段取主文档、表格单元格的文字。 | 不读页眉、脚注、批注或文本框。 |
| Excel `.xlsx` | `--view sheets` 列工作表，`--cells A22:D22` 读单元格，`query` 过滤、选列、分组。 | 默认第一张可见的数据工作表。字段名需在第 1 行且唯一。只取公式缓存值，日期可能显示为序列号。 |
| PowerPoint `.pptx` | `--slides 2-3` 按放映顺序取幻灯片正文和表格，搜索返回页序号。 | 隐藏页带标记，不还原图表、版式或演讲者备注。 |
| ZIP、JAR、WHL、EPUB | `read` 列成员，`search` 查名称，`--member` 选择一项后再读或查。 | 只读单层普通成员，支持存储和 Deflate。EPUB 只查看容器。 |
| `.gz` | 直接查 `.jsonl.gz`、`.csv.gz` 或压缩日志。 | 成员位置按解压后的数据计算。无成员选择的 `--full` 读取原压缩文件。 |
| JPG、PNG、GIF、WebP、BMP | `inspect` 看宽高，`--max-edge` 给视觉模型预览，`--view image` 传原图。 | 静态预览不保留动画。原图可能带位置等元数据。 |
| CSV、TSV、分号或竖线分隔表格 | 筛行、分组、无表头定位、复制跨行记录。 | 用记录号定位，带引号的换行不拆行。 |
| JSON、JSONL、NDJSON | JSON Pointer 取嵌套值，搜索数组、选字段、计数。 | 单份 JSON 以 32 MiB 为限。连续记录优先用 JSONL。 |
| Jupyter、GeoJSON、HAR | 按 JSON 选择代码单元、要素属性或请求。 | 只读数据，笔记本代码不会执行。 |
| 日志、源码、Markdown、TOML、YAML、JSONC | 按行搜索、上下文、倒序读取、对比和原样复制。 | 不解析这些语言的语法。除 Unicode 外，可显式指定 GBK、GB18030 或 Windows-1252。 |
| 旧版 DOC、XLS、PPT、SQLite、Parquet、其他二进制 | 读字节范围、对比、完整读取、复制。 | 内部结构仍要交给专用工具。 |

`read --full` 用于原始文件，二进制用 Base64。要读完整正文，省略页码或段落范围，按 `next` 续读到 `done`。PDF 页的 `no_text:true` 代表没提取到文字，搜不到时先看 `pages_without_text`。Word 返回 `math_omissions` 时，请按提示的段号核对原公式。

## 读完文件，还是只取答案？

| 我需要 | 建议用法 | 如何检查 |
| --- | --- | --- |
| 一份文件的全部原始内容 | `read 文件 --full --compact` | 从 `start=0` 读到 `end=size_bytes`。每页版本相同，前一页终点等于下一页起点。 |
| Word 或 PDF 的整篇正文 | `read 文件`，省略页码与段落范围 | 遇到 `more` 继续翻页。留意 `no_text` 和提取范围。 |
| 保存同样的文件给下游 | `write 新文件 --from 原文件` | 核对 `committed` 和 `bytes_written`。对话只收到回执。 |
| 回答一个具体问题 | `search --locations`、`query --select` 或 `--count-by` | 先看 `state`，计数核对 `exact`。第一条命中不能证明唯一。 |

**小预算有代价。** 1,286 字节的 `traffic.jsonl` 默认一页读完，完整 CLI 输出 436 个 token。每次限 400 个后分成两页，共用 505 个。每翻一页都会重复版本、偏移和游标等信息。只要少数字段时先筛选，明确有单次上限时再加 `--max-tokens`。[全文记录](examples/full-read-v0.7.1.json) · [400 token 复测](examples/bounded-400-v0.7.1.json)

<details>
<summary><strong>用 512 字节的小页还原一份文件，并逐字节比对</strong></summary>

下面用 Python 3 在仓库或 Windows 便携包根目录运行，示例应打印 1286。正常读取不需要把每页限制到 512 字节。二进制分页需逐页解码，文本分页则按顺序拼接 text。

```python
import base64, json, os, subprocess
from pathlib import Path

exe = "./spanpaw.exe" if os.name == "nt" else "./target/release/spanpaw"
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

</details>

### 日志里哪个服务的 5xx 最多？

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/traffic.mobile.zh-CN.svg">
  <img src="docs/assets/traffic.zh-CN.svg" width="100%" alt="12,000 条合成请求中有 3,000 条 5xx。api 有 1,500 条，worker 有 1,000 条，其余共 500 条。九次输出的中位数为 75 个 token。">
</picture>
</p>

下方命令可直接跑在随包的 **24 条小样本**上。`api` 命中 3 次，`worker` 命中 2 次，`other=1`。`--limit 2` 只限制显示的组数，全部 6 次错误都计入总数。

```powershell
.\spanpaw.exe query examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' `
  --count-by service --limit 2 `
  --compact
```

把同一分布放大到 12,000 条请求，原文是 **191,000 个 token**。本地分组后，SpanPaw 只返回 **75 个**，含统计范围和文件版本。会写 `jq reduce` 时，返回同一排名只需 **20 个**。[九轮实测](examples/workflow-v0.7.1.json)与下面的 31 轮独立对照用不同文件，版本标识会让计数略有波动。

### 哪些任务真正省 token？

| 要交付的结果 | SpanPaw 输出 | 对照工具输出 |
| --- | ---: | --- |
| 配置中启用的功能 | 50 | `jq` **4** |
| 12,000 条请求中 5xx 最多的两项服务 | 76 | `jq reduce` **20** |
| 200,059 字节长行中的行号和命中前后各 16 个字符 | 82 | `rg -no` **15** |
| 连续改动的 250 个字节及两侧的值 | **562** | `cmp -l` 1,889 · `fc /b` 2,514 |
| 每隔 262 字节改一处，共 250 处，保留两侧的值 | **1,262** | `cmp -l` 1,925 · `fc /b` 2,566 |

**只取单值或短片段，`jq` 和 `rg` 更短。** 需要下一步定位、查完剩余部分或保存原文时，SpanPaw 提供版本、位置和状态。`diff --packed --compact` 把分散改动的位置和两侧字节分开编码，本例输出比 `cmp -l` 少约 34%。两边都可以还原每一个变化。

<sub>同机每条 CLI 随机交错跑 31 轮，取完整标准输出的 token 中位数，含末尾换行，使用 o200k_base。每次独立核对答案。下方还有参数、内存和时间的对照。[完整记录](examples/cli-tasks-v0.7.1.json)</sub>

<details>
<summary><strong>按条件翻页、保存书签、在一条记录中间断开后续读</strong></summary>

## 📸 摄影展还有哪些事没做？

> 清单里只看没做完的事。先给我两条，等我说「继续」再往下翻。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/gallery.mobile.zh-CN.svg">
  <img src="docs/assets/gallery.zh-CN.svg" width="100%" alt="摄影展有五项任务。筛选后，第一页是冲印照片和写展签，第二页是发邀请函。数字对应清单中的原始位置。">
</picture>
</p>

`gallery.jsonl` 里有五项任务。第一页返回第 2、4 项和 `state=more`。把 `next` 的值作为 `--cursor` 传回，第二页就从上次停下的地方继续，返回第 5 项和 `state=done`。下面的脚本连续演示这两次读取。若旧版 PowerShell 显示中文乱码，先运行 `[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)`。

```powershell
$file = 'examples/gallery.jsonl'
$pick = @(
  'query', $file, '--limit', '2'
  '--where', 'done = false'
  '--select', 'zh'
  '--max-bytes', '512'
  '--max-tokens', '160'
)
$p = .\spanpaw.exe @pick |
  ConvertFrom-Json
$p.items.value.zh

if ($p.state -eq 'more') {
  $p = .\spanpaw.exe @pick `
    --cursor $p.next |
    ConvertFrom-Json
  $p.items.value.zh
}
```

按条目读取时，默认每页最多 50 项、8,192 字节。这里把条数调到 2，整条 JSON 响应连同末尾换行最多 **512 字节**，同时不超过 **160 个 token**。计数采用 `o200k_base`，其他分词器的结果可能不同。MCP 消息外层会另占上下文。

**隔一会儿再看也行。** `--save-next` 只在还有下一页时创建本地书签。书签会保存资源路径、筛选条件、预算和游标。请保管好可能含敏感信息的筛选条件，只打开受信任的书签，并使用原来的读取根目录。

```powershell
.\spanpaw.exe query examples/gallery.jsonl `
  --where 'done === false' --select zh `
  --limit 2 --compact --save-next gallery.spanpaw
.\spanpaw.exe next gallery.spanpaw
```

### 怎样给一次回复设上限？

批量 `inspect`、`read` 或 `search` 允许 1–64 个路径，默认合用 32 KiB。普通列表每页默认 8 KiB，另有条数限制。`--full` 默认 32 KiB，`--view image` 默认 4 MiB。每次续读都要再传游标和状态，分页过细可能增加总 token。只要两个字段时用 `--select`，需要模型读完原文时用 `read --full`，留本地副本用 `write --from`。调用方明确限制单次回复时，再按限制设置 `--max-tokens`。

### 一条记录就超过一页呢？

再读一次随包 jobs.csv 里的失败记录，这次要完整日志。原始 CSV 记录占 380 字节。加上字段名、转义符和位置，序列化成一项 JSON 后占 471 字节。整份响应还需要给版本、状态等信息留空间。

```powershell
.\spanpaw.exe read examples/jobs.csv `
  --rows 2 --offsets `
  --max-bytes 512
```

跟上面一样用 `next` 续读。每页将 `fragment.data_b64` 解码，按 `fragment.offset` 拼接字节。等到 `last` 为真，再统一按 UTF-8 解码并解析 JSON。实测拼回的内容与一次读完完全一致。

`--compact` 可以省略操作名、路径和视图等重复字段。文本分片改用 `fragment.text`，按顺序拼好后再解析一次 JSON。`fragment.offset` 按 UTF-8 字节计数。需要存原文时，`fragment.at` 仍然指向 CSV 的 `[46, 426)`，也可以直接按记录号复制。

```powershell
.\spanpaw.exe write job.csv --from examples/jobs.csv `
  --rows 2 --include-header
```

</details>

## 查完了吗？结果还能用吗？

空数组有两种含义。检查了整个范围，或只检查了其中一段。下例的日志共 6 行，错误出现在第 4 行。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="examples/brand/spanpaw-mobile.svg">
  <img src="examples/brand/spanpaw-match.svg" width="100%" alt="build.log 第 4 行的错误指向 src/report.rs:27，原文字节范围是 [74, 140)。">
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

v0.7.1 支持有条件的追加、替换和局部编辑，可按位置修改 Office 文档和 PDF 文字、变换静态图片，以及编辑单个 ZIP 成员或 gzip 内容。MCP 不接受标准流 `-`。暂不支持远程地址。结构化解析时，PDF、Office 文件、图片、JSON 文档和归档输入各上限 32 MiB。Office 单个 XML 部件 32 MiB，XLSX/PPTX 请求累计 XML 64 MiB。ZIP 最多 32,768 项，展开的单个成员限 32 MiB。单行、记录、页、段落或单元格最多 8 MiB。读取超长原文可用 `read --full`。

<details>
<summary><strong>倒序找最新错误，返回前后各一行</strong></summary>

先找最新一次报错。`--reverse` 从文件尾开始，`--first` 只选最新一条命中。`--snippet 20` 只保留第一个命中词及左右各最多 20 个 Unicode 字符。

```powershell
.\spanpaw.exe search examples/build.log `
  --contains ERROR --reverse --first `
  --context 1 --snippet 20 `
  --compact
```

结果里的 `from_end=3` 表示倒数第三行。`hit` 指向 `ERROR` 的 `[74, 79)`，`at` 指向整行的 `[74, 140)`。`truncated=true` 表示只展示了片段，`first=true` 表示只找一条。另加 `--context 1` 后，回复还包括报错前的告警和后一行的诊断文件名。`context.start:end` 指向三行原文 `[44, 168)`，按时间正序排列。

</details>

<details>
<summary><strong>源文件变化、版本冲突和旧游标</strong></summary>

## 🧾 查完以后，文件被改了怎么办？

在自带的报告里，`rg_last_buffered` 是第 6 条，占 `[3394, 4083)`。直接按名称保存，九次实测的回执为 **138–144 个 token**。原文包含所有 60 个测量值，文件逐字节一致。

```powershell
.\spanpaw.exe write case.jsonl `
  --from examples/tool-comparison-v0.1.3.jsonl `
  --where 'case = rg_last_buffered' `
  --report-fields case,tool_median_ms,tool_p95_ms
```

如果已经审核过某一版，保存时加上 `--if-source-version`。我们在临时副本开头插入一条新记录。旧游标得到 `STALE_CURSOR`，按旧版本复制得到 `VERSION_CONFLICT`，没有生成错误副本。重新按名称查找，`jq` 和 SpanPaw 都找到了**第 7 条**。

**什么时候直接用现有工具？** 取一个已知 JSON 字段可以用 `jq`，递归搜代码用 `rg`，多表关联用 DuckDB。需要控制回复大小、核对扫描范围或将完整原文交给本地程序时，优先试试 SpanPaw。

</details>

## 还有哪些任务可以直接做？

下面每个例子都可以在本页展开。示例使用随包文件，写入命令会新建本地文件。

<details>
<summary><strong>表格与 Notebook · 识别字段、无表头读取、跳过输出、组合筛选</strong></summary>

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

### 先看字段和类型

`inspect --fields` 会列出名称和类型。JSONL 默认查看前 32 条，`--sample-rows` 可改为 1 到 1,000。`coverage=sample` 表示只看了部分记录。键名本身也可能含敏感信息。`truncated=true` 时检查 `truncation_reasons`，`budget` 表示回复空间有限，`array_limit` 表示每个数组只查看前三项。已知路径时仍可直接查询。

```powershell
.\spanpaw.exe inspect examples/traffic.jsonl --fields
.\spanpaw.exe query examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' --count
```

`--count` 只返回匹配总数和状态，`--locations` 只返回位置。`--count-by` 按标量值计数，同频时先出现的排在前面。`missing` 对应缺少该字段的记录，`other` 对应有值但未展示的记录。最多 4,096 种值，每个值编码成 JSON 后最多 1,024 字节。`exact=false` 时，计数是下界，排名仍可能变化。

先用 `inspect` 看类型、大小、编码和可用的读取方式，再用 `sample` 从开头取两条。`traces.jsonl` 是一个 153 字节的 UTF-8 文件，前两条任务编号是 `001` 和 `002`。

```powershell
.\spanpaw.exe inspect `
  examples/traces.jsonl
.\spanpaw.exe sample `
  examples/traces.jsonl `
  --limit 2
```

同一个 `read`，换个位置参数就能换一种读法。用 `--as` 可以手动指定格式。

| 要找的内容 | 如何定位 |
| --- | --- |
| 目录里的文件 | `entries` 按名称排序，`--limit 3` 取前三个直接子项 |
| 文件开头的 8 个字节 | `--bytes 0:8` 从 0 开始，不含终点 |
| 错误前后各一行 | `--lines 3-5` 包含首尾，行号从 1 开始 |
| 第 2 条完整数据 | `--rows 2` 默认跳过 CSV 或 TSV 表头，保留引号内的换行 |
| JSON 里带斜杠的键 | `--path /paths/reports~1daily` 读取 `reports/daily` 的值 `artifacts` |

### 两个条件同时满足的是哪一项？

> 只看 `ap` 区域，把 P95 至少为 200 毫秒的服务名和耗时给我。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/filters.mobile.svg">
  <img src="docs/assets/filters.svg" width="100%" alt="四条记录里，ingest 达到 250 毫秒但属于 eu，preview 在 ap 但只有 92 毫秒。只有第 3 条 index, compact 同时满足两个条件，P95 为 380 毫秒。">
</picture>
</p>

```powershell
.\spanpaw.exe query `
  examples/metrics.csv `
  --where 'region = ap' `
  --where 'p95_ms >= 200' `
  --select name,p95_ms --offsets
```

`index, compact` 中的逗号属于名字。两个 `--where` 同时生效，`>=` 按十进制数值比较，`=` 按文本比较，所以编号 `001` 和 `1` 可以区分。筛选后用 `--select` 决定返回哪些字段。

**字段里有点号怎么办？** 默认把 `http.status` 当作完整键名。使用 `--pointers` 后，`/http/status` 才指向嵌套字段。JSON 的 `===` 和 `!==` 按类型比较，`ok === false` 只匹配布尔值。完整扫描了非空范围仍找不到筛选字段时，返回 `FIELD_NOT_FOUND`。字段存在、只是没有值符合条件时，返回空结果。

```powershell
.\spanpaw.exe query examples/traces.jsonl `
  --where 'ok === false' --select id,service
.\spanpaw.exe write errors.jsonl `
  --from examples/traffic.jsonl --pointers `
  --where '/http/status >= 500' --expect-matches 6
```

第二条命令按源文件顺序保存 6 条原始记录，跳过中间的成功请求。如果只知道至少有一条，用 `--all-matches`。也可以用 `--contains` 按物理行摘录，或用 `--include-header` 把 CSV、TSV 的原始表头一并保存。

</details>

<details>
<summary><strong>配置和差异 · 逐行比较、用 JSON Pointer 取值、保存原对象</strong></summary>

## 🧩 这次部署改了什么？

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/changes.mobile.svg">
  <img src="docs/assets/changes.svg" width="100%" alt="第 1 行 workers 从 2 变为 4，第 2 行 format=json 不变，第 3 行新增 retry=1。">
</picture>
</p>

```powershell
.\spanpaw.exe diff `
  examples/old.conf `
  examples/new.conf --view lines
```

共 **两处变化**。第 1 行的 `workers` 从 `2` 变成 `4`，第 3 行多了 `retry=1`。`format=json` 没变，结果里就没有这一行。`diff` 按位置配对，在文件中间插入一行会影响后面的比较。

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

</details>

<details>
<summary><strong>图片和扫描件 · 预览、按页 OCR、移除预览元数据</strong></summary>

## 🖼️ 图片先看预览，扫描件按页识别

只授权 `examples` 时，在 MCP 的 `io_read` 中传入 `{"resource":"brand/spanpaw-cover.png","max_edge":480}`，视觉客户端收到一张 **480 × 160** 的图片。原图是 **2172 × 724**，这次从 **1,987,922** 字节缩到 **116,455** 字节，减少约 **94%**。这是传输前的图片字节数。模型如何计费、消耗多少视觉 token，取决于客户端和模型。

`--max-edge` 上限为 1–8192 像素，预览会校正方向、移除元数据，必要时缩得更小。请检查实际宽高。需要原图时使用 `--view image`，注意其中可能保留敏感信息。CLI 返回 Base64，避免把整段编码复制给语言模型。

```powershell
.\spanpaw.exe inspect examples/brand/spanpaw-cover.png
.\spanpaw.exe read examples/brand/spanpaw-cover.png --max-edge 480 |
  ConvertFrom-Json | Select-Object width,height,image_bytes
```

扫描 PDF 用 `spanpaw read examples/scanned-tickets.pdf --ocr --pages 1-2`，图片用 `spanpaw read receipt.jpg --ocr`。Windows 默认调用已安装的系统 OCR，可用 `SPANPAW_OCR_LANG=zh-Hans-CN` 指定已安装的语言。在其他系统或希望使用 Tesseract 时，将 `SPANPAW_TESSERACT` 指向可信的本地可执行文件绝对路径。识别 PDF 还要配置 `SPANPAW_PDFTOPPM`。外部引擎和语言包需自行安装。单次最多识别 8 页，按游标续读。数字、姓名和低清内容请核对原图。[本版图片预览实测](examples/previews-v0.7.1.json) · [扫描件历史样例 v0.6.0](examples/vision-v0.6.0.json)

</details>

<details>
<summary><strong>目录与二进制 · 查找封面、复制、校验大小与文件头</strong></summary>

## 📂 试试这张封面

> 找到本页顶部的 PNG，另存一份。只告诉我是否成功，不要把图片编码贴到对话里。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/copy.mobile.svg">
  <img src="docs/assets/copy.svg" width="100%" alt="目录前三项依次为 spanpaw-cover.png、spanpaw-kit.svg 和 spanpaw-match.svg。回执确认已将 1,987,922 字节写入 cover-copy.png。">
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

**写入回执**里能看到 `committed: true` 和 `bytes_written: 1987922`。要独立核对两个文件是否一致，可以在同一窗口比较 SHA-256，结果应为 `True`。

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

</details>

<details>
<summary><strong>Windows 报告 · 在 UTF-16 原文件里定位 298 个字节</strong></summary>

## 🌐 PowerShell 写出的 UTF-16 报告能直接查吗？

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

</details>

<details>
<summary><strong>标准流 · 输入未关闭时返回首个匹配，原文与回执分流</strong></summary>

## 🧵 上游还在跑，先拿到第一条失败记录

把 JSONL 传给 `query -`。使用 `--first` 时，只要收到一条带结束换行的完整匹配记录，就可以返回。实测只发送下例中的前两条，保持输入端打开，就收到了 `002`。

```powershell
@'
{"id":"001","ok":true}
{"id":"002","ok":false}
{"id":"003","ok":true}
'@ | .\spanpaw.exe query - `
  --as jsonl --select id `
  --where 'ok = false' --first
```

第 2 条命中，编号 `002` 的前导零也保留下来。

```json
{
  "at": {"row": 2},
  "value": {"id": "002"}
}
```

本次命中带有 `first: true` 和 `state=done`，后面仍可能有匹配项。想逐条翻阅文件，用 `--limit 1`。想确认只有一条，做完整查询并核对数量。标准输入不能回退，需要复查时先存成文件。

**没选中的字段也会检查吗？** 另一次测试中，我们在第 2 条未选中的字段里放了一个错误数组 `[1,]`。完整查询即使筛掉了这一条，也会报告第 2 条 `INVALID_DATA`。使用 `--first` 提前返回时，则可能读不到后面的错误。

### 原文给下游，回执给调用方

`write -` 把原始字节送到标准输出。追加 `--receipt` 可以把 JSON 回执单独送到标准错误。下面的命令让下游只收到第 4 行的 66 字节，包含原始换行。

```powershell
.\spanpaw.exe write - `
  --from examples/build.log `
  --lines 4-4
```

</details>

## 接入 MCP

**先选一个允许读取的目录。** 桌面包默认只读。用命令行接入时，以下命令会检查路径并打印配置。只需将生成的 `spanpaw` 条目合并到对应的客户端配置里，保留已有服务。移动程序或目录后重新生成即可。

```powershell
.\spanpaw.exe mcp --root examples --print-config --client codex
.\spanpaw.exe mcp --root examples --print-config --client vscode
.\spanpaw.exe mcp --root examples --print-config --client claude
```

[Codex 的 TOML 配置](https://developers.openai.com/codex/config-reference)使用 `mcp_servers`，[VS Code](https://code.visualstudio.com/docs/agents/reference/mcp-configuration) 使用 `servers`，[Claude](https://code.claude.com/docs/en/mcp) 使用 `mcpServers`。省略 `--client` 时输出 `mcpServers`。已在独立的 Codex 环境验证配置可加载，另外两种格式已校验生成的 JSON 结构。两个版本的 Python MCP 客户端分别验证了直接发现和初始化握手。

**只接入需要的工具。** 默认提供五个只读工具。给 `mcp` 加 `--tools inspect,query` 可以只开放字段发现与查询。公开版只开放 `query` 时，实测 `tools/list` 响应从 **2,453** 降至 **601** 个 token。未开放的工具也无法被调用。

| CLI 命令与用途 | MCP 工具 |
| --- | --- |
| `inspect` 查看类型、大小和版本 | `io_inspect` |
| `read` 读全文、文档、图片、目录或片段，`sample` 抽样 | `io_read` |
| `search` 查找一段原文 | `io_search` |
| `query` 筛选或统计 XLSX、CSV、TSV、JSONL、JSON 对象数组 | `io_query` |
| `diff` 按行或字节比较 | `io_diff` |
| `write` 新建文件或目录，复制原文 | `io_write`（需开启） |

**先用只读样例。** 选择包含演示文件的目录后，试着把这句话交给智能体。

> 只查 traffic.jsonl.gz，统计每个服务的 5xx 次数。告诉我总数和前两名，别贴日志。

预期为 6 次，api 3 次，worker 2 次。其余 1 次计入 other。工具输出可能由客户端发送给模型。请按任务缩小授权目录，避免分享不需要的内容。

**如何让 Agent 知道何时使用？** 随包的 [query-local-files 技能](skills/query-local-files/SKILL.md) 写明了触发场景、分页和失败处理。可以按 [Codex 项目技能说明](https://developers.openai.com/codex/skills) 将该技能目录放进目标项目的 `.agents/skills/`。便携包已附带项目内副本。在信任的解压目录中打开 Codex 后，技能可被发现，无需全局安装。请配置 MCP 或提供可信的 `spanpaw` 命令。用 `python -B tools/check_codex.py .` 可在临时项目中验证发现过程，需要 Python 3.11+ 和本机 Codex CLI。加上 `--exercise` 可在解压的便携包内调用全部五个只读工具，核对 Excel、PPT、ZIP、图片、五文件检索和字节差异。

手动安装或升级时，请将 `skills/query-local-files/` **整个目录**复制到项目的 `.agents/skills/` 下，保留 `agents/` 和 `references/`。只更新程序不会更新已复制的技能。入口按需加载[读取与取证](skills/query-local-files/references/reading.md)和[修改与恢复](skills/query-local-files/references/writing.md)。技能本身不授予写权限。

**v0.7.1 便携包的编辑检查。** 在解压目录执行 `python -B tools/check_codex.py . --exercise-edits`。本机 Codex CLI 会在临时项目中创建日志副本，预览并修改第 21 条记录，核对越界、计划不符和旧版本三种拒绝结果，最后恢复 1,286 字节的原文。脚本也会在独立样例中核对 Word、Excel、PPT、PDF、静态图片和压缩内容。测试只给临时输出目录授权，不改日常客户端配置，也不调用模型。

只需检查与编辑时，给 `--write-root out --allow-edit` 加上 `--tools inspect,edit`。实测 MCP `tools/list` 整条回复从 4,080 降到 1,218 个 token。这里计算的是工具列表，使用 `o200k_base`、协议 `2026-07-28` 和请求 ID `1`，不包含文件内容。

<details>
<summary><strong>实际工具调用与 structuredContent 的开销</strong></summary>

### 智能体实际发送了什么？

找出耗时至少 200 毫秒的第一条记录。下面是 MCP 的 `tools/call` 参数，字段名、比较符和数值可以分别传入。

```json
{
  "name": "io_query",
  "arguments": {
    "resource": "traces.jsonl",
    "where": [{
      "field": "ms",
      "op": ">=",
      "value": 200
    }],
    "select": ["id", "service"],
    "first": true,
    "offsets": true,
    "max_bytes": 512
  }
}
```

返回的是第 2 条，服务名 `index`，编号 `002`，原文范围 `[51, 102)`。客户端可以直接读取 `structuredContent`。兼容文本块里也有相同的 JSON，计算上下文占用时要另算 MCP 外层消息和重复文本。

客户端只读 `structuredContent` 时可以显式启用 `--structured-only`。它省去兼容文本，原图仍在 `content` 的图像块中。默认配置保留[兼容文本](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)。在 `jobs.csv` 的两字段查询里，[九次完整 MCP 响应](examples/workflow-v0.7.1.json)的中位数为 **195** 个 token，单独返回结构化结果时为 **106** 个。`--max-tokens` 约束内部 JSON，实际模型上下文还取决于客户端。

</details>

<details>
<summary><strong>只授权 out 目录新建，验证中断和重复写入</strong></summary>

### 只让智能体写进 `out`

在包含 `examples` 的目录运行一次下面的命令。如果 `examples/out` 已经存在，可以跳过。

```powershell
.\spanpaw.exe write examples/out `
  --kind directory
```

在同一目录重新生成配置，更新 `spanpaw` 条目后重启服务。所有工具路径都相对于 `examples`。只有 `out` 及其子目录允许新建文件或目录。

```powershell
.\spanpaw.exe mcp --root examples --write-root out --print-config
```

> 找出 `jobs.csv` 里唯一失败的任务。给我任务名和错误码，把整条原始记录保存到 `out/failed.txt`。如果命中数不对就停下。

```json
{
  "name": "io_write",
  "arguments": {
    "resource": "out/failed.txt",
    "from": "jobs.csv",
    "where": ["status = failed"],
    "report_fields": ["job", "code"]
  }
}
```

`report_fields` 只限制回执中的业务字段。文件会包含整条原始记录，请先确认目标位置适合接收所有字段。

在空的 `out` 目录里，第一次保存成功。同名再写会得到 `EXISTS`。如果把目标改成根目录的 `blocked.txt`，则会得到 `ACCESS_DENIED`。

### 传到一半中断，会留下半份文件吗？

用 `--from` 复制来源，用 `--text` 新建短文本，或用 `--base64` 写入二进制内容。创建本地文件时，SpanPaw 在目标目录暂存数据，校验通过且目标名空闲后才生成最终文件。

标准输入写文件默认最多接收 64 MiB。我们设置 **`--expect-bytes 16` 却只传入 3 字节**，得到 `INVALID_DATA`。再设置 **`--max-input-bytes 2` 并输入 6 字节**，得到 `INPUT_LIMIT`。两次回执都是 `committed: false`，目标目录里都没有留下文件。

</details>

<details>
<summary><strong>从源码复验功能测试、基准和 token 数据</strong></summary>

## 🛠️ 从源码验证

安装 Rust 工具链后，在仓库根目录运行以下命令。

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets `
  --locked -- -D warnings
cargo test --release --locked
```

复验跨文件案例和 Office 速度，先运行下面两条命令。第一条去掉 `--tokens --jq jq` 后只需 Python 3.10+ 标准库。第二条需要 python-docx、pypdf、Pillow、reportlab、openpyxl 和 Poppler 的 pdftotext。非 Windows 系统省略 `--windows`。

```powershell
python -B tools/check_multiformat.py .\spanpaw.exe --tokens --jq jq
python -B tools/compare_documents.py .\spanpaw.exe --office --windows `
  --pdftotext pdftotext --rounds 31 --temp-dir $env:TEMP
```

复验首页的 token 数、命中位置、原文副本和 MCP 报文时，需要 Python 3.10+、tiktoken、ripgrep 和 jq。下面的命令会在临时目录中生成测试副本，并把两个大样本留在新建的 `demo-inputs` 中。省略 `--fixtures demo-inputs` 即可只做验证。

```powershell
python -B tools/check_agent_workflows.py .\spanpaw.exe `
  --rg rg --jq jq --tokens --rounds 9 `
  --fixtures demo-inputs --temp-dir $env:TEMP

python -B tools/check_record_io.py .\spanpaw.exe `
  --dialects --rounds 3 --temp-dir $env:TEMP
```

第一条命令省略 `--rg rg --jq jq --tokens` 即可只用 Python 标准库跑功能核对。上面的第二条命令会独立解析 216 组样本，检查表头、分隔符、多种编码、分页、倒序定位和原文复制。`tools/check_workflow.py` 单独验证插入新记录后的旧游标和旧版本处理。

复测 CLI 对照表可用以下两条命令。可将工具名换成可执行文件路径。首条命令只保留 `--rounds 1` 和 `--temp-dir` 时，用 Python 3.10+ 标准库即可复验三项任务。全量复测还要安装 tiktoken、jq、ripgrep、DuckDB 2.x CLI 和 GNU cmp。`--fc` 仅用于 Windows，其他系统可省略。

```powershell
python -B tools/compare_tasks.py .\spanpaw.exe `
  --rg rg --jq jq --duckdb duckdb --cmp cmp --fc fc.exe `
  --tokens --rounds 31 --temp-dir $env:TEMP

python -B tools/compare_tasks.py .\spanpaw.exe `
  --scattered --cmp cmp --fc fc.exe `
  --tokens --rounds 31 --temp-dir $env:TEMP
```

</details>

## 智能体接入和反馈

随包提供[智能体速查表](llms.txt)和[可安装技能](skills/query-local-files/SKILL.md)。反馈问题前请先去除私有内容，参见[问题报告](SECURITY.md)。

## 许可

从 0.3.1 起，SpanPaw 的源代码和原创文档采用 [MIT + NO CLAUDE（MITNC-1.0）](LICENSE)。这是一份源码可用许可。第 2 条列出的 Anthropic 及相关主体不获授权。其他使用者可依许可商用、修改和分发，分发时须保留版权与许可声明并延续第 2 条的限制。

独立用户可以为自己的非 Anthropic 目的选择工具或服务。这不会授予 Anthropic 保留、训练、评测或以其他方式使用本项目的权利。完整条款以 [LICENSE](LICENSE) 为准。

第三方组件及素材保留各自的许可。代码许可不授予封面角色的使用权。分发包中的 `notices` 目录包含依赖声明。
