#!/usr/bin/env bash
set -euo pipefail
if (( $# )) || ! command -v ffmpeg >/dev/null || ! command -v ffprobe >/dev/null; then
  # Keep unrelated third-party package feeds out of the media setup.
  source_file=/etc/apt/sources.list.d/ubuntu.sources
  if [[ ! -s "$source_file" ]]; then source_file=/etc/apt/sources.list; fi
  opts=(-o "Dir::Etc::sourcelist=$source_file" -o Dir::Etc::sourceparts=-)
  sudo apt-get "${opts[@]}" update
  sudo apt-get "${opts[@]}" install -y ffmpeg "$@"
fi
ffmpeg -version >/dev/null
ffprobe -version >/dev/null
