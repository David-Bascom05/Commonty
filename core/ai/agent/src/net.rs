//! The Net tool's request (docs/design/ai.md, Agent): which domain a fetch
//! names, for the rules to judge. Only plain https to a named host is
//! understood; a link with a password in it, an address instead of a name,
//! another scheme or a port the rules cannot see is refused here, so a rule
//! on a domain always means the host that is really reached.
use commonty_ai::rules::Resource;

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotHttps,
    Userinfo,
    Address,
    Port,
    NoHost,
    BadHost,
}

/// The domain a URL reaches, as the rules name it
pub fn domain(url: &str) -> Result<Resource, Refused> {
    let rest = url.strip_prefix("https://").ok_or(Refused::NotHttps)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    if auth.contains('@') || auth.contains('\\') {
        return Err(Refused::Userinfo);
    }
    if auth.contains(':') {
        // a port, or an IPv6 literal: neither is a name the rules can follow
        return Err(if auth.starts_with('[') { Refused::Address } else { Refused::Port });
    }
    if auth.is_empty() {
        return Err(Refused::NoHost);
    }
    let host = auth.to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    let labels_ok = host.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !l.starts_with('-') && !l.ends_with('-'));
    if !labels_ok || host.len() > 253 || !host.contains('.') {
        return Err(Refused::BadHost);
    }
    // all-numeric labels are an address (also in the short forms a resolver accepts)
    if host.rsplit('.').next().is_some_and(|t| t.bytes().all(|b| b.is_ascii_digit())) {
        return Err(Refused::Address);
    }
    Ok(Resource::Domain(host.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_host_is_the_domain() {
        assert_eq!(domain("https://Docs.Rust-lang.org/std?q=1#x"), Ok(Resource::Domain("docs.rust-lang.org".into())));
        assert_eq!(domain("https://example.com./a"), Ok(Resource::Domain("example.com".into())));
    }

    #[test]
    fn other_schemes_and_hidden_hosts_are_refused() {
        assert_eq!(domain("http://example.com"), Err(Refused::NotHttps));
        assert_eq!(domain("file:///etc/passwd"), Err(Refused::NotHttps));
        assert_eq!(domain("https://good.com@evil.com/"), Err(Refused::Userinfo));
        assert_eq!(domain("https://good.com\\@evil.com/"), Err(Refused::Userinfo));
        assert_eq!(domain("https://example.com:8443/"), Err(Refused::Port));
        assert_eq!(domain("https://[::1]/"), Err(Refused::Address));
        assert_eq!(domain("https://127.0.0.1/"), Err(Refused::Address));
        assert_eq!(domain("https://2130706433/"), Err(Refused::BadHost));
        assert_eq!(domain("https://0x7f.1/"), Err(Refused::Address));
        assert_eq!(domain("https://localhost/"), Err(Refused::BadHost));
        assert_eq!(domain("https:///x"), Err(Refused::NoHost));
        assert_eq!(domain("https://exa mple.com/"), Err(Refused::BadHost));
        assert_eq!(domain("https://-a.com/"), Err(Refused::BadHost));
    }
}
