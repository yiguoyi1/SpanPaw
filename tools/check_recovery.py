"""Exercise receipt recovery with real subprocesses, lost MCP output and interrupted plans.

Only terminates children created here. All inputs and journals are disposable.
This does not emulate a power failure, disk failure or malicious operator.
"""
import argparse
import asyncio
from contextlib import asynccontextmanager
import os
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import tempfile
import threading
import time

from check_workflow import check

GRANT = ["--root", "data", "--receipt-dir", "state"]


def call(exe, root, args, allowed=(0,)):
    child = subprocess.run([exe, *args], cwd=root, capture_output=True, timeout=30)
    check(child.returncode in allowed, (args, child.returncode, child.stdout, child.stderr))
    return json.loads(child.stdout)


def contest(exe, root, workers, identical):
    """Competing creates use distinct targets, so destination guards cannot hide a bad claim."""
    start = threading.Barrier(workers, timeout=20)

    def launch(i):
        target = f"attempt-{0 if identical else i}.txt"
        start.wait()
        result = call(exe, root, ["write", target, "--text", target, *GRANT,
                                  "--idempotency-key", "race"], (0, 4, 6))
        if result.get("committed") is True:
            return "replay" if result.get("replayed") else "first"
        return result["error"]["code"]

    with ThreadPoolExecutor(max_workers=workers) as pool:
        results = Counter(pool.map(launch, range(workers)))
    check(results["first"] == 1, results)
    expected = {"first", "COMMIT_UNKNOWN", "replay" if identical else "IDEMPOTENCY_CONFLICT"}
    check(set(results) <= expected, results)
    files = list((root / "data").glob("attempt-*.txt"))
    check(len(files) == 1 and files[0].read_text("utf8") == files[0].name, files)
    check(len(list((root / "state").iterdir())) == 1, "more than one journal")
    after = call(exe, root, ["status", "race", *GRANT, "--check", files[0].name])
    check(after["observed"]["state"] == "version_matches", after)
    return dict(results)


def frame(i, method, params):
    return (json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n").encode()


def invoke(i, name, args):
    return frame(i, "tools/call", {"name": "io_" + name, "arguments": args})


def disconnect(exe, root, strategy):
    log = root / "data" / "service.log"
    log.write_bytes(b"one\r\n")
    version = call(exe, root, ["inspect", log.name, "--root", "data"])["version"]
    request = {"idempotency_key": "append", "mode": "append", "strategy": strategy,
               "if_version": version, "text": "two\r\n", "resource": log.name}
    args = [exe, "mcp", *GRANT, "--write-root", ".", "--allow-edit", "--tools", "write,status"]
    init = frame(1, "initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                   "clientInfo": {"name": "recovery", "version": "1"}})
    ready = b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n'
    with subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE) as server:
        try:
            server.stdin.write(init)
            server.stdin.flush()
            check("result" in json.loads(server.stdout.readline()), "initialization failed")
            # Close only the consumer. The mutation still reaches the server.
            server.stdout.close()
            server.stdin.write(ready + invoke(2, "write", request))
            server.stdin.close()
            server.wait(timeout=20)
        finally:
            if server.poll() is None:
                server.kill()
                server.wait(timeout=10)
    check(log.read_bytes() == b"one\r\ntwo\r\n", "append not published before reconnect")
    probe = {"idempotency_key": "append", "check": log.name}
    frames = init + ready + invoke(2, "status", probe) + invoke(3, "write", request)
    again = subprocess.run(args, cwd=root, input=frames, capture_output=True, timeout=20, check=True)
    responses = [json.loads(line)["result"] for line in again.stdout.splitlines()]
    status, replay = [r["structuredContent"] for r in responses[1:]]
    check(replay["replayed"] and replay["version"] == status["receipt"]["version"], responses)
    expected = "append_matches" if strategy == "direct" else "version_matches"
    check(status["observed"]["state"] == expected, status)
    if strategy == "direct":
        check(status["observed"]["same_file"], status)
        check(status["observed"]["range"] == {"start": 5, "end": 10, "available_bytes": 5}, status)
    check(log.read_bytes() == b"one\r\ntwo\r\n", "duplicate append")
    return {"copies": 1, "observation": expected, "replayed": True}


def interrupt(exe, root, after_first):
    # Leave time to observe the claim / confirmed prefix while the same
    # process is scanning. No test-only hooks in the production executable.
    data = root / "data"
    (data / "in.txt").write_bytes(b"original\r\n")
    with (data / "scan.log").open("xb") as f:
        block = b"INFO request ok\n" * 65536
        for _ in range(64):
            f.write(block)
    scan = {"id": "slow", "op": "search", "resource": "scan.log", "contains": "missing", "count": True}
    steps = [{"id": "source", "op": "read", "resource": "in.txt", "lines": "1", "return": "ref"},
             {"id": "keep", "op": "write", "resource": "one.txt", "from_ref": "source"},
             {"id": "later", "op": "write", "resource": "two.txt", "from_ref": "source"}]
    steps.insert(2 if after_first else 0, scan)
    (data / "plan.json").write_text(json.dumps({"steps": steps}), encoding="utf8")
    args = ["pipeline", "--file", "plan.json", *GRANT, "--idempotency-key", "break"]
    marker = b'"confirm":' if after_first else b'"begin":'
    with subprocess.Popen([exe, *args], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        try:
            deadline = time.monotonic() + 20
            while proc.poll() is None and time.monotonic() < deadline:
                log = next((root / "state").glob("*.jsonl"), None)
                if log and marker in log.read_bytes():
                    proc.kill()
                    proc.wait(timeout=5)
                    break
                time.sleep(0.001)
            else:
                raise RuntimeError("Missed the interruption point. Check scan size and subprocess errors.")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5)
    checks = ["--check", "one.txt"] if after_first else []
    status = call(exe, root, ["status", "break", *GRANT, *checks], (6,))
    check(status["state"] == "unknown" and status["committed"] is None, status)
    check(status.get("confirmed", []) == (["keep"] if after_first else []), status)
    if after_first:
        check(status["steps"]["keep"]["version"] == status["observed"]["version"], status)
        check((data / "one.txt").read_bytes() == b"original\r\n", "unexpected prefix bytes")
    (data / "in.txt").write_bytes(b"modified\r\n")
    again = call(exe, root, args, (6,))
    check(again["error"]["code"] == "COMMIT_UNKNOWN", again)
    check((data / "one.txt").exists() == after_first and not (data / "two.txt").exists(), "resumed")
    return {"state": status["state"], "confirmed": status.get("confirmed", []), "resumed": False}


def interrupt_verification(exe, root):
    """Observe replacement of an existing file, then interrupt its full readback."""
    data = root / "data"
    src = data / "review.bin"
    backup = data / "before.bin"
    block = b"A" * (1 << 20)
    with src.open("xb") as out:
        for _ in range(64):
            out.write(block)
    original = src.stat().st_ino
    common = ["edit", src.name, "--bytes", "0:1", "--base64", "WA==", "--backup", backup.name]
    dry = call(exe, root, [*common, "--root", "data", "--dry-run"])
    check(not dry["committed"] and not backup.exists(), "preview mutated a file")
    args = [*common, "--if-plan", dry["plan"], "--verify", *GRANT, "--idempotency-key", "review"]
    with subprocess.Popen([exe, *args], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        try:
            deadline = time.monotonic() + 30
            while proc.poll() is None and time.monotonic() < deadline:
                if backup.exists() and src.stat().st_ino != original:
                    proc.kill()
                    proc.wait(timeout=5)
                    break
                time.sleep(0.001)
            else:
                raise RuntimeError("Did not observe replacement during the full verification pass")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5)
    final_ids = (src.stat().st_ino, backup.stat().st_ino)
    for file in (src, backup):
        info = call(exe, root, ["status", "review", "--check", file.name, *GRANT], (6,))
        check(info["observed"]["state"] == "version_matches", info)
        check(info["committed"] is None and info["state"] == "unknown", info)
        check("verified" not in info, "unconfirmed readback")
    retry = call(exe, root, args, (6,))
    check(retry["error"]["code"] == "COMMIT_UNKNOWN", retry)
    check((src.stat().st_ino, backup.stat().st_ino) == final_ids, "replaced on retry")
    with src.open("rb") as result, backup.open("rb") as saved:
        for i in range(64):
            check(saved.read(len(block)) == block, "wrong backup")
            check(result.read(len(block)) == (block if i else b"X" + block[1:]), "wrong result")
        check(not result.read(1) and not saved.read(1), "unexpected extra bytes")
    return {"bytes_each": 64 * len(block), "state": "unknown", "target_and_backup_match": True}


@asynccontextmanager
async def client_for(sdk, exe, options):
    # Each invocation starts a fresh server, including the second lookup.
    from mcp import StdioServerParameters

    env = {name: os.environ[name] for name in ("TEMP", "TMP", "TMPDIR") if name in os.environ}
    server = StdioServerParameters(command=str(exe), args=options, env=env)
    if sdk == 1:
        from mcp import ClientSession
        from mcp.client.stdio import stdio_client
        async with stdio_client(server) as streams:
            async with ClientSession(*streams) as client:
                await client.initialize()
                yield client
    else:
        from mcp import Client
        async with Client(server, read_timeout_seconds=20) as client:
            yield client


async def sdk_resume(sdk, exe, root):
    from importlib.metadata import version

    data, store = root / "data", root / "state"
    (data / "out").mkdir(parents=True)
    store.mkdir()
    (data / "input.log").write_bytes(b"ok\r\nerror 42\r\n")
    tools = "read,search,write,edit,diff,pipeline,status"
    options = ["mcp", "--root", str(data), "--write-root", "out", "--allow-edit",
               "--receipt-dir", str(store), "--tools", tools, "--structured-only"]
    dest = data / "out/proof.log"
    plan = {"idempotency_key": "export", "steps": [
        {"op": "search", "id": "hit", "resource": "input.log", "contains": "error",
         "return": "ref", "expect_count": 1},
        {"op": "read", "id": "cite", "resource": "input.log", "lines": "2",
         "return": "ref", "expect_same_ranges": "hit"},
        {"op": "write", "id": "save", "resource": "out/proof.log", "from_ref": "hit"},
        {"op": "diff", "id": "verify", "resource": "out/proof.log", "from_ref": "hit",
         "expect_equal": True}]}

    async def invoke_rpc(client, name, args, fail=False):
        answer = await client.call_tool("io_" + name, args)
        failed = answer.isError if sdk == 1 else answer.is_error
        check(failed == fail and not answer.content, answer)
        return answer.structuredContent if sdk == 1 else answer.structured_content

    async with client_for(sdk, exe, options) as client:
        listed = {tool.name for tool in (await client.list_tools()).tools}
        check(listed == {"io_" + op for op in tools.split(",")}, listed)
        result = await invoke_rpc(client, "pipeline", plan)
        check(result["results"]["verify"]["equal"] and result["committed"] == ["save"], result)
        check(dest.read_bytes() == b"error 42\r\n", "wrong export")
        preview = await invoke_rpc(client, "edit", {
            "resource": "out/proof.log", "old": "42", "new": "43", "dry_run": True, "reuse": True})
        apply = {"resource": "out/proof.log", "if_plan": preview["plan"], "verify": True,
                 "reuse": True, "idempotency_key": "edit"}
        approved = await invoke_rpc(client, "edit", apply)
        check(approved["committed"] and approved["verified"], approved)
    async with client_for(sdk, exe, options) as client:
        for key, state in [("export", "different"), ("edit", "version_matches")]:
            after = await invoke_rpc(client, "status", {"idempotency_key": key, "check": "out/proof.log"})
            check(after["observed"]["state"] == state, after)
        prior = await invoke_rpc(client, "pipeline", plan)
        check(prior["replayed"] and prior["steps"]["save"]["version"] == approved["previous_version"], prior)
        replay = await invoke_rpc(client, "edit", apply)
        check(prior["steps"]["save"]["matches"] == 1 and prior["steps"]["save"]["bytes_written"] == 10, prior)
        check(replay["replayed"] and replay["version"] == approved["version"], replay)
        check(replay["change_count"] == approved["change_count"] == 1, replay)
        conflict = await invoke_rpc(client, "pipeline", dict(plan, max_ranges=10), True)
        check(conflict["error"]["code"] == "IDEMPOTENCY_CONFLICT", conflict)
    check(dest.read_bytes() == b"error 43\r\n", "replay changed the output")
    return {"sdk": version("mcp"), "sessions": 2, "replayed": ["pipeline", "edit"], "updated": True}


def citation(exe, root):
    """A fixed source must not turn a failed retry into a newly approved export."""
    from check_proof import EXAMPLES, GUARDED, OUTPUT, RECORD, inputs

    data, store = root / "data", root / "state"
    data.mkdir()
    store.mkdir()
    inputs(exe, data, "order", GUARDED)
    plan = ["pipeline", "--file", GUARDED, *GRANT, "--idempotency-key"]
    failed = call(exe, root, [*plan, "wrong-line"], (4,))
    dest = data / OUTPUT
    check(failed["failed"] == "line21" and failed["error"]["code"] == "RANGE_MISMATCH", failed)
    check(failed["committed"] == [] and not dest.exists(), "bad citation was written")

    source = data / "examples/traffic.jsonl"
    source.write_bytes((EXAMPLES / source.name).read_bytes())
    refused = call(exe, root, [*plan, "wrong-line"], (4,))
    check(refused["replayed"] and refused["failed"] == "line21" and not dest.exists(), refused)
    check(refused["error"]["code"] == "RANGE_MISMATCH", refused)

    # A separately approved test run. Discard the first successful response.
    original = call(exe, root, ["inspect", "examples/traffic.jsonl", "--root", "data"])["version"]
    subprocess.run([exe, *plan, "proof-20"], cwd=root, stdout=subprocess.DEVNULL, check=True, timeout=30)
    check(dest.read_bytes() == RECORD, "unexpected export bytes")
    source.unlink()
    info = call(exe, root, ["status", "proof-20", *GRANT, "--check", OUTPUT])
    receipt = info["receipt"]
    check(receipt["committed"] == ["save"] and receipt["completed"] == 12, receipt)
    saved = receipt["steps"]["save"]
    check(saved["matches"] == 1 and saved["bytes_written"] == len(RECORD), saved)
    check(saved["source"] == {"version": original}, saved)
    check(info["observed"] == {"state": "version_matches", "version": saved["version"]}, info)
    replay = call(exe, root, [*plan, "proof-20"])
    check(replay.pop("replayed") and replay == receipt and dest.read_bytes() == RECORD, replay)
    for log in store.glob("*.jsonl"):
        text = log.read_bytes()
        for private in (b"traffic.jsonl", b"request-20.jsonl", b"incident.zip", b"proof-20", b"wrong-line", b"service = web"):
            check(private not in text, "unexpected private input in journal")
    return {"completed": 12, "bytes": len(RECORD), "matches": 1, "blocked_then_replayed": True,
            "original_source_version": True, "replayed_without_source": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--workers", type=int, default=12, choices=range(2, 33))
    parser.add_argument("--rounds", type=int, default=1)
    faults = parser.add_mutually_exclusive_group()
    faults.add_argument("--smoke", action="store_true", help="Skip the two timing-sensitive kill tests")
    faults.add_argument("--interrupt-edit", action="store_true",
                        help="Also kill one child during verification of a 64 MiB replacement with backup")
    parser.add_argument("--sdk", type=int, choices=(1, 2), help="Also check two sessions with this installed Python MCP SDK")
    args = parser.parse_args()
    if not 1 <= args.rounds <= 100:
        parser.error("Use 1 to 100 rounds.")
    exe = args.binary.resolve(strict=True)
    results = []
    cases = [
        ("same", contest, [args.workers, True]), ("different", contest, [args.workers, False]),
        ("direct", disconnect, ["direct"]), ("staged", disconnect, ["staged"]),
    ]
    if not args.smoke:
        cases.extend([("before", interrupt, [False]), ("after", interrupt, [True])])
    for _ in range(args.rounds):
        row = {}
        for name, fn, params in cases:
            with tempfile.TemporaryDirectory(prefix="spanpaw-recovery-", dir=args.temp_dir) as tmp:
                root = Path(tmp)
                (root / "data").mkdir()
                (root / "state").mkdir()
                row[name] = fn(exe, root, *params)
        results.append(row)
    report = {"rounds": args.rounds, "workers": args.workers, "cases": results}
    with tempfile.TemporaryDirectory(prefix="spanpaw-proof-", dir=args.temp_dir) as tmp:
        report["citation"] = citation(exe, Path(tmp))
    if args.interrupt_edit:
        with tempfile.TemporaryDirectory(prefix="spanpaw-verify-", dir=args.temp_dir) as tmp:
            root = Path(tmp)
            (root / "data").mkdir()
            (root / "state").mkdir()
            report["interrupted_edit"] = interrupt_verification(exe, root)
    if args.sdk:
        with tempfile.TemporaryDirectory(prefix="spanpaw-reconnect-", dir=args.temp_dir) as tmp:
            report["reconnect"] = asyncio.run(sdk_resume(args.sdk, exe, Path(tmp)))
    print(json.dumps(report))


if __name__ == "__main__":
    main()
