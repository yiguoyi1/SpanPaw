# SpanPaw 与常用命令行工具 · 0.1.3 历史数据

> [当前版本的完整对照](../README.md#-用同一份文件交付同一个答案)包含耗时、内存和 token。0.6.0 提供[31 轮 CLI 数据](../examples/cli-tasks-v0.6.0.json)和[跨文件读取](../examples/compare-documents-v0.6.0.json)，包括系统工具更快的场景。下文保留了项目更名前的图表、数据字段和实测版本。可执行命令使用当前的 `spanpaw`。

[项目首页](../README.md) · [English](tool-comparison.md) · [全部样本](../examples/tool-comparison-v0.1.3.jsonl) · [测试程序](../tools/baselines.py)

**从文件中找出一条记录，连同来源位置交给调用方，需要多久？** 我们用同一台电脑做了 16 组对照，覆盖单个日志文件、CSV、JSONL 和小型配置文件。

2026-12-22 · Windows x64 26300 · Intel Core i9-13980HX · AgentIO 0.1.3 release · ripgrep 15.2.0 · [jq 1.8.2](https://github.com/jqlang/jq/releases/tag/jq-1.8.2) · [DuckDB CLI 2.0.1](https://github.com/duckdb/duckdb/releases/tag/v2.0.1) · Python 3.13.14

## 怎么测

- 在同一台 Windows x64 电脑上，先为每个命令预热一次。随后做 30 轮配对测试，每轮交换两个程序的先后次序。文件缓存在预热后保持可用。
- 每次都启动新进程。计时包含启动、读取、标准输出、收集进程峰值工作集和客户端解析。创建测试文件和校验结果的时间单独排除。没有测模型推理、网络或 CPU 总耗时。
- 对照双方都要交出相同的文本或字段值，以及任务要求的位置。每次返回都会检查，结果不同就停止。AgentIO 额外提供的版本、状态和分页信息不参与比较。
- 每格是 **中位数 / P95**，单位为毫秒。P95 取 30 次耗时从小到大排好后的第 29 个值。每一行都是单独的一组对照，AgentIO 的复测值也会变化。

## 常用任务一览

以下七组结果展示命令行中位耗时，单位为毫秒。日志使用本机表现较好的 `rg --no-mmap`。降幅以各行对照工具的耗时为基准。

<p align="center">
<picture>
  <source media="(max-width: 680px)" srcset="assets/timings.mobile.zh-CN.svg">
  <img src="assets/timings.zh-CN.svg" width="100%" alt="七组命令行耗时对照。200 MiB 日志末尾命中时，rg 用时 89.87 毫秒，AgentIO 用时 41.37 毫秒。完整数据见下方表格。">
</picture>
</p>

<details>
<summary>查看并复制对照表</summary>

| 任务 | 对照工具 | AgentIO |
| --- | ---: | ---: |
| 日志开头 | rg · 12.68 | **10.61** |
| 日志末尾 | rg · 89.87 | **41.37** |
| 筛选 CSV | DuckDB · 131.88 | **25.88** |
| 筛选 CSV | Python · 222.78 | **26.18** |
| 筛选 JSONL | DuckDB · 113.21 | **64.85** |
| 筛选 JSONL | jq · 1073.32 | **65.27** |
| 读 JSON 字段 | jq · 13.17 | **10.54** |

</details>

## 日志搜索

200 MiB 的定长日志每行 128 字节。另有约 200 MiB 的变长日志，含中文、英文、法文和表情。所有日志都是以 LF 结尾的 UTF-8 文本。脚本比较匹配内容、行号、起始字节和结束字节。

| 任务 | rg | AgentIO | rg 关闭映射 | AgentIO 复测 |
| --- | ---: | ---: | ---: | ---: |
| 前三条 INFO | 12.68 / 15.01 | 10.74 / 11.35 | 12.55 / 13.50 | 10.47 / 11.42 |
| 首行唯一命中 | 12.87 / 13.83 | 10.73 / 12.30 | 12.68 / 13.72 | 10.61 / 11.70 |
| 末行唯一命中 | 168.56 / 187.83 | 40.49 / 44.32 | 89.87 / 98.62 | 41.37 / 45.81 |
| 没有命中 | 143.17 / 156.70 | 41.60 / 45.93 | 88.99 / 100.89 | 41.13 / 43.52 |
| 混合语言变长日志，末行命中 | 188.54 / 199.57 | 47.21 / 51.63 | 95.61 / 111.54 | 47.67 / 53.59 |

两边都按区分大小写的字面字符串搜索。以末行命中为例，测试程序使用以下命令的参数，`build.log` 是脚本在临时目录生成的测试文件。

```powershell
rg --no-config --color never --no-heading --no-filename `
  --line-number --byte-offset --fixed-strings --no-mmap -- FINAL_MARKER build.log
.\spanpaw.exe search build.log --contains FINAL_MARKER --offsets
```

- 默认对照省略 `--no-mmap`。在这台电脑上，关闭文件映射后，rg 搜索末行从 168.56 ms 降到 89.87 ms。概览图使用较快的配置和同轮 AgentIO 结果。
- 第一个命中在开头时，分别使用 `--max-count 1` 和 `--first`。只要前三条时，使用 `--max-count 3` 和 `--limit 3`。rg 返回行号和字节起点，客户端按匹配内容和 LF 长度计算终点。
- AgentIO 在长扫描中最多用 4 个线程预读。墙钟耗时短不代表 CPU 用量低。跨目录搜索、正则表达式和冷缓存不在本次测试范围内。

## 结构化数据

| 任务 | 对照程序 | 对照耗时 | AgentIO |
| --- | --- | ---: | ---: |
| CSV，末条命中 | DuckDB | 131.88 / 142.71 | 25.88 / 29.41 |
| CSV，末条命中 | Python | 222.78 / 235.69 | 26.18 / 29.33 |
| JSONL，末条命中 | DuckDB | 113.21 / 122.27 | 64.85 / 73.14 |
| JSONL，末条命中 | jq | 1073.32 / 1127.48 | 65.27 / 73.89 |
| JSONL，末条命中 | Python | 525.08 / 540.05 | 65.14 / 74.79 |
| JSON，读取一个字段 | jq | 13.17 / 14.26 | 10.54 / 10.95 |

[生成器](../tools/workloads.py)分别写入 100,000 条 CSV 和 JSONL 记录。每份文件里前 99,999 条内容相同，只有末条满足 `state = error`。CSV 大小为 8,500,057 字节，JSONL 为 19,600,004 字节。所有程序都要返回第 100,000 条的 `id` 和 `ms`，以及从 1 起算的记录号。CSV 的表头不计入记录号。

- **DuckDB** 每次以命令行启动内存数据库，通过 `WITH ORDINALITY` 返回源记录号。CSV 指定逗号分隔并按字符串读取。JSONL 提前给定需要的三列及其类型。计时含进程初始化，无预建表或索引。
- **jq** 逐条解析 JSONL，用 `input_line_number` 标记记录号。在 [163 字节的 JSON 配置](../examples/settings.json)中，另测 `.targets[0].name` 和 AgentIO 的 `/targets/0/name`，双方返回的值都是 `desktop`。
- **Python** 每次用 `-I -B -S` 启动新解释器，使用标准库 `csv.reader` 或逐行 `json.loads`。循环中按条件筛选并投影，打印紧凑 JSON。
- **AgentIO** 通过 `query --where 'state = error' --select id,ms` 选择记录。测试仅比较共同字段。CSV 的 `ms` 为字符串，JSONL 的 `ms` 为数字。

这些输入适合衡量单次命令启动与筛选的总耗时。数据重复度高，结果不能推广到常驻数据库、复杂 SQL、常驻 Python 或其他数据分布。[另看按 Token 计数的 PowerShell 对照](agent-use.md)。

## 从摘要复核原文

假设你想核实上面某一组测试结果。程序可以先把测试名和两项中位数送给 AI，等需要核实时再取回同一条记录。我们用[计时报告第 6 条](../examples/tool-comparison-v0.1.3.jsonl#L6)做了这个实验。下面的[实测输出](../examples/workflow-v0.1.3.json)来自报告的临时副本。

<p align="center">
<picture>
  <source media="(max-width: 680px)" srcset="assets/handoff.mobile.zh-CN.svg">
  <img src="assets/handoff.zh-CN.svg" width="100%" alt="第 6 条记录的查询响应占 106 个 Token。校验文件版本后，程序复制 [3394, 4083) 的 689 字节，完整保留两组各 30 次计时。">
</picture>
</p>

### 哪些内容进入上下文

这三条命令都找到了 `rg_last_buffered`。脚本逐项核对了测试名、两项中位数和记录号，另外核对了 `rg` 返回的整行以及 AgentIO 的起止位置。

| 读取方式 | 交给调用方的内容 | UTF-8 字节 | Token |
| --- | --- | ---: | ---: |
| 整份 JSONL | 16 条记录，含 960 个计时值 | 11,066 | 5,889 |
| `rg -n -b -F` | 匹配的整行、行号和起始位置 | 696 | 378 |
| `jq -bc` | 测试名、两项中位数和行号 | 89 | 33 |
| `spanpaw query --offsets` | 三个字段、记录号、字节区间、版本、完成状态等 | 291 | 106 |

只取三个字段和行号时，`jq` 输出最短。需要稍后从同一版本复制原文时，AgentIO 一并给出了复制所需的信息。另一个例子是[用 PowerShell 复核报告](agent-use.md)。

统计使用 tiktoken 0.14.0 的 `o200k_base` 普通文本规则，包含每条命令标准输出的末尾换行。整份 JSONL 是直接读取文件的参考值。各行携带的信息不同。这里只测首次读取，未计算提示词、工具定义、MCP 包装、后续分页或写入回执。复制文件会改变版本字符串，复测的 Token 数可能略有变化。原始输出保存在 `outputs.*.stdout`。

<details>
<summary>和 PowerShell 相比，谁用的 Token 更少？</summary>

[复核一份含 19 条记录的报告](agent-use.md)时，读取整份报告用了 886 个 Token。筛出同样 3 条记录并保留记录号，PowerShell 脚本返回的数组占 96 个 Token，AgentIO 的 JSON 占 145 个。多出的 49 个 Token 带回了文件名、版本、操作、视图、完成状态和分页信息。

这次按 `o200k_base` 统计返回内容。只做一次筛选时，定制脚本更短。还要翻页、复制原文或检查版本时，这些额外信息就能派上用场。

</details>

### 从一条查询到完整记录

```powershell
$src = 'examples/tool-comparison-v0.1.3.jsonl'
.\spanpaw.exe query $src `
  --where 'case = rg_last_buffered' `
  --select case,tool_median_ms,agentio_median_ms `
  --offsets --max-tokens 128
```

1. 检查到 `state=done`，且只有一条结果。第 6 条的原文范围是 `[3394, 4083)`，包括末尾的 LF。两个原始计时数组没有进入这次查询响应。
2. 将返回的范围、版本和预期长度交给 `write --from`。程序取回 689 字节，与源文件对应区间逐字节一致。对副本中两组各 30 个读数重算中位数，保留四位小数得到 89.8722 和 41.3695 毫秒。再次写入同名目标得到 `EXISTS`，原副本未变。
3. 在临时输入开头插一行后，沿用旧行号查询会读到 `rg_last`。旧游标返回 `STALE_CURSOR`，带原版本的复制返回 `VERSION_CONFLICT`，没有创建目标文件。按测试名重查时，`jq` 和 AgentIO 都在第 7 条找到原记录。

**适用范围。** 版本根据文件标识、长度和修改时间判断。保留这些元数据的修改可能无法识别。只向模型展示部分字段也不会给副本脱敏，交付原文前请检查完整记录是否适合分享。另见[跨行 CSV 的复制命令](guide.zh-CN.md#直接复制命中的原文)。

### 读到一半时怎么处理

| 操作 | 观察到的结果 | 下一步 |
| --- | --- | --- |
| 去掉筛选条件，保留三个字段和位置，每页最多 512 字节、224 个 Token | 前 7 页为 `more`，末页为 `done` | 将 `next` 作为 `--cursor` 传回，8 页按原始顺序取齐 16 条。最大一页为 483 字节，单页最多 179 个 Token |
| 原查询加 `--max-scan-bytes 2048` | 空数组，`partial`，退出码 5 | 没有下一页游标。放宽扫描上限重新查询，找到第 6 条 |
| 完整查询不存在的测试名 | 空数组，`done`，退出码 0 | 此次查询范围内没有匹配项 |

### 自己验证

使用 [check_workflow.py](../tools/check_workflow.py) 在临时副本中复核。第一条命令只需要 Python 3.10+ 和编译好的 `spanpaw.exe`。第二条额外需要 PATH 中的 rg、jq 和 Python 的 tiktoken 包，首次加载词表时可能需要网络。可在任一命令后加 `--temp-dir` 和已有目录的路径。脚本将结果写入标准输出。

```powershell
python -B tools/check_workflow.py .\spanpaw.exe

python -B tools/check_workflow.py .\spanpaw.exe `
  --rg rg --jq jq --tokens
```

## 在本地复现

准备 release 模式的 `spanpaw.exe`，并把 Python、rg、jq 和 DuckDB CLI 放到 PATH。脚本使用 Python 标准库，测试在临时目录中生成约 630 MiB 输入。需要指定目录时，给 `--temp-dir` 传入已有的可写目录。

```powershell
python -B tools/baselines.py .\spanpaw.exe `
  --rg rg --jq jq --duckdb duckdb `
  --mib 200 --rows 100000 --runs 30 `
  --samples local-tools.jsonl
```

`--samples` 只新建文件。每次复测请换一个输出文件名。省略 `--jq` 或 `--duckdb` 即跳过对应工具。控制台中的 `before` 代表对照工具，`after` 代表 SpanPaw。新测量按轮次配对保存到 `tool_ms` 和 `spanpaw_ms`，下方历史样本保留 `agentio_ms` 字段。

下面从随仓库提供的样本中取出关闭文件映射时的末行对照。

```powershell
.\spanpaw.exe query examples/tool-comparison-v0.1.3.jsonl `
  --where 'case = rg_last_buffered' `
  --select tool,tool_median_ms,agentio_median_ms
```
