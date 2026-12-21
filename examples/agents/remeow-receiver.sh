#!/usr/bin/env bash
set -euo pipefail

: "${REMEOW_BINDING:?set the saved agent binding ID}"
: "${REMEOW_OBSERVED:?set the path to the provider target observation}"
: "${REMEOW_CONSUMER:?set a stable consumer ID for this agent}"

binary=${REMEOW_BINARY:-remeow}
session=${REMEOW_SESSION:-default}
receiver=(--binding "$REMEOW_BINDING" --observed "$REMEOW_OBSERVED")

case "${1:-}" in
  list)
    [[ $# -eq 1 ]]
    exec "$binary" handoff --session "$session" --json list "${receiver[@]}"
    ;;
  claim|ack)
    [[ $# -eq 2 ]]
    exec "$binary" handoff --session "$session" --json "$1" "${receiver[@]}" --consumer "$REMEOW_CONSUMER" "$2"
    ;;
  *)
    printf '%s\n' 'Usage: remeow-receiver.sh list | claim DELIVERY | ack DELIVERY' >&2
    exit 2
    ;;
esac
