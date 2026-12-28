"""Exercise the real stdio servers. Run after cargo build --workspace."""
from pathlib import Path
import json
import os
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
tools = Path(sys.argv[1]) if len(sys.argv) > 1 else root / "target" / "debug"


def launch(name, *args):
    program = tools / (name + (".exe" if os.name == "nt" else ""))
    return subprocess.Popen([program, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE)


def send(proc, **message):
    data = json.dumps(message).encode()
    proc.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
    proc.stdin.flush()


def read(proc):
    size = 0
    while True:
        line = proc.stdout.readline()
        assert line, "unexpected EOF"
        if not line.strip():
            break
        if line.startswith(b"Content-Length:"):
            size = int(line.split(b":")[1])
    return json.loads(proc.stdout.read(size))


with launch("rlang-debug", "--dap") as dap:
    def request(seq, command, **arguments):
        send(dap, seq=seq, type="request", command=command, arguments=arguments)
        reply = read(dap)
        assert reply["request_seq"] == seq and reply["success"], reply
        return reply["body"]

    request(1, "initialize")
    assert read(dap)["event"] == "initialized"
    request(2, "launch", program=str(root / "examples/loops.rl"))
    request(3, "setBreakpoints", breakpoints=[{"line": 1}])
    request(4, "configurationDone")
    assert read(dap)["event"] == "stopped"
    assert request(5, "stackTrace")["stackFrames"][0]["line"] == 1
    request(6, "stepIn", threadId=1)
    assert read(dap)["event"] == "stopped"
    request(7, "continue", threadId=1)
    output = []
    while True:
        event = read(dap)
        if event["event"] == "output":
            output.append(event["body"]["output"])
        if event["event"] == "terminated":
            break
    assert "".join(output).splitlines() == ["15", "15"], output

with launch("rlang-lsp") as lsp:
    send(lsp, jsonrpc="2.0", id=1, method="initialize", params={})
    assert "capabilities" in read(lsp)["result"]
    send(lsp, jsonrpc="2.0", method="initialized", params={})
    send(lsp, jsonrpc="2.0", method="textDocument/didOpen", params={
        "textDocument": {"uri": "file:///broken.rl", "languageId": "rlang",
                         "version": 1, "text": "say missing_name\n"}})
    assert read(lsp)["params"]["diagnostics"]
    send(lsp, jsonrpc="2.0", id=2, method="shutdown", params=None)
    assert read(lsp)["id"] == 2
    send(lsp, jsonrpc="2.0", method="exit")
print("DAP and LSP checks passed")
