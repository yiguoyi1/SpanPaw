<p align="center">
  <img src="examples/brand/spanpaw-cover.png" width="100%" alt="SpanPaw · A red panda uses a magnifying glass to find one highlighted line in a file">
</p>

<p align="center">
  <a href="README.md">中文</a> · <strong>English</strong> · <strong><a href="https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.8">v0.9.8</a></strong> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SHA256SUMS">SHA-256</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-source.zip">Source</a>
</p>

# SpanPaw user guide

Read, search, compare and edit local files from the command line or an AI assistant.

**Windows x64** · [Portable ZIP with examples](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-windows-x86_64.zip) · [Read-only MCPB](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-windows-x86_64.mcpb) · [Checksums](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SHA256SUMS)

The binary has no publisher signature. Verify the download source and hash, then extract the ZIP to a new directory. Open PowerShell in the `SpanPaw` folder. The CLI runs offline.

<a name="quick-start"></a>

**Quick start** · The usual order is **program → command → file → options**. Try these two commands on the sample log.

```powershell
.\spanpaw.exe read examples/build.log --lines 1-3
.\spanpaw.exe search examples/build.log --contains ERROR --first
```

- **Read** the first three lines with `--lines 1-3`. The first line is `INFO build started`.
- **Search** for lines containing `ERROR` with `--contains ERROR`. The `--first` option stops at the first match, `E0308` on **line 4**.

In the JSON output, look in `items` for the location (`at`) and text (`value`).

<details>
<summary><strong>Show plain text or use your own file</strong></summary>

In PowerShell, convert the response to an object and select the text. This prints the first three lines of the log.

```powershell
$r = .\spanpaw.exe read examples/build.log --lines 1-3 | ConvertFrom-Json
$r.items.value
```

```text
INFO build started
INFO compiling telemetry
WARN using the default target
```

Paths start in the current directory. Replace `examples/build.log` with your own relative path and quote it if it contains spaces. To start in another folder, set `--root`. Both commands below read the same file.

```powershell
.\spanpaw.exe read examples/build.log --lines 4
.\spanpaw.exe --root examples read build.log --lines 4
```

</details>

## Basic commands

Try these on the bundled files. The `write` and `edit` examples use `--dry-run` to preview changes without saving them.

| Command | What it does and how to try it in PowerShell |
| --- | --- |
| `read` | **Read lines** 3 through 5, including both endpoints.<br>`.\spanpaw.exe read examples/build.log --lines 3-5` |
| `search` | **Count lines** containing `ERROR`. The sample has one.<br>`.\spanpaw.exe search examples/build.log --contains ERROR --count` |
| `inspect` | **Check the format and encoding** of the log. It contains UTF-8 text.<br>`.\spanpaw.exe inspect examples/build.log` |
| `sample` | **Preview one record** from the table. The first job is `fmt`.<br>`.\spanpaw.exe sample examples/jobs.csv --limit 1` |
| `query` | **Filter by status** to find the failed job (`build-cli`) and its error code (`E0308`).<br>`.\spanpaw.exe query examples/jobs.csv --where "status = failed" --select job,code` |
| `diff` | **Compare files by line** to see `workers` change from 2 to 4 and a new line, `retry=1`.<br>`.\spanpaw.exe diff examples/old.conf examples/new.conf --view lines` |
| `write` | **Preview an export** of line 4 to `error.txt`.<br>`.\spanpaw.exe write error.txt --from examples/build.log --lines 4 --dry-run` |
| `edit` | **Preview a replacement** of `workers=2` with `workers=4`.<br>`.\spanpaw.exe edit examples/old.conf --old "workers=2" --new "workers=4" --dry-run --show-changes` |
| `help` | **List options and examples** for `read`.<br>`.\spanpaw.exe help read` |

<details>
<summary><strong>Download, verify or build from source</strong></summary>

**Windows quick start** · Save the [ZIP](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-windows-x86_64.zip) and [its checksum](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.9.8/SpanPaw-v0.9.8-windows-x86_64.zip.sha256) in the same empty folder and open PowerShell there. Check the download source. These commands check the hash before extracting the kit and running five read-only steps. Core reads work offline without Python, a model or an API key.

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

**Try a real prompt.** Open the trusted kit directory in Codex and make the bundled executable or a read-only MCP connection available.

> Use `$query-local-files` to identify the failed web request in the sample data. Cite the PDF page, workbook cell and compressed log line. Leave all files unchanged.

**Build with Rust.** From the repository root, run the following with the default Cargo target directory on Windows.

```powershell
cargo build --release --locked
.\target\release\spanpaw.exe help --agent
```

On macOS or Linux use `./target/release/spanpaw`. On Windows replace `.\spanpaw.exe` below with `.\target\release\spanpaw.exe` after building. Extract kit upgrades to a fresh directory. Run `.\spanpaw.exe --version` to check the version. This kit reports `spanpaw 0.9.8`.

</details>

<details>
<summary><strong>Read directories, PDF, Word, PowerPoint, Excel, JSON and ZIP files</strong></summary>

Line, page, paragraph and slide numbers start at 1.

| Target | PowerShell command |
| --- | --- |
| List a directory | `.\spanpaw.exe read examples/brand` |
| Text on PDF page 2 | `.\spanpaw.exe read examples/incident.pdf --pages 2` |
| Word paragraph 14 | `.\spanpaw.exe read examples/incident.docx --paragraphs 14` |
| Slide 3 | `.\spanpaw.exe read examples/incident.pptx --slides 3` |
| Excel cells A22 through C22 | `.\spanpaw.exe read examples/traffic.xlsx --cells A22:C22` |
| Name of the first element in a JSON array | `.\spanpaw.exe read examples/settings.json --path /targets/0/name` |
| Cell C22 in an Excel workbook inside a ZIP | `.\spanpaw.exe read examples/incident.zip --member reports/traffic.xlsx --cells C22` |

Excel reads start on the first visible sheet. Add `--sheet Requests` to pick a sheet by name. PDF reads use the text layer by default. Scans need `--ocr` and a local OCR engine. Check the original if OCR adds spaces between Chinese characters. These can affect search results.

</details>

<details>
<summary><strong>Continue reading when the output spans several pages</strong></summary>

When `state` is `more`, repeat the same command with the value of `next` as `--cursor`. This example reads two lines at a time. The second call starts at line 3.

```powershell
$p = .\spanpaw.exe read examples/build.log --limit 2 | ConvertFrom-Json
$p.items.value
$q = .\spanpaw.exe read examples/build.log --limit 2 --cursor $p.next | ConvertFrom-Json
$q.items.value
```

Use `read FILE --full` for a whole file. Large files can still span multiple replies. `done` means the selected operation finished. `partial` means the scan covered only part of the input.

</details>

<details>
<summary><strong>How to save a change after previewing it</strong></summary>

1. Check the destination and the proposed change. Copy the returned `plan` value.
2. To save, keep the same paths and edits. Remove `--dry-run` and `--show-changes` if present. Add `--if-plan=VALUE`, replacing `VALUE` with the plan you copied.
3. Check that `committed` is `true` and use `read` to verify the result. If the file changed, preview again.

</details>

<details>
<summary><strong>Find the latest error, sample fields and bookmark the next page</strong></summary>

```powershell
.\spanpaw.exe search examples/build.log --contains ERROR --reverse --first --context 1
.\spanpaw.exe search examples/build.log --contains E0308 --snippet 6
.\spanpaw.exe inspect examples/traffic.jsonl --fields --sample-rows 3
```

- The last `ERROR` is three lines from the end. `context` keeps one line on either side in file order.
- `--snippet 6` keeps up to six characters on either side of the match, giving `error[E0308] expe`. `hit` points to the match and `at` to the whole line.
- `/http/status` is numeric in the first three requests. With `coverage="sample"`, later rows may have other fields or types.

**Resume after closing the terminal.** The bookmark `build-p2.spanpaw` contains paths and filters. Choose an unused name. The example reads lines 3 and 4 only after a successful save. To resume later, run the `next` line alone from the same root. Open only bookmarks you trust.

```powershell
$page = .\spanpaw.exe read examples/build.log --limit 2 --save-next build-p2.spanpaw | ConvertFrom-Json
$page
if ($LASTEXITCODE -eq 0 -and $page.state -eq 'more') {
    .\spanpaw.exe next build-p2.spanpaw
}
```

</details>

<details>
<summary><strong>Preview a directory, raw bytes, encoded text, a CSV with its header or a deletion</strong></summary>

These previews leave the originals intact. Choose unused destination names.

```powershell
.\spanpaw.exe write reports --kind directory --dry-run
.\spanpaw.exe write sample.bin --base64 QUJD --max-input-bytes 3 --dry-run
.\spanpaw.exe write note.txt --text OK --encoding utf-16le --bom --dry-run
.\spanpaw.exe write failed.csv --from examples/jobs.csv --where status=failed `
  --expect-matches 1 --include-header --dry-run
.\spanpaw.exe edit examples/build.log --lines 4 --delete --dry-run
```

- A directory preview checks the destination. It has no file edit `plan`.
- `QUJD` decodes to `ABC`, exactly the three-byte input limit. Encoding `OK` in UTF-16LE takes four bytes plus a two-byte BOM.
- The CSV filter requires exactly one failed record. Its 380 original bytes plus the 20-byte header give 400 bytes. Embedded newlines survive.
- Removing line 4 including its line ending would drop 66 bytes from the log, leaving 120 bytes.

</details>

---

<h2 align="center">Local files for AI agents</h2>

<p align="center">
  Trace a PDF claim to a log line. Return only the evidence you need. Preview an Excel edit inside a ZIP.<br>
  <img src="examples/brand/spanpaw-kit.svg" width="300" alt="Rust, CLI and MCP, works offline">
</p>

> **Which web request failed?** Check the report, spreadsheet and log. Give me the exact page, cell and line.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/evidence.mobile.svg">
  <img src="docs/assets/evidence.svg" width="100%" alt="web occurs in Word paragraph 14, PDF pages 1–2, slides 2–3, Excel rows 22–25 and log lines 21–24. The only 5xx is request 20 with status 503.">
</picture>
</p>

**Request 20 returned HTTP 503.** Page 2 of the PDF, slide 3, `Requests!C22` and log line 21 all point to the same incident. Excel has a header, so its row numbers run one ahead.

**Try the sample.** In the extracted `SpanPaw` folder, open [showcase.html](showcase.html#en) to switch between PowerShell, Shell and MCP. The page shows recorded results. To actually read the files, run `demo.cmd` or try this PowerShell command.

```powershell
.\spanpaw.exe query examples/traffic.xlsx `
  --where "service = web" --where "status >= 500" `
  --select request,status,source_line --compact
```

<details>
<summary><strong>See the matching item and verify the ZIP and gzip sources</strong></summary>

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

Read the archived workbook and compressed log without unpacking them by hand.

```powershell
.\spanpaw.exe read examples/incident.zip `
  --member reports/traffic.xlsx --cells A22:D22 --compact
.\spanpaw.exe read examples/traffic.jsonl.gz `
  --lines 21 --offsets --compact
```

`Requests!C22` is the number `503`. The decompressed log gives the original byte range `[1074, 1127)`. A reviewer can go straight to those 53 bytes.

</details>

<details>
<summary><strong>Only have a keyword? Locate the incident across five file types</strong></summary>

```powershell
.\spanpaw.exe search examples/incident.docx examples/incident.pdf `
  examples/incident.pptx examples/traffic.xlsx examples/traffic.jsonl `
  --contains web --locations --compact
```

This batch returns 13 positions, grouped by file. `--locations` leaves out the body text. Read the paragraphs, pages, slides and records you need next.

```powershell
.\spanpaw.exe read examples/incident.docx --paragraphs 14 --compact
.\spanpaw.exe read examples/incident.pdf --pages 2 --compact
.\spanpaw.exe read examples/incident.pptx --slides 3 --compact
.\spanpaw.exe read examples/traffic.jsonl --rows 21 --compact
```

Word paragraph 14 mentions the service. PDF page 2 and slide 3 identify the request. Each file has its own state and version. Check every item, including failures. See the [fixture checks](examples/multiformat-v0.7.1.json).

</details>

## Can I review both config changes together?

**v0.9.8** · Run these commands from the kit root. They search and preview changes without writing to the files.

Both files set `format=json` on line 2. Check the surrounding lines to distinguish the two-worker config from the four-worker one. Then preview a switch to `text` on line 2 of those two files only.

```powershell
.\spanpaw.exe search examples --glob "*.conf" --contains "format=json" --context 1 --compact
.\spanpaw.exe pipeline examples/old.conf examples/new.conf --lines 2 --replace format=json format=text --dry-run --show-changes --compact
```

| What needs checking? | What the example returns |
| --- | --- |
| Which files matched? | One line in `new.conf` and one in `old.conf`. Each ordinary hit carries `at.path`, `at.line` and a file `version` for follow-up. |
| Which bytes would change? | Only `[10,21)` in each original. The worker counts, retry setting and line endings stay intact. `committed` is empty and the group has one `plan`. |
| What if the second file changed during review? | Approval rechecks every input before writing. A change detected in the second file leaves the first untouched. Once writes begin, commits and readbacks run in order. A failure stops the rest and `committed` lists earlier changes. |

### Can I change just the lines I found?

**Find `canary`, then change `blue` on those lines.** Both files also use `blue` for stable traffic. Pass the matching lines and file versions straight into a preview. No need to copy line numbers or write a plan.

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

| File | Selected in the preview | Left alone |
| --- | --- | --- |
| `deploy.json` | Line 3, `"blue"` → `"green"` | Line 2, `stable` |
| `workers.csv` | Line 3, `web-02,blue` → `web-02,green` | Line 2, `web-01,blue` |

Both steps report `change_count:1` and `committed` is empty. `--from-search` treats only the supplied lines as text. The old value must occur exactly once per line. A file version mismatch stops the review. For paged results, restart without `--cursor` using `--locations --limit 1024 --max-bytes 1048576`. A continued page is rejected even when it says `done`. Stop here for preview-only requests. [Approval, paging and limits](docs/pipeline.md#search-to-edit)

### What if the field matters?

**Now try three different edits.** Switch the canary from `blue` to `green` while keeping stable on `blue`. Both environments share an INI file, a JSON document and a CSV table. This preview leaves all three untouched.

```powershell
.\spanpaw.exe --root examples/canary pipeline --file review.json --dry-run --compact
```

| File | Select the canary only | Actual preview |
| --- | --- | --- |
| `routes.ini` | `channel=blue` in lines 4–5 | `channel=green` |
| `deploy.json` | JSON Pointer `/canary/channel` | `"green"` |
| `workers.csv` | Rows satisfying `pool=canary` and `channel=blue` | The second data row's `channel` becomes `green` |

**Skip repeated edit text on MCP approval.** In a supported private session, opt into `reuse:true` on both calls. After approval, send the plan and repeat each step’s ID, operation, file and any backup path in order. In a two-file test with 64 edits, the two requests together used 1,043 input tokens with reuse and 1,940 with repeated edits. [Requests and limits](docs/pipeline.md#group-reuse)

For a known bulk replacement, use `--summary` on group preview and approval to check each path and change count. The preview keeps change flags and planned backups but omits positions and samples. Use the usual preview or `--show-changes` to examine individual edits.

[See the three steps](examples/canary/review.json) · [Apply on a copy, verify and handle conflicts](docs/pipeline.md#group-review)

**Choose by task.** Use `rg -n` for a quick name lookup. Use `search --glob` to carry paths, original positions and versions into the next step. For one file, scope `edit --old … --new …` with `--lines`. Each old value must occur once per file by default. Add `--all-matches` to preview every occurrence. Different edits can [share a single review](docs/pipeline.md#group-review). Python works well for computed values and conditional logic.

## Put the location to work

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/strengths.mobile.svg">
  <img src="docs/assets/strengths.svg" width="100%" alt="Read by position, set token and byte limits, resume mid-record, copy original bytes, stop at the first hit and control where an agent can write.">
</picture>
</p>

**Choose by task.** MCP starts read-only. `io_write` requires a creation grant. `io_edit` also requires permission to modify files. Expose `io_pipeline` explicitly with `--tools`.

<!-- spanpaw:commands -->

| Task | CLI | MCP |
| --- | --- | --- |
| Discover the format, encoding, fields and available operations | `inspect` | `io_inspect` |
| Preview a few items to choose a reading strategy | `sample` | — |
| Read by line, page, cell, path or byte, or page through a whole file | `read` | `io_read` |
| Find literal hits, locations, context or counts in a file or a filtered tree | `search` | `io_search` |
| Filter rows, project fields, count and rank groups | `query` | `io_query` |
| Compare lines or bytes with positions and values from both sides | `diff` | `io_diff` |
| Create files or directories, export original bytes, append or replace with guards | `write` | `io_write` |
| Preview, restrict matches to lines, edit, save a copy or keep a backup | `edit` | `io_edit` |
| Resume a bookmark. In MCP pass cursor to the original tool | `next` | — |
| Reuse ranges, verify exports, combine counts or review edits across files | `pipeline` | `io_pipeline` |
| Look up a receipt by key and optionally check a target or backup (v0.9.7) | `status` | `io_status` |
| Serve local tools under explicit grants or print client settings | `mcp` | — |
| Inspect one command or use help --agent for the short reference | `help` | — |

<!-- /spanpaw:commands -->

From the kit root run `.\spanpaw.exe help --agent` for short examples. The [option reference](docs/guide.md#option-reference) lists the commands and MCP field for each option.

### The append succeeded, but the reply got lost. What happens on retry?

**v0.9.8** · Put a copy of `spanpaw.exe` in an empty directory. This PowerShell example discards the append reply, looks up the key and repeats the request. Both folders are new for this example.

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

`status` gives two kinds of evidence. `receipt.committed:true` records a previous publication. `observed.state: version_matches` means the current destination still matches the staged version. The repeated request returns `replayed:true` and the file contains just one `done` line.

Use a unique key per approved mutation. If the state is `unknown`, keep the key and inspect the destination. For an interrupted plan, `confirmed` is a lower bound. No automatic resume or rollback runs. Keep the private receipt directory separate from the data root and retain it. Ordinary calls need no configuration. For MCP, enable the store on the server and select `write,status`. [Recovery guide](docs/recovery.md) · [Roadmap](docs/roadmap.md)

<a id="log-polling"></a>

### What arrived since the last log check?

**v0.9.5** · Create a disposable file, record its end, append one event and read just the new bytes. The last call returns `step=42` with its newline at `[6,14)`. The example leaves the file in the current directory.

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

- **Reading a log** only needs `read --since end` and the returned `checkpoint`. Pass it to `--since` to read a UTF-8 chunk or use `--as binary` for bytes. On `more`, continue with the latest checkpoint. Inspect rotation, truncation or sample mismatches before restarting. A checkpoint samples up to 4 KiB of history. Use it only for append-only files.
- **Writing a log** defaults to `staged`, which prepares the whole result and supports previews and backups. Choose `direct` only if you accept the risk of a partial record after interruption. It requires a reviewed version and reads back the added range after syncing. A staged replacement invalidates the old checkpoint. On `COMMIT_UNKNOWN` or a missing receipt, check the bytes at the old end before retrying.

On a 1 GiB log, appending and syncing 100 bytes with a known version took **6.24 ms** over warm MCP and 4.26 ms with Python append and sync. A separate 12 KiB checkpoint read took **1.24 ms** over MCP. Windows medians over 21 warm runs, excluding the initial version lookup.

[Checkpoint coverage and recovery](docs/guide.md#log-polling) · [Comparison with Python append and sync](docs/benchmarks.md#large-io)

<a id="range-edit"></a>

### How do I change ten bytes without overwriting the original in place?

Try a two-byte preview on the sample you just created. The digits in `step=42` occupy bytes 11 and 12. The end offset is exclusive.

```powershell
.\spanpaw.exe edit $log --bytes 11:13 --text 43 `
  --if-version $saved.version --dry-run --show-changes
```

Expect `change_count:1`, `committed:false` and `bytes_written:0`. A ten-byte edit at 1 MiB uses `--bytes 1048576:1048586`. On a file of at least 8 MiB, a same-path edit guarded by `--if-version` can clone the data into a staging file if every replacement keeps its width. The clone takes the edits and replaces the original after validation. When cloning is unavailable, SpanPaw stages a full copy. Keep space for that fallback. Reviewed plans and backups can add a full pass. [Conditions and recovery](docs/guide.md#log-polling) · [Measured costs](docs/benchmarks.md#large-io)

### What if the file changed while you were reviewing it?

Insert request 99 just before request 20 on line 21 of a copy of the log. Both are valid JSON and both are **53 bytes**. Reading yesterday’s byte range succeeds and quietly selects the wrong request.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/moving.mobile.svg">
  <img src="docs/assets/moving.svg" width="100%" alt="Request 99 took the old position of request 20. The version check blocked the copy. A fresh lookup found request 20 on row 22.">
</picture>
</p>

With `--if-source-version`, the copy stops with `VERSION_CONFLICT`. The old cursor returns `STALE_CURSOR`. Querying by ID finds request 20 on line 22.

<details>
<summary><strong>Copy the reviewed range and handle a conflict</strong></summary>

| Information carried forward | Observed result |
| --- | --- |
| Only `[1074, 1127)` and `--expect-bytes 53` | The length check passed and saved request **99**. |
| Add the original `version` | `--if-source-version` detected the change. The call returned `VERSION_CONFLICT` and created no file. |
| Try to resume the old bookmark | `STALE_CURSOR` signaled that a fresh query was needed. |
| Retain the business key `request = 20` | The agent found it again on line **22** at `[1127, 1180)`. All 53 saved bytes matched the reviewed record. |

**Keep the source, version, position and business key between turns.** Positions allow direct reads. Versions guard reuse. A stable key lets you look up a record again. Versions use metadata such as file identity, size and modification time. Some changes can go undetected. Keep and compare a digest when byte equality matters.

**Save the reviewed version.** This example takes the version and byte range from the query. Ranges include the start and exclude the end.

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

The example above shows the unchanged path. Only re-query by ID if the latest contents are acceptable. If you must preserve the exact historical record, save a copy at review time. A version marker cannot restore old content. Run `python -B tools/check_examples.py .\spanpaw.exe` to reproduce the insertion and blocked write on a temporary copy.

</details>

### One cell changed. Are the nine formulas still current?

For a demo copy, change `Requests!C22` from `503` to the number `200`. Start with a preview. The original archive stays intact and no output is created.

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

**Preview**　`503 → 200` · `committed=false` · `0 B` written · `formula_cells=9`. Stop here for a preview-only request.

<details>
<summary><strong>After approval, save review.zip and check the copy</strong></summary>

Use the same PowerShell session and the same arguments. Commit only after approval. `review.zip` must be a new name.

```powershell
& $sp @patch --if-plan $preview.plan
if ($LASTEXITCODE -ne 0) { throw 'Commit failed' }
& $sp read review.zip --member reports/traffic.xlsx --sheet Requests --cells C22
```

Independent checks with `zipfile` and `openpyxl` verify that the source ZIP is byte-identical, four other members retain their content and the new cell is numeric `200`. The nine formulas in `Services` remain, with stale cached values cleared. **Recalculate in a spreadsheet application before citing totals.**

</details>

### The match is one line. The record spans eleven.

In `jobs.csv`, `rg --no-config failed examples/jobs.csv` finds line 3. Compiler diagnostics, source and blank lines follow inside the same quoted field.

The first command reads two fields. With permission to save, the second creates `failed.txt` in the current directory.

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

Receipt excerpt. The default requires one match. `--report-fields` restricts the receipt. **The saved file contains every field.** Python’s `csv` reader identifies the same boundaries. Joining those source lines gives 380 identical bytes with SHA-256 prefix `53aab3646799`.

A 1 MiB record spanning **15,421 lines** can also stay on disk. The receipt includes just two business fields alongside the verification data, with a measured median of **116 tokens**.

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

**How much of the source changes?** The [reproducible check](tools/check_edits.py) changes `ms` from `1.00` to `45` for numeric ID `2` in a 1,048,658-byte JSON file. A second record uses the string ID `"2"`.

| Check | Python `json.loads` → assign → default `json.dumps` | SpanPaw `--array /jobs --where 'id === 2' --path /ms --json 45` |
| --- | --- | --- |
| Data after parsing again | Same | Same |
| Unselected `ms` literal | `1.0` | `1.00` |
| Original bytes outside the change | Reserialization also changes whitespace and line endings | Byte-identical, including BOM and CRLF |

</details>

### An exact zero can still miss a worksheet

```powershell
.\spanpaw.exe search examples/traffic.xlsx --contains error_rate --count --compact
.\spanpaw.exe search examples/traffic.xlsx --sheet Services --contains error_rate --locations --compact
```

The first returns `state=done`, `exact=true`, `count=0` and **`sheets_not_scanned=1`**. That zero covers `Requests`. The second finds the header in row 1 of `Services`. Use `read examples/traffic.xlsx --view sheets` before answering a workbook-wide question.

<details>
<summary><strong>When to double-check a miss in a PDF, formula, scan or damaged record</strong></summary>

A PDF prints `12` above `34`. Elsewhere it draws `RESULT 12` and `48` in separate runs on the same line. Searching for `1234` should miss and `RESULT 1248` should match. SpanPaw uses text positions and glyph widths to distinguish these cases. Both are regression tests.

| What can go wrong | What you can verify |
| --- | --- |
| Chinese text in PDFs printed from Edge, fillable forms | `ToUnicode` and `ActualText` recover the phrase “第一份中文文件”. A test form matched on one page both before and after flattening |
| Mixed Chinese and numeric text in Word PDFs | `共计1248件` matched in all four Word 16 exports. Control lines in SimSun, Microsoft YaHei and DengXian retained the typed spaces in `共计 1248 件` |
| Word symbols, pronunciation guides and slide equations | `5 μm` keeps its unit, “长沙” stays searchable and `37.5±0.08 mg/L` keeps its value. Unsupported symbols and equations flag the paragraph or slide |
| Excel decimals, chart sheets and filled formulas | `rate = 0.07` finds a value saved as `7.0000000000000007E-2`. List chart sheets and check how references move as a formula fills across cells |
| Older text encodings, ZIP names and scanned pages | Open common GBK entry names, get an encoding hint for NULs in unmarked UTF-16, and read adjacent Han characters such as “实验报告编号” together with Windows OCR |

When you see `state: partial` or `exact: false`, check for omitted content or an encoding hint before treating `count: 0` as evidence of absence. [What changed across 15 reports and where the limits are](docs/guide.md#v070-checks)

### Can you recover line 3 when line 2 is malformed?

```powershell
$lines = @('{"id":1}', '{broken', '{"id":3}')
$lines | .\spanpaw.exe query - --as jsonl --rows 3 --compact
$lines | .\spanpaw.exe read - --as jsonl --lines 3 --compact
```

The record query reports `INVALID_DATA` on row 2 and exits with code 3. Reading by physical line retrieves the text `{"id":3}`. This recovers the line without establishing that the file is valid JSONL. Each command receives a fresh copy of the same input.

### Were there only five errors?

```powershell
$filter = @('query', 'examples/traffic.jsonl', '--pointers',
  '--where', '/http/status >= 500', '--count-by', 'service', '--compact')
.\spanpaw.exe @filter --max-scan-bytes 1024
.\spanpaw.exe @filter
```

| Scope | Response | What you can report |
| --- | --- | --- |
| First 1,024 bytes | `partial` · `exact=false` · `count=5` | So far, three for api and two for worker. More services could follow. |
| Whole file | `done` · `exact=true` · `count=6` | One more for web. The missing entry was request 20 from the opening example. |

The first call intentionally exits with code 5. To keep the answer short while scanning the whole file, cap output with `--max-bytes` or `--max-tokens`.

### Can a PDF contain a ticket number that search misses?

Open this [three-page synthetic scan](examples/scanned-tickets.pdf). Ticket **73122** is visible on page 2, yet the text search returns `done` and an empty list.

```powershell
$pdf = 'examples/scanned-tickets.pdf'
.\spanpaw.exe search $pdf --contains 73122 --locations --compact
.\spanpaw.exe read $pdf --pages 2
.\spanpaw.exe read $pdf --ocr --pages 1-3
```

**Check coverage first.** The response reports `text_only=true` and `pages_without_text=3`. Reading page 2 also reports `no_text=true`. The last command requires a local OCR engine. Windows OCR and Tesseract both found the number on page 2 here. Some fine print was missed. Verify critical text against the page image.

### Why does a copied Windows CSV record look garbled?

The source is UTF-16LE with a byte order mark (BOM). A **66-byte** excerpt from the middle contains neither the BOM nor the header. Reopen it with `source.encoding` from the write receipt.

```powershell
$r = .\spanpaw.exe write part.csv --from examples/windows-jobs.csv `
  --where 'status = failed' --report-fields id,status | ConvertFrom-Json
if (-not $r.committed) { throw 'Check the write receipt' }
.\spanpaw.exe read part.csv --encoding $r.source.encoding --no-header
```

The original range is `[56, 122)`. Reading without a header preserves the first value as `002`, including the leading zeros. The Chinese text, embedded line break and quotes in the third column survive as one logical record.

### If one file is missing, do you need to repeat the whole search?

The second file is deliberately absent. The batch returns `partial` and the CLI exits with code 5.

```powershell
.\spanpaw.exe search examples/build.log examples/no-such-file.txt `
  --contains ERROR --locations --compact
```

The search in `build.log` finished. The error is on line 4 at `[74, 140)`. The second file has its own `NOT_FOUND` error. Keep the successful result and retry only the corrected path. Recheck the first version if the file may have changed.

**Replay these cases** with `python -B tools/check_examples.py .\spanpaw.exe`. The core checks include the PDF text layer. Optionally add `--tokens` for tiktoken with the o200k_base vocabulary, `--jq jq` for jq or `--ocr` for local OCR. [The recorded results](examples/edge-cases-v0.7.1.json) omit machine paths and raw cursors.

**More ways to use it.** Search up to 64 files in one call. For a complete text or binary file, use `read --full` and verify consecutive ranges and versions. A small preview of the bundled cover uses about 94% fewer image bytes. A persistent MCP session can reuse parsed documents or disable document caching for sensitive tasks.

For a short text file, a single JSON value, recursive code search or a table join, consider `cat`, `jq`, `rg` or DuckDB respectively. SpanPaw is most useful when a task needs **mixed formats, source positions, bounded replies or exact copies**.

</details>

### When is another tool worth using?

`rg` is a good way to find a line. The extra work starts when an agent has to save **the exact record you reviewed** or change **just the cell you approved** and show its work.

| Deliverable | What the usual command gives you | What SpanPaw adds |
| --- | --- | --- |
| A multiline CSV error | `rg failed` finds a 55-byte line | All **380 original bytes**, with job, code and position on a receipt |
| A JSON node in its original spelling | `json.dumps` in compact mode emits 36 equivalent bytes | All **39 source bytes**, including three spaces |
| Yesterday’s approved record | The old offset and length still fit a different request | Reject a stale copy by source version and locate the request again |
| One cell in a zipped workbook | In Python, combine `zipfile` and `openpyxl` to read, edit and repack | One preview with both values, a recalculation flag and a plan for approval |

You can script each task. SpanPaw puts **position, version, coverage and outcome** in a shared CLI and MCP response. Use the bundled files to check the differences above.

<a id="shared-counts"></a>

### One failed request, three ways to count it

Request 20 returned HTTP 503. It belongs to three sets in the sample log — all failures, failures with a request number of at least 16, and failures from the web service. Ask for all three counts in one call. **A row can count toward several totals.**

```powershell
.\spanpaw.exe pipeline --file examples/overlapping-counts.json
```

In the [read-only plan](examples/overlapping-counts.json), the last two steps pin the first version with `if_version_ref`. Check for three `exact:true` results, matching file versions and `committed:[]`. Expect **6, 2 and 1**. The sets overlap, so adding the counts would double-count requests.

Use `query --count-by` for groups on one field. For overlapping conditions, place compatible counts on the same file together. v0.9.5 can scan once. Budget the full input for each step. [How sharing and limits work](docs/pipeline.md#shared-counts)

<a id="cross-format-counts"></a>

### The log has one web failure. Does the workbook in the ZIP agree?

<a id="inspect-capabilities"></a>

**v0.9.8** · From the kit root, check whether Excel stores `status` as a number or text. Then compare four sources in one read-only call.

```powershell
.\spanpaw.exe inspect examples/traffic.xlsx --fields --capabilities
.\spanpaw.exe pipeline --file examples/cross-format-counts.json
.\spanpaw.exe pipeline --file examples/overlapping-counts.json --compact
```

1. `--fields --capabilities` identifies numeric `status` and lists `count` and `sheet` in `operations.pipeline.query`. `sheets_not_scanned:1` means a second worksheet remains unchecked. `packed_views.read` lists `records`, so use `read examples/traffic.xlsx --view records --packed` to pack workbook rows.
2. The [plan](examples/cross-format-counts.json) counts requests with `service = web` and status ≥ 500 in JSONL, gzip, the `Requests` worksheet and its copy inside a ZIP. Expect **1** in each. `expect_count` stops the plan on a mismatch. Equal totals alone cannot identify the record. Check request 20 for that.
3. The last command repeats the three counts above. `--compact` keeps **6, 2 and 1** and each `exact` flag. For `source_ref:"failed"`, look up the shared version and scope once in `results.failed`.

[Counting worksheets, document text and archive members](docs/pipeline.md#document-counts)

### We use SpanPaw on this repository

Run from the root of the v0.9.8 kit or its source checkout. Find the first mention of `Requests!C22` in each README, then read the agent brief’s token count from the report.

```powershell
.\spanpaw.exe search README.md README.en.md `
  --contains 'Requests!C22' --first --locations --compact
.\spanpaw.exe read examples/agent-interface-v0.9.8.json `
  --path /costs/agent/tokens --compact
```

The first command locates the first mention of the cell in both files and reports each version. The second reads one number from the report. The v0.9.8 brief includes 20 templates and measures 498 tokens.

### Let the agent send the text once

**Batch reads and approval** · Read consecutive lines with one starting number. Preview multiple edits together and reuse the reviewed arguments on approval. Try these commands in the kit. The samples stay unchanged.

```powershell
.\spanpaw.exe read examples/build.log --lines 2-4 --packed --compact
.\spanpaw.exe search examples/build.log --contains ERROR --offsets --packed --compact
.\spanpaw.exe query examples/traffic.jsonl --pointers --select request,/http/status,service --packed --compact
.\spanpaw.exe edit examples/build.log --replace ERROR WARN --replace telemetry metrics --compact --dry-run
```

- **Three lines, one starting number.** With `first_line=2` the compiler error in `items[2]` is on line 4. At 350 tokens per reply, the first 50 lines of `src/read.rs` took four calls as objects and two packed. Line numbers and blank lines survive.
- **Keep search positions and project columns.** Read search results in `columns` order. `[4,74,140,…]` locates line 4 at source bytes `[74,140)`. The first query item `[1,[0,503,"api"]]` gives row 1 and its values in `value_fields` order. A missing field keeps the object keyed so it remains distinct from `null`. Keep `--packed --compact` on later pages.
- **Two changes, one preview.** The spans are `[[34,43,7],[74,79,4]]`. Bytes 34 through 42 would become seven bytes. The other five bytes would become four. The preview writes zero bytes. Each old string must occur once and matches must be disjoint. Check `changes_omitted` beyond eight preview entries. An error’s `edit_index` counts from 1 in input order.
- **Approve 64 replacements without sending them twice.** On a supporting MCP server, opt into `reuse:true` on both `io_edit` calls. After approval repeat just the paths, `reuse` and `if_plan`. Add `verify:true` for a full byte check. Stop after the preview if that is all the user requested. In the [bundled measurements](examples/agent-cost-v0.9.8.json), the approval request for 64 changes took a median **40 tokens**, including tool name and arguments.

**Did the write succeed?** After approval, use `--if-plan` with the reviewed plan and add `--verify` to the CLI edit. For `VERIFY_FAILED` with `committed:true`, inspect the published file before retrying. MCP `reuse` lasts five minutes in the same process and allows one submission attempt. On `PLAN_EXPIRED`, preview again and get fresh approval.

**Verify the bytes and the intended result.** In v0.9.8 add `verify:true` to an approved `edit` step, then have `search` assert that the new value occurs on exactly one line. The first check reads back the full result and compares its digest. The second tests the requested outcome. Check the IDs in `committed` before retrying. [Preview and verify in two calls](docs/pipeline.md#verified-change)

[Two real requests](skills/query-local-files/references/writing.md) · [Measurements with rg, jq and Python](docs/benchmarks.md#agent-cost)

## What else can it handle?

The CLI handles files, directories and standard streams. Address text by line or byte, tables by record or field, and Office or PDF content by position. Inspect image dimensions or request a thumbnail. Read, compare and copy any binary by byte range.

<details>
<summary><strong>Format support, selectors and limits</strong></summary>

| File | Try this | Limits and interpretation |
| --- | --- | --- |
| PDF | `--pages 2-4` for the text layer, `search --locations` for matching pages, `read --ocr` for scans. | An empty text layer may hide an image. Layout and reading order can differ. |
| Word `.docx` | Select paragraphs in the main story, including table cells. | Headers, footnotes, comments and text boxes are outside this view. |
| Excel `.xlsx` | `--view sheets` lists sheets. `--cells A22:D22` reads cells. `query` filters, projects and groups. | Defaults to the first visible worksheet. Use unique field names in row 1. Formulas use cached values. Dates can appear as serial numbers. |
| PowerPoint `.pptx` | `--slides 2-3` reads slide text and tables in presentation order. Search returns slide numbers. | Hidden slides are flagged. No chart or layout reconstruction or speaker notes. |
| ZIP, JAR, WHL, EPUB | `read` lists entries, `search` matches names and `--member` selects one entry to read or query. | One level of regular stored or deflated entries. EPUB is handled as a container. |
| `.gz` | Query `.jsonl.gz` or `.csv.gz` and search compressed logs directly. | Member positions refer to expanded bytes. `--full` without a member reads the original archive. |
| JPG, PNG, GIF, WebP, BMP | `inspect` gets dimensions, `--max-edge` sends a preview, `--view image` sends the original. | Previews are still images. Originals may contain location metadata. |
| CSV, TSV, semicolon or pipe tables | Filter, group, locate headerless rows and copy multiline records. | Positions count records. Quoted line breaks stay in the same record. |
| JSON, JSONL, NDJSON | Use JSON Pointers, filter arrays, select fields and count groups. | One JSON document is capped at 32 MiB. Prefer JSONL for long streams of records. |
| Jupyter, GeoJSON, HAR | Read code cells, feature properties or requests with JSON selectors. | Notebook code is never executed. |
| Logs, source, Markdown, TOML, YAML, JSONC | Search lines, return context, read backwards, compare and copy original bytes. | No syntax parsing for these languages. In addition to Unicode, specify GBK, GB18030 or Windows-1252 explicitly. |
| Legacy DOC, XLS, PPT, SQLite, Parquet and other binaries | Read byte ranges, compare, read the whole file or copy it. | Use a dedicated tool to query the internal structure. |

`read --full` returns the original source, with Base64 for binary files. To read all the extracted text, omit the page or paragraph range and follow `next` to `done`. PDF pages with `no_text:true` yielded no text. Check `pages_without_text` before inferring absence. For Word, review the original equations in the paragraphs listed under `math_omissions`.

MCP does not accept standard streams (`-`). Remote URLs are unsupported. Structured input is capped at 32 MiB per PDF, Office file, image, JSON document or archive. Individual Office XML parts allow 32 MiB, with 64 MiB of XML per XLSX/PPTX request. ZIP allows 32,768 entries and 32 MiB per expanded member. A line, record, page, paragraph or cell can carry up to 8 MiB. Use `read --full` for long sources.

</details>

### What can I change, and how do I check it?

| File | What you can change | What to verify |
| --- | --- | --- |
| Text, config, binary | Insert lines, replace a literal or patch multiple byte ranges | YAML and TOML use text edits. Check syntax with a parser afterwards |
| JSON, JSONL, CSV, TSV | Update a value by path or change a field in matching records | Check the match count first. Keep IDs with leading zeros as strings |
| Word, PowerPoint, PDF | Create, append or replace text by paragraph, slide or page | Check the layout. PDF edits require mappable text. Scanned pixels are outside that scope |
| Excel | Create a workbook, append rows or write a cell or rectangle | Protected regions and formula cells reject edits. Recalculate when prompted |
| Still images | Crop, rotate, resize, cover rectangles or save to a different format | Check orientation and dimensions. Re-encoding strips metadata |
| ZIP, gzip | Edit one ZIP member or the contents of a gzip file | One archive layer. Read the copy with the same selector |

**Unsure which arguments to use?** Ask SpanPaw to build a preview template for the file.

```powershell
.\spanpaw.exe inspect examples/incident.zip --member reports/traffic.xlsx --edit-hints
```

`edit_hint.preview` includes the member name, current version and `dry_run=true`. Replace the placeholders `A1` and `<text>` after reading the target. Save a copy with `--output` or keep the original with `--backup` when editing in place. If MCP in v0.9.8 reports `output_only`, follow `edit_hint.next` and preview a copy under the write root. The original stays unchanged.

<details>
<summary><strong>Edit Word, slides, PDF text, CSV, images or gzip</strong></summary>

Use `$sp = '.\spanpaw.exe'` below. Confirm that the old values may be shown before requesting a preview.

| Task | Try a preview |
| --- | --- |
| Update a service name inside a Word table | `& $sp edit examples/incident.docx --paragraphs 14 --old web --new frontend --dry-run` |
| Edit a table on slide 2 | `& $sp edit examples/incident.pptx --slides 2 --old web --new frontend --dry-run` |
| Change actual PDF text on page 1 | `& $sp edit examples/incident.pdf --pages 1 --old OVERVIEW --new REVIEWED --dry-run` |
| Change only request 20 in a gzip log | `& $sp edit examples/traffic.jsonl.gz --where 'request === 20' --path /http/status --json 200 --dry-run` |
| Create a sheet while keeping leading zeros | `` & $sp write tasks.xlsx --sheet Tasks --text "ID`tStatus`n001`tDone" --dry-run `` |
| Find the right selector | `& $sp inspect examples/incident.docx --edit-hints` returns an `io_edit` preview template with the current version. |

Still images support cropping, rotation, resizing and rectangle fills. Send these arguments to `io_edit` to preview a WebP copy with a 480-pixel long edge. This requires a write grant for `out` and `--allow-edit`.

```json
{"resource":"examples/brand/spanpaw-cover.png","json":"{\"max_edge\":480}","output":"out/preview.webp","dry_run":true}
```

**Reproduce the checks** with `python -B tools/check_document_edits.py $sp`. The six preview responses here measured **337–491 bytes** without source snippets. Across three Office samples, 76 untouched parts remained byte-identical. Add `--independent` to open results with other libraries and compare rendered pixels on the untouched PDF page.

**Limits**　PDF edits need an editable text layer and supported glyphs. Check page layout after replacement. A spreadsheet application recalculates formulas. Image re-encoding drops the original metadata. Originals, backups and unused strings can retain old content. These operations are unsuitable for secure redaction.

Mark the `build-cli` job as `reviewed` and keep the original report as evidence. The agent supplies a row condition, a column and a value. The table stays local.

```powershell
$sp = '.\spanpaw.exe'
$change = @('edit', 'examples/jobs.csv', '--where', 'job = build-cli',
            '--field', 'status', '--text', 'reviewed', '--output', 'reviewed.csv')
$preview = & $sp @change --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Preview failed' }
$preview.changes
```

| Match | Original bytes | Change | Bytes written by preview |
| --- | --- | --- | --- |
| `status` in data row 2 | `[56, 62)` | `failed` → `reviewed` | **0** |

After review, run this line to create a 464-byte `reviewed.csv`. The source stays at 462 bytes. The call stops if the destination exists, the match count differs from one, or the source or proposed result differs from the preview.

```powershell
& $sp @change --if-plan $preview.plan
```

| Task | What the agent can use |
| --- | --- |
| Change a nested JSON value | `edit examples/settings.json --path /paths/reports~1daily --text archived --dry-run` keeps unrelated numeric literals, indentation and spaces intact |
| Insert around a line | `--lines 3 --insert before --text TODO` puts a new line before line 3. Use `after` for the other side. No need to echo the anchor line |
| Apply several text changes | All selectors in `--edits` refer to the original file. Overlap stops the whole batch |
| Append or replace a file | `write --mode append` or `replace`. Default staging accepts a preview's `--if-plan` or a reviewed `--if-version` and supports `--backup`. [Direct append](#log-polling) requires a version and cannot back up |
| Limit client access | MCP starts read-only. `--write-root out` grants creation only. Add `--allow-edit` to permit updates there |

**Can the agent undo a change?** A stale retry returned `VERSION_CONFLICT`. Restoring from backup with both versions from the receipt reproduced every original byte. The model never needs the whole file. Allow space for a complete staged result when using the default strategy. [Preview, apply and restore](docs/guide.md#guarded-edits)

</details>

### When you need an answer, aggregate locally

Which two services had the most 5xx responses? Filter, group and rank in one call.

```powershell
.\spanpaw.exe query examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' `
  --count-by service --limit 2 `
  --compact
```

The 24-row fixture gives six errors. `api` has three, `worker` two and `other` one. Limiting the result to two groups still counts every matching record. [Nine-run test](examples/workflow-v0.7.1.json)

### Choose the right view for a complete read

| Goal | Start with | Check |
| --- | --- | --- |
| Every original byte | `read FILE --full --compact` | Start at zero. The version stays the same, byte ranges meet and the last `end` equals `size_bytes`. |
| All extracted Word or PDF text | `read FILE` without a page or paragraph range | Follow `more`. Check `no_text` and which parts the format supports. |
| A full local copy | `write NEW_FILE --from FILE` | Verify `committed` and `bytes_written`. Only a receipt returns to chat. |
| A specific answer | `search --locations`, `query --select` or `--count-by` | Check `state` and the count’s `exact` flag. One early hit cannot prove uniqueness. |

For each page, supply `next` as `--cursor` on the same selection and version. Decode binary `data_b64` separately for each page. A long record can span replies. Reassemble it by `fragment.offset`.

**Whole-file check.** In a clean Git copy of v0.8.0, we reconstructed all **358 files** across 516 pairs of CLI and MCP replies. Each page matched its source bytes. The 1,987,922-byte cover in that release took 82 pages at the default 32 KiB reply limit. To repeat the check from a built checkout, run `python -B tools/check_full_read.py .\target\release\spanpaw.exe --tracked`. Counts vary by checkout. The report lists paths and hashes. Review it before sharing.

<details>
<summary><strong>Rebuild and verify a complete file in 512-byte replies</strong></summary>

Run this Python 3 example from a trusted kit or a repository built in Cargo’s default release directory. It prints 1286. The small limit is deliberate for this example. Decode each binary page separately. For text pages concatenate the text values in order.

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
<summary><strong>State, exit codes and recovery</strong></summary>

An empty result might cover the whole input or only part of it. This six-line log has an error on line 4.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="examples/brand/spanpaw-mobile.svg">
  <img src="examples/brand/spanpaw-match.svg" width="100%" alt="Line 4 of build.log points to src/report.rs:27. The original line occupies bytes [74, 140).">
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

| Result | What the agent can say |
| --- | --- |
| `partial` · no hits | No errors in the first 64 bytes. There’s more to read. |
| `done` · line 4 | Found an error at `src/report.rs:27`. |

The first command exits with code `5`. `--max-scan-bytes` limits how much input the search may read. Use `--max-tokens` or `--max-bytes` to keep the reply small while allowing a full scan.

### How does an agent recover?

| State and CLI exit code | Next step |
| --- | --- |
| `done` · 0 | Use the result for the requested scope. Check `first` before assuming a search was exhaustive. |
| `more` · 0 | Pass `next` back as `cursor`. Keep the selection, adjust page size or budget if needed. |
| `error` · 2 / 3 / 4 | Check fields or budget (2), data or access (3), version, destination or expected matches (4). |
| `partial` · 5 | Check the scan cap and `bytes_written`. For batches, inspect each item and resume each path with its own `next`. |
| `unknown` · 6 | Inspect the destination before retrying. The final write could not be confirmed. |

MCP marks the last three states with `isError`. For `BUDGET_TOO_SMALL`, select fewer fields or raise the cap if allowed. For `STALE_CURSOR`, inspect the source and restart the query. On exit 5 or 6, check the receiver or destination before retrying. Streamed bytes cannot be recalled.

The CLI defaults to the current directory. Use `--root` to narrow it. Choose a trusted local folder. Path checks reject escapes and links, but the root is no substitute for OS isolation. File versions use identity, size and modification time, so some changes can go undetected.

</details>

<details>
<summary><strong>From directory entries to JSON Pointer. Return the first error from a stream</strong></summary>

“Where did the build break? Show me line 4.” The same `read` command accepts a directory, byte range, physical line, logical record or nested value. Prefix each row with `.\spanpaw.exe`.

| Command | What comes back |
| --- | --- |
| `read examples/brand --limit 2` | The first entry is `spanpaw-cover.png`. |
| `read examples/diagnostic.bin --bytes 0:8` | The decoded bytes are `00 FF 01 80 41 41 42 43`. |
| `read examples/build.log --lines 4-4` | Error `E0308` at `src/report.rs:27`. |
| `read examples/traffic.jsonl --rows 21` | Request 20, HTTP 503. |
| `read examples/settings.json --path /paths/reports~1daily` | The key contains a literal slash. Its value is `artifacts`. |

### Get the first failure before the producer closes

```powershell
'{"id":"001","ok":true}', '{"id":"002","ok":false}' |
  .\spanpaw.exe query - --as jsonl --where 'ok = false' --select id --first
```

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/streams.mobile.svg">
  <img src="docs/assets/streams.svg" width="100%" alt="query - can return ID 002 with the input still open. In a separate write, the source bytes and the JSON receipt go to different streams.">
</picture>
</p>

The test harness sends just these two lines and keeps the pipe open. SpanPaw returns **`002`** and exits while the writer is still open. That’s enough to raise an alert. With `first=true`, later failures may exist.

To pass raw data to another program, run `.\spanpaw.exe write - --from examples/build.log --lines 4-4 --receipt`. Standard output contains **66 original bytes**. The JSON receipt goes to standard error. Capture the two streams separately.

</details>

<details>
<summary><strong>Headerless tables, Jupyter notebooks, settings and diffs</strong></summary>

### Can you catch an error in the very first row?

`probes.csv` has three semicolon-separated records and no header. Treat row 1 as data to catch both `api 503` on row 1 and `worker 502` on row 3.

```powershell
.\spanpaw.exe query examples/probes.csv --no-header --delimiter ';' `
  --where 'col2 >= 500' --select col1,col2 --compact
```

CSV and TSV use the first record as column names by default. **If a header is uncertain and values may be sensitive, start with `inspect FILE --fields --no-header`.** You get names like `col1` and `col2`. Switch to real column names once you confirm the header. Inspection and counts expose `header` and `delimiter`. A `delimiter_hint` suggests a separator without switching it. An exact count applies to the chosen settings.

### Can you read code without the notebook outputs?

```powershell
.\spanpaw.exe query examples/latency.ipynb --array /cells `
  --where 'cell_type = code' --select source --compact
```

You get the two source lines from cell 2. SpanPaw skips prose and outputs and never runs the cell. Field selection affects the reply. Exporting a whole record preserves all its fields.

### 🧩 What changed in this deployment?

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/changes.mobile.svg">
  <img src="docs/assets/changes.svg" width="100%" alt="Line 1 changes workers from 2 to 4, line 2 keeps format=json and line 3 adds retry=1.">
</picture>
</p>

```powershell
.\spanpaw.exe diff `
  examples/old.conf `
  examples/new.conf --view lines
```

**Two changes.** Line 1 raises `workers` from `2` to `4`. Line 3 adds `retry=1`. The unchanged `format=json` line stays out of the response. `diff` pairs lines by position, so an insertion in the middle can shift later comparisons.

For byte positions run `.\spanpaw.exe diff examples/old.conf examples/new.conf --packed --compact`. The first difference spans `[8,9)`. The right side adds `[22,30)`. Sparse single-byte changes can also share an `at.offsets` array. Match each offset to the decoded bytes at that index on both sides.

### Which features are on for desktop?

The same `settings.json` configures desktop and server builds. Use a JSON Pointer to read just the feature list for the first target.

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

If all you need is the value, `jq -c '.targets[0].features' examples/settings.json` also returns `["cli","mcp"]`. For an agent taking the next step, SpanPaw includes the path, file version and read status.

### Find a JSON object by name when you don’t know its index

```powershell
.\spanpaw.exe query examples/settings.json `
  --array /targets --where 'name = server' `
  --select features --offsets --compact
.\spanpaw.exe write server.json `
  --from examples/settings.json --path /targets/1
```

The second object has `features` equal to `["mcp"]`. Rows start at 1, while JSON Pointer array indices start at 0. The copied 39 bytes keep the original spacing and quotes. You can also use `write --array /targets --where 'name = server'` to copy by name. Regular JSON documents are limited to 32 MiB and validated in full before returning results. Array exports require one object. Use JSONL for larger streams of records.

</details>

<details>
<summary><strong>Images and scans · preview, opt into OCR and strip preview metadata</strong></summary>

## 🖼️ Preview an image or recognize a scan

With `examples` as the authorized root, send `{"resource":"brand/spanpaw-cover.png","max_edge":480}` to MCP `io_read`. A vision client receives a **480 × 160** image. The **2172 × 724** source went from **2,401,601** to **129,335** bytes here, about **94.6%** smaller. These are binary image sizes before transport. Vision tokens and billing depend on the client and model.

`--max-edge` accepts 1–8192 pixels. Previews apply orientation, strip metadata and may shrink further to fit. Check the actual dimensions. `--view image` keeps the original including potentially sensitive metadata. CLI image replies carry Base64. Avoid pasting that string into a language model.

```powershell
.\spanpaw.exe inspect examples/brand/spanpaw-cover.png
.\spanpaw.exe read examples/brand/spanpaw-cover.png --max-edge 480 |
  ConvertFrom-Json | Select-Object width,height,image_bytes
```

Try `spanpaw read examples/scanned-tickets.pdf --ocr --pages 1-2` for scanned PDFs and `spanpaw read receipt.jpg --ocr` for images. Windows defaults to the installed system OCR engine. Set `SPANPAW_OCR_LANG` to an installed language such as `zh-Hans-CN`. For other platforms or to use Tesseract, set `SPANPAW_TESSERACT` to a trusted absolute local executable path. Also set `SPANPAW_PDFTOPPM` for PDFs. External engines and language packs are separate installs. Follow cursors after at most eight pages per call. Check important names, numbers and low-quality scans against the original. [v0.7.1 preview results](examples/previews-v0.7.1.json) · [Archived OCR sample from v0.6.0](examples/vision-v0.6.0.json)

</details>

<details>
<summary><strong>Directories and binary data · locate the cover, copy it and check its header</strong></summary>

## 📂 Try it with the cover image

> Make a copy of the PNG at the top of this page. Tell me whether it worked. Keep the image data out of chat.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/copy.mobile.svg">
  <img src="docs/assets/copy.svg" width="100%" alt="The first directory page shows spanpaw-cover.png, spanpaw-kit.svg and spanpaw-match.svg. The copy receipt confirms 2,401,601 bytes written to cover-copy.png.">
</picture>
</p>

List the first three entries in `examples/brand`. Use `inspect` to get the cover’s version and size, then pass both to `write`.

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

**The receipt** includes `committed: true` and `bytes_written: 2401601`. For an independent check, compare the two SHA-256 hashes in the same session. You should see `True`.

```powershell
$a = Get-FileHash $pic
$b = Get-FileHash cover-copy.png
$a.Hash -eq $b.Hash
```

### Eight bytes are enough to check the signature

```powershell
.\spanpaw.exe read $pic --bytes 0:8
.\spanpaw.exe diff $pic `
  cover-copy.png --view bytes
```

The first command returns `iVBORw0KGgo=`. Decoded, that’s `89 50 4E 47 0D 0A 1A 0A`, the PNG signature. The second command compares the two files byte by byte. `state=done` and `items=[]` confirm there are no differences.

</details>

<details>
<summary><strong>Windows reports · locate 298 bytes in the original UTF-16 file</strong></summary>

## 🌐 Can it query a UTF-16 PowerShell report?

This 4,174-byte report starts with `FF FE`. Ask for record 12 and the position of its original bytes.

```powershell
$win = 'examples/' +
  'bench-v0.1.0.jsonl'
.\spanpaw.exe inspect $win
.\spanpaw.exe query $win --rows 12 `
  --select case --offsets
```

`inspect` detects `utf-16le`. Record 12 has `case` set to `cli_last`. Its original byte range is **`[2410, 2708)`**. Copy those 298 bytes directly without transcoding the entire file.

Text views support UTF-8 and both byte orders of UTF-16 with a byte order mark. For unmarked UTF-16, specify `--encoding utf-16le` or `--encoding utf-16be`. A line-copy receipt identifies the source encoding and line range.

**Verify the copy in a pipeline.** `spanpaw pipeline --file examples/verified-utf16.json` copies records 11–13 into a new `bench-2g.jsonl` file. These 862 bytes have no BOM. The next query inherits `utf-16le` from that output version, checks the matching count, then a byte comparison verifies the copy against the source.

</details>

<a id="proof"></a>
## Advanced example · Six errors, but is line 21 still correct?

An incident report identifies request **20** as the only web request with a 5xx response and cites **line 21**. Swap two log lines and the error count stays at six. Counting alone would miss the change.

Run this in a fresh copy of the portable kit. A successful run creates `request-20.jsonl`. An existing file blocks the write.

```powershell
.\spanpaw.exe pipeline --file examples/check-citation.json
```

The first nine steps check Word, slides, PDF, Excel and an archived log in a ZIP, then locate request 20 by its fields in the current log. Step 10 uses `expect_same_ranges` to make sure line 21 selects exactly the same bytes in the same file version. The last two steps export the record and verify each byte. **Twelve steps return one receipt.** Intermediate records stay local.

| Five inputs, six HTTP 503s in each | Stopping point | Result |
| --- | --- | --- |
| Original sample | All 12 steps pass | 53 bytes saved, `equal: true` |
| Change C22 in the archived workbook to 200 | Step 5, workbook contradicts report | No write |
| Change request 20 to 90 in the log | Step 9, request missing | No write |
| Swap lines 21 and 22 | Step 10, `RANGE_MISMATCH` | No write |
| Destination exists | Step 11, `EXISTS` | Existing file unchanged |

The other bundled plan, `pipeline --file examples/prove-20.json`, checks the line number after writing. It detects the swapped lines at step 13. If you see `state: partial` and `committed: ["save"]`, inspect the saved file first. Use separate copies of the kit to compare the two plans.

[Read the 12-step plan](examples/check-citation.json) · [Reproduce the checks and handle failures](docs/pipeline.md#check-citation) · Open `showcase.html` in the kit to explore five measured outcomes.

## Direct call, batch or pipeline?

| Task | Shortest route |
| --- | --- |
| One lookup, count or export | Call `read`, `query` or `write --where` directly. Require an explicit count or `--all-matches` to export multiple records |
| Same settings for several files | Pass 1–64 paths to `inspect`, `read` or `search`. Use an MCP `resource` array. Check each state and resume unfinished paths individually |
| Count overlapping conditions on one file | A [read-only plan](#shared-counts) can share one scan. Independent counts on different files may run concurrently |
| Verify an export or reuse one selection | `pipeline` or `io_pipeline` passes sources, versions and ranges in memory, confirms results and commits writes in order |
| A person or model needs to decide | Return the evidence or a preview. Make a separate call after approval |

**Want to try a pipeline without creating a file?** Pass this plan on stdin. It requires exactly one matching line and allows one contiguous range.

```powershell
$plan = '{"steps":[{"id":"hits","op":"search","resource":"examples/build.log","contains":"ERROR","return":"ref","expect_count":1}]}'
$plan | .\spanpaw.exe pipeline --stdin --max-ranges 1
```

Expect `count=1`, `ranges=1` and `bytes=66` in `results.hits`. An empty `committed` list confirms no writes. The reference expires at the end of this call.

**Available since v0.8.0** · Filter, export and verify the bytes in one call. Review the [three-step plan](examples/verified-export.json) first and authorize creation of `failed.jsonl` in the current directory. The v0.7.1 download has no pipeline command.

```powershell
.\spanpaw.exe --version
.\spanpaw.exe pipeline --file examples/verified-export.json
```

Expect **six records, 321 bytes**, `committed=["export"]` and `results.verify.equal=true`. A byte comparison catches a change from `503` to `502` even when the record count and length still match. A plan has at most 16 steps. References expire with the call. A failure stops later steps and leaves earlier commits in place.

<details>
<summary><strong>See how three steps share one selection</strong></summary>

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

MCP omits `io_pipeline` by default. With an existing `workspace/out`, start with `mcp --root workspace --write-root out --tools query,diff,write,pipeline`. Use `out/failed.jsonl` for both the write and the check. Keep the input inside the granted root. A plan can use only enabled operations.

**When does a pipeline help?** Use `write --where ... --all-matches` for a single export. For reuse, `return:"ref"` retains the source, version and byte ranges. Later steps consume the selection via `from_ref`. The [CSV example](examples/verified-csv.json) parses a multiline failure log once, produces a report with a header and an import without one, then checks each against the source. The two files should differ by 20 bytes.

</details>

## Start with CLI, Skill or MCP

**For a command-line agent**, load the brief first and expand only the command you need. The CLI also handles standard streams.

```powershell
.\spanpaw.exe help --agent
.\spanpaw.exe help read
.\spanpaw.exe edit --help
```

**For Codex**, the kit includes `.agents/skills/query-local-files/`. You can also copy the entire [Skill](skills/query-local-files/SKILL.md) directory into a trusted project’s `.agents/skills/`, keeping `agents` and `references`. Supply a trusted binary or MCP connection. The skill grants no access.

### Connect via MCP

**Trying a read-only session?** Install the Windows x64 MCPB in a compatible client and select the `examples` folder from the extracted ZIP. Alternatively, print the configuration from the kit root and merge the `spanpaw` entry into your client.

```powershell
.\spanpaw.exe mcp --root examples --print-config --client codex
```

This prints settings with local paths. Redact them before sharing. `--client` also accepts `vscode` and `claude`. The default tools are `io_inspect`, `io_read`, `io_search`, `io_query` and `io_diff`. **Read access includes subfolders. A client may send returned content to a model.**

For the same web failure, these are the MCP `tools/call` parameters. Because the root is `examples`, the path starts at `traffic.xlsx`.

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

Read `structuredContent` once. It should give the same request 20 as the CLI. Use `--structured-only` if the client reads that field directly and can skip the duplicate JSON text.

If your client matches out-of-order replies by request ID, enable `--parallel-reads` on a read-only server. A small independent read can finish during a large scan. v0.9.5 also accepts single-file `io_read` line ranges with `packed:true` and a reply cap of at most 64 KiB. This command only prints the configuration.

```powershell
.\spanpaw.exe mcp --root examples --tools read,search --parallel-reads --print-config
```

<details>
<summary><strong>Scope access, enable writes, review a preview and recover</strong></summary>

These commands assume an existing `out` subdirectory inside `workspace`. They only print configuration. Update the client and restart the service to apply it.

```powershell
.\spanpaw.exe mcp --root workspace --tools read,search --print-config
.\spanpaw.exe mcp --root workspace --write-root out --print-config
.\spanpaw.exe mcp --root workspace --write-root out --allow-edit --print-config
```

1. The first profile exposes read and search only. The second adds create-only `io_write` to the default set. The third also enables `io_edit` and guarded append or replace. If using `--tools`, list every required operation.
2. Preview with `dry_run:true`. Include `show_changes:true` only when values can be shared. Check the location, count and output path. Stop for preview-only requests.
3. After approval keep the arguments, remove `dry_run` and `show_changes`, and pass `plan` as `if_plan`. Verify `committed`, the output version and the saved contents. Inspect files after a conflict or interruption.

CLI `--root` scopes paths. MCP defaults to read-only. The [59 tested skill examples](tools/check_skill.py) in v0.9.8 cover [reading](skills/query-local-files/references/reading.md), [writing and recovery](skills/query-local-files/references/writing.md) and optional pipelines. The v0.9.5 kit has 50.

</details>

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

**Replies have a cost.** On 512 files `rg -n`, `rg --json` and SpanPaw packed rows returned 240, 2,889 and 321 tokens respectively. The eight-file group took one preview and one approval. Both CLI `--summary` replies together used 582 tokens, including paths, counts and verified versions. The Python reference returns just a digest, counts and a verification flag in 122 tokens. These are reply tokens only. [Method, P95 and comparisons](docs/benchmarks.md#developer-workflows) · [Raw timings](examples/developer-workflows-v0.9.8.json)

### Do three counts need three passes through Excel?

**v0.9.6** · Count failures, failures in the last 1,000 rows and web failures in a 25,000-row workbook. All readers returned **3,573, 144 and 1,190**. Compatible counts on one sheet can share a pass.

| Return all three counts | Median | Input + structured result |
| --- | ---: | ---: |
| SpanPaw MCP, one plan | **40.36 ms** | 293 tokens |
| SpanPaw MCP, three compact queries | 118.70 ms | 276 tokens |
| Python zipfile + ElementTree | 127.34 ms | — |
| Python openpyxl | 331.44 ms | — |

**One call can still cost more tokens.** With `compact:true` the same plan sends the version and worksheet once, for **229 tokens** here. Timings use the ordinary plan. Windows, warm OS cache, 31 rounds. Both Python readers run one pass in a warm interpreter. No model time. [Samples](examples/sheet-counts-v0.9.6.json) · [P95, method and reproduction](docs/benchmarks.md#sheet-counts)

### What reaches the model, and what stays on disk?

For a synthetic **1 MiB** record spanning 15,421 lines, the median CLI receipt was **116 tokens**. The complete record itself tokenizes to about 308,400 tokens.

<details>
<summary><strong>How the 1 MiB test works, including the Python comparison</strong></summary>

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/delivery.mobile.svg">
  <img src="docs/assets/delivery.svg" width="100%" alt="Median CLI receipt of 116 tokens including build-cli and E0308. The exact 1 MiB record spans 15,421 lines.">
</picture>
</p>

`--report-fields` selects which business fields the agent sees. The receipt also includes the source range, versions, byte count and write status. The local copy keeps every field, quote, Unicode character and line ending. **Review the copy before sharing it.**

The diagram uses `failed.csv` from the larger test. We repeated the task with **one 1 MiB record spanning 15,421 lines**. Its raw text takes 308,400 tokens. An independent Python `csv` script applied the same filter, required a unique match, saved the original record and returned the same two fields. Both files matched the input byte for byte.

| Fresh process | Argument tokens | Output tokens | Total | Median time |
| --- | ---: | ---: | ---: | ---: |
| SpanPaw CLI | 34 | 116 | **150** | **21.15 ms** |
| Inline Python | 172 | **13** | 185 | 40.27 ms |

Python prints only the two fields. A reusable script also avoids sending its code each time. SpanPaw returns verification details with the fields. A synthetic marker inside the log stayed out of both CLI and MCP replies. The complete MCP response, including its wrapper, measured 280 tokens in a separate call.

<sub>Windows x64, warm filesystem, 31 interleaved rounds. Arguments are compact JSON arrays without the executable. Output includes the final newline. Counts use o200k_base. The raw record count describes the cost of sending the original text to a model.</sub> [Raw runs](examples/handoff-v0.7.1.json) · [Reproduce](tools/check_handoff.py)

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

<sub>Median full CLI stdout including the final newline, measured with o200k_base over 31 interleaved runs per command. Each answer was independently checked. See below for arguments, memory and timing. [Full records](examples/cli-tasks-v0.7.1.json)</sub>

</details>

**Small pages have a cost.** The 1,286-byte `traffic.jsonl` takes one page and 436 CLI output tokens by default. A cap of 400 takes two pages and 505 tokens in total. Each page carries metadata. When only a few fields matter, select them first. Set `--max-tokens` for an actual per-response constraint. [Full reads](examples/full-read-v0.7.1.json) · [400-token runs](examples/bounded-400-v0.7.1.json)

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
  <source media="(max-width: 620px)" srcset="docs/assets/fragments.mobile.svg">
  <img src="docs/assets/fragments.svg" width="100%" alt="Replies of 510, 512 and 417 bytes carry three fragments. Decode and join them at offsets 0, 165 and 330 to recover the complete 471-byte JSON item.">
</picture>
</p>

The three replies were **510, 512 and 417 bytes**. Pass `next` back as `--cursor` and decode `fragment.data_b64` on each page. Joining at `fragment.offset` values 0, 165 and 330 reproduced the 471-byte JSON item. To copy the original CSV instead, use the source range `[46, 426)` in `fragment.at`.

</details>

<details>
<summary><strong>CLI, Skill and MCP setup costs</strong></summary>

| v0.9.8 entry point | Measured | When to use it |
| --- | ---: | --- |
| `help --agent` | **498 tokens** | 20 CLI templates |
| `SKILL.md` | **689 tokens** | Tool choice, completion, approval and recovery |
| `--tools read` | **630 tokens** | Read by position |
| `--tools read,search` | **1163 tokens** | Find a match and read its source |
| Default MCP | **2319 tokens** | Five read-only tools |
| Add `--write-root out` | **2960 tokens** | Create under an existing directory |
| Also add `--allow-edit` | **4041 tokens** | All seven regular tools |
| With edit grants select only `--tools edit` | **996 tokens** | Preview, commit and verify through `io_edit` |
| `--tools write,status` with write and receipt grants | **864 tokens** | Create and recover a lost receipt |

Each row is an alternative measured with `o200k_base`. The first two count the entire text. MCP rows count the compact JSON `tools` array. If enabled, the `io_pipeline` definition alone costs 500 tokens with search or 702 tokens with query, search, write and diff. Session instructions, protocol framing and client processing are separate. [v0.9.8 snapshot](examples/agent-interface-v0.9.8.json) · [v0.9.7 snapshot](examples/agent-interface-v0.9.7.json) · [v0.9.6 snapshot](examples/agent-interface-v0.9.6.json) · [v0.9.5 snapshot](examples/agent-interface-v0.9.5.json) · [Agent reference](llms.txt)

</details>

<details>
<summary><strong>Export 128 MiB and verify against the original ranges</strong></summary>

**How much of a large file reaches the model?** In this separate benchmark the CLI reply budget was 256 tokens. Each run reopened the original to check all 8,192 spans byte for byte. An independent SHA-256 check covered the whole export. Across six runs, replies used 184–194 tokens, excluding the request and tool definition.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/pipeline.mobile.svg">
  <img src="docs/assets/pipeline.svg" width="100%" alt="Select 8,192 source spans from 256 MiB of JSONL, export 128 MiB and verify against the original. Median CLI receipt of 189 tokens.">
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

For two exports and comparison, the pipeline cut three calls to one and **saved 148 tokens**. A single export cost 34 extra tokens as a plan. [Explore task count and schema cost in the historical demo](showcase.html#cost-section-en) · [Three agent trials](docs/agent-trials.md#english)

| 8 MiB input, separate calls → pipeline | MCP calls | Request + reply tokens | Median tool time (ms) |
| --- | ---: | ---: | ---: |
| Filter and export once | 1 → 1 | 121 → 155 | 9.4 → 10.1 |
| Export, then recount | 2 → 1 | 187 → 138 | 56.6 → 56.4 |
| Export two copies and compare | 3 → 1 | 323 → 175 | 94.0 → 59.0 |
| Filter and recount log lines | 2 → 1 | 188 → 135 | 16.8 → 18.6 |
| Filter a nested field, then recount | 2 → 1 | 198 → 144 | 29.8 → 30.0 |
| Export two log copies and compare | 3 → 1 | 314 → 166 | 23.5 → 20.3 |

Resident MCP, 11 rounds per task, excluding inference. **Fewer calls do not guarantee lower tool time.** For two JSONL exports the direct path copies the first output. The plan reuses the original selection. Use `write --where` for a single export.

In the v0.9.5-dev.1 run, with `--write-root out --tools query,search,write,diff,pipeline --structured-only`, the `io_pipeline` tool definition cost 591 tokens. Two exports with comparison saved 148 tokens per task. If the definition is sent once, 4 such tasks cover that cost. References expire after each call. **A failure stops the plan and leaves earlier writes in place.** Inspect `committed` before retrying. [Methods and raw results](docs/benchmarks.md#v095) · [Grants and budgets](docs/pipeline.md)

</details>

### How long does the same task take?

**Same tasks against standard tools.** Windows x64 medians in milliseconds. Resident MCP includes local transport and parsing. Each row identifies the tested version. Development timings refer to the archived benchmark build. Current help and skill costs are measured separately.

**How much reading does one scan save?** Both tasks check each exact count independently. A row can belong to several groups. CLI timings include startup. The last column shows approximate process reads for resident SpanPaw MCP, including pipes and cached I/O. It cannot measure physical disk traffic.

| v0.9.5-dev.1 · 11-round medians | SpanPaw CLI | Other CLIs | MCP separate → one plan |
| --- | ---: | ---: | ---: |
| 8 MiB JSONL, count failures, web failures, slow requests and slow failures | 28.17 ms | DuckDB 100.63 ms · jq 836.30 ms | 32 → 8 MiB |
| 16 MiB log, count lines for `ERROR`, `ERR`, `INFO` and `WARN` separately | 30.85 ms | ripgrep once per term, 105.57 ms total | 64 → 16 MiB |

DuckDB uses one SQL statement and jq one `reduce`. The ripgrep comparison uses four processes for four independent line counts. To find lines containing any of the terms, one multi-pattern search suffices. Prefer `query --count-by` for groups on one field. [Reproduce](docs/benchmarks.md#v095) · [Raw data](examples/scaling-v0.9.5-dev.1.json)

| Task | SpanPaw | Alternative | Tested |
| --- | ---: | ---: | --- |
| 13 hits across five formats | MCP **2.20** | Warm Python 10.04 | v0.7.1 |
| Last record in a 25,000-row workbook | CLI **30.78** | openpyxl 345.31 | v0.7.1 |
| Page 90 of a 160-page PDF | CLI **13.38** | pdftotext 13.98 | v0.7.1 |
| Dimensions of one JPEG | MCP 0.55 | WIC **0.10** | v0.7.1 |
| Edit one Excel cell, including version lookup | MCP **128.68** | openpyxl 783.12 | v0.9.5-dev.1 |
| Stage a 100-byte append to a 32 MiB log, including version lookup | MCP 53.53 | Native append and flush **3.96** | v0.9.5-dev.1 |
| Direct append of 100 bytes to 1 GiB, known version | MCP 6.24 | Python append + sync **4.26** | [v0.9.5](docs/benchmarks.md#large-io) |
| Read 12 KiB of growth on 1 GiB | MCP checkpoint 1.24 | Python at a known offset **0.22** | [v0.9.5](docs/benchmarks.md#large-io) |
| Change 10 bytes in 1 GiB, staged on NTFS | MCP **1,356.40** | Python staged 1,517.24 | [v0.9.5](docs/benchmarks.md#large-io) |

**When to use something else.** Try `rg` for a symbol, `jq` for one JSON value, DuckDB for joins and the system image API for dimensions. A busy logging service can use its own native appender. For occasional agent writes, see [direct append with a version guard](#log-polling).

<details>
<summary><strong>How do we check our own numbers using SpanPaw?</strong></summary>

From the v0.9.8 kit or checkout, query two archived v0.9.5-dev.1 benchmark reports.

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

[31 rounds and p95](examples/compare-documents-v0.7.1.json) · [Full reads for six files](examples/full-read-v0.7.1.json) · [119 CLI/MCP response pairs under a 400-token cap](examples/bounded-400-v0.7.1.json)

**Large file check.** Finding the last line in a 2 GiB file took a median 295.40 ms over 11 runs, with a peak working set of 9.13 MiB. File-to-file, stdin-to-file and file-to-stdout transfers each passed a full 2 GiB SHA-256 check once. [Large file results](examples/large-io-v0.7.1.jsonl)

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

**When review and recovery matter**, previewing those 1,000 edits, committing by plan, creating a backup and checking for differences took 60.18 ms across two calls, excluding human review. The preview leaves files intact. Try the [JSON extraction plan](examples/verified-json.json) followed by the [two-change preview](examples/preview-edits.json).

**Check whether a replacement is necessary.** For two identical 32 MiB files, `write --mode replace` with a known target version compares every byte and skips writing. The CLI took 38.15 ms and GNU `cmp -s` took 107.24 ms. When only the tail changed, resident MCP with a known version took 54.95 ms. Resident Python compared blocks then staged the file in 96.73 ms. Both flushed and replaced the file. A difference in the middle can still make SpanPaw reread the prefix. [Transfer measurements](examples/edits-v0.9.5-dev.1.json)

**Staged append in v0.9.5-dev.1.** For 32 MiB, direct Win32 writes with flush took 3.96 ms for append and 3.69 ms for a 10-byte overwrite. An interruption can leave a partial direct write. Default staging prepares the entire result. See [direct append in v0.9.5](docs/benchmarks.md#large-io) for the new opt-in path. In a separate [single trial on 1 GiB](examples/edits-1g-v0.9.5-dev.1.json), appending 100 bytes still wrote about 1 GiB and took 2,223.11 ms with a known version. Native append with flush took 4.65 ms. This is one observation. [Full comparisons](docs/benchmarks.md#v095)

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

Medians over 21 rounds. CLI includes startup. Resident calls include local request and response handling. Each line with `ERROR` counts once, even with multiple hits. Files with zero hits are required. **ripgrep is a good pick for a single search.** A running MCP server can return the state, version and count for each file in one batch. [Methods, p95 and p99](docs/benchmarks.md#v095)

### Can a config read finish while a log is scanning?

Start an exact count over a 32 MiB log and immediately request a 1 KiB config. SpanPaw uses `io_read` with `lines` and `packed:true`. Match replies by request ID. Check the decoded config and 8,192 matching lines every round.

| Two requests (ms) | Config first | Config median | Config p95 | Config p99 | Both done, median |
| --- | ---: | ---: | ---: | ---: | ---: |
| SpanPaw MCP default serial | 0/101 | 13.42 | 16.91 | 18.19 | 13.42 |
| SpanPaw MCP `--parallel-reads` | 101/101 | 0.72 | 0.92 | 1.13 | 12.99 |
| Resident Python thread pool | 101/101 | 0.48 | 1.08 | 1.38 | 71.65 |
| Resident Python + ripgrep | 101/101 | 0.55 | 0.67 | 0.81 | 34.07 |

Each method ran 101 rounds. On read-only MCP, `--parallel-reads` lets a small read overlap a longer call. Python delivered the config sooner at the median. SpanPaw finished both tasks sooner here. [Method and raw samples](docs/benchmarks.md#v095)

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

[Raw samples](examples/routes-v0.9.5-dev.1.json) · [Method](docs/benchmarks.md#v095)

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

[Raw measurements](examples/scaling-v0.9.5-dev.1.json) · [Reproduce the tests](docs/benchmarks.md#v095)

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

[Timing and image quality](examples/previews-v0.8.0-dev.1.json) · [Method](docs/benchmarks.md#preview-cost)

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

[Input hashes, exact arguments, raw samples and p95](examples/cli-tasks-v0.7.1.json) · [Generator and answer checks](tools/compare_tasks.py)

</details>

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

See [benchmark methods and raw runs](docs/benchmarks.md) or the [user guide](docs/guide.md). A small sanitized example, the expected answer and `--version` make a useful report. For sensitive issues follow [the security guide](SECURITY.md).

## License

Starting with 0.3.1, SpanPaw source code and original documentation use the source-available [MIT + NO CLAUDE license (MITNC-1.0)](LICENSE). Section 2 excludes Anthropic and the other parties it defines. Other users may use the project commercially, modify it and redistribute it under the license. Keep the copyright and permission notices and carry forward the Section 2 restrictions.

Independent users can choose their own tools and services for their own non-Anthropic purposes. This grants Anthropic no rights to retain the work, train on it, evaluate it or otherwise use it. See [LICENSE](LICENSE) for the full terms.

Third-party components and artwork retain their own terms. The code license grants no rights to the characters on the cover. Distribution archives include dependency notices in `notices`.
