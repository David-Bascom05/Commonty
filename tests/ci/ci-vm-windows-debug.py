# By hand: a debugging script, not a test
box.start()
box.wait_for_unit("multi-user.target")
image = box.succeed("python3 -c \"import json; print([i['path'] for i in json.load(open('/etc/commonty-ci/config.json'))['installed']['images'].values()][0])\"").strip()
w = nix["windows"]
box.succeed("df -h / /tmp /nix/store; mount | grep -E ' / | /nix/store | /tmp '")
box.succeed("mkdir -p /tmp/d/tpm && cd /tmp/d && cp " + image + " base.qcow2 && chmod u+w base.qcow2 && qemu-img create -q -f qcow2 -F qcow2 -b /tmp/d/base.qcow2 over.qcow2 && cp " + w["vars"] + " vars.fd && chmod u+w vars.fd")
box.succeed("systemd-run --unit=dbgtpm " + w["swtpm"] + " socket --tpm2 --tpmstate dir=/tmp/d/tpm --ctrl type=unixio,path=/tmp/d/tpm/sock --flags startup-clear")
box.succeed("sleep 1; systemd-run --unit=dbgvm sh -c '" + nix["qemu"] + " -nodefaults -display none -monitor unix:/tmp/d/mon,server,nowait -device VGA -no-reboot"
            " -machine q35,smm=on,accel=kvm -cpu host,-vmx,-svm,hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-time,hv-synic,hv-stimer,hv-frequencies,hv-tlbflush,hv-ipi -global driver=cfi.pflash01,property=secure,value=on -smp 2 -m 3584"
            " -drive if=pflash,format=raw,unit=0,readonly=on,file=" + w["code"] + " -drive if=pflash,format=raw,unit=1,file=/tmp/d/vars.fd"
            " -chardev socket,id=tpm,path=/tmp/d/tpm/sock -tpmdev emulator,id=tpm0,chardev=tpm -device tpm-crb,tpmdev=tpm0"
            " -device ahci,id=ahci -drive if=none,id=root,file=/tmp/d/over.qcow2,format=qcow2 -device ide-hd,bus=ahci.0,drive=root,bootindex=0"
            " -nic none > /tmp/d/qemu.log 2>&1; echo exit $? >> /tmp/d/qemu.log'")
box.succeed("mkdir -p /tmp/xchg/shots")
for i in range(12):
    box.succeed("sleep 60")
    box.succeed(f"echo 'screendump /tmp/xchg/shots/{i:02d}.ppm' | socat - UNIX-CONNECT:/tmp/d/mon || true")
    print(box.succeed("cat /tmp/d/qemu.log; uptime; coredumpctl info --no-pager 2>/dev/null | grep -E '^ *#[0-9]' | head -20 || true"))
raise Exception("debug run done (screens in xchg)")
