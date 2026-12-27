cd /home/user/Commonty
S=/tmp/claude-0/s/131226029589/scratchpad
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_RESOLVER_FEATURE_UNIFICATION=workspace
( timeout 3000 bash .github/app-build.sh; echo "exit $?" ) > $S/log/build.log 2>&1
