<div align="center">
  <img src="icons/TokenRail.svg" width="76" alt="">
  <h1>TokenRail</h1>
  <p><strong>Track AI tokens, costs and limits at the edge of your desktop.</strong></p>
  <p>See what Claude Code, Codex and Gemini CLI used today. Hover over a model for the breakdown.</p>
  <p><a href="https://yessur3808.github.io/TokenRail/download/"><strong>Download TokenRail</strong></a> · <a href="https://yessur3808.github.io/TokenRail/#live"><strong>Try the live demo</strong></a> · <a href="#install">Install</a> · <a href="#connect-a-model">Connect a model</a></p>
  <a href="https://yessur3808.github.io/TokenRail/layouts/"><img src="docs/assets/layout-comparison.jpg" width="960" alt="Mac source preview with sample data. Detailed shows model names and sources, Minimal pairs icons with values, and Compact reveals numbers on hover."></a>
  <p><a href="https://yessur3808.github.io/TokenRail/layouts/">Watch all three layouts in 20 seconds</a> · <a href="https://yessur3808.github.io/TokenRail/demo/">See quota forecasts</a> · <a href="https://yessur3808.github.io/TokenRail/providers/">Check compatibility</a> · <a href="https://yessur3808.github.io/TokenRail/press/">Press kit</a></p>
</div>

## Choose your build

| Platform | Get it | What to expect |
| --- | --- | --- |
| macOS 13+ | [Universal ZIP](https://github.com/yessur3808/TokenRail/releases/latest/download/TokenRail-macOS.zip) · [Homebrew](#homebrew-on-macos) | Stable v0.8.0 for Intel and Apple silicon. Local tokens, costs and budgets. |
| Ubuntu 24.04 LTS | [AMD64 or ARM64](https://yessur3808.github.io/TokenRail/ubuntu/) | Stable v0.8.0. Edge panel on X11, draggable panel on Wayland. |
| Mac and Ubuntu preview | [Build from main](#build-from-source) | Three layouts, optional colored icons, shared quotas, forecasts, history and alerts. |
| Windows 11 preview | [x64 or ARM64 instructions](windows/README.md) | Separate tray app for local Claude Code and Codex activity. |

**The screenshots and videos show the Mac source preview with sample data.** To switch layouts in that build, open **Settings → Style → Layout**. [Compare the three views](#layout-and-desktop-controls).

### Will the quota last until reset?

In the [interactive demo](https://yessur3808.github.io/TokenRail/#live), Claude Code has used 72% of its session quota. At the recent pace, it would fill in about 19 minutes. The provider resets in 1 hour and 42 minutes. Try exhausting the session and watch the quota reset while today’s token count stays put.

<p align="center">
  <a href="https://yessur3808.github.io/TokenRail/demo/#t=5.5"><img width="49%" alt="Mac preview showing a limit estimate beside the session reset" src="docs/assets/countdown.jpg"></a>
  <a href="https://yessur3808.github.io/TokenRail/demo/#t=13"><img width="49%" alt="The spending chart uses completed days to estimate the next 30 days" src="docs/assets/forecast.jpg"></a>
</p>

[Compare trackers](https://yessur3808.github.io/TokenRail/compare/) · [Release notes](https://yessur3808.github.io/TokenRail/releases/) · [Roadmap](https://yessur3808.github.io/TokenRail/roadmap/)

## What the rail shows

| In the demo | What it means |
| --- | --- |
| **72% · Session** | Claude Code has used 72% of a shared account limit. Hover to see the reset time. Models on the same account can show the same percentage. |
| **46k · Tokens** | Gemini in Antigravity has 46,008 new tokens. Hover to see 72,648 processed tokens including cache reads. A badge distinguishes the same model in Cursor. |
| **30.3% · Cap** | This model has processed 24,216 tokens against a local cap of 80,000. You can also set a spending budget. |

Shared limits and reset times in the Mac preview require the [optional sync helper](#local-sync-and-offline-use) and a current provider reading. Local token tracking works without it. [Connect Claude Code or Codex →](https://yessur3808.github.io/TokenRail/usage-guide/)

## Install

### Homebrew on macOS

```sh
brew install --cask yessur3808/tokenrail/tokenrail
open -a TokenRail
```

If Homebrew asks for trust, [review the cask](https://github.com/yessur3808/homebrew-tokenrail/blob/main/Casks/tokenrail.rb). If you trust it, run `brew trust --cask yessur3808/tokenrail/tokenrail`, then repeat the installation. Use `brew upgrade --cask tokenrail` for future packaged releases. See [first launch](#manual-mac-download) for macOS verification.

### Windows 11 preview

The [Windows tray app](windows/README.md) tracks local Claude Code and Codex activity with daily caps, optional cost estimates, per-app alerts, display selection and an edge rail. Download an x64 or ARM64 artifact from a successful [Windows workflow](https://github.com/yessur3808/TokenRail/actions/workflows/windows.yml), extract it and run **Install.cmd**, or build locally. This preview has its own settings and local counters. Account sync and the Mac and Ubuntu forecasting engine are separate.

### Ubuntu 24.04 LTS

Run `dpkg --print-architecture` and download the matching [AMD64 package](https://github.com/yessur3808/TokenRail/releases/latest/download/TokenRail-ubuntu-amd64.deb) or [ARM64 package](https://github.com/yessur3808/TokenRail/releases/latest/download/TokenRail-ubuntu-arm64.deb). Save its matching `.deb.sha256` from the [same release](https://github.com/yessur3808/TokenRail/releases/latest) in the same directory. Open a terminal there.

```sh
file="TokenRail-ubuntu-$(dpkg --print-architecture).deb"
sha256sum -c "$file.sha256" && sudo apt install "./$file"
tokenrail
```

Launch **TokenRail** from Applications or Terminal. On X11, hover over the handle on the right edge. On Wayland, drag the panel by its heading. Use the gear to choose Minimal view, show or hide models, set budgets and rates, and change currency. With Live feed enabled, Auto-capture checks local logs every 15 seconds while settings are closed.

The [Ubuntu source build](linux/README.md) adds history, predictions, notifications and icons-only mode. X11 supports edge docking, display selection, fullscreen hiding and **Ctrl+Alt+Shift+T**. On Wayland, drag the header to move the expanded panel. The compositor controls placement.

The Ubuntu source build also has a refresh button and a **Style** panel. Choose **Colored model icons**, follow the desktop tint, adjust transparency, or switch to a solid surface. KDE on X11 can request compositor blur through `xprop`. Other desktops use a stronger tint when blur is unavailable, or a solid fill without compositing.

The Ubuntu CLI is on your path. Use `rail=tokenrail` in the examples below. The optional sync helper, built-in updater and AppKit-specific instructions apply to **macOS only**. Install a newer .deb to update, or quit and run `sudo apt remove tokenrail` to uninstall. Your data remains in `$XDG_DATA_HOME/tokenrail` (normally `~/.local/share/tokenrail`).

### macOS install or update

The installer downloads the latest release, verifies its SHA-256 checksum and replaces `TokenRail.app`. It preserves your usage data, clears quarantine and reopens the app. [Review the installer](install.sh) before running it.

```sh
curl -fsSL https://raw.githubusercontent.com/yessur3808/TokenRail/main/install.sh | bash
```

Once installed (`0.3.0+`), TokenRail also includes a **one-click updater** inside **Settings → Sidebar** in v0.8.0 or **Settings → Rail** in the source build (plus `tokenrail update` from Terminal). It checks only when you open Settings — never polling in the background.

### Manual Mac download

1. **[Download TokenRail-macOS.zip](https://github.com/yessur3808/TokenRail/releases/latest/download/TokenRail-macOS.zip)**. The same download works on Apple Silicon and Intel. You don’t need Rust, Xcode or a model account to try it.
2. In Finder, open **Downloads**. Double-click the ZIP if Safari hasn’t already unpacked it. Drag **TokenRail.app** into **Applications**.
3. Open **TokenRail** from Applications. Look halfway down the **right edge of your primary display**. After three seconds the panel folds into a small animated orb. Hover to unfold the orb into the model rings. An amber mark appears below the orb at 80% and turns red at 100%. Turn on Reduce Motion in macOS to keep the orb still.

> [!IMPORTANT]
> This build is ad hoc signed and hasn’t been notarized by Apple. If macOS says it can’t verify the developer, first check that you downloaded the release from this repository. If you trust it, try opening it once, then choose **System Settings → Privacy & Security → Open Anyway** and confirm. Follow [Apple’s guidance](https://support.apple.com/en-us/102445) if the message is different. You can also [build locally](#build-from-source).

<details>
<summary>Optional download verification</summary>

Download **SHA256SUMS** from the [same release](https://github.com/yessur3808/TokenRail/releases/latest). With both files in Downloads, open Terminal and run the following before extracting the ZIP.

```sh
cd ~/Downloads
shasum -a 256 -c SHA256SUMS
```

Expect `TokenRail-macOS.zip: OK`. If the result differs, discard the ZIP and download it again.

</details>

## Your first minute on Mac

TokenRail starts in **Live feed** with automatic local capture enabled. It reads supported logs from Claude Code, Codex CLI, Gemini CLI, OpenCode, Cline, Roo Code, Kilo Code and Pi. It can also discover installed [local models](#connect-a-model). For Ollama and LM Studio, send completed responses to TokenRail to start counting usage.

Hover over the handle on the right edge of your display. Hover over a model for details, then click to pin the card. Click again to unpin it. Open settings with the gear or right-click the rail.

### Settings in the Mac preview

The source build uses the labels below. In v0.8.0, **Rail** is called **Sidebar** and **Costs** is called **Token costs**.

| Tab | What you can do |
| --- | --- |
| **Rail** | Choose **% or tokens**, cost or tokens. Switch between today's counts and the last 7 or 30 days. Enable **Hover details** for the breakdown. |
| **Models** | Choose up to eight visible rail entries. Hidden models still count toward totals. |
| **Costs** | Set a daily budget, token cap or prices per million tokens. Switch between **Overview** and **Rates**. |
| **Style** | Preview the three layouts, switch icon colors and choose a surface and theme. |
| **Desktop** | Choose order, edge and display. Set shared quota grouping, alerts, adaptive orb, shortcut and focus mode. |
| **Insights** | Switch between tokens and spend. Select a bar for the exact date and totals. |

In the Mac preview, swipe left or right with two fingers over the tab bar to switch sections. In **Models** and **Costs**, swipe over the list to turn pages. Both tabs remember the same page, and switching keeps unsaved edits intact. You can still click the tabs and page arrows.

In the preview, clicking a model also refreshes it. The circular arrow refreshes the rail without changing the pin. Choose **Save changes** to keep edits or **Cancel** to discard them.

**Live** reads supported local agent logs. You can also send completed responses through `record`, `tap` or `serve`. For totals from another dashboard, choose **Rail → Manual**, then **Costs → Add model**. Enter the values and choose **Done → Save changes**.

**Want a quick manual example?** Switch to **Manual**, name a model `My assistant`, enter `5` as the daily spend limit and `1.25` as extra spend today. Leave token counts at zero. After saving, you’ll see **25%** used and **3.75** left in your chosen currency. Manual entries replace today’s values. Only add extra spend for charges the token rates don’t already cover.

### Layout and desktop controls

In the **Mac source preview**, click the gear and open **Style**. Pick a layout at the top of the panel, then select **Save changes**. [Jump to the switch in the walkthrough](https://yessur3808.github.io/TokenRail/layouts/#t=8.5).

| Layout | What stays visible |
| --- | --- |
| **Detailed** | Model name, source, icon and reading. Useful when two tools run the same model. |
| **Minimal** (default) | An icon and its reading. A small badge identifies the host app, such as Cursor or Antigravity. |
| **Compact** | Icons and gradient rings. Hover for the numbers or click to pin the card. |

A ring appears only when TokenRail knows the limit. Switching layouts keeps the same models, counters and budgets.

**Colored model icons** sits just below the picker. Its preview updates as you switch between plain and colored icons. Plain icons are the default. The rings and host badges keep their colors.

Choose **System**, **Light** or **Dark** and a **Glass** or **Solid** surface. Glass starts at 55% transparency and 80% blur. macOS Reduce Transparency takes precedence. **Restore defaults** returns Style to Minimal with plain icons.

- Drag the orb or rail to the left, right or top edge. Top docking opens downward. Under **Desktop → Display**, choose **Main**, **Follow** for the screen under the pointer, **Fixed** for a particular monitor or **All**. Click the monitor name to cycle through connected displays.
- **Default** keeps ledger order. **Recent** uses the latest recorded activity. **Near limit** puts the highest known percentage first. Matching account readings share a ring by default. Disable **Group shared quotas** to show separate models. Antigravity modes still share one counter per base model.
- **Adaptive orb** shifts color and speed as the fullest visible meter crosses 75%, 90% and 100%. Reduce Motion keeps it still. Unknown limits don't affect the color.
- When you switch macOS Spaces, the rail fades in from its docked edge on the new desktop. The other display stays in place. Enable **Reduce Motion** in macOS to skip the transition.
- Enable **Control+Option+T** to expand or collapse the rail. **Focus mode** hides it when macOS signals fullscreen or presentation mode. Windowed slide shows may not signal either state.

### Forecasts, history and alerts

Hover for the reset countdown and age of a provider reading or the last recorded local activity. An expired reading can appear as cached history. Only a fresh quota, configured budget or token cap drives a percentage. TokenRail estimates time to exhaustion after at least two increases over five minutes of recent activity, when the trend points to running out before the next reset or period change. Estimates disappear after a long idle gap or a falling meter.

**Insights** includes hidden models from the selected ledger. Spending uses recorded costs, your configured rates and optional API estimates. A partial forecast excludes unpriced tokens. The next 30 days use the daily average since the first charge in the history window, including idle days and excluding today. At least three completed days with costs are needed. This estimate can differ from a provider bill.

**Smart notifications** are off by default. After enabling, TokenRail alerts on observed 75%, 90% and 100% crossings and observed account resets. macOS delivers these through its scripting notification service. System notification settings can suppress them. No provider request is sent for a notification.

Run `/Applications/TokenRail.app/Contents/MacOS/tokenrail insights` on Mac or `tokenrail insights` on Ubuntu for a JSON snapshot. Reading it leaves alert state unchanged.

### Show or hide individual models

**Manual** and **Live feed** each show up to eight rail entries at once. A shared quota can represent multiple models in one slot. TokenRail keeps tracking the others and includes them in totals.

1. Open **Settings → Models**. Each row shows the model and, when available, the agent that reported it.
2. Use the switch beside a model to show or hide it. Browse additional models with the arrows. If all eight slots are full, hide one before showing another.
3. Choose **Save changes**. Closing without saving discards the edits. If you hide every model, click **+ Show models** on the rail to bring one back.

The **Costs** tab also lets you change visibility. Select a model to edit its budget or rates.

On Mac, [enable Cursor discovery](tools/sync/README.md#cursor-models) and open **Settings → Models → Cursor** in Live feed. Choose a model and save to show it on the rail. **Tracked** includes rows with recorded usage and models you selected. Available models stay out of totals until you use them. For separate icons when Cursor supplies a single shared quota, turn off **Desktop → Group shared quotas**. Your selections survive quota outages and the 30-day history cutoff. The rail can display up to eight rings at once.

Enable **Settings → Rail → Hover details** for the token breakdown on hover. Models with a custom budget also show a seven-day trend. In Terminal, run `/Applications/TokenRail.app/Contents/MacOS/tokenrail status --verbose` to list all live models with token breakdowns and a marker for hidden rows.

## Local sync and offline use

The [optional macOS sync helper](tools/sync/README.md) requires the [current source build](#build-from-source) and Python 3.14+. It checks local logs every 30 seconds and works without Zeron. With the relevant flags, it checks signed-in Codex, Antigravity and Grok CLIs about once a minute when they supply supported limits. Failed checks retry in the background. Claude Code can supply a recent account-matched reading from its own cache.

Click a model or the refresh arrow to request a new reading. The Mac also requests one on wake. Run `"$rail" sync` to request an asynchronous refresh and `"$rail" status --verbose` to inspect reading ages. An optional local quota file can supply a **Snapshot** when native readings are unavailable. Snapshots keep their original timestamps. Live percentages expire at reset or after 15 minutes, whichever comes first.

Enable `--auto-pricing` in the helper to check public API prices and exchange rates daily. **≈** marks the estimated API cost of recorded tokens at current rates. A subscription bill can differ. **—** marks missing prices and **+** marks a partial total. [See setup, data sources and offline behavior](tools/sync/README.md#api-cost-estimates).

In **Settings → Rail → % or tokens**, the label under each number tells you what it measures.

- **Weekly**, **Session**, or **Account** shows the share of a provider limit used. Several models can show the same percentage because they share one account. Changing the token history period leaves that limit unchanged.
- **Budget** and **Cap** show the share of a local spending or token limit used over the selected period.
- **Tokens** shows new tokens recorded locally when an imported model has no current quota or custom limit. This counts input, output, and cache writes. Hover for exact counts, including a separate total with cache reads.

A dotted ring appears only when a limit is known. A **Cached** reading is historical and never fills the ring. To compare token counts across all rows, choose **Settings → Rail → Tokens**. Models with a local limit count all processed tokens, including cache reads.

Antigravity keeps one counter per base model even when several models share an account limit. For example, Gemini Neon High and Medium share a rail row. Hover to see the breakdown. **Settings → Models** lets you include or exclude individual modes. A mode with its own budget has a separate row. Token costs and CLI output retain the original records.

## Connect a model

TokenRail supports three zero-key ways to capture real usage in **Live feed** mode:

1. **Automatic real-time log capture (on by default)**: Watches existing local agent log folders via macOS `FSEvents` and incrementally imports new turns as they finish — automatically picking up newly installed agents on expand or wake:
   - **Claude Code** (`~/.claude/projects/`, `~/.config/claude/projects/`, or `$CLAUDE_CONFIG_DIR/projects`)
   - **Codex CLI** (`~/.codex/sessions/`, `~/.codex/archived_sessions/`, or `$CODEX_HOME/sessions`)
   - **Gemini CLI** (`~/.gemini/tmp/*/chats/*.json`)
   - **OpenCode** (`~/Library/Application Support/opencode/opencode.db`, `~/.local/share/opencode/opencode.db`, `$OPENCODE_DATA`, and legacy `storage/message/**/*.json`)
   - **Cline, Roo Code & Kilo Code** (VS Code, VS Code Insiders, Cursor, and Windsurf `globalStorage/*/tasks/*/ui_messages.json`)
   - **Pi** (`~/.pi/agent/sessions/` or `$PI_CODING_AGENT_DIR/sessions`)
   Toggle **Settings → Rail → Auto-capture** anytime, run `/Applications/TokenRail.app/Contents/MacOS/tokenrail agents` to see which local agents are detected and watched, or run `tokenrail sync` for a manual one-time scan.
2. **Local HTTP collector (`tokenrail serve`)**: Start a localhost-only collector (`127.0.0.1:4319`) for apps, scripts, or proxies that prefer HTTP over shell piping:
   ```sh
   /Applications/TokenRail.app/Contents/MacOS/tokenrail serve
   # Send any OpenAI, Anthropic, Gemini, Ollama, llama.cpp, Grok, DeepSeek, or Kimi response:
   curl -s http://127.0.0.1:4319/record -H 'Content-Type: application/json' -d @response.json
   curl -s http://127.0.0.1:4319/status
   ```
3. **CLI pipe (`tokenrail record` / `tokenrail tap` / `tokenrail devin`)**: Pipe completed API JSON responses directly from shell commands.

TokenRail never asks for provider logins or scrapes cloud accounts. For desktop/web UIs that don’t expose responses, use **Manual** mode.

### Find models installed on this Mac

Auto-capture and `sync` also find Ollama manifests under `~/.ollama/models` (or `OLLAMA_MODELS` when set for TokenRail) and GGUF or safetensors files in the publisher and repository folders under `~/.lmstudio/models` and `~/.cache/lm-studio/models`. TokenRail reads directory entries without starting a server or loading weights.

Discovered models start at zero. Send responses with `record`, `tap` or the HTTP collector to count usage. If your server reports a different name, pass the exact ID shown by `status`, for example `"$rail" record "publisher/repo" < response.json` after setting `rail` below. Removing a live model prevents discovery from adding it again. You can still add it manually or send new usage for it.

### Try a local event

With Live feed selected, paste this into Terminal. It adds a sample entry to your live totals without contacting a provider.

```sh
rail=/Applications/TokenRail.app/Contents/MacOS/tokenrail
echo '{"model":"local-test","input_tokens":20000,"output_tokens":5000}' | "$rail" record
"$rail" status
```

With **Today** selected, look for `local-test` with **25,000 tokens** and **25%** of the default 100,000-token budget used. In **Costs**, select the test row, click **Remove model** twice to confirm, then **Save changes**. Set `rail` again whenever you open a new Terminal session.

### Choose a provider

| Provider or runtime | Feed format |
| --- | --- |
| GPT, DeepSeek, Kimi, LM Studio, llama.cpp, vLLM | OpenAI-compatible Chat Completions or Responses JSON, including cached input |
| Claude | Messages usage with separate cache reads and writes |
| Gemini | GenerateContent `usageMetadata`, including cached content and thinking tokens |
| Ollama | Native `prompt_eval_count` and `eval_count` |
| Devin | A direct charge or a daily ACU consumption export |
| Other hosted or local models | A model name with `input_tokens`, `output_tokens` or `cost` |

<details>
<summary><strong>Cloud APIs and compatible servers</strong></summary>

Send one completed JSON document to standard input. The optional name overrides the response ID, which is useful for grouping model versions.

```sh
rail=/Applications/TokenRail.app/Contents/MacOS/tokenrail
"$rail" record < response.json
```

If your client already extracts usage, you can send just the counters. Here’s a second, independent example.

```sh
echo '{"input_tokens":1200,"output_tokens":260}' | "$rail" record "My model"
```

Use `tap` instead of `record` to forward the original response to standard output as well. Both commands buffer a single JSON document up to 16 MiB. For streamed requests, send one final usage summary. Replaying the same event adds it again.

</details>

<details>
<summary><strong>Ollama on this Mac</strong></summary>

Start Ollama and substitute a model from `ollama list` if needed. This sends one real request to the local server and still prints its response.

```sh
rail=/Applications/TokenRail.app/Contents/MacOS/tokenrail
curl -fsS http://localhost:11434/api/generate \
  -H 'Content-Type: application/json' \
  -d '{"model":"llama3.2","prompt":"Hello","stream":false}' | "$rail" tap
```

Leave the daily spend limit at zero and set a token limit to track a free local model.

</details>

<details>
<summary><strong>Devin and direct charges</strong></summary>

Send an incremental charge in the chosen currency. A supplied `cost` overrides token pricing for that event, even when you also include token counts. Set a positive daily spend limit for cost-only models.

```sh
rail=/Applications/TokenRail.app/Contents/MacOS/tokenrail
echo '{"cost":0.37}' | "$rail" record "Devin"
```

For [Devin Enterprise daily consumption](https://docs.devin.ai/api-reference/v3/consumption/organizations-consumption-daily), replace the example price per ACU and daily budget with your own.

```sh
"$rail" devin 2.00 20.00 < consumption.json
```

The importer uses the report’s billing dates in Unix seconds and total ACUs across products. It replaces the supplied dates in the last 30 days under **Devin · ACUs**. Use one organization per ledger. Avoid sending direct charges for days you already imported.

</details>

## Reading the rings

- **Budget** — A positive daily spend limit drives the percentage. With a zero spend limit, the daily token limit takes over. Rings fill at 100% and the percentage can go higher. TokenRail never blocks model requests.
- **Pricing** — Select a model in **Costs** to set prices per million input, output, cache-read and cache-write tokens. Manual rates override automatic estimates. Set all four to zero to use the Mac helper’s automatic prices when enabled. Rates apply retroactively to events without a direct charge. Currency changes convert automatic quotes where exchange rates are available. Manual rates, budgets and direct charges keep their numeric values.
- **Period** — Today uses local calendar days. The last 7 or 30 days include today and multiply the daily limit by the number of days. A combined percentage is omitted when some models use money and others use tokens.
- **Saving** — **Done** stages a row edit. **Save changes** commits the settings. Closing the editor cancels that edit. Closing the settings panel discards unsaved changes.

## Privacy and performance

On macOS, TokenRail keeps model names, preferences, prices and daily totals in `~/Library/Application Support/TokenRail/usage.json`. It doesn’t persist prompts or completions. Each source supports up to 128 user models. Older daily entries are pruned on the next write to that model, using a 30-day window.

The source build stores recent meter samples and alert thresholds under numeric keys in `insights.json` beside the ledger. Auto-capture also saves local log paths, offsets and deduplication metadata in `capture.json` in the same folder. The native AppKit panel redraws on changes. It uses local notifications for usage updates, day changes, wake and display changes. The app redraws on demand. Background provider checks run only through the optional sync helper when configured. To check CPU time and resident memory on your own Mac, run [measure-idle.sh](measure-idle.sh) from a source checkout while the app is open.

## Troubleshooting on Mac

| Symptom | What to check |
| --- | --- |
| No Dock icon or main window | Hover at the middle of the primary display’s right edge. TokenRail runs as an accessory. |
| My numbers aren’t changing | Choose Live feed, save, then run `"$rail" status`. Close the settings panel to see newly arrived events. |
| Tokens appear with missing prices | Check automatic pricing in the Mac helper, enter rates in Costs or send an explicit charge. |
| The CLI says the path doesn’t exist | Check that the app is in Applications and repeat the `rail=` line in this Terminal window. |
| The feed shows an unexpected extra model | Use exactly the same model ID for each event, or supply a consistent name after `record`. |

To **update**, choose **Rail → Quit**, replace the app in Applications and reopen it. Your ledger stays in Application Support. To **uninstall**, quit and move the app to the Trash. To erase its data too, use Finder’s **Go → Go to Folder** and move `~/Library/Application Support/TokenRail` to the Trash after saving any backup you need.

## Build from source

On Ubuntu 24.04, use Rust 1.89 or newer, a C linker, `dpkg-deb` and `sqlite3`. From the repository root, run `cargo test --locked` and `linux/package.sh`. Install the resulting .deb from `dist/` with APT to include the GTK interface. The [Ubuntu workflow](.github/workflows/ubuntu.yml) installs both packages on native runners and tests the desktop panel and local log capture.

On macOS, install [Rust 1.89 or newer](https://rustup.rs/) and Xcode Command Line Tools (`xcode-select --install`). Clone the repository or download its source ZIP and open the extracted folder in Terminal.

```sh
git clone https://github.com/yessur3808/TokenRail.git
cd TokenRail
cargo test --locked
./build.sh
open dist/TokenRail.app
```

For a universal binary, run the following from the checkout.

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
UNIVERSAL=1 ./build.sh
```

The script signs the bundle locally, verifies the signature and creates `dist/TokenRail-macOS.zip`. The [macOS workflow](.github/workflows/macos.yml) also checks both architectures, starts the extracted app and records a test event.

## Packaging and website privacy

The [desktop packaging workflow](https://github.com/yessur3808/TokenRail/actions/workflows/packages.yml) assembles tested binaries for all three operating systems from one commit. Review the [release checklist](tools/PACKAGING.md) for checksums, platform support and signing status.

The web demo uses fictional data. Optional [website analytics](https://yessur3808.github.io/TokenRail/privacy/) are separate from the desktop app and your local ledger. [Website measurement guide](tools/ANALYTICS.md)

## Credits

The [layout](https://yessur3808.github.io/TokenRail/layouts/) and [quota](https://yessur3808.github.io/TokenRail/demo/) walkthroughs use [Brag](https://github.com/latent-spaces/brag), TokenRail’s AppKit renderer and orb animation, sample readings and the original instrumental generated by Sound.

Provider marks come from [Lobe Icons](https://github.com/lobehub/lobe-icons) 1.107.0, with fixed sizing and optional theme-aware colors. The Antigravity badge keeps its original colors. See the [icon license](icons/LICENSE). Marks belong to their respective owners.
