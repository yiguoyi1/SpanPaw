# File tasks you can adapt

[Back to the homepage](../README.en.md) · [中文](recipes.zh-CN.md) · [All options](guide.md#option-reference)

Run these commands at the root of the extracted kit. When changing `--root`, give paths relative to that root. For steps that save data, choose unused output names. Keep a separate copy of any original you need.

## Choose what to deliver

`rg` is a good way to find a line. The extra work starts when an agent has to save **the exact record you reviewed** or change **just the cell you approved** and show its work.

| Deliverable | What the usual command gives you | What SpanPaw adds |
| --- | --- | --- |
| A multiline CSV error | `rg failed` finds a 55-byte line | All **380 original bytes**, with job, code and position on a receipt |
| A JSON node in its original spelling | `json.dumps` in compact mode emits 36 equivalent bytes | All **39 source bytes**, including three spaces |
| Yesterday’s approved record | The old offset and length still fit a different request | Reject a stale copy by source version and locate the request again |
| One cell in a zipped workbook | In Python, combine `zipfile` and `openpyxl` to read, edit and repack | One preview with both values, a recalculation flag and a plan for approval |

You can script each task. SpanPaw puts **position, version, coverage and outcome** in a shared CLI and MCP response. Use the bundled files to check the differences above.

### Check continuity when reading a whole file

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

<a id="coverage"></a>

## Catch missing evidence and recover from failures

A PDF prints `12` above `34`. Elsewhere it draws `RESULT 12` and `48` in separate runs on the same line. Searching for `1234` should miss and `RESULT 1248` should match. SpanPaw uses text positions and glyph widths to distinguish these cases. Both are regression tests.

| What can go wrong | What you can verify |
| --- | --- |
| Chinese text in PDFs printed from Edge, fillable forms | `ToUnicode` and `ActualText` recover the phrase “第一份中文文件”. A test form matched on one page both before and after flattening |
| Mixed Chinese and numeric text in Word PDFs | `共计1248件` matched in all four Word 16 exports. Control lines in SimSun, Microsoft YaHei and DengXian retained the typed spaces in `共计 1248 件` |
| Word symbols, pronunciation guides and slide equations | `5 μm` keeps its unit, “长沙” stays searchable and `37.5±0.08 mg/L` keeps its value. Unsupported symbols and equations flag the paragraph or slide |
| Excel decimals, chart sheets and filled formulas | `rate = 0.07` finds a value saved as `7.0000000000000007E-2`. List chart sheets and check how references move as a formula fills across cells |
| Older text encodings, ZIP names and scanned pages | Open common GBK entry names, get an encoding hint for NULs in unmarked UTF-16, and read adjacent Han characters such as “实验报告编号” together with Windows OCR |

When you see `state: partial` or `exact: false`, check for omitted content or an encoding hint before treating `count: 0` as evidence of absence. [What changed across 15 reports and where the limits are](guide.md#v070-checks)

### Can you recover line 3 when line 2 is malformed?

```powershell
$lines = @('{"id":1}', '{broken', '{"id":3}')
$lines | .\spanpaw.exe query - --as jsonl --rows 3 --compact
$lines | .\spanpaw.exe read - --as jsonl --lines 3 --compact
```

The record query reports `INVALID_DATA` on row 2 and exits with code 3. Reading by physical line retrieves the text `{"id":3}`. This recovers the line without establishing that the file is valid JSONL. Each command receives a fresh copy of the same input.

### Can a PDF contain a ticket number that search misses?

Open this [three-page synthetic scan](../examples/scanned-tickets.pdf). Ticket **73122** is visible on page 2, yet the text search returns `done` and an empty list.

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

**Replay these cases** with `python -B tools/check_examples.py .\spanpaw.exe`. The core checks include the PDF text layer. Optionally add `--tokens` for tiktoken with the o200k_base vocabulary, `--jq jq` for jq or `--ocr` for local OCR. [The recorded results](../examples/edge-cases-v0.7.1.json) omit machine paths and raw cursors.

**More ways to use it.** Search up to 64 files in one call. For a complete text or binary file, use `read --full` and verify consecutive ranges and versions. A small preview of the bundled cover uses about 94% fewer image bytes. A persistent MCP session can reuse parsed documents or disable document caching for sensitive tasks.

For a short text file, a single JSON value, recursive code search or a table join, consider `cat`, `jq`, `rg` or DuckDB respectively. SpanPaw is most useful when a task needs **mixed formats, source positions, bounded replies or exact copies**.

### When the input scan stops early

An empty result might cover the whole input or only part of it. This six-line log has an error on line 4.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="../examples/brand/spanpaw-mobile.svg">
  <img src="../examples/brand/spanpaw-match.svg" width="100%" alt="Line 4 of build.log points to src/report.rs:27. The original line occupies bytes [74, 140).">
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

## Export, edit and restore

### Edit a CSV and keep a copy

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

**Can the agent undo a change?** A stale retry returned `VERSION_CONFLICT`. Restoring from backup with both versions from the receipt reproduced every original byte. The model never needs the whole file. Allow space for a complete staged result when using the default strategy. [Preview, apply and restore](guide.md#guarded-edits)

### Verify an export against the original selection

Here is the plan in `examples/verified-export.json`. Follow the selection stored by `return:"ref"` to the two uses of `from_ref`. Running `.\spanpaw.exe pipeline --file examples/verified-export.json` creates `failed.jsonl` in the current directory.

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

**When does a pipeline help?** Use `write --where ... --all-matches` for a single export. For reuse, `return:"ref"` retains the source, version and byte ranges. Later steps consume the selection via `from_ref`. The [CSV example](../examples/verified-csv.json) parses a multiline failure log once, produces a report with a header and an import without one, then checks each against the source. The two files should differ by 20 bytes.

### Reuse the preview and read back the edit

**Approve 64 replacements without sending them twice.** On a supporting MCP server, opt into `reuse:true` on both `io_edit` calls. After approval repeat just the paths, `reuse` and `if_plan`. Add `verify:true` for a full byte check. Stop after the preview if that is all the user requested. In the [bundled measurements](../examples/agent-cost-v0.9.8.json), the approval request for 64 changes took a median **40 tokens**, including tool name and arguments.

**Did the write succeed?** After approval, use `--if-plan` with the reviewed plan and add `--verify` to the CLI edit. For `VERIFY_FAILED` with `committed:true`, inspect the published file before retrying. MCP `reuse` lasts five minutes in the same process and allows one submission attempt. On `PLAN_EXPIRED`, preview again and get fresh approval.

**Verify the bytes and the intended result.** In v0.9.8 add `verify:true` to an approved `edit` step, then have `search` assert that the new value occurs on exactly one line. The first check reads back the full result and compares its digest. The second tests the requested outcome. Check the IDs in `committed` before retrying. [Preview and verify in two calls](pipeline.md#verified-change)

[Two real requests](../skills/query-local-files/references/writing.md) · [Measurements with rg, jq and Python](benchmarks.md#agent-cost)

## Configuration, notebooks and binary data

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

### What changed in this deployment?

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/changes.mobile.svg">
  <img src="assets/changes.svg" width="100%" alt="Line 1 changes workers from 2 to 4, line 2 keeps format=json and line 3 adds retry=1.">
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

## Preview an image or recognize a scan

With `examples` as the authorized root, send `{"resource":"brand/spanpaw-cover.png","max_edge":480}` to MCP `io_read`. A vision client receives a **480 × 160** image. The **2172 × 724** source went from **2,401,601** to **129,335** bytes here, about **94.6%** smaller. These are binary image sizes before transport. Vision tokens and billing depend on the client and model.

`--max-edge` accepts 1–8192 pixels. Previews apply orientation, strip metadata and may shrink further to fit. Check the actual dimensions. `--view image` keeps the original including potentially sensitive metadata. CLI image replies carry Base64. Avoid pasting that string into a language model.

```powershell
.\spanpaw.exe inspect examples/brand/spanpaw-cover.png
.\spanpaw.exe read examples/brand/spanpaw-cover.png --max-edge 480 |
  ConvertFrom-Json | Select-Object width,height,image_bytes
```

Try `spanpaw read examples/scanned-tickets.pdf --ocr --pages 1-2` for scanned PDFs and `spanpaw read receipt.jpg --ocr` for images. Windows defaults to the installed system OCR engine. Set `SPANPAW_OCR_LANG` to an installed language such as `zh-Hans-CN`. For other platforms or to use Tesseract, set `SPANPAW_TESSERACT` to a trusted absolute local executable path. Also set `SPANPAW_PDFTOPPM` for PDFs. External engines and language packs are separate installs. Follow cursors after at most eight pages per call. Check important names, numbers and low-quality scans against the original. [v0.7.1 preview results](../examples/previews-v0.7.1.json) · [Archived OCR sample from v0.6.0](../examples/vision-v0.6.0.json)

## Try it with the cover image

> Save a copy of the homepage cover. Report the outcome and omit the encoded image.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="assets/copy.mobile.svg">
  <img src="assets/copy.svg" width="100%" alt="The first directory page shows spanpaw-cover.png, spanpaw-kit.svg and spanpaw-match.svg. The copy receipt confirms 2,401,601 bytes written to cover-copy.png.">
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

## Can it query a UTF-16 PowerShell report?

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

<a id="log-polling"></a>

## Follow a growing log and preview a byte edit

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

### How do I change ten bytes without overwriting the original in place?

Try a two-byte preview on the sample you just created. The digits in `step=42` occupy bytes 11 and 12. The end offset is exclusive.

```powershell
.\spanpaw.exe edit $log --bytes 11:13 --text 43 `
  --if-version $saved.version --dry-run --show-changes
```

Expect `change_count:1`, `committed:false` and `bytes_written:0`. A ten-byte edit at 1 MiB uses `--bytes 1048576:1048586`. On a file of at least 8 MiB, a same-path edit guarded by `--if-version` can clone the data into a staging file if every replacement keeps its width. The clone takes the edits and replaces the original after validation. When cloning is unavailable, SpanPaw stages a full copy. Keep space for that fallback. Reviewed plans and backups can add a full pass. [Conditions and recovery](guide.md#log-polling) · [Measured costs](benchmarks.md#large-io)

## Check a documentation claim in this repository

Run from the root of the v0.9.8 kit or its source checkout. Find the first mention of `Requests!C22` in each README, then read the agent brief’s token count from the report.

```powershell
.\spanpaw.exe search README.md README.en.md `
  --contains 'Requests!C22' --first --locations --compact
.\spanpaw.exe read examples/agent-interface-v0.9.8.json `
  --path /costs/agent/tokens --compact
```

The first command locates the first mention of the cell in both files and reports each version. The second reads one number from the report. The v0.9.8 brief includes 20 templates and measures 498 tokens.

[User guide](guide.md) · [Pipelines](pipeline.md) · [Recovery](recovery.md)
