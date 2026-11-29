#!/bin/sh
# Runs build-linux.sh with the Mac kept awake and a time limit (PAC_BUILD_LIMIT_SECONDS, default 25 minutes).
# On 2026-11-25 a build left to itself stalled for 14 hours while the Mac slept, with the fleet idle behind it.
exec caffeinate -i perl -e 'alarm shift; exec @ARGV' "${PAC_BUILD_LIMIT_SECONDS:-1500}" sh "$(dirname "$0")/build-linux.sh" "$@"
