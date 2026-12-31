# Measurements by task

[English homepage](../README.en.md) · [中文](results.zh-CN.md) · [Methods and raw data](benchmarks.md)

Choose a task before comparing tools. The measurements below retain the version, input size, work performed and method of each run. Older numbers describe those builds. Run examples from the kit or repository root.

## Benchmarks

### When to choose SpanPaw over a search command or script

**v0.9.8 · Windows, median of 31 rounds.** On both source trees, a fresh `rg` process beat a fresh SpanPaw CLI process. Choose tree search for bounded replies, continuation or a file version to guard the next edit. The table times packed rows. Omit `--packed` to retain individual file versions.

| Task | Reference tool | SpanPaw CLI | Resident SpanPaw MCP |
| --- | ---: | ---: | ---: |
| Find 3 lines in 122 Rust files | `rg -n` 15.06 ms | 21.51 ms | 10.63 ms |
| Find 16 lines in 512 files | `rg -n` 19.46 ms | 38.73 ms | 26.66 ms |
| 32 scoped edits in a small config | Python 146.71 ms | 27.89 ms | 6.48 ms |
| 32 scoped edits in ~2 MiB | Python 185.19 ms | 56.32 ms | 22.81 ms |
| 44 edits across 8 files | Python 218.34 ms | 72.85 ms | 45.14 ms |

Editing includes preview, approval and readback, excluding human review. The Python column starts an interpreter per phase and runs digest checks, staging, `fsync`, replacement and readback sequentially. In an existing Python process the same edits took **5.27, 32.13 and 73.17 ms** respectively. Python is a good fit for existing scripts and computed values.

**Search, then edit only selected lines.** Change 64 canary settings across eight of nine files and preserve every other line. The CLI used `--from-search` to link search, preview and approval in **83.67 ms** including three launches. Python took **215.75 ms** with a fresh interpreter per phase and **69.17 ms** in process. Every round checked the final bytes of all nine files.

**Replies have a cost.** On 512 files `rg -n`, `rg --json` and SpanPaw packed rows returned 240, 2,889 and 321 tokens respectively. The eight-file group took one preview and one approval. Both CLI `--summary` replies together used 582 tokens, including paths, counts and verified versions. The Python reference returns just a digest, counts and a verification flag in 122 tokens. These are reply tokens only. [Method, P95 and comparisons](benchmarks.md#developer-workflows) · [Raw timings](../examples/developer-workflows-v0.9.8.json)

### Do three counts need three passes through Excel?

**v0.9.6** · Count failures, failures in the last 1,000 rows and web failures in a 25,000-row workbook. All readers returned **3,573, 144 and 1,190**. Compatible counts on one sheet can share a pass.

| Return all three counts | Median | Input + structured result |
| --- | ---: | ---: |
| SpanPaw MCP, one plan | **40.36 ms** | 293 tokens |
| SpanPaw MCP, three compact queries | 118.70 ms | 276 tokens |
| Python zipfile + ElementTree | 127.34 ms | — |
| Python openpyxl | 331.44 ms | — |

**One call can still cost more tokens.** With `compact:true` the same plan sends the version and worksheet once, for **229 tokens** here. Timings use the ordinary plan. Windows, warm OS cache, 31 rounds. Both Python readers run one pass in a warm interpreter. No model time. [Samples](../examples/sheet-counts-v0.9.6.json) · [P95, method and reproduction](benchmarks.md#sheet-counts)

### What reaches the model, and what stays on disk?

For a synthetic **1 MiB** record spanning 15,421 lines, the median CLI receipt was **116 tokens**. The complete record itself tokenizes to about 308,400 tokens.

<details>
<summary><strong>How the 1 MiB test works, including the Python comparison</strong></summary>

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/delivery.mobile.svg">
  <img src="assets/delivery.svg" width="100%" alt="Median CLI receipt of 116 tokens including build-cli and E0308. The exact 1 MiB record spans 15,421 lines.">
</picture>
</p>

`--report-fields` selects which business fields the agent sees. The receipt also includes the source range, versions, byte count and write status. The local copy keeps every field, quote, Unicode character and line ending. **Review the copy before sharing it.**

The diagram uses `failed.csv` from the larger test. We repeated the task with **one 1 MiB record spanning 15,421 lines**. Its raw text takes 308,400 tokens. An independent Python `csv` script applied the same filter, required a unique match, saved the original record and returned the same two fields. Both files matched the input byte for byte.

| Fresh process | Argument tokens | Output tokens | Total | Median time |
| --- | ---: | ---: | ---: | ---: |
| SpanPaw CLI | 34 | 116 | **150** | **21.15 ms** |
| Inline Python | 172 | **13** | 185 | 40.27 ms |

Python prints only the two fields. A reusable script also avoids sending its code each time. SpanPaw returns verification details with the fields. A synthetic marker inside the log stayed out of both CLI and MCP replies. The complete MCP response, including its wrapper, measured 280 tokens in a separate call.

<sub>Windows x64, warm filesystem, 31 interleaved rounds. Arguments are compact JSON arrays without the executable. Output includes the final newline. Counts use o200k_base. The raw record count describes the cost of sending the original text to a model.</sub> [Raw runs](../examples/handoff-v0.7.1.json) · [Reproduce](../tools/check_handoff.py)

**What if the selection is wrong?** The default requires exactly one match. Other checks stop a copy if the name is taken, the receipt would exceed its budget or a supplied source version has changed. The fixture verifies all five refusal cases, including zero and multiple matches.

</details>

**For a ranking, aggregate locally.** The 12,000-request test contained about 191,000 tokens. The top two services by 5xx responses took 75 tokens with SpanPaw, including scope and version. For the ranking alone, `jq reduce` used 20 tokens.

<details>
<summary><strong>Which outputs are shorter than jq, rg, cmp or fc?</strong></summary>

This separate 31-run v0.7.1 comparison uses different files. Version identifiers can shift token counts slightly.

| Result requested | SpanPaw output | Other tool output |
| --- | ---: | --- |
| Enabled features from one config | 50 | `jq` **4** |
| Top two services by 5xx count in 12,000 requests | 76 | `jq reduce` **20** |
| Line number and 16 characters either side of a match in a 200,059-byte line | 82 | `rg -no` **15** |
| Both values for each of 250 consecutive changed bytes | **562** | `cmp -l` 1,889 · `fc /b` 2,514 |
| Both values for 250 changes spaced 262 bytes apart | **1,262** | `cmp -l` 1,925 · `fc /b` 2,566 |

**For single values and short snippets, `jq` and `rg` are more concise.** SpanPaw includes the version, locations and state for continuing a read or saving the source. `diff --packed --compact` separates sparse positions from the bytes on each side. In this case its output used about 34% fewer tokens than `cmp -l`. Both preserve every change.

<sub>Median full CLI stdout including the final newline, measured with o200k_base over 31 interleaved runs per command. Each answer was independently checked. See below for arguments, memory and timing. [Full records](../examples/cli-tasks-v0.7.1.json)</sub>

</details>

**Small pages have a cost.** The 1,286-byte `traffic.jsonl` takes one page and 436 CLI output tokens by default. A cap of 400 takes two pages and 505 tokens in total. Each page carries metadata. When only a few fields matter, select them first. Set `--max-tokens` for an actual per-response constraint. [Full reads](../examples/full-read-v0.7.1.json) · [400-token runs](../examples/bounded-400-v0.7.1.json)

<details>
<summary><strong>Put two limits on each reply and resume inside a long record</strong></summary>

“My client accepts 512 bytes per reply and the model has 130 tokens available per call. Can I still read all six records?” Keep the same six records and let the reply limits determine the page size.

```powershell
.\spanpaw.exe read examples/traffic.jsonl --rows 1-6
.\spanpaw.exe read examples/traffic.jsonl --rows 1-6 --max-bytes 512
.\spanpaw.exe read examples/traffic.jsonl --rows 1-6 --max-bytes 512 --max-tokens 130
```

| Per-reply cap | First reply | Rows per page | Output for all six |
| --- | --- | --- | ---: |
| Default | 607 bytes · 185 tokens | 6 | 185 tokens |
| 512 bytes | 438 bytes · 138 tokens | 3 + 3 | 254 tokens |
| 512 bytes and 130 tokens | 361 bytes · 115 tokens | 2 + 2 + 2 | 324 tokens |

The second result fits the client but exceeds the model’s single-call allowance. With both limits, **every page fits and all six records match the original result**. For `more`, repeat the same command with `--cursor` set to `next` until `done`.

**Smaller replies can cost more in total.** Each page carries state and version information. Filter, project fields or count locally if you only need the answer. Counts use `o200k_base` on complete CLI output including newlines. Versions and cursors can affect the counts. Client envelopes cost extra.

### Resume inside a single record

A failed job spans 11 physical lines. The source record occupies 380 bytes. Its JSON item with field names and location takes 471 bytes. With the response envelope it no longer fits in a single page.

```powershell
.\spanpaw.exe read examples/jobs.csv --rows 2 --offsets --max-bytes 512
```

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/fragments.mobile.svg">
  <img src="assets/fragments.svg" width="100%" alt="Replies of 510, 512 and 417 bytes carry three fragments. Decode and join them at offsets 0, 165 and 330 to recover the complete 471-byte JSON item.">
</picture>
</p>

The three replies were **510, 512 and 417 bytes**. Pass `next` back as `--cursor` and decode `fragment.data_b64` on each page. Joining at `fragment.offset` values 0, 165 and 330 reproduced the 471-byte JSON item. To copy the original CSV instead, use the source range `[46, 426)` in `fragment.at`.

</details>

<details>
<summary><strong>CLI, Skill and MCP setup costs</strong></summary>

| v0.10.0 entry point | Measured | When to use it |
| --- | ---: | --- |
| `help --agent` | **500 tokens** | 22 CLI templates |
| `SKILL.md` | **682 tokens** | Tool choice, completion, approval and recovery |
| `--tools read` | **633 tokens** | Read by position |
| `--tools read,search` | **1185 tokens** | Find a match and read its source |
| Default MCP | **2379 tokens** | Five read-only tools |
| Add `--write-root out` | **3013 tokens** | Create under an existing directory |
| Also add `--allow-edit` | **4065 tokens** | All seven regular tools |
| With edit grants select only `--tools edit` | **969 tokens** | Preview, commit and verify through `io_edit` |
| `--tools write,status` with write and receipt grants | **857 tokens** | Create and recover a lost receipt |

Each row is an alternative measured with `o200k_base`. The first two count the entire text. MCP rows count the compact JSON `tools` array. If enabled, the `io_pipeline` definition alone costs 507 tokens with search or 726 tokens with query, search, write and diff. Session instructions, protocol framing and client processing are separate. [v0.10.0 snapshot](../examples/agent-interface-v0.10.0.json) · [v0.9.9 snapshot](../examples/agent-interface-v0.9.9.json) · [v0.9.8 snapshot](../examples/agent-interface-v0.9.8.json) · [Original kit snapshot](https://github.com/yiguoyi1/SpanPaw/blob/v0.9.8/examples/agent-interface-v0.9.8.json) · [v0.9.7 snapshot](../examples/agent-interface-v0.9.7.json) · [v0.9.6 snapshot](../examples/agent-interface-v0.9.6.json) · [v0.9.5 snapshot](../examples/agent-interface-v0.9.5.json) · [Agent reference](../llms.txt)

</details>

<details>
<summary><strong>Export 128 MiB and verify against the original ranges</strong></summary>

**How much of a large file reaches the model?** In this separate benchmark the CLI reply budget was 256 tokens. Each run reopened the original to check all 8,192 spans byte for byte. An independent SHA-256 check covered the whole export. Across six runs, replies used 184–194 tokens, excluding the request and tool definition.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/pipeline.mobile.svg">
  <img src="assets/pipeline.svg" width="100%" alt="Select 8,192 source spans from 256 MiB of JSONL, export 128 MiB and verify against the original. Median CLI receipt of 189 tokens.">
</picture>
</p>

</details>

<details>
<summary><strong>Does it save time? Compare with Python, jq and rg and count the calls</strong></summary>

The following tables use the recorded v0.9.5-dev.1 benchmark build.

| CLI task, median elapsed time (ms) | SpanPaw | Python | jq or ripgrep |
| --- | ---: | ---: | ---: |
| 8 MiB JSONL, filter 5xx, export twice and compare bytes | 74.1 | 264.4 | — |
| 8 MiB JSONL, filter `/http/status`, export and recount | 39.7 | 196.8 | jq 469.6 |
| 8 MiB log, filter `ERROR` and recount | 30.8 | 85.7 | rg 31.8 |
| 8 MiB log, export two 512 KiB files and compare bytes | 33.7 | 107.8 | rg + Python 38.8 |
| 8 MiB JSONL, export 4 MiB and verify against the original spans | 35.5 | 93.7 (offsets) | — |

Windows x64 with a fresh process for each CLI invocation. Eleven rounds for the first four tasks and five for the last, with independent checks each time. **Where does the I/O go?** One scan of the 8 MiB log supplies two copies. Resident MCP read about **9.0 MiB**, including 1 MiB to compare the copies. Verification against the original reopens it. Process counters include cached I/O and pipes.

For two exports and comparison, the pipeline cut three calls to one and **saved 148 tokens**. A single export cost 34 extra tokens as a plan. [Explore task count and schema cost in the historical demo](../showcase.html#cost-section-en) · [Three agent trials](agent-trials.md#english)

| 8 MiB input, separate calls → pipeline | MCP calls | Request + reply tokens | Median tool time (ms) |
| --- | ---: | ---: | ---: |
| Filter and export once | 1 → 1 | 121 → 155 | 9.4 → 10.1 |
| Export, then recount | 2 → 1 | 187 → 138 | 56.6 → 56.4 |
| Export two copies and compare | 3 → 1 | 323 → 175 | 94.0 → 59.0 |
| Filter and recount log lines | 2 → 1 | 188 → 135 | 16.8 → 18.6 |
| Filter a nested field, then recount | 2 → 1 | 198 → 144 | 29.8 → 30.0 |
| Export two log copies and compare | 3 → 1 | 314 → 166 | 23.5 → 20.3 |

Resident MCP, 11 rounds per task, excluding inference. **Fewer calls do not guarantee lower tool time.** For two JSONL exports the direct path copies the first output. The plan reuses the original selection. Use `write --where` for a single export.

In the v0.9.5-dev.1 run, with `--write-root out --tools query,search,write,diff,pipeline --structured-only`, the `io_pipeline` tool definition cost 591 tokens. Two exports with comparison saved 148 tokens per task. If the definition is sent once, 4 such tasks cover that cost. References expire after each call. **A failure stops the plan and leaves earlier writes in place.** Inspect `committed` before retrying. [Methods and raw results](benchmarks.md#v095) · [Grants and budgets](pipeline.md)

</details>

### How long does the same task take?

**Same tasks against standard tools.** Windows x64 medians in milliseconds. Resident MCP includes local transport and parsing. Each row identifies the tested version. Development timings refer to the archived benchmark build. Current help and skill costs are measured separately.

**How much reading does one scan save?** Both tasks check each exact count independently. A row can belong to several groups. CLI timings include startup. The last column shows approximate process reads for resident SpanPaw MCP, including pipes and cached I/O. It cannot measure physical disk traffic.

| v0.9.5-dev.1 · 11-round medians | SpanPaw CLI | Other CLIs | MCP separate → one plan |
| --- | ---: | ---: | ---: |
| 8 MiB JSONL, count failures, web failures, slow requests and slow failures | 28.17 ms | DuckDB 100.63 ms · jq 836.30 ms | 32 → 8 MiB |
| 16 MiB log, count lines for `ERROR`, `ERR`, `INFO` and `WARN` separately | 30.85 ms | ripgrep once per term, 105.57 ms total | 64 → 16 MiB |

DuckDB uses one SQL statement and jq one `reduce`. The ripgrep comparison uses four processes for four independent line counts. To find lines containing any of the terms, one multi-pattern search suffices. Prefer `query --count-by` for groups on one field. [Reproduce](benchmarks.md#v095) · [Raw data](../examples/scaling-v0.9.5-dev.1.json)

| Task | SpanPaw | Alternative | Tested |
| --- | ---: | ---: | --- |
| 13 hits across five formats | MCP **2.20** | Warm Python 10.04 | v0.7.1 |
| Last record in a 25,000-row workbook | CLI **30.78** | openpyxl 345.31 | v0.7.1 |
| Page 90 of a 160-page PDF | CLI **13.38** | pdftotext 13.98 | v0.7.1 |
| Dimensions of one JPEG | MCP 0.55 | WIC **0.10** | v0.7.1 |
| Edit one Excel cell, including version lookup | MCP **128.68** | openpyxl 783.12 | v0.9.5-dev.1 |
| Stage a 100-byte append to a 32 MiB log, including version lookup | MCP 53.53 | Native append and flush **3.96** | v0.9.5-dev.1 |
| Direct append of 100 bytes to 1 GiB, known version | MCP 6.24 | Python append + sync **4.26** | [v0.9.5](benchmarks.md#large-io) |
| Read 12 KiB of growth on 1 GiB | MCP checkpoint 1.24 | Python at a known offset **0.22** | [v0.9.5](benchmarks.md#large-io) |
| Change 10 bytes in 1 GiB, staged on NTFS | MCP **1,356.40** | Python staged 1,517.24 | [v0.9.5](benchmarks.md#large-io) |

**When to use something else.** Try `rg` for a symbol, `jq` for one JSON value, DuckDB for joins and the system image API for dimensions. A busy logging service can use its own native appender. For occasional agent writes, see [direct append with a version guard](#log-polling).

<details>
<summary><strong>How do we check our own numbers using SpanPaw?</strong></summary>

From the v0.10.0 kit or checkout, query two archived v0.9.5-dev.1 benchmark reports.

```powershell
$r = 'examples/edits-v0.9.5-dev.1.json'
.\spanpaw.exe read $r --path /documents/results/xlsx~1sp_version/including_inspect/p50 --compact
.\spanpaw.exe read $r --path /documents/results/xlsx~1py_stage/total/p50 --compact
```

These return `128.678` and `783.1162`. JSON Pointer encodes a slash inside a key as `~1`. You can also find the 64-change case in the scaling array with its source offsets.

```powershell
.\spanpaw.exe query examples/scaling-v0.9.5-dev.1.json --array /cases --pointers `
  --where "/job = json_edit_64" --select /rows,/changes,/milliseconds/spanpaw_cli/median `
  --offsets --compact
```

Record 9 covers 64 edits across 125,000 rows with a CLI median of 68.0225 ms.

</details>

<details>
<summary><strong>v0.7.1 · Office, PDF, images and 2 GiB files</strong></summary>

Windows x64, warm file cache, 31 rounds. Each round checked the requested result. Times are **medians in milliseconds**.

| Task | SpanPaw CLI | Resident MCP | Other tool |
| --- | ---: | ---: | --- |
| Find 13 `web` locations in five files with the default scope | 13.70 | **2.20** | Warm Python readers 10.04 |
| 25,000 Excel records, fetch worksheet row 25,001 | 30.78 | **19.57** | openpyxl 345.31, Python ZIP + XML 129.28 |
| Group 5xx responses by service in that workbook | 53.98 | **39.78** | openpyxl 354.34 |
| Find the first failed web request in that workbook | 11.68 | **0.93** | openpyxl 2.40 |
| Check 274 words on page 90 of a 160-page PDF | 13.38 | **2.49** | `pdftotext` 13.98, pypdf 14.64 |
| Search the PDF for six matching page numbers | 23.64 | **10.92** | `pdftotext` + Python page filter 63.57 |
| Find 11 matches in 1,024 Word paragraphs | 11.88 | **2.29** | .NET ZIP + XML 2.56, python-docx 79.74 |
| Read 45 words from slide 3 | 11.38 | **0.81** | Python ZIP + XML 0.96 |
| Inspect one JPEG's dimensions | 11.28 | 0.55 | Windows WIC **0.10**, Pillow 0.18 |
| Inspect 40 JPEGs together | 16.34 | 4.60 | WIC up to 8 threads **2.64**, Pillow 3.02 |

**Choosing a tool.** Native APIs lead on image dimensions. For a late Excel row or full PDF search, the CLI saved time even with process startup. Reusing an MCP session paid off for the mixed-file search.

CLI and `pdftotext` launch a fresh process each time. MCP includes local transport and JSON parsing with **the document cache disabled in this table**. System APIs and Python libraries run in existing processes. The mixed baseline combines ZIP/XML, pypdf, openpyxl and line splitting. PDF checks compare word order. Inputs, system load and tool settings affect these results.

[31 rounds and p95](../examples/compare-documents-v0.7.1.json) · [Full reads for six files](../examples/full-read-v0.7.1.json) · [119 CLI/MCP response pairs under a 400-token cap](../examples/bounded-400-v0.7.1.json)

**Large file check.** Finding the last line in a 2 GiB file took a median 295.40 ms over 11 runs, with a peak working set of 9.13 MiB. File-to-file, stdin-to-file and file-to-stdout transfers each passed a full 2 GiB SHA-256 check once. [Large file results](../examples/large-io-v0.7.1.jsonl)

</details>

<details>
<summary><strong>v0.9.5-dev.1 · Eight edit tasks, staging, previews and backups</strong></summary>

Change 14 bytes at each of 1,000 positions in a 4,096,000-byte file. Submit one `--edits -` array. All positions refer to the same original and the file is replaced once. Equal-width replacements that already match can skip staging and return `changed:false` and `committed:false`.

| Same task (ms) | Known version | Inspect then commit | Preview then commit by plan | Staged reference |
| --- | ---: | ---: | ---: | ---: |
| Overwrite 10 B in the middle of a 32 MiB log | 45.32 | 50.08 | 126.93 | Python 53.63 |
| Append one 100 B line to a 32 MiB log | 48.86 | 53.53 | 117.41 | Python 59.74 |
| Overwrite 1,000 distinct positions in one batch | 17.15 | 22.87 | 41.72 | Python 33.77 |
| Replace 1,000 occurrences of one literal | 13.39 | 20.10 | 35.24 | Python 28.57 |
| Update the final status in 125,000 JSON rows | 86.41 | 94.80 | 180.67 | Python 296.41 · jq 1424.49 |
| Edit Excel row 9,001 and retain another sheet’s formula | 122.64 | 128.68 | 253.99 | openpyxl 783.12 |
| Change one marker in Word paragraph 1,801 | 18.07 | 27.00 | 36.97 | python-docx 67.37 |
| Change one ZIP member and preserve 16 others | 25.74 | 31.34 | 43.09 | zipfile 165.64 |

Resident SpanPaw MCP includes the request and JSON receipt. Python libraries are loaded. jq includes startup. Staged references flush a temporary file and replace the original. Medians of eleven runs per 32 MiB log case and seven per other case. An independent hash or reader checks each result. The JSON test also checks unrelated whitespace and the spelling `1.2300`.

**When review and recovery matter**, previewing those 1,000 edits, committing by plan, creating a backup and checking for differences took 60.18 ms across two calls, excluding human review. The preview leaves files intact. Try the [JSON extraction plan](../examples/verified-json.json) followed by the [two-change preview](../examples/preview-edits.json).

**Check whether a replacement is necessary.** For two identical 32 MiB files, `write --mode replace` with a known target version compares every byte and skips writing. The CLI took 38.15 ms and GNU `cmp -s` took 107.24 ms. When only the tail changed, resident MCP with a known version took 54.95 ms. Resident Python compared blocks then staged the file in 96.73 ms. Both flushed and replaced the file. A difference in the middle can still make SpanPaw reread the prefix. [Transfer measurements](../examples/edits-v0.9.5-dev.1.json)

**Staged append in v0.9.5-dev.1.** For 32 MiB, direct Win32 writes with flush took 3.96 ms for append and 3.69 ms for a 10-byte overwrite. An interruption can leave a partial direct write. Default staging prepares the entire result. See [direct append in v0.9.5](benchmarks.md#large-io) for the new opt-in path. In a separate [single trial on 1 GiB](../examples/edits-1g-v0.9.5-dev.1.json), appending 100 bytes still wrote about 1 GiB and took 2,223.11 ms with a known version. Native append with flush took 4.65 ms. This is one observation. [Full comparisons](benchmarks.md#v095)

</details>

<details>
<summary><strong>v0.9.5-dev.1 · JSON paging memory, multiple files and overlapping requests</strong></summary>

### How much memory does paging need?

Get `id` and `status` from the same 24 MiB JSON file. Python retains the parsed object. SpanPaw validates the full document on the first page, then checks a cursor issued by the same MCP server and the file identity before resuming. It keeps no complete parsed object between calls.

| Selection | MCP total (ms) | Python total (ms) | MCP peak (MiB) | Python peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| 100 pages × 1 | 79.95 | 102.65 | 31.9 | 84.0 |
| 100 pages × 20 | 89.11 | 109.63 | 31.8 | 84.0 |
| 96 pages × 256 | 158.41 | 189.85 | 31.9 | 83.9 |

On the first 2,000 rows, page one took 29.04 ms with SpanPaw and 93.08 ms with Python. **Python served later pages faster** at 0.14 ms versus 0.55 ms. With `offsets:true`, the full pass took 174.57 ms and all 24,576 original byte ranges were checked. Medians over 9 sequences, with peak process working set.

### What if the request spans many files?

| Same task (ms) | SpanPaw CLI | Python CLI | ripgrep CLI | SpanPaw MCP | Resident Python |
| --- | ---: | ---: | ---: | ---: | ---: |
| Read 64 × 1 KiB in full | 24.96 | 59.09 | — | 9.74 | 8.71 |
| Count error lines in 16 × 4 MiB logs | 20.44 | 197.19 | 18.24 | 6.52 | 148.00 |

Medians over 21 rounds. CLI includes startup. Resident calls include local request and response handling. Each line with `ERROR` counts once, even with multiple hits. Files with zero hits are required. **ripgrep is a good pick for a single search.** A running MCP server can return the state, version and count for each file in one batch. [Methods, p95 and p99](benchmarks.md#v095)

### Can a config read finish while a log is scanning?

Start an exact count over a 32 MiB log and immediately request a 1 KiB config. SpanPaw uses `io_read` with `lines` and `packed:true`. Match replies by request ID. Check the decoded config and 8,192 matching lines every round.

| Two requests (ms) | Config first | Config median | Config p95 | Config p99 | Both done, median |
| --- | ---: | ---: | ---: | ---: | ---: |
| SpanPaw MCP default serial | 0/101 | 13.42 | 16.91 | 18.19 | 13.42 |
| SpanPaw MCP `--parallel-reads` | 101/101 | 0.72 | 0.92 | 1.13 | 12.99 |
| Resident Python thread pool | 101/101 | 0.48 | 1.08 | 1.38 | 71.65 |
| Resident Python + ripgrep | 101/101 | 0.55 | 0.67 | 0.81 | 34.07 |

Each method ran 101 rounds. On read-only MCP, `--parallel-reads` lets a small read overlap a longer call. Python delivered the config sooner at the median. SpanPaw finished both tasks sooner here. [Method and raw samples](benchmarks.md#v095)

</details>

<details>
<summary><strong>Pipeline overhead and independent readback</strong></summary>

### Does enabling pipelines slow down ordinary search?

v0.9.5-dev.1 · Two read-only MCP servers receive identical searches. One exposes `search`, the other `search,pipeline`. A starts the latter first. B reverses the start and test order. Medians in milliseconds after five warmups and 101 interleaved rounds. Direct sends one request per file. A plan and a batch each make one call.

| Count matching lines | Direct, off | Direct, on | Plan | Batch, off / on | ripgrep CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 KiB · A | 0.597 | 0.569 | 0.782 | — | 10.598 |
| 4 MiB · A | 1.813 | 1.700 | 1.943 | — | 13.461 |
| 16 × 4 MiB · A | 30.980 | 30.120 | 7.919 | 5.910 / 5.983 | 17.790 |
| 16 × 4 MiB · B | 30.899 | 30.891 | 7.987 | 5.987 / 5.871 | 17.231 |
| 4 MiB · B | 1.721 | 1.602 | 1.823 | — | 13.426 |
| 1 KiB · B | 0.565 | 0.511 | 0.718 | — | 10.258 |

**Use a direct call for one small search and a batch for the same search across files.** Enabling the pipeline tool did not raise the direct medians here. A plan can overlap independent counts and supports step references and assertions. In A, requests plus structured replies totaled 1100 tokens for 16 direct calls, 946 for the plan and 766 for the batch. The `io_pipeline` definition under `--tools search,pipeline --structured-only` adds 395 tokens. All routes checked per-file counts. SpanPaw also checked versions. ripgrep includes startup.

```console
spanpaw --root examples search traffic.jsonl jobs.csv --contains failed --count --compact
```

[Raw samples](../examples/routes-v0.9.5-dev.1.json) · [Method](benchmarks.md#v095)

### v0.9.5-dev.1 · How soon can the next step use the file?

Each pair shows **time to reply / time through the first independent read**, in milliseconds. Both clocks start together. The harness reopens and reads every output, including both files for a two-copy task, then checks the bytes outside the timer. These 11-run medians include normal Windows cache and file-open costs. They do not measure crash durability.

| 8 MiB JSONL | Separate CLI | CLI plan | Separate MCP | MCP plan | Warm Python |
| --- | ---: | ---: | ---: | ---: | ---: |
| Export | 24.07 / 63.24 | 24.95 / 62.79 | 9.40 / 55.55 | 10.06 / 55.87 | 111.87 / 155.99 |
| Export and recount | 55.10 / 55.41 | 65.44 / 65.69 | 56.60 / 56.88 | 56.37 / 56.59 | 162.22 / 162.59 |
| Export twice and compare | 103.66 / 104.18 | 74.10 / 74.63 | 93.95 / 94.37 | 59.04 / 59.47 | 201.78 / 202.65 |

</details>

<details>
<summary><strong>v0.9.5-dev.1 · Wide tables, dense matches and batched changes</strong></summary>

Medians in milliseconds over 11 rounds. CLI times include process startup. MCP and Python use warm processes. Each implementation must pass the same result checks.

**Count failed requests per service.** Of 65,536 records, 32,768 meet `status >= 500` across eight services. The CSV needs only its first and last columns. Skipped columns can contain quoted newlines.

| Group by service | SpanPaw CLI | SpanPaw MCP | Warm Python | DuckDB CLI | jq CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| 128-column CSV | 37.36 | 22.29 | 680.00 | 202.33 | — |
| JSONL | 24.40 | 9.58 | 144.82 | 94.49 | 610.22 |
| JSON array | 50.29 | 34.47 | 68.86 | 99.42 | 628.54 |

**What if the same error appears twice on a line?** Each matching line contains two instances of `ERROR`. The test counts lines once across 524,288 lines. The last two columns isolate the cost of wrapping one operation in a plan.

| 16 MiB log | SpanPaw CLI | rg CLI | Warm Python | Direct MCP | MCP plan |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 in 2 lines | 24.13 | 29.17 | 171.98 | 9.79 | 10.68 |
| 1 in 256 lines | 20.85 | 21.13 | 164.98 | 6.53 | 6.93 |

**Edit a large JSON file.** Apply one or 64 changes to the same 125,000-record compact input. Write a new copy and leave the source intact. Cells show time to reply / time through the independent read. All four methods must produce identical bytes. Publication and recovery guarantees differ.

| New JSON copy | SpanPaw CLI | SpanPaw MCP | Warm Python | jq CLI |
| --- | ---: | ---: | ---: | ---: |
| 1 change | 69.80 / 83.26 | 54.82 / 72.73 | 222.41 / 241.52 | 1303.86 / 1317.89 |
| 64 changes | 68.02 / 78.02 | 44.61 / 57.03 | 212.32 / 227.46 | 1270.15 / 1282.84 |

[Raw measurements](../examples/scaling-v0.9.5-dev.1.json) · [Reproduce the tests](benchmarks.md#v095)

</details>

<details>
<summary><strong>v0.8 dev · Thumbnails, pixel differences and repeated previews</strong></summary>

Medians in milliseconds. The first three columns generate a 480 px preview on every run, 21 rounds. SpanPaw and Windows WIC include transport. Pillow runs in process. The last column measures 19 identical requests. SpanPaw rereads and compares eligible sources before reuse. Inputs above 4 MiB bypass this cache. Encoders produce different bytes, so the checks cover dimensions, orientation, metadata and pixel error.

| 480 px preview | MCP, cache off | WIC | Pillow | MCP, same request |
| --- | ---: | ---: | ---: | ---: |
| 2 MP JPEG | 11.64 | 4.17 | 12.67 | 0.44 |
| 12 MP JPEG | 25.66 | 13.81 | 27.63 | 0.78 |
| 12 MP JPEG 4∶4∶4 | 91.16 | 74.49 | 82.44 | 86.22 |
| 2 MP PNG | 21.47 | 36.38 | 33.81 | 1.86 |
| Cover PNG | 15.23 | 24.23 | 29.86 | 1.11 |

WIC was faster on the first 12 MP JPEG preview. Against an oriented Lanczos reference, the mean absolute error was 1.31 for SpanPaw and 2.03 for WIC. The previews contained 33,379 and 22,377 bytes respectively.

**Dimensions only**, 81 rounds. WIC returns sizes. SpanPaw also returns per-file versions and status.

| Dimensions only | SpanPaw MCP | WIC |
| --- | ---: | ---: |
| 1 JPEG | 0.30 | 0.16 |
| 64 JPEGs | 4.52 | 3.00 |

[Timing and image quality](../examples/previews-v0.8.0-dev.1.json) · [Method](benchmarks.md#preview-cost)

</details>

<details>
<summary><strong>Full costs for jq, rg, DuckDB, Python, cmp and fc</strong></summary>

## 📊 Same input, same requested answer

**Read each pair as SpanPaw / other tool.** The harness checks the requested fields, ranking, snippet or every changed byte after each command. For CSV export it also checks the saved file byte for byte.

| Task | Other tool | Arg tokens | Output tokens | Peak MiB | ms |
| --- | --- | ---: | ---: | ---: | ---: |
| One config field | `jq` | 21 / 15 | 50 / 4 | 8.21 / 6.14 | 13.90 / 10.51 |
| 100k JSON items, match #732 | `jq` | 28 / 25 | 57 / 9 | 10.89 / 61.66 | 23.88 / 132.47 |
| 100k JSON items, match #732 | Python | 28 / 83 | 57 / 10 | 10.89 / 42.59 | 23.88 / 96.97 |
| 100k JSON items, last match | `jq` | 29 / 26 | 57 / 8 | 10.89 / 61.65 | 47.09 / 201.62 |
| 100k JSON items, last match | Python | 29 / 84 | 57 / 9 | 10.89 / 42.60 | 47.09 / 107.03 |
| 100k CSV records with line breaks, last match | DuckDB | 26 / 51 | 58 / 14 | 8.32 / 44.93 | 24.82 / 95.05 |
| 12k requests, top two 5xx services | `jq` | 38 / 66 | 76 / 20 | 8.34 / 6.17 | 30.58 / 56.08 |
| Snippet and line number | `rg -no` | 22 / 21 | 82 / 15 | 8.25 / 6.78 | 13.63 / 21.83 |
| 250 consecutive changes | `cmp -l` | 15 / 12 | 562 / 1,889 | 8.14 / 9.36 | 13.02 / 86.76 |
| 250 consecutive changes | `fc /b` | 15 / 12 | 562 / 2,514 | 8.14 / 4.36 | 13.02 / 10.71 |
| 250 isolated changes | `cmp -l` | 18 / 12 | 1,262 / 1,925 | 8.15 / 9.36 | 9.16 / 48.95 |
| 250 isolated changes | `fc /b` | 18 / 12 | 1,262 / 2,566 | 8.15 / 4.36 | 9.16 / 6.77 |
| Copy 11 lines and report two fields | Python | 30 / 157 | 112 / 13 | 8.36 / 11.88 | 16.00 / 48.63 |

**A task that writes a file.** Save the one failed record from `jobs.csv` and report its job name and error code. Arguments plus output took **142** tokens for SpanPaw and **170** for inline Python. Both ran once and saved the same 380 bytes. Python printed two fields. SpanPaw also reported the match count, source version and commit status. If you already have a reusable script, you can avoid sending all 157 Python argument tokens each time.

**Test conditions.** Windows x64 with SpanPaw 0.7.1, jq 1.8.1, ripgrep 15.2.0, Python 3.12.14, DuckDB CLI 2.0.1, GNU cmp 3.12 from Git for Windows and Windows `fc.exe`. Each command ran once to warm up, then 31 times in shuffled order. The table shows medians. Time includes launching a fresh process and capturing its output. Memory is that process’s peak working set. Fixture creation, validation and tokenization ran outside the timer. File caches were warm. Resident services, complex SQL and cold disk reads need separate measurements.

- Argument tokens cover a compact JSON array with normalized executable names. Output counts cover all of stdout including the final newline. Both use tiktoken 0.14.0 and `o200k_base`. Prompts, platform wrappers, model calls and network costs are excluded.
- The JSON array has 100,000 objects. The CSV has 1,000 fields with quoted line breaks. The rank command uses a streaming `jq reduce inputs` filter. `rg -no` returns just the same excerpt and line number.
- Both binary inputs are 65,700 bytes. The consecutive group changes `[65400,65650)`. The isolated group changes every 262nd byte from offset 131 and uses `diff --packed --compact`. The verifier checks all 250 offsets and both original values at each offset.

[Input hashes, exact arguments, raw samples and p95](../examples/cli-tasks-v0.7.1.json) · [Generator and answer checks](../tools/compare_tasks.py)

</details>

<a id="log-polling"></a>

## Appending and polling

On a 1 GiB log, appending and syncing 100 bytes with a known version took **6.24 ms** over warm MCP and 4.26 ms with Python append and sync. A separate 12 KiB checkpoint read took **1.24 ms** over MCP. Windows medians over 21 warm runs, excluding the initial version lookup.

[Checkpoint coverage and recovery](guide.md#log-polling) · [Comparison with Python append and sync](benchmarks.md#large-io)

## Original bytes and reserialization

<details>
<summary><strong>Does the original spelling survive? Compare Python JSON serialization</strong></summary>

“Why did the checksum change if the settings are identical?” Compare a direct excerpt with compact JSON.

```powershell
.\spanpaw.exe write server-copy.json --from examples/settings.json --path /targets/1
```

```text
39 B   {"name": "server", "features": ["mcp"]}
36 B   {"name":"server","features":["mcp"]}
```

Python with `json.dumps(value, separators=(",", ":"))` emits the compact form. Both values parse identically. The original slice `[74, 113)` and the copy share the SHA-256 prefix `f289a5e60d50`. The compact form gives `c92c2777ddbd`.

**How much of the source changes?** The [reproducible check](../tools/check_edits.py) changes `ms` from `1.00` to `45` for numeric ID `2` in a 1,048,658-byte JSON file. A second record uses the string ID `"2"`.

| Check | Python `json.loads` → assign → default `json.dumps` | SpanPaw `--array /jobs --where 'id === 2' --path /ms --json 45` |
| --- | --- | --- |
| Data after parsing again | Same | Same |
| Unselected `ms` literal | `1.0` | `1.00` |
| Original bytes outside the change | Reserialization also changes whitespace and line endings | Byte-identical, including BOM and CRLF |

</details>

## Earlier full-file reads

**Whole-file check.** In a clean Git copy of v0.8.0, we reconstructed all **358 files** across 516 pairs of CLI and MCP replies. Each page matched its source bytes. The 1,987,922-byte cover in that release took 82 pages at the default 32 KiB reply limit. To repeat the check from a built checkout, run `python -B tools/check_full_read.py .\target\release\spanpaw.exe --tracked`. Counts vary by checkout. The report lists paths and hashes. Review it before sharing.

## Reproduce and report

Using SpanPaw requires no Python. To verify the current checkout, use Python 3.11+ and Rust. Run from the project root. Write tests use disposable copies.

```powershell
cargo build --release --locked
$sp = '.\target\release\spanpaw.exe'
python -B tools/check_reference.py $sp
python -B tools/check_entrypoints.py $sp
python -B tools/check_skill.py $sp
```

`check_reference.py` checks the bilingual tables and homepage coverage against the CLI and MCP interfaces. `check_entrypoints.py` replays the quickstart and checks the data and interface fingerprints. Pass the v0.8.0 binary with `--published` for shared examples only. Add `--tokens --office` with `tiktoken` and `openpyxl` installed for independent checks. Use `--rg` with the ripgrep executable to verify the matched line. `check_skill.py` runs the skill examples and checks their advertised count.

See [benchmark methods and raw runs](benchmarks.md) or the [user guide](guide.md). A small sanitized example, the expected answer and `--version` make a useful report. For sensitive issues follow [the security guide](../SECURITY.md).
