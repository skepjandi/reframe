#!/usr/bin/env bash
# Allocates the next store build number (CFBundleVersion / Android versionCode) and prints it.
#
#   number = max(seconds since 2026-01-01 UTC, last allocated + 1)
#
# The last allocated number is kept in $REFRAME_STATE_DIR/build-number (default ~/.reframe), outside every
# worktree, and updated under an atomic `mkdir` lock with a write-then-rename, so:
#   - two allocations in the same second differ (the second is last + 1);
#   - a clock that jumps backwards cannot lower the number (last + 1 wins);
#   - concurrent allocations, from any worktree on this machine, never return the same number.
# REFRAME_BUILD_NUMBER overrides the clock but is validated against the same floor: it must be an integer
# strictly greater than the last allocated number, and it becomes the new floor. A number is consumed even
# if the build that asked for it fails (gaps are fine; repeats and decreases are not).
#
# Scope of the guarantee: uniqueness and monotonicity hold for everything that shares one state directory.
# Two machines with separate state directories only share the clock as a seed; to guarantee uniqueness across
# machines or CI runners, point REFRAME_STATE_DIR at one shared store (or have one coordinator allocate).
#
# Test hooks: REFRAME_BUILD_CLOCK (a Unix time in seconds) replaces `date`.
set -euo pipefail

EPOCH_2026=1767225600
LIMIT=2100000000   # Android's versionCode maximum
STATE_DIR="${REFRAME_STATE_DIR:-$HOME/.reframe}"
STATE="$STATE_DIR/build-number"
LOCK="$STATE_DIR/build-number.lock"

fail() { echo "build-number: $*" >&2; exit 1; }
is_integer() { case "$1" in ''|*[!0-9]*) return 1 ;; *) return 0 ;; esac; }

mkdir -p "$STATE_DIR"

acquired=0
for _ in $(seq 1 300); do
  if mkdir "$LOCK" 2>/dev/null; then
    echo "$$" > "$LOCK/pid"
    acquired=1
    break
  fi
  holder="$(cat "$LOCK/pid" 2>/dev/null || true)"
  if [ -n "$holder" ] && ! kill -0 "$holder" 2>/dev/null; then
    rm -rf "$LOCK"   # the process that held it died; take over
    continue
  fi
  sleep 0.1
done
[ "$acquired" = 1 ] || fail "could not take the lock $LOCK (held by pid $(cat "$LOCK/pid" 2>/dev/null || echo unknown))"
trap 'rm -rf "$LOCK"' EXIT

last=0
if [ -f "$STATE" ]; then
  last="$(tr -d '[:space:]' < "$STATE")"
  is_integer "$last" || fail "$STATE does not hold an integer: '$last'"
fi

if [ -n "${REFRAME_BUILD_NUMBER:-}" ]; then
  is_integer "$REFRAME_BUILD_NUMBER" || fail "REFRAME_BUILD_NUMBER must be an integer: '$REFRAME_BUILD_NUMBER'"
  [ "$REFRAME_BUILD_NUMBER" -gt "$last" ] \
    || fail "REFRAME_BUILD_NUMBER=$REFRAME_BUILD_NUMBER must be greater than the last allocated number ($last)"
  next="$REFRAME_BUILD_NUMBER"
else
  clock="${REFRAME_BUILD_CLOCK:-$(date -u +%s)}"
  is_integer "$clock" || fail "clock is not an integer: '$clock'"
  now=$(( clock - EPOCH_2026 ))
  # A clock before the epoch is wrong (dead CMOS battery, an unset VM clock): seeding from it would restart
  # the sequence at last + 1 on a fresh state directory, below numbers already uploaded elsewhere.
  [ "$now" -ge 0 ] || fail "the clock reads before 2026-01-01 UTC ($clock); fix the clock or set REFRAME_BUILD_NUMBER"
  next=$(( last + 1 ))
  [ "$now" -le "$next" ] || next="$now"
fi

[ "$next" -le "$LIMIT" ] || fail "$next exceeds Android's versionCode limit of $LIMIT"
[ "$next" -gt 0 ] || fail "$next is not a positive build number (is the clock before 2026-01-01?)"

tmp="$STATE.$$.tmp"
echo "$next" > "$tmp"
mv -f "$tmp" "$STATE"
echo "$next"
