// Passwords through OPAQUE (RFC 9807; opaque-ke): the password never
// leaves the device, the Worker keeps only a password file it cannot test
// guesses against, and every guess is a login that goes through the Worker,
// which counts it (accounts-core's guess). The client's export key, which
// only the right password gives, becomes the password's way-in key.
// Ristretto255, 3DH with SHA-512, Argon2id on the device.
//
// The key stretching runs on the device only, so its settings are the
// device's choice and never on the wire: registrations take `strong()`
// (STRONG_KIB, STRONG_PASSES: under a second on a modest device), files
// registered before take the crate's default (19 MiB, 2 passes, `legacy`).
// A login tries the strong settings, then the default, on the same answer
// from the Worker: one guess either way. A login that opened with the
// default registers the password again (the app's sign-in), which gives a new
// export key and so a new password way.

use opaque_ke::{
    CipherSuite, ClientLogin, ClientLoginFinishParameters, ClientRegistration,
    ClientRegistrationFinishParameters, CredentialFinalization, CredentialRequest,
    CredentialResponse, RegistrationRequest, RegistrationResponse, RegistrationUpload,
    ServerLogin, ServerLoginParameters, ServerRegistration, ServerSetup,
};
use rand_core::{CryptoRng, RngCore};

pub struct Suite;

/// Argon2id for registrations from 2026-12-14: KiB and passes, one lane;
/// the app's PIN-sealed key file takes the same (commonty-app-keystore)
pub const STRONG_KIB: u32 = 128 * 1024;
pub const STRONG_PASSES: u32 = 3;

pub fn strong() -> argon2::Argon2<'static> {
    argon2::Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(STRONG_KIB, STRONG_PASSES, 1, None).expect("argon2 settings"),
    )
}

/// What opened a login: the settings it was registered with
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stretch {
    Strong,
    /// argon2's default: register again
    Legacy,
}

impl CipherSuite for Suite {
    type OprfCs = opaque_ke::Ristretto255;
    type KeyExchange = opaque_ke::TripleDh<opaque_ke::Ristretto255, sha2::Sha512>;
    type Ksf = argon2::Argon2<'static>;
}

fn bad(what: &str) -> String {
    format!("password: {what}")
}

pub fn new_setup<R: RngCore + CryptoRng>(rng: &mut R) -> Vec<u8> {
    ServerSetup::<Suite>::new(rng).serialize().to_vec()
}

fn setup(bytes: &[u8]) -> Result<ServerSetup<Suite>, String> {
    ServerSetup::<Suite>::deserialize(bytes).map_err(|_| bad("the server setup is damaged"))
}

// the server's half of registering: stateless
pub fn register_answer(setup_bytes: &[u8], request: &[u8], account: &[u8]) -> Result<Vec<u8>, String> {
    let req = RegistrationRequest::<Suite>::deserialize(request).map_err(|_| bad("request"))?;
    let r = ServerRegistration::<Suite>::start(&setup(setup_bytes)?, req, account)
        .map_err(|_| bad("request"))?;
    Ok(r.message.serialize().to_vec())
}

// what the server keeps from a registration
pub fn password_file(upload: &[u8]) -> Result<Vec<u8>, String> {
    let up = RegistrationUpload::<Suite>::deserialize(upload).map_err(|_| bad("upload"))?;
    Ok(ServerRegistration::<Suite>::finish(up).serialize().to_vec())
}

// One guess: the server's answer and the state it keeps until the client
// finishes. An account with no password file gets an answer just the same.
pub fn login_answer<R: RngCore + CryptoRng>(
    rng: &mut R,
    setup_bytes: &[u8],
    file: Option<&[u8]>,
    request: &[u8],
    account: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let file = match file {
        Some(f) => Some(ServerRegistration::<Suite>::deserialize(f).map_err(|_| bad("file"))?),
        None => None,
    };
    let req = CredentialRequest::<Suite>::deserialize(request).map_err(|_| bad("request"))?;
    let r = ServerLogin::start(
        rng,
        &setup(setup_bytes)?,
        file,
        req,
        account,
        ServerLoginParameters::default(),
    )
    .map_err(|_| bad("request"))?;
    Ok((r.state.serialize().to_vec(), r.message.serialize().to_vec()))
}

pub fn login_check(state: &[u8], finalization: &[u8]) -> Result<(), String> {
    let st = ServerLogin::<Suite>::deserialize(state).map_err(|_| bad("state"))?;
    let fin = CredentialFinalization::<Suite>::deserialize(finalization).map_err(|_| bad("finish"))?;
    st.finish(fin, ServerLoginParameters::default())
        .map(|_| ())
        .map_err(|_| bad("wrong password"))
}

// the device's half

pub struct Started {
    pub state: Vec<u8>,
    pub message: Vec<u8>,
}

pub fn client_register_start<R: RngCore + CryptoRng>(
    rng: &mut R,
    password: &[u8],
) -> Result<Started, String> {
    let r = ClientRegistration::<Suite>::start(rng, password).map_err(|_| bad("start"))?;
    Ok(Started {
        state: r.state.serialize().to_vec(),
        message: r.message.serialize().to_vec(),
    })
}

// the upload for the server, and the export key
pub fn client_register_finish<R: RngCore + CryptoRng>(
    rng: &mut R,
    state: &[u8],
    password: &[u8],
    answer: &[u8],
) -> Result<(Vec<u8>, [u8; 64]), String> {
    client_register_finish_with(rng, state, password, answer, &strong())
}

pub fn client_register_finish_with<R: RngCore + CryptoRng>(
    rng: &mut R,
    state: &[u8],
    password: &[u8],
    answer: &[u8],
    ksf: &argon2::Argon2<'static>,
) -> Result<(Vec<u8>, [u8; 64]), String> {
    let st = ClientRegistration::<Suite>::deserialize(state).map_err(|_| bad("state"))?;
    let resp = RegistrationResponse::<Suite>::deserialize(answer).map_err(|_| bad("answer"))?;
    let r = st
        .finish(rng, password, resp, ClientRegistrationFinishParameters::new(Default::default(), Some(ksf)))
        .map_err(|_| bad("the server's answer does not check out"))?;
    let mut export = [0u8; 64];
    export.copy_from_slice(&r.export_key);
    Ok((r.message.serialize().to_vec(), export))
}

pub fn client_login_start<R: RngCore + CryptoRng>(
    rng: &mut R,
    password: &[u8],
) -> Result<Started, String> {
    let r = ClientLogin::<Suite>::start(rng, password).map_err(|_| bad("start"))?;
    Ok(Started {
        state: r.state.serialize().to_vec(),
        message: r.message.serialize().to_vec(),
    })
}

// the finalization for the server, the export key and the settings that
// opened it; an error for a wrong password
pub fn client_login_finish<R: RngCore + CryptoRng>(
    rng: &mut R,
    state: &[u8],
    password: &[u8],
    answer: &[u8],
) -> Result<(Vec<u8>, [u8; 64], Stretch), String> {
    let resp = CredentialResponse::<Suite>::deserialize(answer).map_err(|_| bad("answer"))?;
    for (ksf, stretch) in [(strong(), Stretch::Strong), (argon2::Argon2::default(), Stretch::Legacy)] {
        let st = ClientLogin::<Suite>::deserialize(state).map_err(|_| bad("state"))?;
        let params = ClientLoginFinishParameters::new(None, Default::default(), Some(&ksf));
        if let Ok(r) = st.finish(rng, password, resp.clone(), params) {
            let mut export = [0u8; 64];
            export.copy_from_slice(&r.export_key);
            return Ok((r.message.serialize().to_vec(), export, stretch));
        }
    }
    Err(bad("wrong password"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    // a fixed stream of bytes: the same registration and login every run
    struct Fixed(u64);
    impl RngCore for Fixed {
        fn next_u32(&mut self) -> u32 {
            self.next_u64() as u32
        }
        fn next_u64(&mut self) -> u64 {
            let mut b = [0u8; 8];
            self.fill_bytes(&mut b);
            u64::from_le_bytes(b)
        }
        fn fill_bytes(&mut self, out: &mut [u8]) {
            for chunk in out.chunks_mut(64) {
                self.0 += 1;
                let h = sha2::Sha512::digest(self.0.to_le_bytes());
                chunk.copy_from_slice(&h[..chunk.len()]);
            }
        }
        fn try_fill_bytes(&mut self, out: &mut [u8]) -> Result<(), rand_core::Error> {
            self.fill_bytes(out);
            Ok(())
        }
    }
    impl CryptoRng for Fixed {}

    fn register(ksf: &argon2::Argon2<'static>, pw: &[u8]) -> (Vec<u8>, Vec<u8>, [u8; 64]) {
        let mut rng = Fixed(0);
        let setup = new_setup(&mut rng);
        let start = client_register_start(&mut rng, pw).unwrap();
        let answer = register_answer(&setup, &start.message, b"cid").unwrap();
        let (upload, export) = client_register_finish_with(&mut rng, &start.state, pw, &answer, ksf).unwrap();
        (setup, password_file(&upload).unwrap(), export)
    }

    fn login(setup: &[u8], file: &[u8], pw: &[u8]) -> Result<([u8; 64], Stretch), String> {
        let mut rng = Fixed(1000);
        let start = client_login_start(&mut rng, pw)?;
        let (state, answer) = login_answer(&mut rng, setup, Some(file), &start.message, b"cid")?;
        let (fin, export, stretch) = client_login_finish(&mut rng, &start.state, pw, &answer)?;
        login_check(&state, &fin)?;
        Ok((export, stretch))
    }

    // The export key a password registered before 2026-12-14 gives, from
    // fixed randomness: the way key it makes must never change
    const LEGACY_EXPORT: &str = "5b79c176265f41da8c1417d358a228fec6a67263596a0e89b4896e2f2c7c3a665a0cadba14109d6bf3576d22bb3073fcc60cb508091abb45c1616a84078af125";

    #[test]
    fn a_password_registered_before_still_signs_in_with_the_same_export_key() {
        let pw = b"correct horse battery staple";
        let (setup, file, export) = register(&argon2::Argon2::default(), pw);
        assert_eq!(hex::encode(export), LEGACY_EXPORT, "the legacy registration's export key changed");
        assert_eq!(login(&setup, &file, pw).unwrap(), (export, Stretch::Legacy));
        assert!(login(&setup, &file, b"wrong horse battery staple").is_err());
    }

    #[test]
    fn a_new_registration_takes_the_strong_settings() {
        let pw = b"correct horse battery staple";
        let (setup, file, export) = register(&strong(), pw);
        assert_eq!(login(&setup, &file, pw).unwrap(), (export, Stretch::Strong));
        // the strong settings change the export key: a new password way
        let (_, _, legacy) = register(&argon2::Argon2::default(), pw);
        assert_ne!(export, legacy);
        assert_eq!(strong().params().m_cost(), 128 * 1024);
        assert_eq!(strong().params().t_cost(), 3);
    }
}
