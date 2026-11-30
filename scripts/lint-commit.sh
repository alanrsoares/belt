#!/bin/sh
# Check one commit header (or PR title) against the repo's scoped Conventional
# Commits rules. Prints the reason and exits 1 on a violation.
#
#   scripts/lint-commit.sh "feat(webdriver): add >> scoping"
#
# The scope is required: release notes and release-please group by it, and a
# crate-named scope says which tool a change belongs to.
set -eu

TYPES="feat fix perf refactor docs test build ci chore revert style"
# Crates first, then the non-crate areas of the repo.
SCOPES="belt fanout jwt portkill pr webdriver local-common bench ci deps docs install justfile release repo skills"
MAX_SUBJECT=50

header=${1-}

fail() {
  {
    printf 'commit lint: %s\n  > %s\n' "$1" "$header"
    printf '  format: type(scope): subject\n'
    printf '  types:  %s\n  scopes: %s\n' "$TYPES" "$SCOPES"
  } >&2
  exit 1
}

# Git writes these itself.
case $header in
  'Merge '* | 'Revert "'*) exit 0 ;;
esac

# A squash merge appends the PR number; it is not part of the subject.
title=$(printf '%s' "$header" | sed -E 's/ \(#[0-9]+\)$//')

printf '%s\n' "$title" | grep -Eq '^[a-z]+\([^()]+\)!?: .+' ||
  fail "expected type(scope): subject (the scope is required)"

type=${title%%(*}
rest=${title#*\(}
scope=${rest%%)*}
subject=${title#*): }
subject=${subject#!: }

case " $TYPES " in *" $type "*) ;; *) fail "unknown type '$type'" ;; esac
case " $SCOPES " in *" $scope "*) ;; *) fail "unknown scope '$scope'" ;; esac

[ "${#subject}" -le "$MAX_SUBJECT" ] ||
  fail "subject is ${#subject} characters; keep it to $MAX_SUBJECT or fewer"
printf '%s' "$subject" | grep -Eq '^[a-z0-9]' ||
  fail "start the subject with a lowercase letter, in the imperative"
case $subject in *.) fail "no trailing period" ;; esac
