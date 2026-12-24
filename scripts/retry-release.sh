#!/usr/bin/env bash
# Re-run a release run's failed jobs for as long as the only thing wrong is
# that GitHub had no machine to give them.
#
#   scripts/retry-release.sh <run id>            wait for the run, retry it
#   scripts/retry-release.sh --verdict <run id> [attempt]
#                                                say what it would do, and stop
#
# Such a job is cancelled after about 15 minutes with no steps run and the
# annotation "The job was not acquired by Runner ...". Anything else (a build
# that broke, a run somebody cancelled) is left alone.
#
# Needs GH_TOKEN and GH_REPO, with actions: write and checks: read.
set -euo pipefail

MAX_ATTEMPTS="${MAX_ATTEMPTS:-14}"
PAUSE="${PAUSE:-300}"
REPO="${GH_REPO:?set GH_REPO to owner/name}"

# success | shortage | failed
verdict() {
  local path="repos/$REPO/actions/runs/$1" jobs id steps
  if [ -n "${2:-}" ]; then path="$path/attempts/$2"; fi
  jobs=$(gh api --paginate "$path/jobs" \
    -q '.jobs[] | select(.conclusion != "success" and .conclusion != "skipped") | "\(.id) \(.steps | length)"')
  if [ -z "$jobs" ]; then echo success; return; fi
  while read -r id steps; do
    if [ "$steps" != 0 ] || ! gh api "repos/$REPO/check-runs/$id/annotations" -q '.[].message' </dev/null |
      grep -c 'not acquired by Runner' >/dev/null; then
      echo failed; return
    fi
  done <<<"$jobs"
  echo shortage
}

if [ "${1:-}" = --verdict ]; then verdict "$2" "${3:-}"; exit; fi

RUN="${1:?usage: retry-release.sh <run id>}"
while :; do
  # A network error reads as "not finished yet" and is asked again.
  STATE=$(gh api "repos/$REPO/actions/runs/$RUN" -q '"\(.status) \(.run_attempt)"' || echo unknown)
  if [ "${STATE% *}" != completed ]; then sleep 60; continue; fi
  ATTEMPT="${STATE#* }"
  RESULT=$(verdict "$RUN")
  echo "attempt $ATTEMPT: $RESULT"
  case "$RESULT" in
    success) exit 0 ;;
    failed) echo "::error::Release run $RUN failed for a reason a retry won't fix."; exit 1 ;;
  esac
  if [ "$ATTEMPT" -ge "$MAX_ATTEMPTS" ]; then
    echo "::error::Still no machine after $ATTEMPT attempts. Re-run the failed jobs later."
    exit 1
  fi
  sleep "$PAUSE"
  gh run rerun "$RUN" --failed --repo "$REPO"
  sleep 60
done
