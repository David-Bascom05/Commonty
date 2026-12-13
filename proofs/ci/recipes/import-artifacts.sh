#!/usr/bin/env bash
set -euo pipefail
# A reviewed builder expression has produced this immutable bundle. Actual
# bytes/descriptors are hashed independently by the authority after this copy.
mkdir "$out"
cp -a "$artifactBundle"/. "$out/"
