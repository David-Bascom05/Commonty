//! Functions (7.10): sampled (0), exponential (2) and stitching (3); the PostScript calculator (4) is not read.
//! Bounded: sample tables are limited and a function of functions has a depth limit.
use crate::document::Document;
use crate::object::Object;

const MAX_SAMPLES: usize = 1 << 20;

#[derive(Clone, Debug)]
pub enum Function {
    Sampled { domain: Vec<f64>, range: Vec<f64>, size: Vec<usize>, samples: Vec<f64>, outputs: usize },
    Exponential { domain: [f64; 2], c0: Vec<f64>, c1: Vec<f64>, n: f64 },
    Stitching { domain: [f64; 2], funcs: Vec<Function>, bounds: Vec<f64>, encode: Vec<f64> },
}

fn nums(doc: &Document, o: Option<std::sync::Arc<Object>>) -> Option<Vec<f64>> {
    let a = o?;
    Some(a.as_array()?.iter().take(1 << 16).filter_map(|x| doc.resolve(x).as_f64()).collect())
}

impl Function {
    pub fn load(doc: &Document, o: &Object, depth: usize) -> Option<Function> {
        if depth > 8 {
            return None;
        }
        let o = doc.resolve(o);
        let dict = match &*o {
            Object::Dict(d) => d.clone(),
            Object::Stream(s) => s.dict.clone(),
            _ => return None,
        };
        let domain = nums(doc, doc.dict_get(&dict, "Domain")).unwrap_or_else(|| vec![0.0, 1.0]);
        match doc.dict_get(&dict, "FunctionType")?.as_i64()? {
            2 => {
                let c0 = nums(doc, doc.dict_get(&dict, "C0")).unwrap_or_else(|| vec![0.0]);
                let c1 = nums(doc, doc.dict_get(&dict, "C1")).unwrap_or_else(|| vec![1.0]);
                let n = doc.dict_get(&dict, "N").and_then(|v| v.as_f64()).unwrap_or(1.0);
                (domain.len() >= 2 && c0.len() == c1.len() && !c0.is_empty()).then(|| Function::Exponential { domain: [domain[0], domain[1]], c0, c1, n })
            }
            3 => {
                let fs = doc.dict_get(&dict, "Functions")?;
                let funcs: Vec<Function> = fs.as_array()?.iter().take(256).filter_map(|f| Function::load(doc, f, depth + 1)).collect();
                let bounds = nums(doc, doc.dict_get(&dict, "Bounds")).unwrap_or_default();
                let encode = nums(doc, doc.dict_get(&dict, "Encode")).unwrap_or_default();
                (domain.len() >= 2 && !funcs.is_empty() && bounds.len() + 1 == funcs.len() && encode.len() >= 2 * funcs.len()).then(|| Function::Stitching { domain: [domain[0], domain[1]], funcs, bounds, encode })
            }
            0 => {
                let Object::Stream(_) = &*o else { return None };
                let size: Vec<usize> = nums(doc, doc.dict_get(&dict, "Size"))?.iter().map(|v| (*v as usize).max(1)).collect();
                let range = nums(doc, doc.dict_get(&dict, "Range"))?;
                let bps = doc.dict_get(&dict, "BitsPerSample")?.as_i64()? as usize;
                // one input only: the shadings and tints that matter
                if size.len() != 1 || range.len() < 2 || ![1, 2, 4, 8, 16, 24, 32].contains(&bps) {
                    return None;
                }
                let outputs = range.len() / 2;
                let total = size[0].checked_mul(outputs)?;
                if total > MAX_SAMPLES {
                    return None;
                }
                let data = doc.stream_data(&o, &crate::cancel::Cancel::new()).ok()?;
                let max = ((1u64 << bps) - 1) as f64;
                let samples: Vec<f64> = (0..total).map(|i| {
                    let bit = i * bps;
                    let mut v = 0u64;
                    for k in 0..bps.div_ceil(8).max(1) {
                        v = v << 8 | data.get(bit / 8 + k).copied().unwrap_or(0) as u64;
                    }
                    let v = if bps < 8 { (v >> (8 - bps - bit % 8)) & ((1 << bps) - 1) } else { v };
                    v as f64 / max
                }).collect();
                Some(Function::Sampled { domain, range, size, samples, outputs })
            }
            _ => None,
        }
    }

    pub fn domain(&self) -> [f64; 2] {
        match self {
            Function::Sampled { domain, .. } => [domain[0], *domain.get(1).unwrap_or(&1.0)],
            Function::Exponential { domain, .. } | Function::Stitching { domain, .. } => *domain,
        }
    }

    pub fn outputs(&self) -> usize {
        match self {
            Function::Sampled { outputs, .. } => *outputs,
            Function::Exponential { c0, .. } => c0.len(),
            Function::Stitching { funcs, .. } => funcs[0].outputs(),
        }
    }

    pub fn eval(&self, x: f64) -> Vec<f64> {
        match self {
            Function::Exponential { domain, c0, c1, n } => {
                let x = x.clamp(domain[0], domain[1]);
                let p = if *n == 1.0 { x } else { x.max(0.0).powf(*n) };
                c0.iter().zip(c1).map(|(a, b)| a + p * (b - a)).collect()
            }
            Function::Stitching { domain, funcs, bounds, encode } => {
                let x = x.clamp(domain[0], domain[1]);
                let k = bounds.iter().position(|b| x < *b).unwrap_or(bounds.len());
                let lo = if k == 0 { domain[0] } else { bounds[k - 1] };
                let hi = if k == bounds.len() { domain[1] } else { bounds[k] };
                let (e0, e1) = (encode[2 * k], encode[2 * k + 1]);
                let t = if hi > lo { e0 + (x - lo) / (hi - lo) * (e1 - e0) } else { e0 };
                funcs[k].eval(t)
            }
            Function::Sampled { domain, range, size, samples, outputs } => {
                let (d0, d1) = (domain[0], *domain.get(1).unwrap_or(&1.0));
                let x = x.clamp(d0.min(d1), d0.max(d1));
                let pos = if d1 > d0 { (x - d0) / (d1 - d0) * (size[0] as f64 - 1.0) } else { 0.0 };
                let (i0, f) = (pos.floor() as usize, pos - pos.floor());
                let i1 = (i0 + 1).min(size[0] - 1);
                (0..*outputs).map(|j| {
                    let v = samples[i0 * outputs + j] * (1.0 - f) + samples[i1 * outputs + j] * f;
                    let (r0, r1) = (range[2 * j], range[2 * j + 1]);
                    r0 + v * (r1 - r0)
                }).collect()
            }
        }
    }
}
