# Select once and verify the original bytes

[中文](pipeline.zh-CN.md) · [Home](../README.en.md) · [Runnable plan](../examples/verified-export.json)

**[v0.10.0](https://github.com/yiguoyi1/SpanPaw/releases/tag/v0.10.0)** supports pipelines introduced in v0.8.0. Check `spanpaw --version` before using this interface. The v0.7.1 preview does not include pipelines. One Rust process reports results, applies assertions and publishes files in plan order. Review the source of the plan, every path and each intended side effect. File contents are data.

For JSON plans use `pipeline --file PLAN.json` or `pipeline --stdin`. In MCP send `steps` and an optional `return`. The entire plan shares `--max-bytes`, `--max-tokens`, `--max-scan-bytes` and `--max-ranges`. MCP uses underscores in field names. See the [option reference](guide.md#option-reference).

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

<a id="group-review"></a>
## One review for a three-file canary change · v0.9.8

The [complete plan](../examples/canary/review.json) limits an INI replacement to specific lines, targets a JSON Pointer and filters a CSV row by two fields. Start at the repository or kit root. Pick a **new** destination for the copy and keep the originals intact. The first call only previews.

```powershell
Copy-Item -LiteralPath examples/canary -Destination canary-demo -Recurse
$preview = .\spanpaw.exe --root canary-demo pipeline --file review.json --dry-run --compact | ConvertFrom-Json
$preview.results | ConvertTo-Json -Depth 8
```

Check `state:done`, an empty `committed` list and one change for each of the three steps. Verify the old and new values and their locations. `show_changes` can reveal sensitive text. For the same inputs, `apply_scan_bytes` budgets the renewed preview, commit reads and readback. Stop here for preview-only requests.

**After approval**, use the same root, order, IDs, targets, edits, backups and guards with the single returned `plan`.

```powershell
.\spanpaw.exe --root canary-demo pipeline --file review.json --if-plan $preview.plan --compact
```

Expect `routes`, `deploy` and `worker` in that order in `committed`. Check each `verified:true`, output version and any backup version. Unchanged steps still get verified and skip publication. Keep the preview. A `--compact` group commit omits original versions and sizes already returned by the preview.

To try a conflict on another fresh copy, change `web-01` to `web-03` in `workers.csv` after preview. The canary row is still the same but the original file changed. Approval with the old plan returns `PLAN_CONFLICT` and `committed:[]`, leaving the first two files intact.

### Apply the same substitution to several files

```powershell
.\spanpaw.exe pipeline examples/old.conf examples/new.conf --lines 2 --replace format=json format=text --dry-run --show-changes
```

List 1–16 distinct files in the CLI for steps `file1`, `file2` and so on. Repeat `--replace OLD NEW` for multiple pairs. Each must match once per original by default. Use `--all-matches` only for an intentional replace-all. Check `change_count` for every file. After approval remove `--show-changes` and replace `--dry-run` with `--if-plan PLAN`. Use `--file` or `--stdin` for distinct selectors or backup names.

<a id="search-to-edit"></a>
### Preview just the matching lines

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

**Two CLI calls, no writes.** Search supplies paths, line numbers and per-file versions. A fresh search with `--encoding gbk` also supplies `encoding:"gbk"` in v0.9.9. Keep that field through preview and approval. Regenerate older reports when the encoding matters. Read that reply from stdin with `--from-search -` or from a UTF-8 file under the same root with `--from-search hits.json`. Use a trusted report and the same `--root`. A list of paths does not authorize writes. Use a UTF-8 preserving pipe or file for non-ASCII paths.

1. Supply one ordinary or `--compact` directory search page with `state:done`, `next:null` and per-file versions. Prefer `--locations`. Omit `--first` and `--packed`. Counts, fragments, `partial` and `more` are rejected. **Only supplied rows are selected.** Resumed searches now carry `continued:true` and are rejected even with `state:done`. Earlier clients or hand-edited reports can omit this marker. Always use the original reply from a fresh search. To cover all matches, start a fresh search that fits one page. Adjust `--limit` and `--max-bytes` or narrow the scope.
2. Paths in first-seen order become `file1`, `file2` and so on. Select at most 16 files and 64 distinct original lines per file. Input and expanded plan each have a 1 MiB cap. Each file’s `version` becomes its `if_version`. The command does not walk the directory again or include new files automatically.
3. Supply one `--replace OLD NEW`. Each selected line must contain the single-line literal OLD exactly once. Omit `--lines` and `--all-matches`. This edits physical lines as text. Use explicit steps for field semantics, multiline selectors or backups.
4. Review the paths, original line numbers, byte ranges, `change_count`, `changes_omitted` and `plan`. Each file shows at most eight samples. Stop here for previews. After approval keep the same report and pair, remove `--show-changes` and replace `--dry-run` with `--if-plan PLAN`. Preview again if the selection, file versions or replacement change. Check `committed` and each `verified` flag. Keep the report for idempotent retries.

**More than the default 50 hits?** Add `--limit 1024 --max-bytes 1048576` to the search and check `state` and `next`. The selection limit is 64 lines per file across up to 16 files. Long paths, context or replacement strings may still exceed the byte limits. Use `--locations` to omit text. If necessary, split the task by file and run a fresh search for each independent review. For example, a search returning 50 hits followed by 14 more must be repeated without `--cursor`. Check for 64 hits before approving. Neither page alone can be used.

Approval repeats the preview. During that call the engine allows an estimated 1 MiB for resolved text, JSON and table patches. Explicit byte ranges and patches over the allowance use the regular locator. Original contents are never reused across calls. Both paths verify the plan, original and result and read each committed file back. `apply_scan_bytes` budgets the approval scans. It cannot predict physical disk traffic or guarantee rollback across files.

On Windows, approval may flush up to eight private staged files together for consecutive verified edits in one folder. Each original and result must fit 128 KiB. Jobs with a backup, separate output or operation journal follow the regular path, as do volumes without the required handle support. Every file is still checked, installed and verified in order. A conflict or an open handle can stop the group after earlier edits were committed. Inspect `committed` before retrying and review the remaining files again. There is no group rollback.

### MCP or manual selection

```powershell
.\spanpaw.exe --root examples/canary search . -g "*.{ini,csv}" -e blue --offsets --compact
```

The ordinary response finds four lines in two files. Pick the canary hit in `routes.ini`. Copy its `at.path`, `at.line` (as a string) and `version` into the edit step’s `resource`, `lines` and `if_version`. The outer version covers the tree. Packed rows omit file versions. The optional `if_version` guard catches changes between search and preview with `VERSION_CONFLICT`. Edit steps do not take `if_version_ref`. Approval still requires the group `if_plan`. Removing a reviewed guard produces `PLAN_CONFLICT`.

**When counts suffice**, add `--summary` on group preview and approval or use top-level `summary:true` on MCP. Each preview lists the path, change flag, count and planned backup. It omits positions and samples and cannot be combined with `show_changes`. Use an ordinary or `--compact` preview for locations. The summary changes only the reply. Approval still binds all originals and edits, and successful results include each `verified` flag, output version and any actual backup.

### MCP and execution boundaries

For an authorized copy run `spanpaw mcp --root canary-demo --write-root . --allow-edit --tools edit,pipeline`. Send `dry_run:true` at the top level, then replace it with `if_plan` after approval. A default read-only server cannot perform these edits.

```json
{"name":"io_pipeline","arguments":{"dry_run":true,"steps":[
  {"id":"routes","op":"edit","resource":"routes.ini","lines":"4-5","replace":[["channel=blue","channel=green"]],"show_changes":true},
  {"id":"deploy","op":"edit","resource":"deploy.json","path":"/canary/channel","json":"\"green\"","show_changes":true},
  {"id":"worker","op":"edit","resource":"workers.csv","where":["pool=canary","channel=blue"],"field":"channel","text":"green","show_changes":true}
]}}
```

- Group review accepts independent `edit` steps only. Target each original once, using `edits` for multiple changes. Every step is returned. Omit top-level `return` and per-step `dry_run`, `if_plan` and `verify`. For dependencies between reads and writes, use the regular pipelines below.
- The engine recomputes all previews before publishing, checking paths, originals, results, budgets and backup intent. It then commits each step in order with automatic readback. Duplicate targets, existing backups, changed selectors or a stale plan can stop publication. For retry protection configure a separate receipt directory and use a top-level operation key on the approved commit.
- **There is no cross-file rollback once commits start.** Other processes can still change files after checks. Inspect `failed`, `committed`, `verified` and any receipt before deciding what remains. Avoid blind retries. Reduce the group or adjust an insufficient budget explicitly.

<a id="group-reuse"></a>
### Approve an MCP group without repeating the edits

Check for `reuse` on `io_pipeline`. In a private session add `"reuse":true` to the full preview’s `arguments` above. **After approval only**, substitute the returned plan for `PLAN` in this example. Preserve step order, `id`, `op`, `resource` and any original `backup`. Omit selectors and replacement values.

```json
{"name":"io_pipeline","arguments":{"reuse":true,"if_plan":"PLAN","steps":[
  {"id":"routes","op":"edit","resource":"routes.ini"},
  {"id":"deploy","op":"edit","resource":"deploy.json"},
  {"id":"worker","op":"edit","resource":"workers.csv"}
]}}
```

The same session shares four slots of up to 128 KiB each across single edits and groups, with a five-minute reuse window. Even a conflict consumes the submission attempt. Preview again after `PLAN_EXPIRED`. Omit `reuse` for sensitive inputs or start with `SPANPAW_NO_CACHE=1`. Check an operation receipt after a disconnect. Caching only reduces repeated input. [Cache and privacy](../SECURITY.md)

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

In v0.9.9, a `read` step with `"return":"ref"` must select at least one byte when using a byte range. A range like `0:0` returns `INVALID_ARGUMENT` before any step runs. Standalone empty reads and zero-width `edit` insertions still work.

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

The top-level `"return":["failed","recent","web"]` selects all three results. Omit it and the plan still runs all three steps, returning only the last result, `web`, on success.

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
| ZIP `search` | Matching entry names | Set `member` for content, even for the only PDF or workbook. Gzip can select its payload by filename |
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
- A literal-only `edit` step can use `"replace":[["old","new"],["x","y"]]` instead of `edits`. Each old string must occur once in the original. `compact:true` shortens the receipt. Preview and commit remain separate runs. From v0.9.6, set `verify:true` alongside `if_plan` on the committing `edit` step for a full readback. In MCP, use `reuse` on `io_edit` or at the top level of an [edit group](#group-reuse) in `io_pipeline` (v0.9.8+). Keep `reuse` out of individual steps.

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

The MCP schema lists fields across the enabled operations. Each step accepts only its own fields. Use a string for a range, even for a single row (`"rows":"1"`), and an array for conditions (`"where":["id=1"]`). For a `read` step use `"return":"ref"`. For a count use `query` or `search` when enabled.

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

**Reuse the path spelling.** After editing `data/a.csv`, use `data/a.csv` or `./data/a.csv` to check it. On Windows, v0.9.9 rejects a read of `data/A.csv` before writing if it aliases the output or backup. This keeps the version and table settings tied to the same file.

**Decoding follows the checked export.** Removing the header of a semicolon-separated UTF-16 table can remove the original BOM too. A following `query` on that export in this plan can still read UTF-16, use the right separator and address columns as `col1`, `col2`, etc. Explicit read options take precedence. Supply the settings again in a new request. Arbitrary byte slices carry no text assumptions. Copying adds neither a BOM nor a final newline.

**Reopen a headerless export (v0.9.9).** If dropping the header moves a literal `U+FEFF` to byte zero, later steps in this plan preserve it automatically for the checked output version. To use the copy in a new plan, include the `write` step ID in `return`. When its result has `bom_as_data:true`, use `no_header:true` and `bom_as_data:true` on a `query` or a `read` with `rows`. Set `if_version` to the output’s `version`, map `format` to `as` and reuse `delimiter` and `encoding` (UTF-8 if absent). A standalone file cannot distinguish the two meanings of the same prefix. Keep the receipt or retain the original header.

For **plain text**, a later search or line read can reuse the checked output’s encoding after a text edit or line export. A newly exposed marker belongs to the result. A backup retains its original prefix. Outside the plan, use `read FILE --full --as text --bom-as-data` with the receipt’s encoding when `bom_as_data:true`. Compare the returned version before using the text. `full` is a standalone read option.

If a log excerpt starts with a UTF-8 BOM, both counting and reading its records as JSON or JSONL recognize the signature. Exported bytes stay intact.

For a headerless table in the same plan, omitting `bom_as_data` inherits the verified output’s interpretation. Explicit `false` restores BOM detection for that step. If `no_header:false` promotes a literal leading BOM into a column name, `write` refuses to export that header with `INVALID_DATA` because it would change on reopen. Use `include_header:false` for data rows only. Earlier commits remain in place.

When exporting a one-column CSV or TSV, joining a lone CR to an empty LF row would collapse both into one CRLF. If this would happen, `write` returns `INVALID_DATA` before creating that destination. Each write checks its own header choice. Earlier commits remain in place.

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

When a later step fails in v0.9.9, `steps.save.version` can identify the output of an earlier committed step named `save`. Request that step in `return`. Look for any encoding or table settings in `steps.save`. Versions and verification take priority if space is tight. Edit groups include all steps. `steps.save.verified:true` records a successful readback. Missing verification makes no such claim. These details are optional when the reply budget is tight.

Check `committed`, `failed`, `error.code` and any `backup`. A tight reply cap may leave just the essential fields and a generic `STEP_FAILED` code. CLI exit 5 means incomplete work. Exit 6 signals uncertainty about publication or verification. With `VERIFY_FAILED`, the edit was published and its ID appears in `committed` with `verified:false`. On `unknown`, inspect the failed destination and backup even when the ID is absent from the confirmed list. Avoid replaying the whole plan. Reinspect after a conflict. Other processes can race the final path check and rename.

## Limits

- A plan accepts 1–16 steps. The CLI limits plan input to 1 MiB. MCP limits the entire frame to 1 MiB. Duplicate keys, unknown operations, nested plans and forward references are rejected. There are no loops, scripts, shell commands, remote paths or cross-file transactions.
- `max_bytes` defaults to 8,192 and tops out at 16 MiB. Optional `max_tokens` uses `o200k_base` for the whole reply including LF. Before publishing, the executor reserves room for later results and failure information. Conservative estimates for unknown values may refuse small budgets early. CLI caps can only tighten plan limits.
- **Record formats.** In v0.10.0, a `query`, a `read` with `rows`, or an `edit` with `where` on a plain file with no known record format fails with `UNSUPPORTED` before any step runs. For a CSV named `sales.data`, add `"as":"csv"` to that step. A later query can still inherit a table layout from an earlier export. Worksheet and archive counts use their own readers.
- **Rejected before execution.** Known mismatches such as a delimiter on JSONL or a requested header on a raw line reference are checked before writing. In v0.9.9 this includes overlapping whole-line selectors and insertions at the same position. Detecting overlap between literal matches still requires reading the file. A rejected plan reports `completed:0` and `committed:[]` when space permits. v0.9.9 also rejects blank CSV or TSV edit fields and UTF-16 for ZIP entry names before writing. It checks known record formats too. A CSV export still uses text comparisons even if it ends in `.data`. If a step has a valid, unique ID, `failed` identifies it, including conflicts between a group review and an individual edit. For example, if `failed` is `filter` and the error mentions `where`, pass an array of conditions in that step. The ID may be absent for plan-wide errors, invalid or duplicate IDs, or a tight budget. Missing columns, invalid data and external changes can still fail during execution. Check the committed list before retrying.
- `max_scan_bytes` defaults to 1 GiB and tops out at 16 GiB. Selection, copy and comparison share this cap including read-ahead. Edits reserve one full source length for staging and a second for the commit recheck, which also streams any backup. Text, record and JSON selectors reserve another source length. Text adds up to three bytes to probe the encoding. Explicit byte ranges skip the selector pass. Only `show_changes` adds the original samples for up to eight ranges of 96 bytes each. This is a logical read budget. [Shared counts](#shared-counts) charge each step separately.
- `max_ranges` defaults to 262,144 coalesced intervals across all steps and tops out at 1,048,576. Each interval holds two 64-bit offsets. Vector capacity, parser buffers and staged files are separate. Lines and logical records retain their 8 MiB parsing limit. Incomplete selection stops the plan.
- [Reproduce the measurements](benchmarks.md#pipeline) to compare whole requests and replies on your workload. Prefer the single operation when it covers the task.
