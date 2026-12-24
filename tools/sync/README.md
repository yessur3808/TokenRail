# Local sync for TokenRail

The optional macOS helper imports usage from local files and can refresh Codex limits through a signed-in Codex CLI. It works independently of Zeron. Use TokenRail 0.8.1 or later and Python 3.14+ with the standard library Zstandard module.

## Set up

Quit TokenRail before the first import. From the repository root, initialize once.

```sh
python3 -I tools/sync/sync.py --init
```

If existing live models overlap the import, initialization stops to avoid adding history twice. Back up the ledger and reconcile those rows before retrying. When upgrading a previous helper, keep its data directory and skip initialization.

For automatic local capture, install the per-user LaunchAgent.

```sh
python3 -I tools/sync/schedule.py
```

For direct quota refresh as well, use this version of the scheduling command. Supply the absolute path to your Codex executable if it is outside your shell's search path.

```sh
python3 -I tools/sync/schedule.py --codex-cli "$(command -v codex)"
```

The scheduler copies the importer to `~/.local/share/tokenrail-sync/sync.py` and replaces its own `local.tokenrail.sync` job. Rerun the same scheduling command after updating the helper. Open TokenRail and select **Live feed**. A one-time local check is available with `python3 -I tools/sync/sync.py --verify`. To stop scheduled imports, run `launchctl bootout "gui/$(id -u)/local.tokenrail.sync"` and move `~/Library/LaunchAgents/local.tokenrail.sync.plist` out of LaunchAgents before your next login.

## Refresh on click

Click a model or the circular arrow in Live feed to refresh the rail. The scheduled helper checks local logs and requests a new Codex window immediately when configured with `--codex-cli`, even during its usual cache or retry delay. Rapid clicks within three seconds share a refresh. An import already in progress may pick up the request on its next pass. Other providers still depend on their local records. Rerun the scheduling command above after upgrading the helper.

## What happens offline

- Every 30 seconds the agent checks local session logs. It imports new records even without internet access. Supported sources include Codex, Claude Code, Cursor, Antigravity, Grok, OpenCode, Pi, Gemini CLI, Copilot and Devin CLI. Cloud-only activity and missing logs can leave gaps.
- Codex limits come from local session events. With `--codex-cli`, the helper also requests `account/rateLimits/read` from the CLI when the last reading is absent or at least five minutes old. The CLI handles authentication. This request starts no model turn. After a failure, the next attempt is due in 60 seconds, on the next scheduled check. A fresh log event can restore a window sooner.
- Claude Code limits depend on a recent matching usage snapshot written by Claude Code. A new session or a provider refresh can update that snapshot. The helper does not sign in or refresh Claude credentials.
- Tokens exclude cache reads. The processed total includes them. Account windows expire after 15 minutes or at reset, whichever comes first. A failed direct refresh immediately marks the previous reading as historical. The rail switches to tokens and shows any cached reading only in details, for at most 24 hours and never past reset. A custom budget takes precedence.
- Codex prefers the weekly limit. Claude Code prefers the session limit. Selecting a different token history period leaves those shared account windows unchanged.
- To supplement native logs with local Zeron journals, Cursor runs and eligible quota snapshots, append `--include-zeron` to the scheduling command. Existing imported history remains in place when the option is off. Native sessions take priority over matching journal entries. The helper uses response IDs where available to avoid replaying usage.

## Files and capture

The script reads local session files, which can contain conversation text. It stores counters, model labels, hashed identifiers, scan offsets, sync state and a backup of the original ledger under `~/.local/share/tokenrail-sync`. It updates `usage.json` and writes filtered account windows to `account-usage.json` in `~/Library/Application Support/TokenRail`. Keep these files private.

While the companion file exists, native capture skips the overlapping default paths for Claude Code, Codex, Gemini CLI, Pi and the local OpenCode database. Other native roots remain available. To switch back, stop any scheduled helper, quit TokenRail and move the companion file out of the app data folder. Native capture can reimport historical records, so back up and reconcile overlapping rows before enabling it.

Run isolated tests from the repository root with `python3 -B -m unittest discover -s tools/sync`.
