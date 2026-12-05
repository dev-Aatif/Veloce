#!/usr/bin/env bash
set -euo pipefail

# Lightweight unprivileged check for available RPM updates via dnf5.
# Run on a schedule by the systemd --user timer that Veloce manages
# (Preferences -> Update Notifications). Exits 0 whether updates exist or not and
# sends one desktop notification per run when updates are pending.
if ! command -v dnf5 >/dev/null 2>&1; then
    exit 0
fi

set +e
output=$(COLUMNS=512 dnf5 check-update --refresh --quiet --assumeno 2>/dev/null)
rc=$?
set -e

# dnf5 check-update returns 100 when updates are available (0 none, 1 offline/error).
if [[ $rc -ne 100 ]]; then
    exit 0
fi

count=$(printf '%s\n' "$output" | awk '/^Obsoleting/ { exit } NF >= 3 { c++ } END { print c + 0 }')
if [[ $count -le 0 ]]; then
    exit 0
fi

command -v notify-send >/dev/null 2>&1 || exit 0

if [[ $count -eq 1 ]]; then
    body="1 package update is ready. Open Veloce to review and apply."
else
    body="$count package updates are ready. Open Veloce to review and apply."
fi

# The "Open Veloce" action needs libnotify >= 0.8 (notify-send --action/--wait).
# Bound the wait so the oneshot service can never hang on an unanswered notification.
if notify-send --help 2>&1 | grep -q -- '--action'; then
    action=$(timeout 120 notify-send --wait \
        --app-name="Veloce" \
        --icon="software-update-available-symbolic" \
        --action="open=Open Veloce" \
        "RPM Updates Available" "$body" 2>/dev/null || true)
    if [[ "$action" == "open" ]]; then
        if command -v gtk-launch >/dev/null 2>&1; then
            gtk-launch io.github.veloce.App >/dev/null 2>&1 || true
        fi
    fi
else
    notify-send \
        --app-name="Veloce" \
        --icon="software-update-available-symbolic" \
        "RPM Updates Available" "$body"
fi
