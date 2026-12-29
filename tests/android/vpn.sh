# shellcheck shell=bash
# What Android does with a VPN like ours, asked of an emulator before the code
# that counts on it is written (docs/design/network-way-out.md, On a phone).
# It answers questions and judges none but those on names, which the app's own
# code answers (Names.java); else it fails only if it could not ask.
# Everything it asks is on this machine (vpn.py).
#   vpn.sh <apk> <sdk> <vpn.py> <emulator.sh> <Android's number> [names]
# with `names` that part alone (tests/default.nix, android-vpn-vm, android-9-names-vm)
set -euo pipefail
apk=$1
# shellcheck disable=SC2034 # emulator.sh's
sdk=$2/libexec/android-sdk
at=$TMPDIR/world
mkdir -p "$at"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 -subj /CN=trial -keyout "$at/key" -out "$at/cert" 2> /dev/null
cat "$at/key" "$at/cert" > "$at/key.pem"
# shellcheck disable=SC1090
. "$4"
own=org.commonty.vpntrial
python3 "$3" "$at" > "$at/log" 2>&1 &
world=$!

emulator "android-$5/google_apis/x86_64" 720 1280 320
# shellcheck disable=SC2154 # emu: emulator.sh's
trap 'kill $world $emu 2>/dev/null || true; $adb kill-server 2>/dev/null || true' EXIT

answer() { say "answer: $1: ${2:-nothing}"; }
wrong=0
# what must be so: `$2` is `$3`
must() { answer "$1" "$2"; [ "$2" = "$3" ] || { wrong=$((wrong + 1)); say "WRONG: $1: not \"$3\""; }; }
over() {
  if [ "$wrong" != 0 ]; then say "$wrong answers on names are wrong"; return 1; fi
  say "all was asked"
}
# no answer of the phone's may hold the others up
phone() { timeout 60 "$adb" shell "$@" 2>&1 < /dev/null | tr -d '\r' || true; }
root() { phone "su 0 sh -c '$1'"; }
# the VPN's own process (Net) or the app's (App) does `$2` with `$3`
tell() {
  phone "am broadcast --receiver-foreground --include-stopped-packages -n '$own/.Told\$$1' --es do '$2' --es with '${3:-}'" |
    sed -n 's/.*data="\(.*\)".*/\1/p'
}
make() { local r; r=$(tell Net make "$1"); [ "$r" = yes ] || say "made with $1: ${r:-no answer}"; sleep 1; }
count() { grep -c -- "$1" "$at/heard" 2>/dev/null || true; }
nth=0
# a name nobody asked for before, so that no answer is kept
fresh() { nth=$((nth + 1)); name=n$nth.site.test; }
# what any program gets, and by which way its question went
names() {
  local got by='' all='' n=0 app=''
  # three names, each new: one lost packet is no answer
  for _ in 1 2 3; do
    fresh
    got=$(phone "ping -c1 -W3 $name" | head -1)
    case $got in PING*) n=$((n + 1)) ;; *) by=" (${got:-no answer})" ;; esac
    all+=" $(sed -n "s/ name $name\$//p" "$at/heard" | sort -u | tr '\n' ' ')"
    fresh
    app+=" $(tell App name "$name");"
  done
  answer "$1, a program" "$n of 3 found$by; asked at:$all"
  answer "$1, the app itself" "$app"
}
# three names each, asked by any program and by the service that passes them on:
# all found, asked at `$2` alone, and none asked again at our own name server
passes() {
  local n=0 all='' to
  for _ in 1 2 3; do
    fresh
    [[ $(phone "ping -c1 -W3 $name" | head -1) == PING*\(93.* ]] && n=$((n + 1))
    all+=$(sed -n "s/ name $name\$//p" "$at/heard")$'\n'
  done
  must "$1: found by a program" "$n of 3" "3 of 3"
  for _ in 1 2 3; do
    fresh
    must "$1: passed on" "$(tell Net passes "$name")" "found, came back 0"
    all+=$(sed -n "s/ name $name\$//p" "$at/heard")$'\n'
  done
  to=$(sort -u <<< "$all" | tr -s '\n' ' ')
  must "$1: asked at" "${to# }" "$2 "
}
pings() { local r; r=$(phone "ping -c1 -W3 $1"); if [[ $r == *" 0% packet loss"* ]]; then echo yes; else echo no; fi; }
ways() {
  answer "$1: the service to its box" "$(tell Net udp 81.2.69.142:7482:!hello)"
  nth=$((nth + 1))
  answer "$1: the service to a relay, by name" "$(tell Net tcp relay$nth.site.test:443:hello)"
  answer "$1: the app itself to a site" "$(tell App udp 93.184.215.14:9009:app)"
  answer "$1: a program to a site" "$(phone "echo shell | nc -u -w 3 93.184.215.14 9009")"
}
# what goes out while `$2...` happens: many datagrams, each from a socket of its own
during() {
  local tag=$1; shift
  # from a program that is not the app's: the app ends in some of these
  $adb shell "i=0; while [ \$i -lt 200 ]; do (echo $tag-\$i | nc -u -w 1 93.184.215.14 9009 >/dev/null 2>&1 &); i=\$((i+1)); sleep 0.1; done" > /dev/null 2>&1 < /dev/null &
  local loop=$!
  sleep 4
  "$@" >&2 || true
  wait $loop || true
  sleep 2
  echo "through home $(count "^home udp .* $tag-"), beside it $(count "^direct udp $tag-"), of 200"
}
up() { [[ $(phone 'ip -o link') == *tun[0-9]* ]]; }

# the phone's own network leads to vpn.py: names, the site, the box, the relay.
# Only what leaves by a real interface, so what goes into the VPN is untouched
own_servers=()
leads() {
  local to
  for to in "${own_servers[@]}" "udp -o wlan0 --dport 53 :5354" "udp --dport 53 :5355" "udp -d 93.184.215.14 --dport 9009 :9009" "tcp -d 93.184.215.14 --dport 80 :8081" "udp -d 81.2.69.142 --dport 7482 :7482" "tcp -d 81.2.69.143 --dport 443 :8443"; do
    root "iptables -w -t nat -A trial -p ${to% :*} -j DNAT --to-destination 10.0.2.2:${to##*:}"
  done
}
rules() {
  root "iptables -w -t nat -N trial; iptables -w -t nat -F trial; iptables -w -t nat -A trial -o lo -j RETURN; iptables -w -t nat -A trial -o tun+ -j RETURN; iptables -w -t nat -I OUTPUT -j trial"
  leads
  # the emulator's name server by IPv6 is nobody here
  root "ip6tables -w -I OUTPUT ! -o tun+ -p udp --dport 53 -j REJECT; ip6tables -w -I OUTPUT ! -o tun+ -p tcp --dport 853 -j REJECT"
}
settle() {
  most=600 until_ok "the emulator booting" booted
  most=120 until_ok "the package manager" "$adb" shell pm path android
  rules
  most=60 until_ok "a network" online
}
online() { fresh; [[ $(phone "ping -c1 -W3 $name" | head -1) == PING* ]]; }

root "settings put global private_dns_mode off; settings put global captive_portal_mode 0; settings put global captive_portal_use_https 0"
root "settings put global captive_portal_http_url http://check.site.test/generate_204; settings put global captive_portal_fallback_url http://check.site.test/generate_204"
settle
install "$apk"
allowed() { phone "appops set $own ACTIVATE_VPN allow" >&2; }
allowed
# an older Android is on the carrier's network first, and joins the Wi-Fi later
has_wifi() { phone "svc wifi enable" > /dev/null; [[ $(tell Net servers) == *wlan0=* ]]; }
most=120 until_ok "the Wi-Fi" has_wifi || { phone "ip -o addr; dumpsys wifi | grep -m5 -iE 'mNetworkInfo|SSID'" >&2; exit 1; }
own_dns=$(tell Net servers)
for to in $own_dns; do
  [[ $to != wlan0=*:* && $to == wlan0=* ]] || continue
  own_servers+=("udp -o wlan0 -d ${to#*=} --dport 53 :5353" "tcp -o wlan0 -d ${to#*=} --dport 853 :8853")
done
[ "${#own_servers[@]}" -gt 0 ] || { say "it could not be asked: the Wi-Fi has no name server: $own_dns"; exit 1; }
rules
say "name servers: $own_dns; the phone's networks: $(phone 'ip -o -4 addr' | awk '{ print $2, $4 }' | tr '\n' ' ')"

# the phone's Wi-Fi away, and back: a command may be lost, so it is looked at
# and told again. Nothing after this says anything without it
wifi_off() {
  local t
  for t in $(seq 30); do
    phone "svc wifi disable" > /dev/null; sleep 1
    [[ $(phone 'ip -o -4 addr show wlan0') != *inet* ]] && return
  done
  say "it could not be asked: the Wi-Fi does not go away"; exit 1
}
wifi_on() {
  local t
  for t in $(seq 45); do
    if (( t % 15 == 1 )); then phone "svc wifi enable; cmd wifi set-wifi-enabled enabled" >&2; fi
    if (( t % 15 == 8 )); then root "cmd wifi start-scan; cmd wifi connect-network AndroidWifi open" >&2; fi
    if [[ $(phone 'ip -o -4 addr show wlan0') == *inet* ]]; then
      say "the Wi-Fi is there again after ${t} looks"
      sleep 8
      return
    fi
    sleep 2
  done
  root "cmd wifi status; cmd wifi list-networks; cmd wifi list-scan-results" >&2
  root "dumpsys wifi" | grep -iE "disabled reason|WifiConnectivityManager|autojoin|NetworkSelectionStatus" | tail -n 40 >&2
  say "it could not be asked: the Wi-Fi does not come back"; exit 1
}

hotel() {
  touch "$at/portal"
  root "settings put global captive_portal_mode 1"
  phone "svc data disable" > /dev/null; wifi_off; sleep 3
  wifi_on; sleep 12
  answer "$1: Android finds the page" "$(phone "dumpsys connectivity" | grep -c 'CAPTIVE_PORTAL') times named, asked: $(count '^direct http check')"
  local spot='' at_all='' shade t
  # the first press may only unfold the system's notices
  for t in 1 2 3; do
    # the system's other notices away: it folds two of its own into one
    phone "cmd notification list" | grep '|android|' | grep -v ConnectivityNotification | while read -r other; do
      $adb shell "cmd notification snooze --for 3600000 '$other'" > /dev/null 2>&1 < /dev/null || true
    done || true
    phone "cmd statusbar expand-notifications" > /dev/null; sleep 3
    shade=$($adb exec-out uiautomator dump /dev/tty 2>/dev/null | tr '>' '\n') || true
    say "notices: $(grep -oE ' text="[^"]+"' <<< "$shade" | tr -d '\n' | cut -c1-600)"
    spot=$(grep -iE 'text="sign in to (wi-?fi |the )?network' <<< "$shade" | head -1 |
      sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | awk '{ print int(($1 + $3) / 2), int(($2 + $4) / 2) }') || true
    if [ -z "$spot" ]; then sleep 5; continue; fi
    at_all=yes
    # shellcheck disable=SC2086
    $adb shell input tap $spot
    sleep 15
    say "pressed at $spot; in front: $(phone "dumpsys activity activities" | grep -m1 -E 'mResumedActivity|topResumedActivity')"
    phone "logcat -d -t 400 -v time" | grep -iE 'captive|ActivityTaskManager: START|ActivityTaskManager.*START' | tail -n 8 | cut -c1-300 >&2 || true
    [ "$(count '^direct http hotel')" = 0 ] || break
  done
  answer "$1: its notice, and the page seen" "${at_all:+a notice}, $(count '^direct http hotel') times"
  say "in front: $(phone "dumpsys activity activities" | grep -m1 -E 'mResumedActivity|topResumedActivity'); asked for: $(grep '^direct http' "$at/heard" | sort | uniq -c | tr -s ' \n' ' ')"
  phone "input keyevent KEYCODE_HOME; cmd statusbar collapse" > /dev/null
  rm "$at/portal"
  sed -i 's/^direct http/before http/' "$at/heard"
  wifi_off; sleep 2; phone "svc data enable" > /dev/null; wifi_on
  root "settings put global captive_portal_mode 0"
}

# without a VPN all of it must work, or nothing below says anything
is() { local r; r=$(tell "$1" "$2" "$3"); say "$1 $2 $3: ${r:-nothing}"; [ "$r" = "$4" ]; }
reached() { is Net udp '81.2.69.142:7482:!hello' "the box" && is App udp 93.184.215.14:9009:app direct && is App name n0.site.test 93.184.215.14; }
most=90 until_ok "the made-up world" reached || {
  say "it could not be asked: without a VPN the made-up world is not reached"
  reached || true
  root "iptables -t nat -L trial -n -v" >&2
  tail -n 30 "$at/heard" >&2; cat "$at/log" >&2
  exit 1
}
names "names without a VPN"
# more than a packet of the network's holds
long() { nth=$((nth + 1)); answer "$1" "$(tell App name "long$nth.site.test")"; }
long "a long answer without a VPN"
# what a sign-in page is like with no VPN at all
[ "${6:-}" = names ] || hotel "no VPN"

say "1. names while the own network is on"
make "names=ours"
up || { say "it could not be asked: no VPN"; $adb logcat -d -s trial:* >&2; exit 1; }
answer "our name server is asked and answers its own" "$(phone "ping -c1 -W1 desk.internal" | head -1)"
names "names, our server refusing the others (as built)"
make "names=pass bound=1"
names "names, our server passing the others on"
passes "the own network alone" direct
make "names=pass"
passes "the own network alone, the service not bound" direct
make "names=pass bound=1"
long "a long answer passed on"
answer "and our own still" "$(phone "ping -c1 -W1 desk.internal" | head -1); asked elsewhere: $(count 'name .*internal')"

# a hotspot: Android counts what goes over it, as over the carrier's network,
# which is there beside it
beside() { tell Net servers | tr ' ' '\n' | grep -qvE '^($|wlan|tun)'; }
root "settings put global mobile_data_always_on 1"
phone "cmd connectivity airplane-mode disable; svc data enable" >&2
# the emulator's own carrier, told that the phone is at home on it
for t in "gsm voice home" "gsm data home" "gsm status"; do
  # shellcheck disable=SC2086
  timeout 20 "$adb" emu $t >&2 < /dev/null || true
done
if most=90 until_ok "the carrier's network beside the Wi-Fi" beside; then
  phone "cmd netpolicy set metered-network AndroidWifi true; cmd netpolicy set metered-network \\\"AndroidWifi\\\" true" >&2
  # a newer Android leaves the Wi-Fi at that, and joins it again as told
  wifi_off; wifi_on
  say "both: $(tell Net servers)"
  phone "dumpsys connectivity" | grep -E 'NetworkAgentInfo' | grep -oE 'ni\{[A-Z]+|Transports: [A-Z]+|Capabilities: [A-Z_&]+' >&2
  # the first told of a network is the carrier's, where the Wi-Fi came later
  wifi_off; sleep 5
  passes "the Wi-Fi away" carrier
  wifi_on
  passes "a metered Wi-Fi beside the carrier's network" direct
else
  wrong=$((wrong + 1)); say "it could not be asked: this emulator has no carrier's network"
  phone "ip -o link; dumpsys ethernet | head -40; pm list features | grep -E 'ethernet|usb.host|telephony'; ls /vendor/lib64 /vendor/bin | grep -iE 'ril|modem'; logcat -d -b radio -v brief | tail -40" | cut -c1-200 >&2
  grep -iE 'modem|sim|radio' emulator.log | head -20 >&2 || true
  phone "ip -o addr; getprop | grep -E 'gsm|telephony|radio' | head -30; settings get global mobile_data; dumpsys telephony.registry | grep -m8 -iE 'mDataConnectionState|mServiceState'" | cut -c1-300 >&2
fi
root "settings put global mobile_data_always_on 0"
wifi_on

# "Private DNS": the Wi-Fi's own server can do it, as Android finds out itself
root "settings put global private_dns_mode opportunistic"
is_sealed() { fresh; tell Net passes "$name" > /dev/null; grep -q "^sealed name $name$" "$at/heard"; }
if most=60 until_ok "names asked encrypted" is_sealed; then
  passes "Private DNS, automatic" sealed
  fresh; tell Net open "$name" > /dev/null; sleep 1
  must "one asked in the open is noticed" "$(grep -c "^direct name $name$" "$at/heard")" 1
else
  wrong=$((wrong + 1)); say "WRONG: names go unencrypted where the phone asks encrypted: $(grep -c gstatic "$at/heard") times tried"
fi
# a provider the person named, which is not there: then no name, and not in the open
root "settings put global private_dns_specifier dot.provider.test; settings put global private_dns_mode hostname"
sleep 8
fresh; provided=$(tell Net passes "$name")
must "Private DNS, a provider that is not there" "${provided:-not found, came back 0}" "not found, came back 0"
must "that name asked in the open" "$(count " name $name")" 0
root "settings put global private_dns_mode off; settings delete global private_dns_specifier"
sleep 5
if [ "${6:-}" = names ]; then
  over
  exit
fi

make "names=none"
names "names, no server of ours given"

say "2. the service's connections beside its own VPN"
make "names=pass all=1"
ways "everything through home, the service not bound"
answer "the service's own packets that came back in" "$(tell Net state)"
make "names=pass all=1 bound=1"
ways "everything through home, the service bound to the phone's network"
answer "the same" "$(tell Net state)"

say "3. everything through home"
answer "a ping by IPv4" "$(pings 93.184.215.14)"
answer "a ping by IPv6" "$(phone "ping6 -c2 -W3 2606:2800::14" | tr '\n' ' '); at home $(count "^home ping 2606")"
names "names through home"
fresh; must "everything through home, a question for the phone's network" "$(tell Net passes "$name")" "found, came back 0"
root "timeout 40 tcpdump -i any -nn -q -l not port 5555 > /data/local/tmp/seen 2>&1 &"
$adb shell am start -a android.intent.action.VIEW -d http://n0.site.test/ > /dev/null 2>&1 || true
ways "recorded"
sleep 35
answer "what left the phone meanwhile, by interface and place" "$(root "cat /data/local/tmp/seen" | grep -vE ' (lo|tun[0-9]) ' | sed -nE 's/^[^ ]+ +([a-z0-9]+) +(In|Out) .* > ([^ ]+): .*/\1 \2 \3/p' | grep Out | sort | uniq -c | sort -rn | head -12 | tr -s ' \n' ' ')"
root "head -3 /data/local/tmp/seen" >&2

say "4. another network"
# the emulator has no other than its Wi-Fi: away, and there again as a new one
wifi_off
sleep 8
ways "Wi-Fi off"
wifi_on
ways "Wi-Fi back"
names "Wi-Fi back: names"
make "names=pass bound=1"
names "Wi-Fi back, the own network alone: names"
wifi_off
sleep 3
names "no network at all, the own network alone: names"
wifi_on
names "Wi-Fi back once more, the own network alone: names"
passes "another network" direct
make "names=pass all=1 bound=1"

say "5. one interface in the place of another"
gapless() {
  tell App stream "93.184.215.14:9009:$2:20" > /dev/null & streams=$!
  sleep 2
  remade
  wait $streams || true
  answer "$1: five new interfaces" "through home $(count "^home udp .* $2-"), beside it $(count "^direct udp $2-")"
}
remade() { for i in 1 2 3 4 5; do make "names=pass all=1 bound=1 n=$i"; done; }
gapless "not blocking" gapless

say "6. the box is off"
touch "$at/off"
answer "a ping, and beside it" "$(pings 93.184.215.14), $(during off true)"
rm "$at/off"
answer "the box is back" "$(pings 93.184.215.14)"

# shellcheck disable=SC2016 # the phone's shell reads it
kills() { root 'kill -9 $(pidof org.commonty.vpntrial:network)'; }
back() {
  local t
  for t in $(seq 60); do if up && [ "$(pings 93.184.215.14)" = yes ]; then echo "after ${t}s or more"; return; fi; sleep 1; done
  echo "not within 60 tries"
  say "what the system says of it:"
  phone "logcat -d -v time -s trial:* ActivityManager:* AndroidRuntime:* ActivityTaskManager:*" | grep -E "trial|FATAL|Exception" | tail -n 40 >&2
  phone "ip -o -4 addr; pidof $own:network; dumpsys activity services $own | head -40" >&2
}
updated() { install "$apk"; }
say "7. the service killed, and the app updated"
answer "killed" "$(during killed kills)"
answer "back by itself" "$(back)"
answer "updated" "$(during updated updated)"
answer "back by itself" "$(back)"

say "8. Always-on VPN with Block connections without VPN"
phone "dpm set-device-owner $own/.Admin" | head -3 >&2
answer "set" "$(tell App always block)"
sleep 5
answer "the service sees it" "$(tell Net state)"
ways "blocking, everything through home"
answer "killed" "$(during blockkilled kills)"
answer "back by itself" "$(back)"
answer "updated" "$(during blockupdated updated)"
answer "back by itself" "$(back)"
gapless "blocking" blockgap
make "names=pass bound=1"
ways "blocking, the own networks alone"
names "blocking, the own networks alone: names"
fresh; must "blocking: passed on" "$(tell Net passes "$name")" "found, came back 0"

answer "set back" "$(tell App always off)"
allowed
say "9. the phone restarted"
restarts() {
  $adb reboot
  sleep 10
  most=600 until_ok "the emulator booting" booted
  sleep 30
  answer "$1: the VPN is there 30s after the start, nothing opened" "$(up && echo yes || echo no)"
  settle || true
  # what it sent before the rules of this test were there again is remembered
  # by the phone as going elsewhere: a new network, and new sockets
  wifi_off; sleep 2; wifi_on
  answer "$1: through home" "$(back)"
}
make "names=pass all=1 bound=1"
restarts "not blocking"
answer "set" "$(tell App always block)"
restarts "blocking"
say "10. a Wi-Fi with a sign-in page"
make "names=pass all=1 bound=1"
hotel "blocking"
answer "set back" "$(tell App always off)"
allowed
make "names=pass all=1 bound=1"
hotel "not blocking"

grep '^wrong' "$at/heard" | sort | uniq -c >&2 || true
over
