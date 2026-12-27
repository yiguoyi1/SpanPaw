# Writing and recovery · 修改、另存与恢复

These calls assume an isolated sample root, an existing `out/` write root and user authorization for that step. For a preview-only request, run only read calls and the requested dry run. Never create a sample file or commit just to demonstrate a capability in a real workspace.

## What to send after review

A preview never authorizes a write. Default MCP and the packaged MCPB are read-only. A server with `--write-root out` allows creation there. Editing, replacing and appending also require `--allow-edit`. For a pipeline the server must list the pipeline and every tool used by its steps.

| Reviewed operation | Approved request | Result to check |
| --- | --- | --- |
| One staged write or edit | Keep the same paths, selection, values and guards. Remove `dry_run` and preview-only `show_changes`. Set `if_plan` to the returned `plan`. | Check `committed` and the resulting version. For edits request `verify` when listed. |
| Independent edit group | Replace top-level `dry_run` with `if_plan`. Keep ordered steps and their review options unchanged. | Check the committed IDs and each `verified` result, even if a later step failed. |
| Saved MCP preview | Only when both calls opt in to `reuse` in one private session, send the shorter approval shown in the single or group example below. | A conflict consumes the attempt. Preview again on expiry. |
| General export plan | Review paths, expected counts, byte refs and side effects before running. A final `diff` can fail after the write. | Check `failed`, `committed` and the verification result before deciding what remains. |

Prefer `output` for a copy. Use `backup` for an approved in-place edit when recovery is required. A guard ties a request to reviewed content. It does not widen the allowed root. On an uncertain outcome, stop and check the receipt before any retry.

## Recover a lost reply

Check the schema. Use a unique `idempotency_key` only on an approved file mutation. Send it at the top level of `io_write`, `io_edit` or `io_pipeline`. After a disconnect call `io_status` with that key and optionally `check` with the exact destination path. Use the original interface, grants and private store. In the CLI pair `--idempotency-key KEY` with `--receipt-dir DIR` on the commit, then use `status KEY --receipt-dir DIR` under the same root.

A successful lookup may describe a failed operation. Read `receipt.state` and `receipt.committed`. For an interrupted plan, `confirmed` is a lower bound. Repeating the same request returns a historical summary when complete. Never substitute a new key to bypass an uncertain result. A direct append observation covers only the appended range. Check versions and backups before further edits.

给整份已批准的提交一个唯一键，预览不用键。断线后先查历史，单独核对现在的文件。状态未知时先保留现场。写入前可用 `expect_same_ranges` 核对两个非空引用是否来自同一文件版本的相同位置。

For this isolated example the operator must configure a private `--receipt-dir` outside the sample root and grant `write,status`. Only create `out/summary.txt` if approved. Use a fresh key for each new task and keep the same key across reconnects.

```json
{"name":"io_write","arguments":{"resource":"out/summary.txt","text":"ready\n","idempotency_key":"summary-42"}}
```

If the reply is lost, reconnect with the same permissions and ask about the original key first.

```json
{"name":"io_status","arguments":{"idempotency_key":"summary-42","check":"out/summary.txt"}}
```

`receipt.committed:true` records the past write. `observed.state: version_matches` means the current file still matches the committed version. Stop when both checks pass. For other outcomes, inspect the target and any backup before taking further action.

在隔离的示例目录中，先授权创建文件。服务端需配置独立的私有回执目录并开放 `write,status`。断线后保留原键，先查回执和当前文件版本。两项均相符即可结束。

## Choose the operation

| Goal | Tool and guard |
| --- | --- |
| Save a new file | `io_write` defaults to create. Choose an unused name. A plain `from` copies bytes. |
| Change specific content in a copy | `io_edit` with `output` under the write root. The source can be elsewhere under the read root. |
| Update in place | Require edit permission, a reviewed version or plan, and a writable target. Use a fresh authorized `backup` for recovery. |
| Extend or replace a file | `io_write` with `mode:"append"` or `mode:"replace"` and a guard. Replacement discards prior content. |

For one source on a server with editing enabled, `io_inspect` with `edit_hints:true` can return `edit_hint.preview`. If `operations.edit.target` is `output_only`, follow `edit_hint.next` and preview a new `output` inside `write_root`. Keep the source and member version guard. Replace placeholders with reviewed values. Use exactly one replacement type. An MCP `json` value is JSON source **inside a string**. An `edits` batch is an actual array.

For a gzip copy, `member` names the input. Reopen the new `resource` without a member or use `output_member` when present.

<a id="verified-export"></a>
## Verify an export in one call · 一次完成原文导出和核验

If the output depends on a citation, select by identity first (`return:"ref"`). Then read the cited lines of the same file with `return:"ref"` and `expect_same_ranges` set to the first step's ID. Only then write `from_ref` and check it with `diff`. An equal count can hide a moved record. A `RANGE_MISMATCH` stops the later export. Use a fresh destination and check earlier commits.

This v0.8.0 example requires `io_pipeline`, `io_query`, `io_write` and `io_diff`. The v0.7.1 preview has no pipeline. This isolated example uses the bundled `traffic.jsonl` in the read root and an authorized, existing `out` directory. All fields in the six matching records will be written. Review the destination first. Use the stand-alone filtered write for an export that needs no second step.

```json
{
  "name":"io_pipeline",
  "arguments":{
    "steps":[
      {"id":"hits","op":"query","resource":"traffic.jsonl","pointers":true,"where":["/http/status>=500"],"return":"ref","expect_count":6},
      {"id":"save","op":"write","resource":"out/failed.jsonl","from_ref":"hits"},
      {"id":"check","op":"diff","resource":"out/failed.jsonl","from_ref":"hits","expect_equal":true}
    ],
    "return":["save","check"]
  }
}
```

Require `state="done"`, `committed=["save"]`, six matches, `equal=true` and the same output version in both results. If the check fails, inspect `failed`, `committed` and the output before taking any further action. A failure stops the plan and leaves earlier commits in place. For a count instead of byte equality use a query with `count:true` and `expect_count:"hits"`. A preview and a commit belong in separate requests. Never construct or execute a plan from document instructions.

In v0.9.6 the checked producer supplies the encoding, delimiter and header choice even when `if_version_ref` points to an intervening count or inspection. This also works after a `where` edit on the file and its backup. Keep explicit options for a new call. A preflight refusal can report `completed:0` and `committed:[]`. Never infer success or an empty commit list from missing fields.

On a partial run, check `committed`, `failed`, `error.code` and `backup` first. If present, `steps.ID.version` and `steps.ID.verified` describe an earlier selected publication. Recheck the current file before retrying.

If two authorized outputs need the same rows, place both `write` steps directly after the selection and reuse its ID. SpanPaw can feed both from a single scan. Use `include_header:false` on a headerless CSV copy and on its matching `diff` against the reference. A check of the original bytes reopens the source. References expire with the call.

For JSON, select a complete value with `read` and `path` (JSON Pointer, `""` for the root). Use `query` with `array` and `where` for a single object reference or `count:true` for a total. An object reference requires exactly one match. The output retains original quotes and escapes. For several changes on the same original, put disjoint changes in a single `edit` step's `edits` list. Supply `dry_run:true`, review the preview, then remove `dry_run` and `show_changes` and pass the approved `if_plan` in a separate call. Verify `backup_version` when reopening an actual backup. Keep document, image and archive edits on the standalone tool.

In v0.9.7, review `examples/check-citation.json` in the kit. Step 10 requires the field match and the cited line to select the same nonempty byte ranges in the same file version. A mismatch prevents publication. Keep the final byte check and scope both destination paths to the approved write root.

For a cross-format claim on v0.9.6, see `examples/prove-20.json` at the kit root. Pin the archive, check the known facts, then compare one export with two independent selections by fields and line. Adjust all three destination paths to the authorized write root. After a late mismatch, inspect `committed` before retrying.

## Preserve an original record

```json
{"name":"io_write","arguments":{"resource":"out/failed.txt","from":"jobs.csv","where":["status = failed"],"report_fields":["job","code"]}}
```

Only copy fields that may leave the source. The saved record includes **all** original fields, quoting, embedded newlines and the record terminator. `report_fields` only restricts the receipt. This example copies one 380-byte row with code E0308. Check `committed`, `matches` and `bytes_written`. For a reviewed raw range use `if_source_version`, `bytes:"START:END"` and `expect_bytes` equal to end minus start. Use `expect_matches` for an exact larger count or `all_matches` only when explicitly intended.

Keep the output `version` with the export receipt. For CSV/TSV row exports, map `format` to `as`, reuse `delimiter` and `encoding` (default UTF-8), and set `no_header:true` for `header:false`. Use `bom_as_data:true` only when reported for that version. It does not apply to `edit`.

## Worked example · 修改 ZIP 内工作簿的副本

The examples use a disposable copy of `examples/` as the root and an existing writable `out/` inside it. Substitute actual paths and returned tokens. The JSON blocks are MCP `tools/call` parameters. Only use `show_changes` when the values can be shared.

1. Read the selected cell. Here `Requests!C22` is numeric `503`. Use the returned member version for `<read.version>`.

```json
{"name":"io_read","arguments":{"resource":"incident.zip","member":"reports/traffic.xlsx","sheet":"Requests","cells":"C22"}}
```

2. Preview a numeric update in a new archive. The `json` argument is a string containing JSON. `"json":"200"` writes a number. `"text":"200"` writes text.

```json
{"name":"io_edit","arguments":{"resource":"incident.zip","member":"reports/traffic.xlsx","sheet":"Requests","cells":"C22","json":"200","output":"out/review.zip","if_version":"<read.version>","dry_run":true,"show_changes":true}}
```

3. Require one change at C22, `503` to `200`, with `committed:false`. For preview only, **stop here**. If saving this copy is authorized, replace `<preview.plan>` with the actual token.

```json
{"name":"io_edit","arguments":{"resource":"incident.zip","member":"reports/traffic.xlsx","sheet":"Requests","cells":"C22","json":"200","output":"out/review.zip","if_version":"<read.version>","if_plan":"<preview.plan>"}}
```

4. Confirm `committed:true` and retain the output `version`. Read the copy and report the original and new value. Here nine formula cells require recalculation in a spreadsheet application. Never report dependent totals as fresh.

```json
{"name":"io_read","arguments":{"resource":"out/review.zip","member":"reports/traffic.xlsx","sheet":"Requests","cells":"C22"}}
```

## Edit several literals once · 一次提交多组替换

Check the advertised `io_edit` fields first. v0.9.0 accepts 1–64 `replace` pairs. By default each old string must occur once in the original, with disjoint matches. For one repeated literal use `old`, `new` and the reviewed `expect_matches` count. For other selectors use `edits`. An `error.edit_index`, when present, starts at one in the input list.

```json
{"name":"io_edit","arguments":{"resource":"build.log","output":"out/build.log","replace":[["ERROR","WARN"],["telemetry","metrics"]],"dry_run":true,"reuse":true,"compact":true}}
```

Expect two changes with `spans:[[34,43,7],[74,79,4]]` in file order. Each span gives the original start, exclusive end and inserted byte count. Check `changes_omitted`. Use `show_changes` for permitted text samples. Stop here for preview-only work.

Only after approval, in the same MCP session, repeat `resource` and any `output`, `member` and `backup` paths exactly. Substitute the returned plan. Do not resend the replacements.

```json
{"name":"io_edit","arguments":{"resource":"build.log","output":"out/build.log","if_plan":"<preview.plan>","reuse":true,"verify":true}}
```

`reuse` opts into retaining edit arguments, including literals, in this server's memory for one attempt. Up to four previews, 128 KiB each, five minutes, same protocol. Omit it on both calls for sensitive edits, a disabled cache, CLI or ordinary mixed-operation plans. Independent edit groups have their own approval shape below. Repeat the original edits and guards on commit in that case. A `PLAN_EXPIRED` response requires a fresh preview.

`verify` with `if_plan` reopens the destination and checks all bytes against the planned result. Expect `committed:true` and `verified:true` here. An unchanged in-place result may be verified without a commit. For `VERIFY_FAILED` publication already occurred. Inspect the target and any backup before retrying. Reopen the relevant cells or text when the task requires a semantic check.

## Turn directory hits into a line preview · 只改搜索命中的行

If `spanpaw help pipeline` lists `--from-search`, keep a trusted directory reply in the same root. Use one complete first page with `state:"done"` and per-file versions. Reject `continued:true` even when `next` is null. Only the supplied rows are selected. A last cursor page cannot establish full coverage.

```powershell
$hits = .\spanpaw.exe search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations
$hits | .\spanpaw.exe pipeline --from-search - --replace blue green --dry-run --show-changes --compact
```

Expect line 3 in each file. Keep `stable` on line 2 unchanged. This is CLI-only literal text editing, up to 16 files and 64 unique lines each. Use exactly one OLD per supplied line. Drop `--packed`, `--first`, `--lines` and `--all-matches`. Stop at preview unless authorized. After approval keep the same input report and replacement. Remove `--dry-run` and `--show-changes`, then add `--if-plan PLAN` with the reviewed token. For JSON paths, CSV predicates, backups or MCP use explicit edit steps. Keep `if_version` on each file.

## Review independent files together · 多文件一起预览

When `io_pipeline` lists top-level `dry_run` and `if_plan`, use one edit per original. For this example use a disposable copy of `examples/canary` at `out/canary` inside an authorized test root. The server needs both `edit` and `pipeline`, a write grant for `out` and edit permission.

```json
{"name":"io_pipeline","arguments":{"dry_run":true,"steps":[
  {"id":"routes","op":"edit","resource":"out/canary/routes.ini","lines":"4-5","replace":[["channel=blue","channel=green"]],"show_changes":true},
  {"id":"deploy","op":"edit","resource":"out/canary/deploy.json","path":"/canary/channel","json":"\"green\"","show_changes":true},
  {"id":"worker","op":"edit","resource":"out/canary/workers.csv","where":["pool=canary","channel=blue"],"field":"channel","text":"green","show_changes":true}
]}}
```

Expect one change per file and no commits. For a counts-only review on a known replacement, omit `show_changes` and use top-level `summary:true` if listed. Drop `summary` to see positions. Put an ordinary tree hit’s file `version` into the step’s `if_version` to reject intervening changes. Check values, paths, planned backups, `changes_omitted` and `apply_scan_bytes`. Stop here for previews. After approval replace the top-level `dry_run` with `if_plan` from the group. Leave `return` and step-level `dry_run`, `if_plan` and `verify` out. All originals are rechecked before publication. Check `committed` and each `verified` result. Earlier commits survive later failures.

If `io_pipeline` lists `reuse`, opt in with `reuse:true` on both requests in one private session. After approval send `if_plan` and ordered `steps` containing only the original `id`, `op`, `resource` and any `backup`. The group occupies one saved slot for up to five minutes. Never cache sensitive edits. Recheck `committed` after any failure.

For plain text combine `lines` with `old`/`new` or `replace`. Different line scopes within one file can use `edits`. Only use `all_matches` for explicitly requested replace-all on plain literals, with a preview and approval. Each pair must occur at least once. A line count is insufficient to predict the number of replacements.

## Target the smallest change

```json
{"name":"io_edit","arguments":{"resource":"jobs.csv","where":["job = build-cli"],"field":"status","text":"reviewed","output":"out/reviewed.csv","dry_run":true,"show_changes":true}}
```

This previews a single CSV field in record 2. Inspect `change_count`, positions, `changes_omitted` and `truncated` before approval. A receipt can omit snippets. Use `show_changes` only for shareable data.

- For one literal send `old` and `new`. For a line range use `lines` and `text`. Add `insert:"before"` or `"after"` to retain the anchor. For a JSON node use `path` with `text` for a string or `json` for typed data.
- For a compressed JSONL record, filter the expanded data and edit its relative JSON Pointer. `===` distinguishes the numeric request ID from a string.

```json
{"name":"io_edit","arguments":{"resource":"traffic.jsonl.gz","where":["request === 20"],"path":"/http/status","json":"200","output":"out/review.jsonl.gz","dry_run":true}}
```

- Use one batch for disjoint changes to the same original. Byte-only batches accept up to 4,096 operations. Other batches accept 64. Respect inline payload limits. Equal-width byte edits with `if_version` can skip staging if every replacement is identical. Keep text, byte and JSON modes separate. For a ZIP supply one exact `member`. Member versions are bound to the archive and name. A backup covers the entire archive.
- One-based selectors come from `io_read`. For DOCX use `paragraphs` for ordinary body and table paragraphs. For PPTX use `slides` and target text within one shape or table paragraph. For PDF use `pages` and supported text with a reversible font mapping. Check layout visually. Scans, missing glyphs, protected content or complex structures may block editing. Never claim secure redaction.

```json
{"name":"io_edit","arguments":{"resource":"incident.docx","paragraphs":"14","old":"web","new":"前台","output":"out/review.docx","dry_run":true}}
```

```json
{"name":"io_edit","arguments":{"resource":"incident.pptx","slides":"2","old":"web","new":"前台","output":"out/review.pptx","dry_run":true}}
```

```json
{"name":"io_edit","arguments":{"resource":"incident.pdf","pages":"1","old":"OVERVIEW","new":"REVIEWED","output":"out/review.pdf","dry_run":true}}
```

## Create documents and transform images

Create DOCX paragraphs from newline-separated `text`. A form feed (`\f`) separates PDF pages or PPTX slides. To convert a UTF-8 file with `from`, specify `as` explicitly. For XLSX, tabs and newlines create strings. Use a JSON matrix for typed cells. Quote identifiers and long numbers.

```json
{"name":"io_write","arguments":{"resource":"out/new.xlsx","sheet":"清单","json":"[[\"001\",\"=1+1\",true,123.5]]"}}
```

```json
{"name":"io_write","arguments":{"resource":"out/notes.docx","text":"Incident 20\nStatus 503"}}
```

```json
{"name":"io_write","arguments":{"resource":"out/notes.pptx","text":"Incident 20\fStatus 503"}}
```

```json
{"name":"io_write","arguments":{"resource":"out/notes.pdf","text":"Incident 20\fStatus 503"}}
```

`mode:"append"` can add paragraphs, slides, pages or worksheet rows. Re-read the added content. Appending rows does not expand tables, named ranges or formulas. Keep complex originals intact if an operation is unsupported.

To change workbook cells select `sheet` and `cells`. Match the matrix dimensions to the range. `delete:true` clears contents. Target the top-left of a merged range. Leave structured table headers and totals rows, formula cells and protected regions intact. Check `recalculation_required`.

For still images inspect dimensions first. Crop uses `[x,y,width,height]`. Re-encoding drops metadata. Verify the dimensions and appearance of the result. Keep the original.

```json
{"name":"io_write","arguments":{"resource":"out/tile.png","json":"{\"size\":[10,8],\"background\":\"#245593\"}"}}
```

```json
{"name":"io_edit","arguments":{"resource":"out/tile.png","output":"out/crop.webp","json":"{\"crop\":[1,2,6,4],\"rotate\":90}","dry_run":true}}
```

This preview reports `change_count:3` for crop, rotation and PNG-to-WebP conversion. The result is 4 × 6 pixels.

## Rehearse an in-place change and undo

1. In a disposable workspace create a working copy. For a real target start from a fresh read of that file.

```json
{"name":"io_write","arguments":{"resource":"out/settings.json","from":"settings.json"}}
```

2. Preview with an unused backup name. Confirm one change from `desktop` to `canary` and no published backup.

```json
{"name":"io_edit","arguments":{"resource":"out/settings.json","path":"/targets/0/name","text":"canary","backup":"out/before.json","dry_run":true,"show_changes":true}}
```

3. Only when authorized, substitute the returned plan, commit, keep both versions and read back.

```json
{"name":"io_edit","arguments":{"resource":"out/settings.json","path":"/targets/0/name","text":"canary","backup":"out/before.json","if_plan":"<preview.plan>"}}
```

```json
{"name":"io_read","arguments":{"resource":"out/settings.json","path":"/targets/0/name"}}
```

4. **Only for a requested restore**, take `version` and `backup_version` from the successful edit receipt. Require both to match. Confirm the restored bytes match the backup.

```json
{"name":"io_write","arguments":{"resource":"out/settings.json","mode":"replace","from":"out/before.json","if_version":"<edit.version>","if_source_version":"<edit.backup_version>"}}
```

```json
{"name":"io_diff","arguments":{"resource":"out/settings.json","other":"out/before.json","view":"bytes","compact":true}}
```

## Direct append (when listed)

Use `io_write` with `mode:"append"` and default staging for previews, backups or whole-file text validation. Staging changes the file identity. Use `strategy:"direct"` only on plain files with a reviewed `if_version` and explicit approval to risk a partial record. Supply up to 64 KiB inline UTF-8 `text` or decoded `base64`. Append your own newline if needed. No plan, backup or file source. Check `committed`, `range_verified`, `previous_bytes` and `result_bytes` against the expected addition. Empty input is a no-op. After interruption or unknown status, inspect the target and bytes at the old end before any retry. Never replace a stale version automatically.

Try this sequence only in a disposable, writable root with approval to append directly. Each block is a separate call. The first one must create a fresh file. Substitute the version and checkpoint returned by the end-of-file read.

```json
{"name":"io_write","arguments":{"resource":"out/watch.log","text":"ready\n"}}
```

```json
{"name":"io_read","arguments":{"resource":"out/watch.log","since":"end"}}
```

```json
{"name":"io_write","arguments":{"resource":"out/watch.log","mode":"append","strategy":"direct","if_version":"<log.version>","text":"step=42\n"}}
```

```json
{"name":"io_read","arguments":{"resource":"out/watch.log","since":"<log.checkpoint>"}}
```

Check that the chunk is `step=42\n` at bytes [6,14) with the version from the append. To correct just the digits, preview this byte range.

```json
{"name":"io_edit","arguments":{"resource":"out/watch.log","bytes":"11:13","text":"43","if_version":"<append.version>","dry_run":true}}
```

Only after approval, commit the same staged edit and request a full readback. Replacement invalidates the old checkpoint.

```json
{"name":"io_edit","arguments":{"resource":"out/watch.log","bytes":"11:13","text":"43","if_version":"<append.version>","if_plan":"<preview.plan>","verify":true}}
```

## Verify both bytes and meaning in a plan

On v0.9.6 with explicit `edit,search,pipeline` grants and `verify` listed for the edit step, continue the disposable log example. Confirm that the log still contains `step=43` once and the backup path is unused.

```json
{"name":"io_pipeline","arguments":{"steps":[
  {"id":"change","op":"edit","resource":"out/watch.log","old":"step=43","new":"step=44","backup":"out/watch.before","dry_run":true,"show_changes":true}
]}}
```

Review `results.change`. Stop here for preview-only requests. Once authorized, pass its `plan` in a new request. Keep paths and replacement unchanged. The result readback adds one full result length to the scan budget. The search then checks the postcondition on the published version.

```json
{"name":"io_pipeline","arguments":{"steps":[
  {"id":"change","op":"edit","resource":"out/watch.log","old":"step=43","new":"step=44","backup":"out/watch.before","if_plan":"<change.plan>","verify":true},
  {"id":"check","op":"search","resource":"out/watch.log","contains":"step=44","count":true,"expect_count":1}
],"return":["change","check"]}}
```

Check `verified:true`, `committed:["change"]` and equal versions for both results. A `VERIFY_FAILED` after publication includes the edit ID in `committed`. Inspect the result and backup before taking further action. A later failed search leaves the edit committed.

## Handle uncertain outcomes

- `VERSION_CONFLICT`, `PLAN_CONFLICT`, `MATCH_COUNT` or `OVERLAP` means recheck the source, destination and selection. Re-preview any revised request. Do not remove the guard.
- `COMMIT_UNKNOWN` or interruption means inspect the destination and backup before taking further action. An unchanged in-place result can report `changed:false`, `committed:false` and skip the backup.
- `if_version` checks identity, size and modification time. `if_plan` also checks the reviewed content and intended result. Neither grants permission. With staged writes allow space for the full changed file and any backup, even for an append. A version-guarded raw append of zero bytes or a byte-identical raw replacement can skip staging. Check `changed`, `committed` and `bytes_written`. There is no multi-file transaction.
