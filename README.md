<div align="center">
  <img src="icons/TokenRail.svg" width="84" alt="">
  <h1>TokenRail</h1>
  <p><strong>Your AI usage, at a glance.</strong></p>
  <p>Track AI tokens, spending and budgets from your desktop on macOS and Ubuntu.</p>
  <p>
    <a href="https://github.com/yessur3808/TokenRail/releases/latest/download/TokenRail-macOS.zip"><strong>Download for Mac ↓</strong></a>
    &nbsp; · &nbsp; <a href="https://yessur3808.github.io/TokenRail/ubuntu/"><strong>Download for Ubuntu ↓</strong></a>
    &nbsp; · &nbsp; <a href="https://yessur3808.github.io/TokenRail/">Try the interactive preview</a>
    &nbsp; · &nbsp; <a href="#install">Install</a>
    &nbsp; · &nbsp; <a href="#connect-a-model">Connect a model</a>
  </p>
  <a href="https://yessur3808.github.io/TokenRail/#demo"><img src="docs/assets/tokenrail.jpg" width="960" alt="Watch TokenRail’s Minimal view demo. Usage rings show percentages or token counts, with separate badges for Cursor and Antigravity."></a>
  <p><a href="https://yessur3808.github.io/TokenRail/#demo">▶ Watch the 20-second walkthrough</a> &nbsp; · &nbsp; <a href="https://yessur3808.github.io/TokenRail/assets/tokenrail.mp4">1080p video</a> &nbsp; · &nbsp; <a href="docs/assets/tokenrail.jpg">Poster</a></p>
  <sub>macOS 13+ &nbsp; · &nbsp; Ubuntu 24.04 LTS &nbsp; · &nbsp; ARM64 and x86-64</sub>
</div>

## What the rail shows

- **Usage and cost.** Track tokens or set a daily budget. Hover over a row for details and click to pin the card while you work.
- **One model across tools.** In [Minimal view](#minimal-view), a small badge distinguishes Gemini in Cursor from Gemini in Antigravity. Hover to see the full name. [Choose which models appear](#show-or-hide-individual-models) without dropping their usage from totals.
- **Account limits.** On Mac, with [local sync](#local-sync-and-offline-use), check shared quotas and reset times where available. Antigravity groups reasoning modes under one model so you can see the total and inspect each mode on hover.

The [20-second Mac walkthrough](https://yessur3808.github.io/TokenRail/demo/) uses sample data. See the [Claude Code and Codex usage guide](https://yessur3808.github.io/TokenRail/usage-guide/) to connect your own logs.

## Install

### Ubuntu 24.04 LTS

Run `dpkg --print-architecture` and download the matching [AMD64 package](https://github.com/yessur3808/TokenRail/releases/latest/download/TokenRail-ubuntu-amd64.deb) or [ARM64 package](https://github.com/yessur3808/TokenRail/releases/latest/download/TokenRail-ubuntu-arm64.deb). Save its matching `.deb.sha256` from the [same release](https://github.com/yessur3808/TokenRail/releases/latest) in the same directory. Open a terminal there.

```sh
file="TokenRail-ubuntu-$(dpkg --print-architecture).deb"
sha256sum -c "$file.sha256" && sudo apt install "./$file"
tokenrail
```

Launch **TokenRail** from Applications or Terminal. On X11, hover over the right-edge orb. On Wayland, drag the GTK panel by its heading. Hover for details and click to refresh and open the breakdown. Use the circular arrow for a quick refresh. Open the gear for Minimal view, model visibility, budgets, rates, manual entry and currency. Under **Style**, **Tint** follows your desktop by default. Select **Light** or **Dark** to keep the rail in one mode. Turn off **Glass background** for a solid rail or adjust transparency. KDE on X11 can also request compositor blur through `xprop`. Other desktops use a stronger tint when blur is unavailable, or a solid fill without compositing. Style changes preview live and save when you close settings. Other Ubuntu settings save immediately. Auto-capture checks local logs every 15 seconds while settings are closed and Live feed is active.

The Ubuntu CLI is on your path. Use `rail=tokenrail` in the examples below. The optional sync helper, built-in updater and AppKit-specific instructions apply to **macOS only**. Install a newer .deb to update, or quit and run `sudo apt remove tokenrail` to uninstall. Your data remains in `$XDG_DATA_HOME/tokenrail` (normally `~/.local/share/tokenrail`).

### macOS install or update

The installer downloads the latest release, verifies its SHA-256 checksum and replaces `TokenRail.app`. It preserves your usage data, clears quarantine and reopens the app. [Review the installer](install.sh) before running it.

```sh
curl -fsSL https://raw.githubusercontent.com/yessur3808/TokenRail/main/install.sh | bash
```

Once installed (`0.3.0+`), TokenRail also includes a **one-click updater** inside **Settings → Sidebar** (plus `tokenrail update` from Terminal). It checks only when you open Settings — never polling in the background.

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

Hover over a row for usage details. Click a model to refresh and pin its card. Click again to unpin. The circular arrow beside the gear refreshes the rail without changing the pin. Open settings with the **gear** at the top right or right-click the rail. In **Style**, the default **Glass** background uses 55% transparency and 80% blur. **Tint → System** follows macOS as it switches between light and dark. Choose **Light** or **Dark** to keep a fixed tint with either background. Drag either slider to preview the effect on your desktop. **Glass blur** blends in the native material, with a clear tint at zero. **Solid** keeps your slider values for later. Select **Save changes** to keep the new look or close with **×** to discard it. The handle, rail, detail cards and settings share the same style. macOS Reduce Transparency forces an opaque background.

In **Sidebar**, choose how to supply your numbers.

| Mode | Best for | What to do |
| --- | --- | --- |
| Live feed | Automatic local agent logs, local models, or piped API responses | Enabled by default. Uses macOS `FSEvents` to ingest new usage as local agents write logs, plus `record`, `tap`, and `serve`. |
| Manual | Entering a dashboard total without code | Switch to **Manual**, open **Token costs → Add model**, set a limit, then enter today’s counts or spending. Choose **Done → Save changes**. |

**Want a quick manual example?** Switch to **Manual**, name a model `My assistant`, enter `5` as the daily spend limit and `1.25` as extra spend today. Leave token counts at zero. After saving, you’ll see **25%** used and **3.75** left in your chosen currency. Manual entries replace today’s values. Only add extra spend for charges the token rates don’t already cover.

### Minimal view

Minimal view is on by default. Each model shows its icon, ring and selected value. A badge at the bottom left identifies models used through Cursor or Antigravity. Hover for the full model name and details or click to pin. To show model names and subtitles, turn off **Settings → Sidebar → Minimal view** and choose **Save changes**. Updates keep your saved layout.

### Show or hide individual models

**Manual** and **Live feed** each show up to eight models at once. The first eight appear automatically, including when you upgrade. TokenRail keeps tracking the others and includes them in totals.

1. Open **Settings → Models**. Each row shows the model and, when available, the agent that reported it.
2. Click a row to switch between **Shown** and **Hidden**. Browse additional models with the arrows. If all eight slots are full, hide one before showing another.
3. Choose **Save changes**. Closing without saving discards the edits. If you hide every model, click **+ Show models** on the rail to bring one back.

The **Rail** switches under **Token costs** control the same selection. Click the model name there to edit its budget or rates.

Enable **Settings → Sidebar → Details** for the token breakdown on hover. Models with a custom budget also show a seven-day trend. In Terminal, run `/Applications/TokenRail.app/Contents/MacOS/tokenrail status --verbose` to list all live models with token breakdowns and a marker for hidden rows.

## Local sync and offline use

The [optional macOS sync helper](tools/sync/README.md) reads local usage logs without Zeron. It can also request the weekly or session quota directly from a signed-in Codex CLI. When a request fails, TokenRail retries in the background. Claude Code can supply a window through its own local usage cache.

In **Settings → Sidebar → % or tokens**, the label under each number tells you what it measures.

- **Weekly**, **Session**, or **Account** shows the share of a provider limit used. Several models can show the same percentage because they share one account. Changing the token history period leaves that limit unchanged.
- **Budget** and **Cap** show the share of a local spending or token limit used over the selected period.
- **Tokens** shows new tokens recorded locally when an imported model has no current quota or custom limit. This counts input, output, and cache writes. Hover for exact counts, including a separate total with cache reads.

A dotted ring appears only when a limit is known. A **Cached** reading is historical and never fills the ring. To compare token counts across all rows, choose **Settings → Sidebar → Tokens**. Models with a local limit count all processed tokens, including cache reads.

Antigravity shows one new-token counter per base model when quota data is unavailable. For example, Gemini Neon High and Medium share a rail row. Hover to see the breakdown. **Settings → Models** lets you include or exclude individual modes. A mode with its own budget has a separate row. Token costs and CLI output retain the original records.

## Connect a model

TokenRail supports three zero-key ways to capture real usage in **Live feed** mode:

1. **Automatic real-time log capture (on by default)**: Watches existing local agent log folders via macOS `FSEvents` and incrementally imports new turns as they finish — automatically picking up newly installed agents on expand or wake:
   - **Claude Code** (`~/.claude/projects/`, `~/.config/claude/projects/`, or `$CLAUDE_CONFIG_DIR/projects`)
   - **Codex CLI** (`~/.codex/sessions/`, `~/.codex/archived_sessions/`, or `$CODEX_HOME/sessions`)
   - **Gemini CLI** (`~/.gemini/tmp/*/chats/*.json`)
   - **OpenCode** (`~/Library/Application Support/opencode/opencode.db`, `~/.local/share/opencode/opencode.db`, `$OPENCODE_DATA`, and legacy `storage/message/**/*.json`)
   - **Cline, Roo Code & Kilo Code** (VS Code, VS Code Insiders, Cursor, and Windsurf `globalStorage/*/tasks/*/ui_messages.json`)
   - **Pi** (`~/.pi/agent/sessions/` or `$PI_CODING_AGENT_DIR/sessions`)
   Toggle **Settings → Sidebar → Auto-capture** anytime, run `/Applications/TokenRail.app/Contents/MacOS/tokenrail agents` to see which local agents are detected and watched, or run `tokenrail sync` for a manual one-time scan.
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

With **Today** selected, look for `local-test` with **25,000 tokens** and **25%** of the default 100,000-token budget used. In **Token costs**, select the test row, click **Remove model** twice to confirm, then **Save changes**. Set `rail` again whenever you open a new Terminal session.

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
- **Pricing** — Select a model in **Token costs** to set prices per million input, output, cache-read and cache-write tokens. Rates start at zero and apply retroactively to events without a direct cost. Use one currency throughout. The currency picker (25 currencies, including EUR, USD, GBP, HKD, SGD, EGP, JPY and more) changes labels and formatting only.
- **Period** — Today uses local calendar days. The last 7 or 30 days include today and multiply the daily limit by the number of days. A combined percentage is omitted when some models use money and others use tokens.
- **Saving** — **Done** stages a row edit. **Save changes** commits the settings. Closing the editor cancels that edit. Closing the settings panel discards unsaved changes.

## Privacy and performance

On macOS, TokenRail keeps model names, preferences, prices and daily totals in `~/Library/Application Support/TokenRail/usage.json`. It doesn’t persist prompts or completions. Each source supports up to 128 user models. Older daily entries are pruned on the next write to that model, using a 30-day window.

Auto-capture also saves local log paths, offsets and deduplication metadata in `capture.json` in the same folder. The native AppKit panel redraws on changes. It uses local notifications for usage updates, day changes, wake and display changes. There is no continuous rendering loop or background provider polling. To check CPU time and resident memory on your own Mac, run [measure-idle.sh](measure-idle.sh) from a source checkout while the app is open.

## Troubleshooting on Mac

| Symptom | What to check |
| --- | --- |
| No Dock icon or main window | Hover at the middle of the primary display’s right edge. TokenRail runs as an accessory. |
| My numbers aren’t changing | Choose Live feed, save, then run `"$rail" status`. Close the settings panel to see newly arrived events. |
| Tokens appear with zero spending | Enter the model’s rates in Token costs or send an explicit charge. |
| The CLI says the path doesn’t exist | Check that the app is in Applications and repeat the `rail=` line in this Terminal window. |
| The feed shows an unexpected extra model | Use exactly the same model ID for each event, or supply a consistent name after `record`. |

To **update**, choose **Sidebar → Quit TokenRail**, replace the app in Applications and reopen it. Your ledger stays in Application Support. To **uninstall**, quit and move the app to the Trash. To erase its data too, use Finder’s **Go → Go to Folder** and move `~/Library/Application Support/TokenRail` to the Trash after saving any backup you need.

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

## Credits

The [walkthrough](https://yessur3808.github.io/TokenRail/#demo) was made with [Brag](https://github.com/latent-spaces/brag), TokenRail’s native AppKit renderer and sample usage data. Sound generated the original instrumental.

Provider marks come from [Lobe Icons](https://github.com/lobehub/lobe-icons) 1.107.0, with fixed sizing and white fill except for the color Antigravity badge. See the [icon license](icons/LICENSE). Marks belong to their respective owners.
