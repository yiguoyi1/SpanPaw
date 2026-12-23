# SpanPaw and common CLI tools · 0.1.3 archive

> The [current comparison](../README.en.md#-same-input-same-requested-answer) covers time, memory and tokens. See the 0.6.0 [31-run CLI data](../examples/cli-tasks-v0.6.0.json) and [document measurements](../examples/compare-documents-v0.6.0.json), including tasks where native readers lead. Charts, field names and measurements below come from before the rename. Runnable examples use `spanpaw`.

[Project home](../README.en.md) · [中文](tool-comparison.zh-CN.md) · [Raw samples](../examples/tool-comparison-v0.1.3.jsonl) · [Benchmark script](../tools/baselines.py)

**How long does it take to find a record and return its location?** We ran 16 comparisons on one machine across single-file log searches, CSV and JSONL filtering, and a small configuration file.

2026-12-22 · Windows x64 26300 · Intel Core i9-13980HX · AgentIO 0.1.3 release · ripgrep 15.2.0 · [jq 1.8.2](https://github.com/jqlang/jq/releases/tag/jq-1.8.2) · [DuckDB CLI 2.0.1](https://github.com/duckdb/duckdb/releases/tag/v2.0.1) · Python 3.13.14

## Method

- One Windows x64 machine and a warm file cache. Each command ran once before timing. Each pair then ran 30 times, alternating which command came first.
- Each invocation started a fresh process. Timings include startup, reading, stdout, peak working set collection and client-side decoding. Fixture generation and equality checks are outside the timer. We did not measure model latency, networking or total CPU time.
- Both tools had to return the same text or projected fields and the positions required by the task. The script checked every response and stopped on any mismatch. AgentIO's extra version, state and pagination metadata were excluded from equality.
- Cells show **median / P95** in milliseconds. P95 is the 29th of 30 sorted observations. Each row is an independent pairing, so the AgentIO numbers can change between rows.

## At a glance

These seven comparisons show median CLI time in milliseconds. For log searches we used `rg --no-mmap`, the faster setting on this machine. Percentages are relative to the other CLI in each row.

<p align="center">
<picture>
  <source media="(max-width: 680px)" srcset="assets/timings.mobile.svg">
  <img src="assets/timings.svg" width="100%" alt="Seven CLI comparisons. For a final hit in a 200 MiB log, rg took 89.87 ms and AgentIO took 41.37 ms. The table below lists all seven pairs.">
</picture>
</p>

<details>
<summary>View the numbers as a table</summary>

| Task | Other CLI | AgentIO |
| --- | ---: | ---: |
| Log, first line | rg · 12.68 | **10.61** |
| Log, last line | rg · 89.87 | **41.37** |
| Filter CSV | DuckDB · 131.88 | **25.88** |
| Filter CSV | Python · 222.78 | **26.18** |
| Filter JSONL | DuckDB · 113.21 | **64.85** |
| Filter JSONL | jq · 1073.32 | **65.27** |
| JSON field | jq · 13.17 | **10.54** |

</details>

## Log searches

The 200 MiB fixed-width logs have 128-byte lines. A separate log of about 200 MiB uses variable-length lines with English, Chinese, French and emoji. All are LF-terminated UTF-8. We compared the matched text, line number and byte interval.

| Task | rg | AgentIO | rg without mmap | AgentIO repeat |
| --- | ---: | ---: | ---: | ---: |
| First three INFO lines | 12.68 / 15.01 | 10.74 / 11.35 | 12.55 / 13.50 | 10.47 / 11.42 |
| Only hit on line one | 12.87 / 13.83 | 10.73 / 12.30 | 12.68 / 13.72 | 10.61 / 11.70 |
| Only hit on the last line | 168.56 / 187.83 | 40.49 / 44.32 | 89.87 / 98.62 | 41.37 / 45.81 |
| No matches | 143.17 / 156.70 | 41.60 / 45.93 | 88.99 / 100.89 | 41.13 / 43.52 |
| Mixed languages, variable lines, last hit | 188.54 / 199.57 | 47.21 / 51.63 | 95.61 / 111.54 | 47.67 / 53.59 |

Both commands match case-sensitive literal strings. For the last-line search, the script uses these arguments on a generated `build.log` in a temporary directory.

```powershell
rg --no-config --color never --no-heading --no-filename `
  --line-number --byte-offset --fixed-strings --no-mmap -- FINAL_MARKER build.log
.\spanpaw.exe search build.log --contains FINAL_MARKER --offsets
```

- The default run omits `--no-mmap`. On this machine, disabling memory mapping reduced rg's final-hit time from 168.56 ms to 89.87 ms. The overview chart shows that faster setting and its paired AgentIO run.
- The early-match task uses `--max-count 1` and `--first`. The first-three task uses `--max-count 3` and `--limit 3`. The client derives the exclusive end from rg's starting offset, the matched line and its LF terminator.
- AgentIO can use up to four read-ahead workers on long scans. Lower elapsed time does not imply lower CPU usage. These measurements exclude recursive search, regular expressions and cold caches.

## Structured data

| Task | Other CLI | Other time | AgentIO |
| --- | --- | ---: | ---: |
| CSV, final record | DuckDB | 131.88 / 142.71 | 25.88 / 29.41 |
| CSV, final record | Python | 222.78 / 235.69 | 26.18 / 29.33 |
| JSONL, final record | DuckDB | 113.21 / 122.27 | 64.85 / 73.14 |
| JSONL, final record | jq | 1073.32 / 1127.48 | 65.27 / 73.89 |
| JSONL, final record | Python | 525.08 / 540.05 | 65.14 / 74.79 |
| JSON, one field | jq | 13.17 / 14.26 | 10.54 / 10.95 |

The [fixture generator](../tools/workloads.py) writes 100,000 records each to CSV and JSONL. The first 99,999 records in each file are identical and the last is the only one where `state = error`. The inputs contain 8,500,057 and 19,600,004 bytes respectively. Each CLI must return the same `id`, `ms` and one-based record number of 100,000. The CSV header is excluded from the count.

- **DuckDB** starts an in-memory database for each command. The query uses `WITH ORDINALITY` to keep the source number. CSV fields are read as strings with the delimiter specified. The JSONL query supplies the three required columns and types up front. Startup is included. No table or index was built in advance.
- **jq** filters JSONL using `input_line_number` for record positions. On the [163-byte configuration file](../examples/settings.json), we also tested `.targets[0].name` against AgentIO's `/targets/0/name`. Both returned `desktop`.
- **Python** starts with `-I -B -S`, using the standard library's `csv.reader` or per-line `json.loads`. A loop filters and projects the fields before printing compact JSON.
- **AgentIO** runs `query --where 'state = error' --select id,ms`. Only shared fields enter the comparison. The CSV result keeps `ms` as a string and the JSONL result keeps it numeric.

The inputs are repetitive and measure one-shot CLI latency. They do not predict the performance of resident databases, complex SQL, persistent Python processes or other data distributions. See the [PowerShell token comparison](agent-use.md) for a separate output-size test.

## Verify a summary against the source

An agent can review a case name and two medians first, then have a program retrieve the same record for verification. We tried this with [record 6 in the timing report](../examples/tool-comparison-v0.1.3.jsonl#L6). The [recorded outputs](../examples/workflow-v0.1.3.json) come from a temporary copy of the report.

<p align="center">
<picture>
  <source media="(max-width: 680px)" srcset="assets/handoff.mobile.svg">
  <img src="assets/handoff.svg" width="100%" alt="The query for record 6 took 106 tokens. After checking the file version, the program copied all 689 bytes at [3394, 4083), including both sets of 30 timings.">
</picture>
</p>

### What goes into context

All three commands found `rg_last_buffered`. The script checked the case name, both medians and the record number, plus the entire line from `rg` and both offsets from AgentIO.

| Read method | Content returned | UTF-8 bytes | Tokens |
| --- | --- | ---: | ---: |
| Entire JSONL file | All 16 records, including 960 timings | 11,066 | 5,889 |
| `rg -n -b -F` | Matching line, line number and starting offset | 696 | 378 |
| `jq -bc` | Case name, two medians and line number | 89 | 33 |
| `spanpaw query --offsets` | Three fields, record number, byte range, version, completion state and other metadata | 291 | 106 |

For a one-off projection with a line number, `jq` returned the shortest output. For a later copy of the same version, AgentIO included the information needed to retrieve the source bytes. See also the [PowerShell report audit](agent-use.md).

Counts use ordinary text encoding with tiktoken 0.14.0 and `o200k_base`, including the final newline on stdout. The full file is a reference measurement of the input. These responses carry different information. We counted the first read only, excluding prompts, tool schemas, MCP framing, subsequent pages and write receipts. File copies change the version string, so token counts can vary slightly. The original command outputs are in `outputs.*.stdout`.

<details>
<summary>Which uses fewer tokens, PowerShell or AgentIO?</summary>

When we [audited a 19-record report](agent-use.md), the entire report took 886 tokens. For the same three records with row numbers, a custom PowerShell array used 96 tokens and AgentIO's JSON used 145. The extra 49 tokens covered the source name, version, operation, view, completion state and pagination.

These counts use `o200k_base` on the returned text. The script was shorter for a one-off filter. The extra fields help when you need the next page, an exact copy or a version check.

</details>

### From one query to a complete record

```powershell
$src = 'examples/tool-comparison-v0.1.3.jsonl'
.\spanpaw.exe query $src `
  --where 'case = rg_last_buffered' `
  --select case,tool_median_ms,agentio_median_ms `
  --offsets --max-tokens 128
```

1. The query returned `state=done` and a single match. Record 6 spans `[3394, 4083)`, including its trailing LF. Neither array of raw timings appeared in this reply.
2. The script passed the returned range, version and expected length to `write --from`. All 689 bytes matched the source interval. Recomputing the two medians from 30 readings each gave 89.8722 and 41.3695 ms to four decimal places. A second write to the same path returned `EXISTS` and left the copy intact.
3. After we prepended a line to the temporary input, looking up the old line number returned `rg_last`. The old cursor returned `STALE_CURSOR`. A copy using the original version returned `VERSION_CONFLICT` and created no file. A fresh query by case name located the original on line 7 in both `jq` and AgentIO.

**Limits.** Versions use file identity, length and modification time. An edit that preserves those attributes can go undetected. Projecting fields for the agent leaves all fields in the copy. Check that the whole record can be shared before handing it off. See the [multiline CSV copy commands](guide.md#copy-a-match-without-scanning-twice).

### What happens at a limit

| Request | Observed result | Next step |
| --- | --- | --- |
| All cases, the same three fields and offsets, capped at 512 bytes and 224 tokens per reply | Seven `more` replies and a final `done` | Pass `next` back as `--cursor`. Eight pages covered all 16 records in order, exactly once. The maximum page size was 483 bytes and the maximum token count was 179 |
| Original query with `--max-scan-bytes 2048` | Empty array, `partial`, exit 5 | No cursor. Repeat with a larger scan allowance to find record 6 |
| Full scan for a nonexistent case | Empty array, `done`, exit 0 | No match in the requested scope |

### Run the checks

[check_workflow.py](../tools/check_workflow.py) uses a temporary copy. The first command needs only Python 3.10+ and a built `spanpaw.exe`. The second also needs rg and jq on PATH and the Python tiktoken package. Loading the vocabulary for the first time may require network access. To choose the temporary parent directory, append `--temp-dir` and an existing path to either command. The script prints its findings to stdout.

```powershell
python -B tools/check_workflow.py .\spanpaw.exe

python -B tools/check_workflow.py .\spanpaw.exe `
  --rg rg --jq jq --tokens
```

## Reproduce locally

Use a release build of `spanpaw.exe` with Python, rg, jq and the DuckDB CLI on PATH. The script uses the Python standard library and creates about 630 MiB of inputs in a temporary directory. Pass an existing writable directory to `--temp-dir` to choose its location.

```powershell
python -B tools/baselines.py .\spanpaw.exe `
  --rg rg --jq jq --duckdb duckdb `
  --mib 200 --rows 100000 --runs 30 `
  --samples local-tools.jsonl
```

`--samples` creates a new file. Choose a fresh name for each run. Omit `--jq` or `--duckdb` to skip that tool. The console labels the other tool `before` and SpanPaw `after`. Matching indices in `tool_ms` and `spanpaw_ms` refer to the same trial. The archived data below keeps the `agentio_ms` key.

Retrieve the buffered final-hit pair from the bundled samples.

```powershell
.\spanpaw.exe query examples/tool-comparison-v0.1.3.jsonl `
  --where 'case = rg_last_buffered' `
  --select tool,tool_median_ms,agentio_median_ms
```
