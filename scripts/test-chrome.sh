#!/usr/bin/env bash
# Runs the Node unit tests for the browser chrome UI (chrome/lib + chrome/test).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if ! command -v node >/dev/null 2>&1; then
  echo "node not found; skipping chrome UI tests" >&2
  exit 0
fi

node --test chrome/test/*.test.js
