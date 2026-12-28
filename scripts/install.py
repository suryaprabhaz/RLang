"""Build and install a matched compiler, runtime and developer tools."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--prefix", type=Path, default=Path.home() / ".rlang")
parser.add_argument("--debug", action="store_true", help="build without release optimizations")
args = parser.parse_args()
target = root / "target"
command = ["cargo", "build", "--workspace", "--locked", "--target-dir", str(target)]
if not args.debug:
    command.append("--release")
subprocess.run(command, cwd=root, check=True)
build = target / ("debug" if args.debug else "release")
dest = args.prefix.expanduser().resolve() / "bin"
dest.mkdir(parents=True, exist_ok=True)
windows = os.name == "nt"
files = [name + (".exe" if windows else "") for name in
         ("rlang", "rlpkg", "rlang-debug", "rlang-fmt", "rlang-lsp")]
files.append("rlang_runtime.lib" if windows else "librlang_runtime.a")
for filename in files:
    shutil.copy2(build / filename, dest / filename)
subprocess.run([dest / files[0], "doctor"], check=True)
print(f"Add {dest} to PATH. Keep the runtime next to the executables.")
