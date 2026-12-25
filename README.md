<p align="center">
  <img src="examples/brand/spanpaw-cover.png" width="100%" alt="SpanPaw · 小熊猫用放大镜定位文件中标出的一行">
</p>

<p align="center">
  <strong>中文</strong> · <a href="README.en.md">English</a> · <strong><a href="https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.8">v0.9.8</a></strong> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SHA256SUMS">SHA-256</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-source.zip">源码</a>
</p>

# SpanPaw 使用说明

SpanPaw 可以读取、搜索、比较和修改本地文件，既能在命令行使用，也能接入 AI 助手。

**Windows x64** · [便携 ZIP，含样例](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-windows-x86_64.zip) · [只读 MCPB](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-windows-x86_64.mcpb) · [校验值](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SHA256SUMS)

Windows 程序未提供发布者签名。核对下载来源和校验值后，将 ZIP 解压到新目录，在 `SpanPaw` 文件夹打开 PowerShell。命令行可离线运行。

<a name="快速上手"></a>

**快速上手**　命令格式是 **程序 → 命令 → 文件 → 选项**。复制下面两行，试读随包日志。

```powershell
.\spanpaw.exe read examples/build.log --lines 1-3
.\spanpaw.exe search examples/build.log --contains ERROR --first
```

- **读取**　`--lines 1-3` 取前 3 行，第一行是 `INFO build started`。
- **搜索**　`--contains ERROR` 查找包含 `ERROR` 的行，`--first` 找到第一处就停。这里命中**第 4 行**，错误码是 `E0308`。

在返回的 JSON 里，`items` 列出结果，`at` 标明位置，`value` 是正文。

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
<summary><strong>下载、校验和源码编译步骤</strong></summary>

**Windows 快速试用** · 把 [ZIP](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-windows-x86_64.zip) 和[对应校验文件](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-windows-x86_64.zip.sha256) 下载到同一个空文件夹，在该文件夹打开 PowerShell。请确认下载来源。以下命令校验后再解压并跑五步只读演示。普通读取可离线运行，无需 Python、模型或密钥。

```powershell
$zip = 'SpanPaw-v0.9.8-windows-x86_64.zip'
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

macOS 和 Linux 使用 `./target/release/spanpaw`。Windows 从源码构建后，请把下文的 `.\spanpaw.exe` 换成 `.\target\release\spanpaw.exe`。升级便携包时解压到新目录，运行 `.\spanpaw.exe --version` 核对版本。本版应显示 `spanpaw 0.9.8`。

</details>

<details>
<summary><strong>目录、PDF、Word、PowerPoint、Excel、JSON 和 ZIP 的读法</strong></summary>

行号、页码、段落号和幻灯片编号都从 1 开始。

| 目标 | PowerShell 命令 |
| --- | --- |
| 列出目录内容 | `.\spanpaw.exe read examples/brand` |
| PDF 第 2 页的文字 | `.\spanpaw.exe read examples/incident.pdf --pages 2` |
| Word 第 14 段 | `.\spanpaw.exe read examples/incident.docx --paragraphs 14` |
| 第 3 张幻灯片 | `.\spanpaw.exe read examples/incident.pptx --slides 3` |
| Excel 的 A22 到 C22 | `.\spanpaw.exe read examples/traffic.xlsx --cells A22:C22` |
| JSON 数组第一个元素的名称 | `.\spanpaw.exe read examples/settings.json --path /targets/0/name` |
| ZIP 内工作簿的 C22 | `.\spanpaw.exe read examples/incident.zip --member reports/traffic.xlsx --cells C22` |

Excel 默认读取第一张可见工作表。要指定工作表，加 `--sheet Requests`。PDF 默认读取文字层。扫描件需用 `--ocr` 和本地识别引擎。遇到中文识别结果多出空格时，整词搜索可能漏掉结果，请核对原图。

</details>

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
<summary><strong>预览通过后，怎么真正保存？</strong></summary>

1. 核对目标文件和预览内容，记下返回的 `plan` 值。
2. 确认要保存后，保留路径和修改参数，去掉 `--dry-run` 和 `--show-changes`（如有），加上 `--if-plan=预览返回的值`。
3. 检查 `committed` 是否为 `true`，再用 `read` 读回核对。若文件已经变化，重新预览。

</details>

<details>
<summary><strong>从日志末尾找错误、抽查字段、保存续读书签</strong></summary>

```powershell
.\spanpaw.exe search examples/build.log --contains ERROR --reverse --first --context 1
.\spanpaw.exe search examples/build.log --contains E0308 --snippet 6
.\spanpaw.exe inspect examples/traffic.jsonl --fields --sample-rows 3
```

- 倒着查，最后一次 `ERROR` 在倒数第 3 行。`context` 保留前后各一行，仍按文件顺序排列。
- 只想看错误码附近的内容，`--snippet 6` 在命中两侧各取最多 6 个字符，得到 `error[E0308] expe`。`hit` 指向匹配本身，`at` 指向整行。
- 前 3 条请求的 `/http/status` 都是数字。`coverage="sample"` 表示只做了抽样，后面还可能出现其他字段或类型。

**关掉终端后还想接着读？** 书签 `build-p2.spanpaw` 保存路径和筛选参数。请使用未占用的文件名。示例只在成功保存后才读第 3、4 行。想稍后继续，可以关掉终端，在同一根目录单独运行 `next` 那一行。请只打开自己信任的书签。

```powershell
$page = .\spanpaw.exe read examples/build.log --limit 2 --save-next build-p2.spanpaw | ConvertFrom-Json
$page
if ($LASTEXITCODE -eq 0 -and $page.state -eq 'more') {
    .\spanpaw.exe next build-p2.spanpaw
}
```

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

---

<h2 align="center">给 AI 的本地文件工具</h2>

<p align="center">
  SpanPaw 让 Agent 从 PDF 追到日志原行，按预算取回证据，改 ZIP 里的 Excel 前先看预览。<br>
  <img src="examples/brand/spanpaw-kit.svg" width="300" alt="Rust 编写，支持 CLI 和 MCP，可离线运行">
</p>

> **哪次 web 请求失败了？** 帮我核对报告、表格和日志，给我能回去查的页码、单元格和行号。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/evidence.mobile.zh-CN.svg">
  <img src="docs/assets/evidence.zh-CN.svg" width="100%" alt="web 命中 Word 第 14 段、PDF 第 1–2 页、幻灯片第 2–3 页、Excel 第 22–25 行和日志第 21–24 行。筛选 5xx 后，唯一的失败是请求 20，状态码 503。">
</picture>
</p>

**请求 20，HTTP 503。** PDF 第 2 页、幻灯片第 3 页、Excel `Requests!C22` 和日志第 21 行说的是同一次故障。工作表首行有表头，所以数据行号差一。

**亲手验证。** 在解压后的 `SpanPaw` 目录打开 [showcase.html](showcase.html)，可以切换 PowerShell、Shell 和 MCP 示例。页面展示预先核验的结果。要实际读取样例文件，双击 `demo.cmd` 运行只读演示，或在 PowerShell 里直接筛选。

```powershell
.\spanpaw.exe query examples/traffic.xlsx `
  --where "service = web" --where "status >= 500" `
  --select request,status,source_line --compact
```

<details>
<summary><strong>查看返回的字段，核对 ZIP 工作簿和压缩日志</strong></summary>

```json
{
  "at": {"row":22},
  "value": {
    "request":20,
    "source_line":21,
    "status":503
  }
}
```

再读压缩包里的工作簿和日志，无需手动解压。

```powershell
.\spanpaw.exe read examples/incident.zip `
  --member reports/traffic.xlsx --cells A22:D22 --compact
.\spanpaw.exe read examples/traffic.jsonl.gz `
  --lines 21 --offsets --compact
```

`Requests!C22` 是数值 `503`。日志第 21 行在解压数据中的字节范围是 `[1074, 1127)`。现在别人可以直接复查这 53 个字节。

</details>

<details>
<summary><strong>如果起初只知道一个关键词，怎么在五种文件里找到这次故障？</strong></summary>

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

Word 第 14 段提到服务，PDF 第 2 页和幻灯片第 3 页给出请求号。每个文件都带自己的版本和状态。根据任务逐项检查，避免把某个文件的失败当成整组查无结果。查看[随包样例的核验记录](examples/multiformat-v0.7.1.json)。

</details>

## 两份配置都要改，能先一起看一遍吗？

**v0.9.8** · 在便携包根目录运行。本节命令只搜索和预览，原文件保持不变。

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

### 能不能只改搜到的行？

**搜的是 `canary`，改的是同一行的 `blue`。** 两份文件的稳定环境也写着 `blue`。下面的命令把命中行和文件版本直接交给预览，不用抄行号或手写修改计划。

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

| 文件 | 预览选中 | 保持原样 |
| --- | --- | --- |
| `deploy.json` | 第 3 行的 `"blue"` → `"green"` | 第 2 行的 `stable` |
| `workers.csv` | 第 3 行的 `web-02,blue` → `web-02,green` | 第 2 行的 `web-01,blue` |

两项 `change_count` 都是 1，`committed` 为空。`--from-search` 只处理交给它的行，按文本匹配。每行的旧值必须恰好出现一次。文件版本变了就停下。若结果分了页，请去掉 `--cursor`，用 `--locations --limit 1024 --max-bytes 1048576` 从头搜。续页即使显示 `done` 也不能直接用于批改。只做预览时到这里即可。[审批、翻页和使用限制](docs/pipeline.zh-CN.md#search-to-edit)

### 要按字段改呢？

**再试一次，换成三种不同的改法。** 要把灰度环境从 `blue` 切到 `green`，而稳定环境继续用 `blue`。这里两套环境共用一份 INI、一份 JSON 和一张 CSV 表。预览不写盘。

```powershell
.\spanpaw.exe --root examples/canary pipeline --file review.json --dry-run --compact
```

| 文件 | 只选中灰度环境 | 实际预览 |
| --- | --- | --- |
| `routes.ini` | 第 4–5 行的 `channel=blue` | `channel=green` |
| `deploy.json` | JSON 指针 `/canary/channel` | `"green"` |
| `workers.csv` | 同时满足 `pool=canary` 和 `channel=blue` 的记录 | 第 2 条数据的 `channel` 变为 `green` |

**MCP 批准时不用再传整组新旧文本。** 在支持的私有会话里，预览和批准两次都选择 `reuse:true`。获批后只需发送计划值，并按原顺序重报各步骤的 ID、操作、文件和备份路径。实测两份配置共改 64 处，预览加批准的请求参数从 1,940 降到 1,043 token。[查看完整请求与使用限制](docs/pipeline.zh-CN.md#group-reuse)

批量换同一个地址时，若只需逐文件核对命中数，可在整组预览和提交时加 `--summary`。它会省略预览位置与样本，保留路径、修改数、是否变化和备份意图。需要逐处复核时请保留普通预览或使用 `--show-changes`。

[查看这份 3 步计划](examples/canary/review.json) · [如何在副本上提交、回读和处理冲突](docs/pipeline.zh-CN.md#group-review)

**选对工具。** 只想知道哪几行含有一个名字，用 `rg -n` 很方便。需要把路径、原始位置和版本带进下一步时，用 `search --glob`。单文件只改几行，用 `edit --lines … --old … --new …`。每个旧值默认每份文件只匹配一次，确实要全换时加 `--all-matches` 核对次数。不同文件的改法也可以[放进同一份审批计划](docs/pipeline.zh-CN.md#group-review)。需要计算新值、根据内容分支时，Python 仍然合适。

## 把查到的位置用起来

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/strengths.mobile.zh-CN.svg">
  <img src="docs/assets/strengths.zh-CN.svg" width="100%" alt="五种方式按位置读取，字节与 token 双重限额，长记录分片续读，精确复制原文，首条命中即返回，MCP 按目录开放新建。">
</picture>
</p>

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
| 查看具体命令。用 help --agent 获取速查 | `help` | — |

<!-- /spanpaw:commands -->

在便携目录运行 `.\spanpaw.exe help --agent` 获得短示例。想查某个参数能用在哪些命令上，见[命令与参数速查](docs/guide.zh-CN.md#option-reference)。

### 追加已经成功，回复却丢了，再发一次会怎样？

**v0.9.8** · 在空目录放一份 `spanpaw.exe`。这段 PowerShell 把追加时的回复丢掉，再用同一个操作键查询并重发。两个目录都是这次演示新建的。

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

每次已批准的写入用一个新键。若看到 `unknown`，先检查现场，保留原操作键。流水线里的 `confirmed` 只表示已确认写入的步骤，系统不会自动续跑或回滚。回执目录与工作目录必须分开并妥善保留。普通调用无需配置。MCP 由服务端启用，在授权清单中选择 `write,status`。[异常恢复操作说明](docs/recovery.zh-CN.md) · [版本计划](docs/roadmap.md)

<a id="log-polling"></a>

### 日志每分钟长一点，怎样只拿新增的内容？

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

在 1 GiB 日志上，常驻 MCP 用已有版本追加并同步 100 字节的中位数为 **6.24 ms**。Python 直接追加并同步为 4.26 ms。另测新增 12 KiB 时，检查点读取为 **1.24 ms**。Windows 本机热缓存，21 轮，首次取得版本另计。

[检查点覆盖范围和失败处理](docs/guide.zh-CN.md#log-polling) · [与 Python 同步追加对照](docs/benchmarks.md#large-io)

<a id="range-edit"></a>

### 大文件只改 10 字节，能保留整份替换的保护吗？

先用上面刚建的样例试一下。把 `step=42` 中的两位数字换成 `43`，字节区间是左闭右开的 `[11,13)`。这一步只预览。

```powershell
.\spanpaw.exe edit $log --bytes 11:13 --text 43 `
  --if-version $saved.version --dry-run --show-changes
```

预期得到 `change_count:1`、`committed:false`、`bytes_written:0`。若要从 1 MiB 处替换 10 字节，区间写成 `--bytes 1048576:1048586`。文件至少 8 MiB、写回原路径、带 `--if-version` 且每处等长时，支持块克隆的文件系统可以让暂存文件共享原数据。修改和校验都在副本上进行，最后再替换原件。无法克隆时会完整暂存，请为此预留空间。预览、按计划提交和备份仍可能遍历全文件。[条件及恢复方式](docs/guide.zh-CN.md#log-polling) · [实测成本](docs/benchmarks.md#large-io)

### 如果批准保存时，原文件已经变了呢？

还记得第 21 行的请求 20 吗？在样本副本里，往它前面插入请求 99。两条记录都是合法 JSON，都是 **53 字节**。按上次的起点和长度读取会成功，却会拿到请求 99。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/moving.mobile.zh-CN.svg">
  <img src="docs/assets/moving.zh-CN.svg" width="100%" alt="第 21 行的请求 20 变成了同样大小的请求 99。带版本写入被拒绝，按编号重新查到第 22 行。">
</picture>
</p>

带上 `--if-source-version`，这次写入会以 `VERSION_CONFLICT` 停止。旧游标会返回 `STALE_CURSOR`。按编号重新查询才能在第 22 行找到请求 20。

<details>
<summary><strong>复制已审阅的区间，或在版本冲突后重新定位</strong></summary>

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

</details>

### 一格改完，九个公式还能信吗？

为复测做一个演示副本，把 `Requests!C22` 从 `503` 改成数字 `200`。先看预览。此时原 ZIP 和磁盘上的文件都没有变化。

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

用 `zipfile` 比对成员、用 `openpyxl` 独立回读，确认原 ZIP 字节未变，另外 4 个成员内容相同，新单元格是数值 `200`。`Services` 表上的 9 个公式仍在，旧缓存已清除。**请让电子表格软件重算后再引用合计。**

</details>

### 一次命中，要保存的却有 11 行

在 `jobs.csv` 里，`rg --no-config failed examples/jobs.csv` 命中的内容在第 3 行。后面的编译器提示、源码和空行都在同一个带引号的字段里。

先用 `query` 查两个字段。确认可以保存后，第二条命令会在当前目录新建 `failed.txt`。

```powershell
.\spanpaw.exe query examples/jobs.csv `
  --where "status = failed" --select job,code --offsets

.\spanpaw.exe write failed.txt --from examples/jobs.csv `
  --where "status = failed" --report-fields job,code `
  --max-tokens 160
```

```json
{
  "matches":1,
  "value":{"job":"build-cli","code":"E0308"},
  "bytes_written":380,
  "committed":true
}
```

回执节选。默认只接受一条匹配。`--report-fields` 只限制回执里的业务字段，**文件仍包含全部字段**。用 Python `csv` 识别记录边界并拼回原行，得到相同的 380 字节，SHA-256 均以 `53aab3646799` 开头。

面对一条跨 **15,421 行**的记录，也可以把 1 MiB 原文留在本地，给模型的回执只附两个业务字段（实测中位数 **116 token**）。

<details>
<summary><strong>原始写法会保留吗？与 Python JSON 序列化对照</strong></summary>

“配置项的值一样，为什么校验值不同？” 直接摘录 JSON 节点，随后对比常见的紧凑输出。

```powershell
.\spanpaw.exe write server-copy.json --from examples/settings.json --path /targets/1
```

```text
39 B   {"name": "server", "features": ["mcp"]}
36 B   {"name":"server","features":["mcp"]}
```

Python 用 `json.dumps(value, separators=(",", ":"))` 输出上面的紧凑写法。两个值解析后相同。原片段 `[74, 113)` 和副本的 SHA-256 均以 `f289a5e60d50` 开头，紧凑结果为 `c92c2777ddbd`。

**同样的数据，文件里会改几处？** [可复现实验](tools/check_edits.py)用 1,048,658 字节的 JSON。目标是把数字 ID `2` 的 `ms` 从 `1.00` 改为 `45`，另有一条 ID 为字符串 `"2"` 的记录。

| 核对项 | Python 标准库 `json.loads` → 赋值 → 默认 `json.dumps` | SpanPaw `--array /jobs --where 'id === 2' --path /ms --json 45` |
| --- | --- | --- |
| 重新解析后的数据 | 一致 | 一致 |
| 另一条记录的 `ms` 写法 | `1.0` | `1.00` |
| 修改范围外的原始字节 | 整份重新序列化，空格和行尾也会变化 | 逐字节相同，保留 BOM 和 CRLF |

</details>

### 精确的零，也可能只查了一张表

```powershell
.\spanpaw.exe search examples/traffic.xlsx --contains error_rate --count --compact
.\spanpaw.exe search examples/traffic.xlsx --sheet Services --contains error_rate --locations --compact
```

第一条返回 `state=done`、`exact=true`、`count=0`，还有 **`sheets_not_scanned=1`**。结论只适用于 `Requests`。第二条在 `Services` 第 1 行命中。回答整本工作簿的问题前，先用 `read examples/traffic.xlsx --view sheets` 列出工作表。

<details>
<summary><strong>还有哪些“没找到”需要复查？符号、公式、扫描件与损坏的记录</strong></summary>

一份报告里，`12` 和 `34` 在上下两行。另一处的 `RESULT 12` 和 `48` 被分别写进了 PDF。前者不该命中 `1234`，后者应该能搜到 `RESULT 1248`。SpanPaw 会参考文字的位置和字宽。这两种情况都进了回归测试。

| 容易误判的情况 | 这次能核对什么 |
| --- | --- |
| Edge 导出的中文 PDF、可填写的表单 | 读取 `ToUnicode` 和 `ActualText`，能搜到“第一份中文文件”。实测同一份表单在压平前后都只命中一页 |
| Word 导出的中英混排 PDF | 在 Word 16 的 4 份 PDF 样本中都能搜到 `共计1248件`。宋体、微软雅黑和等线的对照行里，人工输入的 `共计 1248 件` 仍保留空格 |
| Word 的符号、拼音和 PPT 公式 | `5 μm` 保留单位，“长沙”可以直接搜，`37.5±0.08 mg/L` 保留数值。无法还原的内容标明段号或幻灯片号 |
| Excel 中的 `0.07`、图表工作表和填充公式 | `rate = 0.07` 能找到存成 `7.0000000000000007E-2` 的值。可列出图表页，核对填充后各单元格的引用 |
| ZIP 里的中文名、旧编码文件和扫描图 | 能打开常见的 GBK 成员名。没有 BOM 的 UTF-16 含空字节时，搜索提示指定编码。Windows 中文 OCR 能连读“实验报告编号” |

遇到 `state: partial` 或 `exact: false`，即使 `count: 0` 也请先看遗漏位置或编码提示。[15 个问题的处理方式和限制](docs/guide.zh-CN.md#v070-checks)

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

</details>

### 哪些任务值得多用一个工具？

`rg` 很适合找出哪一行出现了错误。难点在下一步。你希望 Agent 保存**刚才核对过的那条原文**，或者只改**刚才看见的那个单元格**，还要能向你说明依据。

| 你要交付什么 | 常用工具这一步拿到什么 | SpanPaw 还能交付什么 |
| --- | --- | --- |
| 跨行 CSV 里的完整错误 | `rg failed` 找到 55 字节的一行 | 原始 **380 字节**，另附任务名、错误码和位置 |
| 保留写法的 JSON 节点 | `json.dumps` 紧凑输出等价的 36 字节 | 原件中的 **39 字节**，连三个空格也保留 |
| 昨天审核过的记录 | 旧位置和长度仍吻合，内容却换了 | 带源版本拒绝错拷，按请求号重新定位 |
| ZIP 里的 Excel 改一格 | Python 可组合 `zipfile` 和 `openpyxl` 读取、改表、重新打包 | 一次预览给出新旧值、公式重算提示和提交凭据 |

这些任务都可以写脚本完成。SpanPaw 把**位置、版本、范围和执行结果**放进同一份回复，CLI 和 MCP 用同一套规则。上面的差别可以用随包数据复验。

<a id="shared-counts"></a>

### 一次请求，为什么会被计入三组统计？

请求 20 的状态码是 503。它属于三组数据，分别是全部失败、编号不小于 16 的失败、来自 Web 服务的失败。一次调用可以回答这三项统计，**同一条记录可以计入多组**。

```powershell
.\spanpaw.exe pipeline --file examples/overlapping-counts.json
```

打开[这份只读计划](examples/overlapping-counts.json)，后两步用 `if_version_ref` 指向第一步。检查三个 `exact:true`、相同的文件版本和 `committed:[]`。预期依次为 **6、2、1**。三组有交集，不能直接相加。

按一列分组用 `query --count-by`。遇到相互重叠的条件，把同一文件上兼容的计数放在一起。v0.9.5 可一次扫描完成，每步仍按完整输入预留预算。[何时可以共读，何时会停下](docs/pipeline.zh-CN.md#shared-counts)

<a id="cross-format-counts"></a>

### 日志里有 1 条 Web 故障，压缩包里的表格也有吗？

<a id="inspect-capabilities"></a>

**v0.9.8** · 在便携包根目录运行。先看 Excel 的 `status` 是数字还是文字，再用一次只读调用检查四份数据。

```powershell
.\spanpaw.exe inspect examples/traffic.xlsx --fields --capabilities
.\spanpaw.exe pipeline --file examples/cross-format-counts.json
.\spanpaw.exe pipeline --file examples/overlapping-counts.json --compact
```

1. `--fields --capabilities` 显示 `status` 是数字，`operations.pipeline.query` 支持 `count` 和 `sheet`。`sheets_not_scanned:1` 提醒你还有一张表未检查。 `packed_views.read` 列出 `records`，因此要整行打包时用 `read examples/traffic.xlsx --view records --packed`。
2. [核对计划](examples/cross-format-counts.json)只数 `service = web` 且状态码 ≥ 500 的请求。JSONL、gzip、Excel 的 `Requests` 表和 ZIP 里的同名表各有 **1** 条。用 `expect_count` 让数量不符的步骤立即报错。数量相同还不能说明记录相同，核对身份可继续查请求号 20。
3. 第三条命令复用上一节的三组统计。`--compact` 保留 **6、2、1** 和每项的 `exact`。看到 `source_ref:"failed"`，去 `results.failed` 取版本和覆盖范围，无需重复传回相同信息。

[如何核对工作表、文档文字和压缩包成员](docs/pipeline.zh-CN.md#document-counts)

### 这个仓库也用 SpanPaw 维护

在 v0.9.8 便携包或对应源码根目录运行。先定位两份 README 中第一次提到 `Requests!C22` 的地方，再读出速查的 token 数。

```powershell
.\spanpaw.exe search README.md README.en.md `
  --contains 'Requests!C22' --first --locations --compact
.\spanpaw.exe read examples/agent-interface-v0.9.8.json `
  --path /costs/agent/tokens --compact
```

第一条返回两份文件中最先提到该单元格的位置和各自的版本。第二条从报告里取出帮助文本的大小，v0.9.8 的 20 条模板与使用提示合计 498 token。

### 让 Agent 少抄一遍原文

**批量读取和审批** · 多行读取只记一次起始行号。多处修改可以一次预览，批准时复用已核对的参数。下面的命令都可在便携包内试用，不改动样例。

```powershell
.\spanpaw.exe read examples/build.log --lines 2-4 --packed --compact
.\spanpaw.exe search examples/build.log --contains ERROR --offsets --packed --compact
.\spanpaw.exe query examples/traffic.jsonl --pointers --select request,/http/status,service --packed --compact
.\spanpaw.exe edit examples/build.log --replace ERROR WARN --replace telemetry metrics --compact --dry-run
```

- **读 3 行，只记 1 个起点。** `first_line=2`，`items[2]` 的错误就在第 4 行。读取本项目 `src/read.rs` 前 50 行，每次上限 350 token，按行返回对象需要 4 次，打包后需要 2 次。行号和空行都能还原。
- **搜索和查表也能打包。** 按 `columns` 解读搜索结果，`[4,74,140,…]` 表示第 4 行的原始字节区间 `[74,140)`。查询的第一项 `[1,[0,503,"api"]]` 表示第 1 条记录，内层值按 `value_fields` 排列。缺字段时保留带键的对象，能区分缺失和 `null`。跨页保留 `--packed --compact`。
- **改 2 处，只用 1 份预览。** `spans` 为 `[[34,43,7],[74,79,4]]`。第一处把原件的第 34 到 42 字节换成 7 字节，第二处把 5 字节换成 4 字节。此时写入 0 字节。每段旧文本必须唯一，范围不能重叠。预览最多列出 8 处，检查 `changes_omitted`。报错中的 `edit_index` 从 1 开始，指向输入顺序。
- **审批时无需再传 64 组文字。** 在支持的 MCP 会话里，两次 `io_edit` 都显式设 `reuse:true`。预览通过后，只重发路径、`reuse` 和 `if_plan`。可加 `verify:true` 完整回读核对字节。若只要求预览，到此停止。在[随包实测](examples/agent-cost-v0.9.8.json)中，64 处替换的批准请求中位数为 **40 token**，含工具名和参数。

**如何确认写入结果？** 获准后，CLI 编辑可在 `--if-plan` 后带上计划值并加 `--verify`。若收到 `VERIFY_FAILED` 且 `committed:true`，先检查已经写出的文件，避免重复修改。MCP 的 `reuse` 只在同一进程内有效，限 5 分钟、一次提交尝试。收到 `PLAN_EXPIRED` 时重新预览并确认。

**改完字节，再查业务结果。** v0.9.8 支持在已批准的 `edit` 步骤加 `verify:true`，再用 `search` 断言只有一行包含目标值。前者读回全部结果核对摘要，后者检查你的要求是否满足。若验证失败，先看 `committed` 中的步骤 ID，避免重复修改。[从预览到验证的两次调用](docs/pipeline.zh-CN.md#verified-change)

[看两次真实请求](skills/query-local-files/references/writing.md) · [和 rg、jq、Python 的实测](docs/benchmarks.md#agent-cost)

## 还能处理哪些文件？

文件、目录和标准流共用一套 CLI。文本可按行或字节定位，表格按记录和字段，Office 和 PDF 按文档位置。图片可看尺寸和缩略图。任意二进制都能按字节读、对比和复制。

<details>
<summary><strong>逐项查看格式、选择器和限制</strong></summary>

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

MCP 不接受标准流 `-`。暂不支持远程地址。结构化解析时，PDF、Office 文件、图片、JSON 文档和归档输入各上限 32 MiB。Office 单个 XML 部件 32 MiB，XLSX/PPTX 请求累计 XML 64 MiB。ZIP 最多 32,768 项，展开的单个成员限 32 MiB。单行、记录、页、段落或单元格最多 8 MiB。读取超长原文可用 `read --full`。

</details>

### 能改什么，改完怎么核对？

| 文件 | 可以做什么 | 需要复查 |
| --- | --- | --- |
| 文本、配置、二进制 | 按行插入、按原文替换、按字节改多处 | YAML、TOML 按文本处理。修改后用对应解析器检查语法 |
| JSON、JSONL、CSV、TSV | 按路径改值，按条件改某条记录的字段 | 先核对命中数。编号有前导零时写成字符串 |
| Word、PPT、PDF | 新建、追加，或按段落、幻灯片、页码替换文字 | 复查版式。PDF 只改能映射的文字层，扫描图上的字无法直接改 |
| Excel | 新建表、追加行，按单元格或矩形写入 | 受保护区域和公式格会被拒绝。修改数据后按提示重算 |
| 静态图片 | 裁剪、旋转、缩放、覆盖矩形、另存格式 | 核对方向和尺寸。重新编码会移除元数据 |
| ZIP、gzip | 指定一个 ZIP 成员，或直接修改 gzip 里的内容 | 只处理一层归档。用同一选择器回读副本 |

**不知道编辑参数怎么填？** 先让 SpanPaw 根据文件生成预览模板。

```powershell
.\spanpaw.exe inspect examples/incident.zip --member reports/traffic.xlsx --edit-hints
```

`edit_hint.preview` 已带成员名、当前版本和 `dry_run=true`。其中的 `A1` 和 `<text>` 是占位符。先读目标，再填真实位置和值。另存用 `--output`，原地修改前可用 `--backup` 留下原件。v0.9.8 的 MCP 若返回 `output_only`，请按 `edit_hint.next` 在可写目录中预览另存，原件保持不变。

<details>
<summary><strong>换成 Word、PPT、PDF、CSV、图片或 gzip，怎么改？</strong></summary>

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

**复验**　运行 `python -B tools/check_document_edits.py $sp`。本机六个示例的预览回执为 **337–491 字节**，默认不带原文片段。三份 Office 样例中，76 个无需改动的内部部件逐字节相同。加 `--independent` 后，还会检查其他程序能否打开结果，比较未选中 PDF 页的渲染像素。

**边界**　按提取位置编辑可识别的内容。PDF 无法改扫描图上的字，替换后要复核排版。Excel 公式由表格软件重算。图片重新编码会移除原有元数据。保留原件、备份和未使用的字符串可能留下旧内容，请勿把这些操作当成安全脱敏。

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

**改错后能恢复吗？** 实测用旧版本重试会得到 `VERSION_CONFLICT`。用回执中的两个版本号恢复备份后，文件与最初的原件逐字节相同。模型无需接收整份文件。默认策略会暂存完整结果，请预留相应空间。[预览、提交和恢复步骤](docs/guide.zh-CN.md#guarded-edits)

</details>

### 只要结论，让本地先算

哪两个服务的 5xx 错误最多？一次完成筛选、分组和排名。

```powershell
.\spanpaw.exe query examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' `
  --count-by service --limit 2 `
  --compact
```

随包的小样例有 24 条请求，错误共 6 次。`api` 3 次，`worker` 2 次，另外 1 次归入 `other`。限制展示两组仍会统计所有匹配。[9 轮记录](examples/workflow-v0.7.1.json)

### 要读完整份文件，先选对内容

| 我需要 | 建议用法 | 如何检查 |
| --- | --- | --- |
| 一份文件的全部原始内容 | `read 文件 --full --compact` | 从 `start=0` 读到 `end=size_bytes`。每页版本相同，前一页终点等于下一页起点。 |
| Word 或 PDF 的整篇正文 | `read 文件`，省略页码与段落范围 | 遇到 `more` 继续翻页。留意 `no_text` 和提取范围。 |
| 保存同样的文件给下游 | `write 新文件 --from 原文件` | 核对 `committed` 和 `bytes_written`。对话只收到回执。 |
| 回答一个具体问题 | `search --locations`、`query --select` 或 `--count-by` | 先看 `state`，计数核对 `exact`。第一条命中不能证明唯一。 |

按 `next` 续读时，每次只对相同版本、相同选区传入 `--cursor`。完整读取二进制文件时逐页解码 `data_b64`。一条记录也能分片，按 `fragment.offset` 拼接。

**整份读完也有实测。** 在 v0.8.0 的独立 Git 副本里，我们用 CLI 和 MCP 完整读取了 **358 个文件**，逐页核对了 516 对回复，内容都与源字节相符。当时的封面图有 1,987,922 字节，按默认 32 KiB 回复上限读了 82 页。在已构建的源码仓库运行 `python -B tools/check_full_read.py .\target\release\spanpaw.exe --tracked` 即可复验。数量随检出内容变化，分享报告前请检查文件名和摘要。

<details>
<summary><strong>用 512 字节的小页还原一份文件，并逐字节比对</strong></summary>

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

</details>

<details>
<summary><strong>怎样判断查完了？状态、退出码和可恢复错误</strong></summary>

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

</details>

<details>
<summary><strong>从目录到 JSON Pointer，按位置取值。用标准流返回第一条错误</strong></summary>

“只告诉我第 4 行哪里报错，别贴整份日志。” 同一个 `read` 可以读目录、字节、物理行、逻辑记录和嵌套值。下表每行直接接在 `.\spanpaw.exe` 后面。

| 命令 | 返回的内容 |
| --- | --- |
| `read examples/brand --limit 2` | 第一项是封面 `spanpaw-cover.png`。 |
| `read examples/diagnostic.bin --bytes 0:8` | 解码后为 `00 FF 01 80 41 41 42 43`。 |
| `read examples/build.log --lines 4-4` | 错误码 `E0308`，源位置 `src/report.rs:27`。 |
| `read examples/traffic.jsonl --rows 21` | 请求 20，HTTP 503。 |
| `read examples/settings.json --path /paths/reports~1daily` | 键名包含斜杠，取到的值是 `artifacts`。 |

### 上游还没关闭，先返回第一条失败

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

</details>

<details>
<summary><strong>无表头的表格、Jupyter、配置文件和差异</strong></summary>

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

### 🧩 这次部署改了什么？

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

</details>

<details>
<summary><strong>图片和扫描件 · 预览、按页 OCR、移除预览元数据</strong></summary>

## 🖼️ 图片先看预览，扫描件按页识别

只授权 `examples` 时，在 MCP 的 `io_read` 中传入 `{"resource":"brand/spanpaw-cover.png","max_edge":480}`，视觉客户端收到一张 **480 × 160** 的图片。原图是 **2172 × 724**，这次从 **2,401,601** 字节缩到 **129,335** 字节，减少约 **94.6%**。这是传输前的图片字节数。模型如何计费、消耗多少视觉 token，取决于客户端和模型。

`--max-edge` 上限为 1–8192 像素，预览会校正方向、移除元数据，必要时缩得更小。请检查实际宽高。需要原图时使用 `--view image`，注意其中可能保留敏感信息。CLI 返回 Base64，避免把整段编码复制给语言模型。

```powershell
.\spanpaw.exe inspect examples/brand/spanpaw-cover.png
.\spanpaw.exe read examples/brand/spanpaw-cover.png --max-edge 480 |
  ConvertFrom-Json | Select-Object width,height,image_bytes
```

扫描 PDF 用 `spanpaw read examples/scanned-tickets.pdf --ocr --pages 1-2`，图片用 `spanpaw read receipt.jpg --ocr`。Windows 默认调用已安装的系统 OCR，可用 `SPANPAW_OCR_LANG=zh-Hans-CN` 指定已安装的语言。在其他系统或希望使用 Tesseract 时，将 `SPANPAW_TESSERACT` 指向可信的本地可执行文件绝对路径。识别 PDF 还要配置 `SPANPAW_PDFTOPPM`。外部引擎和语言包需自行安装。单次最多识别 8 页，按游标续读。数字、姓名和低清内容请核对原图。[v0.7.1 图片预览实测](examples/previews-v0.7.1.json) · [扫描件历史样例 v0.6.0](examples/vision-v0.6.0.json)

</details>

<details>
<summary><strong>目录与二进制 · 查找封面、复制、校验大小与文件头</strong></summary>

## 📂 试试这张封面

> 找到本页顶部的 PNG，另存一份。只告诉我是否成功，不要把图片编码贴到对话里。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/copy.mobile.svg">
  <img src="docs/assets/copy.svg" width="100%" alt="目录前三项依次为 spanpaw-cover.png、spanpaw-kit.svg 和 spanpaw-match.svg。回执确认已将 2,401,601 字节写入 cover-copy.png。">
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

**再用流水线核验一次。** `spanpaw pipeline --file examples/verified-utf16.json` 选中第 11–13 条报告，原样新建 `bench-2g.jsonl`，共 862 字节。副本不带 BOM，下一步从写入版本继承 `utf-16le` 并按条件重新计数，最后回读原文核验。

</details>

<a id="proof"></a>
## 进阶示例 · 错误总数没变，第 21 行还对吗？

事故报告称，唯一返回 5xx 的 Web 请求是 **20 号**，原文在日志**第 21 行**。如果有人调换了两行，错误总数仍是 6。只检查总数会漏掉这处变化。

在新解压的便携包根目录运行。成功时会新建 `request-20.jsonl`，已有同名文件时停止。

```powershell
.\spanpaw.exe pipeline --file examples/check-citation.json
```

前 9 步核对 ZIP 内的 Word、幻灯片、PDF、Excel 和归档日志，再从当前日志按字段找出请求 20。第 10 步用 `expect_same_ranges` 确认第 21 行和请求 20 指向同一版本的同一段原始字节。核对通过后才导出，并逐字节验证。**12 步只返回一份回执**，中间记录留在本地。

| 五种情况，503 总数都是 6 | 计划在哪里停 | 结果 |
| --- | --- | --- |
| 原始样本 | 12 步通过 | 导出 53 字节，`equal: true` |
| 把压缩包内 Excel 的 C22 改成 200 | 第 5 步，表格与报告矛盾 | 未写入 |
| 把日志里的请求 20 改成 90 | 第 9 步，找不到指定请求 | 未写入 |
| 对调日志第 21、22 行 | 第 10 步，`RANGE_MISMATCH` | 未写入 |
| 已有同名文件 | 第 11 步，`EXISTS` | 原文件不变 |

随包的另一份计划 `pipeline --file examples/prove-20.json` 在写入后核对行号。对调两行时，它到第 13 步才发现问题。看到 `state: partial` 和 `committed: ["save"]`，先检查已经保存的文件。比较两份计划时请使用不同的解压目录。

[查看 12 步计划](examples/check-citation.json) · [复现实验与失败处理](docs/pipeline.zh-CN.md#check-citation) · 解压后打开 `showcase.html`，切换五种实测结果。

## 直接调用、批量还是流水线？

| 你准备做什么 | 最短的做法 |
| --- | --- |
| 查一项、做一次统计或导出一份 | 直接用 `read`、`query` 或 `write --where`。导出多条需明确指定匹配数量或 `--all-matches` |
| 同样的操作查一组文件 | `inspect`、`read`、`search` 一次给出 1–64 个路径。MCP 用 `resource` 数组。检查每项状态，单独续读未完成的文件 |
| 同一文件要统计多组重叠条件 | [只读计数计划](#shared-counts)能复用一次扫描。对不同文件的独立计数，程序可自动并行读取 |
| 导出后要核验，或同一选区要用两次 | `pipeline` 或 `io_pipeline` 在内存中传递来源、版本和范围，按顺序确认结果和提交写入 |
| 中途需要人或模型判断 | 先返回证据或预览。批准后再发起下一次调用 |

**只想试流水线，先不创建文件？** 这份计划从标准输入传入。它要求恰好命中一行，最多保留一个连续区间。

```powershell
$plan = '{"steps":[{"id":"hits","op":"search","resource":"examples/build.log","contains":"ERROR","return":"ref","expect_count":1}]}'
$plan | .\spanpaw.exe pipeline --stdin --max-ranges 1
```

`results.hits` 应有 `count=1`、`ranges=1` 和 `bytes=66`。`committed=[]` 表示没有提交写入。引用随本次调用结束而失效。

**从 v0.8.0 起可用** · 一次调用完成筛选、导出和逐字节复查。先审阅[三步计划](examples/verified-export.json)，确认允许在当前目录新建 `failed.jsonl`。旧版 v0.7.1 不含这个命令。

```powershell
.\spanpaw.exe --version
.\spanpaw.exe pipeline --file examples/verified-export.json
```

预期 **6 条、321 字节**，`committed=["export"]`，`results.verify.equal=true`。即使 `503` 变成了等长的 `502`，字节比较也能发现。最多 16 步，引用只在本次调用内有效。失败会停止后续步骤，已提交的文件保留。

<details>
<summary><strong>查看 3 个步骤如何复用同一个选区</strong></summary>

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

**哪些任务值得用流水线？** 一次导出用 `write --where ... --all-matches` 就够了。需要复用原文时，`return:"ref"` 保存来源、版本和字节区间，后续用 `from_ref`。例如[这份 CSV 计划](examples/verified-csv.json)只解析一次多行错误日志，同时交付一份有表头的报告和一份无表头的导入文件，再分别核验。两份应该相差 20 字节。

</details>

## 从 CLI、Skill 或 MCP 开始

**只用命令行**时，先看 `help --agent`，需要哪个命令再展开。CLI 也能直接用标准输入和输出。

```powershell
.\spanpaw.exe help --agent
.\spanpaw.exe help read
.\spanpaw.exe edit --help
```

**用 Codex** 时，便携包已有 `.agents/skills/query-local-files/`。也可把 [Skill](skills/query-local-files/SKILL.md) 所在的整个 `query-local-files` 目录复制到项目的 `.agents/skills/`，保留 `agents` 和 `references`，再提供可信的程序或 MCP 连接。Skill 本身不授予权限。

### 接入 MCP

**只想让 Agent 试读？** 在兼容的客户端安装 Windows x64 MCPB，选择从 ZIP 解压出的 `examples` 目录。也可以在便携包根目录打印配置，把 `spanpaw` 条目合并到客户端已有配置中。

```powershell
.\spanpaw.exe mcp --root examples --print-config --client codex
```

这条命令只打印配置，内含本机路径，分享前请脱敏。`--client` 也支持 `vscode` 和 `claude`。默认公开 `io_inspect`、`io_read`、`io_search`、`io_query` 和 `io_diff`。**只读也能读取子目录，客户端可能把返回内容发给模型。**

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

如果客户端能按请求 ID 匹配乱序回复，可以在只读服务里启用 `--parallel-reads`。扫描大文件时，独立的小读取有机会先返回。v0.9.5 也支持单文件的 `io_read` 行范围加 `packed:true`，回复上限需在 64 KiB 以内。下面只打印配置。

```powershell
.\spanpaw.exe mcp --root examples --tools read,search --parallel-reads --print-config
```

<details>
<summary><strong>限制目录、开放写入、预览后确认和出错恢复</strong></summary>

以下命令假定 `workspace` 下已有 `out` 子目录。它们只打印配置。已有服务需要在客户端更新配置并重启。

```powershell
.\spanpaw.exe mcp --root workspace --tools read,search --print-config
.\spanpaw.exe mcp --root workspace --write-root out --print-config
.\spanpaw.exe mcp --root workspace --write-root out --allow-edit --print-config
```

1. 第一个配置只提供读取和搜索。第二个在默认五个只读工具上增加 `io_write`，只允许新建。第三个再开放 `io_edit` 和受保护的追加、替换。需要限制工具时，在 `--tools` 里列全所需操作。
2. 预览传 `dry_run:true`。只有允许展示值时才加 `show_changes:true`。核对位置、数量和副本路径。如果只要求预览，到此停止。
3. 获准提交后保持原参数，移除 `dry_run` 与 `show_changes`，把 `plan` 作为 `if_plan` 传回。检查 `committed`、目标版本和实际内容。遇到冲突或中断先复查文件。

CLI 的 `--root` 限制路径范围。MCP 默认只读。v0.9.8 的 [59 个 Skill 示例](tools/check_skill.py)覆盖[读取](skills/query-local-files/references/reading.md)、[修改和恢复](skills/query-local-files/references/writing.md)以及可选流水线。v0.9.5 便携包有 50 个。

</details>

## 实测对照

### 搜索用 rg，批改用 Python，什么时候换成 SpanPaw？

**v0.9.8 · Windows，31 轮中位数。** 两项源码定位里，单次启动 `rg` 都比启动 SpanPaw CLI 快。需要控制回复长度、接着翻页或根据每个命中的版本修改文件时，用目录搜索。下表计时选用打包行，需要单文件版本时请去掉 `--packed`。

| 任务 | 标准工具 | SpanPaw CLI | SpanPaw 常驻 MCP |
| --- | ---: | ---: | ---: |
| 122 份 Rust 源码，定位 3 行 | `rg -n` 15.06 ms | 21.51 ms | 10.63 ms |
| 512 份文件，定位 16 行 | `rg -n` 19.46 ms | 38.73 ms | 26.66 ms |
| 小配置，按行改 32 处 | Python 146.71 ms | 27.89 ms | 6.48 ms |
| 约 2 MiB，按行改 32 处 | Python 185.19 ms | 56.32 ms | 22.81 ms |
| 8 份文件，合计改 44 处 | Python 218.34 ms | 72.85 ms | 45.14 ms |

修改计时包括预览、批准提交和回读，排除人工审核。表中 Python 每阶段启动一次，顺序执行摘要检查、暂存、`fsync`、替换和回读。已在运行的 Python 做同样三项修改分别为 **5.27、32.13、73.17 ms**。已有脚本、需要计算新值时继续用 Python 很合适。

**先搜索，再只改选中的行。** 在 9 份配置里找到 8 份的 64 条灰度设置，其余行保持原样。CLI 用 `--from-search` 连接搜索、预览和批准，三次启动合计 **83.67 ms**。Python 每阶段新启动一次为 **215.75 ms**，在已有进程内为 **69.17 ms**。每轮都核对全部 9 份文件的最终字节。

**回复也有成本。** 512 份文件那次，`rg -n`、`rg --json` 和 SpanPaw 打包行分别返回 240、2,889、321 token。八文件任务用一次整组预览和一次批准，`--summary` 两次 CLI 回复共 582 token，包含逐文件路径、修改数和核验版本。Python 示例只回传摘要、计数和核验标志，共 122 token。这里只统计回复。[完整方法、P95 与对照](docs/benchmarks.md#developer-workflows) · [逐轮耗时](examples/developer-workflows-v0.9.8.json)

### 工作表要看三遍吗？

**v0.9.6** · 在 25,000 行中分别统计故障、最近 1,000 条中的故障和来自 Web 的故障。所有实现都得出 **3,573、144、1,190**。同一张表的三组筛选可以共读。

| 返回三个准确计数 | 中位耗时 | 调用输入 + 结构化结果 |
| --- | ---: | ---: |
| SpanPaw 常驻 MCP，1 次计划 | **40.36 ms** | 293 token |
| SpanPaw 常驻 MCP，3 次精简单查 | 118.70 ms | 276 token |
| Python zipfile + ElementTree | 127.34 ms | — |
| Python openpyxl | 331.44 ms | — |

**一次调用也可能传更多字。** 同一计划指定 `compact:true` 后，版本和表名只传一次，这次实测合计 **229 token**。上表计时使用普通计划。Windows 热缓存，31 轮，Python 已启动并单遍统计。只测文件操作，未计入模型推理。[原始数据](examples/sheet-counts-v0.9.6.json) · [P95、口径和复验](docs/benchmarks.md#sheet-counts)

### 给模型看多少，文件里留多少？

换成一条跨 15,421 行、大小为 **1 MiB** 的合成记录，回执中位数是 **116 token**。这是 CLI 输出的长度，完整记录直接分词约 30.8 万 token。

<details>
<summary><strong>1 MiB 的合成记录如何测量？附 Python 对照</strong></summary>

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/delivery.mobile.zh-CN.svg">
  <img src="docs/assets/delivery.zh-CN.svg" width="100%" alt="CLI 回执中位数 116 个 token，含 build-cli 和 E0308。failed.csv 完整保留 15,421 行、1 MiB 原始记录。">
</picture>
</p>

`--report-fields` 控制回执里的业务字段。它还会返回来源范围、版本、字节数和写入状态。落盘的是整条原始 CSV 记录，保留引号、中文和换行。**回执精简，副本仍含全部字段。** 分享副本前请检查内容。

图中的 `failed.csv` 来自一份更大的合成样例。单条记录共 **1 MiB，跨 15,421 行**。原记录直接分词为 308,400 个 token。我们用独立的 Python `csv` 脚本完成相同的筛选、唯一性检查、原样保存和双字段返回。两边保存的内容逐字节一致。

| 新进程执行一次 | 参数 token | 输出 token | 合计 | 耗时中位数 |
| --- | ---: | ---: | ---: | ---: |
| SpanPaw CLI | 34 | 116 | **150** | **21.15 ms** |
| 内联 Python | 172 | **13** | 185 | 40.27 ms |

Python 只打印两个字段，可复用已有脚本时也省去传入脚本的开销。SpanPaw 的回执包含额外的校验信息。测试用的私有标记保留在文件中，没出现在 CLI 输出或 MCP 响应里。MCP 外层另计，这次完整响应为 280 个 token。

<sub>Windows x64，预热文件缓存，随机交错 31 轮。参数按不含程序路径的紧凑 JSON 数组计，输出含末尾换行，分词器为 o200k_base。完整原文计数仅描述把原文送入上下文的成本。</sub> [每轮记录](examples/handoff-v0.7.1.json) · [生成与复测](tools/check_handoff.py)

**如果选错了呢？** 默认只接受唯一命中。零条或多条会停止。目标重名、回执预算不足，或指定的来源版本已变化，也会拒绝写入。五种情况都用同一份合成数据验证过。

</details>

**只问排名，就在本地算。** 在 12,000 条请求的测试里，原文约 191,000 token。统计 5xx 最多的两个服务，SpanPaw 回了 75 token，包含统计范围和版本。只要排名时，`jq reduce` 用了 20 token。

<details>
<summary><strong>与 jq、rg、cmp 和 fc 比较，哪些回复确实更短？</strong></summary>

这是 v0.7.1 另一组 31 轮独立对照。与上面的分组试验使用不同文件，版本标识会让 token 数略有变化。

| 要交付的结果 | SpanPaw 输出 | 对照工具输出 |
| --- | ---: | --- |
| 配置中启用的功能 | 50 | `jq` **4** |
| 12,000 条请求中 5xx 最多的两项服务 | 76 | `jq reduce` **20** |
| 200,059 字节长行中的行号和命中前后各 16 个字符 | 82 | `rg -no` **15** |
| 连续改动的 250 个字节及两侧的值 | **562** | `cmp -l` 1,889 · `fc /b` 2,514 |
| 每隔 262 字节改一处，共 250 处，保留两侧的值 | **1,262** | `cmp -l` 1,925 · `fc /b` 2,566 |

**只取单值或短片段，`jq` 和 `rg` 更短。** 需要下一步定位、查完剩余部分或保存原文时，SpanPaw 提供版本、位置和状态。`diff --packed --compact` 把分散改动的位置和两侧字节分开编码，本例输出比 `cmp -l` 少约 34%。两边都可以还原每一个变化。

<sub>同机每条 CLI 随机交错跑 31 轮，取完整标准输出的 token 中位数，含末尾换行，使用 o200k_base。每次独立核对答案。下方还有参数、内存和时间的对照。[完整记录](examples/cli-tasks-v0.7.1.json)</sub>

</details>

**小预算有代价。** 1,286 字节的 `traffic.jsonl` 默认一页读完，完整 CLI 输出 436 个 token。每次限 400 个后分成两页，共用 505 个。每翻一页都会重复版本、偏移和游标等信息。只要少数字段时先筛选，明确有单次上限时再加 `--max-tokens`。[全文记录](examples/full-read-v0.7.1.json) · [400 token 复测](examples/bounded-400-v0.7.1.json)

<details>
<summary><strong>每页同时限制字节和 token，超长的单条记录如何接着读？</strong></summary>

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

### 一条记录超过一页，也能接着读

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

</details>

<details>
<summary><strong>CLI、Skill 和 MCP 各自的接入成本</strong></summary>

| v0.9.8 入口 | 实测 | 适合的任务 |
| --- | ---: | --- |
| `help --agent` | **498 token** | 20 条命令模板 |
| `SKILL.md` | **689 token** | 选择工具、核对进度、审批与恢复 |
| `--tools read` | **630 token** | 只按位置读取 |
| `--tools read,search` | **1163 token** | 在文件中定位，再回读原文 |
| 默认 MCP | **2319 token** | 五个只读工具 |
| 加 `--write-root out` | **2960 token** | 允许在指定目录新建 |
| 再加 `--allow-edit` | **4041 token** | 开放全部七个常规工具 |
| 编辑授权下只选 `--tools edit` | **996 token** | 只用 `io_edit` 预览、提交并核验 |
| 授权创建并配置回执后选 `--tools write,status` | **864 token** | 新建并在断线后查询 |

用 `o200k_base` 统计，前两行按完整文本计算，MCP 各行只统计紧凑 JSON 的 `tools` 数组。每行是独立选项。按需启用 `io_pipeline` 时，只搭配搜索的单个流水线工具定义为 500 token，搭配查询、搜索、写入和比较时为 702 token。会话说明、协议和客户端处理另计。[v0.9.8 快照](examples/agent-interface-v0.9.8.json) · [v0.9.7 快照](examples/agent-interface-v0.9.7.json) · [v0.9.6 快照](examples/agent-interface-v0.9.6.json) · [v0.9.5 快照](examples/agent-interface-v0.9.5.json) · [Agent 速查](llms.txt)

</details>

<details>
<summary><strong>导出 128 MiB，再按原始选区逐字节比较</strong></summary>

**换成大文件，模型需要读多少？** 这组独立实测把回执上限设为 256 token。每轮导出后都从原件回读 8,192 段，核对每一个字节，再用独立的 SHA-256 校验整份输出。6 轮的 CLI 回执为 184–194 token，不含请求和工具定义。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/pipeline.mobile.zh-CN.svg">
  <img src="docs/assets/pipeline.zh-CN.svg" width="100%" alt="从 256 MiB JSONL 中选出 8,192 个区间，原样导出 128 MiB 并回读原文核验。CLI 回执中位数 189 个 token。">
</picture>
</p>

</details>

<details>
<summary><strong>会更快吗？对照 Python、jq、rg，按任务算调用次数和耗时</strong></summary>

以下为 v0.9.5-dev.1 开发版的固定基准快照。

| 同一任务的 CLI 耗时中位数（毫秒） | SpanPaw | Python | jq 或 ripgrep |
| --- | ---: | ---: | ---: |
| 8 MiB JSONL，筛选 5xx，导出两份并逐字节互比 | 74.1 | 264.4 | — |
| 8 MiB JSONL，筛选 `/http/status`，导出后重新计数 | 39.7 | 196.8 | jq 469.6 |
| 8 MiB 日志，筛选 `ERROR` 并重新计数 | 30.8 | 85.7 | rg 31.8 |
| 8 MiB 日志，导出两份 512 KiB 的命中行，逐字节互比 | 33.7 | 107.8 | rg + Python 38.8 |
| 8 MiB JSONL，导出 4 MiB，回读原件逐字节核对 | 35.5 | 93.7（复用偏移） | — |

Windows x64，CLI 每次启动新进程。前 4 项各 11 轮，最后一项 5 轮。每轮独立核验结果。**为什么能少读？** 8 MiB 日志只筛选一次，两份副本沿用同一份引用。常驻 MCP 的进程读取量约 **9.0 MiB**，包括回读两份副本的 1 MiB。要求回读原件时，程序会重新打开源文件。计数器包括缓存和管道流量。

两份导出并比较的任务从 3 次工具调用减到 1 次，**少用 148 个 token**。只导出一次时，多写计划要多花 34 个 token。 [用历史样例调整次数和工具定义成本](showcase.html#cost-section) · [给 Agent 做三道实操题](docs/agent-trials.md)

| 8 MiB 文件，分步调用 → 流水线 | MCP 调用 | 请求和回复合计 token | 工具耗时中位数（毫秒） |
| --- | ---: | ---: | ---: |
| 仅筛选并导出 | 1 → 1 | 121 → 155 | 9.4 → 10.1 |
| 导出后重新计数 | 2 → 1 | 187 → 138 | 56.6 → 56.4 |
| 导出两份并比较 | 3 → 1 | 323 → 175 | 94.0 → 59.0 |
| 筛选日志再核对条数 | 2 → 1 | 188 → 135 | 16.8 → 18.6 |
| 按嵌套字段筛选并重新计数 | 2 → 1 | 198 → 144 | 29.8 → 30.0 |
| 日志导出两份并比较 | 3 → 1 | 314 → 166 | 23.5 → 20.3 |

常驻 MCP 每项 11 轮，不含模型推理。**减少往返不能保证缩短工具耗时。** 两份 JSONL 导出时，分步直接复制第一份结果，流水线复用原始选区。只需一份导出时，直接用 `write --where`。

在 v0.9.5-dev.1 的实测中，启用 `--write-root out --tools query,search,write,diff,pipeline --structured-only` 时，`io_pipeline` 的工具定义为 591 token。按两份导出每次少用 148 token 算，如果定义只加载一次，第 4 次同类任务能抵消这项成本。引用在调用结束时失效。**失败即停，已写入的文件保留**，重试前先看 `committed`。[方法及原始结果](docs/benchmarks.md#v095) · [权限和预算](docs/pipeline.zh-CN.md)

</details>

### 完成同一个任务要多久？

**同一任务，和常用工具对照。** Windows x64，耗时为毫秒中位数。常驻 MCP 含本地通信和解析。下表标出测试版本，开发版计时来自记录在案的构建，当前帮助和 Skill 的成本单独测量。

**一次扫描能省多少读取？** 下面两项分别核对每个条件的精确计数，允许同一行计入多组。CLI 列计入进程启动。最后一列只列 SpanPaw 常驻 MCP 的进程读取量，包含管道和缓存，不能推算物理磁盘流量。

| v0.9.5-dev.1 · 11 轮中位数 | SpanPaw CLI | 其他 CLI | MCP 分次 → 同一计划 |
| --- | ---: | ---: | ---: |
| 8 MiB JSONL，失败、其中来自 Web、响应慢、既失败又慢 | 28.17 ms | DuckDB 100.63 ms · jq 836.30 ms | 32 → 8 MiB |
| 16 MiB 日志，分别统计 `ERROR`、`ERR`、`INFO`、`WARN` 的命中行 | 30.85 ms | ripgrep 每词一次，合计 105.57 ms | 64 → 16 MiB |

DuckDB 用一条 SQL，jq 用一次 `reduce`。ripgrep 此处启动四次以得到四个独立行数。只关心任一词是否出现时，一个多模式搜索就够了。单字段分组优先用 `query --count-by`。[复现实验](docs/benchmarks.md#v095) · [原始数据](examples/scaling-v0.9.5-dev.1.json)

| 实际任务 | SpanPaw | 对照 | 测试版本 |
| --- | ---: | ---: | --- |
| 五种文件定位 13 处命中 | MCP **2.20** | 常驻 Python 10.04 | v0.7.1 |
| 25,000 行 Excel 取最后一条 | CLI **30.78** | openpyxl 345.31 | v0.7.1 |
| 160 页 PDF 取第 90 页 | CLI **13.38** | pdftotext 13.98 | v0.7.1 |
| 一张 JPEG 查宽高 | MCP 0.55 | WIC **0.10** | v0.7.1 |
| Excel 改一格，含查版本 | MCP **128.68** | openpyxl 783.12 | v0.9.5-dev.1 |
| 32 MiB 日志暂存追加 100 字节，含查版本 | MCP 53.53 | 原生追加并刷新 **3.96** | v0.9.5-dev.1 |
| 1 GiB 日志直接追加 100 字节，已知版本 | MCP 6.24 | Python 追加并同步 **4.26** | [v0.9.5](docs/benchmarks.md#large-io) |
| 1 GiB 日志读取 12 KiB 增量 | MCP 检查点 1.24 | Python 已知偏移 **0.22** | [v0.9.5](docs/benchmarks.md#large-io) |
| 1 GiB 文件修改 10 字节，NTFS 暂存替换 | MCP **1,356.40** | Python 暂存替换 1,517.24 | [v0.9.5](docs/benchmarks.md#large-io) |

**什么时候换工具？** 查一个符号用 `rg`，只取一个 JSON 值用 `jq`，多表关联用 DuckDB。只查图片尺寸优先用原生接口。持续写日志的服务可用原生日志接口。Agent 偶尔追加时，可选[带版本保护的直接追加](#log-polling)。

<details>
<summary><strong>我们怎么用 SpanPaw 核对上面这张表？</strong></summary>

在 v0.9.8 仓库或便携包的根目录，直接从随附的两份 v0.9.5-dev.1 基准记录中取数。

```powershell
$r = 'examples/edits-v0.9.5-dev.1.json'
.\spanpaw.exe read $r --path /documents/results/xlsx~1sp_version/including_inspect/p50 --compact
.\spanpaw.exe read $r --path /documents/results/xlsx~1py_stage/total/p50 --compact
```

前两次读取应分别返回 `128.678` 和 `783.1162`。JSON Pointer 中的 `~1` 对应键名里的斜杠。也可以在数组中筛选 64 处修改的那一轮，取出耗时和原始位置。

```powershell
.\spanpaw.exe query examples/scaling-v0.9.5-dev.1.json --array /cases --pointers `
  --where "/job = json_edit_64" --select /rows,/changes,/milliseconds/spanpaw_cli/median `
  --offsets --compact
```

第 9 条记录，125,000 行，64 处修改，CLI 中位数 68.0225 毫秒。

</details>

<details>
<summary><strong>v0.7.1 · Office、PDF、图片和 2 GiB 原始文件</strong></summary>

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

</details>

<details>
<summary><strong>v0.9.5-dev.1 · 八项编辑与完整暂存、预览和备份</strong></summary>

在 4,096,000 字节的文件里，1,000 处各改 14 字节。用一组 `--edits -` 提交，全部相对同一份原件定位，最后只替换一次文件。已符合要求的等长替换可跳过暂存，回执为 `changed:false`、`committed:false`。

| 同一项任务（ms） | 已有版本号 | 先查版本再提交 | 预览后按计划提交 | 标准工具完整暂存 |
| --- | ---: | ---: | ---: | ---: |
| 32 MiB 日志中间等长改 10 B | 45.32 | 50.08 | 126.93 | Python 53.63 |
| 32 MiB 日志追加一行 100 B | 48.86 | 53.53 | 117.41 | Python 59.74 |
| 一批覆盖 1,000 个独立位置 | 17.15 | 22.87 | 41.72 | Python 33.77 |
| 精确替换 1,000 个同名标记 | 13.39 | 20.10 | 35.24 | Python 28.57 |
| 125,000 条 JSON 中改最后一条的状态 | 86.41 | 94.80 | 180.67 | Python 296.41 · jq 1424.49 |
| Excel 第 9,001 行改一格，另表保留公式 | 122.64 | 128.68 | 253.99 | openpyxl 783.12 |
| Word 第 1,801 段改一个标记 | 18.07 | 27.00 | 36.97 | python-docx 67.37 |
| ZIP 中改一个成员，另 16 个内容不变 | 25.74 | 31.34 | 43.09 | zipfile 165.64 |

SpanPaw 使用常驻 MCP，包含本地请求和 JSON 回执。Python 库已加载，jq 含启动。对照组写入临时文件、刷新并替换。32 MiB 日志每项 11 轮，其余每项 7 轮，取中位数。逐轮独立检查文件哈希或用其他阅读器验证内容。JSON 还检查未改动处的空格和 `1.2300` 写法。

**需要审查和恢复时**，这 1,000 处修改加预览、按计划提交、备份和差异检查共 60.18 毫秒，分两次调用，不计人工审核时间。一次预览不会改变文件。可先运行[提取 JSON 的计划](examples/verified-json.json)，再用[编辑预览](examples/preview-edits.json)查看两处修改。

**替换前先看是否真的需要改。** 两个 32 MiB 文件完全相同时，带目标版本的 `write --mode replace` 会比完全部字节，跳过写入。CLI 为 38.15 毫秒，GNU `cmp -s` 为 107.24 毫秒。仅末尾变化时，常驻 MCP 已有版本用时 54.95 毫秒，常驻 Python 逐块比较再完整暂存用时 96.73 毫秒。两者都刷新并替换。中间才出现差异时，SpanPaw 仍可能重读前缀。[传输实测](examples/edits-v0.9.5-dev.1.json)

**v0.9.5-dev.1 的默认暂存追加。** 32 MiB 样例中，Win32 追加并刷新为 3.96 毫秒，原位改 10 字节并刷新为 3.69 毫秒。直接写入中断时可能留下部分内容。默认追加仍暂存完整结果。新选项另见 [v0.9.5 直接追加](docs/benchmarks.md#large-io)。另用 [1 GiB 日志单轮复核](examples/edits-1g-v0.9.5-dev.1.json)，追加 100 字节仍要写约 1 GiB，已有版本时用时 2,223.11 毫秒，原生追加并刷新为 4.65 毫秒。单轮只说明当次开销。[完整对照](docs/benchmarks.md#v095)

</details>

<details>
<summary><strong>v0.9.5-dev.1 · JSON 翻页内存、多文件与并发请求</strong></summary>

### 只想翻几页 JSON，需要在内存里留一整份吗？

同一份 24 MiB JSON，按页取出 `id` 和 `status`。Python 把整个对象保留在内存里。SpanPaw 在第一页完整验证，后续用同一 MCP 会话签发的游标和文件信息定位，不缓存整份对象。

| 读取范围 | MCP 总耗时（ms） | Python 总耗时（ms） | MCP 峰值（MiB） | Python 峰值（MiB） |
| --- | ---: | ---: | ---: | ---: |
| 100 页 × 1 条 | 79.95 | 102.65 | 31.9 | 84.0 |
| 100 页 × 20 条 | 89.11 | 109.63 | 31.8 | 84.0 |
| 96 页 × 256 条 | 158.41 | 189.85 | 31.9 | 83.9 |

取前 2,000 条时，首页用时 29.04 对 93.08 毫秒。**翻下一页时 Python 更快**，中位数 0.14 毫秒，SpanPaw 为 0.55 毫秒。需要回到原文可加 `offsets:true`，全量 174.57 毫秒，逐条核对了 24,576 个字节区间。每种方式跑 9 组，峰值为进程工作集中位数。

### 一次给出一组文件，哪种调用更合适？

| 同一任务（ms） | SpanPaw CLI | Python CLI | ripgrep CLI | SpanPaw MCP | 常驻 Python |
| --- | ---: | ---: | ---: | ---: | ---: |
| 读完 64 份 1 KiB 文本 | 24.96 | 59.09 | — | 9.74 | 8.71 |
| 16 份 4 MiB 日志，逐份统计错误行 | 20.44 | 197.19 | 18.24 | 6.52 | 148.00 |

21 轮中位数。CLI 含进程启动，常驻组含本地请求和回复。统计按行，重复出现 `ERROR` 的一行只算一次，零命中文件也要返回。**临时搜一次用 ripgrep 很合适**。已有常驻 MCP 时，可以一批取回每个文件的状态、版本和计数。[分页和批量测法、P95 与 P99](docs/benchmarks.md#v095)

### 日志还在扫，配置要等多久？

先提交 32 MiB 日志的精确计数，紧接着读 1 KiB 配置。SpanPaw 用 `io_read` 的 `lines` 加 `packed:true`。按请求 ID 接收回复。每轮核对解出的配置内容和 8,192 条命中行。

| 两个请求一起发（ms） | 配置先返回 | 配置中位数 | 配置 P95 | 配置 P99 | 两项完成中位数 |
| --- | ---: | ---: | ---: | ---: | ---: |
| SpanPaw MCP 默认串行 | 0/101 | 13.42 | 16.91 | 18.19 | 13.42 |
| SpanPaw MCP `--parallel-reads` | 101/101 | 0.72 | 0.92 | 1.13 | 12.99 |
| 常驻 Python 线程池 | 101/101 | 0.48 | 1.08 | 1.38 | 71.65 |
| 常驻 Python + ripgrep | 101/101 | 0.55 | 0.67 | 0.81 | 34.07 |

每组 101 轮。只读 MCP 的 `--parallel-reads` 可以让小读取和长调用重叠。Python 取配置的中位数更低，SpanPaw 在这组测试中更早完成两项任务。[测量方法与原始记录](docs/benchmarks.md#v095)

</details>

<details>
<summary><strong>开启流水线的开销和首次独立回读</strong></summary>

### 开启流水线，会拖慢普通搜索吗？

v0.9.5-dev.1 · 这组测试在两个只读 MCP 服务上发送相同搜索。一个只开放 `search`，另一个开放 `search,pipeline`。A 组先启动后者，B 组调换启动和测试顺序。每项预热 5 轮后交错测量 101 轮，表中为毫秒中位数。直调列表示每个文件单独调用一次，计划和批量都只调用一次。

| 逐文件统计命中行 | 直调，未开启 | 直调，已开启 | 计数计划 | 批量，未开 / 已开 | ripgrep CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 KiB · A | 0.597 | 0.569 | 0.782 | — | 10.598 |
| 4 MiB · A | 1.813 | 1.700 | 1.943 | — | 13.461 |
| 16 × 4 MiB · A | 30.980 | 30.120 | 7.919 | 5.910 / 5.983 | 17.790 |
| 16 × 4 MiB · B | 30.899 | 30.891 | 7.987 | 5.987 / 5.871 | 17.231 |
| 4 MiB · B | 1.721 | 1.602 | 1.823 | — | 13.426 |
| 1 KiB · B | 0.565 | 0.511 | 0.718 | — | 10.258 |

**一次小搜索用直调，同样的条件查多个文件优先用批量。** 开启流水线工具后，直调的中位数没有升高。独立计数可以并行，16 文件的计划保留了逐步引用和断言的选择。A 组请求和结构化回复合计，16 次直调 1100 token，单次计划 946，批量 766。`--tools search,pipeline --structured-only` 中的 `io_pipeline` 定义另占 395 token。各组逐文件核对命中行数，SpanPaw 还核对版本。ripgrep 列含启动开销。

```console
spanpaw --root examples search traffic.jsonl jobs.csv --contains failed --count --compact
```

[原始记录](examples/routes-v0.9.5-dev.1.json) · [实验方法](docs/benchmarks.md#v095)

### v0.9.5-dev.1 · 下一步能立刻读到文件吗？

每格为 **收到回执 / 测试端重新打开并读完全部输出**，单位毫秒，11 轮中位数。第二个数从同一起点计时，由测试端打开文件并读到末尾。两份导出就读两份。随后再逐字节核验。操作系统缓存、杀毒软件等都可能影响首次打开，数字不能证明断电后数据一定留存。

| 8 MiB JSONL | CLI 分步 | CLI 计划 | MCP 分步 | MCP 计划 | 常驻 Python |
| --- | ---: | ---: | ---: | ---: | ---: |
| 只导出 | 24.07 / 63.24 | 24.95 / 62.79 | 9.40 / 55.55 | 10.06 / 55.87 | 111.87 / 155.99 |
| 再核对条数 | 55.10 / 55.41 | 65.44 / 65.69 | 56.60 / 56.88 | 56.37 / 56.59 | 162.22 / 162.59 |
| 两份再比较 | 103.66 / 104.18 | 74.10 / 74.63 | 93.95 / 94.37 | 59.04 / 59.47 | 201.78 / 202.65 |

</details>

<details>
<summary><strong>v0.9.5-dev.1 · 宽表、密集命中和批量修改</strong></summary>

以下各项均为 11 轮中位数，单位毫秒。CLI 含启动开销，MCP 和 Python 在常驻进程里运行。每种方法都要通过同一份结果检查。

**按服务统计失败请求。** 65,536 条记录中有 32,768 条符合 `status >= 500`，分属 8 个服务。CSV 只取首尾两列，跳过的字段仍要正确识别引号和跨行内容。

| 按服务分组 | SpanPaw CLI | SpanPaw MCP | 常驻 Python | DuckDB CLI | jq CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| 128 列 CSV | 37.36 | 22.29 | 680.00 | 202.33 | — |
| JSONL | 24.40 | 9.58 | 144.82 | 94.49 | 610.22 |
| JSON 数组 | 50.29 | 34.47 | 68.86 | 99.42 | 628.54 |

**一行里出现两次错误，应该计几次？** 这组 524,288 行的日志里，每条命中行都有两个 `ERROR`。按行只算一次。这里只做一个动作，最后两列可以直接看出把单步任务写成计划的开销。

| 16 MiB 日志 | SpanPaw CLI | rg CLI | 常驻 Python | MCP 直调 | MCP 计划 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 每 2 行命中 1 行 | 24.13 | 29.17 | 171.98 | 9.79 | 10.68 |
| 每 256 行命中 1 行 | 20.85 | 21.13 | 164.98 | 6.53 | 6.93 |

**修改大型 JSON。** 同一份 125,000 条记录的紧凑 JSON，按原始坐标一次改 1 处或 64 处，写到新文件。每格仍是回执 / 重新读完的时间。四种方法必须保留输入且输出完全一致，文件发布及失败恢复能力有差异。

| 写出 JSON 新副本 | SpanPaw CLI | SpanPaw MCP | 常驻 Python | jq CLI |
| --- | ---: | ---: | ---: | ---: |
| 改 1 处 | 69.80 / 83.26 | 54.82 / 72.73 | 222.41 / 241.52 | 1303.86 / 1317.89 |
| 改 64 处 | 68.02 / 78.02 | 44.61 / 57.03 | 212.32 / 227.46 | 1270.15 / 1282.84 |

[原始数据](examples/scaling-v0.9.5-dev.1.json) · [复验方法](docs/benchmarks.md#v095)

</details>

<details>
<summary><strong>v0.8 开发版 · 缩略图、像素误差和再次打开</strong></summary>

每格为毫秒中位数。前三列每次都解码并生成缩略图，21 轮，最长边为 480 px。SpanPaw 和 Windows WIC 包含进程间传输，Pillow 在进程内运行。最后一列为 19 轮重复请求，可复用的图片会重新读取并比对来源。超过 4 MiB 的原图不进入这项缓存。不同编码器会生成不同的图像字节，已检查尺寸、方向、元数据和像素误差。

| 480 px 缩略图 | MCP 无缓存 | WIC | Pillow | MCP 同图复用 |
| --- | ---: | ---: | ---: | ---: |
| 2 MP JPEG | 11.64 | 4.17 | 12.67 | 0.44 |
| 12 MP JPEG | 25.66 | 13.81 | 27.63 | 0.78 |
| 12 MP JPEG 4∶4∶4 | 91.16 | 74.49 | 82.44 | 86.22 |
| 2 MP PNG | 21.47 | 36.38 | 33.81 | 1.86 |
| 封面 PNG | 15.23 | 24.23 | 29.86 | 1.11 |

在本次 12 MP JPEG 样例中，WIC 首次预览更快。以定向校正并用 Lanczos 缩放的参考图为准，平均像素绝对误差为 SpanPaw 1.31、WIC 2.03。两份缩略图分别为 33,379 和 22,377 字节。

**只要宽高时**，下面用 81 轮比较。WIC 返回尺寸，SpanPaw 随每个文件返回版本和读取状态。

| 只读尺寸 | SpanPaw MCP | WIC |
| --- | ---: | ---: |
| 1 张 JPEG | 0.30 | 0.16 |
| 64 张 JPEG | 4.52 | 3.00 |

[图片耗时及像素误差](examples/previews-v0.8.0-dev.1.json) · [测试条件](docs/benchmarks.md#preview-cost)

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

## 复验和反馈

普通使用无需 Python。复验这份源码中的示例需要 Python 3.11+ 和 Rust。在项目根目录执行，写入测试只改临时副本。

```powershell
cargo build --release --locked
$sp = '.\target\release\spanpaw.exe'
python -B tools/check_reference.py $sp
python -B tools/check_entrypoints.py $sp
python -B tools/check_skill.py $sp
```

`check_reference.py` 对照 CLI 和 MCP 实际接口，检查双语命令表、参数表和首页功能覆盖。`check_entrypoints.py` 复验入门示例、原始数据和入口指纹。给它传入 v0.8.0 的程序并加 `--published` 可单独检查共用示例。安装 `tiktoken` 和 `openpyxl` 后可加 `--tokens --office` 独立核对。`--rg` 可指定 ripgrep 程序路径复查命中行。`check_skill.py` 逐个执行 Skill 示例，并核对首页标注的数量。

查看[测试条件和原始记录](docs/benchmarks.md)或[中文指南](docs/guide.zh-CN.md)。欢迎提供去掉隐私的最小样例、期望结果和 `--version`。请按[安全说明](SECURITY.md)报告敏感问题。

## 许可

从 0.3.1 起，SpanPaw 的源代码和原创文档采用 [MIT + NO CLAUDE（MITNC-1.0）](LICENSE)。这是一份源码可用许可。第 2 条列出的 Anthropic 及相关主体不获授权。其他使用者可依许可商用、修改和分发，分发时须保留版权与许可声明并延续第 2 条的限制。

独立用户可以为自己的非 Anthropic 目的选择工具或服务。这不会授予 Anthropic 保留、训练、评测或以其他方式使用本项目的权利。完整条款以 [LICENSE](LICENSE) 为准。

第三方组件及素材保留各自的许可。代码许可不授予封面角色的使用权。分发包中的 `notices` 目录包含依赖声明。
