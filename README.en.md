<p align="center">
  <img src="examples/brand/spanpaw-cover.png" width="100%" alt="SpanPaw · A red panda uses a magnifying glass to find one highlighted line in a file">
</p>

<p align="center">
  <a href="README.md">中文</a> · <strong>English</strong> · <strong><a href="https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.10.0">v0.10.0</a></strong> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SHA256SUMS">SHA-256</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-source.zip">Source</a>
</p>

# SpanPaw user guide

SpanPaw gives you and your AI assistant local access to files, directories and standard streams. **Edit only matched lines** or trace a cell in a **zipped workbook** to the original log entry, keeping its position and version. One Rust binary provides the CLI and MCP server. Basic file tasks need no Python or API key.

**Windows x64** · [Portable ZIP with examples](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-windows-x86_64.zip) · [Read-only MCPB](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-windows-x86_64.mcpb) · [Checksums](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SHA256SUMS)

The binary has no publisher signature. Verify the download source and hash, then extract the ZIP to a new directory. Open PowerShell in the `SpanPaw` folder. The CLI runs offline.

**v0.10.0** · [Pipelines](docs/pipeline.md) now check record formats in later steps before writing. If a reply is too short to show the cause of a failure, look up the [receipt](docs/recovery.md) with the original key to see what was committed.

<a name="quick-start"></a>

**Quick start** · The usual order is **program → command → file → options**. Try these two commands on the sample log.

```powershell
.\spanpaw.exe read examples/build.log --lines 1-3
.\spanpaw.exe search examples/build.log --contains ERROR --first
```

- **Read** the first three lines with `--lines 1-3`. The first line is `INFO build started`.
- **Search** for lines containing `ERROR` with `--contains ERROR`. The `--first` option stops at the first match, `E0308` on **line 4**.

In `items[0]`, `at` tells you where the match was found and `value` gives you the text. The error is on **line 4 of the log** and refers to **line 27 of the source file**.

```json
{"at":{"line":4},"value":"ERROR error[E0308] expected u64, found String at src/report.rs:27"}
```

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
<summary><strong>How do I save one file after a preview?</strong></summary>

1. Check the destination and the proposed change. Copy the returned `plan` value.
2. To save, keep the same paths and edits. Remove `--dry-run` and `--show-changes` if present. Add `--if-plan=VALUE`, replacing `VALUE` with the plan you copied.
3. Check that `committed` is `true` and use `read` to verify the result. If the file changed, preview again.

[Try a reversible edit](#restore) · [Group approval](docs/pipeline.md#group-review)

</details>

<details>
<summary><strong>Download, verify or build from source</strong></summary>

**Windows quick start** · Save the [ZIP](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-windows-x86_64.zip) and [its checksum](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.10.0/SpanPaw-v0.10.0-windows-x86_64.zip.sha256) in the same empty folder and open PowerShell there. Check the download source. These commands check the hash before extracting the kit and running five read-only steps. Core reads work offline without Python, a model or an API key.

```powershell
$zip = 'SpanPaw-v0.10.0-windows-x86_64.zip'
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

On macOS or Linux use `./target/release/spanpaw`. On Windows replace `.\spanpaw.exe` below with `.\target\release\spanpaw.exe` after building. Extract kit upgrades to a fresh directory. Run `.\spanpaw.exe --version` to check the version. Expect `spanpaw 0.9.9`.

</details>

**Jump to** [Edit matched lines](#selective-edit) · [Trace a zipped workbook](#trace) · [Check before writing](#proof) · [File formats](#formats) · [Save and recover](#save) · [Pipelines](#combine) · [AI setup](#assistant)

## What can you do with a match?

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/strengths.mobile.svg">
  <img src="docs/assets/strengths.svg" width="100%" alt="Read by position, set token and byte limits, resume mid-record, copy original bytes, stop at the first hit and control where an agent can write.">
</picture>
</p>

<a id="selective-edit"></a>

### Change only the lines you found

In both `deploy.json` and `workers.csv`, stable and canary deployments use `blue`. Switch only the canaries to `green`. **Search for `canary`, then replace `blue` on those lines.**

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

| File | Selected in the preview | Left alone |
| --- | --- | --- |
| `deploy.json` | Line 3, `"blue"` → `"green"` | Line 2, `stable` |
| `workers.csv` | Line 3, `web-02,blue` → `web-02,green` | Line 2, `web-01,blue` |

The preview shows one change per file and `committed=[]`. Each hit carries its path, line and file version. Preview again if a version changes.

**Changing an INI setting, a JSON field and a CSV record together?** Review all three selections in one plan.

```powershell
.\spanpaw.exe --root examples/canary pipeline --file review.json --dry-run --compact
```

| File | Location and preview |
| --- | --- |
| `routes.ini` | Lines 4–5 only, `channel=blue` → `channel=green` |
| `deploy.json` | JSON Pointer `/canary/channel` → `"green"` |
| `workers.csv` | Match both `pool=canary` and `channel=blue`. Set `channel` to `green` on data row 2 |

Check each location and old value before approval. SpanPaw rechecks the whole group before the first write, then writes and reads back each file in order. If a step fails, earlier writes listed in `committed` remain. [Inspect the plan](examples/canary/review.json) · [Try approval on copies](docs/pipeline.md#group-review)

<details>
<summary>Which hits can feed an edit? How do I preview one change across files?</summary>

The CLI accepts a trusted, complete first page from the same root. The old value must occur exactly once per selected line. `--locations` keeps individual versions. Packed tree hits omit them. On `more` or `continued:true`, start over with a larger `--limit` and `--max-bytes` or a narrower `--glob`. Do not concatenate pages.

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

For a known bulk replacement, use `--summary` on group preview and approval to check each path and change count. The preview keeps change flags and planned backups but omits positions and samples. Use the usual preview or `--show-changes` to examine individual edits.

</details>

<a id="trace"></a>

### Trace an Excel cell inside a ZIP to its log entry

> **Which web request failed?** Check the report, spreadsheet and log. Give me the exact page, cell and line.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/evidence.mobile.svg">
  <img src="docs/assets/evidence.svg" width="100%" alt="web occurs in Word paragraph 14, PDF pages 1–2, slides 2–3, Excel rows 22–25 and log lines 21–24. The only 5xx is request 20 with status 503.">
</picture>
</p>

**Request 20 returned HTTP 503.** Page 2 of the PDF, slide 3, `Requests!C22` and log line 21 all point to the same incident. Excel has a header, so its row numbers run one ahead.

**Have a cell reference like `Requests!C22`?** Try either command in the v0.10.0 kit. The first reads the cited value. The second finds all failed web requests inside the ZIP.

```powershell
.\spanpaw.exe read examples/incident.zip --cells Requests!C22
.\spanpaw.exe query examples/incident.zip --sheet Requests --where service=web --where "status>=500" --select request,status
```

The first returns `503`. The second returns just row 22 with `request=20` and `status=503`. Both replies identify `reports/traffic.xlsx`, the sheet and the same version. Specify `--member` for multiple workbooks and for edits.

**Need a row number first?** Query the standalone workbook in the kit.

```powershell
.\spanpaw.exe query examples/traffic.xlsx `
  --where "service = web" --where "status >= 500" `
  --select request,status,source_line --compact
```

The Excel result has `at.row=22`. The record’s `source_line=21` points to the log. Follow those two coordinates directly, without unpacking either file.

```powershell
.\spanpaw.exe read examples/incident.zip `
  --member reports/traffic.xlsx --cells A22:D22 --compact
.\spanpaw.exe read examples/traffic.jsonl.gz `
  --lines 21 --offsets --compact
```

The last call locates the 53 original bytes of line 21, including its terminator, at `[1074,1127)` in the expanded log.

<details>
<summary>Only have a keyword? Search Word, PDF, slides, a workbook and a log together</summary>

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

Each file has its own status and version. If one fails, keep the other four results and retry only the failed item.

</details>

### Change one cell and keep the original archive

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

Read `review.zip` to confirm the numeric value `200`. The original archive still contains `503`. Recalculate in a spreadsheet application before relying on totals, since stale formula caches were cleared. Use `--output` for a new copy or `--backup` to preserve the original during an in-place edit.

</details>

<a id="proof"></a>

## Check before writing · Is line 21 still the right one?

An incident report identifies request **20** as the only web request with a 5xx response and cites **line 21**. Swap two log lines and the error count stays at six. Counting alone would miss the change.

Run this in a fresh copy of the portable kit. A successful run creates `request-20.jsonl`. An existing file blocks the write.

```powershell
.\spanpaw.exe pipeline --file examples/check-citation.json
```

The first nine steps check Word, slides, PDF, Excel and an archived log in a ZIP, then locate request 20 by its fields in the current log. Step 10 uses `expect_same_ranges` to make sure line 21 selects exactly the same bytes in the same file version. The last two steps export the record and verify each byte. **Twelve steps return one receipt.** Intermediate records stay local.

| If the input changes | What the plan does |
| --- | --- |
| Unchanged sample | Exports 53 bytes and reports `equal=true` |
| Change `C22` to 200 in the zipped workbook | Step 5 finds a contradiction before writing |
| Change request 20 to 90 in the log | Step 9 cannot find the cited record. No export |
| Swap log lines 21 and 22 without changing the count | Stops with `RANGE_MISMATCH` before writing |
| Destination already exists | Returns `EXISTS` and preserves the existing file |

The other bundled plan, `pipeline --file examples/prove-20.json`, checks the line number after writing. It detects the swapped lines at step 13. If you see `state: partial` and `committed: ["save"]`, inspect the saved file first. Use separate copies of the kit to compare the two plans.

[Inspect the pre-write check](examples/check-citation.json) · [Compare a plan that checks after saving](examples/prove-20.json) · [Handle failures](docs/pipeline.md#check-citation)

<a id="formats"></a>

## Choose what to read

Append these commands to `.\spanpaw.exe`. Lines, records, pages, paragraphs and slides start at 1. Byte ranges start at 0 and exclude the end.

| Task | Command and result |
| --- | --- |
| Folder | `read examples/brand --limit 2`<br>One level at a time. Follow `next` |
| Source | `search examples -g "*.conf" -e format=json --context 1`<br>Line 2 and context in two files |
| Bytes | `read examples/diagnostic.bin --bytes 0:8`<br>Decodes to `00 FF 01 80 41 41 42 43` |
| Office / PDF | `read examples/incident.docx --paragraphs 14`<br>This paragraph says `web`. Use `--pages 2` for PDF or `--slides 3` for PPTX |
| Sheets | `read examples/traffic.xlsx --view sheets`<br>`Requests` and `Services`. Choose one with `--sheet` |
| JSON key | `read examples/settings.json --path /paths/reports~1daily`<br>`~1` encodes `/` in a key. Returns `artifacts` |
| JSONL | `read examples/traffic.jsonl --rows 21 --offsets`<br>`--rows` parses fields. `--lines` selects physical lines |
| Image | `read examples/brand/spanpaw-cover.png --max-edge 480`<br>480 × 160 with metadata removed. MCP can return an image block |
| Scans | `read examples/scanned-tickets.pdf --pages 2 --ocr`<br>Requires local OCR. Check the scan for digits, units and spacing |
| Archive | `read examples/incident.zip`<br>Use `--member` for one level. Gzip offsets refer to expanded bytes |

<a id="inspect-capabilities"></a>

**Unfamiliar table?** Use `inspect --fields --capabilities` to check types, fields, supported operations and limits. For edits, `--edit-hints` suggests a preview. Replace placeholders such as `A1` and `<text>` with the intended target and value.

```powershell
.\spanpaw.exe inspect examples/traffic.xlsx --fields --capabilities
.\spanpaw.exe inspect examples/incident.zip --member reports/traffic.xlsx --edit-hints
```

<details>
<summary>Format support, older Office files and size limits</summary>

- **PDF** `--pages 2-4` for the text layer, `search --locations` for matching pages, `read --ocr` for scans. An empty text layer may hide an image. Layout and reading order can differ.
- **Word `.docx`** Select paragraphs in the main story, including table cells. Headers, footnotes, comments and text boxes are outside this view.
- **Excel `.xlsx`** `--view sheets` lists sheets. `--cells A22:D22` reads cells. `query` filters, projects and groups. Defaults to the first visible worksheet. Use unique field names in row 1. Formulas use cached values. Dates can appear as serial numbers.
- **PowerPoint `.pptx`** `--slides 2-3` reads slide text and tables in presentation order. Search returns slide numbers. Hidden slides are flagged. No chart or layout reconstruction or speaker notes.
- **ZIP, JAR, WHL, EPUB** `read` lists entries, `search` matches names and `--member` selects one entry to read or query. One level of regular stored or deflated entries. EPUB is handled as a container.
- **`.gz`** Query `.jsonl.gz` or `.csv.gz` and search compressed logs directly. Member positions refer to expanded bytes. `--full` without a member reads the original archive.
- **JPG, PNG, GIF, WebP, BMP** `inspect` gets dimensions, `--max-edge` sends a preview, `--view image` sends the original. Previews are still images. Originals may contain location metadata.
- **CSV, TSV, semicolon or pipe tables** Filter, group, locate headerless rows and copy multiline records. Positions count records. Quoted line breaks stay in the same record.
- **JSON, JSONL, NDJSON** Use JSON Pointers, filter arrays, select fields and count groups. One JSON document is capped at 32 MiB. Prefer JSONL for long streams of records.
- **Jupyter, GeoJSON, HAR** Read code cells, feature properties or requests with JSON selectors. Notebook code is never executed.
- **Logs, source, Markdown, TOML, YAML, JSONC** Search lines, return context, read backwards, compare and copy original bytes. No syntax parsing for these languages. In addition to Unicode, specify GBK, GB18030 or Windows-1252 explicitly.
- **Legacy DOC, XLS, PPT, SQLite, Parquet and other binaries** Read byte ranges, compare, read the whole file or copy it. Use a dedicated tool to query the internal structure.

`read --full` returns the original source, with Base64 for binary files. To read all the extracted text, omit the page or paragraph range and follow `next` to `done`. PDF pages with `no_text:true` yielded no text. Check `pages_without_text` before inferring absence. For Word, review the original equations in the paragraphs listed under `math_omissions`.

MCP does not accept standard streams (`-`). Remote URLs are unsupported. Structured input is capped at 32 MiB per PDF, Office file, image, JSON document or archive. Individual Office XML parts allow 32 MiB, with 64 MiB of XML per XLSX/PPTX request. ZIP allows 32,768 entries and 32 MiB per expanded member. A line, record, page, paragraph or cell can carry up to 8 MiB. Use `read --full` for long sources.

</details>

### Compare lines or check exact bytes

```powershell
.\spanpaw.exe diff examples/old.conf examples/new.conf --view lines --compact
.\spanpaw.exe diff examples/old.conf examples/new.conf --packed --compact
```

- **Review a setting** Line 1 changes from `workers=2` to `workers=4`. Line 3 has `retry=1` on the right only.
- **Locate changed bytes** The default compares bytes at the same offsets. `[8,9)` holds `2 → 4`. Only the right side has data at `[22,30)`. Decode `left_b64` and `right_b64` separately. An insertion can shift later bytes and produce more differences.
- **Confirm a match** With standalone `diff` or `io_diff`, the selected range matches in this view only if `items` is empty on every page and the final `state` is `done`. A `partial` scan is inconclusive.

### Filter, group and rank

Which two services had the most 5xx responses? Filter, group and rank in one call.

```powershell
.\spanpaw.exe query examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' `
  --count-by service --limit 2 `
  --compact
```

Of six failures, `api` has three and `worker` two. The remaining request is in `other=1`. `--limit 2` limits displayed groups while counting all matches. Check `exact` and `missing` for coverage.

<a id="shared-counts"></a>

**Can one record count toward three totals?** Group by a field in one query. Use a read-only plan when failures, recent failures and web failures can overlap.

<a id="cross-format-counts"></a>

```powershell
.\spanpaw.exe pipeline --file examples/overlapping-counts.json
.\spanpaw.exe pipeline --file examples/cross-format-counts.json --compact
```

The first plan returns **6, 2 and 1**. The second checks JSONL, gzip, Excel and an archived workbook for **one** web failure each. Matching counts establish a total. To verify the actual source record, [check the citation before saving](#proof).

In the first plan, the top-level `"return":["failed","recent","web"]` selects all three results. Omit it and the plan still runs all three steps, returning only the last result, `web`, on success.

<details>
<summary>Headerless CSV, notebook code and an unknown JSON array index</summary>

### Can you catch an error in the very first row?

`probes.csv` has three semicolon-separated records and no header. Treat row 1 as data to catch both `api 503` on row 1 and `worker 502` on row 3.

```powershell
.\spanpaw.exe query examples/probes.csv --no-header --delimiter ';' `
  --where 'col2 >= 500' --select col1,col2 --compact
```

CSV and TSV use the first record as column names by default. **If a header is uncertain and values may be sensitive, start with `inspect FILE --fields --no-header`.** You get names like `col1` and `col2`. Switch to real column names once you confirm the header. Inspection and counts expose `header` and `delimiter`. A `delimiter_hint` suggests a separator without switching it. An exact count applies to the chosen settings.

You can reopen a CSV/TSV row export saved as `.dat` using the receipt’s `format`, `delimiter` and `encoding` (UTF-8 if omitted). Reserve `.gz` for gzip data. For `header:false` use `--no-header`. Add `--bom-as-data` when the receipt also says `bom_as_data:true` to keep the first character. Check the output `version`.

### Can you read code without the notebook outputs?

```powershell
.\spanpaw.exe query examples/latency.ipynb --array /cells `
  --where 'cell_type = code' --select source --compact
```

You get the two source lines from cell 2. SpanPaw skips prose and outputs and never runs the cell. Field selection affects the reply. Exporting a whole record preserves all its fields.

**Don't know the array index?** Filter by `name`. `at.row=2` means the second object. Use `--path /targets/1` to address it directly. JSON Pointer indices start at zero.

```powershell
.\spanpaw.exe query examples/settings.json --array /targets --where "name = server" --select features --offsets --compact
```

</details>

### Read a whole file, resume a page or find the latest error

| Goal | Start with | Check |
| --- | --- | --- |
| Every original byte | `read FILE --full --compact` | Start at zero. The version stays the same, byte ranges meet and the last `end` equals `size_bytes`. |
| All extracted Word or PDF text | `read FILE` without a page or paragraph range | Follow `more`. Check `no_text` and which parts the format supports. |
| A full local copy | `write NEW_FILE --from FILE` | Verify `committed` and `bytes_written`. Only a receipt returns to chat. |
| A specific answer | `search --locations`, `query --select` or `--count-by` | Check `state` and the count’s `exact` flag. One early hit cannot prove uniqueness. |

For ordinary pages, pass `next` as `--cursor` with the same selection and version. Decode binary `data_b64` separately on each page.

```powershell
.\spanpaw.exe read examples/build.log --full --compact
.\spanpaw.exe search examples/build.log --contains ERROR --reverse --first --context 1
.\spanpaw.exe search examples/build.log --contains E0308 --snippet 6
.\spanpaw.exe inspect examples/traffic.jsonl --fields --sample-rows 3
```

`--context` keeps nearby lines. `--snippet` keeps characters around a hit. `--sample-rows 3` describes just the first three records. Later records may have other fields.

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
<summary>Continue after closing the terminal or reassemble a long record under a small budget</summary>

**Resume after closing the terminal.** The bookmark `build-p2.spanpaw` contains paths and filters. Choose an unused name. The example reads lines 3 and 4 only after a successful save. To resume later, run the `next` line alone from the same root. Open only bookmarks you trust.

```powershell
$page = .\spanpaw.exe read examples/build.log --limit 2 --save-next build-p2.spanpaw | ConvertFrom-Json
$page
if ($LASTEXITCODE -eq 0 -and $page.state -eq 'more') {
    .\spanpaw.exe next build-p2.spanpaw
}
```

This CSV record has two coordinates. `fragment.at` locates **380 source bytes**. `fragment.offset` counts bytes inside the **471-byte JSON item**. Decode `fragment.data_b64` separately on each page and join in order before parsing. Limit each reply with `--max-bytes` or `--max-tokens`.

```powershell
.\spanpaw.exe read examples/jobs.csv --rows 2 --offsets --max-bytes 512
```

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/fragments.mobile.svg">
  <img src="docs/assets/fragments.svg" width="100%" alt="Replies of 510, 512 and 417 bytes carry three fragments. Decode and join them at offsets 0, 165 and 330 to recover the complete 471-byte JSON item.">
</picture>
</p>

</details>

### Check what a zero actually covers

```powershell
.\spanpaw.exe search examples/traffic.xlsx --contains error_rate --count --compact
.\spanpaw.exe search examples/traffic.xlsx --sheet Services --contains error_rate --locations --compact
```

The first returns `state=done`, `exact=true`, `count=0` and **`sheets_not_scanned=1`**. That zero covers `Requests`. The second finds the header in row 1 of `Services`. Use `read examples/traffic.xlsx --view sheets` before answering a workbook-wide question.

**Choose what comes back first.** Use `--count` for a total, `--locations` for positions or `--select` for fields. `--max-tokens` and `--max-bytes` cap one reply at a time. Each further page has its own budget.

`--max-scan-bytes` limits how much input is examined. The first 1,024 bytes of the request log yield `count=5`, `exact=false` and `state=partial`. The sixth error comes later.

<details>
<summary>Try a partial scan and spot omissions in PDFs, damaged records and batches</summary>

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

- Check `pages_without_text`, `no_text` and `math_omissions`. Inspect the original when needed.
- If parsing fails, use `--lines` to inspect physical lines. A CSV record can span several lines.
- Inspect each batch item's `state` and `error.code`. Resume or retry just the affected files.

[Check coverage and recover from errors](docs/recipes.md#coverage)

</details>

<a id="save"></a>

## From preview to a saved file

Use `write` to create, copy, append or replace a whole file. Use `edit` to change selected content. **Create mode stops if the name already exists.** Review the result with `--dry-run`. After approval, keep the arguments and pass the returned file plan with `--if-plan`.

### Create documents, edit fields and insert a line

These calls preview without writing. The workbook keeps the leading zeros in `001`, the CSV edit targets one failed record and the insertion keeps the original line 2.

```powershell
.\spanpaw.exe write notes.docx --text "Launch notes" --dry-run
.\spanpaw.exe write tasks.xlsx --sheet Tasks --text "ID`tStatus`n001`tDone" --dry-run
.\spanpaw.exe edit examples/jobs.csv --where status=failed --field status --text reviewed --dry-run --show-changes
.\spanpaw.exe edit examples/old.conf --lines 2 --insert before --text "log=true" --dry-run --show-changes
```

**Choose the value type.** `--text 200` writes a string. Use `--json 200` for a number in JSON or Excel. If a JSONL identifier might be a string or a number, `--where 'request === 20'` selects the number only.

<details>
<summary>What can I edit in Word, PowerPoint, PDF, Excel, images and gzip?</summary>

| File | What you can change | What to verify |
| --- | --- | --- |
| Text, config, binary | Insert lines, replace a literal or patch multiple byte ranges | YAML and TOML use text edits. Check syntax with a parser afterwards |
| JSON, JSONL, CSV, TSV | Update a value by path or change a field in matching records | Check the match count first. Keep IDs with leading zeros as strings |
| Word, PowerPoint, PDF | Create, append or replace text by paragraph, slide or page | Check the layout. PDF edits require mappable text. Scanned pixels are outside that scope |
| Excel | Create a workbook, append rows or write a cell or rectangle | Protected regions and formula cells reject edits. Recalculate when prompted |
| Still images | Crop, rotate, resize, cover rectangles or save to a different format | Check orientation and dimensions. Re-encoding strips metadata |
| ZIP, gzip | Edit one ZIP member or the contents of a gzip file | One archive layer. Read the copy with the same selector |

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

Separate Word paragraphs with newlines and PowerPoint slides or PDF pages with form feeds. Use `write --mode append` to add paragraphs, pages or worksheet rows. Check table ranges and formulas after appending rows.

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

<a id="restore"></a>

### Undo a change without overwriting a later edit

Use `edit --backup` to keep the original. The receipt’s `version` identifies the edited file and `backup_version` identifies the saved copy. Guard both during restore. If either version changed, stop and review the difference.

<details>
<summary>Try a preview, approval, restore and byte comparison on a scratch configuration</summary>

Use the same PowerShell window at the kit root. These steps create `scratch.json` and `scratch.bak`, leaving the sample untouched. Create a copy and preview changing `reports/daily` from `artifacts` to `archived`.

```powershell
$sp = '.\spanpaw.exe'
$copy = & $sp write scratch.json --from examples/settings.json | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$copy.committed) { throw 'Choose an unused name' }
$change = @('edit', 'scratch.json', '--path', '/paths/reports~1daily',
            '--text', 'archived', '--backup', 'scratch.bak', '--if-version', $copy.version)
$preview = & $sp @change --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Inspect source and backup' }
$preview.changes
```

Run this only after reviewing the single change. Check that `verified` is `true`.

```powershell
$done = & $sp @change --if-plan $preview.plan --verify | ConvertFrom-Json
if (!$done.committed -or !$done.verified) { throw 'Inspect both files' }
& $sp read scratch.json --path /paths/reports~1daily
```

Run the last step only to undo the change. The byte comparison should return empty `items` and `state=done`. Versions rely on file identity, size and modification time. A change that preserves all three can escape detection.

```powershell
$undo = @('write', 'scratch.json', '--mode', 'replace', '--from', $done.backup,
          '--if-version', $done.version, '--if-source-version', $done.backup_version)
$restored = & $sp @undo | ConvertFrom-Json
if (!$restored.committed) { throw 'Check target and backup versions' }
& $sp diff examples/settings.json scratch.json --compact
```

</details>

### Return two fields and keep all 11 source lines on disk

The compiler diagnostic spans multiple lines inside **one CSV record**. The first command reads the job and code. The second creates `failed.txt`. Run it only if you intend to save the entire record.

```powershell
.\spanpaw.exe query examples/jobs.csv `
  --where "status = failed" --select job,code --offsets

.\spanpaw.exe write failed.txt --from examples/jobs.csv `
  --where "status = failed" --report-fields job,code `
  --max-tokens 160
```

The receipt reports `build-cli` and `E0308`. The file contains the **380 original bytes**. `--report-fields` limits the receipt. **The export still includes the other fields.** For multiple records, set `--expect-matches N` or explicitly choose `--all-matches`.

<details>
<summary>What happens to a saved position after another line is inserted?</summary>

Insert request 99 just before request 20 on line 21 of a copy of the log. Both are valid JSON and both are **53 bytes**. Reading yesterday’s byte range succeeds and quietly selects the wrong request.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/moving.mobile.svg">
  <img src="docs/assets/moving.svg" width="100%" alt="Request 99 took the old position of request 20. The version check blocked the copy. A fresh lookup found request 20 on row 22.">
</picture>
</p>

With `--if-source-version`, the copy stops with `VERSION_CONFLICT`. The old cursor returns `STALE_CURSOR`. Querying by ID finds request 20 on line 22.

Keep the source version alongside the range. The last command below creates `approved.jsonl`. Guard the source with `--if-source-version`, guard a target with `--if-version` and check the length with `--expect-bytes`.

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

A version identifier cannot reconstruct an earlier file. Keep the original or a copy if the exact historical bytes matter.

</details>

### Why keep the original JSON spelling?

For an audit that requires the source fragment, this creates `server-copy.json` with the original spacing intact.

```powershell
.\spanpaw.exe write server-copy.json --from examples/settings.json --path /targets/1
```

```text
39 B   {"name": "server", "features": ["mcp"]}
36 B   {"name":"server","features":["mcp"]}
```

Both lines parse to the same value. The first is an exact copy of `[74,113)`. The second is compact Python JSON output. For a targeted JSON edit, spacing, line endings and numbers such as `1.00` outside the selected range also survive.

<a id="log-polling"></a>

### Read just the new part of a growing log

Take a `checkpoint` at the end. Pass it back on the next poll to retrieve appended content. An unchanged file yields empty text. Save the new checkpoint only after processing the chunk. Rotation or truncation can invalidate it.

```powershell
$mark = .\spanpaw.exe read examples/build.log --since end | ConvertFrom-Json
.\spanpaw.exe read examples/build.log --since $mark.checkpoint --compact
```

<a id="range-edit"></a>

<details>
<summary>Try a direct append, then preview a two-byte edit</summary>

The default `staged` strategy stages the whole result in the same directory and supports previews and backups. Use `direct` only for an authorized append where a partial write is acceptable. It needs a version and checks only the appended range. This example creates a scratch log and appends one line.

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

Try a two-byte preview on the sample you just created. The digits in `step=42` occupy bytes 11 and 12. The end offset is exclusive.

```powershell
.\spanpaw.exe edit $log --bytes 11:13 --text 43 `
  --if-version $saved.version --dry-run --show-changes
```

[Log checkpoints and large file edits](docs/guide.md#log-polling)

</details>

### How do I avoid appending twice after a lost reply?

Give the first commit a separate `--receipt-dir` and a unique `--idempotency-key`. After a disconnect, use `status` to look up the operation and `--check` to observe the file now. A `replayed` receipt describes history. On `unknown`, keep the original key and inspect the destination and backup. [Recovery steps](docs/recovery.md)

<details>
<summary>Discard one reply and look up the same key</summary>

**v0.10.0** · Put a copy of `spanpaw.exe` in an empty directory. This PowerShell example discards the append reply, looks up the key and repeats the request. Both folders are new for this example.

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

</details>

### Work with standard streams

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

Even if the producer stays open, the consumer can return **`002`** and exit after the second record. Use this to wait for one alert. `first=true` leaves later records unchecked.

To pass raw data to another program, run `.\spanpaw.exe write - --from examples/build.log --lines 4-4 --receipt`. Standard output contains **66 original bytes**. The JSON receipt goes to standard error. Capture the two streams separately.

[More worked examples](docs/recipes.md) cover multiple edits, restoring a backup, binary checks, UTF-16 and images.

<a id="combine"></a>

## Combine related operations in one call

| Task | Shortest route |
| --- | --- |
| One lookup, count or export | Call `read`, `query` or `write --where` directly. Require an explicit count or `--all-matches` to export multiple records |
| Same settings for several files | Pass 1–64 paths to `inspect`, `read` or `search`. Use an MCP `resource` array. Check each state and resume unfinished paths individually |
| Count overlapping conditions on one file | A [read-only plan](#shared-counts) can share one scan. Independent counts on different files may run concurrently |
| Verify an export or reuse one selection | `pipeline` or `io_pipeline` passes sources, versions and ranges in memory, confirms results and commits writes in order |
| A person or model needs to decide | Return the evidence or a preview. Make a separate call after approval |

**Pass a position without returning the log text.** Send a one-step plan on standard input. `return:"ref"` retains source ranges and `--max-ranges 1` allows just one range.

```powershell
$plan = '{"steps":[{"id":"hits","op":"search","resource":"examples/build.log","contains":"ERROR","return":"ref","expect_count":1}]}'
$plan | .\spanpaw.exe pipeline --stdin --max-ranges 1
```

Expect `count=1`, `ranges=1` and `bytes=66` in `results.hits`. An empty `committed` list confirms no writes. The reference expires at the end of this call.

**Need a verified export?** Review the [three-step plan](examples/verified-export.json) and run it only if you intend to create `failed.jsonl` in this directory.

```powershell
.\spanpaw.exe pipeline --file examples/verified-export.json
```

`query` selects six records → `write` uses `from_ref` to copy the original 321 bytes → `diff` checks the file against the same reference. Look for `results.verify.equal=true` and `committed=["export"]`. A plan has at most 16 steps. References live only for that call.

[Plan syntax, limits and receipts](docs/pipeline.md) · [Pin counts to one source version](docs/pipeline.md#shared-counts)

<a id="assistant"></a>

## Connect an AI assistant

**Start read-only.** Give your assistant access to the bundled `examples` directory and ask for the result you want.

> Which web request failed? Check the report, the archived workbook and the log. Cite the page, cell, line and original byte range. Leave all files unchanged.

- **CLI** Run `.\spanpaw.exe help --agent` for working examples. `.\spanpaw.exe query --help` lists all query options. `.\spanpaw.exe help --agent query --where` shows just the filter syntax.
- **Skill** Copy the whole [`query-local-files`](skills/query-local-files/SKILL.md) directory into your project's `.agents/skills/`. Keep `agents` and `references` and supply a trusted executable or MCP connection. The portable kit already includes a project copy.
- **MCP** Install the read-only MCPB or print your client's configuration. When rooted at `examples`, use `traffic.xlsx` as the tool argument.

```powershell
.\spanpaw.exe mcp --root examples --print-config --client codex
```

This prints settings with local paths. Redact them before sharing. `--client` also accepts `vscode` and `claude`. The default tools are `io_inspect`, `io_read`, `io_search`, `io_query` and `io_diff`. **Read access includes subfolders. A client may send returned content to a model.**

<details>
<summary>A complete MCP call and how to grant only the tools you need</summary>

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

If your client can match out-of-order replies by request ID, a read-only server can enable `--parallel-reads`. A short read can then finish while a large log is still being scanned. This command just prints a configuration.

```powershell
.\spanpaw.exe mcp --root examples --tools read,search --parallel-reads --print-config
```

**Enable `io_pipeline` together with the tools its steps need.** This profile grants only query and pipeline. The bundled [overlapping counts plan](examples/overlapping-counts.json) uses paths from the kit root. With the server rooted at `examples`, change each `resource` to `traffic.jsonl` for MCP.

```powershell
.\spanpaw.exe mcp --root examples --tools query,pipeline --print-config --client codex
```

These commands assume an existing `out` subdirectory inside `workspace`. They only print configuration. Update the client and restart the service to apply it.

```powershell
.\spanpaw.exe mcp --root workspace --tools read,search --print-config
.\spanpaw.exe mcp --root workspace --write-root out --print-config
.\spanpaw.exe mcp --root workspace --write-root out --allow-edit --print-config
```

1. The first profile exposes read and search only. The second adds create-only `io_write` to the default set. The third also enables `io_edit` and guarded append or replace. If using `--tools`, list every required operation.
2. Preview with `dry_run:true`. Include `show_changes:true` only when values can be shared. Check the location, count and output path. Stop for preview-only requests.
3. After approval keep the arguments, remove `dry_run` and `show_changes`, and pass `plan` as `if_plan`. Verify `committed`, the output version and the saved contents. Inspect files after a conflict or interruption.

</details>

### Keep the evidence and skip repeated text

```powershell
.\spanpaw.exe read examples/build.log --lines 2-4 --packed --compact
.\spanpaw.exe search examples/build.log --contains ERROR --offsets --packed --compact
.\spanpaw.exe query examples/traffic.jsonl --pointers --select request,/http/status,service --packed --compact
.\spanpaw.exe edit examples/build.log --replace ERROR WARN --replace telemetry metrics --compact --dry-run
```

The first call returns `first_line=2` and three strings. Add the zero-based index to recover the line number. `items[2]` is line 4. The third call uses ordered fields for row values. Read sparse objects by key.

- `--locations` omits values, `--offsets` adds source ranges where supported and `--compact` trims metadata. Decode consecutive packed lines from `first_line` and tabular results using `columns` and `value_fields`.
- Repeated `--replace` pairs target the original text together. Use `--edits` for distinct selectors. After approval, add `--verify` to a single-file edit to reopen and verify the result.
- In a supported private MCP session, opt into `reuse:true` on both group calls. For 64 changes, preview and approval together went from **1,940 to 1,043 tokens** for request arguments alone. [What to resend on approval](docs/pipeline.md#group-reuse)

[Agent task guide](docs/agent-use.md) · [`llms.txt`](llms.txt) · [Reading and evidence](skills/query-local-files/references/reading.md) · [Writing and recovery](skills/query-local-files/references/writing.md)

<details>
<summary>CLI and MCP equivalents, exit codes and what to do next</summary>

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
| Use help --agent for examples. Append a command and optionally one flag | `help` | — |

<!-- /spanpaw:commands -->

| State and CLI exit code | Next step |
| --- | --- |
| `done` · 0 | Use the result for the requested scope. Check `first` before assuming a search was exhaustive. |
| `more` · 0 | Pass `next` back as `cursor`. Keep the selection, adjust page size or budget if needed. |
| `error` · 2 / 3 / 4 | Check fields or budget (2), data or access (3), version, destination or expected matches (4). |
| `partial` · 5 | Check the scan cap and `bytes_written`. For batches, inspect each item and resume each path with its own `next`. |
| `unknown` · 6 | Inspect the destination before retrying. The final write could not be confirmed. |

MCP marks the last three states with `isError`. For `BUDGET_TOO_SMALL`, select fewer fields or raise the cap if allowed. For `STALE_CURSOR`, inspect the source and restart the query. On exit 5 or 6, check the receiver or destination before retrying. Streamed bytes cannot be recalled.

The CLI defaults to the current directory. Use `--root` to narrow it. Choose a trusted local folder. Path checks reject escapes and links, but the root is no substitute for OS isolation. File versions use identity, size and modification time, so some changes can go undetected.

[All command options](docs/guide.md#option-reference) · [59 tested skill examples](tools/check_skill.py)

</details>

## Benchmarks

Windows x64, v0.9.8, medians of 31 runs. CLI timings include startup. MCP uses a connected server. Python runs in process. Edits include preview, approval and readback, excluding human review.

| Task | Baseline | CLI | MCP |
| --- | ---: | ---: | ---: |
| Find 3 lines in 122 Rust files | `rg -n` 15.06 ms | 21.51 ms | 10.63 ms |
| Find 16 lines in 512 files | `rg -n` 19.46 ms | 38.73 ms | 26.66 ms |
| 44 changes across 8 files | Python 73.17 ms | 72.85 ms | 45.14 ms |

For one-off source lookups, `rg` beat a fresh CLI process on both inputs. An existing Python script is also a good fit. SpanPaw can carry positions into follow-up reads, group approval and verified exports.

[Full comparisons and past runs](docs/results.md) · [Method and P95](docs/benchmarks.md#developer-workflows) · [Raw samples](examples/developer-workflows-v0.9.8.json)

## Try it and report a problem

Run `demo.cmd` in the extracted kit for a read-only example. Open [showcase.html](showcase.html) locally to compare recorded CLI and MCP results. When reporting an issue, include `.\spanpaw.exe --version`, the command and a minimal, sanitized sample. [Manual](docs/guide.md) · [Issues](https://github.com/yiguoyi1/SpanPaw/issues) · [Security reports](SECURITY.md)

## License

Starting with 0.3.1, SpanPaw source code and original documentation use the source-available [MIT + NO CLAUDE license (MITNC-1.0)](LICENSE). Section 2 excludes Anthropic and the other parties it defines. Other users may use the project commercially, modify it and redistribute it under the license. Keep the copyright and permission notices and carry forward the Section 2 restrictions.

Independent users can choose their own tools and services for their own non-Anthropic purposes. This grants Anthropic no rights to retain the work, train on it, evaluate it or otherwise use it. See [LICENSE](LICENSE) for the full terms.

Third-party components and artwork retain their own terms. The code license grants no rights to the characters on the cover. Distribution archives include dependency notices in `notices`.
