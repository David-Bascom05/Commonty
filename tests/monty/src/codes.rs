//! Opaque codes, shuffled for every message (monty.md, What it reads; Threats,
//! 2), and the validation of a model's output against them (The decision;
//! Threats, 3). The model writes codes; Rust turns them back into ids and
//! checks every argument again, so bad output is harmless.

use crate::decision::{Decision, DoTarget, GoTarget};
use crate::registry::{Item, ParamType, Registry};
use serde_json::Value;

/// splitmix64: a small deterministic generator; the shuffle must give the same
/// table for the same (case, seed) on every machine
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

pub fn hash_str(s: &str) -> u64 {
    // FNV-1a
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[derive(Clone, Debug)]
pub struct CodeTable {
    /// (code, id), in the order they are shown to the model
    pub places: Vec<(String, String)>,
    pub actions: Vec<(String, String)>,
    pub routines: Vec<(String, String)>,
    pub items: Vec<(String, Item)>,
    pub services: Vec<String>,
    pub routine_paused: bool,
}

impl CodeTable {
    pub fn build(reg: &Registry, shortlist: &[Item], seed: u64, key: &str, routine_paused: bool) -> CodeTable {
        Self::build_keyed(reg, shortlist, seed, key, key, routine_paused)
    }

    /// The places, actions and routines are shuffled by `list_key` and the
    /// items by `item_key`. With one key per message (`build`) every list moves
    /// for every message (monty.md, Threats 2). With a `list_key` that is the
    /// same for a registry the lists, which are the cached prefix (What it
    /// reads, parts 1 to 3), stay the same text from message to message, so
    /// the engine's prompt cache hits; the items still move per message.
    pub fn build_keyed(reg: &Registry, shortlist: &[Item], seed: u64, list_key: &str, item_key: &str, routine_paused: bool) -> CodeTable {
        let mut rng = Rng(seed ^ hash_str(list_key));
        let mut ids: Vec<&String> = reg.places.iter().map(|p| &p.id).collect();
        rng.shuffle(&mut ids);
        let places = ids.iter().enumerate().map(|(n, id)| (format!("p{}", n + 1), (*id).clone())).collect();
        let mut ids: Vec<&String> = reg.actions.iter().map(|p| &p.id).collect();
        rng.shuffle(&mut ids);
        let actions = ids.iter().enumerate().map(|(n, id)| (format!("a{}", n + 1), (*id).clone())).collect();
        let mut ids: Vec<&String> = reg.routines.iter().map(|p| &p.id).collect();
        rng.shuffle(&mut ids);
        let routines = ids.iter().enumerate().map(|(n, id)| (format!("r{}", n + 1), (*id).clone())).collect();
        let mut rng = Rng(seed ^ hash_str(item_key));
        let mut its: Vec<&Item> = shortlist.iter().collect();
        rng.shuffle(&mut its);
        let items = its.iter().enumerate().map(|(n, i)| (format!("i{}", n + 1), (*i).clone())).collect();
        let mut services: Vec<String> = reg
            .places
            .iter()
            .map(|p| p.id.split('.').next().unwrap_or("").to_string())
            .filter(|s| !matches!(s.as_str(), "account" | "manage" | "devices" | "passwords"))
            .collect();
        services.sort();
        services.dedup();
        CodeTable { places, actions, routines, items, services, routine_paused }
    }

    fn lookup<'a>(list: &'a [(String, String)], code: &str) -> Option<&'a String> {
        list.iter().find(|(c, _)| c == code).map(|(_, id)| id)
    }
    pub fn place(&self, code: &str) -> Option<&String> {
        Self::lookup(&self.places, code)
    }
    pub fn action(&self, code: &str) -> Option<&String> {
        Self::lookup(&self.actions, code)
    }
    pub fn routine(&self, code: &str) -> Option<&String> {
        Self::lookup(&self.routines, code)
    }
    pub fn item(&self, code: &str) -> Option<&Item> {
        self.items.iter().find(|(c, _)| c == code).map(|(_, i)| i)
    }
    pub fn code_of_place(&self, id: &str) -> Option<&str> {
        self.places.iter().find(|(_, i)| i == id).map(|(c, _)| c.as_str())
    }
    pub fn code_of_action(&self, id: &str) -> Option<&str> {
        self.actions.iter().find(|(_, i)| i == id).map(|(c, _)| c.as_str())
    }
    pub fn code_of_routine(&self, id: &str) -> Option<&str> {
        self.routines.iter().find(|(_, i)| i == id).map(|(c, _)| c.as_str())
    }
    pub fn code_of_item(&self, id: &str) -> Option<&str> {
        self.items.iter().find(|(_, i)| i.id == id).map(|(c, _)| c.as_str())
    }

    /// Output text (codes) to a decision (ids), validated again against the
    /// registry: the only way a model's output becomes a decision.
    pub fn resolve(&self, reg: &Registry, text: &str) -> Result<Decision, String> {
        let v: Value = serde_json::from_str(text.trim()).map_err(|e| format!("not JSON: {e}"))?;
        let o = v.as_object().ok_or("not an object")?;
        let k = o.get("k").and_then(Value::as_str).ok_or("no k")?;
        let only = |allowed: &[&str]| -> Result<(), String> {
            for key in o.keys() {
                if !allowed.contains(&key.as_str()) {
                    return Err(format!("extra key {key}"));
                }
            }
            Ok(())
        };
        let item_code = |v: &Value| -> Result<String, String> {
            let c = v.as_str().ok_or("item is not a string")?;
            Ok(self.item(c).ok_or_else(|| format!("item {c} not shown"))?.id.clone())
        };
        let go_target = |v: &Value, allow_alt: bool| -> Result<(GoTarget, Option<GoTarget>), String> {
            let o = v.as_object().ok_or("target is not an object")?;
            for key in o.keys() {
                if !(matches!(key.as_str(), "k" | "p" | "i") || (allow_alt && key == "alt")) {
                    return Err(format!("extra key {key}"));
                }
            }
            let pc = o.get("p").and_then(Value::as_str).ok_or("no p")?;
            let p = self.place(pc).ok_or_else(|| format!("place {pc} not offered"))?.clone();
            let i = match o.get("i") {
                Some(x) => Some(item_code(x)?),
                None => None,
            };
            let alt = match o.get("alt") {
                Some(a) if allow_alt => Some(self.go_alt(a, &item_code)?),
                Some(_) => return Err("nested alt".into()),
                None => None,
            };
            Ok((GoTarget { p, i }, alt))
        };
        match k {
            "say" => {
                only(&["k", "t"])?;
                let t = o.get("t").and_then(Value::as_str).ok_or("say without t")?;
                if t.chars().count() > 600 {
                    return Err("say over 600 characters".into());
                }
                Ok(Decision::Say { t: Some(t.to_string()) })
            }
            "go" => {
                let (t, alt) = go_target(&v, true)?;
                Ok(Decision::Go { p: t.p, i: t.i, alt })
            }
            "run" => {
                only(&["k", "r", "a"])?;
                let rc = o.get("r").and_then(Value::as_str).ok_or("no r")?;
                let r = self.routine(rc).ok_or_else(|| format!("routine {rc} not offered"))?.clone();
                let a = match o.get("a") {
                    Some(a) if a.is_object() => Some(a.clone()),
                    Some(_) => return Err("routine args are not an object".into()),
                    None => None,
                };
                Ok(Decision::Run { r, a })
            }
            "do" => {
                only(&["k", "a", "x", "alt"])?;
                let (t, _) = self.do_target(reg, &v, &item_code, true)?;
                let alt = match o.get("alt") {
                    Some(a) => Some(self.do_target(reg, a, &item_code, false)?.0),
                    None => None,
                };
                Ok(Decision::Do { a: t.a, x: t.x, alt })
            }
            "hand" => {
                only(&["k", "n", "z", "tools"])?;
                let n = o.get("n").and_then(Value::as_str).ok_or("hand without n")?;
                if n.chars().count() > 400 {
                    return Err("hand task over 400 characters".into());
                }
                let z = o.get("z").and_then(Value::as_str).ok_or("hand without z")?;
                if z != "mid" && z != "big" {
                    return Err(format!("size {z}"));
                }
                let mut tools = Vec::new();
                for t in o.get("tools").and_then(Value::as_array).ok_or("hand without tools")? {
                    let t = t.as_str().ok_or("tool is not a string")?;
                    if !self.services.iter().any(|s| s == t) {
                        return Err(format!("tool {t} is not a service that is on"));
                    }
                    tools.push(t.to_string());
                }
                Ok(Decision::Hand { n: Some(n.to_string()), z: Some(z.to_string()), tools })
            }
            "ctl" => {
                only(&["k", "c"])?;
                if !self.routine_paused {
                    return Err("ctl with no paused routine".into());
                }
                let c = o.get("c").and_then(Value::as_str).ok_or("no c")?;
                if !["continue", "stop", "skip", "back"].contains(&c) {
                    return Err(format!("ctl {c}"));
                }
                Ok(Decision::Ctl { c: c.to_string() })
            }
            other => Err(format!("unknown kind {other}")),
        }
    }

    fn go_alt(&self, v: &Value, item_code: &dyn Fn(&Value) -> Result<String, String>) -> Result<GoTarget, String> {
        let o = v.as_object().ok_or("alt is not an object")?;
        for key in o.keys() {
            if key != "p" && key != "i" {
                return Err(format!("extra key {key} in alt"));
            }
        }
        let pc = o.get("p").and_then(Value::as_str).ok_or("no p in alt")?;
        let p = self.place(pc).ok_or_else(|| format!("place {pc} not offered"))?.clone();
        let i = match o.get("i") {
            Some(x) => Some(item_code(x)?),
            None => None,
        };
        Ok(GoTarget { p, i })
    }

    fn do_target(
        &self,
        reg: &Registry,
        v: &Value,
        item_code: &dyn Fn(&Value) -> Result<String, String>,
        allow_alt: bool,
    ) -> Result<(DoTarget, ()), String> {
        let o = v.as_object().ok_or("target is not an object")?;
        for key in o.keys() {
            if !(matches!(key.as_str(), "k" | "a" | "x") || (allow_alt && key == "alt")) {
                return Err(format!("extra key {key}"));
            }
        }
        let ac = o.get("a").and_then(Value::as_str).ok_or("no a")?;
        let id = self.action(ac).ok_or_else(|| format!("action {ac} not offered"))?;
        let action = reg.action(id).ok_or("action not in the registry")?;
        let xs = o.get("x").and_then(Value::as_array).ok_or("no x")?;
        if xs.len() != action.params.len() {
            return Err(format!("{id} takes {} arguments, got {}", action.params.len(), xs.len()));
        }
        let mut x = Vec::new();
        for (param, val) in action.params.iter().zip(xs) {
            x.push(match &param.ty {
                ParamType::Item { kind } => {
                    let c = val.as_str().ok_or("item argument is not a string")?;
                    let item = self.item(c).ok_or_else(|| format!("item {c} not shown"))?;
                    if &item.kind != kind {
                        return Err(format!("{c} is a {}, wanted a {kind}", item.kind));
                    }
                    Value::String(item.id.clone())
                }
                ParamType::Text { max } => {
                    let s = val.as_str().ok_or("text argument is not a string")?;
                    if s.chars().count() > *max || s.contains('\0') {
                        return Err("text argument too long".into());
                    }
                    Value::String(s.to_string())
                }
                ParamType::Int { lo, hi } => {
                    let n = val.as_i64().ok_or("int argument is not an integer")?;
                    if n < *lo || n > *hi {
                        return Err("int argument out of range".into());
                    }
                    val.clone()
                }
                ParamType::Bool => {
                    val.as_bool().ok_or("bool argument is not a bool")?;
                    val.clone()
                }
                ParamType::Enum { values } => {
                    let s = val.as_str().ok_or("enum argument is not a string")?;
                    if !values.iter().any(|v| v == s) {
                        return Err(format!("{s} is not one of the choices"));
                    }
                    val.clone()
                }
            });
        }
        let _ = item_code;
        Ok((DoTarget { a: id.clone(), x }, ()))
    }

    /// An expectation (ids) written as the model would write it (codes), with
    /// the keys in the grammar's fixed order and no spaces: the oracle's output,
    /// and the target a tuned model is trained to write.
    pub fn encode(&self, d: &Decision) -> Result<String, String> {
        fn j(v: &Value) -> String {
            v.to_string()
        }
        let item = |id: &str| -> Result<String, String> {
            Ok(j(&Value::String(self.code_of_item(id).ok_or_else(|| format!("item {id} is not in the shortlist"))?.into())))
        };
        let place = |id: &str| -> Result<String, String> {
            Ok(j(&Value::String(self.code_of_place(id).ok_or("place not offered")?.into())))
        };
        // an argument that names a shown item is written as its code
        let args = |x: &[Value]| -> String {
            let v: Vec<String> = x
                .iter()
                .map(|v| match v.as_str().and_then(|s| self.code_of_item(s)) {
                    Some(c) => j(&Value::String(c.into())),
                    None => j(v),
                })
                .collect();
            format!("[{}]", v.join(","))
        };
        let act = |a: &str| -> Result<String, String> {
            Ok(j(&Value::String(self.code_of_action(a).ok_or("action not offered")?.into())))
        };
        Ok(match d {
            Decision::Say { t } => format!("{{\"k\":\"say\",\"t\":{}}}", j(&Value::String(t.clone().unwrap_or_default()))),
            Decision::Go { p, i, alt } => {
                let mut s = format!("{{\"k\":\"go\",\"p\":{}", place(p)?);
                if let Some(i) = i {
                    s.push_str(&format!(",\"i\":{}", item(i)?));
                }
                if let Some(a) = alt {
                    s.push_str(&format!(",\"alt\":{{\"p\":{}", place(&a.p)?));
                    if let Some(i) = &a.i {
                        s.push_str(&format!(",\"i\":{}", item(i)?));
                    }
                    s.push('}');
                }
                s.push('}');
                s
            }
            Decision::Run { r, a } => {
                let rc = self.code_of_routine(r).ok_or("routine not offered")?;
                let mut s = format!("{{\"k\":\"run\",\"r\":{}", j(&Value::String(rc.into())));
                if let Some(a) = a {
                    s.push_str(&format!(",\"a\":{}", j(a)));
                }
                s.push('}');
                s
            }
            Decision::Do { a, x, alt } => {
                let mut s = format!("{{\"k\":\"do\",\"a\":{},\"x\":{}", act(a)?, args(x));
                if let Some(t) = alt {
                    s.push_str(&format!(",\"alt\":{{\"a\":{},\"x\":{}}}", act(&t.a)?, args(&t.x)));
                }
                s.push('}');
                s
            }
            Decision::Hand { n, z, tools } => format!(
                "{{\"k\":\"hand\",\"n\":{},\"z\":{},\"tools\":{}}}",
                j(&Value::String(n.clone().unwrap_or_default())),
                j(&Value::String(z.clone().unwrap_or_else(|| "mid".into()))),
                j(&Value::from(tools.clone()))
            ),
            Decision::Ctl { c } => format!("{{\"k\":\"ctl\",\"c\":{}}}", j(&Value::String(c.clone()))),
        })
    }
}
