#!/usr/bin/env bash
# Tests of scripts/check-pr-title.sh: bash scripts/test-check-pr-title.sh
set -uo pipefail

script="$(dirname "$0")/check-pr-title.sh"
failures=0

expect() {
  local code=$1 title=$2 out status
  out=$(bash "$script" "$title" 2>&1)
  status=$?
  if [ "$status" -ne "$code" ]; then
    echo "FAIL (exit $status, expected $code): $title"
    echo "  $out"
    failures=$((failures + 1))
  fi
}

# Valid: titles merged on main, Dependabot, the release commit.
expect 0 "fix: wait for the FUS to finish the upgrade before reporting success"
expect 0 "docs: keep the FUS operator sources in fus-operator/"
expect 0 "ci: limit the semantic-release app token to contents: write"
expect 0 "fix: restore OpenOCD scripts/ search path for bundled releases"
expect 0 "build: validate PRs and mirror release matrix in CI"
expect 0 "chore: cargo fmt --all"
expect 0 "chore(deps): bump sysinfo 0.31 -> 0.38"
expect 0 "feat(deps): bump iced 0.13 -> 0.14 (with iced_aw 0.14, iced_fonts 0.3)"
expect 0 "chore(deps): cargo update — refresh lockfile, supersede Dependabot #3 and #4"
expect 0 "build(deps): bump rand from 0.8.5 to 0.8.6"
# .github/dependabot.yml (prefix chore(deps)): grouped and security updates.
expect 0 "chore(deps): bump the cargo group across 1 directory with 12 updates"
expect 0 "chore(deps): bump the github-actions group with 3 updates"
expect 0 "chore(deps): bump @semantic-release/commit-analyzer from 13.0.1 to 13.1.0"
expect 0 "chore(release): v1.4.1"
expect 0 "feat!: drop the legacy settings format"
expect 0 "feat(gui)!: drop the legacy settings format"
expect 0 "chore: $(printf 'a%.0s' $(seq 93))"

# Invalid.
expect 1 "New gui"
expect 1 "Switch to Rust version"
expect 1 "feature: add a thing"
expect 1 "feat(GUI): add a thing"
expect 1 "feat (gui): add a thing"
expect 1 "feat:add a thing"
expect 1 "feat: "
expect 1 "feat:  add a thing"
expect 1 "fix: Wait for the FUS"
expect 1 "fix: A small fix"
expect 1 "fix: wait for the FUS."
expect 1 "chore: $(printf 'a%.0s' $(seq 94))"
expect 1 "fix: one
two"

# Bad call.
bash "$script" >/dev/null 2>&1
[ $? -eq 2 ] || { echo "FAIL: no argument must exit 2"; failures=$((failures + 1)); }

if [ "$failures" -ne 0 ]; then
  echo "$failures test(s) failed"
  exit 1
fi
echo "all tests passed"
