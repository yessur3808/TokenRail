//! Desktop delivery is opt-in. Only the owning display processes alerts.
use super::*;

pub(super) fn refresh(state: &mut State, owner: bool) {
    if !owner {
        return;
    }
    let now = unsafe { libc::time(std::ptr::null_mut()) } as i64;
    state.insights = crate::insights::report(state, now);
    if !state.db.settings.notifications {
        return;
    }
    let Some(alerts) = state.insights["alerts"]
        .as_array()
        .filter(|a| !a.is_empty())
    else {
        return;
    };
    if state.db.settings.focus_mode
        && desktop::presenting(
            NSApplication::sharedApplication(MainThreadMarker::new().unwrap())
                .currentSystemPresentationOptions(),
        )
    {
        return;
    }
    let message = alerts
        .iter()
        .filter_map(|a| a.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    // Keep model names in argv, never in the script source. Reap the helper off the UI thread.
    std::thread::spawn(move || {
        let script =
            "on run argv\ndisplay notification (item 1 of argv) with title \"TokenRail\"\nend run";
        let result = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", script, "--", &message])
            .status();
        if !result.is_ok_and(|s| s.success()) {
            eprintln!("TokenRail could not deliver a notification");
        }
    });
}
