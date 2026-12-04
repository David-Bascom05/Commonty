// The fleet's admin keys are SSH keys (fleet.json adminKeys; the laptop's is
// in its TPM), signing with `ssh-keygen -Y sign`. A signature counts when
// one of those keys made it, for this namespace, over exactly these bytes.

use ssh_key::{PublicKey, SshSig};

pub fn verify(admins: &[String], namespace: &str, msg: &[u8], armour: &str) -> bool {
    let Ok(sig) = SshSig::from_pem(armour.trim()) else {
        return false;
    };
    admins.iter().any(|line| {
        PublicKey::from_openssh(line.trim())
            .map(|k| k.verify(namespace, msg, &sig).is_ok())
            .unwrap_or(false)
    })
}
