"""Schedule the initialized standalone importer in the current macOS login."""

import argparse
import os
import plistlib
import re
import subprocess
import sys
import tempfile
from importlib.util import find_spec
from pathlib import Path

os.umask(0o077)
ROOT = Path.home() / ".local/share/tokenrail-sync"
STATE = ROOT / "import.json"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--codex-cli", type=Path, help="Absolute path to a signed-in Codex CLI"
    )
    parser.add_argument(
        "--cursor-cli",
        type=Path,
        help="Absolute Cursor Agent CLI path for model discovery",
    )
    parser.add_argument(
        "--cursor-runs",
        type=Path,
        help="Additional Cursor SDK agents directory containing runs.ndjson files",
    )
    parser.add_argument(
        "--cursor-model",
        action="append",
        default=[],
        help="Additional configured Cursor model ID (repeatable)",
    )
    parser.add_argument("--agy-cli", type=Path, help="Absolute Antigravity CLI path")
    parser.add_argument("--grok-cli", type=Path, help="Absolute Grok CLI path")
    parser.add_argument(
        "--auto-pricing",
        action="store_true",
        help="Refresh public API list prices and FX daily",
    )
    parser.add_argument(
        "--quota-cache", type=Path, help="Optional local usage-cache.json, no journals"
    )
    parser.add_argument(
        "--include-zeron",
        action="store_true",
        help="Also read local Zeron journals and quota cache",
    )
    args = parser.parse_args()
    if sys.version_info < (3, 14) or find_spec("compression.zstd") is None:
        parser.error("Requires Python 3.14+ with Zstandard")
    if sys.platform != "darwin" or not STATE.exists():
        parser.error("On macOS, run sync.py --init before scheduling")
    label = "local.tokenrail.sync"
    domain = f"gui/{os.getuid()}"
    plist = Path.home() / "Library/LaunchAgents" / (label + ".plist")
    target = ROOT / "sync.py"
    command = [sys.executable, "-I", str(target)]
    bins = []
    for name, path in (
        ("--codex-cli", args.codex_cli),
        ("--cursor-cli", args.cursor_cli),
        ("--agy-cli", args.agy_cli),
        ("--grok-cli", args.grok_cli),
    ):
        if path:
            if (
                not path.is_absolute()
                or not path.is_file()
                or not os.access(path, os.X_OK)
            ):
                parser.error(f"{name} must be an absolute executable file")
            command.extend([name, str(path)])
            bins.append(str(path.parent))
    command.append("--auto-pricing" if args.auto_pricing else "--no-auto-pricing")
    if args.cursor_runs:
        if not args.cursor_runs.is_absolute() or not args.cursor_runs.is_dir():
            parser.error(
                "--cursor-runs requires an absolute path to an agents directory"
            )
        command.extend(["--cursor-runs", str(args.cursor_runs)])
    if not args.cursor_cli and not args.cursor_model:
        command.append("--no-cursor-catalog")
    for ident in dict.fromkeys(args.cursor_model):
        if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._/-]{0,95}", ident):
            parser.error("Invalid Cursor model ID")
        command.extend(["--cursor-model", ident])
    if args.quota_cache:
        if not args.quota_cache.is_absolute() or not args.quota_cache.is_file():
            parser.error("--quota-cache requires an absolute path to a local file")
        command.extend(["--quota-cache", str(args.quota_cache)])
    if args.include_zeron:
        command.append("--include-zeron")
    env = {"HOME": str(Path.home())}
    if bins:
        env["PATH"] = ":".join(
            dict.fromkeys(
                bins + ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
            )
        )
    config = {
        "Label": label,
        "ProgramArguments": command,
        "RunAtLoad": True,
        "StartInterval": 30,
        "ThrottleInterval": 3,
        "EnvironmentVariables": env,
        "ProcessType": "Background",
        "LowPriorityIO": True,
    }
    plist.parent.mkdir(exist_ok=True, parents=True)
    source = Path(__file__).with_name("sync.py").read_bytes()
    feeds = ROOT / "feeds.py"
    new_feeds = Path(__file__).with_name("feeds.py").read_bytes()
    old_feeds = feeds.read_bytes() if feeds.exists() else None
    old_script = target.read_bytes() if target.exists() else None
    old_plist = plist.read_bytes() if plist.exists() else None
    if old_plist:
        previous = plistlib.loads(old_plist)
        if str(target) not in previous.get("ProgramArguments", []):
            parser.error(f"Another installation already uses {plist}")
    loaded = (
        subprocess.run(
            ["launchctl", "print", f"{domain}/{label}"],
            check=False,
            capture_output=True,
        ).returncode
        == 0
    )
    if loaded and not old_plist:
        parser.error("A different agent already owns this label")
    if loaded:
        subprocess.run(["launchctl", "bootout", f"{domain}/{label}"], check=True)
    try:
        replace(feeds, new_feeds)
        replace(target, source)
        replace(plist, plistlib.dumps(config))
        subprocess.run(["launchctl", "bootstrap", domain, str(plist)], check=True)
    except BaseException:
        replace(feeds, old_feeds)
        replace(target, old_script)
        replace(plist, old_plist)
        if loaded:
            subprocess.run(["launchctl", "bootstrap", domain, str(plist)], check=True)
        raise
    print(f"Scheduled {label} every 30 seconds")


def replace(path, data):
    if data is None:
        path.unlink(missing_ok=True)
        return
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as temp:
        temp.write(data)
    os.replace(temp.name, path)


if __name__ == "__main__":
    main()
