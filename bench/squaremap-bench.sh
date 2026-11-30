#!/usr/bin/env bash
# Time a squaremap full render of the benchmark world on the local Paper server.
set -euo pipefail
cd "$(dirname "$0")/server"
rm -f logs/latest.log
{
  until grep -q 'Done (' logs/latest.log 2>/dev/null; do sleep 1; done
  sleep 5
  echo "squaremap fullrender minecraft:overworld"
  date +%s > /tmp/sqm_start
  until grep -qiE 'finished.*render|render.*(finished|complete)' logs/latest.log 2>/dev/null; do sleep 2; done
  date +%s > /tmp/sqm_end
  echo "stop"
} | java -Xms2G -Xmx4G -jar paper.jar --nogui
echo "squaremap fullrender seconds: $(( $(cat /tmp/sqm_end) - $(cat /tmp/sqm_start) ))"
