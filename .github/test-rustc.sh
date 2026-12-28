#!/usr/bin/env bash
# cargo's RUSTC_WRAPPER where tests are built (app.yml): a test program, a
# crate's tests/*.rs, is compiled as it is, not optimised. That was over half
# of its build, and what takes a test's time is the code under test, which
# keeps its own level. Cargo has no profile for the one without the other.
# Cargo's fingerprints do not see it: nothing is built again without it.
rustc=$1
shift
args=("$@") test='' program=''
for a in "$@"; do
  case $a in
    --test) test=1 ;;
    */src/*) ;;
    tests/*.rs | */tests/*.rs) program=1 ;;
  esac
done
if [ -n "$test" ] && [ -n "$program" ]; then
  for i in "${!args[@]}"; do
    # a crate built faster than that (Cargo.toml) keeps its level
    if [ "${args[$i]}" = opt-level=1 ]; then args[$i]=opt-level=0; fi
  done
fi
exec "$rustc" "${args[@]}"
