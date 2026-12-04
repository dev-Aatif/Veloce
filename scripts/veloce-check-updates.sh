#!/usr/bin/env bash
set -euo pipefail

# Lightweight unprivileged check for available RPM updates via dnf5.
# Exits 0 whether updates exist or not; sends a desktop notification when the
# pending update count changes from the previous check.
if ! command -v dnf5 >/dev/null 2>&1; then
    exit 0
fi

state_dir="${XDG_STATE_HOME:-$HOME/.local/state}/veloce"
if [[ -n "${XDG_RUNTIME_DIR:-}" ]]; then
    state_file="${XDG_RUNTIME_DIR}/veloce-last-update-count"
else
    mkdir -p "$state_dir"
    state_file="${state_dir}/last-update-count"
fi

set +e
output=$(COLUMNS=512 dnf5 check-update --quiet --assumeno 2>/dev/null)
rc=$?
set -e

if [[ $rc -eq 0 ]]; then
    rm -f "$state_file"
    exit 0
fi

# dnf5 check-update returns 100 when updates are available (1 on offline/error).
if [[ $rc -eq 100 ]]; then
    count=$(printf '%s\n' "$output" | awk '/^Obsoleting/ { exit } NF >= 3 { c++ } END { print c + 0 }')
    prev_count=""
    if [[ -f "$state_file" ]]; then
        prev_count=$(cat "$state_file" 2>/dev/null || true)
    fi

    if [[ $count -gt 0 && "$count" != "$prev_count" ]]; then
        printf '%s\n' "$count" >"$state_file"
        if command -v notify-send >/dev/null 2>&1; then
            notify-send \
                --app-name="Veloce" \
                --icon="software-update-available-symbolic" \
                "RPM Updates Available" \
                "$count package update(s) ready. Open Veloce to review and apply."
        fi
    fi
fi
