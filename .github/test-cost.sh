#!/usr/bin/env bash
# Keep make's exit status and live output. Only numeric nextest summaries enter the job report.
set -euo pipefail
log=$(mktemp)
trap 'rm -f "$log"' EXIT
SECONDS=0
status=0
make ci 2>&1 | tee "$log" || status=$?
{
  echo '### Test execution cost'
  echo "Runner: $RUNNER_OS. Each row is a nextest invocation, excluding compilation."
  echo
  echo '| Seconds | Tests run | Skipped |'
  echo '| ---: | ---: | ---: |'
  LC_ALL=C awk '
        { gsub(/\033\[[0-9;]*m/, "") }
        /^[[:space:]]*Summary \[ *[0-9.]+s\] [0-9]+ tests? run: .* [0-9]+ skipped/ {
            sub(/^[[:space:]]*Summary \[ */, "")
            sub(/s\] /, " ")
            if ($1 ~ /^[0-9.]+$/ && $2 ~ /^[0-9]+$/ && $(NF-1) ~ /^[0-9]+$/) {
                printf "| %s | %s | %s |\n", $1, $2, $(NF-1)
                rows++
            }
        }
        END { if (!rows) print "\nNo nextest timing available." }
    ' "$log"
  echo
  echo "Full make ci elapsed time including builds and other checks: ${SECONDS}s (exit $status)."
} >>"$GITHUB_STEP_SUMMARY"
exit "$status"
