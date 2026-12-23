# Contributing · 参与贡献

Start with a small reproducible task. Include a synthetic file or a generator, expected locations, expected output and the smallest command or MCP request that demonstrates the issue. Keep paths relative to the selected root. Read the [license](LICENSE) before contributing.

请先给出能复现问题的最小任务，用合成输入或生成程序说明位置、预期结果、实际输出和对应命令。使用相对路径。提交前请阅读[许可](LICENSE)。

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked
python3 -B tools/check_multiformat.py ./target/release/spanpaw
python3 -B tools/render_evidence.py --check
```

On Windows use `python` and `.\target\release\spanpaw.exe`. Test a new selector in both CLI and MCP, including a small budget and an unfinished page. Run the applicable [workflow checks](docs/agent-use.md). Compare performance against an established reader with the same input and answer. State startup and cache conditions. Keep raw observations with timing and token claims. Update both homepages and guides.

新选择器请覆盖 CLI、MCP、小预算和续读。性能数据应与现有工具在同一输入和同一验收条件下对比，标明进程启动与缓存条件，保留原始记录。同步更新中英文首页和指南。请勿提交本机路径、真实业务文件、凭据或个人邮箱。

For sensitive issues see [SECURITY.md](SECURITY.md). The [packaging guide](packaging/README.md) covers local previews.
