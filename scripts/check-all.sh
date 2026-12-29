#!/usr/bin/env bash
# Builds and tests kitchen in stages, lightest first (docs/plans/0.0.9-frame.md, stage 2), and
# prints pass / skipped / failed per stage. Memory stays in check: one stage at a time, with
# CARGO_BUILD_JOBS (default 2) parallel jobs.
#
#   scripts/check-all.sh            stages A and B
#   scripts/check-all.sh A B        only these stages
#   CHECK_ONLY=1 scripts/check-all.sh   `cargo check` instead of tests (no code generation)
#   CLEAN=1 scripts/check-all.sh    remove target/ between stages (when disk is short)
set -uo pipefail
cd "$(dirname "$0")/.."
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"

declare -A CRATES=(
  [A]="kitchen-contract kitchen-dataframe kitchen-time kitchen-scene kitchen-threads kitchen-scene-store kitchen-engine kitchen-scripts kitchen-store kitchen-services kitchen-client kitchen-wire kitchen-server kitchen-mcp kitchen-web kitchen-tools kitchen-network kitchen-downloads kitchen-stream"
  [B]="kitchen-ui kitchen-table kitchen-plot kitchen-views kitchen-shell kitchen-panels kitchen-editor kitchen-pipeline kitchen-chat"
)
# Compute's stages (the CPU backend, the GPU) run in neuro-kitchen/kitchen-compute
declare -A FEATURES=([A]="" [B]="")
declare -A WHAT=(
  [A]="no GUI: contract, dataframe, time, scene, threads, scene store, engine, scripts, store, services, client, wire, server, mcp, web, tools, network, downloads, stream"
  [B]="GUI: theme, table, plots, views, frame, script panels, code, pipeline, agent (needs the GPUI system libraries on Linux)"
)

stages=("$@")
[ ${#stages[@]} -eq 0 ] && stages=(A B)

declare -A RESULT
for s in "${stages[@]}"; do
  [ -n "${CRATES[$s]:-}" ] || { echo "no stage $s (A B; compute's are in kitchen-compute)"; exit 2; }
  args=()
  for c in ${CRATES[$s]}; do args+=(-p "$c"); done
  [ -n "${FEATURES[$s]}" ] && args+=(--features "${FEATURES[$s]}")
  echo "== stage $s: ${WHAT[$s]}"
  if [ "${CHECK_ONLY:-0}" = 1 ]; then
    cmd=(cargo check --all-targets "${args[@]}")
  else
    cmd=(cargo test "${args[@]}")
  fi
  echo "   ${cmd[*]}"
  if "${cmd[@]}"; then RESULT[$s]="pass"; else RESULT[$s]="FAILED"; fi
  # kitchen-dataframe's Polars engine (feature `polars`, native only) rides with stage A
  if [ "$s" = A ] && [ "${RESULT[$s]}" = pass ] && [ "${CHECK_ONLY:-0}" != 1 ]; then
    cargo test -p kitchen-dataframe --features polars || RESULT[$s]="FAILED (kitchen-dataframe polars)"
  fi
  # kitchen-stream's parts are features: QUIC alone (what a viewer takes), then everything (the
  # MP4 tests skip, and say so, without the video fixture and ffmpeg; Vulkan finds no GPU on CI)
  if [ "$s" = A ] && [ "${RESULT[$s]}" = pass ] && [ "${CHECK_ONLY:-0}" != 1 ]; then
    cargo test -p kitchen-stream --features quic || RESULT[$s]="FAILED (kitchen-stream quic)"
    cargo test -p kitchen-stream --features full || RESULT[$s]="FAILED (kitchen-stream full)"
  fi
  # The video crate's optional MP4 decoder rides with stage B
  if [ "$s" = B ] && [ "${RESULT[$s]}" = pass ] && [ "${CHECK_ONLY:-0}" != 1 ]; then
    cargo test -p kitchen-views --features h264 || RESULT[$s]="FAILED (kitchen-views h264)"
  fi
  df -h . | tail -1 | awk '{print "   disk: " $3 " used, " $4 " free"}'
  command -v free >/dev/null && free -h | awk '/Mem:/ {print "   memory: " $3 " used of " $2}'
  [ "${CLEAN:-0}" = 1 ] && cargo clean
done

echo
echo "== summary"
failed=0
for s in "${stages[@]}"; do
  printf "  %s  %-60s %s\n" "$s" "${WHAT[$s]}" "${RESULT[$s]}"
  [[ "${RESULT[$s]}" == FAILED* ]] && failed=1
done
exit $failed
