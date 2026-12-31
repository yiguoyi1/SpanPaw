# 任务实测与原始记录

[中文首页](../README.md) · [English](results.md) · [测试方法和原始数据](benchmarks.md)

先按任务找对照。下文保留各次测试的版本、输入规模、操作范围和计量方式，旧版本的结果只描述当次构建。命令在便携包根目录或源码根目录运行。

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

**回复也有成本。** 512 份文件那次，`rg -n`、`rg --json` 和 SpanPaw 打包行分别返回 240、2,889、321 token。八文件任务用一次整组预览和一次批准，`--summary` 两次 CLI 回复共 582 token，包含逐文件路径、修改数和核验版本。Python 示例只回传摘要、计数和核验标志，共 122 token。这里只统计回复。[完整方法、P95 与对照](benchmarks.md#developer-workflows) · [逐轮耗时](../examples/developer-workflows-v0.9.8.json)

### 工作表要看三遍吗？

**v0.9.6** · 在 25,000 行中分别统计故障、最近 1,000 条中的故障和来自 Web 的故障。所有实现都得出 **3,573、144、1,190**。同一张表的三组筛选可以共读。

| 返回三个准确计数 | 中位耗时 | 调用输入 + 结构化结果 |
| --- | ---: | ---: |
| SpanPaw 常驻 MCP，1 次计划 | **40.36 ms** | 293 token |
| SpanPaw 常驻 MCP，3 次精简单查 | 118.70 ms | 276 token |
| Python zipfile + ElementTree | 127.34 ms | — |
| Python openpyxl | 331.44 ms | — |

**一次调用也可能传更多字。** 同一计划指定 `compact:true` 后，版本和表名只传一次，这次实测合计 **229 token**。上表计时使用普通计划。Windows 热缓存，31 轮，Python 已启动并单遍统计。只测文件操作，未计入模型推理。[原始数据](../examples/sheet-counts-v0.9.6.json) · [P95、口径和复验](benchmarks.md#sheet-counts)

### 给模型看多少，文件里留多少？

换成一条跨 15,421 行、大小为 **1 MiB** 的合成记录，回执中位数是 **116 token**。这是 CLI 输出的长度，完整记录直接分词约 30.8 万 token。

<details>
<summary><strong>1 MiB 的合成记录如何测量？附 Python 对照</strong></summary>

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/delivery.mobile.zh-CN.svg">
  <img src="assets/delivery.zh-CN.svg" width="100%" alt="CLI 回执中位数 116 个 token，含 build-cli 和 E0308。failed.csv 完整保留 15,421 行、1 MiB 原始记录。">
</picture>
</p>

`--report-fields` 控制回执里的业务字段。它还会返回来源范围、版本、字节数和写入状态。落盘的是整条原始 CSV 记录，保留引号、中文和换行。**回执精简，副本仍含全部字段。** 分享副本前请检查内容。

图中的 `failed.csv` 来自一份更大的合成样例。单条记录共 **1 MiB，跨 15,421 行**。原记录直接分词为 308,400 个 token。我们用独立的 Python `csv` 脚本完成相同的筛选、唯一性检查、原样保存和双字段返回。两边保存的内容逐字节一致。

| 新进程执行一次 | 参数 token | 输出 token | 合计 | 耗时中位数 |
| --- | ---: | ---: | ---: | ---: |
| SpanPaw CLI | 34 | 116 | **150** | **21.15 ms** |
| 内联 Python | 172 | **13** | 185 | 40.27 ms |

Python 只打印两个字段，可复用已有脚本时也省去传入脚本的开销。SpanPaw 的回执包含额外的校验信息。测试用的私有标记保留在文件中，没出现在 CLI 输出或 MCP 响应里。MCP 外层另计，这次完整响应为 280 个 token。

<sub>Windows x64，预热文件缓存，随机交错 31 轮。参数按不含程序路径的紧凑 JSON 数组计，输出含末尾换行，分词器为 o200k_base。完整原文计数仅描述把原文送入上下文的成本。</sub> [每轮记录](../examples/handoff-v0.7.1.json) · [生成与复测](../tools/check_handoff.py)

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

<sub>同机每条 CLI 随机交错跑 31 轮，取完整标准输出的 token 中位数，含末尾换行，使用 o200k_base。每次独立核对答案。下方还有参数、内存和时间的对照。[完整记录](../examples/cli-tasks-v0.7.1.json)</sub>

</details>

**小预算有代价。** 1,286 字节的 `traffic.jsonl` 默认一页读完，完整 CLI 输出 436 个 token。每次限 400 个后分成两页，共用 505 个。每翻一页都会重复版本、偏移和游标等信息。只要少数字段时先筛选，明确有单次上限时再加 `--max-tokens`。[全文记录](../examples/full-read-v0.7.1.json) · [400 token 复测](../examples/bounded-400-v0.7.1.json)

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
  <source media="(max-width: 620px)" srcset="assets/fragments.mobile.zh-CN.svg">
  <img src="assets/fragments.zh-CN.svg" width="100%" alt="三次响应分别为 510、512、417 字节。解码后，按 0、165、330 的偏移拼接三个片段，恰好还原 471 字节的完整 JSON 项。">
</picture>
</p>

实际三次输出分别为 **510、512、417 字节**。每次把 `next` 作为 `--cursor` 传回，逐页解码 `fragment.data_b64`。按 `fragment.offset` 的 0、165、330 拼接，得到与一次读完相同的 471 字节 JSON 项。`fragment.at` 的 `[46, 426)` 才是原 CSV 的字节范围。

</details>

<details>
<summary><strong>CLI、Skill 和 MCP 各自的接入成本</strong></summary>

| v0.10.0 入口 | 实测 | 适合的任务 |
| --- | ---: | --- |
| `help --agent` | **500 token** | 22 条命令模板 |
| `SKILL.md` | **682 token** | 选择工具、核对进度、审批与恢复 |
| `--tools read` | **633 token** | 只按位置读取 |
| `--tools read,search` | **1185 token** | 在文件中定位，再回读原文 |
| 默认 MCP | **2379 token** | 五个只读工具 |
| 加 `--write-root out` | **3013 token** | 允许在指定目录新建 |
| 再加 `--allow-edit` | **4065 token** | 开放全部七个常规工具 |
| 编辑授权下只选 `--tools edit` | **969 token** | 只用 `io_edit` 预览、提交并核验 |
| 授权创建并配置回执后选 `--tools write,status` | **857 token** | 新建并在断线后查询 |

用 `o200k_base` 统计，前两行按完整文本计算，MCP 各行只统计紧凑 JSON 的 `tools` 数组。每行是独立选项。按需启用 `io_pipeline` 时，只搭配搜索的单个流水线工具定义为 507 token，搭配查询、搜索、写入和比较时为 726 token。会话说明、协议和客户端处理另计。[v0.10.0 快照](../examples/agent-interface-v0.10.0.json) · [v0.9.9 快照](../examples/agent-interface-v0.9.9.json) · [v0.9.8 快照](../examples/agent-interface-v0.9.8.json) · [便携包原始快照](https://github.com/yiguoyi1/SpanPaw/blob/v0.9.8/examples/agent-interface-v0.9.8.json) · [v0.9.7 快照](../examples/agent-interface-v0.9.7.json) · [v0.9.6 快照](../examples/agent-interface-v0.9.6.json) · [v0.9.5 快照](../examples/agent-interface-v0.9.5.json) · [Agent 速查](../llms.txt)

</details>

<details>
<summary><strong>导出 128 MiB，再按原始选区逐字节比较</strong></summary>

**换成大文件，模型需要读多少？** 这组独立实测把回执上限设为 256 token。每轮导出后都从原件回读 8,192 段，核对每一个字节，再用独立的 SHA-256 校验整份输出。6 轮的 CLI 回执为 184–194 token，不含请求和工具定义。

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/pipeline.mobile.zh-CN.svg">
  <img src="assets/pipeline.zh-CN.svg" width="100%" alt="从 256 MiB JSONL 中选出 8,192 个区间，原样导出 128 MiB 并回读原文核验。CLI 回执中位数 189 个 token。">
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

两份导出并比较的任务从 3 次工具调用减到 1 次，**少用 148 个 token**。只导出一次时，多写计划要多花 34 个 token。 [用历史样例调整次数和工具定义成本](../showcase.html#cost-section) · [给 Agent 做三道实操题](agent-trials.md)

| 8 MiB 文件，分步调用 → 流水线 | MCP 调用 | 请求和回复合计 token | 工具耗时中位数（毫秒） |
| --- | ---: | ---: | ---: |
| 仅筛选并导出 | 1 → 1 | 121 → 155 | 9.4 → 10.1 |
| 导出后重新计数 | 2 → 1 | 187 → 138 | 56.6 → 56.4 |
| 导出两份并比较 | 3 → 1 | 323 → 175 | 94.0 → 59.0 |
| 筛选日志再核对条数 | 2 → 1 | 188 → 135 | 16.8 → 18.6 |
| 按嵌套字段筛选并重新计数 | 2 → 1 | 198 → 144 | 29.8 → 30.0 |
| 日志导出两份并比较 | 3 → 1 | 314 → 166 | 23.5 → 20.3 |

常驻 MCP 每项 11 轮，不含模型推理。**减少往返不能保证缩短工具耗时。** 两份 JSONL 导出时，分步直接复制第一份结果，流水线复用原始选区。只需一份导出时，直接用 `write --where`。

在 v0.9.5-dev.1 的实测中，启用 `--write-root out --tools query,search,write,diff,pipeline --structured-only` 时，`io_pipeline` 的工具定义为 591 token。按两份导出每次少用 148 token 算，如果定义只加载一次，第 4 次同类任务能抵消这项成本。引用在调用结束时失效。**失败即停，已写入的文件保留**，重试前先看 `committed`。[方法及原始结果](benchmarks.md#v095) · [权限和预算](pipeline.zh-CN.md)

</details>

### 完成同一个任务要多久？

**同一任务，和常用工具对照。** Windows x64，耗时为毫秒中位数。常驻 MCP 含本地通信和解析。下表标出测试版本，开发版计时来自记录在案的构建，当前帮助和 Skill 的成本单独测量。

**一次扫描能省多少读取？** 下面两项分别核对每个条件的精确计数，允许同一行计入多组。CLI 列计入进程启动。最后一列只列 SpanPaw 常驻 MCP 的进程读取量，包含管道和缓存，不能推算物理磁盘流量。

| v0.9.5-dev.1 · 11 轮中位数 | SpanPaw CLI | 其他 CLI | MCP 分次 → 同一计划 |
| --- | ---: | ---: | ---: |
| 8 MiB JSONL，失败、其中来自 Web、响应慢、既失败又慢 | 28.17 ms | DuckDB 100.63 ms · jq 836.30 ms | 32 → 8 MiB |
| 16 MiB 日志，分别统计 `ERROR`、`ERR`、`INFO`、`WARN` 的命中行 | 30.85 ms | ripgrep 每词一次，合计 105.57 ms | 64 → 16 MiB |

DuckDB 用一条 SQL，jq 用一次 `reduce`。ripgrep 此处启动四次以得到四个独立行数。只关心任一词是否出现时，一个多模式搜索就够了。单字段分组优先用 `query --count-by`。[复现实验](benchmarks.md#v095) · [原始数据](../examples/scaling-v0.9.5-dev.1.json)

| 实际任务 | SpanPaw | 对照 | 测试版本 |
| --- | ---: | ---: | --- |
| 五种文件定位 13 处命中 | MCP **2.20** | 常驻 Python 10.04 | v0.7.1 |
| 25,000 行 Excel 取最后一条 | CLI **30.78** | openpyxl 345.31 | v0.7.1 |
| 160 页 PDF 取第 90 页 | CLI **13.38** | pdftotext 13.98 | v0.7.1 |
| 一张 JPEG 查宽高 | MCP 0.55 | WIC **0.10** | v0.7.1 |
| Excel 改一格，含查版本 | MCP **128.68** | openpyxl 783.12 | v0.9.5-dev.1 |
| 32 MiB 日志暂存追加 100 字节，含查版本 | MCP 53.53 | 原生追加并刷新 **3.96** | v0.9.5-dev.1 |
| 1 GiB 日志直接追加 100 字节，已知版本 | MCP 6.24 | Python 追加并同步 **4.26** | [v0.9.5](benchmarks.md#large-io) |
| 1 GiB 日志读取 12 KiB 增量 | MCP 检查点 1.24 | Python 已知偏移 **0.22** | [v0.9.5](benchmarks.md#large-io) |
| 1 GiB 文件修改 10 字节，NTFS 暂存替换 | MCP **1,356.40** | Python 暂存替换 1,517.24 | [v0.9.5](benchmarks.md#large-io) |

**什么时候换工具？** 查一个符号用 `rg`，只取一个 JSON 值用 `jq`，多表关联用 DuckDB。只查图片尺寸优先用原生接口。持续写日志的服务可用原生日志接口。Agent 偶尔追加时，可选[带版本保护的直接追加](#log-polling)。

<details>
<summary><strong>我们怎么用 SpanPaw 核对上面这张表？</strong></summary>

在 v0.10.0 仓库或便携包的根目录，直接从随附的两份 v0.9.5-dev.1 基准记录中取数。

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

[31 轮耗时和 P95](../examples/compare-documents-v0.7.1.json) · [6 份文件的全文成本](../examples/full-read-v0.7.1.json) · [400 token 限额下的 119 对 CLI/MCP 回复](../examples/bounded-400-v0.7.1.json)

**2 GiB 的文件也能核对原件。** 单文件末行定位在 11 轮中位耗时 295.40 毫秒，最高峰值工作集 9.13 MiB。文件到文件、标准输入到文件、文件到标准输出各完整传输一次，SHA-256 均相符。[大文件实测](../examples/large-io-v0.7.1.jsonl)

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

**需要审查和恢复时**，这 1,000 处修改加预览、按计划提交、备份和差异检查共 60.18 毫秒，分两次调用，不计人工审核时间。一次预览不会改变文件。可先运行[提取 JSON 的计划](../examples/verified-json.json)，再用[编辑预览](../examples/preview-edits.json)查看两处修改。

**替换前先看是否真的需要改。** 两个 32 MiB 文件完全相同时，带目标版本的 `write --mode replace` 会比完全部字节，跳过写入。CLI 为 38.15 毫秒，GNU `cmp -s` 为 107.24 毫秒。仅末尾变化时，常驻 MCP 已有版本用时 54.95 毫秒，常驻 Python 逐块比较再完整暂存用时 96.73 毫秒。两者都刷新并替换。中间才出现差异时，SpanPaw 仍可能重读前缀。[传输实测](../examples/edits-v0.9.5-dev.1.json)

**v0.9.5-dev.1 的默认暂存追加。** 32 MiB 样例中，Win32 追加并刷新为 3.96 毫秒，原位改 10 字节并刷新为 3.69 毫秒。直接写入中断时可能留下部分内容。默认追加仍暂存完整结果。新选项另见 [v0.9.5 直接追加](benchmarks.md#large-io)。另用 [1 GiB 日志单轮复核](../examples/edits-1g-v0.9.5-dev.1.json)，追加 100 字节仍要写约 1 GiB，已有版本时用时 2,223.11 毫秒，原生追加并刷新为 4.65 毫秒。单轮只说明当次开销。[完整对照](benchmarks.md#v095)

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

21 轮中位数。CLI 含进程启动，常驻组含本地请求和回复。统计按行，重复出现 `ERROR` 的一行只算一次，零命中文件也要返回。**临时搜一次用 ripgrep 很合适**。已有常驻 MCP 时，可以一批取回每个文件的状态、版本和计数。[分页和批量测法、P95 与 P99](benchmarks.md#v095)

### 日志还在扫，配置要等多久？

先提交 32 MiB 日志的精确计数，紧接着读 1 KiB 配置。SpanPaw 用 `io_read` 的 `lines` 加 `packed:true`。按请求 ID 接收回复。每轮核对解出的配置内容和 8,192 条命中行。

| 两个请求一起发（ms） | 配置先返回 | 配置中位数 | 配置 P95 | 配置 P99 | 两项完成中位数 |
| --- | ---: | ---: | ---: | ---: | ---: |
| SpanPaw MCP 默认串行 | 0/101 | 13.42 | 16.91 | 18.19 | 13.42 |
| SpanPaw MCP `--parallel-reads` | 101/101 | 0.72 | 0.92 | 1.13 | 12.99 |
| 常驻 Python 线程池 | 101/101 | 0.48 | 1.08 | 1.38 | 71.65 |
| 常驻 Python + ripgrep | 101/101 | 0.55 | 0.67 | 0.81 | 34.07 |

每组 101 轮。只读 MCP 的 `--parallel-reads` 可以让小读取和长调用重叠。Python 取配置的中位数更低，SpanPaw 在这组测试中更早完成两项任务。[测量方法与原始记录](benchmarks.md#v095)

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

[原始记录](../examples/routes-v0.9.5-dev.1.json) · [实验方法](benchmarks.md#v095)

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

[原始数据](../examples/scaling-v0.9.5-dev.1.json) · [复验方法](benchmarks.md#v095)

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

[图片耗时及像素误差](../examples/previews-v0.8.0-dev.1.json) · [测试条件](benchmarks.md#preview-cost)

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

[输入摘要、完整命令参数、每轮数据和 P95](../examples/cli-tasks-v0.7.1.json) · [生成器和结果校验](../tools/compare_tasks.py)

</details>

<a id="log-polling"></a>

## 追加与增量读取

在 1 GiB 日志上，常驻 MCP 用已有版本追加并同步 100 字节的中位数为 **6.24 ms**。Python 直接追加并同步为 4.26 ms。另测新增 12 KiB 时，检查点读取为 **1.24 ms**。Windows 本机热缓存，21 轮，首次取得版本另计。

[检查点覆盖范围和失败处理](guide.zh-CN.md#log-polling) · [与 Python 同步追加对照](benchmarks.md#large-io)

## 原始字节和重新序列化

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

**同样的数据，文件里会改几处？** [可复现实验](../tools/check_edits.py)用 1,048,658 字节的 JSON。目标是把数字 ID `2` 的 `ms` 从 `1.00` 改为 `45`，另有一条 ID 为字符串 `"2"` 的记录。

| 核对项 | Python 标准库 `json.loads` → 赋值 → 默认 `json.dumps` | SpanPaw `--array /jobs --where 'id === 2' --path /ms --json 45` |
| --- | --- | --- |
| 重新解析后的数据 | 一致 | 一致 |
| 另一条记录的 `ms` 写法 | `1.0` | `1.00` |
| 修改范围外的原始字节 | 整份重新序列化，空格和行尾也会变化 | 逐字节相同，保留 BOM 和 CRLF |

</details>

## 早期整文件读取

**整份读完也有实测。** 在 v0.8.0 的独立 Git 副本里，我们用 CLI 和 MCP 完整读取了 **358 个文件**，逐页核对了 516 对回复，内容都与源字节相符。当时的封面图有 1,987,922 字节，按默认 32 KiB 回复上限读了 82 页。在已构建的源码仓库运行 `python -B tools/check_full_read.py .\target\release\spanpaw.exe --tracked` 即可复验。数量随检出内容变化，分享报告前请检查文件名和摘要。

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

查看[测试条件和原始记录](benchmarks.md)或[中文指南](guide.zh-CN.md)。欢迎提供去掉隐私的最小样例、期望结果和 `--version`。请按[安全说明](../SECURITY.md)报告敏感问题。
