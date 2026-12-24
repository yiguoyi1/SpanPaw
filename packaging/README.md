# Building release packages

Use a clean Git checkout, stable Rust and Python 3.11 or newer. Run the commands from the repository root. Build on the operating system and architecture you intend to ship.

```sh
export TEST_TMPDIR="$(python3 -c 'from pathlib import Path; import tempfile; print(Path(tempfile.gettempdir()).resolve())')"
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked
python3 -B tools/package_release.py ./target/release/spanpaw --output dist --source
python3 -B tools/check_release.py dist/SpanPaw-v*-*-*.zip
```

In PowerShell use these commands for packaging and verification. Use an empty output directory so the check picks up a single host build.

```powershell
python -B tools/package_release.py .\target\release\spanpaw.exe --output dist --source
$zip = Get-ChildItem -LiteralPath dist -Filter 'SpanPaw-v*-windows-*.zip'
python -B tools/check_release.py $zip.FullName
```

The optional `--source` flag builds a separate `SpanPaw-v<VERSION>-source.zip` from the clean, committed Git tree. It includes all tracked content, including the project license and artwork. It excludes Git history, untracked files and local build products. Review the actual tree and the rights for all assets before sharing. Build the project from the unpacked source with Cargo alone. To run packaging scripts, use a clean Git checkout. Keep the ZIP and its matching SHA-256 together. When present beside the native archive, `check_release.py` verifies the source ZIP file list, metadata, checksum and contents against the committed Git blobs.

The manual **Build and verify release packages** workflow runs native checks on Windows x64, Linux x86-64 and macOS on Apple silicon. Linux also mounts a disposable XFS image in the runner's temporary directory. The workflow requires a successful `FICLONE` in a real staged edit, checks the original handle and the resulting bytes, then measures a 32 MiB edit alongside Python's full-copy and FICLONE replacements. The timing is informational. The workflow has read-only repository access, retains artifacts for seven days and never publishes a release. Each native ZIP contains the executable, a bilingual offline tour in `showcase.html`, bilingual homepages and guides, tracked examples, an optional skill, workflow checks and their reference scripts, the [MITNC-1.0 project license](../LICENSE) and separate dependency notices. The executable runs independently. Python is needed only for optional verification scripts. Only run the verification script on trusted builds. It executes the extracted program.

The release check extracts the kit into a fresh directory. It verifies the command tables and option lists in both languages against live CLI help and MCP schemas. It replays the quickstart, the ZIP edit and the repository examples, then compares the shipped interface bytes with the measurements in the kit. Use the [contributor checks](../CONTRIBUTING.md#documentation) to recount tokens or update the tables. It exercises ranked counts, the latest error, exact record and JSON copies, bookmarks, a version-checked copy and failure cases. It also checks all three generated client formats and starts the read-only server from both the ZIP and MCPB. A final pass runs workflow checks from the unpacked ZIP with Python's standard library, including a 1 MiB log with a 4 KiB search cap. The full [log replay](../tools/check_log_window.py) uses a temporary 128 MiB file and optionally compares the last context against ripgrep.

For v0.9.5, publish only verified native ZIPs and MCPBs with their SHA-256 files, the tagged source ZIP and checksum, the Windows bundle descriptor and the combined `SHA256SUMS` file. Verify that the packaged binary matches the MCPB entry byte for byte for each target. When moving archives between runners, check the artifact digest and the native file checksums separately. Verify the public downloads after publishing.

## Check an independent build

The x86_64-pc-windows-gnu target disables the linker's wall-clock PE timestamp. For a reproducibility check, build an unpacked source ZIP in a fresh target directory. Keep the Rust version, target, lockfile, features, linker, tool paths and build flags consistent. Map both source roots to the same logical path with `--remap-path-prefix`. A local Windows GNU installation can use the following in each source directory, with a separate Cargo target directory for each build.

```powershell
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$rustHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $HOME '.rustup' }
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-C', 'link-self-contained=yes',
    "--remap-path-prefix=$((Get-Location).Path)=.",
    "--remap-path-prefix=$cargoHome=/cargo",
    "--remap-path-prefix=$rustHome=/rust"
) -join [char]31
cargo build --release --locked
```

The v0.9.5 Windows release check uses Rust 1.100.1 and the GNU host target on Windows x64. These flags affect only the current shell and its child processes. In the Git checkout, use `python -B tools/check_release.py <native-zip> --rebuilt <independent-binary>` to compare every byte before running the rest of the checks. Cross-toolchain equivalence is untested.

## Optional Codex discovery check

The portable ZIP includes the same Markdown skill in `skills/query-local-files` for manual installation and `.agents/skills/query-local-files` for project discovery. Neither copy changes global settings. Extract a trusted package, open its `SpanPaw` directory, and run the check below.

```sh
python -B tools/check_codex.py .
```

This optional check needs Python 3.11+ and a local Codex CLI. It creates a temporary project with the packaged skill, prints a configuration into an isolated home, then uses the [Codex app server](https://developers.openai.com/codex/app-server) to verify skill and tool discovery. It never sends an agent turn. The regular package test checks the bundled files without requiring Codex.

For an end-to-end local check, run `python -B tools/check_codex.py . --exercise`. This uses `thread/start` with an ephemeral read-only thread and `mcpServer/tool/call` to exercise all five read-only tools through Codex. It checks one search across five file types, a ranking, exact file reconstruction, PDF, Office, ZIP, gzip, image blocks, a thumbnail and sparse byte offsets. Tool calls are explicit. The test does not measure model choice. The 0.6.0 exercise was checked on Codex CLI 0.177.4. Clients without the required call support can use the discovery check without `--exercise`.

## Desktop bundle and registry

The build script combines the templates in this folder with the native binary, Cargo version and platform. Install the resulting `.mcpb` only in a compatible client on the matching platform. Installation requires a folder selection. The server uses local stdio and grants no writes. The bundle contains no project illustrations or sample files.

Windows x64 release builds generate a candidate `server.json` with the bundle's actual SHA-256 and intended versioned URL. Development builds tagged `-dev.N` skip that file. Keep it with the exact artifact that produced it. Rebuilds on different compilers or hosts can have different digests. Before any separate registry submission, verify that the final hosted file is publicly reachable and matches that digest. A private draft cannot be indexed by the public registry.

## Protocol verification

- Use Python 3.11+ with `mcp==2.4.1` for `python -B tools/check_mcp2.py <executable>`. It checks protocol selection, paging, read-only calls, create-only copies, pipeline results and guarded edits in a temporary folder.
- In a separate environment with `mcp==1.30.0` and `tiktoken`, run `python -B tools/check_interop.py <executable>` for the legacy handshake and token boundaries. Both scripts use `TEST_TMPDIR` if set.

## Attributions

Chiikawa © nagano. 本演示文稿中的相关角色插图由 AI 辅助生成，仅用于非商业开源项目展示，与原作及其版权方无关联。

Chiikawa © nagano. The character illustrations in this presentation were created with AI assistance solely for a noncommercial open-source project showcase. This project is unaffiliated with the original work or its rights holders.

The ZIP and MCPB both contain the project license. The MCPB manifest identifies it as `LicenseRef-MITNC-1.0`. Cargo reads the full text from `LICENSE`. Keep third-party notices separate when redistributing either artifact.

The built-in PDF Symbol character map derives from [Adobe Symbol Encoding to Unicode](https://www.unicode.org/Public/MAPPINGS/VENDORS/ADOBE/symbol.txt). The [original notice](licenses/adobe-symbol.txt) ships in both distribution packages.

The notices use Cargo metadata and the Rust sysroot for the host target. The pinned tokenizer crate omits the workspace-level license. The two license texts included here correspond to [tiktoken-rs](https://github.com/zurawiki/tiktoken-rs/tree/72a5a800651a1cea1ad609292446ba02c80e3bcd) and [tiktoken](https://github.com/openai/tiktoken). Review the notices again when dependencies change. The software license does not grant rights to third-party characters in artwork.
