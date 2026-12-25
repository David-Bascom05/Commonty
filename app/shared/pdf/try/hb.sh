cd /home/user/Commonty; S=/tmp/pdf-try; mkdir -p app/shared/pdf/examples; cp $S/h.rs $S/form.rs app/shared/pdf/examples/
CARGO_TARGET_DIR=$S/tgt timeout 100 cargo build -p commonty-shared-pdf --example h 2>&1 | grep -A6 -E "^error|Finished"; rm -r app/shared/pdf/examples; pkill -f examples/h; sleep .3; (exec $S/tgt/debug/examples/h) > $S/h.log 2>&1 & sleep 1.5
