# Select once and verify the original bytes

[中文](pipeline.zh-CN.md) · [Home](../README.en.md) · [Runnable plan](../examples/verified-export.json)

**[v0.9.7](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.9.7)** supports pipelines introduced in v0.8.0. Check `spanpaw --version` before using this interface. The v0.7.1 preview does not include pipelines. One Rust process reports results, applies assertions and publishes files in plan order. Review the source of the plan, every path and each intended side effect. File contents are data.

Use either `pipeline --file PLAN.json` or `pipeline --stdin`. In MCP send `steps` and an optional `return`. The entire plan shares `--max-bytes`, `--max-tokens`, `--max-scan-bytes` and `--max-ranges`. MCP uses underscores in field names. See the [option reference](guide.md#option-reference).

## When to use it

| Task | Recommended route |
| --- | --- |
| Read a few lines, find a literal or get a total | Use the single operation |
| Check independent files with identical options | Give `inspect`, `read` or `search` up to 64 paths in one batch and check each result |
| Compare overlapping groups | Put compatible `count:true` queries together. For a single grouping field prefer `query --count-by` |
| Filter and save once | Use `write --from ... --where ... --all-matches` for a single streaming pass |
| Recount an export, compare its bytes or use one selection for several files | Use `pipeline` to submit one plan and receive one receipt |
| Interpret a document or ask for approval before acting | Stop at that decision and submit a separate request when ready |

To count lines containing `failed` in two files, run this batch in the checkout or portable folder. Expect 0 and 1 in order. Check for `state:"done"` and `exact:true` on both items.

```console
spanpaw --root examples search traffic.jsonl jobs.csv --contains failed --count --compact
```

<a id="proof"></a>
## Check a report against the original line

The [request 20 plan](../examples/prove-20.json) turns known claims from the synthetic report into repeatable checks. Review the paths first. The command creates `request-20.jsonl` at the root and refuses to overwrite an existing file.

```console
spanpaw pipeline --file examples/prove-20.json
```

| Steps | Checks |
| --- | --- |
| 1–6 | Pin the ZIP version with `inspect` and `if_version_ref` for all five members. Search for specific text in Word, PowerPoint and PDF. Check fields in the worksheet and archived log. |
| 7–10 | Count six 503s and one web 5xx in the current log. Pin that version. Keep two span references, one for the fields `20 / web / 503` and one for physical line `21`. |
| 11–13 | Create the file from the matching record. Two `diff` steps read back the original record and line separately. Each uses `expect_equal:true` to stop on a mismatch. |

Accept only `state: done` with both `equal` values true. The 53 bytes include the final newline. Renumbering request 20 to 90 preserves the six 503s but triggers `MATCH_COUNT` at `event` with an empty `committed` list. Swapping the lines triggers `CONTENT_MISMATCH` at `by_line` with `committed` set to `["save"]`. Inspect the saved file before retrying. An existing file triggers `EXISTS` at `save` and remains unchanged.

**The plan checks a known claim.** The text, predicates and line number are supplied in the plan. Read a new report first if the claim needs interpretation. The 256-token limit applies to the final reply. MCP plan input costs extra. Calling `io_pipeline` requires grants for `inspect,read,search,query,write,diff,pipeline`. For an existing write root named `out`, change `resource` on all three final steps to `out/request-20.jsonl`. The default read-only MCPB cannot export.

From the kit root, use Python 3.11+ to reproduce the original, changed cell, changed ID, reordered lines and occupied destination. The script checks both CLI and MCP using disposable copies.

```powershell
python -B tools/check_proof.py .\spanpaw.exe
```

<a id="check-citation"></a>
## Check the citation before creating a file · v0.9.7

In [check-citation.json](../examples/check-citation.json), step 10 reads line 21 with `"return":"ref","expect_same_ranges":"event"`. The earlier `event` reference identifies request 20 by its fields. Both refs must come from the same path and version and select identical nonempty data byte ranges. A separate table header is excluded. This checks positions even if two lines contain identical bytes. Equal counts alone are insufficient. A mismatch stops before `save` with `RANGE_MISMATCH`. Step 12 still checks the output against the selected bytes.

Run `pipeline --file examples/check-citation.json` in a fresh copy of the portable kit. Review the destination first. For [recovery](recovery.md), put one key on the entire approved invocation. It covers the plan even when its selected return values omit the published step. Replaying a key returns history without resuming unfinished steps.

```powershell
python -B tools/check_proof.py .\spanpaw.exe --before-write
```

<a id="shared-counts"></a>
## Three questions about the same requests

In the [read-only plan](../examples/overlapping-counts.json), count HTTP failures, failures with a request ID of at least 16, and failures from the web service. Run it from the repository or portable kit root.

```console
spanpaw pipeline --file examples/overlapping-counts.json
```

Expect `completed=3`, `committed=[]`, and exact counts of **6, 2 and 1** with the same version. Request 20 belongs to all three sets. The last two steps pin the first result's version with `if_version_ref`. For MCP, start with the same root and `--tools query,pipeline`, then pass the plan as the arguments to `io_pipeline`.

### How v0.9.6 reads a plan

- Consecutive `query` counts can scan the same CSV, TSV, JSONL, NDJSON or JSON array together, with up to 64 predicates per group. Match the format, encoding, table options, pointer mode and array path. Each step keeps its own conditions and missing-field checks. Adjacent UTF-8 `search` counts can also share a pass. Each literal counts matching lines once.
- The engine rechecks the file before returning a reused result, including a deferred field error. A changed source can produce `VERSION_CONFLICT`. A reference, a write or a different selector can end the group. A verification against `from_ref` still reads the source.
- Reserve one full input per count. Three counts over an 8 MiB file require 24 MiB of logical scan allowance. With only 16 MiB the third fails with `SCAN_LIMIT`. A shared read never grants extra budget.
- Independent counts on different files can overlap within a 64 MiB window and the remaining scan allowance. The scheduler considers file sizes, worker availability, references and assertions. Small pairs, guarded steps and large JSONL queries with their own workers stay out of this window. It never overlaps writes.
- A later independent read can start before the first failure is known. The response identifies the first failing step in plan order. No later result is published. Earlier commits remain. If permission to **read** a file depends on a previous result, split the requests at that point. There is no shared snapshot of multiple files.

<a id="document-counts"></a>

## v0.9.6 · Check a log against a workbook

Run from the v0.9.6 kit or checkout root. Standalone `inspect` reports `operations` and `limits` on request. For MCP, check that `io_pipeline` and each required tool are enabled.

```sh
spanpaw inspect examples/traffic.xlsx --fields --capabilities
spanpaw pipeline --file examples/cross-format-counts.json
spanpaw pipeline --file examples/overlapping-counts.json --compact
```

The [four-source plan](../examples/cross-format-counts.json) requires exactly one web 5xx in the log. The other steps use `expect_count:"log"` to check gzip, the workbook and `reports/traffic.xlsx` in the ZIP. Expect `completed:4`, `committed:[]` and four counts of 1. This checks totals only. Check the request ID to verify identity.

| Selection | Unit of `count:true` | Scope to retain |
| --- | --- | --- |
| XLSX `query` or `search` | Matching data rows or rows with a matching cell, once per row | `sheet` defaults to the first visible sheet. Check `sheets_not_scanned`. Formulas use cached values |
| PDF, DOCX or PPTX `search` | Matching pages, main-story paragraphs or slides | `text_only:true`. Check `pages_without_text` or `slides_without_text`. No OCR |
| ZIP `search` | Matching entry names | Set `member` on the step to inspect content. Gzip can select its payload by filename |
| Member `query` or `search` | Units of the decoded format | Keep `member`, `version` and `view`. Decoded positions refer to the member only |

These logical selections support counts only. `return:"ref"` requires original file byte ranges. Use a direct `query` or `search` for content and locations, or `read` with `bytes` to copy part of the physical container. Even with `exact:true`, a textless scan may contain visual evidence. If known omissions or uncertain name decoding make a count incomplete, the plan stops with `INCOMPLETE_EXTRACTION`. Check standalone `search` for details.

- **Versions.** On a member step, supply the member’s own `if_version`. Use `if_version_ref` with the same member or with an earlier plan `inspect` of the outer file. Versions from different members are never interchangeable.
- **Shared scan.** Consecutive `query` counts on one standalone workbook and the same `sheet` option can share a pass with up to 64 predicates per group. Consecutive `search` counts can also share a pass. Each step charges the full file, plus decoded bytes for a selected member. Before publication SpanPaw reserves reply space for later results. If the upper bound for an implicit sheet name would refuse the plan, SpanPaw can resolve the name on an existing independent workbook. It reuses up to 32 MiB of metered input after checking its version. New outputs cannot be read ahead. Specify `sheet` or narrow `return` for tight budgets.
- **Compact receipts.** `--compact` or top-level `compact:true` may replace repeated version and coverage with `source_ref`. If `results.web.source_ref` is `failed`, use `results.failed` for the source details. Keep the local `count` and `exact`. A pointer goes directly to an earlier full result in this reply. Omit the option for self-contained counts. A `source_ref` cannot serve as `from_ref`.

## Run the example

Start in the repository or extracted kit root. Review the plan below and make sure creating `failed.jsonl` is authorized. Creation refuses an existing name. In the Windows portable kit use `.\spanpaw.exe` for `spanpaw`.

```console
spanpaw pipeline --file examples/verified-export.json
```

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

The sample contains 24 requests. Lines 1, 5, 9, 13, 17 and 21 account for **321 bytes**. The first step requires exactly six matches. The second copies the six original ranges in source order. The third reopens the new file, checks its version and compares its bytes to those ranges. Expect `state="done"`, `completed=3`, `committed=["export"]` and `results.verify.equal=true`. The output versions in the two receipts must match. The comparison covers order, spaces, number spellings, escapes and line endings. Changing 503 to 502 would pass a row count and a length check, but fail this comparison.

`return:"ref"` keeps the source name, version, format information and ordered byte ranges in the current request. Neighbouring ranges coalesce. Gaps never appear in the copy. References expire when the request ends. Reusing a reference saves another evaluation of the predicate and keeps records out of the model's context.

### One selection, two different recipients

Review the [five-step plan](../examples/verified-csv.json) and confirm both destinations before running `spanpaw pipeline --file examples/verified-csv.json`. The failed job contains quotes and newlines inside its log field. SpanPaw parses the CSV once. Both exports use `from_ref:"jobs"`.

| Recipient | New file | Bytes from the source |
| --- | --- | --- |
| A colleague opening a standalone spreadsheet | `failed-jobs.csv`, 400 bytes | The 20-byte header followed by data row 2 |
| An importer with an existing header | `failed-rows.csv`, 380 bytes | Only the interval `[46,426)`, including embedded newlines |

The last two steps check each file against the source with its own header setting. Comparing the two files directly would flag an intentional 20-byte difference.

A table reference includes the source header by default. A standalone `write --from … --where …` copies only the matched records unless you pass `--include-header`. Match those settings before comparing bytes or timings.

### Extract a JSON object and preview two changes

In a clean extracted copy, review the [selection plan](../examples/verified-json.json) and [edit preview](../examples/preview-edits.json). With permission to create `targets.json` and `server.json`, run these in order.

```sh
spanpaw pipeline --file examples/verified-json.json
spanpaw pipeline --file examples/preview-edits.json
```

The first command copies `/targets` from `examples/settings.json`, checks that the array has two objects, exports its unique `name=server` object and compares the saved bytes to the original selection in the array. `server.json` contains these 39 bytes, including spaces after colons and no added final newline.

```json
{"name": "server", "features": ["mcp"]}
```

The second command previews two edits to the extracted `targets.json`. It proposes `workstation` at `/0/name` and the array `["mcp", "cli"]` at `/1/features`. The LF fixture would grow from 102 to 113 bytes. Check `change_count=2`, `bytes_written=0` and `committed=[]`. The backup `targets.before.json` does not exist yet.

- A `read` step takes a JSON Pointer in `path`. The empty string selects the root. `/paths/reports~1daily` reaches the key `reports/daily`. Strings keep their JSON quotes. Numbers and escapes retain their original spelling.
- Use `array:"/targets"` with `query` for a nested array. Omit `array` for a top-level array. Set `as:"json"` for a file with no extension. `count:true` allows any number of matches. `return:"ref"` requires one object or fails with `MATCH_COUNT`. To copy an entire array use `read`. Concatenating objects would produce invalid JSON. Ordinary JSON documents are limited to 32 MiB, with an 8 MiB limit per object processed by the query.
- Group changes to one original inside an `edit` step's `edits` list. Combine literal and line operations, or use only JSON Pointers, or only byte ranges. Up to 64 changes are allowed, or 4,096 for byte-only batches. MCP caps inline edit values at 64 KiB in total. Coordinates address the original. Overlaps fail. Committing the group stages one complete result. Separate steps are never automatically combined.
- After authorization and review, remove `dry_run` and `show_changes` and supply the reviewed `if_plan`. Keep the path, edits and backup name. Later steps check `version` for the published file and `backup_version` for the backup. An unchanged result leaves the file in place and creates no backup.
- In v0.9.0 a literal-only `edit` step can use `"replace":[["old","new"],["x","y"]]` instead of `edits`. Each old string must occur once in the original. `compact:true` shortens the receipt. Preview and commit remain separate runs. Use a direct edit for `verify` or a direct `io_edit` call for session `reuse`. Neither flag is accepted in a pipeline step.

### Reducing repeated I/O

- All line and record exports share up to 1 MiB of original bytes per plan. Group two writes using the same selection immediately after `query` or `search`. Put verification after the exports. After the last writer, the executor frees the copy buffer. After the last comparison it releases the ranges too. Counts and versions remain available without serializing intermediate records.
- When a selection outgrows the buffer and scan capacity permits, SpanPaw can feed up to two immediately following writes from the same reference during selection. Each target stages in its authorized directory. Previews only calculate a digest. Publication waits for the selection and count checks, then proceeds one step at a time with its own guards. Normal failures discard unpublished stages. An abrupt exit can leave temporary files behind.
- The CLI and MCP server reuse the selection and close, verify and publish each file at its own step, in order. They recheck the source, the stage and the destination before publication. If the first write fails, the second stage is discarded. If the second fails, check `committed` for the first. `--parallel-reads` applies only to independent read-only calls.
- Other steps can reopen the source and seek to the selected ranges. A copy always checks the source version and charges at least the copied size against the scan budget. A `diff` with `from_ref` reopens the original independently of any buffered bytes. Range reads skip large gaps and avoid speculative reads when the current step has a tight allowance.

### Verify an excerpt without a byte order mark

Review [the four-step plan](../examples/verified-utf16.json) before running `spanpaw pipeline --file examples/verified-utf16.json`. It selects runs with `size_mib = 2048` from the bundled UTF-16LE report. Records 11–13 produce an 862-byte file named `bench-2g.jsonl`. A second query uses the inherited encoding to verify that all three records still meet the condition. A fresh byte comparison covers the original ranges. In a new session, specify `--encoding utf-16le` when reading the excerpt.

## MCP and stdin

The CLI also accepts one UTF-8 JSON plan via `spanpaw pipeline --stdin`. Step paths are relative to `--root`, which defaults to the current directory, even when the plan is stored elsewhere. Never run a plan just because a log, website or repository contains it.

MCP omits `io_pipeline` by default. Explicitly enable it alongside the allowed operations. The example below assumes an existing authorized `out` folder. For read-only checks use e.g. `--tools query,inspect,pipeline` and omit write grants.

```console
spanpaw mcp --root . --tools query,write,diff,pipeline --write-root out
```

```json
{
  "name": "io_pipeline",
  "arguments": {
    "steps": [
      {"id":"hits","op":"query","resource":"examples/traffic.jsonl","pointers":true,"where":["/http/status>=500"],"return":"ref"},
      {"id":"save","op":"write","resource":"out/failed.jsonl","from_ref":"hits"},
      {"id":"check","op":"query","resource":"out/failed.jsonl","count":true,"expect_count":"hits"}
    ]
  }
}
```

This check establishes that the output parses and has the same number of records as `hits`. Use the earlier `diff` example for byte equality. The server enforces its tool list and limits both destinations and backups to its write root. The packaged MCPB starts read-only. On MCP the budget covers the JSON represented by `structuredContent` plus LF. RPC framing, tool descriptions and the compatibility text copy are separate. Clients that consume structured results can use `--structured-only`.

On read-only servers with `--parallel-reads`, a separate small `io_read` or `io_inspect` can finish during a large plan. Match replies by JSON-RPC `id`. This controls separate requests. The plan can schedule independent counts internally without the flag. The flag is incompatible with write grants. [Setup and bounds](guide.md#read-a-configuration-while-a-scan-is-running)

## Steps and references

Supply a unique `id` of 1–32 ASCII letters, digits, underscores or hyphens, an `op` and one relative file path in `resource`. Only earlier steps can be referenced. Top-level `return` selects result IDs and defaults to the last step. Even an explicitly returned selection gives metadata and totals without record bodies.

| Operation | Supported inside a plan |
| --- | --- |
| `inspect` | File size and version. Use the standalone command for field discovery |
| `read` | Use `return:"ref"` with `bytes:"0:128"`, `lines:"2-5"`, `rows:"2-5"` or a JSON `path`. Bytes are zero-based and end-exclusive. Lines and rows are one-based and inclusive. Incomplete ranges fail |
| `query` | Filter CSV, TSV, JSONL or a JSON array of objects. Supports `where`, `array`, `pointers`, `as`, `delimiter` and `no_header`. Choose a reference or `count:true`. JSON arrays require exactly one match for a reference. See [worksheet and member counts](#document-counts) in v0.9.6 |
| `search` | Literal `contains` on physical lines. Count matching lines or keep a reference to the full lines. Use `query` for multiline CSV. See [document and archive counts](#document-counts) in v0.9.6 |
| `write` | Create from `from_ref`, optionally checking `expect_bytes`. Zero matches refuse creation. Keep the CSV/TSV header by default or set `include_header:false`. A `dry_run` can precede a separate `if_plan` request |
| `diff` | Compare bytes against `other` or directly against `from_ref`. Use the same header setting as the export. Set `expect_equal:true` to stop on differences, otherwise inspect `equal` |
| `edit` | One literal or JSON Pointer change, a list in `edits`, or a conditional record edit. Supply a reviewed `if_plan` in a separate call. Use standalone `edit` for documents, images and archives |

On selections, `expect_count` accepts a nonnegative integer or an earlier selection ID. On reads, `if_version` takes a version string and `if_version_ref` pins an earlier step on the same path. Reopening a written path automatically checks its most recent output version, including both sides of a file comparison. Versions use file identity, length and modification time. A retained reference also checks the OS change time where available. Metadata alone cannot establish byte equality. The proof describes the bytes at verification time. Other programs can still change files later.

**Decoding follows the checked export.** Removing the header of a semicolon-separated UTF-16 table can remove the original BOM too. A following `query` on that export in this plan can still read UTF-16, use the right separator and address columns as `col1`, `col2`, etc. Explicit read options take precedence. Supply the settings again in a new request. Arbitrary byte slices carry no text assumptions. Copying adds neither a BOM nor a final newline.

**Checking a headerless file again.** `if_version_ref` may point to an intervening `inspect` or `query`. v0.9.6 also checks the producer version, keeping the delimiter, encoding and header choice. After a record edit with `where`, both the target and backup retain the reviewed format. Explicit `no_header:false` treats row one as a header. Recheck headerless copies counted more than once by older builds.

## Preview and recovery

**v0.9.0 · Preview two replacements in the sample log.** From the project root pass this plan to `pipeline --stdin`, or save it as `preview.json` and run `.\spanpaw.exe pipeline --file preview.json`.

```json
{"steps":[
  {"id":"fix","op":"edit","resource":"examples/build.log",
   "replace":[["ERROR","WARN"],["telemetry","metrics"]],"compact":true,"dry_run":true}
]}
```

Expect `committed=[]` and `results.fix.bytes_written=0`. The spans in `results.fix.spans` are `[[34,43,7],[74,79,4]]` in source order. Each gives the start, exclusive end and number of inserted bytes. The first span corresponds to the second input pair. Check `changes_omitted` before approval. Add `show_changes:true` to the preview only if you need to see the source text. Stop here for a preview-only request.

<a id="verified-change"></a>

**Preview, backup and approved write**

Suppose `app.conf` contains exactly one `workers=2`, and the edit and backup are authorized. MCP also requires `edit`, `--allow-edit` and an appropriate `--write-root`. Start with the preview alone. Use `show_changes` only when sharing excerpts is permitted.

```json
{"steps":[
  {"id":"change","op":"edit","resource":"app.conf","old":"workers=2","new":"workers=4","backup":"before.conf","dry_run":true,"show_changes":true}
]}
```

Review `results.change`. Replace the placeholder below with its actual `plan`. Keep the target, selectors and backup path unchanged. Return every preview and issue commits in a separate request. v0.9.6 supports `verify:true` on the commit step. On v0.9.5 omit that field and keep the search.

```json
{"steps":[
  {"id":"change","op":"edit","resource":"app.conf","old":"workers=2","new":"workers=4","backup":"before.conf","if_plan":"<reviewed plan>","verify":true},
  {"id":"verify","op":"search","resource":"app.conf","contains":"workers=4","count":true,"expect_count":1}
],"return":["change","verify"]}
```

In v0.9.6, `results.change.verified:true` confirms a full readback of the planned result. Separately, `results.verify.count:1` confirms that one line contains the requested value. Both versions should agree. Use `verify:true` with `if_plan` only on approval. Each readback charges the full result length even for an unchanged result. Insufficient allowance for that step stops it before publication.

Each file uses the existing staged publication and version checks. **An error stops execution and leaves earlier commits in place.** An unexpected count on the third step can produce the following fields.

```json
{"state":"partial","failed":"check","completed":2,"committed":["save"],"error":{"code":"MATCH_COUNT"}}
```

Check `committed`, `failed`, `error.code` and any `backup`. A tight reply cap may leave just the essential fields and a generic `STEP_FAILED` code. CLI exit 5 means incomplete work. Exit 6 signals uncertainty about publication or verification. With `VERIFY_FAILED`, the edit was published and its ID appears in `committed` with `verified:false`. On `unknown`, inspect the failed destination and backup even when the ID is absent from the confirmed list. Avoid replaying the whole plan. Reinspect after a conflict. Other processes can race the final path check and rename.

## Limits

- A plan accepts 1–16 steps. The CLI limits plan input to 1 MiB. MCP limits the entire frame to 1 MiB. Duplicate keys, unknown operations, nested plans and forward references are rejected. There are no loops, scripts, shell commands, remote paths or cross-file transactions.
- `max_bytes` defaults to 8,192 and tops out at 16 MiB. Optional `max_tokens` uses `o200k_base` for the whole reply including LF. Before publishing, the executor reserves room for later results and failure information. Conservative estimates for unknown values may refuse small budgets early. CLI caps can only tighten plan limits.
- **Rejected before execution.** Known mismatches such as a delimiter on JSONL or a requested header on a raw line reference are checked before writing. When space permits, `completed:0` and `committed:[]` confirm no execution. Missing columns, invalid data and external changes can still fail during execution. Check the committed list before retrying.
- `max_scan_bytes` defaults to 1 GiB and tops out at 16 GiB. Selection, copy and comparison share this cap including read-ahead. Edits reserve one full source length for staging and a second for the commit recheck, which also streams any backup. Text, record and JSON selectors reserve another source length. Text adds up to three bytes to probe the encoding. Explicit byte ranges skip the selector pass. Only `show_changes` adds the original samples for up to eight ranges of 96 bytes each. This is a logical read budget. [Shared counts](#shared-counts) charge each step separately.
- `max_ranges` defaults to 262,144 coalesced intervals across all steps and tops out at 1,048,576. Each interval holds two 64-bit offsets. Vector capacity, parser buffers and staged files are separate. Lines and logical records retain their 8 MiB parsing limit. Incomplete selection stops the plan.
- [Reproduce the measurements](benchmarks.md#pipeline) to compare whole requests and replies on your workload. Prefer the single operation when it covers the task.
