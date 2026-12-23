# SpanPaw v0.7.1 · 性能复验 / Reproduce the benchmarks

[中文首页](../README.md#实测对照) · [English results](../README.en.md#benchmarks) · [Edit data](../examples/edits-v0.7.1.json) · [Preview data](../examples/previews-v0.7.1.json)

在可信的本地工作目录执行。脚本只在独立临时目录生成和改动合成文件。完整 1 GiB 组累计写入数十 GiB。先用 8 MiB 确认本地环境。`--temp-dir DIR` 可指定有足够可用空间的本地目录。结果验证依赖 Python 断言，请保留断言。

Run in a trusted local directory. Scripts generate synthetic files in a temporary workspace. Use `--temp-dir DIR` to select a suitable drive. The full 1 GiB suite writes tens of GiB across all rounds. Start with the 8 MiB trial. Keep assertions enabled. Python 3.11+ is required. The examples below use the extracted Windows kit. Omit optional external tools you do not have.

```powershell
$sp = '.\spanpaw.exe'
python -B tools/compare_edits.py $sp --mib 8 --runs 1
python -B tools/compare_edits.py $sp --mib 1024 --runs 3 --dd dd
python -B tools/compare_edits.py $sp --mib 64 --runs 7 --dd dd
python -B tools/compare_edits.py $sp --mib 0 --documents --rounds 11 --jq jq --sed sed
python -B tools/compare_previews.py $sp
python -B tools/compare_documents.py $sp --windows --office --pdftotext pdftotext --rounds 31
python -B tools/check_handoff.py $sp --tokens --rounds 31
python -B tools/check_full_read.py $sp --tokens --max-tokens 400
```

### 读数方法 / Interpreting the results

- `--documents` 使用 python-docx、openpyxl 和 XlsxWriter。基准按固定随机种子交错执行。每轮重新准备输入，计时后核对完整文件哈希或独立解析的内容。文档保真只覆盖样例中检查的属性。比较工具另含 GNU sed、GNU dd 和 jq。
- `sp_version` 表示已有版本号时的一次 MCP 提交。`including_inspect` 使用同一轮的版本查询加提交时间。`sp_plan` 为预览加提交，`sp_cli` 仅计算新进程提交。`py_stage` 和 `py_stage_sync` 写临时文件、刷新并替换。Win32 原位操作、Python 原位写入、GNU dd 和另存输出分别报告。进程 I/O 统计含管道、缓存与运行时流量，不能据此估计 SSD 磨损。
- The document suite needs python-docx, openpyxl and XlsxWriter. Use the same inputs and paired, shuffled rounds. Setup, restoration and validation are outside the timer. Exact bytes or independent readers verify results. Fidelity claims cover the properties tested on these fixtures.
- `total` is in milliseconds. Compare `sp_version` with a known version, `including_inspect` with version lookup included and `sp_plan` for dry run plus commit. `sp_cli` measures a fresh commit process. `py_stage` and `py_stage_sync` include a flushed temporary file and replacement. Direct overwrite, append and new output have separate rows. Windows logical process I/O includes pipe and cache traffic. For three rounds use the median and inspect all samples. The nearest-rank P95 equals the maximum.
- 图片预览使用 NumPy、Pillow 和 Windows x64 .NET Framework 自带 C# 编译器。首次查看关闭 SpanPaw 缓存，重访组单独测量。画质参考使用完整解码、方向校正和 Lanczos 缩放。/ Preview testing needs NumPy, Pillow and the Windows x64 .NET Framework C# compiler. It compares 480 px output to a full decode with orientation and Lanczos resize. The revisit test alternates 240 and 480 px, timing only the return to 480 px. Scan and workflow data also include their sample sizes in [the examples](../examples/cli-search-v0.7.1.jsonl).

---

## AgentIO v0.1.0 · 性能实测 / Benchmarks

> 历史记录，保留当时的名称和测量值。当前工具使用 `spanpaw`。[新版实测](../README.md) · Archived measurements under the original project name. Run `spanpaw` for the [current release](../README.en.md).

[首页 / Home](../README.md) · [测试脚本 / Script](../tools/benchmark.py) · [互操作检查 / Interoperability](../tools/check_interop.py)

**2026-12-22 · Windows x64 · Rust 1.100.1 · x86_64-pc-windows-gnu · release**

本机热缓存下，2 GiB 合成日志前 20 行的 CLI P95 为 **11.35 ms**。搜索到末行时，进程峰值工作集最高为 **4.78 MiB**。启用精确分词后，词表初始化会增加启动成本。高频调用可复用常驻 MCP 进程。

On this machine with a warm file cache, the CLI returned the first 20 lines of a 2 GiB synthetic log in **11.35 ms at P95**. Peak working set during the full scan reached **4.78 MiB**. Token counting adds vocabulary initialization work on each CLI launch. Repeated calls can share the tokenizer in a resident MCP process.

## 热缓存 · Warm cache

| 输入 / Input | 操作 / Operation | Token cap | P50 ms | P95 ms | 峰值 / Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| 20 MiB | CLI · 前 20 行 / first 20 | — | 11.553 | 13.380 | 4.738 |
| 20 MiB | CLI · 末行搜索 / last match | — | 25.358 | 28.412 | 4.777 |
| 200 MiB | CLI · 前 20 行 / first 20 | — | 11.194 | 14.037 | 4.742 |
| 200 MiB | CLI · 末行搜索 / last match | — | 143.886 | 155.029 | 4.777 |
| 2 GiB | CLI · 前 20 行 / first 20 | — | 7.837 | 11.347 | 4.742 |
| 2 GiB | CLI · 末行搜索 / last match | — | 798.996 | 860.241 | 4.781 |
| 2 GiB | CLI · 前 20 行 / first 20 | 1024 | 98.494 | 107.642 | 47.379 |
| 2 GiB | MCP · 前 20 行 / first 20 | — | 0.876 | 1.000 | 4.910 |
| 2 GiB | MCP · 前 20 行 / first 20 | 1024 | 0.867 | 1.007 | 47.641 |
| 10,000 rows | CLI · CSV 查询 / query | — | 11.853 | 24.860 | 4.773 |

每组预热 1 次，测量 30 次。取中位数和最近秩 P95。CLI 每次启动一个进程，计时包含启动、读取、输出和 Python 解析。MCP 在同一已初始化进程中测量本地标准流往返，包含调用端解析。峰值为各组所见最大的 Windows 工作集，包含可执行映像和共享页。MCP 峰值按进程累计。

One warm-up preceded 30 runs per group. P50 is the median and P95 is the nearest rank. CLI runs include process launch, I/O, response collection and Python parsing. MCP uses local stdio round trips in one initialized process, including client parsing. Peak is the largest observed Windows process peak working set, including mapped and shared pages. MCP peaks are cumulative for that process.

每行 128 字节，只有最后一行包含 `FINAL_MARKER`。前 20 行可在一个 64 KiB 读取块中获得，末行搜索需要扫描全部输入。CSV 测试的唯一命中位于第 10000 条数据。脚本中的 `source_bytes_read` 根据固定输入和块大小计算。未测冷磁盘、网络存储或实际生产数据。

Each log line occupies 128 bytes. Only the last line contains `FINAL_MARKER`. The head fits in one 64 KiB read block. The search visits the entire input. The CSV query has one match at data row 10000. The script derives `source_bytes_read` from this fixture and block size. Cold disk, network storage and production workloads were outside this measurement.

## 完整传输 · Full-payload checks

| 输入 / Input | 文件到文件 / File to file ms | 管道到文件 / Stdin to file ms | 文件到管道 / File to stdout ms |
| --- | ---: | ---: | ---: |
| 20 MiB | 161.004 | 76.723 | 33.070 |
| 200 MiB | 743.301 | 776.074 | 210.977 |
| 2 GiB | 1555.481 | 1239.436 | 1613.114 |

每种组合完整传输一次，9 次回执长度和 SHA-256 校验全部匹配。管道时间包括 Python 端的输送或消费，标准输出在消费时计算摘要。文件目标的摘要在计时后计算。这些单次结果只供复现实验参考。

All nine transfers matched the expected receipt byte count and SHA-256 digest. Each combination ran once. Pipeline times include the Python producer or consumer. Stdout was hashed while being consumed. File destinations were hashed after timing. Treat the single-run times as reproducibility notes.

## 复现 · Reproduce

在项目根目录中用 Python 3.11+ 运行。基准测试仅使用标准库。运行完整传输测试时请为临时目录预留至少 5 GiB 空间。<br>
Run from the source root with Python 3.11+. The benchmark uses the standard library. Reserve at least 5 GiB of scratch space for the full transfer checks.

```powershell
cargo build --release --locked
python tools/benchmark.py .\target\release\spanpaw.exe --runs 30 --sizes 20 200 2048 --transfers
```

单独的互操作测试使用 Python MCP SDK 1.30.0 和 tiktoken 0.14.0。用独立的 o200k_base 实现检查 33 组响应，含尾部 LF。覆盖普通行、字节范围和超长行分片，并验证 CLI 内容一致性及 MCP 写入边界。脚本首次运行可能需要下载词表。

The optional interoperability test uses Python MCP SDK 1.30.0 and tiktoken 0.14.0. An independent o200k_base implementation checks 33 responses including the trailing LF. It covers lines, byte intervals and oversized fragments, plus CLI parity and MCP write permissions. The test script may fetch the vocabulary on first use.

```powershell
python -m pip install mcp==1.30.0 tiktoken==0.14.0
python tools/check_interop.py .\target\release\spanpaw.exe
```
