S=/tmp/claude-0/s/131226029589/scratchpad; cd $S/llama
curl -sSfLO https://files.pythonhosted.org/packages/6c/50/e3eba8a25c3927659da15d80bdc3f5ce8692f4f7cda16eeabde5185e1164/llama_cpp_python-0.3.38.tar.gz
echo "$(python3 -c "import base64;print(base64.b64decode('BXDJc2teKiObZR2hhocjjuun/CNp3N/Yy7AJ3BMh4j8=').hex())")  llama_cpp_python-0.3.38.tar.gz" | sha256sum -c || exit 1
tar xf *.tar.gz && cd llama_cpp_python-0.3.38/vendor/llama.cpp && for p in $S/eng/native/ggml/*.patch; do patch -p1 -s < $p || exit 1; done
cmake -S $S/eng/native -B $S/eng/out -G Ninja -DCMAKE_BUILD_TYPE=Release -DLLAMA=$PWD -DGGML_NATIVE=ON && nice ninja -C $S/eng/out -j3 commonty_translate && echo BUILT
