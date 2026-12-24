#!/usr/bin/env python3
"""Compatibility entry point for scheduled jobs using the old Zeron path."""

import runpy
import sys
from pathlib import Path

if __name__ == "__main__":
    sys.argv.append("--include-zeron")
    runpy.run_path(
        str(Path(__file__).resolve().parents[1] / "sync/sync.py"), run_name="__main__"
    )
