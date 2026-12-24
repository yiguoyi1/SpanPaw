"""Rebuild original files from CLI and MCP full reads. Optionally compare GNU cat and jq.

Use the six bundled cases by default. --tracked reads every regular file
tracked by Git in this checkout. jq gets the original bytes on stdin so CRLF
survives its Windows input handling. No file contents or cursors go in the report.
"""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
SAMPLES = ("probes.csv", "traffic.jsonl", "workflow-v0.4.1.json", "cli-tasks-v0.4.0.json",
           "bench-v0.1.0.jsonl", "diagnostic.bin")
META = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}}


def run(command, data=None):
    result = subprocess.run(command, cwd=ROOT, capture_output=True, input=data, timeout=60, check=True)
    return result.stdout


def check(ok, where):
    if not ok:
        raise ValueError(where)


def chunk(page):
    if "data_b64" in page:
        check("text" not in page, "mixed representations")
        return base64.b64decode(page["data_b64"], validate=True)
    prefix = "\ufeff" if page.get("bom") else ""
    return (prefix + page["text"]).encode(page["encoding"])


def measure(data, enc):
    result = {"bytes": len(data)}
    if enc is not None:
        result["tokens"] = len(enc.encode_ordinary(data.decode("utf-8")))
    return result


def read_file(name, args):
    path = ROOT / name
    check(path.resolve().is_relative_to(ROOT) and not path.is_symlink() and path.is_file(), name)
    raw = path.read_bytes()
    check(run([args.exe, "write", "-", "--from=" + name]) == raw, f"raw transfer for {name}")
    if args.cat:
        check(run([args.cat, "--", name]) == raw, f"cat bytes for {name}")
    options = {"resource": name, "full": True, "compact": True}
    cli = [args.exe, "read", "--full", "--compact"]
    for key in ("max_bytes", "max_tokens"):
        value = getattr(args, key)
        if value is not None:
            options[key] = value
            cli.extend(["--" + key.replace("_", "-"), str(value)])
    cursor, version, encoding, offset = None, None, None, 0
    frames, pages, sizes = [], [], []
    while True:
        wire = run([*cli, *(["--cursor", cursor] if cursor else []), "--", name])
        page = json.loads(wire)
        check(page["state"] in ("more", "done"), f"{name} at {offset}")
        if not pages:
            version, encoding = page["version"], page.get("encoding", "binary")
        check(version and page["version"] == version and page["start"] == offset, name)
        check(page["size_bytes"] == len(raw) and page.get("encoding", "binary") == encoding, name)
        end = page["end"]
        check(offset < end <= len(raw) or (not raw and end == 0), f"progress for {name}")
        check(chunk(page) == raw[offset:end], f"source range for {name} at {offset}")
        size = measure(wire, args.encoder)
        check(size["bytes"] <= (args.max_bytes or 32768), f"byte budget for {name}")
        if args.max_tokens:
            check(size["tokens"] <= args.max_tokens, f"token budget for {name}")
        sizes.append(size)
        arguments = dict(options, cursor=cursor) if cursor else options
        frames.append({"jsonrpc": "2.0", "id": len(frames), "method": "tools/call",
                       "params": {"_meta": META, "name": "io_read", "arguments": arguments}})
        pages.append(page)
        offset, cursor = end, page["next"]
        if page["state"] == "done":
            check(offset == len(raw) and cursor is None, f"completion for {name}")
            break
        check(cursor and offset < len(raw), f"continuation for {name}")

    stdin = "".join(json.dumps(frame) + "\n" for frame in frames).encode()
    responses = run([args.exe, "mcp", "--root", ".", "--tools", "read"], stdin).splitlines()
    check(len(responses) == len(pages), f"MCP page count for {name}")
    for i, (reply, page) in enumerate(zip(responses, pages)):
        frame = json.loads(reply)
        result = frame["result"]
        check(frame["id"] == i and not result["isError"], f"MCP status for {name}")
        check(result["structuredContent"] == page == json.loads(result["content"][0]["text"]),
              f"MCP parity for {name} page {i+1}")
    item = {"file": name, "bytes": len(raw), "sha256": hashlib.sha256(raw).hexdigest(),
            "encoding": encoding, "pages": len(pages),
            "spanpaw": {key: sum(s[key] for s in sizes) for key in sizes[0]}}
    if encoding == "utf-8" and not raw.startswith(b"\xef\xbb\xbf"):
        if args.cat:
            item["cat"] = measure(raw, args.encoder)
        if args.jq:
            quoted = run([args.jq, "-bRs", "."], raw)
            check(json.loads(quoted).encode("utf-8") == raw, f"jq text for {name}")
            item["jq"] = measure(quoted, args.encoder)
    return item


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--tracked", action="store_true")
    parser.add_argument("--tokens", action="store_true", help="Use tiktoken o200k_base")
    parser.add_argument("--cat", help="GNU cat command")
    parser.add_argument("--jq", help="jq command")
    parser.add_argument("--max-bytes", type=int)
    parser.add_argument("--max-tokens", type=int, help="Also enables token counting")
    args = parser.parse_args()
    args.exe = args.exe.resolve(strict=True)
    versions = {"spanpaw": run([args.exe, "--version"]).decode().strip()}
    for cmd in ("cat", "jq"):
        if tool := getattr(args, cmd):
            versions[cmd] = run([tool, "--version"]).decode().splitlines()[0]
    args.encoder = None
    if args.tokens or args.max_tokens is not None:
        import tiktoken
        args.encoder = tiktoken.get_encoding("o200k_base")
        versions.update(tiktoken=tiktoken.__version__, encoding=args.encoder.name)
    names = ["examples/" + n for n in SAMPLES]
    if args.tracked:
        names = run(["git", "ls-files", "-z"]).decode().rstrip("\0").split("\0")
    results = [read_file(name, args) for name in names]
    print(json.dumps({"versions": versions, "limits": {"max_bytes": args.max_bytes or 32768,
                      "max_tokens": args.max_tokens}, "files": len(results),
                      "cli_mcp_pairs": sum(r["pages"] for r in results),
                      "single_page": sum(r["pages"] == 1 for r in results),
                      "source_bytes": sum(r["bytes"] for r in results),
                      "results": results}, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
