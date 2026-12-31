# 断线后，这一笔到底写进去了吗？

[English](recovery.md) · [使用指南](guide.zh-CN.md) · [流水线](pipeline.zh-CN.md)

**适用于 v0.9.7 及以上版本。** 给一项已获批准的写入分配唯一操作键，把它保存在调用方的任务记录里。SpanPaw 会先在受信任的回执目录里独占这个键。响应丢失后，先查询，再决定是否还有工作要做。

## 两次请求，只追加一行

在新的空目录放一份 `spanpaw.exe`。下面的例子把第一次追加的输出丢掉，模拟调用方没收到结果。两个目录都由这次试验创建。请勿对真实业务目录重复运行。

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

第一次命令新建一行 `start`。追加时把当时的版本作为保护条件。`status` 同时给出历史和当前观察。原样重发会得到 `replayed:true`，最终文件只有 `start` 和 `done` 两行。试着在另一个副本中修改或移走目标，历史结果会保留，`--check` 的观察会改变。重试不会重建目标。

## 收到什么，接下来做什么

| 信号 | 可以确认 | 下一步 |
| --- | --- | --- |
| `status` 成功 | 读到了历史结果 | 看 `receipt.state` 和 `receipt.committed`。查询成功并不代表当时的操作成功 |
| `replayed:true` | 本次未重新执行 | 把版本、已提交步骤当作历史。若有 `summary_only:true`，增大查询预算再取详情 |
| `BUDGET_TOO_SMALL` 和 `replayed:true` | 已有记录，当前预算放不下回执 | 增大 `status` 的输出预算，不要换键重做 |
| `VERIFY_FAILED`，退出码 6 | 已发布，未能核验结果 | 检查 `committed`、`verified:false`、目标与备份。不要重复写入 |
| `IDEMPOTENCY_CONFLICT`，退出码 4 | 此键已绑定另一份请求 | 检查原操作。不得用新键绕过未决结果 |
| `RECEIPT_NOT_FOUND`，退出码 4 | 这个目录没有对应记录 | 核对目录、键和原任务。缺记录无法证明未写入 |
| `partial` 或 `failed` | 流水线可能只完成了一部分 | 检查 `committed`、`failed` 和 `receipt.steps` 中的版本。另行核验并批准未完成的步骤 |
| `COMMIT_UNKNOWN`，退出码 6 | 任务可能仍在运行、被中断或记录受损 | 先等原进程结束再查。`confirmed` 只列出已确认的步骤。小预算可能只显示 `confirmed_count`，可用更大预算查明细。缺失的步骤仍有可能已经落盘 |
| `RECEIPT_INCOMPLETE`，退出码 6 | 当前调用未能保存最终回执 | 留下当前结果和 `committed`、版本。重启后的记录可能更少，先核对目标和备份 |

**极小预算。** 同键重发已部分提交的流水线时，CLI 保留退出码 5。结果未决或核验失败时保留 6。若预算连 JSON 都放不下，标准输出可以为空。先查看退出码，再扩大预算查 `status`。首次调用若连最小的不确定状态都放不下，会在占用新键之前停止。通过这项检查后才发现的错误仍可留下回执。

从 v0.10.0 起，新回执会在裁剪回复前记录原始结果。例如，源文件版本过期时，即时回复可能只放得下 `BUDGET_TOO_SMALL`。用原键增大预算查询 `status`，可以看到 `VERSION_CONFLICT` 和 `committed:false`。如果请求已占用键，随后确实因为空间不足被拒绝，回执仍记录 `BUDGET_TOO_SMALL`。已有的历史回执保持原样。

`status KEY --check DEST` 只接受记录中准备发布的目标或备份，按原请求的路径写法逐一核对。观察结果在 `observed`。有多次发布时使用该路径最后一次完整记录的意图。没有完整意图时可能只能查询历史。

- `version_matches` 表示文件版本与暂存版本相符。`previous_version` 表示仍是先前版本。版本来自文件标识、长度和时间，不能用作完整内容摘要。需要全量读回时，常规编辑在批准后仍可使用 `--if-plan` 和 `--verify`。
- `append_matches` 表示 Direct 追加在同一个文件标识下，从原长度开始的那段字节与预期摘要相符。其后可以有新的追加。最多读取 64 KiB，不核验原有前缀，也无法推断是谁写入的。
- Direct 追加还会返回 `same_file`。若为 `false`，原路径已指向另一文件。若为 `true`，看当前 `size_bytes` 及计划区间 `range`。例如 `{"start":5,"end":9,"available_bytes":2}` 表示原计划追加 4 字节，目前只有前 2 字节的位置存在。区间左闭右开，长度不足时无法验证这两字节的内容。若区间完整而状态是 `different`，说明内容与预期不符。不要自动补尾或截断。
- `missing`、`different` 和 `unavailable` 分别表示路径缺失、证据不匹配或没有可用记录。任何观察都不会自动把 `unknown` 改为成功。核对期间文件又发生变化时，可先单独查历史。

## 保护范围

1. **把目录分开。** `--receipt-dir` 必须是已有、私有的本地目录，和 `--root` 互不包含。两者都相对进程工作目录解析。请限制目录权限。每个键占一个小文件，按需同步写入。普通命令不写回执目录。`write - --receipt` 指原始标准输出的即时回执，与此功能无关。
2. **一个批准动作一个键。** 键长 1–96。首字符为 ASCII 字母或数字，其余还可用 `.`、`_` 和 `-`。避免个人信息和秘密。按同一接口、根、写入范围、编辑权限和工具集重连。只有外层 `max_bytes` 和 `max_tokens` 可改。路径、载荷、操作选项、版本和计划都参与匹配。JSON 对象键顺序不影响匹配。文件来自路径时，键绑定请求参数，重试不会重新读取当前源文件。需要绑定源内容时显式给出源版本保护。
3. **预览与提交分开。** 实际文件 `write`、`edit` 和含写入的 `pipeline` 才能用键。保护整份计划，在命令行或 MCP 请求最外层设置。不要把键或回执目录塞进计划步骤。预览、建目录、标准流数据传输和只读任务不使用键。`pipeline --stdin` 可接收计划。已占用的键即使执行报错也保留，修正后先核对原结果。
4. **避免误判恢复能力。** 中断不会触发自动补写、回滚或删除备份。相同目录中保留同一份记录时，同键请求最多进入一次执行。更换、删改、回退回执目录会破坏保护。外部程序仍能修改文件。断电、异常存储以及恶意改写超出保证范围。校验链用于发现意外损坏。保留回执直到所有客户端都不再重试，归档前停止相关调用。没有自动过期或清理。
5. **少存数据。** 保留请求和路径的摘要、时间、必要的版本和长度、操作状态、错误码、流水线步骤 ID 等。v0.9.9 按记录导出 CSV/TSV 时还会保留 `format`、`header`、`delimiter`、非默认的 `encoding`，以及必要时的 `bom_as_data:true`。按记录导出非 UTF-8 JSONL 时，也会保留 `encoding`。用 `write --from … --lines …` 复制原文时，若所选行构成整个输出，回执会保留非默认的源编码。这也适用于追加到空文件。目标已有内容时，不能靠追加片段推断原有字节的编码。单次写入查询 `receipt`，流水线查询 `receipt.steps`。重读时把该值传给 `--encoding`，即使默认解码没有报错。文件名使用键的摘要。不会把原始键、路径、正文、预览片段或整份业务查询结果写入回执。摘要没有加密作用，步骤 ID 也应避免敏感信息。每份记录最多读取 128 KiB。

## MCP 连接中断

服务启动者配置目录。默认只读配置保持不变。下面先打印配置，客户端按该配置启动后，可以创建新文件并查询回执。已有文件的修改仍需要 `--allow-edit` 和相应的工具授权。输出配置含本机路径，请勿公开粘贴。

```powershell
.\spanpaw.exe mcp --root work --write-root . --receipt-dir receipts --tools write,status --print-config
```

```json
{"name":"io_write","arguments":{"resource":"summary.txt","text":"ready\n","idempotency_key":"summary-42"}}
```

```json
{"name":"io_status","arguments":{"idempotency_key":"summary-42","check":"summary.txt"}}
```

显式指定 `--tools` 时要包含 `status` 才能查询。`io_edit` 的 `reuse:true` 可用于已预览、已审批的提交。从 v0.9.8 起，已开放此字段的 `io_pipeline` 整组审批也适用。首次提交需要原会话中的有效预览，操作键只加在提交上。成功后的相同请求可在新会话中读取历史，无需恢复预览缓存。

## 在写入前拦住错误的引用

[12 步示例](../examples/check-citation.json)先按字段找到请求 20，再按第 21 行取原文。`expect_same_ranges` 要求两次选择来自同一路径的同一版本，且非空数据字节区间相同。即使相邻两行文字完全相同，也能区分引用位置。若位置错了，在创建目标前返回 `RANGE_MISMATCH`。写出后仍独立检查目标字节。

例如，同一 JSON 文件中的 `/a` 和 `/b` 都是 `"abc"`，从任一路径导出到同一目标可能得到相同的 `if_plan` 令牌。流水线中两条原始字节相同的日志行也可能如此。若要证明具体引用的是哪一处，请在流水线写出前用 `expect_same_ranges` 核对。

在便携包根目录新建独立样例。确认 `case` 和 `proofs` 均不存在。计划依次检查压缩包内的 Word、幻灯片、PDF、Excel 和日志，再核对外部日志。这里丢弃首次回复。

```powershell
New-Item -ItemType Directory -Path case\examples,proofs -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath examples\incident.zip,examples\traffic.jsonl,examples\check-citation.json -Destination case\examples
$plan = @('pipeline','--file','examples/check-citation.json',
          '--receipt-dir','proofs','--idempotency-key','proof-20')
.\spanpaw.exe --root case @plan | Out-Null
.\spanpaw.exe --root case status proof-20 --receipt-dir proofs --check request-20.jsonl
.\spanpaw.exe --root case @plan
```

| 断线后要回答的问题 | 看哪个字段 | 本例结果 |
| --- | --- | --- |
| 整个计划完成了吗 | `receipt.state` 和 `receipt.completed` | `done`，12 步完成，包括末尾的字节比对 |
| 哪一步写了文件 | `receipt.committed` | 只有 `save` |
| 当时导出了什么 | `receipt.steps.save` | `matches:1`，共 53 字节，`source.version` 保留原始日志版本 |
| 现在的文件仍是当时那份吗 | `observed.state` 和 `receipt.steps.save.version` | `version_matches`，当前版本与记录相同 |
| 重新发送执行了第二次吗 | `replayed` | `true` 表示只返回历史摘要 |

单独筛选导出时，`receipt.source.version` 和 `receipt.matches` 保留同类证据。编辑有改动计数时，回执也会保留 `change_count`。正文和 `--report-fields` 选出的值留在原始结果中。查询历史不需要源文件或计划文件。重发 CLI 计划仍需提供原计划。如果原先因行号错误被拒绝，修正日志后重发原键也只会拿到那次拒绝。确认没有提交后，再单独审核修正后的操作。

[故障复测脚本](../tools/check_recovery.py)用真实进程模拟 MCP 输出断开、同键并发和流水线中断，只终止脚本自身创建的进程。

```sh
python -B tools/check_recovery.py ./target/release/spanpaw --workers 12 --rounds 3
```

加上 `--interrupt-edit` 可测试 64 MiB 文件已经替换、仍在读回时的中断。使用已安装对应 Python MCP SDK 的独立环境，分别加 `--sdk 1` 和 `--sdk 2` 可复测跨会话查询与重试。`--smoke` 复测同键竞争、断线重连和上述计划，跳过需要控制强制中断时机的测试。
