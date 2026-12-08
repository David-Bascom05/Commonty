//! Filling an egg's placeholders. The startup line runs in a shell, so a
//! placeholder becomes a reference to the variable (`${NAME}`), never its
//! value: a member's server name is never shell. Config files get values,
//! written by the runner's parsers, never through a shell.
use crate::settings::Env;

/// What the panel's own placeholders mean here.
fn alias(inner: &str) -> Option<&str> {
    Some(match inner {
        "server.build.default.port" | "server.allocations.default.port" => "SERVER_PORT",
        "server.build.default.ip" | "server.allocations.default.ip" => "SERVER_IP",
        "server.build.memory" => "SERVER_MEMORY",
        _ => {
            for prefix in ["server.build.env.", "server.environment.", "env."] {
                if let Some(v) = inner.strip_prefix(prefix) {
                    return Some(v);
                }
            }
            inner
        }
    })
}

fn placeholders(s: &str, mut each: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find("}}") {
            Some(j) => {
                let inner = after[..j].trim();
                match each(inner) {
                    Some(r) => out.push_str(&r),
                    None => out.push_str(&rest[i..i + 2 + j + 2]),
                }
                rest = &after[j + 2..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The startup line for `sh -c`, and the variables it names that the
/// environment does not have (an empty list when all are there).
pub fn startup(line: &str, env: &Env) -> (String, Vec<String>) {
    let mut missing = Vec::new();
    // eggs written on Windows carry CRLF
    let line = line.replace("\r\n", "\n").replace('\r', "");
    let out = placeholders(&line, |inner| {
        let var = alias(inner)?;
        if !crate::catalogue::is_var(var) {
            return None;
        }
        if !env.contains_key(var) {
            missing.push(var.to_string());
        }
        Some(format!("${{{var}}}"))
    });
    (out, missing)
}

/// A config file's value with its placeholders filled in; one it does not
/// know stays as it is.
pub fn value(v: &str, env: &Env) -> String {
    placeholders(v, |inner| {
        let var = alias(inner)?;
        env.get(var).cloned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        [("SERVER_NAME", "a\"; rm -rf / #"), ("SERVER_PORT", "2456"), ("SERVER_MEMORY", "4096")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn startup_names_variables_never_values() {
        let (line, missing) = startup("./s -name \"{{SERVER_NAME}}\" -port {{server.build.default.port}} -x {{NOPE}}\r\n", &env());
        assert_eq!(line, "./s -name \"${SERVER_NAME}\" -port ${SERVER_PORT} -x ${NOPE}\n");
        assert_eq!(missing, ["NOPE"]);
        assert!(!line.contains("rm -rf"));
    }

    #[test]
    fn odd_braces_stay() {
        assert_eq!(startup("a {{ lower.case }} {{x", &env()).0, "a {{ lower.case }} {{x");
        assert_eq!(startup("$( [[ {{SERVER_PORT}} -eq 1 ]] )", &env()).0, "$( [[ ${SERVER_PORT} -eq 1 ]] )");
    }

    #[test]
    fn config_values_are_filled() {
        assert_eq!(value("{{server.build.env.SERVER_NAME}}", &env()), "a\"; rm -rf / #");
        assert_eq!(value("port={{server.environment.SERVER_PORT}} mem={{server.build.memory}}", &env()), "port=2456 mem=4096");
        assert_eq!(value("{{server.build.env.UNKNOWN}}", &env()), "{{server.build.env.UNKNOWN}}");
    }
}
