# TokenRail for Windows

A native Windows 11 tray app with a floating edge rail for Claude Code and Codex. Both the x64 and ARM64 packages include the .NET runtime. No administrator rights, account connection, Rust installation or background service is required.

## Install or try it

1. Use a successful **Windows** workflow run in this repository's **Actions** tab. Under **Artifacts**, download `TokenRail-windows-x64` for Intel/AMD PCs or `TokenRail-windows-arm64` for Windows on Arm. Check **Settings → System → About → System type** if unsure. GitHub requires sign-in for artifacts and they expire after seven days. If none are available, build below.
2. Choose **Extract All** in Explorer. Double-click **Install.cmd** and confirm the per-user installation. It copies the bundled executable to `%LOCALAPPDATA%\Programs\TokenRail`, adds a Start menu shortcut and launches TokenRail. For portable use, open **TokenRail.exe** directly.
3. The builds are unsigned. Windows may warn about the publisher. Verify the source and workflow before running a build. If your organization restricts scripts or shortcuts, use the portable executable where permitted.

In the welcome window, check the **Claude Code** and **Codex** tabs for detected files. Leave the limits at zero to start with just tokens. Choose **Start tracking** to save. Run a prompt from the Windows CLI and wait up to 15 seconds for the completed response. The app reads today's existing local logs as soon as it starts.

## Use the rail

- Hover over the orb on the right edge. Hover over a logo for exact counts. Click a counter to pin or unpin the expanded rail when folding is enabled.
- Use the gear or right-click the rail or tray icon for settings, refresh and quit. Left-click the tray icon to hide or show the rail. Check hidden taskbar icons if necessary.
- Choose System, Light or Dark for the rail. Pick vertical or horizontal layout, minimal or labeled view, a monitor and a screen edge. The position runs from 0% at the left or top to 100% at the right or bottom. If a display disconnects, the rail falls back to the primary display.
- Under **Rail**, enable **Colored model icons** for coral Claude and teal Codex logos that adapt to light and dark themes. Leave it off for the original white logos on colored circles.
- **% or tokens** shows the higher of daily spend and token cap usage, falling back to new tokens. **Tokens** shows new tokens without a limit or all processed tokens with a limit. New tokens include uncached input, output and cache writes. Processed tokens also include cache reads.
- Each app has one daily cap and one optional USD budget across all its models. Enter your own USD rates per million tokens to enable **Estimated cost**. Zero rates count as free. Estimates are approximate, especially with mixed models or subscription plans. Limits are personal reminders and never stop requests.
- Daily totals reset at local midnight. The ring and folded indicator turn amber at 80% and red at 100%. Optional Windows notifications fire once per threshold per app per running day and may repeat after restart. Windows notification settings can suppress them.

## Local data and accuracy

TokenRail reads uncompressed JSONL files recursively under these folders, including overrides inherited when launched.

- Claude Code uses `%USERPROFILE%\.claude\projects`, `%USERPROFILE%\.config\claude\projects` and `%CLAUDE_CONFIG_DIR%\projects`.
- Codex uses `sessions` and `archived_sessions` under `%USERPROFILE%\.codex` and `%CODEX_HOME%`.

It scans files modified today and processes timestamped events for the local calendar day. It skips directory junctions, malformed lines and unsupported formats. Logs inside WSL aren't discovered automatically. Local counters depend on the logs still being present. The app reads lines in memory, keeps counters and identifiers in memory between scans, and writes only preferences to `%LOCALAPPDATA%\TokenRail\settings.json`. It makes no network requests and does not read provider credentials.

Claude streaming updates replace previous counts for the same message. Codex response IDs deduplicate copies and forks. When a session has individual response records today, these take precedence over its cumulative snapshots. Older sessions use the last response at each increasing cumulative total. Ambiguous opening snapshots on resume and legacy fork snapshots are skipped to avoid counting inherited history. Partial or mixed-format logs may undercount. These are local usage estimates, independent of account quotas or billing.

## Build from source

Install the .NET 10 SDK on Windows. From the repository root in PowerShell, run

```powershell
dotnet run --project windows/Tests -c Release
.\windows\package.ps1 -Architecture x64
```

Use `arm64` for Windows on Arm. The first build restores Microsoft runtime packs. Open `windows\out\TokenRail-windows-x64` (or the ARM64 equivalent) and run **Install.cmd**. To run the bundled desktop smoke test on the matching Windows architecture, use

```powershell
$p = Start-Process .\windows\out\TokenRail-windows-x64\TokenRail.exe -ArgumentList '--smoke-test' -Wait -PassThru
$p.ExitCode  # 0 means success
```

The fixture tests and smoke test use temporary folders. The Windows workflow builds both architectures and smoke-tests x64. The provider icons are converted from the repository's LobeHub SVG assets, licensed under the included MIT license.

## Update or remove

Quit from the tray before running a newer **Install.cmd**. To remove the installed app, quit it, delete `%LOCALAPPDATA%\Programs\TokenRail` and remove the TokenRail shortcut from `shell:Programs` in Explorer. Delete `%LOCALAPPDATA%\TokenRail` only if you also want to remove preferences. Provider logs are left alone.
