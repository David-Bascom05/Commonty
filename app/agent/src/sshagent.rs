//! A one-off ssh-agent for `commonty computer ssh` (docs/design/compute.md,
//! Remote computers): it offers ssh the keys that may open the computer and has the app sign
//! each login, so no key ever leaves the app. Only the identity list and
//! sign requests are answered; everything else is a failure.

/// ssh-agent's message numbers (draft-miller-ssh-agent)
pub const FAILURE: u8 = 5;
pub const REQUEST_IDENTITIES: u8 = 11;
pub const IDENTITIES_ANSWER: u8 = 12;
pub const SIGN_REQUEST: u8 = 13;
pub const SIGN_RESPONSE: u8 = 14;
/// the most a message may be: a login is far less
pub const MOST: usize = 16 << 10;

fn put(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_be_bytes());
    out.extend_from_slice(b);
}

fn take<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let s = b.get(4..4 + n)?;
    *b = &b[4 + n..];
    Some(s)
}

/// Signs one login's bytes with one of them in the app, or says why not
pub type Sign<'a> = dyn FnMut(&[u8]) -> Result<[u8; 64], String> + 'a;

/// The key's blob as SSH has it
pub fn blob(key: &[u8; 32]) -> Vec<u8> {
    let mut b = Vec::new();
    put(&mut b, b"ssh-ed25519");
    put(&mut b, key);
    b
}

/// The answer to one message (its type byte first, no length): `sign`
/// signs a login's bytes, or says why not
pub fn answer(msg: &[u8], keys: &[[u8; 32]], sign: &mut Sign) -> Vec<u8> {
    match msg.first() {
        Some(&REQUEST_IDENTITIES) if msg.len() == 1 => {
            let mut out = vec![IDENTITIES_ANSWER];
            out.extend_from_slice(&(keys.len() as u32).to_be_bytes());
            for key in keys {
                put(&mut out, &blob(key));
                put(&mut out, b"commonty");
            }
            out
        }
        Some(&SIGN_REQUEST) => {
            let mut b = &msg[1..];
            let (Some(k), Some(data)) = (take(&mut b), take(&mut b)) else { return vec![FAILURE] };
            if !keys.iter().any(|key| k == blob(key)) || b.len() != 4 {
                return vec![FAILURE];
            }
            match sign(data) {
                Ok(sig) => {
                    let mut s = Vec::new();
                    put(&mut s, b"ssh-ed25519");
                    put(&mut s, &sig);
                    let mut out = vec![SIGN_RESPONSE];
                    put(&mut out, &s);
                    out
                }
                Err(e) => {
                    eprintln!("commonty: {e}");
                    vec![FAILURE]
                }
            }
        }
        _ => vec![FAILURE],
    }
}

/// One connection from ssh: length-prefixed messages until it closes
pub fn serve(conn: &mut (impl std::io::Read + std::io::Write), keys: &[[u8; 32]], sign: &mut Sign) {
    loop {
        let mut len = [0u8; 4];
        if conn.read_exact(&mut len).is_err() {
            return;
        }
        let n = u32::from_be_bytes(len) as usize;
        if n == 0 || n > MOST {
            return;
        }
        let mut msg = vec![0u8; n];
        if conn.read_exact(&mut msg).is_err() {
            return;
        }
        let a = answer(&msg, keys, sign);
        let mut out = (a.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(&a);
        if conn.write_all(&out).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_offers_the_key_and_signs_only_with_it() {
        let key = [3u8; 32];
        let mut signed = Vec::new();
        let mut sign = |d: &[u8]| {
            signed.push(d.to_vec());
            Ok([7u8; 64])
        };
        let ids = answer(&[REQUEST_IDENTITIES], &[key], &mut sign);
        assert_eq!(ids[0], IDENTITIES_ANSWER);
        assert_eq!(&ids[1..5], &1u32.to_be_bytes());
        let mut req = vec![SIGN_REQUEST];
        put(&mut req, &blob(&key));
        put(&mut req, b"a login");
        req.extend_from_slice(&0u32.to_be_bytes());
        let r = answer(&req, &[key], &mut sign);
        assert_eq!(r[0], SIGN_RESPONSE);
        let mut b = &r[1..];
        let mut sig = take(&mut b).unwrap();
        assert_eq!(take(&mut sig).unwrap(), b"ssh-ed25519");
        assert_eq!(take(&mut sig).unwrap(), &[7u8; 64]);
        // another key, a malformed request, anything else: failure
        let mut other = vec![SIGN_REQUEST];
        put(&mut other, &blob(&[4; 32]));
        put(&mut other, b"a login");
        other.extend_from_slice(&0u32.to_be_bytes());
        assert_eq!(answer(&other, &[key], &mut sign), vec![FAILURE]);
        assert_eq!(answer(&[SIGN_REQUEST, 0, 0], &[key], &mut sign), vec![FAILURE]);
        assert_eq!(answer(&[17], &[key], &mut sign), vec![FAILURE], "adding identities");
        assert_eq!(answer(&[], &[key], &mut sign), vec![FAILURE]);
        assert_eq!(signed, vec![b"a login".to_vec()]);
    }

    #[test]
    fn a_refused_signature_is_a_failure() {
        let key = [3u8; 32];
        let mut req = vec![SIGN_REQUEST];
        put(&mut req, &blob(&key));
        put(&mut req, b"x");
        req.extend_from_slice(&0u32.to_be_bytes());
        assert_eq!(answer(&req, &[key], &mut |_| Err("no".into())), vec![FAILURE]);
    }
}
