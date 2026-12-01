#!/usr/bin/env bash
# Build test structures in the benchmark world for checking tall builds on the map:
# a 20x20 stone-brick tower (y -20..236) with glass bands, a red roof and an iron spire
# to y 300 at x/z 0..19, plus a thin 6x6 gold spire to y 180 at x 30..35, z 0..5.
# Usage: bench/build-tower.sh   (server lives in bench/server)
set -euo pipefail
cd "$(dirname "$0")/server"
rm -f logs/latest.log
{
  until grep -q 'Done (' logs/latest.log 2>/dev/null; do sleep 2; done
  echo "forceload add 0 0 47 47"
  sleep 5
  # Hollow shell in segments (fill is capped at 32768 blocks per command).
  for seg in "-20 43" "44 107" "108 171" "172 235"; do
    set -- $seg
    echo "fill 0 $1 0 19 $2 19 minecraft:stone_bricks hollow"
  done
  for y in $(seq 50 10 230); do
    echo "fill 0 $y 0 19 $((y + 1)) 19 minecraft:light_blue_stained_glass replace minecraft:stone_bricks"
  done
  echo "fill 0 236 0 19 236 19 minecraft:red_concrete"
  echo "fill 8 237 8 11 300 11 minecraft:iron_block"
  echo "fill 30 -20 0 35 180 5 minecraft:gold_block"
  sleep 3
  echo "forceload remove all"
  echo "save-all flush"
  sleep 10
  echo "stop"
} | java -Xms2G -Xmx4G -jar paper.jar --nogui
