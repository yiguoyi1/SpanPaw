<p align="center">
  <img src="examples/brand/spanpaw-cover.png" width="100%" alt="SpanPaw · Local file tools for AI agents">
</p>
<p align="center"><sub>Chiikawa © nagano. The character illustrations in this presentation were created with AI assistance solely for a noncommercial open-source project showcase. This project is unaffiliated with the original work or its rights holders.</sub></p>

<p align="center">
  <strong>Find the evidence. Preview the change. Keep the original.</strong><br>
  SpanPaw is a local file tool for AI agents.<br>
  Search across formats, read in full within a budget and edit a workbook inside a ZIP.
</p>

<p align="center">
  <strong><a href="https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.7.1">v0.7.1 preview</a></strong> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-windows-x86_64.zip">Windows x64 ZIP</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-windows-x86_64.mcpb">MCPB</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-source.zip">Source</a> · <a href="https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SHA256SUMS">SHA-256</a><br>
  <img src="examples/brand/spanpaw-kit.svg" width="300" alt="Rust, CLI and MCP, works offline"><br>
  <a href="README.md">中文</a> · <strong>English</strong><br>
  <a href="#quick-start">Quick start</a> · <a href="#six-tasks-you-can-try">Examples</a> · <a href="#connect-via-mcp">MCP</a> · <a href="#benchmarks">Results</a>
</p>

> **First session with an agent?** Start with `spanpaw help --agent`. Get 15 command templates, pagination and write guards in 359 tokens (`o200k_base`). In the extracted Windows `SpanPaw` folder, use `.\spanpaw.exe help --agent`.

**Editing a workbook?** An Excel cell change with version discovery took 104 ms versus 430 ms with openpyxl in our 10,000-row test. For frequent log appends, prefer native append. [See all eight write comparisons](#benchmarks).

## One request, five files

> The incident report says a web request failed. Check the Word document, PDF, slides, workbook and original log. Which request was it, and where can I verify it?

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/evidence.mobile.svg">
  <img src="docs/assets/evidence.svg" width="100%" alt="web occurs in Word paragraph 14, PDF pages 1–2, slides 2–3, Excel rows 22–25 and log lines 21–24. The only 5xx is request 20 with status 503.">
</picture>
</p>

A search with the default scope finds `web` in 13 locations across five files. Paragraph 14 in the Word document body names the service. Filter the `Requests` sheet for 5xx responses and only **request 20, HTTP 503** remains. Check it on PDF page 2, slide 3, worksheet row 22 and log line 21.

```powershell
.\spanpaw.exe search examples/incident.docx examples/incident.pdf `
  examples/incident.pptx examples/traffic.xlsx examples/traffic.jsonl `
  --contains web --locations --compact
```

`--locations` omits the matching text. Get three fields from the workbook, then read the same row inside a ZIP without extracting anything to disk.

```powershell
.\spanpaw.exe query examples/traffic.xlsx --where "service = web" `
  --where "status >= 500" --select request,status,source_line --compact
.\spanpaw.exe read examples/incident.zip --member reports/traffic.xlsx --cells A22:D22
```

```json
{"at":{"row":22},"value":{"request":20,"source_line":21,"status":503}}
```

The snippet shows one item from the response. The kit includes synthetic data and [verified locations and values](examples/multiformat-v0.7.1.json). On Windows, double-click **`demo.cmd`** for a five-step read-only run. Open **`showcase.html`** offline for bilingual charts, CLI commands and MCP arguments. Choose your authorized root before copying MCP arguments. The default needs only the `examples` folder.

<details>
<summary><strong>Verify the report, slide and original log line</strong></summary>

```powershell
.\spanpaw.exe read examples/incident.docx --paragraphs 14 --compact
.\spanpaw.exe read examples/incident.pdf --pages 2 --compact
.\spanpaw.exe read examples/incident.pptx --slides 3 --compact
.\spanpaw.exe read examples/traffic.jsonl --rows 21 --compact
```

The worksheet starts with a header and the log starts with data. Log line 21 is therefore sheet row 22.

</details>

## Review one cell before you change it

**Try it in v0.7.1** · Open PowerShell in the extracted `SpanPaw` folder. First review the proposed change and plan. Save the copy only after checking them.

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
| Append or replace a file | `write --mode append` or `replace`. In-place changes require a preview's `--if-plan` or a reviewed `--if-version`. Add `--backup` to keep the previous bytes |
| Limit client access | MCP starts read-only. `--write-root out` grants creation only. Add `--allow-edit` to permit updates there |

**How much of the source changes?** The [reproducible check](tools/check_edits.py) changes `ms` from `1.00` to `45` for numeric ID `2` in a 1,048,658-byte JSON file. A second record uses the string ID `"2"`.

| Check | Python `json.loads` → assign → default `json.dumps` | SpanPaw `--array /jobs --where 'id === 2' --path /ms --json 45` |
| --- | --- | --- |
| Data after parsing again | Same | Same |
| Unselected `ms` literal | `1.0` | `1.00` |
| Original bytes outside the change | Reserialization also changes whitespace and line endings | Byte-identical, including BOM and CRLF |

**Can the agent undo a change?** A stale retry returned `VERSION_CONFLICT`. Restoring from backup with both versions from the receipt reproduced every original byte. The model never needs the whole file. Local publication still stages the complete result, so allow disk space for it. [Preview, apply and restore](docs/guide.md#guarded-edits)

## Change a cell inside a ZIP and keep the original

Suppose a retest of request 20 succeeded. Make a demo copy with status 200. Point the agent at `Requests!C22` in `reports/traffic.xlsx`. SpanPaw works on that member in memory. No extraction directory is needed.

```powershell
$patch = @('edit', 'examples/incident.zip', '--member', 'reports/traffic.xlsx',
           '--sheet', 'Requests', '--cells', 'C22', '--json', '200',
           '--output', 'review.zip')
$preview = & $sp @patch --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Preview failed' }
$preview.changes
```

| Review before committing | Result for this example |
| --- | --- |
| Target | The number in `Requests!C22` changes from **503 to 200**. It stays numeric. |
| Dependent cells | **9 formulas** on `Services` stay intact. The copy drops stale caches and reports `recalculation_required: true`. |
| Original | Preview creates no output. After commit the source ZIP and the contents of all other members are unchanged. |

After review, run the following commands. Use an unused name for `review.zip`. In an independent test on the same workbook, the total error count across three services fell from 6 to 5 after Excel recalculated the formulas.

```powershell
& $sp @patch --if-plan $preview.plan
if ($LASTEXITCODE -ne 0) { throw 'Commit failed' }
& $sp read review.zip --member reports/traffic.xlsx --sheet Requests --cells C22
```

### Use the same preview and commit steps across formats

Run these in the PowerShell session above. Choose `--output` for a separate copy or add `--backup` for an in-place change. Review the target before removing `--dry-run`.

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

## Does zero matches mean it is absent?

A PDF prints `12` above `34`. Elsewhere it draws `RESULT 12` and `48` in separate runs on the same line. Searching for `1234` should miss and `RESULT 1248` should match. SpanPaw uses text positions and glyph widths to distinguish these cases. Both are regression tests.

| What can go wrong | What you can verify in v0.7.1 |
| --- | --- |
| Chinese text in PDFs printed from Edge, fillable forms | `ToUnicode` and `ActualText` recover the phrase “第一份中文文件”. A test form matched on one page both before and after flattening |
| Mixed Chinese and numeric text in Word PDFs | `共计1248件` matched in all four Word 16 exports. Control lines in SimSun, Microsoft YaHei and DengXian retained the typed spaces in `共计 1248 件` |
| Word symbols, pronunciation guides and slide equations | `5 μm` keeps its unit, “长沙” stays searchable and `37.5±0.08 mg/L` keeps its value. Unsupported symbols and equations flag the paragraph or slide |
| Excel decimals, chart sheets and filled formulas | `rate = 0.07` finds a value saved as `7.0000000000000007E-2`. List chart sheets and check how references move as a formula fills across cells |
| Older text encodings, ZIP names and scanned pages | Open common GBK entry names, get an encoding hint for NULs in unmarked UTF-16, and read adjacent Han characters such as “实验报告编号” together with Windows OCR |

When you see `state: partial` or `exact: false`, check for omitted content or an encoding hint before treating `count: 0` as evidence of absence. [What changed across 15 reports and where the limits are](docs/guide.md#v070-checks)

## Two valid 53-byte records. Which one did you approve?

> Yesterday the agent found the failed request. Today you approve the export. Someone has inserted a row in the meantime. Can the agent still trust the old line number?

We inserted request 99 before line 21 in a copy of the log. It has the same length as request 20. Both are valid JSON. **The row, byte range and length still look right while the request has changed.**

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/moving.mobile.svg">
  <img src="docs/assets/moving.svg" width="100%" alt="Request 99 took the old position of request 20. The version check blocked the copy. A fresh lookup found request 20 on row 22.">
</picture>
</p>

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

## Save a 1 MiB record locally and return two fields

> Find the failed build. Give me the job name and error code. Save the full record without pasting the log into chat.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/delivery.mobile.svg">
  <img src="docs/assets/delivery.svg" width="100%" alt="Median CLI receipt of 116 tokens including build-cli and E0308. The exact 1 MiB record spans 15,421 lines.">
</picture>
</p>

`--report-fields` selects which business fields the agent sees. The receipt also includes the source range, versions, byte count and write status. The local copy keeps every field, quote, Unicode character and line ending. **Review the copy before sharing it.**

Try it on the bundled `jobs.csv`. Use a new destination. This smaller sample writes **11 lines, 380 bytes**.

```powershell
.\spanpaw.exe write failed.txt --from examples/jobs.csv `
  --where "status = failed" --report-fields job,code --max-tokens 160
```

The diagram uses `failed.csv` from the larger test. We repeated the task with **one 1 MiB record spanning 15,421 lines**. Its raw text takes 308,400 tokens. An independent Python `csv` script applied the same filter, required a unique match, saved the original record and returned the same two fields. Both files matched the input byte for byte.

| Fresh process | Argument tokens | Output tokens | Total | Median time |
| --- | ---: | ---: | ---: | ---: |
| SpanPaw CLI | 34 | 116 | **150** | **21.15 ms** |
| Inline Python | 172 | **13** | 185 | 40.27 ms |

Python prints only the two fields. A reusable script also avoids sending its code each time. SpanPaw returns verification details with the fields. A synthetic marker inside the log stayed out of both CLI and MCP replies. The complete MCP response, including its wrapper, measured 280 tokens in a separate call.

<sub>Windows x64, warm filesystem, 31 interleaved rounds. Arguments are compact JSON arrays without the executable. Output includes the final newline. Counts use o200k_base. The raw record count describes the cost of sending the original text to a model.</sub> [Raw runs](examples/handoff-v0.7.1.json) · [Reproduce](tools/check_handoff.py)

**What if the selection is wrong?** The default requires exactly one match. Other checks stop a copy if the name is taken, the receipt would exceed its budget or a supplied source version has changed. The fixture verifies all five refusal cases, including zero and multiple matches.

<details>
<summary><strong>Inspect first, then save all 11 lines in the bundled example</strong></summary>

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/jobs.mobile.svg">
  <img src="docs/assets/jobs.svg" width="100%" alt="The build-cli job failed in jobs.csv. Chat shows build-cli and E0308. The local file failed.txt keeps all 11 lines.">
</picture>
</p>

### ① Review just two fields before saving

Filter for failed jobs. `--select` picks the fields to return. `--offsets` gives the agent the location of the original record.

```powershell
$src = 'examples/jobs.csv'
$q = .\spanpaw.exe query $src `
  --where 'status = failed' `
  --select job,code --offsets |
  ConvertFrom-Json
$q.items[0] | ConvertTo-Json
```

**One match** gives you the job `build-cli` and error code `E0308`. The row number counts data records after the header.

```json
{
  "at": {
    "row": 2,
    "start": 46,
    "end": 426
  },
  "value": {
    "code": "E0308",
    "job": "build-cli"
  }
}
```

### ② Save the version you reviewed

Continue in the same PowerShell session. Once the query finishes with exactly one match, pass the byte range `[46, 426)` and source version to `write`. The agent can save the record without reading the log into the conversation or retyping it.

```powershell
if ($q.state -ne 'done' -or
    $q.items.Count -ne 1) {
  throw 'Check the selection'
}

$at = $q.items[0].at
$n = $at.end - $at.start
$span = "$($at.start):$($at.end)"
$v = $q.version

.\spanpaw.exe write reviewed.txt `
  --from $src --bytes $span `
  --if-source-version="$v" `
  --expect-bytes $n
```

`reviewed.txt` matches the `failed.txt` from the single call above. This example uses a deliberate Rust compiler error. All 380 bytes survive the copy, including doubled CSV quotes and line breaks.

```text
build-cli,failed,E0308,"error[E0308]: mismatched types
 --> src/report.rs:2:5
  |
1 | pub fn report_id() -> u64 {
  |                       --- expected `u64` because of return type
2 |     String::from(""42"")
  |     ^^^^^^^^^^^^^^^^^^ expected `u64`, found `String`

error: aborting due to 1 previous error

For more information about this error, try `rustc --explain E0308`."
```

The copy omits the header and includes fields the query left out. Check it before sharing. You’ll get `EXISTS` if the destination already exists or `VERSION_CONFLICT` if SpanPaw detects a source version change. Both leave existing files intact.

</details>

<details>
<summary><strong>Reproduce the 1 MiB comparison and refusal checks locally</strong></summary>

The first run uses the Python 3.10+ standard library. The second also needs tiktoken and its o200k_base vocabulary. Fixtures stay in a temporary directory.

```powershell
python -B tools/check_handoff.py .\spanpaw.exe
python -B tools/check_handoff.py .\spanpaw.exe --tokens --rounds 31
```

</details>

## Quick start

**0.7.1 preview** · One Windows x64 executable, about 9.40 MiB with its tokenizer · [MITNC-1.0](LICENSE)

> **Upgrading from v0.6** · Replace the binary or reinstall the MCPB and restart the server. Re-read files affected by encoding, form or formula issues. The MCPB stays read-only by default. Editing needs an explicit grant.

**Windows quick start** · Save the [ZIP](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-windows-x86_64.zip) and [its checksum](https://github.com/yiguoyi1/SpanPaw/releases/download/v0.7.1/SpanPaw-v0.7.1-windows-x86_64.zip.sha256) in the same empty folder and open PowerShell there. The preview is unsigned. Check the download source. These commands check the hash before extracting the kit and running five read-only steps. Core reads work offline without Python, a model or an API key.

```powershell
$zip = 'SpanPaw-v0.7.1-windows-x86_64.zip'
$expected = ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -split '\s+')[0]
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
    throw 'SHA-256 mismatch'
}
Expand-Archive -LiteralPath $zip -DestinationPath .
Set-Location .\SpanPaw
.\spanpaw.exe --version
.\demo.cmd --no-pause
```

**Try it with an agent.** Open the trusted extracted folder in Codex. Allow the bundled `spanpaw.exe` or use a configured read-only MCP server. Invoke the [included skill](skills/query-local-files/SKILL.md) with this prompt.

> `$query-local-files` Find the failed web request in the slides under examples. Cross-check the compressed log and workbook inside the ZIP. Cite the slide, log line and cell. Leave all files untouched.

Expect request 20, HTTP 503, slide 3, log line 21 and `Requests!C22`.

**Building from source?** Run Cargo at the repository root. On Windows, copy the result beside the examples to try the commands above.

```powershell
cargo build --release --locked
Copy-Item .\target\release\spanpaw.exe .
.\spanpaw.exe read examples/incident.pdf --pages 2
```

On macOS or Linux, build with the same Cargo command and run the binary directly. Native runtime measurements for this preview come from Windows x64.

```sh
./target/release/spanpaw query examples/traffic.xlsx \
  --where 'service = web' --where 'status >= 500' \
  --select request,status,source_line --compact
```

**Trying it with an agent?** Load the matching `.mcpb` in a compatible client and choose the extracted `examples` folder. For Codex, the following prints a read-only configuration. It leaves your client settings untouched. Clients can start in a different working directory, so the output uses absolute paths for the executable and authorized root. Remove them before sharing.

```powershell
.\spanpaw.exe mcp --root examples --client codex --print-config
```

## Six tasks you can try

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/strengths.mobile.svg">
  <img src="docs/assets/strengths.svg" width="100%" alt="Read by position, set token and byte limits, resume mid-record, copy original bytes, stop at the first hit and control where an agent can write.">
</picture>
</p>

Run these examples from the repository or portable kit root. The examples use bundled data and create new files only. Run `python -B tools/check_examples.py .\spanpaw.exe` to check all six in a temporary directory with Python 3.10+ and its standard library. [Recorded results](examples/edge-cases-v0.7.1.json)

### ① Go straight to the evidence

“Where did the build break? Show me line 4.” The same `read` command accepts a directory, byte range, physical line, logical record or nested value. Prefix each row with `.\spanpaw.exe`.

| Command | What comes back |
| --- | --- |
| `read examples/brand --limit 2` | The first entry is `spanpaw-cover.png`. |
| `read examples/diagnostic.bin --bytes 0:8` | The decoded bytes are `00 FF 01 80 41 41 42 43`. |
| `read examples/build.log --lines 4-4` | Error `E0308` at `src/report.rs:27`. |
| `read examples/traffic.jsonl --rows 21` | Request 20, HTTP 503. |
| `read examples/settings.json --path /paths/reports~1daily` | The key contains a literal slash. Its value is `artifacts`. |

### ② Cap both tokens and bytes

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

### ③ Resume inside a single record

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

### ④ Keep the original spaces and quotes

“Why did the checksum change if the settings are identical?” Compare a direct excerpt with compact JSON.

```powershell
.\spanpaw.exe write server-copy.json --from examples/settings.json --path /targets/1
jq -bcj '.targets[1]' examples/settings.json
```

```text
39 B   {"name": "server", "features": ["mcp"]}
36 B   {"name":"server","features":["mcp"]}
```

Both parse to the same value. `jq` emits 36 bytes. SpanPaw copies **39 bytes** at `[74, 113)`, including three spaces. The source slice and the copy have the same SHA-256 prefix `f289a5e60d50`. Compact output yields `c92c2777ddbd`. Use `jq` when you want a value. Keep the original bytes to reproduce an input exactly.

### ⑤ Get the first failure before the producer closes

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

### ⑥ Allow new files only in the chosen folder

MCP offers five read-only tools by default. To let an agent create outputs, first ensure `examples/out` exists. Create it with `.\spanpaw.exe write examples/out --kind directory` if needed.

```powershell
.\spanpaw.exe mcp --root examples --write-root out --print-config
```

Start the server through the generated configuration and pass these arguments to `io_write`.

```json
{
  "resource": "out/failed.txt",
  "from": "jobs.csv",
  "where": ["status = failed"],
  "report_fields": ["job", "code"]
}
```

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/scope.mobile.svg">
  <img src="docs/assets/scope.svg" width="100%" alt="Creating out/failed.txt succeeds. A repeat returns EXISTS. Writing blocked.txt outside out returns ACCESS_DENIED.">
</picture>
</p>

The first call saved **380 bytes** from the one failed job. Repeating it returned `EXISTS`. Changing only `resource` to `blocked.txt` returned `ACCESS_DENIED`. This scope applies to the configured MCP server. Other tools and operating system permissions have their own controls.

## Six questions where the first answer can mislead

### Does `done` mean the entire workbook was searched?

The `Requests` sheet has no `error_rate`. The first row of `Services` has it. Both searches return `done`.

```powershell
.\spanpaw.exe search examples/traffic.xlsx --contains error_rate --locations --compact
.\spanpaw.exe read examples/traffic.xlsx --view sheets --compact
.\spanpaw.exe search examples/traffic.xlsx --sheet Services --contains error_rate --locations --compact
```

Read `sheet` to see what was searched. Here `sheets_not_scanned: 1` means one sheet was outside the search. The default is the first visible worksheet. For workbook-wide questions, list sheets and search each relevant one. Send requests with `--sheet` to the Excel file separately.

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

## Benchmarks

These measurements use **SpanPaw v0.7.1 on Windows x64**. Each comparison uses matching inputs and checks the requested result. In-place writes and staged publication have separate baselines.

### How many writes does it take to change 1,000 positions?

In a 4,096,000-byte file, change 14 bytes at each of 1,000 positions. Submit one `--edits -` array for **one guarded commit** and one complete result. If every equal-width byte replacement already matches, `--if-version` skips staging and returns `changed:false` and `committed:false`.

| Task | Version known | Inspect then commit | Dry run then commit by plan | Staged reference |
| --- | ---: | ---: | ---: | ---: |
| Overwrite 10 B in the middle of a 1 GiB log | 1,372 | 1,377 | 4,095 | Python 1,552 |
| Append one 100 B line to a 1 GiB log | 1,456 | 1,461 | 2,831 | Python 1,524 |
| Overwrite 1,000 distinct positions in one batch | 14.37 | 18.50 | 36.42 | Python 15.35 |
| Replace 1,000 occurrences of one literal | 17.25 | 21.10 | 33.09 | Python 16.65 |
| Update the final status in 125,000 JSON rows | 106.50 | 110.75 | 184.50 | Python 224.66 · jq 826.79 |
| Edit Excel row 9,001 and retain another sheet’s formula | 97.33 | 104.03 | 185.00 | openpyxl 430.18 |
| Change one marker in Word paragraph 1,801 | 15.78 | 21.85 | 27.11 | python-docx 49.91 |
| Change one ZIP member and preserve 16 others | 20.20 | 26.16 | 43.75 | zipfile 135.03 |

**Median milliseconds, lower is faster.** Warm Windows x64 file cache. SpanPaw uses a resident MCP process including client JSON and transport. Python libraries are loaded, jq includes startup. Staged references flush a temporary file before replacement. Three rounds per 1 GiB task, eleven for the others. Restoration and checks run outside each timer. The JSON test checks values and original bytes. SpanPaw retained unrelated whitespace and the spelling `1.2300`. Independent readers verified spreadsheet values, formulas, paragraphs and selected styles.

**Prefer native append for continuous logs.** Direct Win32 writes with flush took 3.02 ms for append and 3.52 ms for the 10 B overwrite. SpanPaw still stages a full result for real changes. A backup adds a second copy. For review, `--dry-run` and `--if-plan` check source and result content. Direct writes avoid copying a large file but may leave partial changes on interruption.

### What does a first preview cost? What about the next look?

| Preview with a 480 px long edge | SpanPaw MCP | Windows WIC | Pillow |
| --- | ---: | ---: | ---: |
| 4,000 × 3,000 JPEG | 31.37 ms | **13.74 ms** | 27.14 ms |
| 1,920 × 1,080 PNG | **21.92 ms** | 37.81 ms | 32.49 ms |

Medians over 21 uncached preview requests. SpanPaw and WIC include a process round trip, Pillow runs in process. All return Base64. Encoding, output size and quality differ. Against a full decode and Lanczos resize, JPEG PSNR was 43.31, 39.24 and 40.46 dB respectively. WIC leads for dimension checks and first-look JPEG latency.

Alternate 240 and 480 px previews of that JPEG in one MCP session. Returning to 480 took **0.94 ms** over 19 rounds (median). The server checks source bytes before reuse. On Windows, eligible large baseline JPEG previews use native downsampling. Image edits and OCR keep full decoding.

[Edit measurements](examples/edits-v0.7.1.json) · [Preview, quality and cache measurements](examples/previews-v0.7.1.json) · [Edit benchmark](tools/compare_edits.py) · [Image benchmark](tools/compare_previews.py) · [Reproduction steps](docs/benchmarks.md)


**Read each pair independently. Lower is better.** These charts measure latency, peak working set or output length. Each pair uses the same input and independently checked answers.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/comparisons.mobile.svg">
  <img src="docs/assets/comparisons.svg" width="100%" alt="Excel lookup 30.78 vs 345.31 ms, JSON peak working set 10.89 vs 61.65 MiB, sparse edits 1,262 vs 1,925 tokens and short log 436 vs 360 tokens.">
</picture>
</p>

- **Lookups.** The last Excel row took about one eleventh of the openpyxl time from the CLI. A five-file search took 2.20 ms with MCP, 10.04 ms in warm Python and 13.70 ms from a fresh CLI process.
- **Memory.** Looking up the last of 100,000 JSON entries used a peak working set of 10.89 MiB versus 61.65 MiB with `jq`. For just the value, `jq` printed fewer tokens.
- **Context.** Keeping all 250 scattered offsets and both byte values, `diff --packed --compact` used about 34% fewer output tokens than `cmp -l`. For a full 1,286-byte log, `cat` saved 76 tokens.

Windows x64, warm filesystem. Time and memory are medians over 31 runs. CLI timings include process startup. Python was already running for openpyxl. Diff output uses 31 runs, the short log uses one complete read. Token counts use `o200k_base` on stdout including the final newline. [Documents](examples/compare-documents-v0.7.1.json) · [CLI](examples/cli-tasks-v0.7.1.json) · [Full reads](examples/full-read-v0.7.1.json)

### Document tasks by elapsed time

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

<details>
<summary><strong>Log scans, early hits, misses and repeat reads over MCP</strong></summary>

## How much of a large log does the answer require?

For each pair, search the same roughly 200 MiB log for a literal and verify line numbers, offsets and content. Both tools start fresh processes. Times are median milliseconds from 31 alternating rounds after one warmup each, on Windows x64 with a warm file cache.

| Result requested | SpanPaw | ripgrep default | SpanPaw | ripgrep `--no-mmap` |
| --- | ---: | ---: | ---: | ---: |
| First three matching lines | 12.30 | **9.98** | 13.23 | **11.05** |
| Only match at EOF | **41.18** | 114.50 | **28.29** | 51.99 |
| Full scan to establish no match | **30.15** | 102.74 | **37.33** | 61.42 |
| Chinese phrase at EOF in a multilingual variable-width log | **51.24** | 162.09 | **50.74** | 83.43 |

Each pair was timed independently. For the EOF hit, SpanPaw's peak working set was about 9.2 MiB. Mapped pages contribute to the default ripgrep working set. With `--no-mmap`, ripgrep used about 6.4 MiB. This test excludes recursive search, regular expressions and cold disk access.

[Paired runs](examples/cli-search-v0.7.1.jsonl) · [Large file results](examples/large-io-v0.7.1.jsonl) · [Reproduction](docs/agent-use.md)

## 🗂️ Does a second question require parsing the file again?

SpanPaw reopens and checks the source in the same MCP session. Eligible files can reuse parsed data. These are medians over 31 repeated requests on the same inputs, **excluding the initial parse**.

| Repeat request | ms |
| --- | ---: |
| Find `web` in five different file types | 1.05 |
| Read the last Excel row | 0.40 |
| Read page 90 of the PDF | 0.37 |
| Find 11 matching Word paragraphs | 0.35 |

The in-memory cache holds up to eight entries with at most 4 MiB of source bytes and an estimated 8 MiB of parsed data in total. Reuse requires byte-for-byte equality. Entries disappear when the process exits. Set `SPANPAW_NO_CACHE=1` before starting MCP to disable parsed data caching.

For logs and tables a separate position index is available. The index holds positions only. Files of at least 1 MiB qualify. Up to eight indexes use at most 256 KiB of coordinates in total and disappear when the server exits. The first search still has to scan. One-shot CLI calls, streams, cursor resumes and reads with a scan cap bypass this index.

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

## Which formats can I use?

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

## Do you need the whole file or one answer?

| Goal | Start with | Check |
| --- | --- | --- |
| Every original byte | `read FILE --full --compact` | Start at zero. The version stays the same, byte ranges meet and the last `end` equals `size_bytes`. |
| All extracted Word or PDF text | `read FILE` without a page or paragraph range | Follow `more`. Check `no_text` and which parts the format supports. |
| A full local copy | `write NEW_FILE --from FILE` | Verify `committed` and `bytes_written`. Only a receipt returns to chat. |
| A specific answer | `search --locations`, `query --select` or `--count-by` | Check `state` and the count’s `exact` flag. One early hit cannot prove uniqueness. |

**Small pages have a cost.** The 1,286-byte `traffic.jsonl` takes one page and 436 CLI output tokens by default. A cap of 400 takes two pages and 505 tokens in total. Each page carries metadata. When only a few fields matter, select them first. Set `--max-tokens` for an actual per-response constraint. [Full reads](examples/full-read-v0.7.1.json) · [400-token runs](examples/bounded-400-v0.7.1.json)

<details>
<summary><strong>Rebuild and verify a complete file in 512-byte replies</strong></summary>

Run this Python 3 example from the repository or the Windows kit. It prints 1286. The small limit is deliberate for this example. Decode each binary page separately. For text pages concatenate the text values in order.

```python
import base64, json, os, subprocess
from pathlib import Path

exe = "./spanpaw.exe" if os.name == "nt" else "./target/release/spanpaw"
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

### Which service had the most 5xx responses?

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/traffic.mobile.svg">
  <img src="docs/assets/traffic.svg" width="100%" alt="Of 12,000 generated requests, 3,000 had 5xx responses. api accounted for 1,500, worker for 1,000 and the rest for 500. Median CLI output was 75 tokens over nine runs.">
</picture>
</p>

Run this on the **24 requests** in the starter file. You get 3 errors for `api`, 2 for `worker` and `other=1`. The total includes all six errors even though `--limit 2` displays only the two busiest services.

```powershell
.\spanpaw.exe query examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' `
  --count-by service --limit 2 `
  --compact
```

For 12,000 requests with the same distribution, the raw log takes **191,000 tokens**. Local grouping returns **75** with SpanPaw, including scope and file version. A `jq reduce` filter returns the same ranking in **20**. These [nine runs](examples/workflow-v0.7.1.json) use a different copy of the file from the 31-run comparison below. Version strings can change the count slightly.

### When does it actually save tokens?

| Result requested | SpanPaw output | Other tool output |
| --- | ---: | --- |
| Enabled features from one config | 50 | `jq` **4** |
| Top two services by 5xx count in 12,000 requests | 76 | `jq reduce` **20** |
| Line number and 16 characters either side of a match in a 200,059-byte line | 82 | `rg -no` **15** |
| Both values for each of 250 consecutive changed bytes | **562** | `cmp -l` 1,889 · `fc /b` 2,514 |
| Both values for 250 changes spaced 262 bytes apart | **1,262** | `cmp -l` 1,925 · `fc /b` 2,566 |

**For single values and short snippets, `jq` and `rg` are more concise.** SpanPaw includes the version, locations and state for continuing a read or saving the source. `diff --packed --compact` separates sparse positions from the bytes on each side. In this case its output used about 34% fewer tokens than `cmp -l`. Both preserve every change.

<sub>Median full CLI stdout including the final newline, measured with o200k_base over 31 interleaved runs per command. Each answer was independently checked. See below for arguments, memory and timing. [Full records](examples/cli-tasks-v0.7.1.json)</sub>

<details>
<summary><strong>Page through results, save a bookmark and reassemble a split record</strong></summary>

## 📸 What’s left to do for the photo show?

> Show me two unfinished tasks. When I say “next”, pick up where we left off.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/gallery.mobile.svg">
  <img src="docs/assets/gallery.svg" width="100%" alt="Five tasks become two pages. Print photos and Write labels come first. Send invites comes next. Numbers show the original task positions.">
</picture>
</p>

There are five tasks in `gallery.jsonl`. Page one returns rows 2 and 4 with `state=more`. Pass `next` back as `--cursor` to pick up at row 5. The last page returns `state=done`. This script runs both requests in sequence.

```powershell
$file = 'examples/gallery.jsonl'
$pick = @(
  'query', $file, '--limit', '2'
  '--where', 'done = false'
  '--select', 'en'
  '--max-bytes', '512'
  '--max-tokens', '160'
)
$p = .\spanpaw.exe @pick |
  ConvertFrom-Json
$p.items.value.en

if ($p.state -eq 'more') {
  $p = .\spanpaw.exe @pick `
    --cursor $p.next |
    ConvertFrom-Json
  $p.items.value.en
}
```

Item views default to 50 items and 8,192 bytes per page. Here each page holds up to two items. The full JSON response, including its final newline, must fit **both 512 bytes and 160 tokens**. SpanPaw counts with `o200k_base`. Other tokenizers can differ, and the MCP envelope adds overhead.

**Pick up later.** `--save-next` creates a local bookmark only when there’s another page. It stores the resource path, conditions, limits and cursor. Filter terms can be sensitive. Open only trusted bookmarks and reuse the original read root.

```powershell
.\spanpaw.exe query examples/gallery.jsonl `
  --where 'done === false' --select en `
  --limit 2 --compact --save-next gallery.spanpaw
.\spanpaw.exe next gallery.spanpaw
```

### How should I size a reply?

Batched `inspect`, `read` and `search` take 1–64 paths and share a default 32 KiB cap. Item views default to 8 KiB with a separate item limit. `--full` defaults to 32 KiB and `--view image` to 4 MiB. Every extra page adds cursor and status data, so small pages can cost more tokens overall. Use `--select` for a few fields, `read --full` for the complete source in context or `write --from` for a local copy. Set `--max-tokens` to match a known per-reply limit.

### What if a single record is too big?

Read the failed build again, this time with the entire log. The CSV record is 380 bytes. As a JSON item with field names, escapes and coordinates it takes 471 bytes. The response also needs room for metadata.

```powershell
.\spanpaw.exe read examples/jobs.csv `
  --rows 2 --offsets `
  --max-bytes 512
```

Follow `next` as above. Decode each `fragment.data_b64` and append the bytes at `fragment.offset`. When `last` is true, decode the assembled bytes as UTF-8 and parse the JSON. We checked that it matches the item returned in one large response.

`--compact` drops repeated operation, path and view fields. Join its text fragments from `fragment.text` in order and parse the resulting JSON once. `fragment.offset` counts UTF-8 bytes. For an exact copy, `fragment.at` still points to the original bytes `[46, 426)` in the CSV. You can also copy straight from a row number.

```powershell
.\spanpaw.exe write job.csv --from examples/jobs.csv `
  --rows 2 --include-header
```

</details>

## Is the answer complete and still current?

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

v0.7.1 supports guarded appends, replacements and edits. It can also edit Office and PDF text, XLSX cells, still images, individual ZIP members and gzip content. MCP does not accept standard streams (`-`). Remote URLs are unsupported. Structured input is capped at 32 MiB per PDF, Office file, image, JSON document or archive. Individual Office XML parts allow 32 MiB, with 64 MiB of XML per XLSX/PPTX request. ZIP allows 32,768 entries and 32 MiB per expanded member. A line, record, page, paragraph or cell can carry up to 8 MiB. Use `read --full` for long sources.

<details>
<summary><strong>Find the latest error with one line of context on each side</strong></summary>

Start with the latest error. `--reverse` starts from the end of a file and `--first` selects the latest match. `--snippet 20` returns the first match on the line with up to 20 Unicode characters on each side.

```powershell
.\spanpaw.exe search examples/build.log `
  --contains ERROR --reverse --first `
  --context 1 --snippet 20 `
  --compact
```

Here `from_end=3` means the third line from the end. `hit` identifies `ERROR` at `[74, 79)` and `at` covers the line at `[74, 140)`. `truncated=true` describes the shortened text. `first=true` describes the search scope. With `--context 1` the reply also includes the warning before the error and the diagnostic filename after it. `context.start:end` covers all three lines at `[44, 168)` in chronological order.

</details>

<details>
<summary><strong>Changed sources, version checks and stale cursors</strong></summary>

## 🧾 What if the file changes between calls?

In the bundled report `rg_last_buffered` is row 6, at `[3394, 4083)`. Saving this record by name took **138–144 tokens** of output over nine runs. The copy matched byte for byte, including all 60 measurements.

```powershell
.\spanpaw.exe write case.jsonl `
  --from examples/tool-comparison-v0.1.3.jsonl `
  --where 'case = rg_last_buffered' `
  --report-fields case,tool_median_ms,tool_p95_ms
```

Use `--if-source-version` if you reviewed a specific version. We inserted a record at the top of a temporary copy. The old cursor returned `STALE_CURSOR`. The old version returned `VERSION_CONFLICT` without creating a file. Querying by name again, both `jq` and SpanPaw found **row 7**.

**When do other tools fit?** Use `jq` for a known JSON field, `rg` for recursive code search and DuckDB for joins. Try SpanPaw when you need a response limit, scan coverage or an exact local copy alongside a small answer.

</details>

## What else can an agent do?

Open any example in place. The commands use the bundled samples. Write commands create local files.

<details>
<summary><strong>Tables and notebooks · inspect fields, keep row one, skip outputs and combine filters</strong></summary>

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

### Discover names and types

`inspect --fields` checks 32 JSONL rows by default. Set `--sample-rows` from 1 to 1,000. Check `coverage=sample` for a partial survey. Key names may be sensitive. If `truncated=true`, check `truncation_reasons`. A `budget` limit concerns the response size. An `array_limit` means only the first three elements of each array were inspected. You can still query a known path directly.

```powershell
.\spanpaw.exe inspect examples/traffic.jsonl --fields
.\spanpaw.exe query examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' --count
```

Use `--count` for a total or `--locations` for positions without values. `--count-by` ranks scalar values, breaking ties by first appearance. `missing` counts matched records without the field. `other` counts records in undisplayed groups. Limits are 4,096 distinct values and 1,024 JSON bytes per value. If `exact=false`, counts are lower bounds and the ranking may change.

Use `inspect` for type, size, encoding and available views. Then `sample` the first two records. Here `traces.jsonl` is a 153-byte UTF-8 file. The first two job IDs are `001` and `002`.

```powershell
.\spanpaw.exe inspect `
  examples/traces.jsonl
.\spanpaw.exe sample `
  examples/traces.jsonl `
  --limit 2
```

Choose a position for `read` to address a different part of the resource. Override format detection with `--as`.

| What you need | How to address it |
| --- | --- |
| Files in a directory | `entries` sorts direct children by name. `--limit 3` gets the first three. |
| First eight bytes | `--bytes 0:8` starts at zero and excludes the end. |
| One line on each side of an error | `--lines 3-5` includes both ends. Line numbers start at one. |
| Second record | `--rows 2` skips the CSV or TSV header by default and honors quoted newlines. |
| A JSON key with a slash | `--path /paths/reports~1daily` reads `reports/daily` and returns `artifacts`. |

### Which service meets both conditions?

> In the `ap` region, give me the name and P95 latency of each service at or above 200 ms.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/filters.mobile.svg">
  <img src="docs/assets/filters.svg" width="100%" alt="Ingest takes 250 ms but is in eu. Preview is in ap but takes only 92 ms. Row 3, index, compact, matches both conditions at 380 ms.">
</picture>
</p>

```powershell
.\spanpaw.exe query `
  examples/metrics.csv `
  --where 'region = ap' `
  --where 'p95_ms >= 200' `
  --select name,p95_ms --offsets
```

The comma in `index, compact` is part of the name. Both `--where` conditions must match. `>=` compares decimal values, while `=` compares text and keeps `001` distinct from `1`. Use `--select` to pick the fields to return.

**Is that dot part of the key?** `http.status` is a literal key. With `--pointers`, `/http/status` selects the nested field. JSON comparisons `===` and `!==` preserve types. For instance, `ok === false` matches only the boolean. A complete, nonempty initial scan with no such filter field returns `FIELD_NOT_FOUND`. An existing field with no qualifying values gives an empty result.

```powershell
.\spanpaw.exe query examples/traces.jsonl `
  --where 'ok === false' --select id,service
.\spanpaw.exe write errors.jsonl `
  --from examples/traffic.jsonl --pointers `
  --where '/http/status >= 500' --expect-matches 6
```

The second command saves all six raw records in source order, skipping successful requests in between. Use `--all-matches` if you expect at least one. Use `--contains` to copy matching physical lines or `--include-header` to keep a CSV or TSV header.

</details>

<details>
<summary><strong>Configuration and diffs · compare lines, query JSON pointers and copy raw objects</strong></summary>

## 🧩 What changed in this deployment?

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

With `examples` as the authorized root, send `{"resource":"brand/spanpaw-cover.png","max_edge":480}` to MCP `io_read`. A vision client receives a **480 × 160** image. The **2172 × 724** source went from **1,987,922** to **116,455** bytes here, about **94%** smaller. These are binary image sizes before transport. Vision tokens and billing depend on the client and model.

`--max-edge` accepts 1–8192 pixels. Previews apply orientation, strip metadata and may shrink further to fit. Check the actual dimensions. `--view image` keeps the original including potentially sensitive metadata. CLI image replies carry Base64. Avoid pasting that string into a language model.

```powershell
.\spanpaw.exe inspect examples/brand/spanpaw-cover.png
.\spanpaw.exe read examples/brand/spanpaw-cover.png --max-edge 480 |
  ConvertFrom-Json | Select-Object width,height,image_bytes
```

Try `spanpaw read examples/scanned-tickets.pdf --ocr --pages 1-2` for scanned PDFs and `spanpaw read receipt.jpg --ocr` for images. Windows defaults to the installed system OCR engine. Set `SPANPAW_OCR_LANG` to an installed language such as `zh-Hans-CN`. For other platforms or to use Tesseract, set `SPANPAW_TESSERACT` to a trusted absolute local executable path. Also set `SPANPAW_PDFTOPPM` for PDFs. External engines and language packs are separate installs. Follow cursors after at most eight pages per call. Check important names, numbers and low-quality scans against the original. [Current preview results](examples/previews-v0.7.1.json) · [Archived OCR sample from v0.6.0](examples/vision-v0.6.0.json)

</details>

<details>
<summary><strong>Directories and binary data · locate the cover, copy it and check its header</strong></summary>

## 📂 Try it with the cover image

> Make a copy of the PNG at the top of this page. Tell me whether it worked. Keep the image data out of chat.

<p align="center">
<picture>
  <source media="(max-width: 620px)" srcset="docs/assets/copy.mobile.svg">
  <img src="docs/assets/copy.svg" width="100%" alt="The first directory page shows spanpaw-cover.png, spanpaw-kit.svg and spanpaw-match.svg. The copy receipt confirms 1,987,922 bytes written to cover-copy.png.">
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

**The receipt** includes `committed: true` and `bytes_written: 1987922`. For an independent check, compare the two SHA-256 hashes in the same session. You should see `True`.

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

</details>

<details>
<summary><strong>Streams · return the first hit before EOF and separate payloads from receipts</strong></summary>

## 🧵 Get the first failure while the producer is still running

Pipe JSONL into `query -`. With `--first`, a complete, newline-terminated match can come back while the producer still has the pipe open. We checked this by sending just the first two records and keeping the input open.

```powershell
@'
{"id":"001","ok":true}
{"id":"002","ok":false}
{"id":"003","ok":true}
'@ | .\spanpaw.exe query - `
  --as jsonl --select id `
  --where 'ok = false' --first
```

The second record matched. The ID `002` keeps its leading zeros.

```json
{
  "at": {"row": 2},
  "value": {"id": "002"}
}
```

This match has `first: true` and `state=done`. There may be more matches. Use `--limit 1` on a file if you want to page through matches. To check for exactly one, run the full query and verify the result count. Save standard input to a file for repeat reads.

**Does an unselected field get checked?** In a second test we put a bad array `[1,]` in an unselected field of row 2. The full query reported `INVALID_DATA` at row 2 even though that row failed the filter. A first-only search can stop before reaching later errors.

### Separate the payload from the receipt

`write -` sends the original bytes to standard output. Add `--receipt` to send a JSON receipt to standard error. Here the next program receives the 66 bytes of line 4, including its original newline.

```powershell
.\spanpaw.exe write - `
  --from examples/build.log `
  --lines 4-4
```

</details>

## Connect via MCP

**Choose a folder the agent may read.** The desktop bundle opens it read-only. Each of these commands checks paths and prints a configuration. Merge the generated `spanpaw` entry into the matching client, keeping other services in place. Regenerate the entry if you move the executable or folder.

```powershell
.\spanpaw.exe mcp --root examples --print-config --client codex
.\spanpaw.exe mcp --root examples --print-config --client vscode
.\spanpaw.exe mcp --root examples --print-config --client claude
```

[Codex TOML](https://developers.openai.com/codex/config-reference) uses `mcp_servers`, [VS Code](https://code.visualstudio.com/docs/agents/reference/mcp-configuration) uses `servers` and [Claude](https://code.claude.com/docs/en/mcp) uses `mcpServers`. Omitting `--client` prints `mcpServers`. We loaded the configuration in an isolated Codex environment and checked the JSON structure of the two other formats. Two Python MCP clients exercised direct discovery and the initialize handshake.

**Expose only what the task needs.** The default server offers five read-only tools. Add `--tools inspect,query` to `mcp` to offer field discovery and queries. On the public build with `--tools query`, the measured `tools/list` response fell from **2,453** to **601** tokens. The server rejects calls to unlisted tools.

| CLI command and purpose | MCP tool |
| --- | --- |
| `inspect` for type, size and version | `io_inspect` |
| `read` for full files, documents, images, listings or ranges, `sample` for previews | `io_read` |
| `search` for literal text | `io_search` |
| `query` to filter or count XLSX, CSV, TSV, JSONL or JSON object arrays | `io_query` |
| `diff` to compare lines or bytes | `io_diff` |
| `write` to create files, copy data or make directories | `io_write` (opt-in) |

**Start with a read-only trial.** After choosing the sample directory, give the agent this task.

> Use only traffic.jsonl.gz. Count 5xx responses by service. Give me the total and the top two services. Leave out the raw log.

Expect six failures, with three for api, two for worker and one in other. The client may send tool responses to a model. Limit the folder to the task and leave unrelated content out.

**Help agents discover the tools.** The portable ZIP contains the [query-local-files skill](skills/query-local-files/SKILL.md) and a project copy in `.agents/skills/`. Open the trusted folder in Codex, then configure MCP or supply a trusted `spanpaw` CLI.

For a manual install or upgrade, copy the **entire** `skills/query-local-files/` directory into the project's `.agents/skills/`. Keep `agents/` and `references/`. Replacing the binary alone leaves a manually installed skill unchanged. The skill loads [reading and evidence](skills/query-local-files/references/reading.md) and [writing and recovery](skills/query-local-files/references/writing.md) on demand. It grants no write permission.

An isolated Codex CLI 0.177.4 session found the skill and handled explicit calls to all five read-only tools. To repeat this test with Python 3.11+ and Codex CLI installed, run `python -B tools/check_codex.py . --exercise` inside the extracted kit. This checks discovery and execution. It does not measure how often a model chooses SpanPaw.

**Test edits in the v0.7.1 portable kit.** This check also covers Word, Excel, slides, PDF, images and compressed data. Run `python -B tools/check_codex.py . --exercise-edits` in the extracted kit. The local Codex CLI copies a log, previews and edits record 21, verifies refusal of an out-of-scope target, a changed plan and a stale version, then restores all 1,286 bytes. The grant covers a disposable output directory. This uses isolated client settings and sends no model turn.

For inspection and editing alone, add `--tools inspect,edit` to `--write-root out --allow-edit`. The complete MCP `tools/list` reply measured 1,218 tokens with that selection and 4,080 with all seven tools. This measures discovery only, using `o200k_base`, protocol `2026-07-28` and request ID `1`. It excludes file contents.

<details>
<summary><strong>Example tool call and the cost of structuredContent</strong></summary>

### What does the agent actually send?

Here are the `tools/call` parameters for the first trace that took at least 200 ms. The field, comparison and numeric threshold are separate JSON values.

```json
{
  "name": "io_query",
  "arguments": {
    "resource": "traces.jsonl",
    "where": [{
      "field": "ms",
      "op": ">=",
      "value": 200
    }],
    "select": ["id", "service"],
    "first": true,
    "offsets": true,
    "max_bytes": 512
  }
}
```

The result identifies `index`, ID `002`, at row 2 and bytes `[51, 102)`. Read `structuredContent` directly. A text block carries the same JSON for clients that need it. Count the MCP wrapper and duplicate text separately when planning context.

Clients that consume `structuredContent` on its own can opt into `--structured-only`. This omits the text copy. Image blocks remain in `content`. By default the server includes [compatibility text](https://modelcontextprotocol.io/specification/2025-11-25/server/tools). For the two-field `jobs.csv` query, median full MCP response size was **195 tokens** over [nine runs](examples/workflow-v0.7.1.json), or **106** in structured-only mode. `--max-tokens` limits the inner JSON. What reaches the model depends on the client.

</details>

<details>
<summary><strong>Grant create-only access under out and test interruptions and retries</strong></summary>

### Allow writes only inside `out`

Run this once in the folder containing `examples`. Skip it if `examples/out` already exists.

```powershell
.\spanpaw.exe write examples/out `
  --kind directory
```

Regenerate the configuration from the same folder, update the `spanpaw` entry and restart the server. All paths are relative to `examples`. New files and directories are allowed only inside `out` and its subdirectories.

```powershell
.\spanpaw.exe mcp --root examples --write-root out --print-config
```

> Find the one failed job in `jobs.csv`. Tell me its name and error code. Save the complete record as `out/failed.txt`. Stop if the count is wrong.

```json
{
  "name": "io_write",
  "arguments": {
    "resource": "out/failed.txt",
    "from": "jobs.csv",
    "where": ["status = failed"],
    "report_fields": ["job", "code"]
  }
}
```

`report_fields` limits the fields shown in the receipt. The new file gets every source field, so check that the destination may receive the whole record.

Start with an empty `out` directory. The first save succeeds. Repeat the same request and you’ll get `EXISTS`. Change the destination to `blocked.txt` at the root and you’ll get `ACCESS_DENIED`.

### What happens if a transfer breaks?

Write from a source with `--from`, create a short note with `--text`, or supply binary content with `--base64`. For a new local file, SpanPaw stages the data in the destination directory, validates it, then creates the final name only if it’s free.

The default cap for writes from standard input is 64 MiB. We sent **3 bytes with `--expect-bytes 16`** and got `INVALID_DATA`. We sent **6 bytes with `--max-input-bytes 2`** and got `INPUT_LIMIT`. Both replies said `committed: false`. Neither test left a file in the destination directory.

</details>

<details>
<summary><strong>Build, test and reproduce the measurements</strong></summary>

## 🛠️ Verify the build

With the Rust toolchain installed, run these checks from the repository root.

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets `
  --locked -- -D warnings
cargo test --release --locked
```

Reproduce the mixed-file example and Office timings with the commands below. Omit `--tokens --jq jq` from the first command to use just the Python 3.10+ standard library. The second needs python-docx, pypdf, Pillow, reportlab, openpyxl and Poppler's pdftotext. Omit `--windows` outside Windows.

```powershell
python -B tools/check_multiformat.py .\spanpaw.exe --tokens --jq jq
python -B tools/compare_documents.py .\spanpaw.exe --office --windows `
  --pdftotext pdftotext --rounds 31 --temp-dir $env:TEMP
```

To reproduce the output counts, positions, copies and MCP measurements, use Python 3.10+, tiktoken, ripgrep and jq. This runs on temporary copies and keeps two large fixtures in a new `demo-inputs` directory. Omit `--fixtures demo-inputs` to run the checks without keeping those files.

```powershell
python -B tools/check_agent_workflows.py .\spanpaw.exe `
  --rg rg --jq jq --tokens --rounds 9 `
  --fixtures demo-inputs --temp-dir $env:TEMP

python -B tools/check_record_io.py .\spanpaw.exe `
  --dialects --rounds 3 --temp-dir $env:TEMP
```

Omit `--rg rg --jq jq --tokens` to run the functional checks using only Python’s standard library. The second command independently parses 216 cases to verify headers, separators, encodings, pagination, reverse positions and exact copies. `tools/check_workflow.py` checks stale cursors and versions after a record is inserted.

Run both commands to reproduce the comparison. You can pass paths to the executables. Keep just `--rounds 1` and `--temp-dir` after the SpanPaw executable in the first command to verify three tasks using only the Python 3.10+ standard library. The full run also needs tiktoken, jq, ripgrep, the DuckDB 2.x CLI and GNU cmp. Omit `--fc` outside Windows.

```powershell
python -B tools/compare_tasks.py .\spanpaw.exe `
  --rg rg --jq jq --duckdb duckdb --cmp cmp --fc fc.exe `
  --tokens --rounds 31 --temp-dir $env:TEMP

python -B tools/compare_tasks.py .\spanpaw.exe `
  --scattered --cmp cmp --fc fc.exe `
  --tokens --rounds 31 --temp-dir $env:TEMP
```

</details>

## Agent integration and feedback

The [agent quick reference](llms.txt) and [installable skill](skills/query-local-files/SKILL.md) ship with the kit. Remove private data before [reporting a problem](SECURITY.md).

## License

Starting with 0.3.1, SpanPaw source code and original documentation use the source-available [MIT + NO CLAUDE license (MITNC-1.0)](LICENSE). Section 2 excludes Anthropic and the other parties it defines. Other users may use the project commercially, modify it and redistribute it under the license. Keep the copyright and permission notices and carry forward the Section 2 restrictions.

Independent users can choose their own tools and services for their own non-Anthropic purposes. This grants Anthropic no rights to retain the work, train on it, evaluate it or otherwise use it. See [LICENSE](LICENSE) for the full terms.

Third-party components and artwork retain their own terms. The code license grants no rights to the characters on the cover. Distribution archives include dependency notices in `notices`.
