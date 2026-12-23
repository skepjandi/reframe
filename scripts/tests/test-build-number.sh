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

# A lock is never taken over. Whatever the recorded owner (dead pid, a pid that is alive here, another host),
# every waiter fails closed with the lock-specific message, nothing is allocated and the lock is left in place.
lock_fails_closed() {   # $1 label, $2 owner text
  local d; d="$(fresh)"
  echo "$2" > "$d/build-number.lock"
  echo 700 > "$d/build-number"
  local i ok=1
  for i in $(seq 1 12); do
    ( env REFRAME_STATE_DIR="$d" REFRAME_LOCK_WAIT=1 REFRAME_BUILD_CLOCK=$((EPOCH + 9999)) "$SCRIPT" > "$d/out.$i" 2> "$d/err.$i" ; echo $? > "$d/rc.$i" ) &
  done
  wait
  for i in $(seq 1 12); do
    [ "$(cat "$d/rc.$i")" != 0 ] || ok=0
    [ ! -s "$d/out.$i" ] || ok=0
    grep -q "could not take the lock" "$d/err.$i" || ok=0
    grep -q "never removed automatically" "$d/err.$i" || ok=0
  done
  [ "$ok" = 1 ] && pass "$1: 12 concurrent waiters all fail closed with the lock message" || bad "$1: waiters must fail closed"
  [ -f "$d/build-number.lock" ] && pass "$1: the lock is left in place" || bad "$1: the lock must not be removed"
  [ "$(cat "$d/build-number.lock")" = "$2" ] && pass "$1: the owner record is untouched" || bad "$1: the lock must not be rewritten"
  expect_eq "$1: nothing was allocated" "$(cat "$d/build-number")" 700
  LOCKDIR="$d"
}
lock_fails_closed "stale lock (owner pid dead)" "pid 999999 on $(hostname) since 2026-01-01T00:00:00Z"
lock_fails_closed "lock owned by a pid that is alive here" "pid $$ on $(hostname) since 2026-01-01T00:00:00Z"
lock_fails_closed "lock owned by another host" "pid 1 on some-other-host since 2026-01-01T00:00:00Z"
# After a person removes the stale lock, concurrent allocation works again.
rm -f "$LOCKDIR/build-number.lock"
for i in $(seq 1 20); do
  ( alloc "$LOCKDIR" REFRAME_BUILD_CLOCK=$((EPOCH + 100)) > "$LOCKDIR/after.$i" ) &
done
wait
expect_eq "after manual removal: 20 concurrent allocations are distinct and consecutive" \
  "$(cat "$LOCKDIR"/after.* | sort -n | tr '\n' ' ')" "$(seq 701 720 | tr '\n' ' ')"

# A live holder: a second allocator waits, then gets the next number; with no wait it fails with the lock message.
d="$(fresh)"
( alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 3000)) REFRAME_BUILD_TEST_HOLD=2 > "$d/a.out" ) &
holder=$!
for _ in $(seq 1 100); do [ -f "$d/build-number.lock" ] && break; sleep 0.05; done
err="$(alloc "$d" REFRAME_LOCK_WAIT=0 REFRAME_BUILD_CLOCK=$((EPOCH + 3000)) 2>&1 >/dev/null)"
case "$err" in *"could not take the lock"*) pass "a live holder blocks a no-wait allocator with the lock message" ;; *) bad "no-wait allocator must report the lock (got: $err)" ;; esac
b="$(alloc "$d" REFRAME_LOCK_WAIT=20 REFRAME_BUILD_CLOCK=$((EPOCH + 3000)))"
wait "$holder"
expect_eq "the holder allocated the clock number" "$(cat "$d/a.out")" 3000
expect_eq "the waiter got the next number after the holder released" "$b" 3001
[ ! -e "$d/build-number.lock" ] && pass "the lock is released after a successful allocation" || bad "the lock must be released"

# The owner removes its own lock when terminated by INT, TERM or HUP, without allocating; SIGKILL leaves it (fail closed).
# Job control (`set -m`) is needed so the background child does not start with SIGINT ignored, as a
# non-interactive shell would otherwise leave it; a foreground Ctrl-C reaches the script normally.
set -m
for sig in TERM INT HUP; do
  d="$(fresh)"; echo 50 > "$d/build-number"
  env REFRAME_STATE_DIR="$d" REFRAME_BUILD_CLOCK=$((EPOCH + 9000)) REFRAME_BUILD_TEST_HOLD=30 "$SCRIPT" > /dev/null 2>&1 &
  pid=$!
  for _ in $(seq 1 100); do [ -f "$d/build-number.lock" ] && break; sleep 0.05; done
  kill -s "$sig" "$pid" 2> /dev/null; wait "$pid" 2> /dev/null
  [ ! -e "$d/build-number.lock" ] && pass "SIG$sig releases the lock" || bad "SIG$sig must release the lock"
  expect_eq "SIG$sig does not allocate" "$(cat "$d/build-number")" 50
done
set +m
d="$(fresh)"; echo 50 > "$d/build-number"
env REFRAME_STATE_DIR="$d" REFRAME_BUILD_CLOCK=$((EPOCH + 9000)) REFRAME_BUILD_TEST_HOLD=30 "$SCRIPT" > /dev/null 2>&1 &
pid=$!
for _ in $(seq 1 100); do [ -f "$d/build-number.lock" ] && break; sleep 0.05; done
kill -9 "$pid" 2> /dev/null; wait "$pid" 2> /dev/null
[ -f "$d/build-number.lock" ] && pass "SIGKILL leaves the lock behind" || bad "SIGKILL cannot run cleanup (test assumption)"
if alloc "$d" REFRAME_LOCK_WAIT=1 REFRAME_BUILD_CLOCK=$((EPOCH + 9000)) 2> /dev/null; then bad "the next run after SIGKILL must fail closed"; else pass "the next run after SIGKILL fails closed instead of stealing the lock"; fi

# Concurrency: 40 simultaneous allocations at the same clock reading are all distinct and consecutive. A broken
# lock fails only sometimes, hence the rounds.
for round in 1 2 3 4 5; do
  d="$(fresh)"
  for i in $(seq 1 40); do
    ( alloc "$d" REFRAME_BUILD_CLOCK=$((EPOCH + 3000)) > "$d/out.$i" ) &
  done
  wait
  sorted="$(cat "$d"/out.* | sort -n | tr '\n' ' ')"
  expected="$(seq 3000 3039 | tr '\n' ' ')"
  expect_eq "round $round, 40 concurrent allocations: all distinct and consecutive" "$sorted" "$expected"
  expect_eq "round $round, the state holds the highest" "$(cat "$d/build-number")" 3039
done

if [ "$fails" -ne 0 ]; then echo "$fails failure(s)" >&2; exit 1; fi
echo "all build-number tests passed"
