#!/bin/bash
# Fails if a suite of a `cargo xtask regress --json FILE` run, or a part of
# one, was skipped: in CI every tool the tests need must be installed.
skips=$(jq -r '.suites[] | select(.status == "skipped" or .skipped > 0)
  | "\(.id): \(.skip_reasons + .notes | join("; "))"' "$1") || exit 1
[ -z "$skips" ] && exit 0
echo "skipped tests:"; echo "$skips"
exit 1
