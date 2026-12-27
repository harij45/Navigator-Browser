#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

SKIP_WEBEXT=0
SKIP_E2E_MKV=0
PROBE_INSTALLED_EXT=0

for arg in "$@"; do
  case "$arg" in
    --skip-webext) SKIP_WEBEXT=1 ;;
    --skip-e2e-mkv) SKIP_E2E_MKV=1 ;;
    --installed-ext) PROBE_INSTALLED_EXT=1 ;;
    -h|--help)
      cat <<EOF
Usage: scripts/smoke-test.sh [options]

Options:
  --skip-webext     Skip macOS WKWebExtension Swift runtime smoke test
  --skip-e2e-mkv    Skip local HTTP loopback MKV remux integration test
  --installed-ext   Also probe all extensions installed in Application Support
  -h, --help        Show this help message
EOF
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 2
      ;;
  esac
done

PASS_COUNT=0
FAIL_COUNT=0
SKIP_COUNT=0
SUMMARY=""

record_pass() {
  PASS_COUNT=$((PASS_COUNT + 1))
  SUMMARY="${SUMMARY}  PASS  $1\n"
  echo "[PASS] $1"
}

record_fail() {
  FAIL_COUNT=$((FAIL_COUNT + 1))
  SUMMARY="${SUMMARY}  FAIL  $1\n"
  echo "[FAIL] $1" >&2
}

record_skip() {
  SKIP_COUNT=$((SKIP_COUNT + 1))
  SUMMARY="${SUMMARY}  SKIP  $1\n"
  echo "[SKIP] $1"
}

# 1. JS syntax check
echo "==> Checking JavaScript syntax (chrome/*.js)..."
if command -v node >/dev/null 2>&1; then
  js_ok=1
  js_count=0
  for f in chrome/*.js chrome/lib/*.js chrome/test/*.js; do
    js_count=$((js_count + 1))
    if ! node --check "$f"; then
      js_ok=0
    fi
  done
  if [ "$js_ok" -eq 1 ]; then
    record_pass "JavaScript syntax ($js_count files)"
  else
    record_fail "JavaScript syntax"
  fi
else
  record_skip "JavaScript syntax (node not found)"
fi

# 1b. Chrome UI unit tests (chrome/lib helpers)
echo "==> Running chrome UI JS unit tests..."
if command -v node >/dev/null 2>&1; then
  if node --test chrome/test/*.test.js >/dev/null; then
    record_pass "Chrome UI JS unit tests"
  else
    record_fail "Chrome UI JS unit tests"
  fi
else
  record_skip "Chrome UI JS unit tests (node not found)"
fi

# 2. CSS brace balance + @import resolution + HTML asset links
echo "==> Checking CSS integrity & HTML asset references..."
if command -v node >/dev/null 2>&1; then
  if node -e '
    const fs = require("fs");
    const path = require("path");
    let errs = [];

    const cssFiles = [
      "chrome/style.css",
      ...fs.readdirSync("chrome/styles")
        .filter(f => f.endsWith(".css"))
        .map(f => path.join("chrome/styles", f))
    ];
    for (const file of cssFiles) {
      const text = fs.readFileSync(file, "utf8");
      let depth = 0;
      let inComment = false;
      let inStr = null;
      for (let i = 0; i < text.length; i++) {
        const c = text[i], n = text[i + 1];
        if (inComment) {
          if (c === "*" && n === "/") { inComment = false; i++; }
          continue;
        }
        if (inStr) {
          if (c === "\\") { i++; continue; }
          if (c === inStr) inStr = null;
          continue;
        }
        if (c === "/" && n === "*") { inComment = true; i++; continue; }
        if (c === "\"" || c === "\x27") { inStr = c; continue; }
        if (c === "{") depth++;
        else if (c === "}") {
          depth--;
          if (depth < 0) errs.push(`${file}: unmatched closing brace`);
        }
      }
      if (depth !== 0) errs.push(`${file}: unbalanced braces (depth=${depth})`);

      const importRe = /@import\s+url\(\s*["\x27]?([^"\x27)]+)["\x27]?\s*\)/g;
      let m;
      while ((m = importRe.exec(text))) {
        const target = path.resolve(path.dirname(file), m[1]);
        if (!fs.existsSync(target)) {
          errs.push(`${file}: missing @import target ${m[1]}`);
        }
      }
    }

    const htmlFiles = fs.readdirSync("chrome").filter(f => f.endsWith(".html"));
    for (const hf of htmlFiles) {
      const full = path.join("chrome", hf);
      const html = fs.readFileSync(full, "utf8");
      const refRe = /(?:src|href)=["\x27]([^"\x27#?]+)["\x27]/g;
      let m;
      while ((m = refRe.exec(html))) {
        const ref = m[1];
        if (/^(https?:|data:|mailto:|navigator:)/i.test(ref)) continue;
        const target = path.resolve("chrome", ref);
        if (!fs.existsSync(target)) {
          errs.push(`${full}: missing asset ${ref}`);
        }
      }
    }

    if (errs.length > 0) {
      console.error(errs.join("\n"));
      process.exit(1);
    }
    console.log(`Checked ${cssFiles.length} CSS files and ${htmlFiles.length} HTML files.`);
  '; then
    record_pass "CSS brace balance & HTML asset references"
  else
    record_fail "CSS brace balance & HTML asset references"
  fi
else
  record_skip "CSS & HTML integrity (node not found)"
fi

# 2b. Tauri command ACL & capability parity check
echo "==> Checking Tauri command permissions parity..."
if command -v node >/dev/null 2>&1; then
  if node -e '
    const fs = require("fs");
    const lib = fs.readFileSync("src-tauri/src/lib.rs", "utf8");
    const m = lib.match(/generate_handler!\[([\s\S]*?)\]/);
    if (!m) { console.error("Could not locate generate_handler! in lib.rs"); process.exit(1); }
    const handlerCmds = [...m[1].matchAll(/(?:commands::)?([a-z0-9_]+)\s*,/g)].map(x => x[1]);
    const bridgeToml = fs.readFileSync("src-tauri/permissions/bridge.toml", "utf8");
    const buildRs = fs.readFileSync("src-tauri/build.rs", "utf8");
    const errs = [];
    for (const cmd of handlerCmds) {
      if (!bridgeToml.includes(`"${cmd}"`)) errs.push(`Missing in src-tauri/permissions/bridge.toml: ${cmd}`);
      if (!buildRs.includes(`"${cmd}"`)) errs.push(`Missing in src-tauri/build.rs: ${cmd}`);
    }
    const chromeCap = fs.readFileSync("src-tauri/capabilities/chrome.json", "utf8");
    for (const wv of ["browser-bar*", "menu-popover*", "tab-popover*", "omnibox-popover*", "permission-popover*", "find-bar*", "download-toast*", "tab-search*"]) {
      if (!chromeCap.includes(`"${wv}"`)) errs.push(`Missing in src-tauri/capabilities/chrome.json: ${wv}`);
    }
    if (errs.length > 0) {
      console.error(errs.join("\n"));
      process.exit(1);
    }
    console.log(`Verified ${handlerCmds.length} Tauri commands across lib.rs, bridge.toml, and build.rs.`);
  '; then
    record_pass "Tauri command ACL & capability parity"
  else
    record_fail "Tauri command ACL & capability parity"
  fi
else
  record_skip "Tauri command ACL parity (node not found)"
fi

# 3. Rust strict check (0 warnings)
echo "==> Running strict Rust check (RUSTFLAGS=-D warnings)..."
if RUSTFLAGS="-D warnings" cargo check --manifest-path src-tauri/Cargo.toml --quiet; then
  record_pass "Rust cargo check (0 warnings)"
else
  record_fail "Rust cargo check (0 warnings)"
fi

# 4. Rust test suite
echo "==> Running Rust unit tests..."
if [ "$SKIP_E2E_MKV" -eq 1 ]; then
  if cargo test --manifest-path src-tauri/Cargo.toml --quiet -- --skip end_to_end_http_mkv_remux; then
    record_pass "Rust unit tests (MKV loopback test skipped)"
  else
    record_fail "Rust unit tests"
  fi
else
  if cargo test --manifest-path src-tauri/Cargo.toml --quiet; then
    record_pass "Rust full test suite (including MKV HTTP remux E2E)"
  else
    record_fail "Rust full test suite"
  fi
fi

# 5. WKWebExtension macOS runtime smoke test
if [ "$SKIP_WEBEXT" -eq 1 ]; then
  record_skip "WKWebExtension runtime smoke test (--skip-webext)"
elif [ "$(uname -s)" != "Darwin" ] || ! command -v swift >/dev/null 2>&1; then
  record_skip "WKWebExtension runtime smoke test (requires macOS + swift)"
else
  echo "==> Running WKWebExtension runtime smoke test..."
  if swift scripts/smoke-webext.swift; then
    record_pass "WKWebExtension synthetic MV3 runtime smoke test"
  else
    record_fail "WKWebExtension synthetic MV3 runtime smoke test"
  fi

  if [ "$PROBE_INSTALLED_EXT" -eq 1 ]; then
    echo "==> Probing installed extensions..."
    if swift scripts/smoke-webext.swift --installed; then
      record_pass "WKWebExtension installed extensions probe"
    else
      record_fail "WKWebExtension installed extensions probe"
    fi
  fi
fi

echo ""
echo "================ Smoke Test Summary ================"
printf "%b" "$SUMMARY"
echo "----------------------------------------------------"
echo "Passed: $PASS_COUNT | Failed: $FAIL_COUNT | Skipped: $SKIP_COUNT"
echo "===================================================="

if [ "$FAIL_COUNT" -ne 0 ]; then
  exit 1
fi
