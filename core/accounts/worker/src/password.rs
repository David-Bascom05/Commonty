// Passwords through OPAQUE (RFC 9807; opaque-ke): the password never
// leaves the device, the Worker keeps only a password file it cannot test
// guesses against, and every guess is a login that goes through the Worker,
// which counts it (accounts-core's guess). The client's export key, which
// only the right password gives, becomes the password's way-in key.
// Ristretto255, 3DH with SHA-512, Argon2id on the device.

use opaque_ke::{
    CipherSuite, ClientLogin, ClientLoginFinishParameters, ClientRegistration,
    ClientRegistrationFinishParameters, CredentialFinalization, CredentialRequest,
    CredentialResponse, RegistrationRequest, RegistrationResponse, RegistrationUpload,
    ServerLogin, ServerLoginParameters, ServerRegistration, ServerSetup,
};
use rand_core::{CryptoRng, RngCore};

pub struct Suite;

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
    let st = ClientRegistration::<Suite>::deserialize(state).map_err(|_| bad("state"))?;
    let resp = RegistrationResponse::<Suite>::deserialize(answer).map_err(|_| bad("answer"))?;
    let r = st
        .finish(rng, password, resp, ClientRegistrationFinishParameters::default())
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

// the finalization for the server, and the export key; an error for a wrong password
pub fn client_login_finish<R: RngCore + CryptoRng>(
    rng: &mut R,
    state: &[u8],
    password: &[u8],
    answer: &[u8],
) -> Result<(Vec<u8>, [u8; 64]), String> {
    let st = ClientLogin::<Suite>::deserialize(state).map_err(|_| bad("state"))?;
    let resp = CredentialResponse::<Suite>::deserialize(answer).map_err(|_| bad("answer"))?;
    let r = st
        .finish(rng, password, resp, ClientLoginFinishParameters::default())
        .map_err(|_| bad("wrong password"))?;
    let mut export = [0u8; 64];
    export.copy_from_slice(&r.export_key);
    Ok((r.message.serialize().to_vec(), export))
}
