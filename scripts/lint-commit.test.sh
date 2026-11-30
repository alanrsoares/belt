#!/bin/sh
# Table test for lint-commit.sh: `ok` headers must pass, `bad` must fail.
set -u
cd "$(dirname "$0")" || exit 1
failed=0

check() {
  want=$1 header=$2
  if ./lint-commit.sh "$header" >/dev/null 2>&1; then got=ok; else got=bad; fi
  if [ "$got" != "$want" ]; then
    printf 'FAIL: expected %s for: %s\n' "$want" "$header"
    failed=1
  fi
}

check ok  'feat(webdriver): add >> scoping, fill-env and repl stop'
check ok  'feat(webdriver): add >> scoping, fill-env and repl stop (#17)'
check ok  'fix(local-common)!: drop the legacy path helper'
check ok  'chore(release): release main'
check ok  'Merge pull request #7 from alanrsoares/perf/fanout-runner'
check ok  'Revert "feat(pr): add attach"'
check bad 'add scoping'
check bad 'feat: add scoping'
check bad 'feat(): add scoping'
check bad 'feature(webdriver): add scoping'
check bad 'feat(browser): add scoping'
check bad 'feat(Webdriver): add scoping'
check bad 'feat(webdriver): Add scoping'
check bad 'feat(webdriver): add scoping.'
check bad 'feat(webdriver): add a locator chain operator for scoping nested containers'
check bad 'feat(webdriver):add scoping'
check bad ''

[ "$failed" -eq 0 ] && echo "lint-commit: all cases pass"
exit "$failed"
