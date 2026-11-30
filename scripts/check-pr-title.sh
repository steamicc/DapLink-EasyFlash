#!/usr/bin/env bash
# Check a pull request title. Pull requests are squash-merged: the title
# becomes the header of the commit on main, and semantic-release reads that
# header to decide the release (.releaserc.json, conventionalcommits preset).
#
# Usage: check-pr-title.sh <title>
#
# Rules:
#   - type(scope): description
#   - type: a Conventional Commits type (build, chore, ci, docs, feat, fix,
#     perf, refactor, revert, style, test);
#   - scope: optional, lowercase (deps, release…);
#   - "!" after the type or scope is allowed and gives a major release;
#   - description in lowercase: its first word is not capitalised ("Fix" is
#     refused, acronyms such as "FUS" or "OpenOCD" are allowed), no final
#     period;
#   - one line of at most 100 characters.
# Tested by scripts/test-check-pr-title.sh.
#
# Exit codes: 0 valid title, 1 invalid title (::error:: says why), 2 bad call.
set -euo pipefail

[ "$#" -eq 1 ] || { echo "usage: check-pr-title.sh <title>" >&2; exit 2; }
title=$1
max=100
types='build|chore|ci|docs|feat|fix|perf|refactor|revert|style|test'
example='fix: wait for the FUS to finish the upgrade before reporting success'

fail() {
  echo "::error::invalid pull request title '$title': $1 Expected form: '$example'"
  exit 1
}

case "$title" in
  *$'\n'* | *$'\r'*) fail "it must hold on one line." ;;
esac
[ "${#title}" -le "$max" ] || fail "${#title} characters, at most $max."
header_re="^($types)(\([a-z0-9][a-z0-9._/-]*\))?!?: ([^[:space:]].*)$"
[[ "$title" =~ $header_re ]] ||
  fail "it must start with 'type: ' or 'type(scope): ' followed by a description, type among ${types//|/, }, scope in lowercase."
description=${BASH_REMATCH[3]}
first_word=${description%%[[:space:]]*}
capitalised_re='^[A-Z][^A-Z]*$'
[[ "$first_word" =~ $capitalised_re ]] &&
  fail "the description starts in lowercase ('${first_word,}', not '$first_word')."
[[ "$description" == *. ]] && fail "no period at the end of the description."
echo "valid pull request title: '$title'"
