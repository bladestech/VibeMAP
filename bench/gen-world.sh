#!/usr/bin/env bash
# Pregenerate the benchmark world with Chunky on a local Paper server.
# Usage: bench/gen-world.sh [radius]   (run from anywhere; server lives in bench/server)
set -euo pipefail
RADIUS="${1:-3072}"
cd "$(dirname "$0")/server"
rm -f logs/latest.log
{
  until grep -q 'Done (' logs/latest.log 2>/dev/null; do sleep 2; done
  echo "chunky world world"
  echo "chunky center 0 0"
  echo "chunky radius $RADIUS"
  echo "chunky start"
  until grep -qiE 'Task finished for|Task completed' logs/latest.log 2>/dev/null; do sleep 10; done
  echo "save-all flush"
  sleep 15
  echo "stop"
} | java -Xms2G -Xmx4G -jar paper.jar --nogui
