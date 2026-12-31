# Did that write finish before the connection closed?

[中文](recovery.zh-CN.md) · [Guide](guide.md) · [Pipelines](pipeline.md)

**Available from v0.9.7.** Assign a unique key to an authorized file mutation and keep it in the caller's task record. SpanPaw claims the key in a private receipt directory before running the operation. After a lost reply, look up the key before deciding what to do next.

## Send two requests and append one line

Put a copy of `spanpaw.exe` in a fresh, empty folder. The example discards the first append response and creates two folders for this exercise. Keep it separate from live data.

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

The first write creates `start`. The append uses the version from that write. The status result distinguishes the earlier receipt from a current observation. Repeating the append returns `replayed:true`. The final file contains just `start` and `done` on separate lines. If you move or edit the destination later, the observation changes while the historical receipt stays the same. A retry will never recreate the destination.

## How to interpret a response

| Signal | What you know | What to do |
| --- | --- | --- |
| Successful `status` | The lookup succeeded | Read `receipt.state` and `receipt.committed` to see how the original operation ended |
| `replayed:true` | This call did not execute the mutation | Treat versions and committed steps as history. For `summary_only:true`, request status with a larger budget |
| `BUDGET_TOO_SMALL` with `replayed:true` | The stored result exceeds this budget | Increase the output budget for `status`. Keep the same key |
| `VERIFY_FAILED`, exit 6 | Publication succeeded but readback could not verify the result | Check `committed`, `verified:false`, the destination and any backup. Do not repeat the write |
| `IDEMPOTENCY_CONFLICT`, exit 4 | A different request claimed this key | Review the original operation. Never bypass an unresolved outcome with a new key |
| `RECEIPT_NOT_FOUND`, exit 4 | This directory has no record for the key | Check the directory, key and task record. Absence cannot establish that nothing was written |
| `partial` or `failed` | A plan may have completed some steps | Check `committed`, `failed` and the versions in `receipt.steps`. Review and authorize any remaining work separately |
| `COMMIT_UNKNOWN`, exit 6 | Execution may be in progress, interrupted or missing a complete record | Let any live writer finish and check again. `confirmed` is a lower bound. A tight budget may show only `confirmed_count`. Raise the status budget for the list. Other steps may have reached disk |
| `RECEIPT_INCOMPLETE`, exit 6 | The current call failed to save its final receipt | Keep the live result, `committed` and versions. A later lookup may know less. Check both target and backup |

**Very small budgets.** A same-key CLI retry preserves exit 5 for a partially committed plan and 6 for an uncertain outcome or failed readback. If no JSON fits, stdout can be empty. Check the exit code and increase the budget for `status`. On the first call, a cap too low for even the minimal uncertain outcome blocks a new claim. Later errors can still consume a key.

Starting in v0.10.0, SpanPaw records the original result before shortening the reply to fit the budget. For example, a stale source can produce `BUDGET_TOO_SMALL` on the wire while `status` with a larger budget shows `VERSION_CONFLICT` and `committed:false`. A request rejected for lack of space still records `BUDGET_TOO_SMALL` if it has claimed a key. Keep the original key. Existing receipts keep their original contents.

Use `status KEY --check DEST` to check one prepared target or backup with its original path spelling. The current evidence is under `observed`. The last complete intent for the path is used. If no intent was recorded, a plain status lookup may be all that is available.

- `version_matches` means that the file has the prepared version. `previous_version` means it has the earlier version. A version uses file identity, length and modification time. For a full byte check on an approved edit, keep using `--if-plan` with `--verify`.
- `append_matches` means the expected bytes are present at the old end of the same file identity. Later appends are allowed. This checks at most 64 KiB for a direct append. It says nothing about the older prefix or the author of the bytes.
- For Direct appends, `same_file:false` means that another file now occupies the path. When true, check the current `size_bytes` and planned half-open `range`. For example, `{"start":5,"end":9,"available_bytes":2}` means only two of four positions exist. Those two bytes cannot be verified independently. A complete range with `different` indicates a content mismatch. Do not truncate or fill the tail automatically.
- `missing`, `different` and `unavailable` mean that the path is absent, the evidence differs or there is no usable evidence. No observation upgrades an uncertain outcome to success. If a file changes during a check, look up the history separately.

## What the protection covers

1. **Keep the directories separate.** `--receipt-dir` must already exist and be private and local. Neither directory may contain the other. Both it and `--root` are relative to the process working directory. Restrict access to the store. Each key occupies one small file with synchronous updates. Ordinary calls do not create receipts. The immediate raw-stream receipt from `write - --receipt` is independent.
2. **Use one key per approved operation.** Keys are 1–96 ASCII letters or digits with `.`, `_` and `-` also allowed after the first character. Avoid secrets and personal data. Reconnect with the same interface, roots, edit permissions and tool set. Only top-level `max_bytes` and `max_tokens` may change. The request binds paths, payload, options, guards and the plan. JSON object key order does not matter. A retry of a path-based copy returns history without rereading the source. Supply a source-version guard when needed.
3. **Separate preview and commit.** Keys apply to file `write`, `edit` and a `pipeline` containing a mutation. Pass one key for the whole plan on the command line or top-level MCP request. Plans and steps cannot select the store. Preview calls, directory creation, streaming file data and read-only tasks do not use keys. A JSON plan can still arrive on `pipeline --stdin`. Once claimed, keys survive errors. Check the original result before sending a corrected request.
4. **Retain the store.** Dispatch is limited to one execution per key while the record remains intact in the same directory. Interruptions never trigger automatic resume, rollback or backup removal. Deleting, replacing or rolling back the store breaks protection. Other programs may change the data. Power loss, faulty storage and hostile modification are outside this guarantee. Chained checksums detect accidental damage. Retain records for the entire retry window and quiesce callers before archiving. No automatic expiry or cleanup runs.
5. **Limit stored information.** Records contain request and path digests, time, necessary versions and lengths, status, error codes and pipeline step IDs. In v0.9.9, CSV/TSV row exports also retain `format`, `header`, `delimiter`, any non-default `encoding` and `bom_as_data:true` when needed. Non-UTF-8 JSONL record exports also retain `encoding`. For `write --from … --lines …` the receipt keeps a non-default source encoding when the selected lines form the entire output. This includes appending to an empty file. An appended fragment alone cannot tell you how to decode earlier bytes. Check `receipt` for a standalone write or `receipt.steps` for a pipeline. Reuse that value with `--encoding` even if default decoding succeeds. Filenames use the key digest. Raw keys, paths, file contents, preview excerpts and full query results stay out of the log. Digests provide no confidentiality. Keep step IDs free of sensitive information. Each lookup reads at most 128 KiB of journal data.

## Recover across MCP sessions

The server operator configures the store. The default configuration remains read-only. The first command prints a configuration that allows file creation and receipt lookup. Start the server through the client before trying the two tool calls. Updating existing files still needs `--allow-edit` and the corresponding tool grant. Printed settings contain local paths, so keep them private.

```powershell
.\spanpaw.exe mcp --root work --write-root . --receipt-dir receipts --tools write,status --print-config
```

```json
{"name":"io_write","arguments":{"resource":"summary.txt","text":"ready\n","idempotency_key":"summary-42"}}
```

```json
{"name":"io_status","arguments":{"idempotency_key":"summary-42","check":"summary.txt"}}
```

An explicit `--tools` list must include `status` to expose lookups. For `reuse:true` on `io_edit` or an enabled `io_pipeline` edit group (v0.9.8+), the first approved commit needs a live saved preview in the original session. Put the operation key on the commit only. An identical retry can recover its receipt from a new session without restoring the preview cache.

## Catch stale citations before writing

The [12-step example](../examples/check-citation.json) selects request 20 by its fields, then reads line 21 independently. `expect_same_ranges` requires both selections to cover the same nonempty source ranges on the same path and version. Even identical text on adjacent lines has different positions. A wrong citation returns `RANGE_MISMATCH` before the output is created. A separate comparison still checks the published bytes.

If `/a` and `/b` in one JSON file both contain `"abc"`, exporting either to the same destination can yield the same `if_plan` token. Two log lines with identical bytes can also share a token in a pipeline. If the original position matters, use `expect_same_ranges` in the pipeline before writing.

Start at the portable kit root with neither `case` nor `proofs` present. The plan checks Word, slides, PDF, Excel and a log inside a ZIP, then compares an external log. This example discards the first reply.

```powershell
New-Item -ItemType Directory -Path case\examples,proofs -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath examples\incident.zip,examples\traffic.jsonl,examples\check-citation.json -Destination case\examples
$plan = @('pipeline','--file','examples/check-citation.json',
          '--receipt-dir','proofs','--idempotency-key','proof-20')
.\spanpaw.exe --root case @plan | Out-Null
.\spanpaw.exe --root case status proof-20 --receipt-dir proofs --check request-20.jsonl
.\spanpaw.exe --root case @plan
```

| After a disconnect | Field | Result in this example |
| --- | --- | --- |
| Did the plan finish? | `receipt.state` and `receipt.completed` | `done`, all 12 steps including the final byte comparison |
| What wrote a file? | `receipt.committed` | Only `save` |
| What did it export? | `receipt.steps.save` | `matches:1`, 53 bytes, with the original log version in `source.version` |
| Does the current file match? | `observed.state` and `receipt.steps.save.version` | `version_matches`, the current and recorded versions match |
| Did the retry run the plan? | `replayed` | `true` means it returned history only |

For a single filtered export, look for `receipt.source.version` and `receipt.matches`. Edits that report a change count retain `change_count`. The original response can include values selected by `--report-fields`. The journal omits them. A status lookup needs neither the plan nor the source file. A CLI retry still needs the plan. Fixing a wrong line number does not change a refusal stored under the original key. Check that nothing committed, then review the corrected operation separately.

The [recovery check](../tools/check_recovery.py) races callers, closes MCP output and interrupts live plans. It terminates only the test processes it creates.

```sh
python -B tools/check_recovery.py ./target/release/spanpaw --workers 12 --rounds 3
```

Add `--interrupt-edit` to interrupt a 64 MiB replacement during readback. Use `--sdk 1` or `--sdk 2` in separate environments with the matching Python MCP SDK installed to check cross-session lookup and replay. Use `--smoke` for races, disconnects and the plan above without timing a process interruption.
