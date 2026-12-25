#!/usr/bin/env bash
# Open or update the pull request of a branch on Tangled: if the branch has
# an open pull request, submit a new round of it (the pushed tip) and set its
# title and body; otherwise create one. Push the branch first.
#
# usage: tangled-pr.sh <branch> <base> <title> <body.md>
#
# Runs in a checkout of the repository, with the `tangled` CLI ($TANGLED,
# else on PATH) logged in. The CLI finds the repository from the checkout's
# remotes; no --repo, which would make it ignore the checked-out branch.
set -uo pipefail

branch=${1:?usage: tangled-pr.sh <branch> <base> <title> <body.md>}
base=${2:?} title=${3:?} body=${4:?}
tangled=${TANGLED:-tangled}
t() { "$tangled" --no-pager --color never "$@"; }
err=$(mktemp)
trap 'rm -f "$err"' EXIT

# `pull view` without an ID shows the open pull request of the checked-out branch
git checkout -q "$branch" || exit 2
if pr=$(t pull view --no-patch -T json 2>"$err"); then
  id=$(jq -r '.uri | split("/") | last' <<<"$pr")
  if ! t pull resubmit "$id" 2>"$err"; then
    # The tip is what the newest round already has: nothing to submit
    grep -qi unchanged "$err" || { cat "$err" >&2; exit 1; }
    echo "pull request $id: no new commits"
  fi
  t pull edit "$id" -t "$title" -b - <"$body" || exit 1
  echo "updated pull request $id"
elif grep -q '^Error: No open pull request from branch' "$err"; then
  t pull create --from "$branch" --to "$base" -t "$title" -b - <"$body" || exit 1
else
  # Tangled unreachable or the like: don't risk a second pull request
  cat "$err" >&2
  exit 1
fi
