#!/usr/bin/env bash
# Allocates the next store build number (CFBundleVersion / Android versionCode) and prints it.
#
#   number = max(seconds since 2026-01-01 UTC, last allocated + 1)
#
# The last allocated number is kept in $REFRAME_STATE_DIR/build-number (default ~/.reframe), outside every
# worktree, and updated under a lock file with a write-then-rename, so, for everything that shares one
# state directory on a filesystem with atomic exclusive create:
#   - two allocations in the same second differ (the second is last + 1);
#   - a clock that jumps backwards cannot lower the number (last + 1 wins);
#   - concurrent allocations, from any worktree, never return the same number.
# REFRAME_BUILD_NUMBER overrides the clock but is validated against the same floor: it must be an integer
# strictly greater than the last allocated number, and it becomes the new floor. A number is consumed even
# if the build that asked for it fails (gaps are fine; repeats and decreases are not).
#
# The lock FAILS CLOSED. It is only ever removed by the process that created it (on exit or on INT, TERM and
# HUP). A lock that outlives its owner (SIGKILL, power loss) is never taken over automatically: process ids
# mean nothing across hosts and two waiters cannot both safely "steal" one. The next run waits
# REFRAME_LOCK_WAIT seconds (default 30), then stops with the owner recorded in the lock, and a person removes
# it after checking that no allocator is running on any host that shares the state directory.
#
# Scope of the guarantee: uniqueness and monotonicity hold for everything that shares one state directory.
# Two machines with separate state directories only share the clock as a seed; to guarantee uniqueness across
# machines or CI runners, point REFRAME_STATE_DIR at one shared store (or have one coordinator allocate). A
# network filesystem without atomic exclusive create is not supported.
#
# The lock is one file that bash itself creates with O_EXCL (noclobber) and that one unlink removes. It was a
# directory made with `mkdir` and removed with `rm -rf`; on Ubuntu 26.04, whose coreutils are a new
# implementation, two allocators then held it at once and got the same number.
#
# Test hooks: REFRAME_BUILD_CLOCK (a Unix time in seconds) replaces `date`; REFRAME_BUILD_TEST_HOLD (seconds)
# keeps the lock held inside the critical section.
set -euo pipefail

EPOCH_2026=1767225600
LIMIT=2100000000   # Android's versionCode maximum
STATE_DIR="${REFRAME_STATE_DIR:-$HOME/.reframe}"
STATE="$STATE_DIR/build-number"
LOCK="$STATE_DIR/build-number.lock"

fail() { echo "build-number: $*" >&2; exit 1; }
is_integer() { case "$1" in ''|*[!0-9]*) return 1 ;; *) return 0 ;; esac; }

mkdir -p "$STATE_DIR"

owner="pid $$ on $(hostname) since $(date -u +%Y-%m-%dT%H:%M:%SZ)"
WAIT="${REFRAME_LOCK_WAIT:-30}"
is_integer "$WAIT" || fail "REFRAME_LOCK_WAIT must be an integer number of seconds: '$WAIT'"
# Set before the lock is taken, so that no signal can fall between taking it and being ready to remove it. The
# owner record decides: a waiter that is interrupted never removes a lock that another process holds.
release() { [ "$(cat "$LOCK" 2> /dev/null)" != "$owner" ] || rm -f "$LOCK"; }
trap release EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

acquired=0
set -o noclobber
for _ in $(seq 1 $(( WAIT * 10 + 1 ))); do
  if { echo "$owner" > "$LOCK"; } 2> /dev/null; then
    acquired=1
    break
  fi
  sleep 0.1
done
set +o noclobber
if [ "$acquired" != 1 ]; then
  fail "could not take the lock $LOCK within ${WAIT}s. Owner recorded in it: $(cat "$LOCK" 2> /dev/null || echo unknown). It is never removed automatically: if that process is gone on every host sharing $STATE_DIR, remove the file by hand and run again"
fi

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

if [ -n "${REFRAME_BUILD_TEST_HOLD:-}" ]; then   # test hook: stay inside the critical section
  sleep "$REFRAME_BUILD_TEST_HOLD" &
  wait $!
fi

tmp="$STATE.$$.tmp"
echo "$next" > "$tmp"
mv -f "$tmp" "$STATE"
echo "$next"
