# Contributing · 参与贡献

Start with a small reproducible task. Include a synthetic file or a generator, expected locations, expected output and the smallest command or MCP request that demonstrates the issue. Keep paths relative to the selected root. Read the [license](LICENSE) before contributing.

请先给出能复现问题的最小任务，用合成输入或生成程序说明位置、预期结果、实际输出和对应命令。使用相对路径。提交前请阅读[许可](LICENSE)。

On macOS point `TEST_TMPDIR` at a physical directory before running the tests. SpanPaw checks each component of a permitted root, including the temporary directories used for fixtures.

macOS 上请先将 `TEST_TMPDIR` 指向解析符号链接后的真实目录。SpanPaw 会检查授权根目录的每一级路径，测试目录也遵循同一规则。

```sh
export TEST_TMPDIR="$(python3 -c 'from pathlib import Path; import tempfile; print(Path(tempfile.gettempdir()).resolve())')"
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked
python3 -B tools/check_reference.py ./target/release/spanpaw
python3 -B tools/check_entrypoints.py ./target/release/spanpaw
python3 -B tools/check_skill.py ./target/release/spanpaw
python3 -B tools/check_multiformat.py ./target/release/spanpaw
python3 -B tools/render_evidence.py --check
```

On Windows use `python` and `.\target\release\spanpaw.exe`. Test a new selector in both CLI and MCP, including a small budget and an unfinished page. Run the applicable [workflow checks](docs/agent-use.md). Compare performance against an established reader with the same input and answer. State startup and cache conditions. Keep raw observations with timing and token claims. Update both homepages and guides.

新选择器请覆盖 CLI、MCP、小预算和续读。性能数据应与现有工具在同一输入和同一验收条件下对比，标明进程启动与缓存条件，保留原始记录。同步更新中英文首页和指南。请勿提交本机路径、真实业务文件、凭据或个人邮箱。

## Documentation

The checks above use the standard library. Run them on the built executable. The release check repeats them inside the extracted kit. Keep examples synthetic. Add fixed replay cases for new workflows. Never run commands parsed from Markdown.

- **Command or option change.** Update CLI help, the MCP schema where applicable and both columns of [reference_notes.tsv](tools/reference_notes.tsv). Run `python3 -B tools/check_reference.py ./target/release/spanpaw --update`. Review the marked tables in the two READMEs and the two guides. Include a working example or an inline usage note for each option before the benchmarks on both homepages. Without `--update` the check compares the tables and examples without writing files.
- **Agent instructions or tool schema change.** Run `python3 -B tools/check_entrypoints.py ./target/release/spanpaw --measure` with `tiktoken`. Review the result before saving the UTF-8 JSON in `examples/agent-interface-v<VERSION>.json`. Keep historical reports. Update the costs in both languages and rerun with `--tokens` to recount. Optional `--office` uses openpyxl. To replay the shared quickstart, pass the v0.8.0 or v0.7.1 binary with `--published`. The v0.8.0 check includes bookmarks, previews, read-only MCP overlap and the stdin pipeline.

### 维护中英文说明

上面的检查只用 Python 标准库。打包检查会在解压后的目录再跑一遍。示例使用合成数据。为新流程添加固定参数的验证用例，避免直接执行 Markdown 里的命令。

- **新增命令或参数**时，同步 CLI 帮助、相关 MCP 定义和 [reference_notes.tsv](tools/reference_notes.tsv) 的中英文说明。用上面的 `--update` 命令刷新两份首页和两份指南中标记的表格，检查改动。每个选项都应在两个首页的实测部分之前有可用示例或行内用法说明。省略 `--update` 时只核对表格和示例，不写文件。
- **改动 Agent 入口或工具定义**时，用装有 `tiktoken` 的环境运行上面的 `--measure` 命令。先审阅结果，再将 UTF-8 JSON 保存到对应版本的 `examples/agent-interface-v<VERSION>.json`，保留历史报告。同步中英文数字后用 `--tokens` 重算。加 `--office` 可用 openpyxl 独立核对工作簿。传入已发布的 v0.8.0 或 v0.7.1 程序并加 `--published`，可单独复验共用入门示例。v0.8.0 额外检查书签、写入预览、只读 MCP 并发配置和从标准输入接收的流水线。

For sensitive issues see [SECURITY.md](SECURITY.md). The [packaging guide](packaging/README.md) covers local previews.
