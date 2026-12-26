//! What a job's VM is connected to and given (docs/design/ci.md, What a job
//! can reach): each list here is whole, so whatever is added to a VM later has
//! to be written down. What the job then finds is tests/ci/ci-reach.
use commonty_ci_client::{Architecture, Input, Network, Os};
use commonty_ci_executor::{
    cache::Store,
    guest,
    vm::{attach_cache, CloudHypervisor, Image, Installed, WindowsFirmware},
};
use commonty_vmm::Engine;
use serde_json::json;
use std::{collections::BTreeMap, path::PathBuf, process::Command};

fn input(os: &str, network: &str) -> Input {
    serde_json::from_value(json!({
        "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
        "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
        "workflow_digest": "d".repeat(64), "job_name": "test",
        "engine_revision": commonty_ci_client::ENGINE_REV,
        "target": {"os": os, "architecture": "X86_64", "image": "e".repeat(64),
            "entitlements": if os == "Windows" { vec!["77".repeat(32)] } else { vec![] }},
        "requirements": {"cpu_millis": 1000, "memory_bytes": 4294967296u64, "scratch_bytes": 1073741824, "named": []},
        "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
        "network": network, "effect": "Unknown", "event": "push", "branch": "main", "secrets": []
    }))
    .unwrap()
}

fn installed(os: Os, image: PathBuf) -> Installed {
    Installed {
        qemu: "/qemu".into(),
        qemu_img: "/qemu-img".into(),
        images: BTreeMap::from([(
            "e".repeat(64),
            Image { path: image, os, architecture: Architecture::X86_64, firmware: None, virtual_size: 1 << 20, name: None, previous: false, engines: vec![Engine::Qemu, Engine::CloudHypervisor] },
        )]),
        host_os: Os::Linux,
        host_architecture: Architecture::X86_64,
        apple_hardware: false,
        nested_virtualization: true,
        maximum_cpu_millis: 1000,
        maximum_memory_bytes: 4 << 30,
        maximum_scratch_bytes: 1 << 30,
        windows: Some(WindowsFirmware { code: "/code.fd".into(), vars: "/vars.fd".into(), swtpm: "/swtpm".into() }),
        cloud_hypervisor: Some(CloudHypervisor { binary: "/ch".into(), firmware: "/CLOUDHV.fd".into(), passt: "/passt".into() }),
        engines: Default::default(),
    }
}

fn p(name: &str) -> PathBuf {
    PathBuf::from(format!("/run/x/{name}"))
}

fn args(c: &Command) -> Vec<String> {
    c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
}

/// The values of one option, in order
fn all<'a>(args: &'a [String], option: &str) -> Vec<&'a str> {
    args.windows(2).filter(|w| w[0] == option).map(|w| w[1].as_str()).collect()
}

/// Every option an argument list names
fn options(args: &[String]) -> Vec<&str> {
    let mut out: Vec<&str> = args.iter().map(String::as_str).filter(|a| a.starts_with('-')).collect();
    out.sort();
    out.dedup();
    out
}

const IMAGE: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

#[test]
fn a_linux_job_on_qemu_has_its_own_files_its_result_and_one_way_out() {
    let i = installed(Os::Linux, "/image.qcow2".into());
    let launch = |network: &str| {
        let mut c = i.launch(&input("Linux", network), IMAGE, &p("disk"), &p("key"), &p("request"), &p("source"), &p("result")).unwrap();
        attach_cache(&mut c, &p("cache")).unwrap();
        args(&c)
    };
    let a = launch("Outbound");
    assert_eq!(
        options(&a),
        ["-accel", "-chardev", "-device", "-display", "-drive", "-fw_cfg", "-m", "-monitor", "-nic", "-no-reboot", "-no-user-config", "-nodefaults", "-object", "-smp"]
    );
    assert_eq!(
        all(&a, "-drive"),
        ["file=/run/x/disk,format=qcow2,encrypt.key-secret=jobkey,if=virtio", "file=/run/x/source,format=raw,if=virtio,readonly=on", "file=/run/x/cache,format=qcow2,if=none,id=cache"]
    );
    assert_eq!(all(&a, "-fw_cfg"), ["name=opt/commonty/ci-request,file=/run/x/request"]);
    assert_eq!(all(&a, "-chardev"), ["socket,id=ciresult,path=/run/x/result,server=on,wait=off"]);
    assert_eq!(all(&a, "-object"), ["secret,id=jobkey,file=/run/x/key"]);
    assert_eq!(all(&a, "-device"), ["virtio-serial", "virtserialport,chardev=ciresult,name=org.commonty.ci.result", "virtio-blk-pci,drive=cache,serial=commonty-cache"]);
    // nothing forwarded in, no folder shared, no IPv6
    assert_eq!(all(&a, "-nic"), ["user,model=virtio-net-pci,restrict=off,ipv6=off"]);
    assert_eq!(all(&launch("None"), "-nic"), ["none"]);
}

#[test]
fn a_linux_job_on_cloud_hypervisor_has_the_same_and_no_more() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("image.qcow2");
    std::fs::write(&image, "no layers beneath").unwrap();
    let i = installed(Os::Linux, image.clone());
    let launch = |network: &str| i.launch_ch(&input("Linux", network), IMAGE, &p("disk"), &p("request"), &p("source"), &p("vsock"), &p("net"), None).unwrap();
    let out = launch("Outbound");
    let a = args(&out.vm);
    commonty_vmm::ch::check(&a, false, false).unwrap();
    let path = |d: &str| d.split(',').find_map(|o| o.strip_prefix("path=").map(str::to_string)).unwrap();
    // `--disk` takes every disk after it
    let from = a.iter().position(|x| x == "--disk").unwrap() + 1;
    let disks: Vec<&String> = a[from..].iter().take_while(|x| !x.starts_with("--")).collect();
    let more: Vec<&str> = all(&a, "--disk").into_iter().skip(1).collect();
    let disks: Vec<&str> = disks.into_iter().map(String::as_str).chain(more).collect();
    let files: Vec<String> = disks.iter().map(|d| path(d)).collect();
    assert_eq!(files, ["/run/x/disk", "/run/x/source", "/run/x/request"], "{a:?}");
    for d in &disks[1..] {
        assert!(d.contains("readonly=on"), "{d}");
    }
    // the kernel itself lets the VMM read the image beyond these, and nothing else
    assert_eq!(all(&a, "--landlock-rules"), [format!("path={},access=r", image.canonicalize().unwrap().display())]);
    let vsock = all(&a, "--vsock");
    assert!(vsock.len() == 1 && vsock[0].contains("socket=/run/x/vsock"), "{vsock:?}");
    assert_eq!(all(&a, "--net").len(), 1);
    let quiet = launch("None");
    assert!(quiet.passt.is_none() && all(&args(&quiet.vm), "--net").is_empty());
}

#[test]
fn a_windows_job_has_its_own_files_and_one_way_out() {
    let i = installed(Os::Windows, "/image.qcow2".into());
    let c = i
        .launch_windows(&input("Windows", "Outbound"), IMAGE, &p("disk"), &p("key"), &p("request"), &p("source"), &p("output"), &p("vars"), &p("tpm"))
        .unwrap();
    let a = args(&c);
    let files: Vec<&str> = all(&a, "-drive").iter().map(|d| d.split(',').find_map(|o| o.strip_prefix("file=")).unwrap()).collect();
    assert_eq!(files, ["/code.fd", "/run/x/vars", "/run/x/disk", "/run/x/request", "/run/x/source", "/run/x/output"]);
    assert_eq!(all(&a, "-chardev"), ["socket,id=tpm,path=/run/x/tpm"]);
    assert_eq!(all(&a, "-nic"), ["user,model=e1000e,restrict=off,ipv6=off"]);
    assert!(!options(&a).iter().any(|o| ["-fsdev", "-virtfs", "-usb", "-qmp", "-netdev", "-net"].contains(o)));
}

// the job may read all it was handed: that is its own keys and secrets, never
// a key of the box or its owner
#[test]
fn a_job_is_handed_its_own_keys_and_nothing_of_the_box() {
    let protocol: serde_json::Value = serde_json::from_slice(include_bytes!("guest-protocol.json")).unwrap();
    let text = protocol.to_string();
    assert!(text.contains("output_key"), "the recorded request moved: {text}");
    let request = guest::Request {
        signed_input: commonty_ci_client::Signed { payload: vec![1], signature: vec![2] },
        assignment: serde_json::from_value(json!({
            "id": 1, "job": "a".repeat(64), "subject": "b".repeat(64), "attempt": 1, "generation": 1, "box_id": 5, "box_epoch": 2,
            "contract": "c".repeat(64), "release": "d".repeat(64), "manifest": "e".repeat(64), "architecture": "x86_64", "capabilities": [],
            "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
            "grants": [], "effect": "Unknown", "checkpoint": null, "budget_minutes": 1
        }))
        .unwrap(),
        input_digest: "f".repeat(64),
        source_length: 1,
        source_key: [1; 32],
        output_key: [2; 32],
        secrets: BTreeMap::new(),
        image: IMAGE.into(),
    };
    let sent = serde_json::to_value(&request).unwrap();
    let names: Vec<&String> = sent.as_object().unwrap().keys().collect();
    assert_eq!(names, ["assignment", "image", "input_digest", "output_key", "secrets", "signed_input", "source_key", "source_length"]);
}

#[test]
fn a_cache_is_the_owners_own_codes_and_never_anothers_repositorys() {
    let mut i = input("Linux", "Outbound");
    let cache = || Some(serde_json::from_value(json!({"repo": "blog", "write": false})).unwrap());
    i.cache = cache();
    assert!(i.validate().is_err(), "a public job, which may be a stranger's");
    (i.private, i.fork) = (true, true);
    assert!(i.validate().is_err(), "a fork's");
    i.fork = false;
    assert!(i.network == Network::Outbound && i.validate().is_ok());
    let of = |repo: &str| Store::job_key(&Store::key("", repo, "nixos"), "ci.yml", "test");
    assert_ne!(of("blog"), of("shop"));
}
