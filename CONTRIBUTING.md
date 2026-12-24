# Contributing · 参与贡献

Start with a small reproducible task. Include a synthetic file or a generator, expected locations, expected output and the smallest command or MCP request that demonstrates the issue. Keep paths relative to the selected root. Read the [license](LICENSE) before contributing.

请先给出能复现问题的最小任务，用合成输入或生成程序说明位置、预期结果、实际输出和对应命令。使用相对路径。提交前请阅读[许可](LICENSE)。

```sh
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

- **Command or option change.** Update CLI help, the MCP schema where applicable and both columns of [reference_notes.tsv](tools/reference_notes.tsv). Run `python3 -B tools/check_reference.py ./target/release/spanpaw --update`. Review the marked tables in the two READMEs and the two guides. Without `--update` this only checks the tables.
- **Agent instructions or tool schema change.** Run `python3 -B tools/check_entrypoints.py ./target/release/spanpaw --measure` with `tiktoken`. Review the result before saving the UTF-8 JSON in `examples/agent-interface-v<VERSION>.json`. Keep historical reports. Update the costs in both languages and rerun with `--tokens` to recount. Optional `--office` uses openpyxl. To verify the shared quickstart with the published v0.7.1 executable, pass that binary with `--published`.

### 维护中英文说明

上面的检查只用 Python 标准库。打包检查会在解压后的目录再跑一遍。示例使用合成数据。为新流程添加固定参数的验证用例，避免直接执行 Markdown 里的命令。

- **新增命令或参数**时，同步 CLI 帮助、相关 MCP 定义和 [reference_notes.tsv](tools/reference_notes.tsv) 的中英文说明。用上面的 `--update` 命令刷新两份首页和两份指南中标记的表格，检查改动。省略该选项只核对，不写文件。
- **改动 Agent 入口或工具定义**时，用装有 `tiktoken` 的环境运行上面的 `--measure` 命令。先审阅结果，再将 UTF-8 JSON 保存到对应版本的 `examples/agent-interface-v<VERSION>.json`，保留历史报告。同步中英文数字后用 `--tokens` 重算。加 `--office` 可用 openpyxl 独立核对工作簿。传入已发布的 v0.7.1 程序并加 `--published`，可单独复验新旧版本共用的入门示例。

For sensitive issues see [SECURITY.md](SECURITY.md). The [packaging guide](packaging/README.md) covers local previews.
