"""Median wall time for separate compiler and execution stages."""
from pathlib import Path
from statistics import median
import os
import subprocess
import sys
import tempfile
import time

tool = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as tmp:
    source = Path(tmp) / "fib.rl"
    example = Path(__file__).resolve().parents[1] / "examples" / "fibonacci.rl"
    source.write_text(example.read_text().replace("say fib(10)", "say fib(30)"))
    binary = Path(tmp) / ("fib.exe" if os.name == "nt" else "fib")
    for label, args in [("check", [tool, "check", source]),
                        ("build", [tool, "build", source, "--release", "-o", binary]),
                        ("run", [binary])]:
        timings = []
        for _ in range(6):
            start = time.perf_counter()
            result = subprocess.run(args, capture_output=True, check=True)
            timings.append(time.perf_counter() - start)
            if label == "run":
                assert result.stdout.strip() == b"832040"
        print(f"{label}: {median(timings[1:])*1000:.2f} ms (median of 5 warm runs)")
