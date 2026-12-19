box.start()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
box.succeed("mkdir -p /tmp/owner /tmp/source/.commonty/workflows")
# The job runs on Windows, as the plain runner account: it is not an
# administrator, cannot read the job's raw disks (its request carries the
# keys) and finds no product key in the registry; its artifact comes back.
workflow = """name: windows
on: push
jobs:
  test:
    runs-on: windows
    steps:
      - shell: powershell
        run: |
          if ($env:OS -ne 'Windows_NT') { exit 1 }
          $me = [Security.Principal.WindowsIdentity]::GetCurrent()
          if ($me.Name -notlike '*\\runner') { throw "steps run as $($me.Name)" }
          $admin = (New-Object Security.Principal.WindowsPrincipal $me).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
          if ($admin) { throw 'steps run as an administrator' }
          try { [IO.File]::OpenRead('\\\\.\\PhysicalDrive1').Close(); throw 'a step read a raw disk' } catch [UnauthorizedAccessException] { }
          $spp = Get-ItemProperty 'HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\SoftwareProtectionPlatform'
          if ($spp.BackupProductKeyDefault) { throw 'the product key is in the registry' }
          # the repository's symlink is a plain file here, and runner reads
          # nothing of the guest's own work directory (runas.rs)
          if ((Get-Item link).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'a checked-out symlink is a link' }
          try { [IO.File]::ReadAllText('C:\\ProgramData\\Commonty\\ci\\work\\runner.password'); throw 'runner read its own password' } catch [UnauthorizedAccessException] { }
          # a process left running: ended with the steps' job object
          Start-Process -WindowStyle Hidden powershell -ArgumentList '-NoProfile', '-Command', 'Start-Sleep 600'
          [IO.File]::WriteAllText("$PWD\\artifact.txt", "actual isolated job`n")
      - uses: actions/upload-artifact@0000000000000000000000000000000000000000
        with:
          name: proof
          path: artifact.txt
"""
box.succeed("printf %s " + __import__('shlex').quote(workflow) + " > /tmp/source/.commonty/workflows/check.yml")
box.succeed("ln -s C:/ProgramData/Commonty/ci/work /tmp/source/link")
box.succeed("git -C /tmp/source init -b main && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid add . && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid commit -m fixture")
image_hash = box.succeed("cat " + nix["imageHashFile"]).strip()
box.succeed("COMMONTY_CI_FIXTURE_OS=Windows commonty-ci-fixture prepare /tmp/owner /tmp/source " + image_hash)
# keep the job's disks (the fixture's test keys only) for a look at the guest outside
if nix.get("keepDisks"):
    # the job's disks (the fixture's test keys only) as the result, for a
    # run one level down (tests/ci/windows-one-level.sh); the job is not waited for
    box.wait_until_succeeds("ls /run/commonty-ci-*/request.disk /data/ci-disks/*/output.raw", timeout=300)
    box.succeed("mkdir -p /tmp/disks && cp /run/commonty-ci-*/request.disk /data/ci-disks/*/source.raw /tmp/disks/"
                " && head -c 512 /data/ci-disks/*/output.raw > /tmp/disks/output.head"
                " && stat -c %s /data/ci-disks/*/output.raw > /tmp/disks/output.size && cp -r /tmp/owner /tmp/disks/owner")
    box.copy_from_vm("/tmp/disks", "")
else:
    import time as _t
    for _i in range(40):
        if box.execute("commonty-ci-executor reconcile < /tmp/owner/reconcile.json | jq -e '.state == \"candidate\"'")[0] == 0: break
        print("MEMDBG", _i, box.execute("for d in /sys/fs/cgroup/system.slice/commonty-ci-*.service; do echo $d; cat $d/memory.events $d/memory.current $d/cpu.stat 2>&1 | tr '\\n' ' '; grep -E '^(file|anon|pgmajfault|workingset_refault_file) ' $d/memory.stat | tr '\\n' ' '; done")[1])
        _t.sleep(60)
    box.wait_until_succeeds("commonty-ci-executor reconcile < /tmp/owner/reconcile.json | jq -e '.state == \"candidate\"'", timeout=60)
    box.succeed("commonty-ci-fixture verify /tmp/owner")
    # nothing of the job is left on the host: its disks, its TPM, its keys
    # the attempt unit ends (and its dataset goes) just after its result
    box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)
    box.succeed("test -z \"$(find /run -maxdepth 2 -path '/run/commonty-ci-*/disk.key' -print -quit)\"")
    box.succeed("test -z \"$(find /run -maxdepth 3 -name 'request.disk' -print -quit)\"")
