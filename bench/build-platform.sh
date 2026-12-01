#!/usr/bin/env bash
# Build a floating platform in the benchmark world: a 30x30 smooth-stone slab at y 200
# (x 60..89, z 0..29) with a small oak hut on it, nothing underneath.
# Usage: bench/build-platform.sh   (server lives in bench/server)
set -euo pipefail
cd "$(dirname "$0")/server"
rm -f logs/latest.log
{
  until grep -q 'Done (' logs/latest.log 2>/dev/null; do sleep 2; done
  echo "forceload add 60 0 89 29"
  sleep 5
  echo "fill 60 200 0 89 200 29 minecraft:smooth_stone"
  echo "fill 70 201 10 79 205 19 minecraft:oak_planks hollow"
  echo "fill 70 206 10 79 206 19 minecraft:dark_oak_planks"
  sleep 3
  echo "forceload remove all"
  echo "save-all flush"
  sleep 10
  echo "stop"
} | java -Xms2G -Xmx4G -jar paper.jar --nogui
