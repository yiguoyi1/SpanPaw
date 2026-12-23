# SpanPaw 0.6.1 使用指南

[English](guide.md) · [项目首页](../README.md) · [常用工具实测](tool-comparison.zh-CN.md)

`spanpaw` 将文件、目录和标准流交给同一套 Rust 代码处理。CLI 每次执行一个操作。MCP 在一个常驻进程中逐条处理请求。运行时无需模型密钥、外部服务或 Python 环境。

## 核对文档里的单位、编号和公式

以下修复已包含在 [v0.6.1 预览版](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.6.1)。升级后用 `spanpaw --version` 确认显示 `spanpaw 0.6.1`。为 MCP 客户端更新程序路径或重新安装 MCPB，再重启服务。请重新读取此前受影响的文件。

- **PDF** · 标准 Type 1 Symbol 字体缺少编码、Unicode 映射和字体描述符时，按内置字符表提取。示例中的 `5 µm` 与普通字体的 `5 mm` 分别命中自己的页。默认映射用 `µ`（U+00B5）。文档显式指定的 `μ`（U+03BC）会保留，两种写法在精确搜索时有区别。`exact` 说明命中页统计已完成，关键数值仍应与原页面核对。
- **PDF 内嵌文字块** · 按 `Do` 指令的绘制顺序读取 Form XObject，支持嵌套和重复绘制。第 1 页直接写 `RESULT 1248`，第 2 页通过文字块绘制相同内容时，搜 `1248` 会命中两页。同页重复绘制仍按一页计数。未调用的资源和图片像素不参与文字搜索。每页最多嵌套 32 层、调用 16,384 次，按调用累计的文字块内容上限为 32 MiB。循环引用或超限会返回错误和页号。
- **Excel** · 以工作表中看到的 `A_x0001_B` 查询。共享字符串、内联字符串和缓存的字符串公式结果按文本元素还原一次。`_x005F_x0001_` 表示字面文本 `_x0001_`。公式表达式原样保留。
- **Word** · 排版制表位不产生正文字符。正文里的 Tab、行首 Tab 和定位制表符会保留。搜索 Tab 只匹配实际包含该字符的段落。
- **Word 公式** · 正文中的原生公式（OMML）保留 `37.5±0.08 mg/L`、`p<0.001` 等文字。普通分式和上下标按 `(12)/(34)`、`(x)^(2)`、`(A)_(9)` 展开，不求值。矩阵、无分数线的堆叠等暂不支持的结构会让该条公式显示为占位符 U+FFFC，避免把两边的数字拼起来。

正文项的 `math_omitted:true` 提醒你核对原公式。`math_omissions.total` 统计当前选区从续读起点往后受影响的段落数，`math_omissions.paragraphs` 最多列出前 8 个段号。同段多处遗漏只计一次。搜索没有命中时也要看这个字段。受影响的搜索计数返回 `state=partial`、`exact=false`（CLI 退出码 5），只能报告已匹配的段数。用 `read 文件.docx --paragraphs 4` 核对第 4 段的上下文，公式本身请在原文中查看。

## 从 AgentIO 0.3.1 迁移

程序名由 `aio` 改为 `spanpaw`，Windows 使用 `spanpaw.exe`。在新程序所在目录执行 `.\spanpaw.exe mcp --root examples --print-config --client codex`，把 `examples` 换成获准读取的目录。用生成的 `spanpaw` 配置替换该项目原来的 `agentio` 条目，保留其他服务。若原来限制了工具范围，生成配置时也要传入相同的 `--tools` 参数。重新检查写入权限后再重启客户端。`io_read`、`io_query` 等工具名保持不变。

同一根目录下，源文件和选择未变化时，`.\spanpaw.exe next page2.aio` 仍可读取 0.3.1 的书签。新书签使用 `spanpaw_page` 标识，建议保存为 `page2.spanpaw`。旧版程序无法读取新格式。遇到 `STALE_CURSOR` 时从原选择重新开始。

## 五分钟试用

在包含 `spanpaw.exe` 和 `examples` 的目录打开 PowerShell。下文所有路径默认相对于当前目录。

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

```powershell
$src = .\spanpaw.exe inspect examples/build.log | ConvertFrom-Json
.\spanpaw.exe write incident --kind directory
.\spanpaw.exe write incident/context.log --from examples/build.log --lines 3-5 --if-source-version $src.version
.\spanpaw.exe write incident/diagnostic.bin --from examples/diagnostic.bin --expect-bytes 20
```

每次新建独立提交。请使用新目录名重复试验。同名目标会返回 `EXISTS`。如果日志在检查和复制之间发生了可检测的变化，写入 `incident/context.log` 时就会报告版本冲突。

## 选择资源和位置

用 `--root DIR` 指定根目录。CLI 也接受根目录内的绝对路径。`-` 表示标准流，`./-` 表示名为短横线的文件。`inspect -` 只报告能力，不读取输入。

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

```powershell
.\spanpaw.exe read examples/settings.json --path /paths/reports~1daily
.\spanpaw.exe sample examples/traces.jsonl --limit 2
.\spanpaw.exe query examples/metrics.csv --where 'p95_ms >= 200' --where 'region = ap' --select name,p95_ms
.\spanpaw.exe search examples/metrics.csv --view records --contains 'index, compact'
.\spanpaw.exe diff examples/old.conf examples/new.conf --view lines
```

- `sample` 从起点顺序取样。对普通文本，`search` 默认逐行查找区分大小写的字面字符串。记录搜索匹配解码后的字段值。
- `query` 支持 XLSX、CSV、TSV、JSONL 对象和普通 JSON 对象数组。先判断全部 `--where` 条件，再由 `--select` 决定返回哪些字段。有表头时，CSV 和 TSV 的列名须非空且唯一。每条 JSONL 记录须为有效 JSON。
- `diff` 默认按字节比较，也支持按行比较。按位置配对，插入一行可能影响后续所有结果。行比较忽略 LF 和 CRLF 的差异。二进制差异使用 `left_b64` 和 `right_b64`。 比较一个双方都有的字节需要 2 字节扫描额度。跨页分片保持同一范围。若新扫描上限不足以重读原差异段，会返回 `partial`。0.3.0 的字节差异分片游标缺少长度，请从头比较。
- 对比零散的字节差异时用 `diff a.bin b.bin --packed --compact`。`at.offsets` 给出从 0 起算的绝对位置。两侧 Base64 解码后按同一索引逐一对应。例如偏移 `[0,2,4]` 只代表三个字节。遇到连续变化或单侧文件先结束时仍返回 `at.start`、`at.end` 的半开区间。先重组 `fragment` 再解释差异。续读时保留 `--packed`。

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

**按页或段落读取。** `read`、`sample` 和 `search` 对 `.pdf` 默认用 `pages`，对 `.docx` 默认用 `paragraphs`。读取时可以显式选 `--view pages` 或 `--view paragraphs`，也可用上表的范围。编号从 1 开始，两端都包含。`search --count` 统计命中的页数或段落数，同一页内的多次出现计一次。文档位置不对应容器内的字节区间，不能用 `--offsets` 定位。读取全部可提取文字时省略范围并续读到 `done`。对 PDF 或 DOCX 使用 `--full` 得到原始二进制文件。

- `text_only:true` 标明提取范围。PDF 的 `page_count` 是文件页数。`no_text:true` 表示本页未提取到文字。计数或无匹配结果中的 `pages_without_text` 会提示有多少页没有文字可供检索。扫描件、字体映射和多栏排版都会影响结果。没有命中时仍可能需要 OCR 或人工看图。
- Word 读取 `word/document.xml` 中的主文档，包含按顺序出现的表格单元格段落和空段落。`story:"main"` 和 `paragraph_count` 说明范围。页眉页脚、批注、文本框和删除内容不在其中。不会打开 Word 或执行宏。
- 单个 PDF、DOCX 及解压后的主 XML 上限各为 32 MiB，单页或单段文字上限 8 MiB，最多 10,000 页或 200,000 段。加密文档、旧版 `.doc` 和精确排版请用专用工具。选一页也需要解析容器。处理来历不明的文档时使用操作系统隔离。

**按需发送原图。** `inspect` 读取 JPEG、PNG、GIF、WebP 或 BMP 的文件头，报告格式、MIME 类型及存储的宽高。它不校验完整像素，也不应用 EXIF 旋转。只在需要看图且允许共享时用 `read FILE --view image`。CLI 返回一次 `data_b64`，MCP 在 `content` 中传一个图像块，`structuredContent` 只含元数据。客户端和模型需要支持该格式。原图可能包含定位信息，此模式保留原始字节。上限为 6,400 万像素，默认 4 MiB 按含 Base64 的 CLI JSON 加换行计算，超限会报错，不发送半张图。显式 token 限额也以此 JSON 为准，和视觉模型实际计费的图像 token 无对应关系。

**控制视觉输入。** `read photo.jpg --max-edge 480` 校正方向、移除元数据，返回最长边不超过 480 像素的静态预览。参数范围 1–8192，不放大，预算不足时可进一步缩小。`width`、`height`、`image_bytes` 指最终结果，`source_width`、`source_height`、`size_bytes` 指原图。输入上限 32 MiB。预览出错时先看尺寸和回复上限。不要自动升级为原图。

**识别图片和扫描件。** 显式使用 `read photo.jpg --ocr` 或 `read scan.pdf --ocr --pages 2-4`。识别结果会标注 `engine`、`language` 和页码。一次最多处理 8 页，使用原来的范围和 `next` 继续。OCR 可能漏字、误读或影响阅读顺序，空结果不能证明原图没有文字。

- Windows 默认使用系统 OCR 和 PDF 渲染。可设置 `SPANPAW_OCR_LANG` 为已安装的语言，如 `zh-Hans-CN`。语言包缺失时请先安装或选择其他语言。
- 也可以使用本机 Tesseract。把 `SPANPAW_TESSERACT` 设为可信的本地程序绝对路径。PDF 还需将 `SPANPAW_PDFTOPPM` 指向 Poppler 的 pdftoppm。按已安装的语言包设置 `SPANPAW_OCR_LANG`，如 `chi_sim+eng`，必要时设置 `TESSDATA_PREFIX`。这些程序与数据不随包分发。请在启动服务之前配置。MCP 请求不能选择本地可执行文件。

以仓库根目录为 MCP 读取根目录。下面每行是一组独立的 `tools/call` 参数。

```jsonl
{"name":"io_read","arguments":{"resource":"examples/traffic.jsonl","full":true,"compact":true}}
{"name":"io_read","arguments":{"resource":"examples/incident.pdf","pages":"2"}}
{"name":"io_read","arguments":{"resource":"examples/incident.docx","paragraphs":"8-10"}}
{"name":"io_read","arguments":{"resource":"examples/brand/spanpaw-cover.png","view":"image"}}
{"name":"io_search","arguments":{"resource":["examples/incident.docx","examples/incident.pdf","examples/incident.pptx","examples/traffic.xlsx","examples/traffic.jsonl"],"contains":"web","locations":true,"compact":true}}
{"name":"io_read","arguments":{"resource":"examples/incident.zip","member":"reports/traffic.xlsx","cells":"A22:D22"}}
{"name":"io_read","arguments":{"resource":"examples/incident.pptx","slides":"3"}}
{"name":"io_read","arguments":{"resource":"examples/brand/spanpaw-cover.png","max_edge":480}}
```

### 跨文件定位，再读取原文

`inspect`、`read`、`search` 接收 1–64 个本地路径。MCP 使用 `resource` 数组。结果与输入同序，所有子项共用回复限额，默认 32 KiB。普通选项相同，每项单独检查。批量读取没有跨文件快照。若任一项未完成，顶层返回 `partial`。保留已成功的子项，对带 `next` 的项按原条件单独续读，错误项单独处理。协议或整体预算错误可能使整个请求失败。游标、书签、扫描限额、标准流、原图、预览和 OCR 用单文件请求。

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

- **XLSX** 默认读取第一张可见表。即使状态为 `done`，也要检查 `sheet` 和 `sheets_not_scanned`。要查整本工作簿，先列工作表，用 `--sheet` 对需要的表分别发起检索。示例里的 `error_rate` 只在 `Services` 第 1 行，`Requests` 表中没有该列。带 `--sheet` 的调用请单独发给工作簿。`--cells` 使用 A1 坐标，省略空白单元格，保留列字母。使用字段名查询时，第 1 行需要唯一的非空文本表头。`at.row` 和 `--rows` 按实际工作表行号计数，含表头占用的行。`--first` 只表示找到第一条，不能证明后面没有其他匹配。公式只取文件缓存的结果，不计算，可能缺失或过期。日期可表示为序列号。单张表上限 500,000 个单元格、32 MiB 值和每格 8 MiB。
- **PPTX** 使用演示文稿中的顺序，页码包含隐藏页。`--slides` 选择一页或连续区间。只取幻灯片文字及表格，不复原视觉布局、图表和备注。逻辑位置不提供原始字节范围。XLSX 和 PPTX 源文件及单个 XML 部件各限 32 MiB，累计 XML 最多 64 MiB。
- **ZIP** 先列出成员，查看 `readable`。搜索归档本身时匹配名称，指定 `--member` 后只解析该项。支持未加密、非链接的普通存储或 Deflate 成员。JAR、WHL、EPUB 只作为 ZIP 容器。只展开一层，不将路径写到磁盘。`.gz` 的 `inspect` 返回成员名，`query` 或 `search` 自动选择内容。查询成员内部的格式、读取展开后的原始字节时，请显式带上该名称。
- **坐标和限额** 指定成员后，位置以该成员的解压字节为准。不能用作外层文件偏移。无 `--member` 的 `--full` 或 `--bytes` 读取原压缩文件。ZIP 最多 32,768 项。压缩文件和单个展开成员各限 32 MiB。扫描限额计入外层读取和成员展开。直接复制整个归档请用 `write --from`。
- **重复读取** 常驻 MCP 会重新打开文件，逐字节确认源内容后才复用解析结果。会话最多保留 8 项，共 4 MiB 源字节和估计 8 MiB 解析数据。启动前设置 `SPANPAW_NO_CACHE=1` 可关闭解析缓存。它与日志的定位索引分开。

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

### JSON 文档和省略原因

`.ipynb`、`.geojson` 和 `.har` 使用标准 JSON 视图，支持 `--path`、`--array` 和字段发现。不会执行 Notebook、渲染地图或回放网络请求。32 MiB 上限按原文档字节计算，改用 `--view lines` 或 `--view bytes` 可分段读取。JSON 解析不接受注释和尾随逗号。YAML、TOML、JSONC 可按行查看。

若 `truncated=true`，`truncation_reasons` 可能包含 `budget`、`array_limit`、`field_limit`、`path_limit` 或 `depth_limit`。只有 `budget` 可能因增加回复额度而缓解。极小的预算下原因列表可能省略，仍应检查 `truncated`。`coverage=document` 表示检查了这份文档，不保证列出每条路径。

## 先看字段，再决定要传回多少数据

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

- `=`、`==`、`!=` 比较文本，保留编号 `001` 与 `1` 的区别。`<`、`<=`、`>`、`>=` 按十进制数值比较，支持科学计数法。缺字段或非数值无法通过数值条件。
- 对 JSON 用 `===`、`!==` 区分类型。`--where 'ok === false'` 只匹配布尔值。MCP 可直接传 `{"field":"ok","op":"===","value":false}`。允许的比较值是字符串、数字、布尔值和 `null`，等值数字使用十进制比较。
- 默认按字面键名查找，包括点号和斜杠。使用 `--pointers` 后，以 `/` 开头的条件、选列、分组和回执字段按 JSON Pointer 解释。`/a~1b/0/~0ok` 依次取键 `a/b`、下标 0 和键 `~ok`。选列结果以请求的字段名为键。
- 完整的首次扫描在所选非空范围里找不到筛选字段，或匹配行里始终没有请求的输出字段时，返回 `FIELD_NOT_FOUND`。允许个别行缺字段，空范围和不完整的扫描无法证明字段不存在。
- `query file.json` 默认查询根数组。`--array /targets` 指定数组位置并自动选择 JSON 格式。`--rows` 从 1 起算，指向原数组中筛选前的位置。普通 JSON 先完整验证，文档上限 32 MiB，单个查询对象上限 8 MiB。翻页要重新解析文档。流式大数据可使用 JSONL。
- `read --path /targets/1 --offsets` 给出节点在原编码中的字节范围，含字符串引号，不含外围空白、字节序标记或数组分隔符。重复键以最后一个为准。

### 从文件尾找日志

`read --reverse` 和 `search --reverse` 只处理可定位文件的物理行。`at.from_end` 从末行的 1 开始，`at.start` 与 `at.end` 仍从文件开头计字节。`--snippet N` 保留每行第一次命中及左右各至多 N 个 Unicode 标量值。`hit` 是词的位置，`at` 是整行的位置。`truncated` 表示片段省略了正文。与 `--max-scan-bytes` 同用时，开头的编码探测也计入预算。

文件搜索用 `--first --context 1` 可返回命中前后各一行，倒序搜索时也按原文件顺序展示。每侧可选 1 至 50 行，不能与范围或管道同用，上下文最多 8 MiB 解码文本。`context.start` 和 `context.end` 覆盖整段原文，`at` 对应命中行。`--snippet` 只缩短中间一行。扫描预算不足以取得完整窗口时，返回部分结果。

## 只找第一条

```powershell
.\spanpaw.exe search examples/build.log --contains 'error[E0308]' --first --offsets
.\spanpaw.exe query examples/metrics.csv --where 'p95_ms >= 200' --select name,p95_ms --first
```

需要一条例子或确认存在时，用 `--first`。MCP 在 `io_search` 或 `io_query` 中传 `"first":true`。逐行或逐条读取时，匹配后即可停止。管道收到完整且带终止符的命中记录即可返回，缓冲区可能已经预读。普通 JSON 仍会验证整个文档。

响应会带上 `first:true`。此时 `state=done` 且有命中，说明已找到一条，后面仍可能有其他命中或错误。完整查询返回空数组，才能确认指定范围内没有命中。`partial` 无法证明没有命中。首条超长时可能分成多页，续读时保留 `--first`。若还想逐条翻页，请用 `--limit 1`。若要检查唯一性，去掉这两个选项并核对完成状态与项目数。分页为了确认有无下一条，可能扫描到文件末尾。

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
- 已知位置时，`--rows 2-3` 复制 CSV、TSV 或 JSONL 的完整逻辑记录。`--path` 复制任意 JSON 节点，保留缩进、数字和转义写法。也可用 `--array /targets --where 'name = server'` 复制唯一的 JSON 数组对象。
- 这些选择器均要求本地文件来源和新文件目标。`--if-source-version` 约束来源，`--expect-bytes` 校验输出长度，`--max-input-bytes` 限制复制的字节数，`--max-scan-bytes` 限制扫描工作量。检查 `committed` 和 `bytes_written`。条件不满足、扫描触顶或回执放不进预算时，不会提交副本。

**复核原文交付。** 在仓库或便携包根目录运行 `python -B tools/check_handoff.py .\spanpaw.exe`，脚本会在临时目录生成一条 1 MiB、多行、含中文和引号的 CSV 记录。它分别用 CLI、已授权的 MCP 和 Python 保存原始字节，检查回执未包含日志标记，并验证零条命中、多条命中、来源变化、已有目标和回执预算不足。加 `--tokens --rounds 31` 可复测 [参数与回执成本](../examples/handoff-v0.6.0.json)，需要 tiktoken。该测试只检查合成样例中的标记。`--report-fields` 不对文件做脱敏。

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

## 分页和预算

```powershell
$page = .\spanpaw.exe read examples/build.log --limit 2 | ConvertFrom-Json
while ($true) {
    $page.items
    if ($page.state -ne 'more') { break }
    $page = .\spanpaw.exe read examples/build.log --limit 2 --cursor $page.next | ConvertFrom-Json
}
```

此循环适用于示例中的短行。通用客户端还需检查 `fragment` 和 `state`。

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

CLI 在 `state=more` 时才会创建书签，已有路径不会被覆盖。`next` 可显式传 `--save-next page3.spanpaw`，也可调整条数和预算。书签上限 64 KiB，保存路径、筛选条件、限额和游标，可能含敏感信息。只打开受信任的文件并复用原来的读取根目录。标准流不支持书签。MCP 继续使用 `cursor`。

## 写入和管道

`write` 新建文件时，`--from`、`--text`、`--base64` 三选一。`--kind directory` 要求父目录存在且无需内容。文件先在目标目录暂存，校验后独占发布。当前本地后端只开放新建。`--mode replace --if-version V` 会对旧版本返回 `VERSION_CONFLICT`，对匹配版本返回 `UNSUPPORTED`。未实现删除、追加、跨文件事务或断电持久性保证。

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

标准输入写入默认最多 64 MiB，可指定 `--max-input-bytes`。若已知长度，使用 `--expect-bytes`。目标为 `-` 时，标准输出只承载原始数据，失败回执写入标准错误，`--receipt` 可增加成功回执。已发出的字节无法撤回，因此拒绝对标准输出指定来源版本或预期长度。 成功回执在发送前检查预算。按行复制时，单独的 BOM 不算一行，带换行的空行会保留 BOM 和原始换行。

## MCP 接入

**已经用桌面包接入？** 它只读取安装时选择的目录。如果客户端使用 `mcpServers` 配置，可以让 SpanPaw 在本地生成。在包含 `spanpaw.exe` 和 `examples` 的目录运行下面这条命令。

```powershell
.\spanpaw.exe mcp --root examples --print-config
```

把输出中的 `spanpaw` 条目合并进客户端的 `mcpServers`，保留原有服务。命令会检查目录并自动填入程序和目录的绝对路径，仅打印 JSON。客户端可能从其他工作目录启动。绝对路径能定位此程序和获准读取的目录，避免同名相对路径指向别处。生成的配置留在本机，公开示例请写成相对路径命令。移动安装位置后请重新生成。macOS 和 Linux 可用 `./target/release/spanpaw mcp --root examples --print-config`。

默认提供五个只读工具。只选择愿意交给客户端的文件夹和字段。已用官方 Python 客户端验证 MCP `2026-07-28` 的直接发现和 `2025-11-25` 的旧版握手。

`--print-config --client codex` 输出 [Codex TOML](https://developers.openai.com/codex/config-reference)，`--client vscode` 输出 [VS Code 的 servers](https://code.visualstudio.com/docs/agents/reference/mcp-configuration)，`--client claude` 输出 [Claude 的 mcpServers](https://code.claude.com/docs/en/mcp)。只打印，不改配置。

便携包内的 `.agents/skills/query-local-files` 供 Codex 在当前项目内发现，普通 `skills` 目录供手动安装。初次打开时请确认信任该副本。命令 `python -B tools/check_codex.py .` 用隔离的临时项目和客户端配置验证发现结果，需要 Python 3.11+ 和本机 Codex CLI，不发起模型对话。

加 `--exercise` 后，脚本会通过 Codex 显式调用全部五个只读工具。在临时只读会话里，核对全文、PDF、Word、图片原图和预览、工作表、幻灯片、压缩包、13 个跨文件命中位置和 3 个字节差异。24 条请求应有 6 次 5xx。该测试不发起模型对话，不能据此判断模型是否会主动选用工具。

`--tools inspect,query` 同时限制工具列表和允许的调用。指定名单且允许写入时，必须同时列出 `write` 并给出 `--write-root`。仅当客户端已能直接读取 `structuredContent` 时启用 `--structured-only`，它会省去兼容文本，原图仍通过 `content` 的图像块交付。默认保留[兼容文本](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)。

```json
{"name":"io_query","arguments":{"resource":"traffic.jsonl","where":["/http/status >= 500"],"pointers":true,"count_by":"service","limit":2,"compact":true}}
```

若需要新建文件，先创建 `examples/out`，再把 `--write-root out` 加入上述命令，重新生成配置并重启服务。

MCP 路径始终相对于读取根目录，不能使用 `-`。启用写入后，`io_write` 仅能在指定子目录中新建。内联内容解码后最多 64 KiB，大文件请使用 `from`。一次 `tools/call` 的参数示例如下。

```json
{"name":"io_read","arguments":{"resource":"build.log","view":"lines","range":{"first":3,"last":5},"max_bytes":512}}
```

优先读取 `structuredContent`。兼容文本块包含同样的紧凑 JSON。预算只计算一份 SpanPaw 响应，MCP 包装和重复文本会另外占用上下文。`io_query` 接受 `"where":[{"field":"ms","op":">=","value":200}],"select":["service","ms"]`。

有新建权限时，可直接完成一次筛选和本地摘录。`resource` 仍相对于读取根目录。

```json
{"name":"io_write","arguments":{"resource":"out/failed.txt","from":"jobs.csv","where":["status = failed"],"report_fields":["job","code"]}}
```

给 `io_read`、`io_search` 或 `io_query` 加上 `"offsets":true`，即可取得行或记录的原始字节范围。例如先只查询运行编号，再将返回的区间、版本号和长度分别传给 `io_write` 的 `bytes`、`if_source_version` 和 `expect_bytes`。

```json
{"name":"io_query","arguments":{"resource":"events.csv","where":["stage = build"],"select":["run"],"offsets":true,"max_bytes":512}}
```

**重复读取。** 对至少 1 MiB 的文件，常驻服务可以在内存中记住已验证的行或记录位置。后续按范围读取时，可直接跳到附近。索引只存坐标，不保存原文。每次操作仍重新打开来源并检查版本。物理行、CSV、TSV、JSONL 和不同编码分别记录。最多保留 8 份索引，每份最多 2048 个位置，坐标合计上限 256 KiB。退出服务后清空。

首次扫描仍要读数据。再次搜索也可能需要扫描整个文件。单次 CLI、标准流、游标续读和指定 `max_scan_bytes` 的读取不使用这份索引。按行传输需提供 `if_source_version` 才能复用。已知字节范围时，可以直接使用 `bytes`。

<details>
<summary>对照 CLI 命令和 MCP 工具</summary>

- `inspect` → `io_inspect`　检查资源、视图和版本
- `read` / `sample` → `io_read`　读取指定范围或样本
- `search` → `io_search`　查找字面字符串
- `query` → `io_query`　筛选和统计 XLSX、CSV、TSV、JSONL 和 JSON 对象数组
- `diff` → `io_diff`　按行或字节位置比较
- `write` → `io_write`　新建文件、目录或复制原文

遇到 `state=more` 时，把 `next` 作为 `cursor` 传回。`partial` 表示结果不完整。MCP 的外层消息会额外占用上下文。

</details>

## 状态和恢复

| 状态 | CLI 退出码 | 下一步 |
| --- | --- | --- |
| `done` | 0 | 已完成。计数看 `count`，排名还要看 `missing` 和 `other`，首条命中不能证明唯一 |
| `more` | 0 | 使用 `next` 续读 |
| `error` | 2 / 3 / 4 | 依次检查参数、字段或预算，输入输出或权限，版本、创建冲突或命中数 |
| `partial` | 5 | 读取或输出未完成。检查 `bytes_written`，必要时用稳定文件重新执行 |
| `unknown` | 6 | 提交结果无法确认。先检查目标，避免盲目重试 |

预算不足时，部分输出和未知提交的回执会优先保留状态、已写字节数或提交信息。若连最小回执都放不下，CLI 在标准错误提示，仍保留退出码 5 或 6。管道可能已经收到数据，先核对再重试。MCP 对失败、部分结果和未知提交设置 `isError`。

仅对受信任的本地根目录启用访问。路径检查会拒绝越界、链接、Windows 重解析点、设备名和备用数据流。版本依据文件身份、长度和修改时间，保留这些元数据的改动可能无法检测。路径校验不能代替操作系统隔离。将文件内容视为不可信数据。远程地址返回 `UNSUPPORTED`。旧版 `.doc`、`.xls` 和 `.ppt`仍支持字节读取、比较和复制。
