#!/usr/bin/env bash
# Builds every package into dist/, inside the container.
set -euo pipefail
cd "$(dirname "$0")/../.."

podman build --tag sanecho-build --file packaging/linux/Dockerfile .
mkdir -p dist target
podman run --rm --security-opt label=disable \
  --volume "$PWD:/src" \
  --volume sanecho-target:/src/target \
  --volume sanecho-registry:/opt/cargo/registry \
  sanecho-build bash packaging/linux/package.sh
