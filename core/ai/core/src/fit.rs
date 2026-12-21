//! Fitting a model to the hardware (docs/design/ai.md, Fitting a model to
//! the hardware): llmfit's approach in our own code. For each model of the
//! task, best first, each quant from the best down: weights, KV cache at
//! the target context (sliding-window layers capped at their window, every
//! slot counted), compute buffers and a margin. On the GPU whole, or an
//! MoE model with its experts in RAM if that is fast enough, else half the
//! context, then the next quant, then the next model. The first choice is
//! then measured (`Measured`), and a choice that measures too slow is
//! dropped for the next.
use commonty_ai_runtime::list::{Model, ModelFile, ModelList, Task};
use commonty_ai_runtime::backend::LoadSpec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    pub vendor: Vendor,
    pub name: String,
    /// device-local memory in bytes (for unified memory, what the system
    /// lets the GPU take)
    pub memory: u64,
    /// GB/s
    pub bandwidth: f64,
    /// shares the system's RAM (Apple, AMD APUs)
    pub unified: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hardware {
    pub gpus: Vec<Gpu>,
    pub ram: u64,
    pub ram_free: u64,
    pub cores: u32,
    /// GB/s
    pub ram_bandwidth: f64,
}

/// Whose budget: a box gives the model 90% of its GPUs and what its member
/// VMs leave of RAM; a device its own budget (a quarter of RAM on
/// computers, 1.5 GB on phones, dictation.md)
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Box { reserved: u64 },
    Device { budget: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Need {
    pub task: Task,
    /// tokens of context per slot wanted
    pub context: u32,
    pub slots: u32,
    /// tokens a second below which a choice is not worth having
    pub min_speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    Gpu,
    /// dense layers and KV on the GPU, the experts of `cpu_moe` layers in RAM
    GpuExpertsInRam,
    Cpu,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    pub model: String,
    pub quant: String,
    pub sha256: String,
    /// per slot
    pub context: u32,
    pub slots: u32,
    pub place: Place,
    /// layers whose experts are kept in RAM (llama.cpp's `--n-cpu-moe`)
    pub cpu_moe: u32,
    pub gpu_bytes: u64,
    pub host_bytes: u64,
    /// estimated decode speed of one stream, tokens a second
    pub speed: f64,
}

/// What a model takes, in bytes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub weights: u64,
    pub kv: u64,
    pub compute: u64,
    pub margin: u64,
}

impl Memory {
    pub fn total(&self) -> u64 {
        self.weights + self.kv + self.compute + self.margin
    }
}

const GB: f64 = 1e9;
/// what share of the peak bandwidth decoding reaches
const EFFICIENCY: f64 = 0.6;
const BOX_GPU_SHARE: f64 = 0.9;
/// what a box's OS keeps of RAM besides member VMs
const BOX_OS: u64 = 4 << 30;

/// KV cache for `slots` slots of `context` tokens each
pub fn kv_bytes(m: &Model, context: u32, slots: u32) -> u64 {
    let full = u64::from(m.layers - m.sliding_layers) * u64::from(context);
    let sliding = u64::from(m.sliding_layers) * u64::from(context.min(m.window));
    (full + sliding).saturating_mul(m.kv_bytes_per_token).saturating_mul(u64::from(slots.max(1)))
}

pub fn memory(m: &Model, f: &ModelFile, context: u32, slots: u32) -> Memory {
    let weights = f.size + f.projector.as_ref().map_or(0, |p| p.size);
    let kv = kv_bytes(m, context, slots);
    let compute = m.compute_bytes;
    let margin = (weights + kv + compute) / 20 + (256 << 20);
    Memory { weights, kv, compute, margin }
}

fn budgets(hw: &Hardware, role: Role) -> (u64, u64, f64) {
    let gpu: u64 = hw.gpus.iter().map(|g| g.memory).sum();
    let bw = hw.gpus.iter().map(|g| g.bandwidth).fold(0.0, f64::max);
    let unified = hw.gpus.iter().any(|g| g.unified);
    match role {
        Role::Box { reserved } => {
            let host = hw.ram.saturating_sub(reserved).saturating_sub(BOX_OS);
            let g = if unified { host } else { (gpu as f64 * BOX_GPU_SHARE) as u64 };
            (g, host, bw)
        }
        Role::Device { budget } => {
            let host = budget.min(hw.ram_free.max(hw.ram / 4));
            let g = if unified { host } else { ((gpu as f64 * BOX_GPU_SHARE) as u64).min(budget.max(gpu / 2)) };
            (g, host, bw)
        }
    }
}

fn share(bytes: u64, part: u64, whole: u64) -> u64 {
    if whole == 0 {
        return 0;
    }
    ((bytes as u128 * part as u128) / whole as u128) as u64
}

/// Seconds a token takes to decode, from what it reads and how fast
fn speed(read_gpu: u64, gpu_bw: f64, read_host: u64, host_bw: f64) -> f64 {
    let mut t = 0.0;
    if read_gpu > 0 {
        t += read_gpu as f64 / (gpu_bw.max(1.0) * GB * EFFICIENCY);
    }
    if read_host > 0 {
        t += read_host as f64 / (host_bw.max(1.0) * GB * EFFICIENCY);
    }
    if t <= 0.0 {
        return 0.0;
    }
    1.0 / t
}

/// One model file tried at one context: where it goes, if anywhere
pub fn place(hw: &Hardware, role: Role, m: &Model, f: &ModelFile, context: u32, slots: u32, min_speed: f64) -> Option<Fit> {
    let (gpu_budget, host_budget, gpu_bw) = budgets(hw, role);
    let mem = memory(m, f, context, slots);
    let active = share(mem.weights, m.params_active, m.params_total);
    let fit = |place, cpu_moe, gpu_bytes, host_bytes, speed| Fit {
        model: m.id.clone(),
        quant: f.quant.clone(),
        sha256: f.sha256.clone(),
        context,
        slots,
        place,
        cpu_moe,
        gpu_bytes,
        host_bytes,
        speed,
    };
    if !hw.gpus.is_empty() && mem.total() <= gpu_budget {
        let s = speed(active, gpu_bw, 0, hw.ram_bandwidth);
        return (s >= min_speed).then(|| fit(Place::Gpu, 0, mem.total(), 0, s));
    }
    if !hw.gpus.is_empty() && m.is_moe() {
        let experts = share(mem.weights, m.params_experts, m.params_total);
        let dense = mem.weights - experts;
        let fixed = dense + mem.kv + mem.compute + mem.margin;
        if fixed <= gpu_budget {
            // as few layers' experts in RAM as fit: each layer holds an equal share
            let per_layer = experts / u64::from(m.layers).max(1);
            let room = gpu_budget - fixed;
            let on_gpu = (room / per_layer.max(1)).min(u64::from(m.layers)) as u32;
            let cpu_moe = m.layers - on_gpu;
            let in_ram = per_layer * u64::from(cpu_moe);
            if in_ram <= host_budget {
                let dense_params = m.params_total - m.params_experts;
                let active_experts = share(mem.weights, m.params_active.saturating_sub(dense_params), m.params_total);
                let ram_share = share(active_experts, u64::from(cpu_moe), u64::from(m.layers));
                let s = speed(active - ram_share, gpu_bw, ram_share, hw.ram_bandwidth);
                return (s >= min_speed).then(|| fit(Place::GpuExpertsInRam, cpu_moe, fixed + per_layer * u64::from(on_gpu), in_ram, s));
            }
        }
    }
    if hw.gpus.is_empty() || hw.gpus.iter().all(|g| g.unified) {
        if mem.total() <= host_budget {
            let s = speed(0, 0.0, active, hw.ram_bandwidth);
            return (s >= min_speed).then(|| fit(Place::Cpu, 0, 0, mem.total(), s));
        }
    }
    None
}

/// The best model and quant of the task that fits, or none. `skip` are
/// choices measured too slow already (model id, quant)
pub fn fit(hw: &Hardware, role: Role, list: &ModelList, need: &Need, skip: &[(String, String)]) -> Option<Fit> {
    for m in list.for_task(need.task) {
        for f in &m.files {
            if skip.iter().any(|(id, q)| id == &m.id && q == &f.quant) {
                continue;
            }
            let want = need.context.min(m.context_max);
            for context in [want, want / 2] {
                if context < 512 {
                    continue;
                }
                if let Some(fit) = place(hw, role, m, f, context, need.slots, need.min_speed) {
                    return Some(fit);
                }
            }
        }
    }
    None
}

/// A fit's measured speeds (the 30-second benchmark at first load): decode
/// at 1, 4 and the slot count, and prefill, tokens a second
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub sha256: String,
    pub decode_1: f64,
    pub decode_4: f64,
    pub decode_slots: f64,
    pub prefill: f64,
}

impl From<&Fit> for LoadSpec {
    fn from(f: &Fit) -> LoadSpec {
        LoadSpec {
            sha256: f.sha256.clone(),
            context: f.context,
            slots: f.slots,
            gpu_layers: if f.place == Place::Cpu { Some(0) } else { None },
            cpu_moe: if f.place == Place::GpuExpertsInRam { f.cpu_moe } else { 0 },
            threads: None,
        }
    }
}

impl Measured {
    /// Throughput in output tokens an hour at the slot count: a box's
    /// capacity (Allowance, Units)
    pub fn tokens_an_hour(&self) -> f64 {
        self.decode_slots.max(0.0) * 3600.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ai_runtime::list::Cost;

    fn sample_model(id: &str, task: Task, rank: u32) -> Model {
        Model {
            id: id.into(), name: id.into(), task, licence: "Apache-2.0".into(), rank, good: rank >= 50,
            params_total: 4_000_000_000, params_active: 4_000_000_000, params_experts: 0, layers: 36,
            kv_bytes_per_token: 4096, sliding_layers: 0, window: 0, context_max: 32768, compute_bytes: 300 << 20,
            cost: Cost { prompt: 0.1, output: 1.0 }, probe: None,
            files: vec![ModelFile { quant: "Q4_K_M".into(), url: String::new(), sha256: commonty_ai_runtime::sha256_hex(id.as_bytes()), size: 2_500_000_000, projector: None }],
        }
    }

    const G: u64 = 1 << 30;

    fn hw(gpu: u64, ram: u64) -> Hardware {
        Hardware {
            gpus: if gpu > 0 {
                vec![Gpu { vendor: Vendor::Nvidia, name: "test".into(), memory: gpu, bandwidth: 900.0, unified: false }]
            } else {
                vec![]
            },
            ram,
            ram_free: ram,
            cores: 16,
            ram_bandwidth: 60.0,
        }
    }

    fn quants(m: &mut Model, sizes: &[(&str, u64)]) {
        let f = m.files[0].clone();
        m.files = sizes
            .iter()
            .map(|(q, s)| ModelFile { quant: q.to_string(), size: *s, sha256: commonty_ai_runtime::sha256_hex(q.as_bytes()), ..f.clone() })
            .collect();
    }

    fn moe() -> Model {
        let mut m = sample_model("moe", Task::General, 90);
        m.params_total = 35_000_000_000;
        m.params_active = 3_000_000_000;
        m.params_experts = 33_000_000_000;
        m.layers = 48;
        m.kv_bytes_per_token = 8192;
        m.context_max = 262_144;
        quants(&mut m, &[("Q8_0", 37 * G), ("Q4_K_M", 21 * G)]);
        m
    }

    fn need(context: u32, slots: u32) -> Need {
        Need { task: Task::General, context, slots, min_speed: 5.0 }
    }

    #[test]
    fn kv_counts_slots_and_caps_sliding_layers_at_their_window() {
        let mut m = sample_model("m", Task::General, 1);
        m.layers = 10;
        m.kv_bytes_per_token = 100;
        assert_eq!(kv_bytes(&m, 1000, 1), 10 * 1000 * 100);
        assert_eq!(kv_bytes(&m, 1000, 4), 4 * 10 * 1000 * 100);
        m.sliding_layers = 8;
        m.window = 128;
        assert_eq!(kv_bytes(&m, 1000, 1), (2 * 1000 + 8 * 128) * 100);
    }

    #[test]
    fn a_small_dense_model_takes_the_best_quant_that_fits_on_the_gpu() {
        let mut m = sample_model("dense", Task::General, 60);
        quants(&mut m, &[("Q8_0", 9 * G), ("Q4_K_M", 5 * G)]);
        let list = ModelList { counter: 1, created: 0, models: vec![m] };
        let f = fit(&hw(8 * G, 32 * G), Role::Box { reserved: 0 }, &list, &need(8192, 1), &[]).unwrap();
        assert_eq!((f.quant.as_str(), f.place, f.context), ("Q4_K_M", Place::Gpu, 8192));
        let f = fit(&hw(16 * G, 32 * G), Role::Box { reserved: 0 }, &list, &need(8192, 1), &[]).unwrap();
        assert_eq!(f.quant, "Q8_0");
    }

    #[test]
    fn context_is_halved_before_the_quant_drops() {
        let mut m = sample_model("dense", Task::General, 60);
        m.kv_bytes_per_token = 36 * 1024; // 36 layers: ~1.3 MB a token
        quants(&mut m, &[("Q8_0", 4 * G), ("Q4_K_M", 2 * G)]);
        let list = ModelList { counter: 1, created: 0, models: vec![m] };
        // 8192 tokens is ~10 GB of KV: Q8_0 fits only at half context on 12 GB
        let f = fit(&hw(12 * G, 32 * G), Role::Box { reserved: 0 }, &list, &need(8192, 1), &[]).unwrap();
        assert_eq!((f.quant.as_str(), f.context), ("Q8_0", 4096));
    }

    #[test]
    fn an_moe_model_too_big_for_the_gpu_keeps_its_experts_in_ram() {
        let list = ModelList { counter: 1, created: 0, models: vec![moe()] };
        let f = fit(&hw(12 * G, 64 * G), Role::Box { reserved: 0 }, &list, &need(16384, 2), &[]).unwrap();
        assert_eq!(f.place, Place::GpuExpertsInRam);
        assert!(f.cpu_moe > 0 && f.cpu_moe <= 48);
        assert!(f.speed >= 5.0, "{}", f.speed);
        // with 64 GB of GPU it goes whole
        let f = fit(&hw(64 * G, 64 * G), Role::Box { reserved: 0 }, &list, &need(16384, 2), &[]).unwrap();
        assert_eq!((f.place, f.quant.as_str()), (Place::Gpu, "Q8_0"));
    }

    #[test]
    fn member_vms_reservations_shrink_a_boxs_ram() {
        let list = ModelList { counter: 1, created: 0, models: vec![moe()] };
        assert!(fit(&hw(12 * G, 64 * G), Role::Box { reserved: 56 * G }, &list, &need(16384, 2), &[]).is_none());
    }

    #[test]
    fn a_cpu_only_device_runs_the_small_model_and_a_slow_choice_is_skipped() {
        let mut big = sample_model("big", Task::Small, 90);
        quants(&mut big, &[("Q4_K_M", 5 * G)]);
        let mut small = sample_model("small", Task::Small, 50);
        small.params_total = 2_000_000_000;
        small.params_active = 2_000_000_000;
        quants(&mut small, &[("Q4_K_M", G + G / 4)]);
        let list = ModelList { counter: 1, created: 0, models: vec![big, small] };
        let n = Need { task: Task::Small, context: 4096, slots: 1, min_speed: 10.0 };
        // 16 GB RAM, budget 4 GB: the big one does not fit, the small one does
        let f = fit(&hw(0, 16 * G), Role::Device { budget: 4 * G }, &list, &n, &[]).unwrap();
        assert_eq!((f.model.as_str(), f.place), ("small", Place::Cpu));
        // measured too slow: skipped, nothing else fits
        assert!(fit(&hw(0, 16 * G), Role::Device { budget: 4 * G }, &list, &n, &[("small".into(), "Q4_K_M".into())]).is_none());
    }

    #[test]
    fn nothing_fits_says_none() {
        let list = ModelList { counter: 1, created: 0, models: vec![moe()] };
        assert!(fit(&hw(0, 8 * G), Role::Device { budget: 2 * G }, &list, &need(4096, 1), &[]).is_none());
        let _ = Cost { prompt: 0.0, output: 0.0 };
    }
}
