set -euo pipefail
sdk=${ANDROID_SDK_ROOT:?this job needs the android image}
image=$(cd "$sdk" && ls -d system-images/*/google_apis/x86_64 | sort | tail -1)
export ANDROID_USER_HOME=$HOME/.android ANDROID_AVD_HOME=$HOME/.android/avd ANDROID_SERIAL=emulator-5554
mkdir -p "$ANDROID_AVD_HOME/ci.avd"
printf 'path=%s\n' "$ANDROID_AVD_HOME/ci.avd" > "$ANDROID_AVD_HOME/ci.ini"
printf '%s\n' "image.sysdir.1=$image/" abi.type=x86_64 hw.cpu.arch=x86_64 hw.ramSize=2048 \
  disk.dataPartition.size=4G hw.gpu.enabled=yes hw.gpu.mode=swiftshader_indirect > "$ANDROID_AVD_HOME/ci.avd/config.ini"
"$sdk/emulator/emulator" -avd ci -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect -no-metrics -port 5554 -accel on > "$HOME/emulator.log" 2>&1 &
emulator=$!
adb=$sdk/platform-tools/adb
trap 'kill $emulator 2>/dev/null || true; "$adb" kill-server >/dev/null 2>&1 || true' EXIT
export PATH=$sdk/platform-tools:$PATH
end=$((SECONDS + 600))
until [ "$("$adb" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; do
  if ! kill -0 $emulator 2>/dev/null || [ $SECONDS -ge $end ]; then
    echo "::error::the emulator did not boot"; tail -40 "$HOME/emulator.log"; exit 1
  fi
  sleep 0.5
done
while IFS= read -r line; do
  [ -z "$line" ] || sh -c "$line"
done <<< "$COMMONTY_EMULATOR_SCRIPT"
