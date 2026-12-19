#!/bin/bash
# Regression entry point: same as `cargo xtask regress ARGS` (see tests/README.md).
cd "$(dirname "$0")/.." && exec cargo xtask regress "$@"
