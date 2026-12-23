// Runner images (docs/design/ci.md, Runner images): a job's `runs-on`
// labels name an image. Images are first class: each is a repository with a
// definition (`.commonty/image.yml`), so members edit and make their own;
// the fleet's built-in ones are listed here. A box offers only images its
// installed release carries (capability `ci-image:<hash>`), and some need
// more than a box: Windows needs the box's own licence and a member licensed
// for the same or a higher edition; a real phone is its owner's jobs only.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Os {
    Linux,
    Windows,
    MacOs,
    Android,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub name: String,
    pub os: Os,
    /// the labels it answers to (GitHub's and Commonty's)
    pub labels: Vec<String>,
    /// where its definition lives: a repository (owner/name), or `core/ci/...`
    pub definition: String,
    /// GiB its jobs may write at least, when a job's default is too little.
    /// A job's disk is a thin overlay on the image, whatever its virtual
    /// size: only what the job writes counts against its scratch
    pub scratch_gib: u64,
    /// needs a licence the box itself holds (Windows: its OEM key)
    pub box_licence: bool,
    /// only the owner's own jobs (a real phone)
    pub owner_only: bool,
    pub built: bool,
}

/// The scratch a job on `image` asks for: the default, or what the image's
/// jobs need to write
pub fn scratch_bytes(image: &Image, default: u64) -> u64 {
    default.max(image.scratch_gib << 30)
}

/// The built-in images. `built: false` are defined and placeable once a box
/// carries them.
pub fn builtin() -> Vec<Image> {
    let i = |name: &str, os, labels: &[&str], definition: &str, scratch_gib, box_licence, owner_only, built| Image {
        name: name.into(),
        os,
        labels: labels.iter().map(|s| s.to_string()).collect(),
        definition: definition.into(),
        scratch_gib,
        box_licence,
        owner_only,
        built,
    };
    vec![
        i("nixos", Os::Linux, &["nixos", "nixos-latest", "self-hosted", "linux"], "core/ci/guest.nix", 0, false, false, true),
        i("commonty", Os::Linux, &["commonty", "commonty-latest"], "core/ci/images/commonty.nix", 0, false, false, false),
        i("ubuntu-slim", Os::Linux, &["ubuntu-slim"], "core/ci/images/ubuntu.nix", 0, false, false, false),
        // GitHub's own ubuntu-24.04 build (core/ci/images/ubuntu-full)
        i("ubuntu-full", Os::Linux, &["ubuntu-latest", "ubuntu-24.04", "ubuntu-full"], "core/ci/images/ubuntu-full", 0, false, false, false),
        i("android", Os::Android, &["android", "android-emulator"], "core/ci/images/android.nix", 0, false, false, false),
        i("android-device", Os::Android, &["android-device", "phone"], "", 0, false, true, false),
        // Windows writes more of its own (page file, updates' caches) than a
        // Linux guest; what Commonty's own Windows jobs use is
        // windows-latest (core/ci/images/windows-lean, a 256 GiB disk; GitHub's
        // whole tool set, core/ci/images/windows-full, is a later option)
        i("windows", Os::Windows, &["windows"], "core/ci/images/windows", 32, true, false, false),
        i("windows-lean", Os::Windows, &["windows-latest", "windows-2025", "windows-lean"], "core/ci/images/windows-lean", 32, true, false, false),
        i("macos", Os::MacOs, &["macos-latest", "macos"], "", 0, false, true, false),
    ]
}

/// What a job's machine has: asked for by the job, never more than its box's
/// owner allows
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    pub cpu_millis: u64,
    pub memory_bytes: u64,
    pub scratch_bytes: u64,
}

/// GitHub's labels name no size, so these do: `cpu-8`, `memory-32gb`
fn size_label(label: &str) -> Option<(bool, u64)> {
    let (cpu, number) = match label.strip_prefix("cpu-") {
        Some(n) => (true, n),
        None => (false, label.strip_prefix("memory-")?.strip_suffix("gb")?),
    };
    let n: u64 = number.parse().ok()?;
    (1..=1024).contains(&n).then_some((cpu, n))
}

/// Whether a job runs virtual machines of its own (a VM test): its text, or
/// the workflow's `env`, names KVM. Such a job goes to the owner's own box,
/// which alone gives nested virtualization; one that does not say so there
/// is not found
pub fn needs_kvm(source: &[u8], job: &str) -> bool {
    let Ok(document) = yaml_serde::from_slice::<yaml_serde::Value>(source) else { return false };
    let text = |v: Option<&yaml_serde::Value>| v.and_then(|v| yaml_serde::to_string(v).ok()).is_some_and(|t| t.to_ascii_lowercase().contains("kvm"));
    text(document.get("jobs").and_then(|j| j.get(job))) || text(document.get("env"))
}

/// What a box gives all its jobs together, as it publishes it
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Capacity {
    pub cpu_millis: u64,
    pub memory_bytes: u64,
    pub jobs: u32,
}

/// The jobs a box has of ours now
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    pub jobs: u32,
    pub cpu_millis: u64,
    pub memory_bytes: u64,
    /// one of them holds the box's only Windows slot
    pub windows: bool,
}

impl Load {
    /// Whether one more job fits: always on an idle box (the box's own
    /// per-job limits sized it), one at a time on a box that says no
    /// capacity (an older release), and one Windows guest at once
    pub fn takes(&self, capacity: Option<Capacity>, size: Size, windows: bool) -> bool {
        if windows && self.windows {
            return false;
        }
        match capacity {
            _ if self.jobs == 0 => true,
            None => false,
            Some(c) => {
                self.jobs < c.jobs
                    && self.cpu_millis.saturating_add(size.cpu_millis) <= c.cpu_millis
                    && self.memory_bytes.saturating_add(size.memory_bytes) <= c.memory_bytes
            }
        }
    }

    pub fn add(&mut self, size: Size, windows: bool) {
        self.jobs += 1;
        self.cpu_millis = self.cpu_millis.saturating_add(size.cpu_millis);
        self.memory_bytes = self.memory_bytes.saturating_add(size.memory_bytes);
        self.windows |= windows;
    }
}

/// The size a job asks for: what its labels say, else `standard`; a disk as
/// large as its image needs; each held to `most` (the box's limits)
pub fn size(image: &Image, runs_on: &[String], standard: Size, most: Option<Size>) -> Size {
    let mut size = standard;
    for (cpu, n) in runs_on.iter().filter_map(|l| size_label(l)) {
        if cpu {
            size.cpu_millis = n * 1000;
        } else {
            size.memory_bytes = n << 30;
        }
    }
    size.scratch_bytes = scratch_bytes(image, size.scratch_bytes);
    if let Some(most) = most {
        size.cpu_millis = size.cpu_millis.min(most.cpu_millis);
        size.memory_bytes = size.memory_bytes.min(most.memory_bytes);
        size.scratch_bytes = size.scratch_bytes.min(most.scratch_bytes);
    }
    size
}

/// The image a job's `runs-on` asks for: the first image answering every
/// label (GitHub's rule: all labels must match one runner). `self-hosted`
/// and the architecture labels match any image of that kind.
pub fn pick<'a>(images: &'a [Image], runs_on: &[String]) -> Option<&'a Image> {
    let generic = ["self-hosted", "x64", "X64", "linux", "Linux"];
    let wanted: Vec<&str> = runs_on.iter().map(String::as_str).filter(|l| !generic.contains(l) && size_label(l).is_none()).collect();
    if wanted.is_empty() {
        return images.iter().find(|i| i.name == "nixos");
    }
    images.iter().find(|i| wanted.iter().all(|w| i.labels.iter().any(|l| l == w)))
}

/// GitHub's usual emulator action, by any reference
pub const EMULATOR_ACTION: &str = "reactivecircus/android-emulator-runner@";

/// Whether the job asks for an Android emulator by GitHub's action: it runs on
/// the emulator image, the action replaced (`emulator_steps`)
pub fn uses_emulator(source: &[u8], job: &str) -> bool {
    let Ok(document) = yaml_serde::from_slice::<yaml_serde::Value>(source) else { return false };
    let steps = document.get("jobs").and_then(|j| j.get(job)).and_then(|j| j.get("steps")).and_then(yaml_serde::Value::as_sequence);
    steps.is_some_and(|s| s.iter().any(|s| s.get("uses").and_then(yaml_serde::Value::as_str).is_some_and(|u| u.starts_with(EMULATOR_ACTION))))
}

/// The action's step as the emulator image runs it: the image's own SDK and
/// system image (one API level, whatever `api-level` asks), an emulator booted,
/// each line of `script` run as the action runs them, the emulator stopped
pub fn emulator_steps(document: &mut yaml_serde::Value, job: &str) -> Result<(), String> {
    let Some(steps) = document.get_mut("jobs").and_then(|j| j.get_mut(job)).and_then(|j| j.get_mut("steps")).and_then(yaml_serde::Value::as_sequence_mut) else {
        return Ok(());
    };
    for step in steps {
        if !step.get("uses").and_then(yaml_serde::Value::as_str).is_some_and(|u| u.starts_with(EMULATOR_ACTION)) {
            continue;
        }
        let script = step.get("with").and_then(|w| w.get("script")).and_then(yaml_serde::Value::as_str).ok_or("the emulator step has no script")?.to_string();
        let map = step.as_mapping_mut().ok_or("a step is a mapping")?;
        let key = |k: &str| yaml_serde::Value::String(k.into());
        map.remove(key("uses"));
        map.remove(key("with"));
        let mut env = map.get(key("env")).and_then(yaml_serde::Value::as_mapping).cloned().unwrap_or_default();
        env.insert(key("COMMONTY_EMULATOR_SCRIPT"), yaml_serde::Value::String(script));
        map.insert(key("env"), yaml_serde::Value::Mapping(env));
        map.insert(key("shell"), key("bash"));
        map.insert(key("run"), key(include_str!("emulator.sh")));
    }
    Ok(())
}

/// The images a job may run on, the asked one first. `ubuntu-24.04` and
/// `ubuntu-latest` ask for GitHub's full image, which takes 120 GiB to build
/// and no box declares yet: the slim one, which boxes do carry, stands in,
/// unless the job asks for `ubuntu-full` by name
pub fn candidates<'a>(images: &'a [Image], runs_on: &[String]) -> Vec<&'a Image> {
    let mut out: Vec<&Image> = pick(images, runs_on).into_iter().collect();
    if out.first().is_some_and(|i| i.name == "ubuntu-full") && !runs_on.iter().any(|l| l == "ubuntu-full") {
        let given: Vec<String> = runs_on.iter().filter(|l| *l != "ubuntu-latest" && *l != "ubuntu-24.04").cloned().collect();
        let slim = images.iter().find(|i| i.name == "ubuntu-slim");
        // any other label it names must be one the slim image answers
        out.extend(slim.filter(|s| given.iter().all(|l| s.labels.contains(l) || size_label(l).is_some() || ["self-hosted", "x64", "X64", "linux", "Linux"].contains(&l.as_str()))));
    }
    out
}

/// Whether a job may use `image` on a box: a licensed Windows box offers it
/// to its owner and to members who confirmed a licence of the same or a
/// higher edition; owner-only images only to the owner; one Windows job at
/// a time (`windows_busy`).
pub fn allowed(image: &Image, job_owner_is_box_owner: bool, member_licensed: bool, box_licensed: bool, windows_busy: bool) -> bool {
    if image.owner_only && !job_owner_is_box_owner {
        return false;
    }
    if image.box_licence {
        return box_licensed && !windows_busy && (job_owner_is_box_owner || member_licensed);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_box_takes_jobs_while_they_fit_it() {
        let size = Size { cpu_millis: 4000, memory_bytes: 16 << 30, scratch_bytes: 1 };
        let capacity = Capacity { cpu_millis: 16000, memory_bytes: 40 << 30, jobs: 3 };
        let box_of = Some(capacity);
        let mut load = Load::default();
        // an idle box takes a job whatever its total says
        assert!(load.takes(Some(Capacity { cpu_millis: 1, memory_bytes: 1, jobs: 0 }), size, false));
        load.add(size, false);
        assert!(!load.takes(None, size, false), "a box that says nothing gets one job");
        assert!(load.takes(box_of, size, false));
        load.add(size, false);
        assert!(!load.takes(box_of, size, false), "no memory left");
        let small = Size { memory_bytes: 1 << 30, ..size };
        assert!(load.takes(box_of, small, false));
        load.add(small, true);
        assert!(!load.takes(box_of, small, false), "no more jobs");
        assert!(!load.takes(Some(Capacity { jobs: 9, ..capacity }), small, true), "one Windows guest");
    }

    #[test]
    fn labels_pick_images() {
        let all = builtin();
        assert_eq!(pick(&all, &labels(&["ubuntu-latest"])).unwrap().name, "ubuntu-full");
        assert_eq!(pick(&all, &labels(&["ubuntu-24.04"])).unwrap().name, "ubuntu-full");
        assert_eq!(pick(&all, &labels(&["ubuntu-slim"])).unwrap().name, "ubuntu-slim");
        let full = pick(&all, &labels(&["ubuntu-latest"])).unwrap();
        // a job asks for what it writes, not for the image's disk
        assert_eq!(scratch_bytes(full, 32 << 30), 32 << 30);
        assert_eq!(scratch_bytes(pick(&all, &labels(&["windows-latest"])).unwrap(), 16 << 30), 32 << 30);
        assert_eq!(scratch_bytes(pick(&all, &labels(&["nixos"])).unwrap(), 32 << 30), 32 << 30);
        assert_eq!(pick(&all, &labels(&["self-hosted", "linux"])).unwrap().name, "nixos");
        assert_eq!(pick(&all, &labels(&["windows-latest"])).unwrap().name, "windows-lean");
        assert_eq!(pick(&all, &labels(&["windows-2025"])).unwrap().name, "windows-lean");
        assert_eq!(pick(&all, &labels(&["windows"])).unwrap().name, "windows");
        assert_eq!(pick(&all, &labels(&["commonty"])).unwrap().name, "commonty");
        assert!(pick(&all, &labels(&["no-such"])).is_none());
    }

    #[test]
    fn sizes_come_from_labels_within_the_owners_limits() {
        let all = builtin();
        let asked = labels(&["ubuntu-24.04", "cpu-8", "memory-32gb"]);
        let image = pick(&all, &asked).unwrap();
        let standard = Size { cpu_millis: 4000, memory_bytes: 16 << 30, scratch_bytes: 32 << 30 };
        assert_eq!(size(image, &asked, standard, None), Size { cpu_millis: 8000, memory_bytes: 32 << 30, ..standard });
        let most = Size { cpu_millis: 6000, memory_bytes: 8 << 30, scratch_bytes: 20 << 30 };
        assert_eq!(size(image, &asked, standard, Some(most)), most);
        assert_eq!(size(image, &labels(&["ubuntu-24.04", "cpu-0", "memory-9999gb"]), standard, None), standard);
    }

    #[test]
    fn the_slim_ubuntu_stands_in_for_githubs() {
        let all = builtin();
        let names = |l: &[&str]| candidates(&all, &labels(l)).iter().map(|i| i.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&["ubuntu-24.04"]), ["ubuntu-full", "ubuntu-slim"]);
        assert_eq!(names(&["ubuntu-latest", "cpu-8"]), ["ubuntu-full", "ubuntu-slim"]);
        assert_eq!(names(&["ubuntu-full"]), ["ubuntu-full"]);
        assert_eq!(names(&["windows-latest"]), ["windows-lean"]);
        assert!(names(&["no-such"]).is_empty());
    }

    #[test]
    fn githubs_emulator_action_runs_on_the_emulator_image() {
        let yaml = "jobs: {t: {steps: [{uses: 'reactivecircus/android-emulator-runner@v2', env: {A: '1'}, with: {api-level: 30, script: './gradlew test'}}]}, u: {steps: [{run: x}]}}";
        assert!(uses_emulator(yaml.as_bytes(), "t") && !uses_emulator(yaml.as_bytes(), "u"));
        let mut d: yaml_serde::Value = yaml_serde::from_str(yaml).unwrap();
        emulator_steps(&mut d, "t").unwrap();
        let step = &d["jobs"]["t"]["steps"][0];
        assert!(step.get("uses").is_none() && step.get("with").is_none());
        assert_eq!(step["env"]["A"].as_str(), Some("1"));
        assert_eq!(step["env"]["COMMONTY_EMULATOR_SCRIPT"].as_str(), Some("./gradlew test"));
        assert!(step["run"].as_str().unwrap().contains("sys.boot_completed"));
    }

    #[test]
    fn windows_and_phones() {
        let all = builtin();
        let windows = all.iter().find(|i| i.os == Os::Windows).unwrap();
        assert!(allowed(windows, true, false, true, false));
        assert!(allowed(windows, false, true, true, false));
        assert!(!allowed(windows, false, false, true, false));
        assert!(!allowed(windows, true, false, false, false));
        assert!(!allowed(windows, true, true, true, true));
        let phone = all.iter().find(|i| i.name == "android-device").unwrap();
        assert!(!allowed(phone, false, true, true, false));
        assert!(allowed(phone, true, false, false, false));
    }
}
