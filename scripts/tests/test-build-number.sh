#!/usr/bin/env bash
# Tests scripts/build-number.sh: same-second allocation, clock rollback, override validation, persistence,
# limits, stale locks and concurrent allocation. Each case gets its own state directory.
set -uo pipefail
cd "$(dirname "$0")/../.."

SCRIPT="$PWD/scripts/build-number.sh"
EPOCH=1767225600
fails=0
pass() { echo "ok   - $1"; }
bad() { echo "FAIL - $1" >&2; fails=$((fails + 1)); }
expect_eq() { if [ "$2" = "$3" ]; then pass "$1"; else bad "$1 (expected '$3', got '$2')"; fi; }
fresh() { mktemp -d; }
alloc() { local dir="$1"; shift; env REFRAME_STATE_DIR="$dir" "$@" "$SCRIPT"; }

# Same second: two allocations at one clock reading differ and increase.
d="$(fresh)"
a="$(alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 1000)))"
b="$(alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 1000)))"
c="$(alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 1000)))"
expect_eq "first allocation is the clock" "$a" 1000
expect_eq "same second: second is last + 1" "$b" 1001
expect_eq "same second: third is last + 2" "$c" 1002

# Clock rollback (NTP step, skew, a restored VM): the number never decreases.
d="$(fresh)"
alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 5000)) > /dev/null
back="$(alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 100)))"
expect_eq "clock rolled back 4900 s: still last + 1" "$back" 5001
fwd="$(alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 9000)))"
expect_eq "clock moves forward again: follows the clock" "$fwd" 9000

# Persistence: a new process, even from another worktree, sees the same state directory.
d="$(fresh)"
alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 700)) > /dev/null
expect_eq "state survives in $d/build-number" "$(cat "$d/build-number")" 700

# Overrides are validated against the floor and then raise it.
d="$(fresh)"
alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 800)) > /dev/null
for value in 800 799 1; do
  if alloc "$d" REFRAME_BUILD_NUMBER="$value" 2> /dev/null; then bad "override $value (<= last 800) must be rejected"; else pass "override $value (<= last 800) is rejected"; fi
done
expect_eq "rejected overrides leave the state alone" "$(cat "$d/build-number")" 800
expect_eq "override above the floor is accepted" "$(alloc "$d" REFRAME_BUILD_NUMBER=900)" 900
expect_eq "an accepted override becomes the floor" "$(alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 850)))" 901
if alloc "$d" REFRAME_BUILD_NUMBER=900 2> /dev/null; then bad "repeating an accepted override must be rejected"; else pass "repeating an accepted override is rejected"; fi

# Malformed input and limits.
d="$(fresh)"
for value in abc -5 1.5 "1 2"; do
  if alloc "$d" REFRAME_BUILD_NUMBER="$value" 2> /dev/null; then bad "override '$value' must be rejected"; else pass "override '$value' is rejected"; fi
done
if alloc "$d" REFRAME_BUILD_NUMBER=2100000001 2> /dev/null; then bad "above Android's versionCode limit must be rejected"; else pass "above Android's versionCode limit is rejected"; fi
expect_eq "at the limit is accepted" "$(alloc "$d" REFRAME_BUILD_NUMBER=2100000000)" 2100000000
if alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 5)) 2> /dev/null; then bad "exceeding the limit by last + 1 must be rejected"; else pass "last + 1 above the limit is rejected"; fi
d="$(fresh)"
if alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH - 10)) 2> /dev/null; then bad "a clock before 2026 on an empty state must be rejected"; else pass "a clock before 2026 on an empty state is rejected"; fi
echo "not-a-number" > "$d/build-number"
if alloc "$d" 2> /dev/null; then bad "a corrupt state file must be rejected"; else pass "a corrupt state file is rejected"; fi

# A lock left by a dead process is taken over; a live holder is waited for, then reported.
d="$(fresh)"
mkdir "$d/build-number.lock"; echo 999999 > "$d/build-number.lock/pid"
expect_eq "stale lock (dead pid) is taken over" "$(alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 20)))" 20
d="$(fresh)"
mkdir "$d/build-number.lock"; echo $$ > "$d/build-number.lock/pid"
if timeout 60 env REFRAME_STATE_DIR="$d" REFRAME_BUILD_CLOCK=$((EPOCH + 20)) "$SCRIPT" 2> /dev/null; then bad "a lock held by a live process must block"; else pass "a lock held by a live process is not stolen"; fi

# Concurrency: 40 simultaneous allocations at the same clock reading are all distinct and consecutive.
d="$(fresh)"
for i in $(seq 1 40); do
  ( alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 3000)) > "$d/out.$i" ) &
done
wait
sorted="$(cat "$d"/out.* | sort -n | tr '\n' ' ')"
expected="$(seq 3000 3039 | tr '\n' ' ')"
expect_eq "40 concurrent allocations: all distinct and consecutive" "$sorted" "$expected"
expect_eq "the state holds the highest" "$(cat "$d/build-number")" 3039

if [ "$fails" -ne 0 ]; then echo "$fails failure(s)" >&2; exit 1; fi
echo "all build-number tests passed"
