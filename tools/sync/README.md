# Local sync for TokenRail

The optional macOS helper imports local usage logs every 30 seconds. It works offline and independently of Zeron. Use the current Mac source build and Python 3.14+ with the standard library Zstandard module.

## Set up

Quit TokenRail before the first import. From the repository root, initialize once.

```sh
python3 -I tools/sync/sync.py --init
```

Initialization stops if existing live models overlap the import. Back up the ledger and reconcile those rows before retrying. When upgrading, keep the helper’s data directory and skip initialization.

For local capture alone, install the per-user LaunchAgent.

```sh
python3 -I tools/sync/schedule.py
```

To add provider checks and automatic API cost estimates, use the following command instead. Omit flags for tools you don’t use. Supply the absolute path to each trusted, signed-in executable if it is outside your shell’s search path.

```sh
python3 -I tools/sync/schedule.py \
  --codex-cli "$(command -v codex)" \
  --cursor-cli "$(command -v cursor-agent)" \
  --agy-cli "$(command -v agy)" \
  --grok-cli "$(command -v grok)" \
  --auto-pricing
```

The scheduler copies `sync.py` and `feeds.py` to `~/.local/share/tokenrail-sync` and replaces its own `local.tokenrail.sync` job. Rerun the scheduling command with all desired flags after updating. Omit `--auto-pricing` to disable automatic quotes on the next pass. Open TokenRail and select **Live feed**.

## Cursor models

In **Live feed**, open **Settings → Models → Cursor**. Turn on a model and choose **Save changes**. The **Tracked** list includes existing rows and selected models. A shared Cursor account limit can group them on one ring. Turn off **Desktop → Group shared quotas** to see separate icons. The percentage still describes the account. Run `tokenrail agents` to list the models and `tokenrail status --verbose` to inspect tracked usage.

- `--cursor-cli` runs the signed-in Cursor Agent CLI’s `models` command hourly. A manual refresh can update the catalog after one minute. Failed checks retry after five minutes and the last successful listing expires after seven days. Speed and reasoning variants share a base model. Auto appears as Auto when the run does not name the underlying model.
- Discovery adds choices without recording usage or filling the ledger. The helper reads completed local run counters from `~/.cursor/agents` and supported records from Cursor’s IDE database. Activity outside these records may be absent. TokenRail keeps 30 days of history.
- For a separate Cursor SDK host, append `--cursor-runs "/absolute/path/to/agents"` to the scheduling command. The helper reads only `*/runs.ndjson` under that directory. For example, `--cursor-runs "$HOME/.zeron/cursor-state/agents"` imports Cursor runs without enabling journal imports. Matching run IDs count once. To include other model IDs offered by your SDK, repeat `--cursor-model MODEL_ID` for each additional choice.

TokenRail rereads changed Cursor run files, including runs that finish by replacing a pending entry. If an SDK run and IDE responses share an agent and request ID, the helper compares the model, local day and all four counters. It counts the SDK run once when the IDE responses add up to the same totals and the final response falls within one minute of completion. Ambiguous matches stay separate. If an update omits the model, the helper keeps its earlier name.

Saved Cursor selections remain available when the last recorded day expires. If the shared quota goes offline, up to eight rings can appear at once. The remaining selections return to their group when a fresh reading arrives. The verbose status command distinguishes temporarily hidden rows from models you switched off.

## Check the latest readings

Click a model or the circular arrow, or run the sync command below. The app also requests a refresh on wake. A click bypasses the provider cache and retry delay. Rapid clicks within three seconds share a refresh. The scheduled helper runs asynchronously. If it is busy, it can pick up the request on the next pass.

```sh
rail=/Applications/TokenRail.app/Contents/MacOS/tokenrail
"$rail" sync
"$rail" status --verbose
```

For a local repair pass, run `python3 -I tools/sync/sync.py --verify`. This rereads the default Cursor sources even if file timestamps are unchanged and reconciles the ledger. Include the same `--cursor-runs` path to check a separate SDK host. With only these options the helper leaves your scheduled catalog, provider readings, prices and pending refresh alone.

The local `~/.local/share/tokenrail-sync/status.json` shows the last completed scan, errors, sources, pricing coverage and retry status. Under `feeds.quota_disagreements`, a provider name means comparable live readings differed by more than a percentage point or their reset times differed by more than a minute. Native readings take priority. The helper never averages conflicting percentages.

## Where the numbers come from

- Local sources include Codex, Claude Code, Cursor, Antigravity, Grok, OpenCode, Pi, Gemini CLI, Copilot and Devin CLI. Cloud-only activity and missing logs can leave gaps. New tokens exclude cache reads. Processed totals include them.
- Codex session events can supply account limits. With `--codex-cli`, the helper independently requests `account/rateLimits/read` about once a minute. The CLI handles authentication. No model turn is started. Codex prefers the weekly limit when available.
- Claude Code can supply a recent account-matched snapshot from its own cache. It prefers the session limit. The helper does not sign in or refresh Claude credentials.
- With `--agy-cli` or `--grok-cli`, the helper tries `usage --json` for imported models. It needs a supported quota and future reset. Antigravity uses the fuller of its recognized five-hour and weekly windows for a model family. Gemini reasoning modes share a base-model row. Some CLI versions and plans provide no machine-readable quota.
- Successful CLI checks are due again after 60 seconds. Codex retries after one minute. Other CLI checks back off to five minutes on repeated failures. Local imports continue offline.
- An optional `--quota-cache /absolute/path/to/usage-cache.json` reads only quota snapshots in the local Zeron cache format. It accepts a single matching account per provider for Codex, Claude Code, Cursor or Grok. **Snapshot** identifies a fallback. A second option, `--include-zeron`, also enables local Zeron journals and Cursor runs. Both are off by default. Native sessions take priority over matching journal entries. Existing imported history remains in place when the option is off.
- Live percentages expire at reset or after 15 minutes, whichever comes first. Failed CLI reads move previous values to history. Without an eligible fallback, the rail shows local tokens. Historical values retain the original timestamp for up to 24 hours and disappear at reset. A custom limit takes precedence.

## API cost estimates

With `--auto-pricing`, the helper downloads the [Models.dev catalog](https://models.dev/) and [Frankfurter USD exchange rates](https://frankfurter.dev/) daily. It requests the same public files for every installation. No account details, model IDs, prompts or counters are sent to these services. Failed requests retry after five minutes. Quotes expire after seven days without a successful check. USD estimates work independently of the exchange-rate feed.

TokenRail matches provider and model IDs, applies available cache rates and calculates long-context adjustments per recorded request. An **≈** amount estimates what those tokens would cost at current API prices. It can differ from an invoice, subscription, negotiated price or past rate. **—** means no price for recorded usage. **+** marks a subtotal with unpriced tokens. A recorded charge covers its own event. A manual rate overrides automatic pricing for that model. Set all four rates to zero to resume automatic pricing. Automatic quotes convert to the selected currency. Manually entered charges, budgets and rates keep their numeric values.

## Files and capture

The helper reads local session files, which can contain conversation text. It stores counters, model labels, hashed identifiers, scan offsets, sync state, optional price catalogs and a backup of the original ledger under `~/.local/share/tokenrail-sync`. It updates `usage.json`, writes configured choices to `cursor-catalog.json`, writes filtered account windows to `account-usage.json` and optionally writes `pricing.json` in `~/Library/Application Support/TokenRail`. Keep these files private.

While `account-usage.json` exists, native capture skips the overlapping default paths for Claude Code, Codex, Gemini CLI, Pi and the local OpenCode database. Other native roots remain available.

To stop scheduled imports, run `launchctl bootout "gui/$(id -u)/local.tokenrail.sync"` and move `~/Library/LaunchAgents/local.tokenrail.sync.plist` out of LaunchAgents before your next login. To switch back, quit TokenRail and move `account-usage.json`, `cursor-catalog.json` and any `pricing.json` out of the app data folder. Native capture can reimport historical records. Back up and reconcile overlapping rows before enabling it.

Run isolated tests from the repository root with `python3 -B -m unittest discover -s tools/sync`.
