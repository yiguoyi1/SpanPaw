# SpanPaw user guide

[简体中文](guide.zh-CN.md) · [Project home](../README.en.md) · [Tool comparisons](tool-comparison.md)

Use the same selectors for local files, directories and standard streams. The CLI runs a command at a time. MCP keeps a process available across calls. Core I/O runs without a model key, web service or Python.

## Start with your task

If you know the file and position, give the selector directly. Use `inspect` when the fields or supported operations are uncertain. The [first run](#first-run) starts with a six-line log.

| Starting point | First move |
| --- | --- |
| A path, page, cell or group of files | [Read by position](#positions). For original bytes or extracted text, see [whole files](#whole). |
| An error or a codebase | [Search a directory](#tree). Keep file versions for [editing selected lines](#matched-lines). |
| An archive, workbook, config or table | [Select a member or sheet](#documents), then [filter, group](#fields) or [copy original records](#copy-records). |
| An oversized reply or a growing file | Follow `next` for [ordinary pages](#paging). Use `checkpoint` to [poll an append-only log](#log-polling). |
| A change to review or undo | [Preview and restore](#guarded-edits) · [Document and image edits](#document-edits) · [Group approval](pipeline.md#group-review) · [Lost replies](recovery.md) |
| An AI client | [Minimal grants](#mcp) · [Worked tasks](agent-use.md) · [States and errors](#states) · [Option reference](#option-reference) |

[Worked recipes](recipes.md) cover headerless CSV, notebooks, scanned PDFs, encoding problems, partial results and binary checks.

<details>
<summary>Which features are available in an older build?</summary>

| Check `spanpaw --version` first | Available entry points |
| --- | --- |
| [v0.7.1 previous preview](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.7.1) | CLI, read-only MCP, opt-in writes and edits. The agent brief has 15 templates |
| [v0.8.0](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.8.0) | Adds [pipelines and byte checks](pipeline.md) and optional concurrent reads |
| [v0.9.0 preview](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.0) | Adds packed reads and queries, literal replacement pairs, MCP preview reuse and verified edits. The agent brief has 16 templates |
| [v0.9.5](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.5) | [Poll a growing log or append directly](#log-polling), stage same-width edits with copy-on-write when supported and [share a scan across counts](pipeline.md#shared-counts). The agent brief has 18 templates |
| [v0.9.6](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.6) | Discover operations with `inspect --capabilities`, [check counts across formats](pipeline.md#document-counts), verify edits and preserve the layout of headerless copies |
| [v0.9.7](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.7) | [Check a citation before writing](pipeline.md#check-citation), [recover a lost response](recovery.md) and look up a previous operation with `status` or `io_status` |
| [v0.9.8](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.8) | Locate code with `search --glob`, scope substitutions to original lines and [review edits across files](pipeline.md#group-review) with automatic readback |
| [v0.9.9](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.9) | Read a document inside a ZIP by position. Reopen an exact record export using its receipt. Use `help --agent query --where` for the filter syntax. |
| [v0.10.0](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.10.0) | Pipelines check record formats before writing. If a response is too small, look up the original error and commit status in the [receipt](recovery.md). |

</details>

## First session with an agent

Use PowerShell at the kit root. The first two commands look up syntax. For client setup, use just the last command. Its output includes local paths.

```powershell
.\spanpaw.exe help --agent
.\spanpaw.exe help read
.\spanpaw.exe mcp --root examples --print-config --client codex
```

CLI paths start in the current directory unless you specify `--root DIR`. MCP paths start at the granted folder. In this example, `examples/traffic.xlsx` becomes `traffic.xlsx` in MCP. Restart after changing the configuration. Read [editing and recovery](#guarded-edits) before granting write access.

Check `state`. For ordinary pages with `more`, pass `next` as `--cursor` with the same selection. For a log poll, use `checkpoint` even on `more`. Before reporting no matches check the chosen scope, omissions and `exact`. A partial scan only covers the examined input. See [worked examples](agent-use.md).

**Which version goes where?** A directory search returns a top-level `version` for its candidate set. Use a hit’s own `version` for that file. Guard copied ranges with `--if-source-version` and the destination being replaced with `--if-version`. To bind an approval to its preview, keep the original arguments and pass `--if-plan`.

Jump to the [command and option reference](#option-reference) to look up an option.

<a id="first-run"></a>

## First run

Open PowerShell in the directory containing `spanpaw.exe` and `examples`. Paths below are relative to that directory.

In a Windows checkout, build with `cargo build --release --locked` and substitute `.\target\release\spanpaw.exe` for `.\spanpaw.exe` in the examples. For macOS or Linux the default release binary is `./target/release/spanpaw`. The command `spanpaw` on its own assumes a trusted installation on `PATH`.

```powershell
.\spanpaw.exe --version
.\spanpaw.exe inspect examples/build.log
.\spanpaw.exe search examples/build.log --contains 'error[E0308]'
.\spanpaw.exe read examples/build.log --lines 3-5 --max-bytes 512
```

<p align="center">
<picture>
  <source media="(max-width: 760px)" srcset="../examples/brand/spanpaw-mobile.svg">
  <img src="../examples/brand/spanpaw-match.svg" width="100%" alt="The first ERROR is on line 4 of the sample log, at bytes [74, 140), a total of 66 bytes.">
</picture>
</p>

The match has `at.line` equal to 4. Look at `value` on the nearby lines for context. To hand those lines to another tool, copy them directly from the source and preserve their line endings.

The next commands create a directory and files. Stop here for a read-only trial.

```powershell
$src = .\spanpaw.exe inspect examples/build.log | ConvertFrom-Json
.\spanpaw.exe write incident --kind directory
.\spanpaw.exe write incident/context.log --from examples/build.log --lines 3-5 --if-source-version $src.version
.\spanpaw.exe write incident/diagnostic.bin --from examples/diagnostic.bin --expect-bytes 20
```

Each create operation commits separately. Use a fresh destination to repeat the example. An existing destination returns `EXISTS`. If the observed log version changes before the context copy, the version guard stops the operation.

<a id="positions"></a>

## Select a resource and position

Choose a root with `--root DIR`. Give the resolved local path without `..` components. The CLI also accepts absolute paths inside the root. A lone `-` means a standard stream. Use `./-` for a file named with a single hyphen. `inspect -` does not consume input.

**Choosing the first call.** Read a known position directly. Get one JSON value with `read examples/settings.json --path /targets/0/name` for `desktop`. Count rows in the same array with `query examples/settings.json --array /targets --count` for `2`. In MCP, `resource` names the file. Both `path` and `array` point inside it. Use `inspect --fields` for unknown columns.

<details>
<summary>Short forms and retries in v0.10.0</summary>

- `search examples/build.log -e ERROR --first` returns line 4. Positional arguments name input paths. Use `-e` or `--contains` for the literal text, even if it matches a file name. Directory searches also need `--glob`. Attach option-like text with `=`. For example, `--contains=--line=4` finds the literal `--line=4` in the input. A separate `--line=4` selects line 4.
- On read-only commands, supported selectors `--lines`, `--rows`, `--pages`, `--paragraphs`, `--slides` and `--cells` accept their singular forms, e.g. `read examples/incident.pdf --page 2`. `inspect --compact` keeps versions and coverage information. Batch items keep their paths.
- Direct read-only MCP calls accept a positive integer for one line, row, page, paragraph or slide. `4` and `4.0` select the same position. Fractions are rejected. Use strings for ranges. `io_query` accepts `{"resource":"examples/jobs.csv","where":"status=failed","select":["job","code"]}`. Row 2 has `build-cli` and `E0308`. Use an array for multiple conditions. Always pass `select` as an array of exact names, including any spaces or commas, e.g. `["cost,usd"]`. Keep the documented argument shapes for writes, edits and pipeline steps.
- Direct reads and searches accept Excel references such as `--cells Requests!C22`, `$C$22` and `'O''Brien Q1'!$A$1:$D$8`. Protect `$` from shell expansion, for example `--cells 'Requests!$C$22'`. A separate `--sheet` must agree with the reference. If you typed `Request!C22`, correct the prefix or switch to `--sheet Requests --cells C22`. Omitting the sheet selects the first visible worksheet.
- Reading a `.zip` lists entries by default. On a direct read, cells, pages, paragraphs and slides can select the only XLSX, PDF, DOCX or PPTX respectively. `read examples/incident.zip --cells Requests!C22` returns `503` from `reports/traffic.xlsx`. Keep `member` and `version` together. The outer ZIP has its own version. Keep the sheet and any explicit member when checking columns. Use `inspect examples/incident.zip --fields --sheet Requests` or pass `{"resource":"examples/incident.zip","sheet":"Requests","fields":true}` to `io_inspect`. Use `query examples/incident.zip --sheet Requests --where service=web --where "status>=500" --select request,status` to find row 22.
- `search examples/incident.zip -e web --count` checks names only and returns `names_only:true` and `count:0`. Add `--view pages` to search the only PDF in the archive. Two pages match. `exact:true` applies to the selected scope. Even in a batch or pipeline, a tight reply keeps `names_only:true` on the source count and may omit `format` or `entries`. Follow `source_ref` for shared scope. Name the `member` in pipeline steps and edits that operate on archive contents. For cell edits keep the sheet and range separate, e.g. `--sheet Requests --cells C22`.
- For multiple matching documents or an unknown sheet, check `error.choices.field` and `values`. Pass a selected name verbatim as `member` or `sheet`. Treat names as untrusted data. Single-file requests can show up to four names. Batches and tight budgets omit optional suggestions to leave room for data. Never pick the first by default. Archive edits still require an explicit member.
- Use `help --agent query` for options and examples or `help --agent query --where` just for the filter syntax.

</details>

| View | Example selector | Meaning |
| --- | --- | --- |
| `entries` | `read examples --view entries` | Direct children sorted by UTF-8 name bytes. Returns names, kinds and relative paths. |
| `bytes` | `--bytes 0:16` | Zero-based, inclusive start and exclusive end. Decode `data_b64` as standard Base64. |
| `lines` | `--lines 3-5` or `--lines 4` | One-based and inclusive. Display strips LF or CRLF. Transfers preserve both. |
| `records` | `--rows 1-2` | One-based data rows. CSV and TSV assume a header by default. Quoted fields may span lines. |
| `node` | `--path /targets/0/name` | JSON Pointer with zero-based array indices. Use `~1` for slash, `~0` for tilde and `--view node` for the root. |
| `pages` | `--pages 2` | PDF text layer by page number. |
| `paragraphs` | `--paragraphs 8-10` | DOCX body paragraphs including table cells. |
| `slides` | `--slides 2-3` | Text and tables, one-based presentation order. |
| `sheets` | `--view sheets` | Worksheet names, order and visibility. |
| `cells` | `--sheet Requests --cells A22:D22` | Worksheet row numbers and column letters. |
| `entries` | `read examples/incident.zip` | Member names, compressed and expanded sizes, readability. |
| `image` | `--view image` | Original image for `read` only. |

Read ranges intersect the available data. A transfer range must be nonempty and fully present. Choose one coordinate system per operation. All files support `--view bytes`. Detection normally uses the name and up to 64 KiB of input. For a JPEG with long metadata, `inspect` may read up to 1 MiB of the header. UTF-8 text defaults to lines. CSV, TSV, JSONL and NDJSON default to records. Plain JSON defaults to lines until a pointer or node is requested. Override with `--as text|binary|json|jsonl|csv|tsv`. Stdin defaults to bytes.

Text views recognize UTF-8 and marked UTF-16LE or UTF-16BE. Inspect a file to see the encoding. For unmarked UTF-16 use `--encoding utf-16le` or `--encoding utf-16be`. An explicit encoding that contradicts the byte order mark is rejected. The text view omits a leading BOM. The bytes view, the scan limit and transfer coordinates always use original bytes. A line transfer records `source.lines` and `source.encoding`. Pass that encoding when reopening a middle slice without the original BOM. See the [real report workflow](agent-use.md). For legacy sources pass `--encoding gbk`, `--encoding gb18030` or `--encoding windows-1252` explicitly. Local code pages are never guessed. Switch to bytes when lossless decoding is unavailable.

**When the first bytes are text.** In GBK, `锘考` starts with `EF BB BF`, the same bytes as a UTF-8 BOM. If a plain text write, edit or line export reports `bom_as_data:true`, use `spanpaw read output.txt --full --as text --bom-as-data --encoding gbk` for that GBK output. Use the actual `encoding` or `source.encoding` from the receipt (UTF-8 if absent). Keep these options on every page. For a regular file, compare the returned `version` with the receipt before relying on the text. Use `--member` for the expanded contents of an archive. Without a receipt or known source, check the raw bytes. The option applies to reading and does not change how a later `edit` interprets the file.

```powershell
.\spanpaw.exe read examples/settings.json --path /paths/reports~1daily
.\spanpaw.exe sample examples/traces.jsonl --limit 2
.\spanpaw.exe query examples/metrics.csv --where 'p95_ms >= 200' --where 'region = ap' --select name,p95_ms
.\spanpaw.exe search examples/metrics.csv --view records --contains 'index, compact'
.\spanpaw.exe diff examples/old.conf examples/new.conf --view lines
```

- `sample` previews the first items in order. For plain text, `search` matches a case-sensitive literal per line by default. Record search checks decoded field values.
- `query` accepts XLSX, CSV, TSV, JSONL objects and regular JSON arrays of objects. All `--where` conditions must pass before `--select` picks the output fields. When present, CSV and TSV column names must be unique and nonempty. Each JSONL record must be valid JSON.
- String conditions trim whitespace around the field and value. `--where 'tag= ok '` matches `ok`. To match a space on each side, use `"where":[{"field":"tag","op":"=","value":" ok "}]` in MCP or a Pipeline `query`. Shell quotes only group the argument.
- `diff` compares matching positions, using bytes by default. An inserted line can shift every later match. The lines view treats LF and CRLF as equivalent. Byte differences use `left_b64` and `right_b64`. Comparing one byte present on both sides costs two scan bytes. All fragments of a run keep the same range. A smaller scan allowance can return `partial` if it cannot reread the run. Restart an in-progress byte diff fragment from 0.3.0 because its cursor lacks the run length.
- For standalone `diff` or `io_diff`, start with the first page. The selected range matches in this view only when every `items` array is empty and the final `state` is `done`. A `partial` scan is inconclusive. A pipeline `diff` step reports `equal` directly.
- Use `diff a.bin b.bin --packed --compact` for scattered byte changes. Decode the two Base64 strings and pair their bytes by index with the absolute zero-based positions in `at.offsets`. For example, `[0,2,4]` names exactly three changed bytes. Contiguous changes and a missing side at EOF still use half-open `at.start` and `at.end`. Reassemble fragments first. Keep `--packed` when resuming.

### Keep line numbers without repeating them · v0.9.0

```powershell
.\spanpaw.exe read examples/build.log --lines 2-4 --packed --compact
.\spanpaw.exe search examples/build.log --contains ERROR --offsets --packed --compact
.\spanpaw.exe query examples/traffic.jsonl --pointers --select request,/http/status,service --packed --compact
```

- For forward lines without offsets, `first_line` is 2 here. Add the zero-based item index. The compiler error in `items[2]` is on line 4. Empty lines count. A finished empty page has `first_line:null`.
- Otherwise read `columns`. A search may skip lines. Reverse lines use `from_end` and offsets. For this query the first item `[1,[0,503,"api"]]` is row 1. The inner values follow `value_fields`. Missing fields leave a keyed object, so an absent value stays distinct from JSON `null`.
- Keep `packed` and `compact` unchanged when resuming. Reassemble a fragmented JSON string or array before interpreting it. If a later page returns `BUDGET_TOO_SMALL`, keep the fragments. If allowed, increase the budget and retry with the same cursor and selection. Start over if you change the selected fields. For totals use `--count`. Skip packing for one short result, snippets, context, whole files and document positions. Byte diff has its own `--packed` layout.

For a search, `columns` is `["line","start","end","value"]` here. The first three values are `[4,74,140]`. The range `[74,140)` covers line 4 including its terminator. `value` holds the text without that terminator. To request an excerpt or surrounding lines, drop `--packed` and use `--snippet` or `--first --context`.

<a id="whole"></a>

### Choose between the complete source and extracted text

| Task | Command | Expected result |
| --- | --- | --- |
| Keep whitespace and final newlines | `spanpaw read examples/traffic.jsonl --full --compact` | One `text` value containing all 24 requests, 1,286 source bytes |
| Read three cells in a Word table | `spanpaw read examples/incident.docx --paragraphs 8-10` | Three paragraphs containing `api`, `3` and `0, 4, 8` |
| Check page 2 of a PDF | `spanpaw read examples/incident.pdf --pages 2` | `at.page` is 2. The text links request 20 to line 21 |
| Find only the page numbers | `spanpaw search examples/incident.pdf --contains 'Request 20' --locations` | Logical positions for matching pages |
| Check image metadata | `spanpaw inspect examples/brand/spanpaw-cover.png` | `image/png`, 2172 × 724, no pixels in the reply |

**Read from start to finish.** `read --full` and `io_read` with `full:true` start at the beginning of the source and preserve blank lines, quotes, tabs and line endings. Each reply contains one `text` or `data_b64` value in place of per-line `items`. The range `[start,end)` uses original byte offsets. `size_bytes` is the original file length. Check `state` before using the result.

1. Concatenate `text` in order. An initial byte order mark is reported separately as `bom:true`. To reconstruct bytes, encode the text using `encoding` and restore the indicated BOM only once, at the very beginning. For binary data decode each `data_b64` separately before joining the bytes.
2. On `more`, pass `next` as `--cursor` and keep `--full` and the original options. Check adjacent `end` and `start` values and a consistent version. A complete local file covers byte 0 through `size_bytes` and ends with `done`. Treat `partial` as incomplete. Streams cannot resume. Save a stream in an authorized directory first if you need retries.
3. Replies default to 32 KiB. Set `--max-bytes` or `--max-tokens` as needed. This mode has no 8 MiB line limit. Omit ranges, item limits, views and record options. Force `--as text` or `--as binary` if needed. For raw bytes use `spanpaw write - --from FILE` or supply a new file name to save a local copy.

**Read pages or paragraphs.** `read`, `sample` and `search` default to `pages` for `.pdf` and `paragraphs` for `.docx`. Choose `--view pages` or `--view paragraphs` explicitly, or read a one-based inclusive range as shown above. MCP `io_search` accepts `range` for `lines`, `records` and `slides`. To inspect specific PDF pages or Word paragraphs use `io_read` with `pages` or `paragraphs`. `search --count` counts matching pages or paragraphs once each, even when there are multiple hits inside one. Logical positions have no byte offsets in the container. Omit `--offsets`. For all extractable text omit the range and follow each cursor until `done`. A `--full` read of a PDF or DOCX returns the original binary file.

- `text_only:true` describes the scope. `page_count` reports PDF pages. `no_text:true` marks a page with no extracted text. On counts and empty searches, check `pages_without_text` for gaps in coverage. Scans, font mappings and column layouts can affect the result. A search with no hits may still warrant OCR or a visual check.
- **PDF superscripts and subscripts** (v0.9.5). A raised `3` next to `m` can be read and searched as `m3/h`. A literal `³` stays `³`. Check the rendered page for units and equations. A font change across a column gap or a return to the left margin still uses the stricter line-break rule.
- Word reads the main story in `word/document.xml`, including empty paragraphs and paragraphs inside table cells in document order. Check `story:"main"` and `paragraph_count`. Headers, footers, comments, text boxes and deleted content are excluded. Rows and cells marked for deletion contribute no paragraphs or search hits. Pending insertions remain visible. No Word process or macro runs.
- Each PDF, DOCX and decompressed main XML part is limited to 32 MiB. Text is limited to 8 MiB per page or paragraph. The limits are 10,000 pages or 200,000 paragraphs. Use dedicated tools for encrypted documents, legacy `.doc` and precise layout. A single page request still parses the container. Use OS isolation for untrusted documents.

**Send the original image on request.** `inspect` reads JPEG, PNG, GIF, WebP and BMP headers for format, MIME type and stored dimensions. It skips pixel validation and EXIF rotation. Use `read FILE --view image` for authorized vision tasks. The CLI returns `data_b64` once. MCP places one image block in `content` and metadata in `structuredContent`. The client and model must support the format. Originals can include location data. This mode preserves the original bytes. The image limit is 64 megapixels. The default 4 MiB cap includes the Base64, CLI JSON and newline. Oversized images fail without sending a partial picture. An explicit token limit also measures that JSON. Vision models account for image tokens separately.

**Control vision input.** `read photo.jpg --max-edge 480` applies orientation, strips metadata and returns a still preview no larger than 480 pixels on its long edge. The range is 1–8192. Images never upscale and can shrink further to fit. Check `width`, `height` and `image_bytes` for the delivered image and `source_width`, `source_height` and `size_bytes` for the original. Preview sources are capped at 32 MiB. On failure check dimensions and reply limits before sharing anything larger.

**Recognize a scan.** Request `read photo.jpg --ocr` or `read scan.pdf --ocr --pages 2-4` explicitly. Results carry `engine`, `language` and page numbers. Each call processes up to eight pages. Keep the original range and pass back `next` to continue. OCR can miss or misread text and change reading order. An empty result cannot establish that the image has no text.

- Windows defaults to OS OCR and PDF rendering. Set `SPANPAW_OCR_LANG` to an installed language such as `zh-Hans-CN` if needed. Install missing language packs or select an available language.
- To use local Tesseract, set `SPANPAW_TESSERACT` to a trusted absolute local executable path. For PDF also set `SPANPAW_PDFTOPPM` to Poppler's pdftoppm. Match `SPANPAW_OCR_LANG` to installed data, for example `chi_sim+eng`. Set `TESSDATA_PREFIX` if required. These tools and language data are separate installs. Configure them before launching the server. MCP requests cannot select an executable.

### Read the same samples over MCP

These examples use the `--root examples` profile from the first session. Each block contains one set of `tools/call` parameters. Choose just the call you need. A client with the kit folder as its root must prefix each file path with `examples/`. Leave ZIP member names unchanged.

<details>
<summary><strong>Eight requests with expected results</strong></summary>

Locate 13 matches across five files. Check the status of each file.

```json
{
  "name": "io_search",
  "arguments": {
    "resource": [
      "incident.docx",
      "incident.pdf",
      "incident.pptx",
      "traffic.xlsx",
      "traffic.jsonl"
    ],
    "contains": "web",
    "locations": true,
    "compact": true
  }
}
```

Read the whole log. Expect 1,286 bytes and 24 records.

```json
{"name":"io_read","arguments":{"resource":"traffic.jsonl","full":true,"compact":true}}
```

Read PDF page 2 and check request 20.

```json
{"name":"io_read","arguments":{"resource":"incident.pdf","pages":"2"}}
```

Read three paragraphs from a Word table. Expect `api`, `3` and `0, 4, 8`.

```json
{"name":"io_read","arguments":{"resource":"incident.docx","paragraphs":"8-10"}}
```

Read slide 3 to verify the source log line.

```json
{"name":"io_read","arguments":{"resource":"incident.pptx","slides":"3"}}
```

Check row 22 inside a ZIP. The `member` path starts inside the archive.

```json
{"name":"io_read","arguments":{"resource":"incident.zip","member":"reports/traffic.xlsx","cells":"A22:D22"}}
```

Start with a preview when you need pixels. Look for a 480 × 160 image block.

```json
{"name":"io_read","arguments":{"resource":"brand/spanpaw-cover.png","max_edge":480}}
```

Only request the original image if authorized to send it. The image block keeps the source bytes.

```json
{"name":"io_read","arguments":{"resource":"brand/spanpaw-cover.png","view":"image"}}
```

</details>

### Locate across files, then read the source

`inspect`, `read` and `search` take 1–64 local paths. Pass a `resource` array over MCP. Items retain input order and share the reply cap, 32 KiB by default. Common options apply to each file. Check each item independently. The batch has no cross-file snapshot. Any incomplete item gives a top-level `partial`. Keep successful items, resume each path carrying `next` on its own with the same selection and handle errors individually. Invalid arguments or an insufficient shared budget may fail the entire request. Use single-file calls for cursors, bookmarks, scan caps, streams, images, previews and OCR.

<a id="tree"></a>

### Search a source tree and keep the location · v0.9.8

```powershell
.\spanpaw.exe search examples -g "*.conf" -e "format=json" -C 1 --compact
.\spanpaw.exe search examples --glob "*.conf" --contains "format=json" --locations --packed --compact
```

The first call finds line 2 in two files, with neighboring lines. The second returns only positions. Decode each array using `columns`. The `-e` argument is literal, including punctuation such as `.[]()`. In a source checkout try `search src -g "*.rs" -e "validate_key("`.

- Choose one local directory and one quoted glob. `*.rs` selects matching names at any depth. Use `sub/**/*.rs` for a subtree and `/` as separator. Globs match UTF-8 bytes. For `树.rs` use that literal name or `*.rs`. A single `?` matches just one byte. Dot entries, links and Windows reparse points are skipped. Local `.gitignore` and `.ignore` rules start at the granted root. Deeper rules take priority, with `.ignore` last in one directory. Parent rules outside the root and global Git settings are never loaded.
- Search forward text lines only. Omit path lists, ranges, `--reverse`, archive members and document views. Choose a text glob. On invalid text, check `error.path` for the affected file relative to the granted root, when the budget allows. Confirm that file’s encoding separately. A single `--encoding` applies to the entire search. `--context N` gives each hit its own 1–50 lines per side. Nearby hits can have overlapping windows. `--first` lists the candidates and their versions before reading content in order until it can report the first hit.
- Results are ordered by root-relative path, then original line number. `files` counts candidates. `--count` counts matching lines across the tree. `at.path` is relative to the granted root. Use the individual hit's `version` for that file's `--if-version`. The envelope `version` binds the candidate list and their versions. Use ordinary results if you need those individual versions later, as `--packed` omits them.
- Resume with the same selection and `--cursor`. Restart after a change to the manifest or file versions. Ignore files and selected files share the scan cap. Neither `partial` nor `exact:false` proves absence. Limits per request are 4,096 selected files, 50,000 directory entries, 16 MiB of names, 64 levels, and 1 MiB or 4,096 lines of ignore rules. Narrow the directory or glob if necessary.

<a id="matched-lines"></a>

### Replace a literal on the lines you found

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

The CLI accepts a trusted directory search reply from stdin (`-`) or a UTF-8 JSON file under the same root. It groups lines by path and keeps each file version. In v0.9.9 a directory search with `--encoding` also passes that encoding to the edits. Check `encoding` in the preview before approval. Both previews select line 3 and leave the stable settings on line 2 alone. For literal text previews, `--show-changes` gives the original starting line in `changes[].line` and the original half-open byte range in `start` and `end`. Samples may reveal sensitive data.

Use one complete page from a fresh search. A page with `continued:true` omits earlier hits, even at `state:done`. Start again without `--cursor` and raise `--limit` or narrow the search. Only the supplied rows are selected. Use a [structured plan](pipeline.md#group-review) for JSON nodes or CSV conditions. [Limits and approval](pipeline.md#search-to-edit)

**Check references when renaming code.** A Rust search for `unknown()` finds calls with parentheses but misses a function passed as `.ok_or_else(Fault::unknown)`. A `verified` receipt confirms that the written bytes match the preview. Use a language service for symbol renames, or check other references and run the compiler and tests.

<a id="documents"></a>

### Excel, slides and archives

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

- **XLSX** starts with the first visible worksheet. A completed result covers that sheet. Check `sheet` and `sheets_not_scanned`. To search a workbook, list sheets and choose each relevant name with `--sheet` in a separate request. In the sample, `error_rate` occurs on row 1 of `Services` and is absent from `Requests`. Keep `--sheet` out of mixed-format batches. `--cells` accepts A1 coordinates, omits empty cells and keeps column letters. Field queries need unique nonempty text headers in row 1. `at.row` and `--rows` use physical worksheet row numbers, including the header position. `--first` stops at the first hit. It does not establish uniqueness. With `formula_mode:"cached"`, `exact:true` counts matches against saved values only. A missing formula result reads as `null` and a saved result may be stale. Recalculate and save before relying on totals after an edit. Dates may appear as serial numbers. Worksheet limits are 500,000 cells, 32 MiB of values and 8 MiB per cell.
- **Excel shared formulas** (v0.9.5). A filled range can contain an independent formula or a text cell. Relative references shift from the cell that holds the shared expression, even when it sits to the right of or below the requested cell. For example, if `G1` contains `D1+$E1` for `F1:G10`, `read book.xlsx --cells F2` returns `C2+$E2` for a follower at `F2`. If a follower appears first, the reader makes one additional pass for formula definitions. Values still come from the saved workbook. In v0.9.9, moving one column right shifts `SUM(A:B)` to `SUM(B:C)` and leaves names in `SUM(ID:Price)` intact. Use contiguous references for whole rows or columns.
- **PPTX** follows presentation order including hidden slides. `--slides` accepts one number or an inclusive interval. Only slide text and tables are extracted. Layout, charts and notes are outside this view. Logical positions do not provide original byte coordinates. XLSX and PPTX files and individual XML parts are limited to 32 MiB each, with up to 64 MiB of XML in total.
- **ZIP** lists members with a `readable` flag. Search the archive to match names. Specify `--member` to process one exact entry. Only regular unencrypted stored or deflated members are supported. JAR, WHL and EPUB are ZIP containers here. One level is expanded in memory without writing paths to disk. For `.gz`, `inspect` returns the member name. `query` and `search` open it automatically. Pass the member explicitly to inspect its inner format or read the expanded bytes.
- **Coordinates and limits.** Member offsets refer to uncompressed member bytes. Never apply them to the container. Without `--member`, `--full` and `--bytes` read the original archive. ZIP has a 32,768-entry ceiling. Both input and each expanded member are limited to 32 MiB. Scan caps include the outer read and member expansion. Use `write --from` to copy the entire archive.
- **Repeated document extractions.** Resident MCP reopens files and checks exact source bytes before reusing parsed document results. A session keeps up to eight entries, 4 MiB of source bytes and an estimated 8 MiB of parsed data in total. Set `SPANPAW_NO_CACHE=1` before startup to disable parsed data caching. The position index for logs is separate.

### Headerless tables and separators

Check whether row 1 contains column names. CSV defaults to comma and TSV to tab. Override with `--delimiter ';'`, `--delimiter '|'` or `--delimiter tab`. A single ASCII punctuation character works except for the double quote, which controls quoting. Supply `--as csv` or `--as tsv` on stdin or with other file extensions. Use `--view records` for a record search.

```powershell
.\spanpaw.exe inspect examples/probes.csv --fields --no-header --delimiter ';'
.\spanpaw.exe query examples/probes.csv --count --no-header --delimiter ';'
.\spanpaw.exe write first-probe.csv --from examples/probes.csv --rows 1 --no-header --delimiter ';'
```

The example returns `col1` through `col3` and counts 3 rows. The copy contains `api;503;edge-a` with its original line ending. With `--no-header`, the first record sets the width (`coverage=first_row`, or `empty` for an empty table). Later records must match it. Omit `--include-header` when using `--no-header`. Keep both the delimiter and header setting when resuming.

```json
{"name":"io_query","arguments":{"resource":"probes.csv","no_header":true,"delimiter":";","where":["col2 >= 500"],"select":["col1","col2"]}}
```

This MCP call uses `examples` as its root. Default field discovery treats the first row as names. If it might contain sensitive values, start with `no_header:true`. The `header` and `delimiter` fields describe the settings in use. A single unquoted field in the first record can trigger `delimiter_hint`. The parser keeps the chosen separator. An exact count is complete under those settings.

**Copy rows without changing their line endings (v0.9.9).** CSV and TSV records accept CR, LF and CRLF, even in one file. Quoted line breaks belong to the field. For `001,30\r002,50\r`, `write first.csv --from in.csv --no-header --rows 1` copies only the first seven bytes, including CR. `--lines 1` selects all 14 bytes because the text view splits on LF.

`write --rows` and `write --where` report the output table settings. For `header:false`, reopen with `--no-header`. For example, after copying one row from a semicolon-separated CSV to `out.dat`, run `query out.dat --as csv --delimiter ';' --no-header --count`. Expect one record. With `--include-header` the copy retains its column names.

Use a plain extension such as `.dat` for uncompressed rows. A `.gz` suffix requests decompression even with `--as csv`.

For a one-column table, a header or selected row ending in a lone CR can join an empty LF row to form a single CRLF. If skipping rows would cause that loss, preview and write return `INVALID_DATA` before publishing. Export the two ranges separately to keep the original bytes.

**Keep a literal first character across calls (v0.9.9).** A headerless CSV or TSV can begin with bytes that look like a byte order mark (BOM). When a row export returns `bom_as_data:true`, keep the output `version` and use `--no-header --bom-as-data` (`no_header:true` and `bom_as_data:true` in MCP). For example, if the first values in `bare.csv` are `U+FEFF` followed by `foo` and then plain `foo` on the next row, `query bare.csv --no-header --bom-as-data --where col1=foo --count` counts only the second row.

Reuse the receipt’s `format` as `--as`, its `delimiter` and its `encoding` (UTF-8 if omitted). Check that the read returns the output `version`. `source.version` identifies the input. Keep these options when paging. If a preview reports `bom_as_data:true`, `--if-plan` checks these settings even when the output bytes would be identical. Without a receipt or reliable knowledge of the source, the same bytes can mean a real BOM. The default still recognizes it. For tables this switch applies to reads and row exports. It leaves the file intact and does not apply to `edit`.

### JSON documents and omitted fields

`.ipynb`, `.geojson` and `.har` use the standard JSON view with `--path`, `--array` and field discovery. SpanPaw never executes notebooks, renders maps or replays requests. The 32 MiB cap applies to the source document. Use `--view lines` or `--view bytes` for slices. Strict JSON rejects comments and trailing commas. Use lines for YAML, TOML and JSONC.

If `truncated=true`, `truncation_reasons` can include `budget`, `array_limit`, `field_limit`, `path_limit` or `depth_limit`. A larger reply can help only with `budget`. A tight cap can omit the reasons. Always check `truncated`. A result with `coverage=document` can still omit paths.

<a id="fields"></a>

## Discover fields and choose how much data to return

**Discover available operations in v0.9.6.** Try `.\spanpaw.exe inspect examples/traffic.xlsx --fields --capabilities`, or request `fields:true` and `capabilities:true` when listed for `io_inspect`. `coverage:"sheet"` covers only the selected worksheet. `operations` depends on the detected format, interface and tool grants. `limits` highlights cached formulas, unscanned sheets or member coordinates. Selecting a `member` describes that member. Default MCP omits `pipeline`. Enabling it also requires the relevant step tools. Path permissions, arguments and runtime checks still apply. Omit both options when only a version is needed.

`packed_views` lists compatible views by operation. Excel defaults to cells. For packed workbook rows specify `--view records --packed`. Counts, groups, context and snippets cannot be packed. You can request `compact` independently and keep object rows.

```powershell
.\spanpaw.exe inspect examples/traffic.jsonl --fields --sample-rows 12
.\spanpaw.exe query examples/traffic.jsonl --pointers `
  --where '/http/status >= 500' --count-by service --limit 2 --compact
.\spanpaw.exe query examples/settings.json --array /targets `
  --where 'name = server' --select name,features --offsets
```

`inspect --fields` lists names and types under the selected header convention. Key names may themselves be sensitive. `coverage` identifies a table header (`header`), JSON document (`document`), or some or all JSONL rows (`sample` or `all`). JSONL defaults to the first 32 rows. Set `--sample-rows` to 1–1,000. A scan cap may produce `partial`. Discovery covers up to 256 paths of 512 UTF-8 bytes each, 12 levels and the first 3 elements per array. Structural or output limits set `truncated=true`. An unlisted field can still exist.

| Question | Selection |
| --- | --- |
| Does it occur? | `--first` stops at one match |
| How many? | `--count` returns one total without pagination. `items` is empty |
| Where are they? | `--locations` returns positions without values and supports paging |
| Which values are most frequent? | `query --count-by FIELD` ranks scalar values by decreasing count, breaking ties by first appearance |
| Where is the latest error? | `search examples/build.log --contains ERROR --reverse --first --snippet 20` |

For grouped counts, add the displayed counts, `other` and `missing` to get `count`. `distinct` counts distinct values. `missing` counts matched rows without the field. JSON `null` is a distinct group. `other` counts rows outside the displayed groups due to `--limit` or budget. Rankings have no cursor. Group at most 4,096 distinct scalars, each up to 1,024 JSON bytes. A complete result has `exact=true`. A scan cap returns `exact=false` and `state=partial`. These counts are lower bounds and the ranking can change. Omit projections, positions, first-match and paging options with both count modes.

### JSON keys and types

- `=`, `==` and `!=` compare text and distinguish `001` from `1`. `<`, `<=`, `>` and `>=` compare decimals, including scientific notation. Missing or nonnumeric values fail numeric predicates. JSON numbers use the parser’s text for `=`. For example, `1e1` can appear as `1e+1`. Use `n===10` for a numeric match. Row copies keep the original bytes.
- Use `===` or `!==` to compare typed values in JSON, JSONL or XLSX. For text in CSV or TSV, use `=` or `!=`. `--where 'ok === false'` selects only the boolean. Supported operands are strings, numbers, booleans and `null`. Numbers use decimal equality.
- In v0.9.9, numeric comparisons and grouping require a signed 32-bit exponent. A JSON or JSONL number outside this range returns `INVALID_DATA` when used in a numeric comparison (including `!==` against a number) or as a grouping key. An unsupported numeric operand in the condition returns `INVALID_ARGUMENT`.
- In `io_query`, put condition objects in a `where` array, even a single object. For example, `{"resource":"examples/traffic.xlsx","sheet":"Requests","where":[{"field":"status","op":"===","value":503}],"count":true}` matches 6 rows. Changing `503` to the string `"503"` matches 0.
- Windows PowerShell 5.1 can pass `--where 'x === "true"'` to the program as `x === true`, selecting a boolean. For a string in that shell use `--where 'x === \"true\"'`. Across shells, use `"where":[{"field":"x","op":"===","value":"true"}]` in an MCP request or a JSON plan file. Check the selected IDs before writing.
- Keys are literal by default, including dots and slashes. With `--pointers`, filter, projection, grouping and receipt fields starting with `/` use JSON Pointer syntax. `/a~1b/0/~0ok` traverses the key `a/b`, index 0 and key `~ok`. Projections use the requested name as the output key.
- If a complete initial scan finds no such filter field in a nonempty selection, or no such output field among the matching rows, the result is `FIELD_NOT_FOUND`. An empty range or incomplete scan cannot establish that a field is missing. For paged JSON or JSONL projections, check which keys appear across all pages. `done` marks the end of the selection. The cursor does not track keys from earlier pages. A key with a `null` value counts as present. In v0.9.9, `query examples/latency.ipynb --array /cells --select id,execution_count --first` returns just `id` for the opening Markdown cell. Later code cells can have `execution_count`. Add `--rows 1` to restrict the scan to that first cell. With that range exhausted, the missing field yields `FIELD_NOT_FOUND` even with `--first`.
- `query file.json` selects a root array. `--array /targets` selects a nested array and implies JSON. `--rows` uses 1-based positions before filtering. Regular JSON is validated in full. The document limit is 32 MiB and each selected object is limited to 8 MiB. CLI pages and uncached MCP requests reparse the document. An eligible cursor issued by the same MCP session can reuse a checked array boundary. Choose JSONL for large record streams.
- `read --path /targets/1 --offsets` locates a node in the original encoding. Quotes around strings are included. Outer whitespace, the BOM and array separators are excluded. The last duplicate key wins.

<a id="log-polling"></a>

### Poll a growing log and append in place

Available in **v0.9.5+** for a single regular local file. CLI and MCP use the same options with underscores on MCP. Each poll is a separate call.

**Read** with `read run.log --since end` to start at the current end, or `--since start` to start at byte zero. Save `checkpoint` after processing its payload. Pass it as `--since` with the same path and mode. Check that each `start` equals the previous `end` in source bytes. Ordinary `--cursor` pages still require an unchanged version.

- On `state=more`, repeat with the new `checkpoint` as `--since`. On `done` all currently available complete data has been returned. Poll again later. An idle poll returns an empty payload. Reusing an old checkpoint can repeat data.
- Text preserves UTF-8 line endings and the BOM. Join chunks before parsing lines or JSONL. A split final character leaves `pending_bytes` before the next checkpoint advances. An initial `--since end` requires a complete character boundary. For any bytes use `--as binary` and decode `data_b64` per chunk. Restart when changing modes.
- A checkpoint binds the path, file identity, mode, consumed offset and observed size. It samples the first 256 and last 3,840 consumed bytes. History costs at most 4 KiB per call against `--max-scan-bytes`. Shrinkage, identity changes, same-size version changes or mismatched samples return `STALE_CHECKPOINT`. After rotation, inspect unread content on the old file before choosing `start` or `end` for the new one. Changes during a poll can return `VERSION_CONFLICT`. Keep the last successful checkpoint.
- Use this on append-only sources. A changed middle followed by growth or a truncate-and-regrow can go undetected if the samples match. For whole-file evidence use `--full` with a stable version and compare all bytes independently.

**Append** defaults to `staged` for `write --mode append`. Use this for previews, backups, documents and archives. Direct append is limited to plain files. Replacement changes file identity. To accept the risk of a partial write on an existing regular file, explicitly pass `--strategy direct --if-version VERSION`. MCP still requires `--write-root` and `--allow-edit`.

- Supply up to 64 KiB of inline `--text` or decoded `--base64`. Text adds UTF-8 without an automatic newline. Only the BOM and trailing character boundary are checked. Use it on known UTF-8 logs. Raw bytes are appended verbatim. File sources, plans, backups and conversions require the staged strategy.
- `--expect-bytes` checks the final size. Grants, version, size and receipt budget are checked before writing. A conservative token allowance reserves space for the new version. In a direct receipt, `bytes_written` counts added bytes only. Check `committed`, `range_verified`, `previous_bytes`, `result_bytes` and the new version. Empty input does not commit.
- There is no rollback for a direct append. A short write, failed sync or failed readback can return `COMMIT_UNKNOWN` and `committed:null`. If the receipt is missing or uncertain, inspect file identity and bytes at the original offset. Replaying a successful append with the old version conflicts. Never substitute a newer version automatically. Coordinate unrelated writers separately.

### Localized edits in large files

With a trusted version and offsets, the selector `--bytes 1048576:1048586 --text 0123456789` replaces ten bytes at offset 1048576. Supply the path and `--if-version` to `edit`. For unfamiliar files, preview first and commit the approved plan.

- A version-guarded update to the original path can seed a new sibling with shared data on supported filesystems if the file is at least 8 MiB and each patch preserves its own width. SpanPaw changes only the selected ranges in that sibling. See [Linux FICLONE](https://man7.org/linux/man-pages/man2/ioctl_ficlone.2.html) and [Windows ReFS block cloning](https://learn.microsoft.com/en-us/windows-server/storage/refs/block-cloning). When unavailable, the complete result is streamed to staging. In both cases `bytes_written` reports the logical published length. Physical write volume depends on the filesystem.
- On Windows, v0.9.9 preserves the original file’s content indexing setting on staged replacements and backups, even when the directory has a different setting. New files inherit the destination directory’s setting. Checks on hidden files, read-only files and multiple hard links still apply.
- A versioned edit leaves an already matching file alone. Locating text or record selectors can still require a full scan. Previews and `--if-plan` compute full digests, sharing work through leading ranges that already match. Backups still copy the original.
- `edit` keeps staged replacement even under a small reply budget. Only `write --mode append` accepts `--strategy direct`.

### Read from the end of a log

`read --reverse` and `search --reverse` accept physical lines in seekable files. `at.from_end` starts at 1 for the last line. `at.start` and `at.end` are still byte positions from the beginning. `--snippet N` keeps the first match per line and up to N Unicode scalar values on either side. `hit` marks the literal, `at` the entire line. `truncated` says whether text was omitted. The initial encoding probe counts toward `--max-scan-bytes`.

Use `--context 1` for a line before and after each hit in source order. Add `--first` to stop at one hit. Choose 1–50 lines per side on a seekable file without a range. The window is limited to 8 MiB of decoded text. `context.start` and `context.end` cover all original lines, while `at` identifies the center line. `--snippet` shortens only the center. If a scan cap prevents completing the window, the result is partial.

## Find only the first match

```powershell
.\spanpaw.exe search examples/build.log --contains 'error[E0308]' --first --offsets
.\spanpaw.exe query examples/metrics.csv --where 'p95_ms >= 200' --select name,p95_ms --first
```

Use `--first` for one example or a presence check. In MCP, set `"first":true` on `io_search` or `io_query`. Line and record streams can stop at the first hit. A terminated match on a pipe can return while the producer is still open. Buffered reads may have consumed more data. Regular JSON still requires full-document validation.

A successful page includes `first:true`. With `state=done`, a hit proves presence only. Later records can contain more hits or errors. An empty completed selection establishes absence within the requested range. `partial` never proves absence. A large first match can have multiple fragments. Keep `--first` when resuming them. Use `--limit 1` for a one-item **page** with a possible next result, or omit both flags when checking uniqueness. Pagination may need to scan to the end to find out whether another match exists.

<a id="copy-records"></a>

## Save a complete record and return just a few fields in one call

```powershell
.\spanpaw.exe write failed.txt --from examples/jobs.csv `
  --where 'status = failed' --report-fields job,code
.\spanpaw.exe write errors.jsonl --from examples/traffic.jsonl `
  --pointers --where '/http/status >= 500' --expect-matches 6
.\spanpaw.exe write incidents.csv --from examples/jobs.csv --rows 2-3 --include-header
.\spanpaw.exe write server.json --from examples/settings.json --path /targets/1
```

- `--where` selects records. `--contains` selects physical lines. Both default to exactly one match. `--expect-matches N` takes a positive integer and `--all-matches` requires at least one. A mismatch returns `MATCH_COUNT` and exit 4 without creating a file. Multiple hits keep their order and terminators. Gaps are skipped.
- `--report-fields` selects receipt fields for a unique `--where` match. The saved bytes contain every original field. Use only a destination that may receive them all. For CSV or TSV, `--include-header` adds the original header. `at` identifies the hit itself and `bytes_written` includes any added header.
- `--rows 2-3` copies whole CSV, TSV or JSONL records. For XLSX values use `read --rows` or `query`. Omit selectors to copy a whole workbook. `--path` copies a JSON node and keeps the original indentation, numeric spelling and escapes. `--array /targets --where 'name = server'` also works for a unique object.
- These selectors require a local file source and a new destination file. Use `--if-source-version` to pin the source, `--expect-bytes` to verify output length, `--max-input-bytes` to cap copied bytes and `--max-scan-bytes` to cap source reads. Check `committed` and `bytes_written`. A failed condition, scan cap or receipt over budget prevents publication.

**Verify a handoff.** Run `python -B tools/check_handoff.py .\spanpaw.exe` from the extracted Windows kit. In a checkout use the path to your release executable. A synthetic 1 MiB CSV record contains embedded newlines, Unicode and escaped quotes. The script compares original bytes across the CLI, an explicitly authorized MCP call and Python. It checks the output for the fixture marker and exercises zero matches, duplicate matches, a changed source, an existing destination and an undersized receipt budget. Add `--tokens --rounds 31` with tiktoken installed to reproduce the [measured costs](../examples/handoff-v0.6.0.json). The marker check covers this fixture only. `--report-fields` does not redact the copy.

## Copy a match without scanning twice

Use `--offsets` on `read`, `sample`, `search` or `query` to include `at.start` and `at.end` on lines and records. Pass that exact interval to `write --bytes` on the same file. In [events.csv](../examples/events.csv), data row 2 occupies physical lines 3 and 4. This example selects two fields, then hands off all 57 original bytes at `[34, 91)`. The new file contains just that record, without a header.

```powershell
$src = 'examples/events.csv'
$q = .\spanpaw.exe query $src --where 'stage = build' --select run,stage --offsets --max-bytes 512 | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $q.state -ne 'done' -or $q.items.Count -ne 1) { throw 'Check the selection.' }
$at = $q.items[0].at
$range = "$($at.start):$($at.end)"
$length = $at.end - $at.start
.\spanpaw.exe write selected-record.csv --from $src --bytes $range --if-source-version $q.version --expect-bytes $length
```

**Check what you are sharing.** The copied record includes the unselected `message` field. Projecting fields limits what the model sees. It does not redact the source.

- Coordinates count original bytes from zero. The end is exclusive. Line endings, field quoting and embedded newlines are included. A leading BOM belongs to the first physical line or JSONL record. CSV and TSV headers are outside the first data row.
- `fragment.at` identifies the full source range. `fragment.offset` counts bytes within the serialized item. Bytes already have positions. Directory entries have no byte range. JSON nodes accept `--offsets`.
- Keep `--offsets` unchanged across cursor requests. For disjoint matches, use one filtered copy or copy each interval separately. A byte transfer receipt describes the range and source version. For unmarked UTF-16 excerpts, reuse the original encoding from `inspect`.

<a id="paging"></a>

## Pagination and budgets

```powershell
$page = .\spanpaw.exe read examples/build.log --limit 2 | ConvertFrom-Json
while ($true) {
    $page.items
    if ($page.state -ne 'more') { break }
    $page = .\spanpaw.exe read examples/build.log --limit 2 --cursor $page.next | ConvertFrom-Json
}
```

This loop works for the short example lines. For long items, process the top-level `fragment` before testing for `done`. The final piece can arrive with `items:[]` and `next:null`.

Choose the data first. Use `--count` for totals, `--locations` for positions, `--select` for a few fields or `write` for a full local copy. When a model needs the entire source, start with the default page size for `read --full`. Each page repeats status and location data, so frequent fragmentation can increase both calls and total tokens.

- On item pages `--limit` defaults to 50, with a range of 1 to 100000. `--max-bytes` normally defaults to 8192, or 32768 for `--full` or batches and 4 MiB for `--view image`. The maximum is 16 MiB. It covers the serialized JSON and final LF. Optional `--max-tokens` applies the embedded o200k_base tokenizer to the same response. Both caps apply together. The build prepares the vocabulary index. Running `spanpaw` needs no tokenizer download or cache. Use the byte cap alone when it is sufficient. For a strict context allocation, add the token cap. The count applies to ordinary `o200k_base` tokens. Other model tokenizers can differ.
- `--max-scan-bytes` limits data read, including read-ahead. A diff shares the cap across its two files. Directory scans count UTF-8 name bytes. Sparse matches can require scanning to EOF to confirm there are no more.
- Reuse `next` as `--cursor` with the same operation, sources, selectors and conditions. You may change page size and budgets. Changes in directory membership, file versions or the query invalidate the cursor.
- If a single item is too large, each `fragment.data_b64` holds a slice of the complete item's compact UTF-8 JSON. Decode each Base64 block, concatenate at `offset` and parse the combined bytes only when `last=true`. Byte views shorten the interval directly. Save a stream to a file first if you need repeatable reads.
- A single physical line or logical record is limited to 8 MiB and a JSON document to 32 MiB. A directory can have at most 50000 items or 16 MiB of names. MCP request lines are capped at 1 MiB. Reduce input or choose bytes at these limits.

### Short replies and local bookmarks

`--compact` omits operation, path and view echoes, preserving state, versions, positions and cursors. For text fragments, concatenate the UTF-8 bytes of `fragment.text` at `fragment.offset`. Parse the complete JSON item once `last=true`. Binary content remains Base64. Keep `compact` unchanged while paging.

```powershell
.\spanpaw.exe query examples/gallery.jsonl --where 'done === false' `
  --select en --compact --limit 2 --save-next page2.spanpaw
.\spanpaw.exe next page2.spanpaw --max-tokens 160
```

The CLI creates a bookmark only on `state=more` and refuses to overwrite an existing file. For a recursive search, keep bookmarks outside the search or choose a name the glob excludes, such as `page2.spanpaw` when searching `*.rs`. A new match would invalidate the cursor. `next` can set new budgets or a page size, or request another bookmark with `--save-next page3.spanpaw`. Bookmarks are limited to 64 KiB and include paths, conditions, limits and the cursor. In v0.9.9, even a bookmark named with a `.gz` suffix contains plain JSON. They may contain sensitive predicates. Open only trusted files with the original root. Streams have no bookmarks. MCP uses `cursor`.

## Writes and streams

`write` defaults to creating a new file. Choose one of `--from`, `--text` or `--base64`. `--kind directory` takes no content and requires an existing parent. Files are staged in the target directory, checked and published with exclusive creation. An existing file requires an explicit update mode and a version or preview guard.

```powershell
.\spanpaw.exe write note.txt --text 'hello'
.\spanpaw.exe write sample.bin --base64 'AP8='
.\spanpaw.exe write prefix.bin --from examples/diagnostic.bin --bytes 0:8
```

Choose a binary-safe pipeline. This Python example checks both standard streams. Python is optional.

```python
import subprocess
data = bytes(range(256))
subprocess.run(["./spanpaw.exe", "write", "capture.bin", "--from", "-",
                "--expect-bytes", "256"], input=data, check=True)
assert subprocess.check_output(["./spanpaw.exe", "write", "-", "--from", "capture.bin"]) == data
```

Stdin writes default to a 64 MiB cap. Set `--max-input-bytes` to change it and `--expect-bytes` to enforce an exact length. A destination of `-` sends only raw data to stdout. Failure receipts go to stderr. `--receipt` adds a success receipt there. When saving a text or line export, keep any `encoding` or `source.encoding` and `bom_as_data` for the next read. A stream receipt has no destination version. Raw output cannot be recalled, so `--if-source-version` and `--expect-bytes` are rejected for this destination. SpanPaw checks the success receipt budget before emitting data. A BOM alone does not count as a line. A blank line keeps its BOM and line ending when copied.

<a id="guarded-edits"></a>

## Change a setting and undo it from the same receipt

Use the portable kit or run `cargo build --release --locked` in a checkout with the default Cargo target directory. Choose unused names for `scratch.json` and `scratch.bak` each time.

### 1. Preview a change on a copy

The slash in the key `reports/daily` is written as `~1` in a JSON Pointer. Change the string `"artifacts"` to `"archived"`. The first step creates a scratch file. Preview leaves that file untouched and creates no backup.

```powershell
$sp = if (Test-Path -LiteralPath '.\Cargo.toml') { '.\target\release\spanpaw.exe' } else { '.\spanpaw.exe' }
$copy = & $sp write scratch.json --from examples/settings.json | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$copy.committed) { throw 'Choose an unused file name' }

$change = @('edit', 'scratch.json', '--path', '/paths/reports~1daily',
            '--text', 'archived', '--backup', 'scratch.bak', '--if-version', $copy.version)
$preview = & $sp @change --dry-run --show-changes | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw 'Inspect the source again' }
$preview.changes
```

### 2. Apply the reviewed change

`--dry-run` reports locations and sizes by default. Only request `--show-changes` when it is safe to share short fragments of the old and new values. A preview writes no staging file. Permissions, space or filesystem limits can still prevent a commit. The example selects original bytes `[148, 159)`. The file goes from 163 to 162 bytes.

```powershell
$done = & $sp @change --if-plan $preview.plan | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$done.committed) { throw 'Check the receipt and both files' }
& $sp read scratch.json --path /paths/reports~1daily
```

### 3. Restore and verify

`version` identifies the updated file. `backup_version` identifies the backup that was actually saved. Guard both sides of the restore. If either file has changed, review the difference before accepting another version.

```powershell
$undo = @('write', 'scratch.json', '--mode', 'replace', '--from', $done.backup,
          '--if-version', $done.version, '--if-source-version', $done.backup_version)
$restored = & $sp @undo | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$restored.committed) { throw 'Inspect both versions' }
(Get-FileHash scratch.json).Hash -eq (Get-FileHash examples/settings.json).Hash
```

Expect `True`. Restoration retains the backup and restores the original bytes. File identity and timestamps can change. To deliver an edited copy directly, use `edit --output candidate.json`. This requires an unused destination and excludes `--backup`.

### The same value twice, but only one canary · v0.9.8

```powershell
.\spanpaw.exe edit examples/canary/routes.ini --lines 4-5 --old channel=blue --new channel=green --dry-run --show-changes
.\spanpaw.exe edit examples/canary/routes.ini --replace channel=blue channel=green --all-matches --dry-run --compact
```

The first preview matches only `channel=blue` under `[canary]` and reports `change_count:1`. The second intentionally selects both stable and canary and reports 2. Neither writes a file. `--lines` is one-based and inclusive, including the selected terminators. The full match must fit inside existing lines. Missing lines or overlapping replacements fail. Only the literal is replaced.

- Each old value must occur once by default. For a known total, combine `--old` and `--new` with `--expect-matches N`. A single line can contain several occurrences, so a `search --count` line total cannot establish an edit count.
- When every occurrence is intended, add `--all-matches` to text `--old/--new` or `--replace`. Each old value must occur at least once, with up to 4,096 changes overall. Preview first. Check `change_count`, `changes_omitted` and scope. Apply the same approved request with `--if-plan`. A version alone is insufficient. Omit `--expect-matches`, `--edits`, document and member edits.
- For different replacements on separate lines of one original, send `[{"lines":"2","old":"blue","new":"red"},{"lines":"5","old":"blue","new":"green"}]` through `--edits -`. Resolve every selector against the original. For different files use a [group review](pipeline.md#group-review).

### Preview two literal changes and verify a new copy · v0.9.0

Pick an unused output name. By default each of the 1–64 old strings must match exactly once in the original. Matches cannot overlap. A new string never becomes input to another pair. For repeated occurrences of one literal use `--old`, `--new` and `--expect-matches`. Use `--edits -` for mixed selectors or complex quoting.

```powershell
$review = .\spanpaw.exe edit examples/build.log --output reviewed.log `
  --replace ERROR WARN --replace telemetry metrics --compact --dry-run | ConvertFrom-Json
$review
```

Check `change_count=2`, `committed=false` and `result_bytes=183` with the bundled LF sample. Its sorted `spans` are `[[34,43,7],[74,79,4]]`. Each entry gives start byte, exclusive end and inserted byte count. Check `changes_omitted`. Use `--show-changes` on the preview for snippets. When present, `error.edit_index` is the one-based input index. **Stop here for a preview.**

After approval, keep the same paths and replacements. Run this separately.

```powershell
.\spanpaw.exe edit examples/build.log --output reviewed.log `
  --replace ERROR WARN --replace telemetry metrics --compact --if-plan $review.plan --verify
```

`--verify` adds one full read of the result. Check `verified:true` for file identity and byte digest. Validate the meaning separately. An unchanged result can be verified with `committed:false`. A failed readback after publication returns `VERIFY_FAILED` with `committed:true`. Inspect the target before retrying.

v0.9.6 accepts `verify:true` on an approved edit step. Reserve the length of the output for readback. A plan returns `committed` as an array of IDs. A failed post-publication verification retains the current ID and `verified:false`. [Example with backup](pipeline.md#verified-change)

On a private MCP connection, opt in with `reuse:true` on `io_edit` preview and approval. Resend only the exact paths (`resource`, `output`, `member` and `backup` as applicable), `reuse:true` and `if_plan`. You can add `verify`, `compact` and response caps. Each saved request is usable once, even a conflicting attempt consumes it. On `PLAN_EXPIRED` preview again. See the [two requests](../skills/query-local-files/references/writing.md) and [memory limits](../SECURITY.md).

### Choose a selector

| Intent | Options and behavior |
| --- | --- |
| Append or replace | `write --mode append` and `--mode replace` require existing files. `--text` adds no implicit newline and honors an existing BOM. Specify `--encoding` for unmarked legacy text. `--bom` applies to UTF-8 or UTF-16 creation and replacement. `--from` and `--base64` supply raw bytes. Filtered exports only create files |
| Exact text | `edit --old TEXT --new TEXT` requires one literal match. Use `--expect-matches N` for a known count. An empty replacement removes the literal. Overlapping matches fail |
| Lines and bytes | `--lines 3-5 --text BODY` uses inclusive one-based lines and preserves the last selected line ending. Add `--insert before` or `--insert after` to insert around the range and keep those lines. `--bytes 4:8` is zero-based and excludes the end. Equal bounds insert. Supply `--base64` or raw UTF-8 `--text` for bytes. `--delete` removes selected lines including their terminators or the selected byte range |
| JSON value | `--path /a/0 --json 45` writes a number. `--text 45` writes a string. Paths must exist and be unambiguous. Whitespace, numeric literals and bytes outside the selected tokens stay intact |
| Records | Repeated `--where` conditions must all match. For CSV or TSV use `--field` with `--text`. Quoting handles delimiters, quotes and multiline fields. Use `--no-header` for names like `col1`. At byte zero the editor quotes values whose encoded prefix would otherwise be mistaken for a BOM. For JSONL or object arrays use a row-relative `--path`. Select a nested array with `--array`. Use `===` to distinguish numbers from strings. A wrong count or malformed tail stops the edit |
| Several edits to one file | `--edits -` reads a UTF-8 JSON array from stdin. Inline arrays also work. Every position refers to the original. Combine literal and line edits, or use only bytes or only JSON paths. Use record conditions separately. Up to 4,096 steps for byte-only batches, 64 otherwise. Limit 4,096 ranges overall. Overlap or a shared start rejects the batch |

These examples only preview. Scripts can send UTF-8 bytes to `--edits -` to avoid shell quoting and encoding changes.

```powershell
& $sp write scratch.json --mode append --text "`n" --dry-run
& $sp edit examples/build.log --lines 3 --insert before --text 'review here' --dry-run
& $sp edit examples/build.log --lines 3-5 --delete --dry-run
& $sp edit examples/diagnostic.bin --bytes 4:4 --base64 AP8= --dry-run
& $sp edit examples/traffic.jsonl --where 'request === 20' --path /http/status --json 200 --dry-run
$steps = '[{"path":"/targets/0/name","text":"local"},{"path":"/targets/1/features","json":"[]"}]'
$steps | & $sp edit examples/settings.json --edits - --dry-run --show-changes
```

### Recover a lost response · v0.9.7

Pass `--idempotency-key KEY` and `--receipt-dir DIR` on an approved file mutation. The private directory must be separate from the data root. To query it, keep the same root and directory and run `status KEY`. With `--check DEST` you get a separate observation of the target. Check `receipt.committed` and `confirmed` before considering any further changes. See the [disconnect exercise](recovery.md) for MCP, partial plans and limits.

### Guards, receipts and limits

- `--if-version` checks the reviewed file identity, length and modification time. For content checks, keep the `plan` from `--dry-run`. Repeat with the same target, input and backup path, drop the preview flags and add `--if-plan`. Both guards may be combined. A plan checks the destination, original and expected result. It grants no permissions. Resend any stdin input.
- Previews list up to 8 locations. `changes_omitted` counts omitted locations. Each side has up to 96 characters or 96 raw bytes encoded as Base64. `truncated` marks shortened snippets. A tight response budget may reduce this list. If the receipt still cannot fit, `BUDGET_TOO_SMALL` stops the operation before publication.
- Check `committed`. An unchanged in-place result reports `changed:false` and `committed:false` and skips the backup. `bytes_written` covers the complete published file. `--expect-bytes` checks the final size. `--max-input-bytes` limits incoming write content or total encoded edit replacements. `edit --max-scan-bytes` caps the original file size.
- For `VERSION_CONFLICT`, `PLAN_CONFLICT`, `MATCH_COUNT` or `OVERLAP` inspect the current file and selection. After `COMMIT_UNKNOWN` or an interruption, inspect the target and backup. A published backup is retained even if the last step fails.
- Use trusted local directories. The default staged strategy needs space for the full result, including a nonempty append. Allow additional space for any backup. Version checks and locking coordinate SpanPaw writers. Other programs can still rename paths between the final check and publication. There is no multi-file transaction, power-loss guarantee or file removal operation. For read-only, multiply linked or special files, use a new output path.
- In v0.9.5 a version-guarded `write --mode replace` can compare known-length input directly. Different ends can prove a change early. Matching ends still require checking the interior. A match skips staging and backup. A difference in the interior can require rereading the prefix. A zero-byte raw append can also skip the stage. Empty text still checks the original encoding. Preview and `--if-plan` keep content checks. `--expect-bytes` always means the final length, including the original prefix for an append.
- Structured JSON edits require the source and result to fit within 32 MiB each. Encoded replacements also have a combined 32 MiB limit. Structured records have an 8 MiB limit. `--edits -` accepts up to 1 MiB. Extracted positions in PDFs, Office files, images and archives cannot address original file bytes.
- Run `python -B tools/check_edits.py .\spanpaw.exe --stress` to [verify](../tools/check_edits.py) recovery, encodings, block boundaries and binary edits in a temporary directory.

**Controlling large-file write volume**

| Situation | Operation | Space and guarantees |
| --- | --- | --- |
| Authorized edit with a current version | Group disjoint byte ranges into `--edits -` and commit once with `--if-version` | Equal-width patches compare the affected bytes first. Identical content skips staging. A real change still stages one full result |
| Review required | Preview with `--dry-run`, then repeat with `--if-plan` | Preview processes the full content without staging it. Commit rechecks content before publication |
| Keep both versions | Choose a fresh `--output` path or add `--backup` to an update | Output preserves the source. A backup adds a copy the size of the original |
| Occasional log append | Use `write --mode append` for a full stage. With approval, add `--strategy direct` and `--if-version` for inline data | Direct verifies only the appended range. It can leave a partial write. See [log polling](#log-polling) |

All positions address one original. Byte ranges are zero-based and end-exclusive. For example, `[{"bytes":"0:2","text":"OK"},{"bytes":"8:9","text":"1"}]`. Use verified raw bytes. Existing input limits apply. Never combine positions from different versions.

<a id="document-edits"></a>

### Documents, images and archives

Read the relevant range first. Use `inspect PATH --edit-hints` or pass `edit_hints:true` to an authorized `io_inspect` to get a content-free preview template. Text and JSON templates in v0.9.9 retain an explicitly supplied `encoding`. Substitute the intended selector and values. Request `edit_hints` separately from `fields`. For a workbook in a ZIP, pass the selected `member` and set `sheet` on the edit preview. Check `edit_hint.next` when there is no template. For example, edits cannot preserve the `bom_as_data` reading mode. Start with `--dry-run`. Add `--show-changes` only when snippets are safe to share. Review the plan, remove both preview switches and pass the returned `plan` via `--if-plan`. Keep all other selectors and paths identical. The template does not establish access, font support or file protection status.

**When the original is outside the write root**, MCP in v0.9.6 returns `edit_hint.next` and `edit_hint.write_root` without `preview`. For example, a server may allow edits only under `out` while the source is `incident.zip`. To edit its workbook, keep `resource` and `member`, use the returned member `version` for `if_version`, set `output` to `out/fixed.zip` and preview with `dry_run:true`. Approving this copy leaves the original intact.

#### Create and append

```powershell
& $sp write brief.docx --text "Review`nEarlier conclusion"
& $sp write summary.pdf --text "Delivery`nStatus 200`fAppendix"
& $sp write plan.pptx --text "This week`nScope`fReview`nResults"
'[[ "id","ok","cost" ],[ "001",true,12.5 ]]' | & $sp write tasks.xlsx --sheet Tasks --json -
```

- `--text` builds a document using the target extension. For a UTF-8 text source or stdin, specify `--as docx`, `xlsx`, `pptx` or `pdf` explicitly, as in `write brief.docx --as docx --from brief.txt`. With no `--as`, `--from` preserves bytes for a whole-file copy or restore. `--mode replace` replaces the entire file, discarding prior layout and metadata.
- `--mode append` adds DOCX paragraphs, slides, new PDF pages or rows after the last defined worksheet row, including blank and hidden rows. Check `first_row` for the starting position. Guard an in-place update with a version or a reviewed plan. In PowerShell double quotes, `` `n `` inserts a newline, `` `t `` a tab and `` `f `` a form feed. A form feed separates slides or PDF pages.
- In XLSX, `--text` splits rows on newlines and cells on tabs. All input cells are literal text. `--json` takes an array of arrays of strings, numbers, booleans or `null`. Quote identifiers and numbers with more than 15 significant digits. CLI `--json -` reads up to 8 MiB of UTF-8 JSON with an optional BOM from stdin. MCP accepts JSON source in the `json` string field, limits inline content to 64 KiB and has no standard streams.
- New PDF pages wrap wide letters using Helvetica widths and reserve space for mixed text. Each line must fit one supported font. For example, `应付 2300 元` works, while `应付 ¥2,300 元` cannot be encoded on a single line. Check the reported page and line after wrapping. To keep unsupported text, use DOCX.
- Native creation covers DOCX, XLSX, PPTX and PDF. Legacy DOC, XLS, PPT, macro-enabled documents and OpenDocument conversion are unsupported. Renaming the extension does not convert files.

#### Locate and edit

```powershell
& $sp edit examples/incident.docx --paragraphs 14 --old web --new frontend --output review.docx --dry-run
& $sp edit examples/incident.pptx --slides 2 --old web --new frontend --output review.pptx --dry-run
& $sp edit examples/incident.pdf --pages 1 --old OVERVIEW --new REVIEWED --output review.pdf --dry-run
'[[200,21]]' | & $sp edit examples/traffic.xlsx --sheet Requests --cells C22:D22 --json - --output review.xlsx --dry-run
```

| Format | Selection and preservation |
| --- | --- |
| Word | `--paragraphs` follows main-story numbering from `read`, including table paragraphs. `--old/--new` can span ordinary formatted runs in a paragraph. Replace a paragraph with `--paragraphs 2 --text ...`, or insert with `--insert before` or `after`. Unrelated parts remain intact. Paragraph replacement stops at page or column breaks. Active tracking and document protection block writes. With tracking off, resolve pending text insertions, deletions or moves in the paragraph first. Also resolve pending insertions in its row or cell and pending cell merges. If only formatting changes such as bold or alignment are pending, edits to ordinary text preserve those revisions. Fields, equations, headers, footers and text boxes are outside ordinary body editing. |
| PowerPoint | `--slides` follows presentation order. Extracted text preserves leading empty paragraphs. Replace text within a single paragraph in a shape or table. Existing shapes stay in place. New slides use a text box and appending requires an internal slide layout. |
| Excel | Defaults to the first visible worksheet. `--cells` accepts a single cell or A1 rectangle. Use `--text` for literal `=1+1`, `--json 200` for a number, `--delete` to clear contents or `--old/--new` for string matches. Matrices must match the rectangle exactly. The cell style stays. Only the upper-left cell of a merged range is writable. Formula cells and protected regions are blocked. Use a spreadsheet editor for a structured table's header or declared totals row so labels and formulas stay in sync with the table definition. Ordinary cells outside these regions remain editable. |
| PDF | Limit `--old/--new` to `--pages`. Supports a subset of standard Latin fonts, common Chinese in generated documents and some embedded fonts with a reversible mapping. Scanned text, signatures, encryption, linearization, text inside shared forms and missing glyphs can block edits. Existing pages do not reflow. Check the result in a viewer. New Chinese PDFs rely on reader support for Chinese fonts. |

`--old` requires exactly one match across the selection by default. Set `--expect-matches N` for a known exact count. A document batch supports up to 64 `--edits` against one original. Overlaps, count mismatches or failed steps prevent publication. Word paragraphs, slides and PDF pages start at 1. `text_byte` is a UTF-8 offset within extracted text. In Word XML, a physical CRLF or CR counts as one LF. An explicit `&#13;` stays a CR.

In Word and PowerPoint `AlternateContent` blocks, reading, search and editing use the first compatibility branch. Other branches keep their original text. Applications that choose another branch may display different text.

Regular Excel formulas remain intact. Data changes invalidate cached formula results across sheets. When `recalculation_required:true` is present, recalculate and save with a spreadsheet application. Missing caches read as null until then. Updates stop on array or data-table formulas whose results cannot be invalidated safely. Edit at most 4,096 target cells or create/append up to 100,000 cells per operation. Appending rows does not expand named ranges, tables or formula ranges.

In v0.9.9, assigning a string to a non-formula error or ISO date cell converts it to text even when the displayed characters match. A literal replacement converts these cells only when their text changes. Check `before_type` and `after_type` with `--dry-run --show-changes`. For example, assigning the string `#N/A` to the corresponding error cell makes Excel treat it as ordinary text.

v0.9.9 preserves literal Excel identifiers such as `_x0030_x0031_` on write. In older files, repeated `_x005F_` escapes can give two different identifiers the same XML. SpanPaw keeps its previous non-overlapping interpretation in that case. Read the full cell with `read book.xlsx --cells A1` and check it against the source before editing such identifiers.

#### Still images

```powershell
'{"size":[320,180],"background":"#f5f4fb"}' | & $sp write tile.png --json -
'{"crop":[10,10,200,120],"rotate":90,"max_edge":160,"rects":[[0,0,30,16,"#2c416a"]]}' |
  & $sp edit tile.png --json - --output crop.webp --dry-run
```

PNG, JPEG, WebP, BMP and still GIF use the top-left of the EXIF-oriented image as the origin. Operations run in order. Crop with `[x,y,width,height]`, rotate clockwise by `90/180/270`, flip `horizontal/vertical`, resize and paint. Choose exact `resize:[width,height]` or proportional downscaling with `max_edge`. `rects` are applied in order using `#RRGGBB` or `#RRGGBBAA`. The default canvas is white.

The output extension determines encoding. JPEG `quality` accepts 1 to 100 and defaults to 90. JPEG is lossy and GIF has a limited palette. No direct conversion of transparent pixels to JPEG or partially transparent pixels to GIF. Animated files and channels above 8 bits are unsupported. Re-encoding drops embedded EXIF, thumbnails and color profiles. Limits are 16,384 pixels per side, 16,777,216 pixels total, 1,024 rectangles and 64 KiB of image instructions.

#### Archives

```powershell
& $sp inspect examples/incident.zip --member reports/traffic.xlsx --edit-hints
& $sp edit examples/incident.zip --member reports/traffic.xlsx --cells C22 --json 200 --output checked.zip --dry-run
& $sp edit examples/traffic.jsonl.gz --where 'request === 20' --path /http/status --json 200 --output checked.jsonl.gz --dry-run
```

- Specify the exact relative ZIP name with `--member` and forward slashes. `write --member` sets the **destination** entry. With `--from`, it puts the source file’s bytes into that entry. To read a source entry, use `read ARCHIVE --member NAME`. A new ZIP contains one entry. `--mode append` adds a new name only. With `--member`, `--mode replace` replaces an existing entry only. `edit` can target text, fields, JSON, Office files or still images one archive level deep. Unsafe paths, duplicates, symlinks and encrypted members are blocked.
- Rewritten ZIP entries and Office parts keep comment text, compression method, valid ZIP modification times, the originating platform, directory flags and ordinary permissions for regular files and directories. Special Unix permission bits are cleared. Legacy names may become UTF-8 and custom extra fields may be lost. Save a separate copy if the original container bytes matter.
- For `.gz`, text writes and logical edits address the expanded data. `write --from` copies source bytes verbatim by default. To compress the input also give the uncompressed name, as in `write report.txt.gz --member report.txt --from report.txt`. Append rebuilds one gzip stream and does not preserve the old gzip headers. When an edit saves `a.txt.gz` as `b.txt.gz`, the preview and commit keep `member:"a.txt"` for the input and add `output_member:"b.txt"`. To reopen the copy, omit `--member` or use its output name. Omit `--member` when targeting outer bytes with `--bytes`.
- `offset_basis:"member"` indicates member-relative coordinates. An edit accepts the outer version or the most recent read version for this exact member. The backup and the commit receipt's `version` refer to the entire archive. Other entries retain their contents while the archive itself is rebuilt. `--max-scan-bytes` covers the archive and the member's expanded bytes.
- If the scan cap stops a ZIP or gzip count before the member version is known, the result has `state:"partial"` and `version:null`. A ZIP name search uses the version of the archive itself.
- Each native input, output and expanded member is limited to 32 MiB. Office XML has a 32 MiB per-part and 64 MiB aggregate cap. These tools cannot guarantee erasure. Old content may survive in other parts, shared strings, comments or backups.
- In a portable kit run `python -B tools/check_document_edits.py $sp`. Install python-docx, openpyxl, python-pptx, pypdf, pypdfium2 and Pillow and add `--independent` to verify parsing, formulas, pixels and unchanged PDF page rendering.

<a id="mcp"></a>

## MCP setup

### First MCP call

- Read the server instructions and tool list. Use granted tools with paths relative to the granted directory. Prefer one direct call for one task. The read-only default lists five tools. `sample` and `next` are CLI commands.
- For independent paths with shared options, pass a `resource` array to `io_inspect`, `io_read` or `io_search`. Check every state. Resume an unfinished item using its individual path and `cursor`.
- The server exposes `io_pipeline` only when included in `--tools` with the necessary operations and their grants. On failure check `failed` and `committed`. Earlier writes remain in place.

**Installed the desktop bundle?** It reads only the folder you selected. For clients that use `mcpServers`, run the following command in the folder containing `spanpaw.exe` and `examples`.

```powershell
.\spanpaw.exe mcp --root examples --print-config
```

Merge the generated `spanpaw` entry into your client's existing `mcpServers` configuration. The command checks the directory and prints JSON with absolute paths for this installation. The client may start in another working directory. Absolute paths identify the intended executable and allowed read root independently of that directory. Keep this output local. Share the relative command instead. It leaves your settings untouched. Run it again if you move the files. On macOS and Linux, use `./target/release/spanpaw mcp --root examples --print-config`.

The default configuration exposes five read-only tools. Choose only folders and fields you want to share with the client. We verified MCP `2026-07-28` discovery and the `2025-11-25` handshake with the official Python clients.

`--print-config --client codex` emits [Codex TOML](https://developers.openai.com/codex/config-reference). `--client vscode` emits [VS Code servers](https://code.visualstudio.com/docs/agents/reference/mcp-configuration) and `--client claude` emits [Claude mcpServers](https://code.claude.com/docs/en/mcp). The command only prints settings.

The portable ZIP includes `.agents/skills/query-local-files` for Codex project discovery and a visible `skills` directory for manual installation. Only use a trusted copy. From the unpacked kit, `python -B tools/check_codex.py .` verifies discovery in a temporary project with isolated settings. It needs Python 3.11+ and a local Codex CLI. It does not send a model turn.

For a manual install or upgrade, copy the **entire** `skills/query-local-files/` directory into the project's `.agents/skills/`. Keep `agents/` and `references/`. Replacing the binary alone leaves a manually installed skill unchanged. The skill loads [reading and evidence](../skills/query-local-files/references/reading.md) and [writing and recovery](../skills/query-local-files/references/writing.md) on demand. It grants no write permission.

From the portable kit run `python -B tools/check_skill.py ./spanpaw` (Windows `python -B tools/check_skill.py .\spanpaw.exe`). It runs the skill's JSON examples via MCP on disposable files and checks pagination, saved copies and recovery. With an edit grant, try “`$query-local-files` Preview changing Requests!C22 in incident.zip under examples to the number 200. Report the old value and formula count. Do not save.”

**Test edits in the portable kit.** Run `python -B tools/check_codex.py . --exercise-edits` in the extracted kit. The local Codex CLI copies a log, previews and edits record 21, verifies refusal of an out-of-scope target, a changed plan and a stale version, then restores all 1,286 bytes. The grant covers a disposable output directory. This uses isolated client settings and sends no model turn.

Add `--exercise` to call all five read-only tools explicitly through Codex in an ephemeral read-only thread. This checks full source, PDF, Word, full and preview images, Excel, slides, archives, 13 locations across five files and three changed byte positions. The 24 requests contain six 5xx errors. There is no model turn. Model tool choice remains untested.

In the v0.10.0 kit, `python -B tools/check_codex.py . --exercise --exercise-edits --structured-only` also checks the line anchor, all 24 packed records, approval without resending two changes, full readback and `PLAN_EXPIRED` on a second attempt. This profile uses `structuredContent` for data and still receives image blocks. The tests run in an isolated project.

**Read-only counts and scan limits.** In the extracted v0.10.0 kit, run `python -B tools/check_codex.py . --exercise-counts --structured-only` on its own. The test exposes only `query,pipeline`. Codex compares a direct query with the [overlapping counts](../examples/overlapping-counts.json) and checks exact totals of 6, 2 and 1 on one version. With allowance for two steps the third must return `SCAN_LIMIT`, `state:partial`, `completed:2` and an empty `committed` array. The client uses an isolated project without sending a model turn.

The same check also verifies `source_ref` and counts across JSONL, gzip, XLSX and a worksheet inside a ZIP through Codex. The separate `--exercise` profile follows the reported `packed_views` to retrieve workbook row 22.

`--tools inspect,query` restricts both listing and dispatch. With an explicit list, pair `--write-root` with `write` or `edit`. The `edit` tool also requires `--allow-edit`. Enable `--structured-only` only for clients that consume `structuredContent` directly. This omits the text copy. An image block still travels in `content`. The default includes [compatibility text](https://modelcontextprotocol.io/specification/2025-11-25/server/tools).

```json
{"name":"io_query","arguments":{"resource":"traffic.jsonl","where":["/http/status >= 500"],"pointers":true,"count_by":"service","limit":2,"compact":true}}
```

The default read-only profile can run this query. Expect six failures, three for `api`, two for `worker` and one in `other`. The following `io_read` uses `range` to request lines 3–5.

```json
{"name":"io_read","arguments":{"resource":"build.log","view":"lines","range":{"first":3,"last":5},"max_bytes":512}}
```

The three lines include `error[E0308]` on line 4. MCP requires paths relative to the read root and rejects `-`.

Read `structuredContent` when available. The compatibility text block contains the same compact JSON. The budget covers one SpanPaw payload. MCP framing and the duplicate text block consume additional context. For `io_query`, use arguments such as `"where":[{"field":"ms","op":">=","value":200}],"select":["service","ms"]`.

### Limit what the client loads

Choose one configuration. The first is read-only. The second enables only `io_edit` and needs an existing approved `examples/out` directory. Either command prints settings without changing them. Replace the sample paths before use. Omit `--structured-only` if the client relies on text blocks.

```powershell
.\spanpaw.exe mcp --root examples --tools read,search --structured-only --print-config --client codex
.\spanpaw.exe mcp --root examples --write-root out --allow-edit --tools edit --structured-only --print-config --client codex
```

`--tools` limits the advertised and callable tools. `--structured-only` drops the duplicate JSON text block for clients that consume `structuredContent`. It leaves the tool list unchanged. See [measured costs](benchmarks.md). Check `isError` first. When the budget cannot fit a structured error, the reply may contain only `content[0].text` (for example, `BUDGET_TOO_SMALL`).

### Create a copy under an approved folder

This is a separate configuration. With permission, prepare an empty `examples/out` directory. The command only prints settings. Merge the result into the client, restart the server and check that it lists `io_query` and `io_write`. This profile only permits new outputs under `out`.

```powershell
.\spanpaw.exe mcp --root examples --write-root out --tools query,write --print-config
```

One call can deliver a failed record. Expect `matches=1`, `committed=true` and `bytes_written=380`. The copy keeps every field.

```json
{"name":"io_write","arguments":{"resource":"out/failed.txt","from":"jobs.csv","where":["status = failed"],"report_fields":["job","code"]}}
```

To review a selection before exporting, use `offsets:true` and project the ID. This query finds `run=a18` in record 2, spanning two lines at `[34, 91)`.

```json
{"name":"io_query","arguments":{"resource":"events.csv","where":["stage = build"],"select":["run"],"offsets":true,"max_bytes":512}}
```

After approval to save the whole record, replace `<query.version>` with the returned `structuredContent.version`. Derive both the range and the length from the same response. These values only apply to the bundled `events.csv`.

```json
{"name":"io_write","arguments":{"resource":"out/selected.csv","from":"events.csv","bytes":"34:91","if_source_version":"<query.version>","expect_bytes":57}}
```

The copy contains 57 bytes without a header. On `VERSION_CONFLICT`, repeat the query and check the selection before using a new version.

Decoded inline input is limited to 64 KiB. Use `from` to copy larger inputs locally.

### Allow edits in a specific directory

Without a write root MCP is read-only. `--write-root out` alone allows `io_write` to create files and directories. Adding `--allow-edit` permits append and replace via `io_write` and makes `io_edit` available. The following example assumes `examples/out` exists, limits the tools to inspection and editing, and prints configuration to the terminal.

```powershell
.\spanpaw.exe mcp --root examples --write-root out --allow-edit --tools inspect,edit --print-config
```

This is a separate editing profile. It exposes only `io_inspect` and `io_edit`. Use the creation profile above for exports. Confirm permission to view the original value before this preview.

```json
{"name":"io_edit","arguments":{"resource":"jobs.csv","where":["job = build-cli"],"field":"status","text":"reviewed","output":"out/reviewed.csv","dry_run":true,"show_changes":true}}
```

Expect `failed` to become `reviewed` in record 2, with `bytes_written=0`. No `out/reviewed.csv` exists yet. Stop here for a preview-only request.

After review, keep `resource`, `output`, the condition and the replacement. Remove `dry_run` and `show_changes` and send the returned `plan` as `if_plan`. A source can be anywhere under the read root. Saved copies, backups and any target modified in place must be under the write root. Each call edits one file. Supply a JSON array directly in `edits` for batches. The inline limit is 64 KiB of edit strings, or the replacement value for a record edit. The MCPB remains read-only.

**Repeated access.** For files at least 1 MiB in size, a resident server can remember verified line or record positions in memory. A later range read in the same session can seek near that position. File contents are never stored in this index. Each operation reopens the source and checks the version. Physical lines, CSV, TSV, JSONL and encodings are tracked separately. The server retains up to eight indexes of 2048 positions each, at most 256 KiB of coordinates in total. Closing the server clears them.

The first scan still pays for reading the data. Repeating a search can require another full scan. CLI calls, streams, cursor resumes and reads with `max_scan_bytes` bypass the index. A line transfer can reuse it only with `if_source_version`. For a known byte interval, use `bytes` directly.

The [command and option reference](#option-reference) maps CLI commands to MCP tools and their grants.

### Read a configuration while a scan is running

For a read-only server running v0.8.0 or later with a client that matches replies by JSON-RPC `id`, run the following in the portable directory.

```powershell
.\spanpaw.exe mcp --root examples --tools inspect,read,search,query,pipeline --parallel-reads --print-config
```

The command prints a launch configuration. Omit `--print-config` to serve stdio. Submit independent calls without waiting between them. For example, request an exact `io_search` count on `build.log` and send `io_read` with `{"resource":"settings.json","full":true}` immediately. Either response may arrive first. Wait for a prerequisite before issuing a dependent call.

- This profile adds one independent read to the ordinary session. It accepts shallow single-path `io_inspect` and plain single-path `io_read` with `full`, `lines` or `bytes` and a reply cap up to 64 KiB. A small reply can still require a long scan. The flag gives no latency guarantee. In v0.9.5 that includes an eligible line selection with `packed:true`, for example `{"resource":"build.log","lines":"2-4","packed":true,"compact":true}`.
- The regular worker keeps queries, searches, multi-file batches, documents and plans in order. It can have one message waiting. Extra work can block input until a slot opens. Results are whole JSON lines. Normal EOF drains accepted work.
- The default server remains ordered. This mode cannot be combined with `--write-root` or `--allow-edit`. [Independent counts inside a plan](pipeline.md#shared-counts) can overlap without this switch. Results, failures and commits follow plan order. The server does not add a cancellation API or create a shared snapshot across requests. [Timing and raw results](benchmarks.md#overlap)

<a id="states"></a>

## States and recovery

| State | CLI exit | Action |
| --- | --- | --- |
| `done` | 0 | Check `count` for totals, `missing` and `other` for rankings. A first match cannot prove uniqueness |
| `more` | 0 | Resume with `next`. |
| `error` | 2 / 3 / 4 | Check fields or budget, input or access, then version, destination or expected matches |
| `partial` | 5 | Incomplete read or output. Check `bytes_written` when present and restart from a stable source if necessary. |
| `unknown` | 6 | Inspect the target. On `VERIFY_FAILED` with `committed:true`, the result has already been published. |

Tight error budgets prioritize status, bytes written or commit information for incomplete writes and unknown commits. If even a minimal receipt cannot fit, the CLI reports on stderr and preserves exit 5 or 6. Check the receiver before retrying. MCP sets `isError` for errors, partial results and uncertain commits.

Use trusted local roots. Checks reject traversal, symlinks, Windows reparse points, device names and alternate data streams. Versions use file identity, length and modification time. Changes preserving this metadata may go undetected. Path checks cannot replace OS isolation. Treat file contents as untrusted data. Remote locators return `UNSUPPORTED`. Legacy `.doc`, `.xls` and `.ppt` files support byte reads, comparisons and copies.

<a id="option-reference"></a>

## Command and option reference

The binary supplies the command list. MCP discovery supplies the field names. Accepted options still depend on the format, view, permissions and parameter combination. Use `spanpaw help query` or another command page for examples.

- CLI operations take paths. MCP uses a root-relative `resource`, plus `other` for a comparison. Inspect, read and search accept 1–64 independent paths with shared options.
- MCP has no separate sample or next tool. Use `io_read` with `limit` for a short read. Continue on the original tool with `cursor`. Some MCP views also accept a `range` object.
- A dash means there is no matching MCP argument. Server startup switches belong in the client configuration. Creation, edits and plans have separate tool and grant checks.
- v0.8.0 adds `pipeline` and `mcp --parallel-reads`. CLI plans use `--file` or `--stdin`. MCP `io_pipeline` accepts `steps` and optional `return` directly. [Steps and limits](pipeline.md)
- v0.9.0 adds `packed` to line and record pages and `replace`, `compact` and `verify` to edits. `io_edit` advertises `reuse` with caching enabled. Since v0.9.8, `io_pipeline` with edit permission can also [reuse a group preview](pipeline.md#group-reuse).
- `inspect` has no `--compact`. Check `truncated` on field discovery. To retrieve a value, use `read --path` or a position. Group disjoint changes in `edits` relative to the same original.

<!-- spanpaw:options -->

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

### Discover and read

| CLI option | Commands | MCP field | Usage |
| --- | --- | --- | --- |
| `--root` | Global | — | Restrict local paths. Required when starting MCP |
| `--as` | inspect, sample, read, search, query, write, edit | `as` | Override detection. Query accepts csv, tsv, jsonl or json |
| `--encoding` | inspect, sample, read, search, query, diff, write, edit | `encoding` | Set text encoding. Give the byte order for BOM-less UTF-16 |
| `--delimiter` | inspect, sample, read, search, query, write, edit | `delimiter` | Single-character CSV or TSV delimiter |
| `--no-header` | inspect, sample, read, search, query, write, edit | `no_header` | Treat row one as data. Columns start at col1 |
| `--bom-as-data` | inspect, sample, read, search, query, write | `bom_as_data` | Preserve literal BOM bytes per receipt. Use no_header for tables or read --full --as text for plain text |
| `--member` | inspect, sample, read, search, query, write, edit | `member` | ZIP entry or gzip name. For write, this selects the destination. Read and edit offsets use the expanded data |
| `--sheet` | inspect, sample, read, search, query, write, edit | `sheet` | Worksheet name. Defaults to the first visible sheet. Use --sheet to query a single workbook in a ZIP |
| `--fields` | inspect | `fields` | Discover column names, JSON paths and types. Check coverage |
| `--sample-rows` | inspect | `sample_rows` | Sample 1–1000 JSONL rows to discover fields. Default 32 |
| `--capabilities` | inspect | `capabilities` | List candidate operations and limits for this format and tool access |
| `--edit-hints` | inspect | `edit_hints` | Get a preview template when editing is allowed |
| `--view` | sample, read, search, query, diff | `view` | Pick a supported view such as entries, sheets or bytes |
| `--since` | read | `since` | Poll an append-only file from start, end or a checkpoint. Reuse checkpoint as since |
| `--full` | read | `full` | Read the entire source in pages. Join text or decode Base64 page by page |
| `--max-edge` | read | `max_edge` | Limit the preview to 1–8192 pixels on the long edge and strip metadata |
| `--ocr` | read | `ocr` | Opt into local image or PDF OCR, up to eight pages per call |

### Positions and filters

| CLI option | Commands | MCP field | Usage |
| --- | --- | --- | --- |
| `--bytes` | sample, read, diff, write, edit | `bytes` | Zero-based START:END bytes, end excluded |
| `--lines` | sample, read, search, diff, write, edit, pipeline | `lines` | One-based inclusive lines. With old/new or replace, limit matches to those lines |
| `--rows` | sample, read, search, query, write | `rows` | Select records. Check headers, embedded line breaks and worksheet coordinates |
| `--pages` | read, edit | `pages` | PDF pages starting at 1 |
| `--paragraphs` | read, edit | `paragraphs` | Word body paragraphs starting at 1 |
| `--slides` | read, search, edit | `slides` | Slides in presentation order, starting at 1 |
| `--cells` | read, search, edit | `cells` | Read or search Requests!C22 or A1:D8. For edits use an A1 range and pass the sheet separately |
| `--path` | sample, read, write, edit | `path` | Select a value by JSON Pointer. Escape a slash inside a key as ~1 |
| `--array` | query, write, edit | `array` | Pointer to an array of objects. Defaults to the root array |
| `--pointers` | query, write, edit | `pointers` | Interpret JSON field selectors as pointers. Dots stay literal |
| `--contains` | search, write | `contains` | Literal text. Use -e or --contains for search. ZIP searches default to entry names (names_only) |
| `--glob` | search | `glob` | Use -g to search text files under one directory. Use / in patterns. Skip dot entries, links and local ignores |
| `--where` | query, write, edit | `where` | All conditions must hold. === and !== check types in JSON, JSONL and XLSX queries. io_query accepts one string or an array |
| `--select` | query | `select` | Select columns. Use commas in the CLI and an array of exact names in MCP. Spaces are significant |
| `--count` | search, query | `count` | Count matching lines or records once each. Check exact before reporting a total |
| `--count-by` | query | `count_by` | Rank values by frequency. Check missing and other |
| `--first` | search, query | `first` | Stop at the first match. This does not prove uniqueness |
| `--reverse` | read, search | `reverse` | Read physical lines from the end, starting at 1 |
| `--snippet` | search | `snippet` | Keep the requested number of characters around the first hit |
| `--context` | search | `context` | Use -C to include 1–50 lines on each side of each hit in file order. Add first for a single hit |

### Responses, pagination and budgets

| CLI option | Commands | MCP field | Usage |
| --- | --- | --- | --- |
| `--offsets` | sample, read, search, query | `offsets` | Include source spans where available. Lines and records include terminators |
| `--locations` | search, query | `locations` | Return positions without values |
| `--packed` | read, search, query, diff | `packed` | Forward lines start at first_line. Hits, records, reverse and offsets use arrays in columns order. Byte diffs group sparse changes by absolute offset |
| `--compact` | inspect, sample, read, search, query, diff, edit, pipeline | `compact` | Keep positions and continuation. Inspect keeps versions. Pipeline counts may share metadata via source_ref |
| `--limit` | sample, read, search, query, diff, next | `limit` | Cap page items or displayed groups. Defaults depend on the operation |
| `--max-bytes` | inspect, sample, read, search, query, diff, write, edit, next, pipeline, status | `max_bytes` | Cap UTF-8 bytes of one JSON reply, including the final newline |
| `--max-tokens` | inspect, sample, read, search, query, diff, write, edit, next, pipeline, status | `max_tokens` | Limit one reply using o200k_base. Protocol framing costs extra |
| `--max-scan-bytes` | inspect, sample, read, search, query, diff, write, edit, next, pipeline | `max_scan_bytes` | Cap input scanning. Check for a partial result or an operation error |
| `--cursor` | sample, read, search, query, diff | `cursor` | Pass back next with the same selection |
| `--save-next` | sample, read, search, query, diff, next | — | Save a continuation in a trusted bookmark file |

### Save and edit

| CLI option | Commands | MCP field | Usage |
| --- | --- | --- | --- |
| `--kind` | write | `kind` | Create a file or directory. Defaults to file |
| `--strategy` | write | `strategy` | Append defaults to staged. Direct requires a version, checks the new range and may write partially |
| `--mode` | write | `mode` | Default create. Append and replace require edit permission and a guard |
| `--from` | write | `from` | Source path for a copy of raw ranges or complete matching records |
| `--include-header` | write | `include_header` | Include the original CSV or TSV header with selected records |
| `--report-fields` | write | `report_fields` | Project one match into the receipt. The saved record keeps all fields |
| `--all-matches` | write, edit, pipeline | `all_matches` | Copy all matches or preview every literal replacement. Each old value must match. Edits require an approved plan |
| `--text` | write, edit | `text` | Supply text, including a literal string cell |
| `--json` | write, edit | `json` | JSON source for typed values, matrices or image operations. Send a string in MCP |
| `--base64` | write, edit | `base64` | Provide raw bytes as standard padded Base64 |
| `--bom` | write | `bom` | Add a byte order mark when creating or replacing text |
| `--field` | edit | `field` | Change one CSV or TSV column with where. Use a nonblank name |
| `--replace` | edit, pipeline | `replace` | Pass 1–64 OLD NEW pairs. Each matches once per original by default. No overlap. Use a list of pairs over MCP |
| `--old` | edit | `old` | Require a nonempty literal, unique by default |
| `--new` | edit | `new` | Replace old. An empty string removes the match |
| `--insert` | edit | `insert` | Insert before or after a line range or a Word paragraph |
| `--delete` | edit | `delete` | Remove lines or bytes, or clear cells |
| `--edits` | edit | `edits` | Disjoint edits on one original. Up to 64 operations or 4096 byte ranges |
| `--output` | edit | `output` | Save to an unused path and preserve the source |
| `--receipt` | write | — | With raw stdout, send the success receipt to stderr |

### Write guards

| CLI option | Commands | MCP field | Usage |
| --- | --- | --- | --- |
| `--dry-run` | write, edit, pipeline | `dry_run` | Preview without committing. Keep plan for review. On a pipeline, preview independent edits together |
| `--summary` | pipeline | `summary` | Group review only. Preview paths, counts, change flags and intended backups without samples or positions. Check versions and readback on commit |
| `--show-changes` | edit, pipeline | `show_changes` | Include before and after snippets in a preview. Values may be sensitive |
| `--if-plan` | write, edit, pipeline | `if_plan` | Apply the reviewed plan with identical paths, selectors and guards. Group approval rechecks all inputs first |
| — | io_edit | `reuse` | MCP only. Opt in on preview to keep arguments in memory for 5 minutes. After approval repeat the paths with reuse and if_plan once |
| — | io_pipeline | `reuse` | MCP group review only. Opt in twice. On approval repeat each id, op, resource and any backup in order without the edit text |
| `--verify` | edit | `verify` | With if-plan, reopen the full result and verify its bytes. Check both committed and verified |
| `--if-version` | write, edit | `if_version` | Require the expected version of the file being changed |
| `--if-source-version` | write | `if_source_version` | Guard a copy against stale source positions |
| `--expect-bytes` | write, edit | `expect_bytes` | Require the expected final byte count |
| `--expect-matches` | write, edit | `expect_matches` | Require an exact match count, default 1. Edit accepts 1–4,096. Filtered export accepts any positive count within its scan limits |
| `--backup` | write, edit | `backup` | Preserve the original at an unused backup path |
| `--max-input-bytes` | write, edit | `max_input_bytes` | Limit incoming data or encoded edits separately from the reply |

### Recovery and retries (v0.9.7)

| CLI option | Commands | MCP field | Usage |
| --- | --- | --- | --- |
| `--receipt-dir` | write, edit, pipeline, status, mcp | — | Existing private directory separate from root. For MCP configure only at startup |
| `--idempotency-key` | write, edit, pipeline | `idempotency_key` | Use a unique key per mutation. Repeats return history. Pass the key positionally to status |
| `--check` | status | `check` | Check a target or backup with its original path spelling. Current evidence is separate from history |

### Pipelines and the MCP server

| CLI option | Commands | MCP field | Usage |
| --- | --- | --- | --- |
| `--file` | pipeline | — | Read a pipeline plan inside the root. For common replacements you can list the target paths instead |
| `--stdin` | pipeline | — | Read a plan from stdin. Excludes file, from-search and path lists |
| `--from-search` | pipeline | — | Use one complete directory search page from a JSON file or - with per-file versions. No cursor pages. Preview one replacement pair, exactly once per selected line |
| `--max-ranges` | pipeline | `max_ranges` | Plan-wide disjoint ranges. Default 262144, maximum 1048576 |
| `--write-root` | mcp | — | Enable creation under an existing granted subdirectory |
| `--allow-edit` | mcp | — | Enable guarded changes under write-root |
| `--tools` | mcp | — | Expose only the comma-separated tools. Explicitly opt into pipeline |
| `--structured-only` | mcp | — | Omit duplicate JSON text when the client reads structuredContent |
| `--parallel-reads` | mcp | — | Overlap independent small reads in a read-only session. Match IDs |
| `--print-config` | mcp | — | Print settings with local paths. Leaves client files untouched |
| `--client` | mcp | — | Choose the config format for codex, vscode or claude |

### Help

| CLI option | Commands | MCP field | Usage |
| --- | --- | --- | --- |
| `--help` | Global | — | Show full help for the selected command |
| `--version` | spanpaw | — | Print the executable version |
| `--agent` | help | — | Use after help. Try help --agent query --where for filters |

<!-- /spanpaw:options -->

## Performance and caching

**JSON array paging.** Reuse the same MCP session and the returned `next` token for pages of an ordinary JSON array. For local UTF-8 JSON files from 128 KiB to 32 MiB, the first page validates the document. The server remembers up to 64 issued continuation tokens with the array boundaries, file version and OS change time. It retains no array contents. Each continuation checks the request and reopened file. Unfiltered short pages estimate read-ahead from earlier rows. Longer records expand the window as needed. Unknown or evicted tokens, a fresh process, other encodings, archive members, aggregate queries, `max_scan_bytes` or an unavailable change indicator use the normal reader and its cursor checks. `SPANPAW_NO_CACHE=1` disables this optimization. An old version can produce a stale cursor error.

For independent reads specify 1–64 paths together. Eligible batches of eight or more paths prepare bounded pages on up to eight workers and assemble them in request order. Check each item's state within the shared budget. Dense UTF-8 JSONL counts and exports can use up to four workers for complete records in 4 MiB windows. Streams, early results and uncertain rows use the regular reader. MCP handles requests in order by default. See [overlapping read-only calls](#read-a-configuration-while-a-scan-is-running).

For multiple changes on a file, group disjoint coordinates in `edits` or `--edits -`. A reviewed plan stages the full result. The commit can stream the backup during the final content check. With `if_version`, when each replacement preserves its own byte width, SpanPaw checks the changed intervals and skips staging if every replacement already matches. The default `staged` strategy creates a complete sibling file, including for a nonempty append. Eligible range changes can clone unchanged blocks on supported filesystems. Reserve space for the full result. Only an explicit `--strategy direct` append writes directly to the end and can leave a partial append.

<a id="v070-checks"></a>

## Verify the 15 fixes in v0.7.0

Check `state` and `exact` first. Omission fields point to positions in the selection that need review in the original. A `partial` count reports only confirmed matches, with CLI exit 5. Check these fields even when the count is zero.

| Report | How to interpret the result |
| --- | --- |
| [#6](https://github.com/yiguoyi1/SpanPaw/issues/6) | **PDF encodings**　`ToUnicode` takes precedence. Marked content with `ActualText` contributes its replacement text once. That logical replacement cannot be edited as a paint operation. |
| [#7](https://github.com/yiguoyi1/SpanPaw/issues/7) | **PDF placement**　Positions, orientation and glyph widths inform line breaks and spaces across text objects. `12` above `34` remains separate. Adjacent `RESULT 12` and `48` on one line can match as a phrase. Small tracking gaps between Han characters and ASCII letters or digits in Word PDFs need no extra space. Typed spaces remain. Spacing depends on font metrics and positions, so check complex columns visually. |
| [#8](https://github.com/yiguoyi1/SpanPaw/issues/8) | **PDF forms**　Read visible text, choices and supported check states. Where a value is missing, the reader tries the appearance stream. `form_fields` counts fields read. Passwords stay out of the text. Check `form_omissions.pages` for unsupported visible fields. Form filling is unsupported. |
| [#9](https://github.com/yiguoyi1/SpanPaw/issues/9) | **Word symbols**　Read common Symbol and Wingdings characters. Unmapped symbols leave a U+FFFC placeholder. Check `symbol_omissions.paragraphs`. |
| [#10](https://github.com/yiguoyi1/SpanPaw/issues/10) | **Word pronunciation guides**　Read the base characters and skip phonetic annotations so a search for “长沙” can match the original word. |
| [#11](https://github.com/yiguoyi1/SpanPaw/issues/11) | **Excel numbers**　Long decimal and scientific floating-point values use a short round-tripping representation. Both `rate = 0.07` and `rate <= 0.07` match `7.0000000000000007E-2`. Integer literals and decimal comparisons for CSV and JSON retain their precision. |
| [#12](https://github.com/yiguoyi1/SpanPaw/issues/12) | **Excel chart sheets**　`read book.xlsx --view sheets` distinguishes `kind: worksheet` and `kind: chartsheet`. Reads and edits default to the first visible worksheet. Chart sheets can be listed but have no addressable cells. |
| [#13](https://github.com/yiguoyi1/SpanPaw/issues/13) | **Excel shared formulas**　Relative references shift to the requested cell. Absolute references stay fixed, even if you read only one cell in the filled range. Results use saved caches. Recalculate edits in a spreadsheet application. |
| [#14](https://github.com/yiguoyi1/SpanPaw/issues/14) | **Slide equations**　Read supported Office Math without duplicating the fallback layer. Check `math_omissions.slides` for slides that need review in the original. |
| [#15](https://github.com/yiguoyi1/SpanPaw/issues/15) | **ZIP names**　For unmarked entries, `name_encoding_inferred: true` signals a guess. For known GBK names, verify with `search pack.zip --view entries --encoding gbk --contains 报告 --count`. UTF-16 is unsupported for names. With `--member`, `--encoding` applies to the contents and can read UTF-16 text. |
| [#16](https://github.com/yiguoyi1/SpanPaw/issues/16) | **UTF-16 without a BOM**　Default text search flags NUL bytes. Specify `--encoding utf-16le` or `utf-16be` for a known byte order. Use explicit `--encoding utf-8` for intentional NULs in UTF-8. |
| [#17](https://github.com/yiguoyi1/SpanPaw/issues/17) | **GBK tables**　CSV and TSV field decoding errors suggest checking the encoding. Confirm it before adding `--encoding gbk`. The `--as csv` option selects a format only. |
| [#18](https://github.com/yiguoyi1/SpanPaw/issues/18) | **Leading hyphens**　Pass `--contains "--- FAIL"` or `--text "-5"` directly. For text identical to a switch use `--text=--dry-run`. Add a separate `--dry-run` for a preview. Use `-e -1.5` for a negative number, or `--replace -1.5 -20` for a pair. For other values that look like flags, use `--old=… --new=…` or explicit JSON steps. |
| [#19](https://github.com/yiguoyi1/SpanPaw/issues/19) | **Standard output**　`write - --from input.txt --lines 1 --encoding gbk --receipt` checks the receipt budget before writing any payload bytes. For other errors, check the receiver before retrying. A pipe cannot recall delivered bytes. |
| [#20](https://github.com/yiguoyi1/SpanPaw/issues/20) | **Windows OCR**　Word geometry helps join adjacent Han characters while retaining spaces between English words and wider column gaps. In `实验报告编号 73122` the Chinese phrase stays together. Results depend on image quality and installed languages. |

## Check units, identifiers and equations

v0.9.7 includes these v0.6.1 fixes. Read previously affected files again.

- **PDF** · For standard Type 1 Symbol with no encoding, Unicode map or font descriptor, the built-in map distinguishes `5 µm` from Latin `5 mm`. The fallback uses `µ` (U+00B5). An explicit mapping to `μ` (U+03BC) is preserved. Literal searches distinguish these two characters. An `exact` count covers the extracted text. Check critical quantities against the rendered page.
- **PDF forms** · Text follows `Do` calls in painting order, including nested and reused Form XObjects. A search for `1248` finds both a page with direct `RESULT 1248` text and a page that draws the same text in a form. Repeated calls on one page count once. Unused resources and image pixels are excluded. Per page, forms allow 32 levels of nesting, 16,384 invocations and 32 MiB of expanded content counted across calls. A cycle or limit error identifies the page.
- **Excel** · Search for the displayed ID `A_x0001_B`. Shared strings, inline strings and cached string formula results are decoded once per text element. The sequence `_x005F_x0001_` represents literal `_x0001_`. Formula expressions are preserved.
- **Word** · Paragraph tab stops control layout. Only tabs in the text, including leading and positional tabs, contribute tab characters. Search for a tab to find the paragraphs that contain one.
- **Word equations** · Native Office Math (OMML) text in the main story retains `37.5±0.08 mg/L` and `p<0.001`. Common fractions and scripts use `(12)/(34)`, `(x)^(2)` and `(A)_(9)` without evaluation. Unsupported structures such as matrices and unbarred stacks replace the affected equation with the Unicode object placeholder U+FFFC. This keeps surrounding digits separate.

An item with `math_omitted:true` needs review in the original document. `math_omissions.total` counts affected paragraphs in the remaining selection from the current cursor. `math_omissions.paragraphs` lists the first eight at most. Multiple omissions in one paragraph count once. Check this field even on an empty search. Affected search counts return `state=partial` and `exact=false` (CLI exit 5). Report only the matches observed. Use `read file.docx --paragraphs 4` to see paragraph 4 in context and open the original document to verify its equations.

## Migrating from AgentIO 0.3.1

The command changed from `aio` to `spanpaw`, or `spanpaw.exe` on Windows. Run `.\spanpaw.exe mcp --root examples --print-config --client codex` next to the new executable, substituting your authorized read root for `examples`. Replace this project's `agentio` entry with the generated `spanpaw` entry, leaving other services in place. If you restricted the tool list, pass the same `--tools` argument when generating the new configuration. Check the write scope before restarting your client. Tool names such as `io_read` and `io_query` stay the same.

Under the same root with the same selection and unchanged source, `.\spanpaw.exe next page2.aio` can resume a 0.3.1 bookmark. New bookmarks use the `spanpaw_page` marker. We suggest the filename `page2.spanpaw`. Older binaries cannot load the new format. Restart the original selection if you get `STALE_CURSOR`.
