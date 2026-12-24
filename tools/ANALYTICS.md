# Measuring the TokenRail site

The desktop clients are independent of this website. The only production web origin is `https://yessur3808.github.io/TokenRail/`. On local, forked and unconfigured sites the Google tag stays off. The homepage gets release downloads and stars from the public GitHub API.

## Production setup

Use the personal TokenRail property in [Google Analytics](https://analytics.google.com/). Under Admin → Data streams, select the web stream matching the site above. Only its public measurement ID belongs in the `id` constant in [analytics.js](../docs/analytics.js). Keep API credentials, account addresses and Measurement Protocol secrets out of the repository.

The property uses Hong Kong time (UTC+8) and USD. Enhanced measurement is off. The Google tag sends one page view on configuration, so chapter changes within a page do not count as new views. Count package clicks with `download_click` alone. Automatic file downloads would double count some clicks.

The site requests permission before loading GA. Test Allow, Decline and withdrawal from the footer. Confirm receipt in Realtime or DebugView with an analytics-enabled visit. Leave Google signals and advertising personalization off. Check the [tag configuration reference](https://developers.google.com/analytics/devguides/collection/ga4/reference/config) and [page view guide](https://developers.google.com/analytics/devguides/collection/ga4/views).

## Launch report

| Question | Event or source | Break down by |
| --- | --- | --- |
| Which pages get viewed? | page_view | Page path, session source / medium, session campaign |
| Which demo states interest people? | demo_scenario, demo_interaction | scenario, control |
| Does the walkthrough get watched? | walkthrough_select, walkthrough_start, walkthrough_complete | chapter for selections, page path for views |
| Which packages get clicks? | download_click | file_name, platform_name |
| Do visitors copy the install command? | brew_copy | Session source / medium |
| Are people checking builds? | checksum_click, windows_preview, github_visit | Page path |
| Is anyone using the press assets? | media_download | file_name |
| How many release downloads did GitHub record? | GitHub release asset download_count | Release and file |

Mark `download_click` as a key event and register the event parameters above as event-scoped custom dimensions if absent. Use a funnel of page view, demo interaction and download click. Also check direct clicks separately because some people skip the demo. Filter by session campaign `launch` and compare channels over the same dates.

Use short campaign tags, for example `?utm_source=producthunt&utm_medium=launch&utm_campaign=launch`. The tag forwards only the campaign values in the allowlist. Keep private identifiers out of links. Campaign and click counts cover consenting visitors and can be reduced by blockers. GitHub asset counts include direct requests, repeat downloads and updates. Neither source measures installs or active desktop users.

## Validation

Run `node docs/site.test.cjs` with Playwright and a local Chromium binary supplied via `CHROMIUM`. The test intercepts the Google tag and GitHub API. It checks opt-in, withdrawal, no requests on decline, Global Privacy Control, event names, platform labels and campaign filtering without sending test traffic to Analytics.
