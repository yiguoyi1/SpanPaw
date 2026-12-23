# SpanPaw 0.6.1 user guide

[简体中文](guide.zh-CN.md) · [Project home](../README.en.md) · [Tool comparisons](tool-comparison.md)

A shared Rust core handles local files, directories and standard streams. The CLI runs one operation per invocation. The MCP server handles requests sequentially in a resident process. The executable needs no model key, external service or Python installation.

## Check units, identifiers and equations

The [v0.6.1 preview](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.6.1) includes these fixes. Run `spanpaw --version` and check for `spanpaw 0.6.1`. Update the MCP executable path or reinstall the MCPB, then restart the server. Read affected documents again.

- **PDF** · For standard Type 1 Symbol with no encoding, Unicode map or font descriptor, the built-in map distinguishes `5 µm` from Latin `5 mm`. The fallback uses `µ` (U+00B5). An explicit mapping to `μ` (U+03BC) is preserved. Literal searches distinguish these two characters. An `exact` count covers the extracted text. Check critical quantities against the rendered page.
- **PDF forms** · Text follows `Do` calls in painting order, including nested and reused Form XObjects. A search for `1248` finds both a page with direct `RESULT 1248` text and a page that draws the same text in a form. Repeated calls on one page count once. Unused resources and image pixels are excluded. Per page, forms allow 32 levels of nesting, 16,384 invocations and 32 MiB of expanded content counted across calls. A cycle or limit error identifies the page.
- **Excel** · Search for the displayed ID `A_x0001_B`. Shared strings, inline strings and cached string formula results are decoded once per text element. The sequence `_x005F_x0001_` represents literal `_x0001_`. Formula expressions are preserved.
- **Word** · Paragraph tab stops control layout. Only tabs in the text, including leading and positional tabs, contribute tab characters. Search for a tab to find the paragraphs that contain one.
- **Word equations** · Native Office Math (OMML) text in the main story retains `37.5±0.08 mg/L` and `p<0.001`. Common fractions and scripts use `(12)/(34)`, `(x)^(2)` and `(A)_(9)` without evaluation. Unsupported structures such as matrices and unbarred stacks replace the affected equation with the Unicode object placeholder U+FFFC. This keeps surrounding digits separate.

An item with `math_omitted:true` needs review in the original document. `math_omissions.total` counts affected paragraphs in the remaining selection from the current cursor. `math_omissions.paragraphs` lists the first eight at most. Multiple omissions in one paragraph count once. Check this field even on an empty search. Affected search counts return `state=partial` and `exact=false` (CLI exit 5). Report only the matches observed. Use `read file.docx --paragraphs 4` to see paragraph 4 in context and open the original document to verify its equations.

## Migrating from AgentIO 0.3.1

The command changed from `aio` to `spanpaw`, or `spanpaw.exe` on Windows. Run `.\spanpaw.exe mcp --root examples --print-config --client codex` next to the new executable, substituting your authorized read root for `examples`. Replace this project's `agentio` entry with the generated `spanpaw` entry, leaving other services in place. If you restricted the tool list, pass the same `--tools` argument when generating the new configuration. Check the write scope before restarting your client. Tool names such as `io_read` and `io_query` stay the same.

Under the same root with the same selection and unchanged source, `.\spanpaw.exe next page2.aio` can resume a 0.3.1 bookmark. New bookmarks use the `spanpaw_page` marker. We suggest the filename `page2.spanpaw`. Older binaries cannot load the new format. Restart the original selection if you get `STALE_CURSOR`.

## First run

Open PowerShell in the directory containing `spanpaw.exe` and `examples`. Paths below are relative to that directory.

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

```powershell
$src = .\spanpaw.exe inspect examples/build.log | ConvertFrom-Json
.\spanpaw.exe write incident --kind directory
.\spanpaw.exe write incident/context.log --from examples/build.log --lines 3-5 --if-source-version $src.version
.\spanpaw.exe write incident/diagnostic.bin --from examples/diagnostic.bin --expect-bytes 20
```

Each create operation commits separately. Use a fresh destination to repeat the example. An existing destination returns `EXISTS`. If the observed log version changes before the context copy, the version guard stops the operation.

## Select a resource and position

Choose a root with `--root DIR`. The CLI also accepts absolute paths inside the root. A lone `-` means a standard stream. Use `./-` for a file named with a single hyphen. `inspect -` does not consume input.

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

```powershell
.\spanpaw.exe read examples/settings.json --path /paths/reports~1daily
.\spanpaw.exe sample examples/traces.jsonl --limit 2
.\spanpaw.exe query examples/metrics.csv --where 'p95_ms >= 200' --where 'region = ap' --select name,p95_ms
.\spanpaw.exe search examples/metrics.csv --view records --contains 'index, compact'
.\spanpaw.exe diff examples/old.conf examples/new.conf --view lines
```

- `sample` previews the first items in order. For plain text, `search` matches a case-sensitive literal per line by default. Record search checks decoded field values.
- `query` accepts XLSX, CSV, TSV, JSONL objects and regular JSON arrays of objects. All `--where` conditions must pass before `--select` picks the output fields. When present, CSV and TSV column names must be unique and nonempty. Each JSONL record must be valid JSON.
- `diff` compares matching positions, using bytes by default. An inserted line can shift every later match. The lines view treats LF and CRLF as equivalent. Byte differences use `left_b64` and `right_b64`. Comparing one byte present on both sides costs two scan bytes. All fragments of a run keep the same range. A smaller scan allowance can return `partial` if it cannot reread the run. Restart an in-progress byte diff fragment from 0.3.0 because its cursor lacks the run length.
- Use `diff a.bin b.bin --packed --compact` for scattered byte changes. Decode the two Base64 strings and pair their bytes by index with the absolute zero-based positions in `at.offsets`. For example, `[0,2,4]` names exactly three changed bytes. Contiguous changes and a missing side at EOF still use half-open `at.start` and `at.end`. Reassemble fragments first. Keep `--packed` when resuming.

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

**Read pages or paragraphs.** `read`, `sample` and `search` default to `pages` for `.pdf` and `paragraphs` for `.docx`. Choose `--view pages` or `--view paragraphs` explicitly, or read a one-based inclusive range as shown above. `search --count` counts matching pages or paragraphs once each, even when there are multiple hits inside one. Logical positions have no byte offsets in the container. Omit `--offsets`. For all extractable text omit the range and follow each cursor until `done`. A `--full` read of a PDF or DOCX returns the original binary file.

- `text_only:true` describes the scope. `page_count` reports PDF pages. `no_text:true` marks a page with no extracted text. On counts and empty searches, check `pages_without_text` for gaps in coverage. Scans, font mappings and column layouts can affect the result. A search with no hits may still warrant OCR or a visual check.
- Word reads the main story in `word/document.xml`, including empty paragraphs and paragraphs inside table cells in document order. Check `story:"main"` and `paragraph_count`. Headers, footers, comments, text boxes and deleted content are excluded. No Word process or macro runs.
- Each PDF, DOCX and decompressed main XML part is limited to 32 MiB. Text is limited to 8 MiB per page or paragraph. The limits are 10,000 pages or 200,000 paragraphs. Use dedicated tools for encrypted documents, legacy `.doc` and precise layout. A single page request still parses the container. Use OS isolation for untrusted documents.

**Send the original image on request.** `inspect` reads JPEG, PNG, GIF, WebP and BMP headers for format, MIME type and stored dimensions. It skips pixel validation and EXIF rotation. Use `read FILE --view image` for authorized vision tasks. The CLI returns `data_b64` once. MCP places one image block in `content` and metadata in `structuredContent`. The client and model must support the format. Originals can include location data. This mode preserves the original bytes. The image limit is 64 megapixels. The default 4 MiB cap includes the Base64, CLI JSON and newline. Oversized images fail without sending a partial picture. An explicit token limit also measures that JSON. Vision models account for image tokens separately.

**Control vision input.** `read photo.jpg --max-edge 480` applies orientation, strips metadata and returns a still preview no larger than 480 pixels on its long edge. The range is 1–8192. Images never upscale and can shrink further to fit. Check `width`, `height` and `image_bytes` for the delivered image and `source_width`, `source_height` and `size_bytes` for the original. Preview sources are capped at 32 MiB. On failure check dimensions and reply limits before sharing anything larger.

**Recognize a scan.** Request `read photo.jpg --ocr` or `read scan.pdf --ocr --pages 2-4` explicitly. Results carry `engine`, `language` and page numbers. Each call processes up to eight pages. Keep the original range and pass back `next` to continue. OCR can miss or misread text and change reading order. An empty result cannot establish that the image has no text.

- Windows defaults to OS OCR and PDF rendering. Set `SPANPAW_OCR_LANG` to an installed language such as `zh-Hans-CN` if needed. Install missing language packs or select an available language.
- To use local Tesseract, set `SPANPAW_TESSERACT` to a trusted absolute local executable path. For PDF also set `SPANPAW_PDFTOPPM` to Poppler's pdftoppm. Match `SPANPAW_OCR_LANG` to installed data, for example `chi_sim+eng`. Set `TESSDATA_PREFIX` if required. These tools and language data are separate installs. Configure them before launching the server. MCP requests cannot select an executable.

With the repository as the MCP read root, each line below is a separate set of `tools/call` parameters.

```jsonl
{"name":"io_read","arguments":{"resource":"examples/traffic.jsonl","full":true,"compact":true}}
{"name":"io_read","arguments":{"resource":"examples/incident.pdf","pages":"2"}}
{"name":"io_read","arguments":{"resource":"examples/incident.docx","paragraphs":"8-10"}}
{"name":"io_read","arguments":{"resource":"examples/brand/spanpaw-cover.png","view":"image"}}
{"name":"io_search","arguments":{"resource":["examples/incident.docx","examples/incident.pdf","examples/incident.pptx","examples/traffic.xlsx","examples/traffic.jsonl"],"contains":"web","locations":true,"compact":true}}
{"name":"io_read","arguments":{"resource":"examples/incident.zip","member":"reports/traffic.xlsx","cells":"A22:D22"}}
{"name":"io_read","arguments":{"resource":"examples/incident.pptx","slides":"3"}}
{"name":"io_read","arguments":{"resource":"examples/brand/spanpaw-cover.png","max_edge":480}}
```

### Locate across files, then read the source

`inspect`, `read` and `search` take 1–64 local paths. Pass a `resource` array over MCP. Items retain input order and share the reply cap, 32 KiB by default. Common options apply to each file. Check each item independently. The batch has no cross-file snapshot. Any incomplete item gives a top-level `partial`. Keep successful items, resume each path carrying `next` on its own with the same selection and handle errors individually. Invalid arguments or an insufficient shared budget may fail the entire request. Use single-file calls for cursors, bookmarks, scan caps, streams, images, previews and OCR.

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

- **XLSX** starts with the first visible sheet. A completed result covers that sheet. Check `sheet` and `sheets_not_scanned`. To search a workbook, list sheets and choose each relevant name with `--sheet` in a separate request. In the sample, `error_rate` occurs on row 1 of `Services` and is absent from `Requests`. Keep `--sheet` out of mixed-format batches. `--cells` accepts A1 coordinates, omits empty cells and keeps column letters. Field queries need unique nonempty text headers in row 1. `at.row` and `--rows` use physical worksheet row numbers, including the header position. `--first` stops at the first hit. It does not establish uniqueness. Formulas use only cached values, which may be missing or stale. Dates may appear as serial numbers. Worksheet limits are 500,000 cells, 32 MiB of values and 8 MiB per cell.
- **PPTX** follows presentation order including hidden slides. `--slides` accepts one number or an inclusive interval. Only slide text and tables are extracted. Layout, charts and notes are outside this view. Logical positions do not provide original byte coordinates. XLSX and PPTX files and individual XML parts are limited to 32 MiB each, with up to 64 MiB of XML in total.
- **ZIP** lists members with a `readable` flag. Search the archive to match names. Specify `--member` to process one exact entry. Only regular unencrypted stored or deflated members are supported. JAR, WHL and EPUB are ZIP containers here. One level is expanded in memory without writing paths to disk. For `.gz`, `inspect` returns the member name. `query` and `search` open it automatically. Pass the member explicitly to inspect its inner format or read the expanded bytes.
- **Coordinates and limits.** Member offsets refer to uncompressed member bytes. Never apply them to the container. Without `--member`, `--full` and `--bytes` read the original archive. ZIP has a 32,768-entry ceiling. Both input and each expanded member are limited to 32 MiB. Scan caps include the outer read and member expansion. Use `write --from` to copy the entire archive.
- **Repeated reads.** Resident MCP reopens files and checks exact source bytes before reusing parsed results. A session keeps up to eight entries, 4 MiB of source bytes and an estimated 8 MiB of parsed data in total. Set `SPANPAW_NO_CACHE=1` before startup to disable parsed data caching. The position index for logs is separate.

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

### JSON documents and omitted fields

`.ipynb`, `.geojson` and `.har` use the standard JSON view with `--path`, `--array` and field discovery. SpanPaw never executes notebooks, renders maps or replays requests. The 32 MiB cap applies to the source document. Use `--view lines` or `--view bytes` for slices. Strict JSON rejects comments and trailing commas. Use lines for YAML, TOML and JSONC.

If `truncated=true`, `truncation_reasons` can include `budget`, `array_limit`, `field_limit`, `path_limit` or `depth_limit`. A larger reply can help only with `budget`. A tight cap can omit the reasons. Always check `truncated`. A result with `coverage=document` can still omit paths.

## Discover fields and choose how much data to return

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

- `=`, `==` and `!=` compare text and distinguish `001` from `1`. `<`, `<=`, `>` and `>=` compare decimals, including scientific notation. Missing or nonnumeric values fail numeric predicates.
- Use `===` or `!==` for typed JSON comparisons. `--where 'ok === false'` selects only the boolean. MCP can pass `{"field":"ok","op":"===","value":false}`. Supported operands are strings, numbers, booleans and `null`. Numbers use decimal equality.
- Keys are literal by default, including dots and slashes. With `--pointers`, filter, projection, grouping and receipt fields starting with `/` use JSON Pointer syntax. `/a~1b/0/~0ok` traverses the key `a/b`, index 0 and key `~ok`. Projections use the requested name as the output key.
- If a complete initial scan finds no such filter field in a nonempty selection, or no such output field among the matching rows, the result is `FIELD_NOT_FOUND`. Individual records can omit fields. An empty range or incomplete scan cannot establish that a field is missing.
- `query file.json` selects a root array. `--array /targets` selects a nested array and implies JSON. `--rows` uses 1-based positions before filtering. Regular JSON is validated in full. The document limit is 32 MiB and each selected object is limited to 8 MiB. Each page reparses the document. Choose JSONL for large record streams.
- `read --path /targets/1 --offsets` locates a node in the original encoding. Quotes around strings are included. Outer whitespace, the BOM and array separators are excluded. The last duplicate key wins.

### Read from the end of a log

`read --reverse` and `search --reverse` accept physical lines in seekable files. `at.from_end` starts at 1 for the last line. `at.start` and `at.end` are still byte positions from the beginning. `--snippet N` keeps the first match per line and up to N Unicode scalar values on either side. `hit` marks the literal, `at` the entire line. `truncated` says whether text was omitted. The initial encoding probe counts toward `--max-scan-bytes`.

With `--first`, add `--context 1` to get a line before and after the match in source order. Choose 1–50 lines per side on a seekable file without a range. The window is limited to 8 MiB of decoded text. `context.start` and `context.end` cover all original lines, while `at` identifies the center line. `--snippet` shortens only the center. If a scan cap prevents completing the window, the result is partial.

## Find only the first match

```powershell
.\spanpaw.exe search examples/build.log --contains 'error[E0308]' --first --offsets
.\spanpaw.exe query examples/metrics.csv --where 'p95_ms >= 200' --select name,p95_ms --first
```

Use `--first` for one example or a presence check. In MCP, set `"first":true` on `io_search` or `io_query`. Line and record streams can stop at the first hit. A terminated match on a pipe can return while the producer is still open. Buffered reads may have consumed more data. Regular JSON still requires full-document validation.

A successful page includes `first:true`. With `state=done`, a hit proves presence only. Later records can contain more hits or errors. An empty completed selection establishes absence within the requested range. `partial` never proves absence. A large first match can have multiple fragments. Keep `--first` when resuming them. Use `--limit 1` for a one-item **page** with a possible next result, or omit both flags when checking uniqueness. Pagination may need to scan to the end to find out whether another match exists.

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
- `--rows 2-3` copies whole CSV, TSV or JSONL records. `--path` copies a JSON node and keeps the original indentation, numeric spelling and escapes. `--array /targets --where 'name = server'` also works for a unique object.
- These selectors require a local file source and a new destination file. Use `--if-source-version` to pin the source, `--expect-bytes` to verify output length, `--max-input-bytes` to cap copied bytes and `--max-scan-bytes` to cap source reads. Check `committed` and `bytes_written`. A failed condition, scan cap or receipt over budget prevents publication.

**Verify a handoff.** Run `python -B tools/check_handoff.py .\spanpaw.exe` from the repo or extracted Windows kit. A synthetic 1 MiB CSV record contains embedded newlines, Unicode and escaped quotes. The script compares original bytes across the CLI, an explicitly authorized MCP call and Python. It checks the output for the fixture marker and exercises zero matches, duplicate matches, a changed source, an existing destination and an undersized receipt budget. Add `--tokens --rounds 31` with tiktoken installed to reproduce the [measured costs](../examples/handoff-v0.6.0.json). The marker check covers this fixture only. `--report-fields` does not redact the copy.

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

## Pagination and budgets

```powershell
$page = .\spanpaw.exe read examples/build.log --limit 2 | ConvertFrom-Json
while ($true) {
    $page.items
    if ($page.state -ne 'more') { break }
    $page = .\spanpaw.exe read examples/build.log --limit 2 --cursor $page.next | ConvertFrom-Json
}
```

This loop works for the short example lines. General clients must also check `fragment` and `state`.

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

The CLI creates a bookmark only on `state=more` and refuses to overwrite an existing file. `next` can set new budgets or a page size, or request another bookmark with `--save-next page3.spanpaw`. Bookmarks are limited to 64 KiB and include paths, conditions, limits and the cursor. They may contain sensitive predicates. Open only trusted files with the original root. Streams have no bookmarks. MCP uses `cursor`.

## Writes and streams

Provide exactly one of `--from`, `--text` and `--base64` when creating a file. `--kind directory` takes no content and requires an existing parent. Files are staged in the target directory, checked and published with exclusive creation. This adapter supports creation only. `--mode replace --if-version V` reports `VERSION_CONFLICT` on a mismatch and `UNSUPPORTED` on a match. There is no deletion, append, multi-file transaction or power-loss durability guarantee.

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

Stdin writes default to a 64 MiB cap. Set `--max-input-bytes` to change it and `--expect-bytes` to enforce an exact length. A destination of `-` sends only raw data to stdout. Failure receipts go to stderr. `--receipt` adds a success receipt there. Raw output cannot be recalled, so `--if-source-version` and `--expect-bytes` are rejected for this destination. SpanPaw checks the success receipt budget before emitting data. A BOM alone does not count as a line. A blank line keeps its BOM and line ending when copied.

## MCP setup

**Installed the desktop bundle?** It reads only the folder you selected. For clients that use `mcpServers`, run the following command in the folder containing `spanpaw.exe` and `examples`.

```powershell
.\spanpaw.exe mcp --root examples --print-config
```

Merge the generated `spanpaw` entry into your client's existing `mcpServers` configuration. The command checks the directory and prints JSON with absolute paths for this installation. The client may start in another working directory. Absolute paths identify the intended executable and allowed read root independently of that directory. Keep this output local. Share the relative command instead. It leaves your settings untouched. Run it again if you move the files. On macOS and Linux, use `./target/release/spanpaw mcp --root examples --print-config`.

The default configuration exposes five read-only tools. Choose only folders and fields you want to share with the client. We verified MCP `2026-07-28` discovery and the `2025-11-25` handshake with the official Python clients.

`--print-config --client codex` emits [Codex TOML](https://developers.openai.com/codex/config-reference). `--client vscode` emits [VS Code servers](https://code.visualstudio.com/docs/agents/reference/mcp-configuration) and `--client claude` emits [Claude mcpServers](https://code.claude.com/docs/en/mcp). The command only prints settings.

The portable ZIP includes `.agents/skills/query-local-files` for Codex project discovery and a visible `skills` directory for manual installation. Only use a trusted copy. From the unpacked kit, `python -B tools/check_codex.py .` verifies discovery in a temporary project with isolated settings. It needs Python 3.11+ and a local Codex CLI. It does not send a model turn.

Add `--exercise` to call all five read-only tools explicitly through Codex in an ephemeral read-only thread. This checks full source, PDF, Word, full and preview images, Excel, slides, archives, 13 locations across five files and three changed byte positions. The 24 requests contain six 5xx errors. There is no model turn. Model tool choice remains untested.

`--tools inspect,query` restricts both listing and dispatch. When using an explicit list with writes, name `write` and set `--write-root` together. Enable `--structured-only` only for clients that consume `structuredContent` directly. This omits the text copy. An image block still travels in `content`. The default includes [compatibility text](https://modelcontextprotocol.io/specification/2025-11-25/server/tools).

```json
{"name":"io_query","arguments":{"resource":"traffic.jsonl","where":["/http/status >= 500"],"pointers":true,"count_by":"service","limit":2,"compact":true}}
```

To enable creation, make `examples/out`, add `--write-root out` to the command, regenerate the configuration and restart the server.

MCP requires paths relative to the read root and rejects `-`. When enabled, `io_write` can create only under the permitted subtree. Inline input has a 64 KiB decoded limit. Use `from` for larger file sources. This is an example `tools/call` parameter object.

```json
{"name":"io_read","arguments":{"resource":"build.log","view":"lines","range":{"first":3,"last":5},"max_bytes":512}}
```

Read `structuredContent` when available. The compatibility text block contains the same compact JSON. The budget covers one SpanPaw payload. MCP framing and the duplicate text block consume additional context. For `io_query`, use arguments such as `"where":[{"field":"ms","op":">=","value":200}],"select":["service","ms"]`.

With permission to create files, use one tool call to save a filtered record. `resource` is relative to the read root.

```json
{"name":"io_write","arguments":{"resource":"out/failed.txt","from":"jobs.csv","where":["status = failed"],"report_fields":["job","code"]}}
```

For exact source positions, add `"offsets":true` to `io_read`, `io_search` or `io_query`. For example, a client can project just the run ID, then pass the returned range, version and length to `io_write` as `bytes`, `if_source_version` and `expect_bytes`.

```json
{"name":"io_query","arguments":{"resource":"events.csv","where":["stage = build"],"select":["run"],"offsets":true,"max_bytes":512}}
```

**Repeated access.** For files at least 1 MiB in size, a resident server can remember verified line or record positions in memory. A later range read in the same session can seek near that position. File contents are never stored in this index. Each operation reopens the source and checks the version. Physical lines, CSV, TSV, JSONL and encodings are tracked separately. The server retains up to eight indexes of 2048 positions each, at most 256 KiB of coordinates in total. Closing the server clears them.

The first scan still pays for reading the data. Repeating a search can require another full scan. CLI calls, streams, cursor resumes and reads with `max_scan_bytes` bypass the index. A line transfer can reuse it only with `if_source_version`. For a known byte interval, use `bytes` directly.

<details>
<summary>Match CLI commands to MCP tools</summary>

- `inspect` → `io_inspect`　Check views and versions
- `read` / `sample` → `io_read`　Read a range or a sample
- `search` → `io_search`　Find a literal string
- `query` → `io_query`　Filter and count XLSX, CSV, TSV, JSONL and JSON object arrays
- `diff` → `io_diff`　Compare lines or bytes by position
- `write` → `io_write`　Create files or directories and copy bytes

For `state=more`, pass `next` back as `cursor`. A `partial` result is incomplete. MCP framing adds to the context used.

</details>

## States and recovery

| State | CLI exit | Action |
| --- | --- | --- |
| `done` | 0 | Check `count` for totals, `missing` and `other` for rankings. A first match cannot prove uniqueness |
| `more` | 0 | Resume with `next`. |
| `error` | 2 / 3 / 4 | Check fields or budget, input or access, then version, destination or expected matches |
| `partial` | 5 | Incomplete read or output. Check `bytes_written` when present and restart from a stable source if necessary. |
| `unknown` | 6 | The commit could not be confirmed. Inspect the target before retrying. |

Tight error budgets prioritize status, bytes written or commit information for incomplete writes and unknown commits. If even a minimal receipt cannot fit, the CLI reports on stderr and preserves exit 5 or 6. Check the receiver before retrying. MCP sets `isError` for errors, partial results and uncertain commits.

Use trusted local roots. Checks reject traversal, symlinks, Windows reparse points, device names and alternate data streams. Versions use file identity, length and modification time. Changes preserving this metadata may go undetected. Path checks cannot replace OS isolation. Treat file contents as untrusted data. Remote locators return `UNSUPPORTED`. Legacy `.doc`, `.xls` and `.ppt` files support byte reads, comparisons and copies.
