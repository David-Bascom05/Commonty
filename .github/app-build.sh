#!/usr/bin/env bash
# The app's one build on a CI machine (app.yml; docs/design/ci.md, One build
# a job): the app's crates and the commands their tests and the walk run,
# chosen together and in the tests' profile, so cargo works out one set of
# features and compiles each crate once for the commands, the window and the
# tests. Two package selections are two sets of features, and two builds.
#   app-build.sh        from anywhere in the repository
set -euo pipefail
p=()
for u in commonty-app-core commonty-app-keystore commonty-app-authn commonty-agent commonty-app-device \
  commonty-app-org commonty-app-photos commonty-app-movies commonty-app-mail commonty-app-git \
  commonty-app-translate \
  commonty-app-computers commonty-app-files commonty-app-people commonty-app-recovery commonty-app-games commonty-app-backup commonty-app-updater commonty-app commonty-loopback \
  commonty-git commonty-git-testing; do p+=(-p "$u"); done
# the admin's command, for the sign-in tests: it installs Linux boxes and
# has never built on Windows
[ "${RUNNER_OS:-Linux}" = Windows ] || p+=(-p commonty)
# every library and program of theirs: the window, the bundled commands and
# the test agent
cargo build --profile test "${p[@]}" --lib --bins
