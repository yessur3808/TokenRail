# Zeron sync for TokenRail

This optional macOS helper reads local usage records. It runs once per invocation and requires Python 3.14 or newer with the standard library Zstandard module. Use a TokenRail build from this checkout. Earlier releases do not recognize the companion file and may duplicate usage.

## Set up

Quit TokenRail before the first import. From the repository root, run

```sh
python3 -I tools/zeron/sync.py --init
```

Open TokenRail and select **Live feed**. Run the following command whenever you want to refresh, or schedule it with a per-user LaunchAgent. Use absolute paths to the Python interpreter and script for scheduled runs.

```sh
python3 -I tools/zeron/sync.py --verify
```

If existing live models overlap the import, initialization stops to avoid adding the same history twice. Back up your ledger and reconcile those rows before retrying. Keep an existing helper's state directory when updating the script.

## Reading the numbers

- Codex uses per-response IDs when available. Claude Code uses request and message IDs. The helper prefers local records over Zeron journal events for the same agent, session and local day. Historical journal events without a reliable day may be skipped.
- Other sources include Cursor, Antigravity, Grok, OpenCode, Pi, Gemini CLI, Copilot and Devin CLI when local logs contain supported counters. Missing logs and cloud-only activity can leave gaps.
- With both limits set to zero, a model shows its account's usage window. Models sharing an account can show the same percentage. Claude shows the session and, when available with Details enabled, the week. Codex uses the weekly window when available. Cursor uses the Cursor window. Changing the token history period does not change these windows.
- Missing, expired, ambiguous or errored account readings display a dash. Readings expire after 15 minutes or at the provider reset, whichever comes first. The script reads Zeron's local usage cache without signing in to providers.
- New tokens include uncached input, output and cache writes. Processed totals also include cache reads. Set a positive daily spend or token limit to use ordinary TokenRail budget tracking instead.

## Files and capture

The script reads local session files, which can contain conversation text. It stores counters, model labels, hashed identifiers, scan offsets, sync state and a backup of the original ledger under `~/.local/share/tokenrail-sync`. It updates `usage.json` and writes filtered account windows to `account-usage.json` in `~/Library/Application Support/TokenRail`. Keep these files private.

While the companion file exists, native capture skips the overlapping default paths for Claude Code, Codex, Gemini CLI, Pi and the local OpenCode database. Other native roots remain available. To switch back, stop any scheduled helper, quit TokenRail and move the companion file out of the app data folder. Native capture can reimport historical records, so back up and reconcile overlapping rows before enabling it.

Run isolated tests from the repository root with `python3 -B -m unittest discover -s tools/zeron`.
