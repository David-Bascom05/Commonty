S=/tmp/claude-0/s/131226029589/scratchpad; mkdir -p $S/comet; cd $S/comet
nice -n 19 python3 -m venv v; nice -n 19 v/bin/pip -q install torch --index-url https://download.pytorch.org/whl/cpu || nice -n 19 v/bin/pip -q install torch
nice -n 19 v/bin/pip -q install unbabel-comet; echo pip $?
curl -sSfL -o model.ckpt https://huggingface.co/Unbabel/wmt22-comet-da/resolve/main/checkpoints/model.ckpt; echo ckpt $?
curl -sSfL -o hparams.yaml https://huggingface.co/Unbabel/wmt22-comet-da/resolve/main/hparams.yaml; ls -la
