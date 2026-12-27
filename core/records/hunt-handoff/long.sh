# long searches one after another; each part of its own seeds
mkdir -p $S/longbin; cd /home/user/Commonty/core/records
nice cargo test --release --locked --no-run -p commonty-records-store -p commonty-records-sim 2>&1 | grep -oE "/[^ )]*/[a-z]+-[0-9a-f]+\)" | tr -d ')' | while read b; do n=$(basename $b); cp $b $S/longbin/${n%-*}; done
cd store
run() { t=$(date +%s); out=$("$@" 2>&1); r=$?; echo "$LABEL: exit $r, $(( $(date +%s)-t ))s"; [ $r = 0 ] || echo "$out" | grep -v "^$" | cut -c1-1200 | tail -40; }
B=$S/longbin
LABEL="histories 6000" STORE_SEEDS=6000 STORE_FROM=770000000 run nice $B/histories
LABEL="killed 800 threads 300" KILL_ROUNDS=800 KILL_SEED=77 THREAD_ROUNDS=300 run nice $B/killed
LABEL="liars, known lies out" LIAR_FROM=7000000 LIAR_SEEDS=6000 run nice $B/liars
LABEL="liars, all lies" LIAR_KNOWN=1 LIAR_FROM=8000000 LIAR_SEEDS=3000 run nice $B/liars
LABEL="damage 60000" DAMAGE_FROM=9000000 DAMAGE_SEEDS=60000 run nice $B/damage
LABEL="changing 6000" KEY_FROM=700000 KEY_SEEDS=6000 run nice $B/changing
LABEL="boxes calls_lost 4000" BOX_FROM=500000 BOX_SEEDS=4000 run nice $B/boxes calls_lost
LABEL="boxes put back 4000" BOX_FROM=600000 BOX_SEEDS=4000 run nice $B/boxes a_box_put_back_at
LABEL="boxes put back and lost 6000" BOX_FROM=700000 BOX_SEEDS=6000 run nice $B/boxes a_box_put_back_and
LABEL="power 24+24" POWER_FROM=5000 POWER_SEEDS=24 run nice $B/power
cd ../sim
LABEL="sim nightly 12000" SIM_FROM=88000000000 SIM_SEEDS=12000 run nice $B/nightly --ignored --nocapture
echo finished
