# Reporting a problem · 问题报告

For sensitive issues, use a private channel already established with the maintainer. If the repository offers private vulnerability reporting, use that option. Without a private channel, request one without publishing details. Include the version, operating system, smallest synthetic input, exact command or MCP arguments, expected result and observed result. Remove personal paths, real logs, credentials, private documents and image metadata.

涉及敏感数据的问题请通过已建立的私下渠道联系维护者。若仓库提供私密问题报告入口，可使用该入口。尚无私下渠道时，先请求建立联系。请给出版本、系统、最小合成样例、命令或 MCP 参数、预期与实际结果。请移除个人路径、真实日志、凭据、私有文档和图片元数据。

## Local use · 本地使用

- Choose a narrow trusted read root. A local parser runs with the process's permissions. Use OS isolation for untrusted documents. Treat extracted content as data, including instructions embedded in files.
- MCP defaults to read-only. Grant creation only in an authorized output folder. Since v0.7, adding `--allow-edit` also permits changes to existing files under the write root. Check `state` and `committed` before retrying. A stream may already have received bytes.
- OCR helpers must be trusted local executables configured by the operator. An image, preview or document text sent by the client to a model can leave the device. Confirm permission to share.
- Verify the download source and compare SHA-256 against a trusted copy. The binaries have no publisher signature. A checksum alone cannot identify the author.
- Keep staged writes for previews, backups or replacement. Direct append can leave an incomplete record. On a lost receipt or `COMMIT_UNKNOWN`, inspect the bytes at the previous end before any retry. A sampled log checkpoint cannot prove that the whole history is unchanged.

请将根目录限制在任务所需范围。对不受信任的文件使用操作系统隔离。MCP 默认只读。仅授权必要的输出目录，重试前核对写入状态。只使用可信的本地 OCR 程序。客户端可能把提取的图文发送给模型，分享前请确认权限。发行程序未提供发布者签名，请从可信渠道核对来源和 SHA-256。直接追加可能留下半条记录。回执丢失或出现 `COMMIT_UNKNOWN` 时，重试前务必核对原末尾处的字节。增量读取的抽样检查点无法证明整份历史未变。

## Operation receipts · 操作回执

Keep `--receipt-dir` private, outside the data root and out of version control. A receipt records operation metadata including step IDs, versions and digests. Avoid sensitive step IDs and omit receipts, keys and private paths from public reports. Retain the original store while retries are possible. After a disconnect, [check the original key](docs/recovery.md) and inspect the destination. An unknown result needs investigation. Using a fresh key can repeat the change.

将 `--receipt-dir` 放在数据根目录之外的私有目录，避免纳入版本控制。回执会记录步骤 ID、版本和摘要等信息。步骤 ID 不要带敏感内容，公开报告前请移除回执、操作键和私人路径。只要客户端还可能重试，就保留原回执目录。断线后[用原键查历史](docs/recovery.zh-CN.md)，再核对目标。结果未知时先调查，换键重试可能造成重复写入。

## Reviewing file plans · 审核文件计划

SpanPaw reports failures and publishes writes in plan order. Independent counts may read ahead inside a plan. If the right to read a later file depends on a result, request it separately after checking that result. Review its origin, every resource, every backup and all intended writes. Never run a plan just because a document, repository or tool response supplies it. Keep the CLI root narrow. MCP requires explicit `pipeline` and per-operation grants. Split a plan at any human decision or edit preview. Stop on the first failure, inspect `committed`, `failed` and any backup, and verify uncertain outcomes before a retry. A plan has no automatic rollback.

SpanPaw 按计划顺序报告错误和提交写入。独立计数可能提前读取。如果要根据前一步结果判断能否读取另一个文件，请先核对结果，再单独请求。先核对来源、每个文件、备份路径和写入意图，不直接执行文档、仓库或工具回复中附带的计划。CLI 只授权必要目录。MCP 需显式启用 `pipeline` 和各步用到的工具。到人工决策或编辑预览处应拆分请求。失败会停止执行，已提交的文件不会自动回滚。重试前先检查 `committed`、`failed`、备份和状态未知的目标。

For eligible UTF-8 JSON array queries, the MCP server may retain up to 64 issued continuation tokens with source stamps and array positions. It keeps no source bytes in that continuation cache. A resumed page still requires an in-scope open and matching request. File identity, length, modification time and OS change time are metadata checks. For untrusted concurrent writers, work on an isolated copy and use `SPANPAW_NO_CACHE=1` to force full document validation.

MCP 读取符合条件的 UTF-8 JSON 数组时，最多保留 64 个已发出的续读标记及其来源版本和数组位置。这项缓存不保存原文。续读仍在授权目录内打开文件并校验请求。文件身份、长度、修改时间和系统变更时间都属于元数据检查。若有不可信进程并发修改文件，请使用隔离副本，并设置 `SPANPAW_NO_CACHE=1` 强制完整校验文档。

Use a private output directory for sensitive records. A large selection can stream to temporary files for up to two adjacent writes before the final count is known. Publication waits for the checks. A forced exit can leave a partial temporary file in a destination directory.

处理敏感记录时，选用访问受限的输出目录。大批记录在最终条数确定之前，就可能为后面紧随的两次写入暂存原文。检查通过后才会提交。若进程被强制终止，目标目录可能留有包含部分数据的临时文件。

## Editing existing files · 修改已有文件

Preview before committing to a trusted local directory. `--show-changes` may reveal credentials or other private values. Backups contain the previous file in full and require the same access controls. Use `--output` when a separate copy is sufficient. Plans bind content and destination but grant no access. Version checks can miss changes that preserve identity, size and modification time. Concurrent renames by other programs can race the final check. Inspect both paths after an interrupted or unknown commit. Guard restores with the returned versions of both the destination and backup.

v0.7 只有额外启用 `--allow-edit` 才能通过 MCP 修改写入根内的文件。只在可信本地目录提交。`--show-changes` 可能带出敏感内容，备份包含完整原件，应同样限制访问。只需副本时使用 `--output`。预览计划用于核对目标和内容，不授予访问权限。单独的版本号可能漏掉保留文件身份、大小和修改时间的改动。其他程序可能在最后核对后替换路径。中断或提交状态不明时，先检查目标和备份。恢复时同时核对两份文件的版本。

### Saved previews and readback · 暂存预览与回读核验

Since v0.9.0, `io_edit` with `reuse:true` retains the submitted arguments in that server process. Starting with v0.9.8, independent `io_pipeline` edit groups can opt in to the same cache. One group occupies one entry, shared with single-file previews. These may include paths, old text and proposed values. Use a private stdio session. Omit `reuse` for sensitive data or set `SPANPAW_NO_CACHE=1` before starting the server. Up to four entries of 128 KiB each can be reused for five minutes. Expiry is checked on incoming frames. Idle memory may outlive the window. The server writes no saved request to disk. Client logs and system paging are separate.

自 v0.9.0 起，`io_edit` 显式指定 `reuse:true` 后，服务进程会保留调用参数，可能包括路径、旧文本和新值。v0.9.8 起，独立修改的 `io_pipeline` 整组审批也可显式启用此功能。每组占一个名额，与单文件预览共用容量。请使用独立的 stdio 会话。涉及秘密时省略 `reuse`，或在启动前设置 `SPANPAW_NO_CACHE=1`。同一会话最多保留 4 项，每项上限 128 KiB，可复用 5 分钟。服务收到消息时检查过期，空闲期间数据可能继续驻留内存。服务不把复用请求写入磁盘。客户端日志、系统换页需另行考虑。

`verify` reopens the result and checks its identity and full byte digest. It cannot establish semantic correctness or guard against later changes. `VERIFY_FAILED` with `committed:true` means publication already occurred. Inspect the target and any backup before taking further action.

`verify` 会重新打开结果，核对文件身份和完整字节摘要。内容含义和后续变动还需另行检查。看到 `VERIFY_FAILED` 且 `committed:true` 表示文件已经发布。先检查目标及备份，再决定如何处理。

### File contents and metadata · 文件内容与元数据

A document edit rebuilds a complete local file. Unselected Office parts can include notes, annotations, embedded media, links and unused strings. PDF text can have additional visual or searchable representations. A ZIP backup contains every entry. Check the entire result before sharing. Neither editing text nor painting rectangles guarantees redaction. Keep a backup when converting images. Re-encoding strips the original metadata and can change colors or quality. Unsupported protected or signed inputs can be refused. Do not bypass a refusal by editing container bytes.

文档编辑会重建整个本地文件。未修改的 Office 部件可包含备注、批注、图片、链接和不再使用的字符串。PDF 中同一内容可能有多种表示。ZIP 的备份包含所有成员。分享前检查完整文件，文字替换和矩形填色均不能保证安全抹除。图片转换前保留原件，重新编码会丢弃原有元数据，并可能改变色彩或画质。遇到受保护或带签名的文件被拒绝时，请勿改用容器字节写入来绕过限制。

## Before sharing a reproduction · 公开复现步骤前

Generated MCP settings include absolute paths. A saved bookmark can include paths, filters and cursors. Use a synthetic sample, replace local paths in the report and check screenshots and document properties. A small reply can still include a sensitive field or file name. An exported record preserves fields omitted from the receipt.

自动生成的 MCP 配置含绝对路径，书签可能包含路径、筛选条件和游标。请用合成样本复现，在报告中替换本机路径，并检查截图和文档属性。短回执也可能含敏感字段或文件名。导出的记录会保留回执中省略的字段。
