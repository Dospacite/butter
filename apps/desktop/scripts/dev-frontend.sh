#!/usr/bin/env bash
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
FRONTEND_DIR="$ROOT/frontend"

if curl --silent --fail --max-time 2 http://localhost:1420 >/dev/null 2>&1; then
  echo "Butter frontend dev server already available on http://localhost:1420"
  exit 0
fi

cd "$FRONTEND_DIR"
exec npm run dev
