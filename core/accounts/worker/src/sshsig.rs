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

#[cfg(test)]
mod tests {
    use super::verify;

    // signed by OpenSSH 9.6 (`ssh-keygen -Y sign -n commonty-test`), as an
    // admin's TPM key (P-256) and a file key (Ed25519) sign; kept across
    // upgrades of the ssh-key crate
    const ECDSA: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBHuyZvPHUGKjKXvXTxvyVjAPnaPQSDE7oZMucoKHXsJIVAMseOAfZxkrjdFRaIYLyswVYrW67p7KG4jF4s4T64M= vector";
    const ECDSA_SIG: &str = "-----BEGIN SSH SIGNATURE-----\nU1NIU0lHAAAAAQAAAGgAAAATZWNkc2Etc2hhMi1uaXN0cDI1NgAAAAhuaXN0cDI1NgAAAE\nEEe7Jm88dQYqMpe9dPG/JWMA+do9BIMTuhky5ygodewkhUAyx44B9nGSuN0VFohgvKzBVi\ntbrunsobiMXizhPrgwAAAA1jb21tb250eS10ZXN0AAAAAAAAAAZzaGE1MTIAAABlAAAAE2\nVjZHNhLXNoYTItbmlzdHAyNTYAAABKAAAAIQDCGm63Es1TGZuG4wtrTnh8LhjtnC+QG3c4\nmslXfuHJqQAAACEA5nxVCoDG8A7E34bifrglATRnu5bBaIDvfUEAZfwqdTM=\n-----END SSH SIGNATURE-----";
    const ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILlFfqQndZSbHFGMCWAES55K2rTRDrLTWlIyUgyrIu87 vector";
    const ED25519_SIG: &str = "-----BEGIN SSH SIGNATURE-----\nU1NIU0lHAAAAAQAAADMAAAALc3NoLWVkMjU1MTkAAAAguUV+pCd1lJscUYwJYARLnkratN\nEOstNaUjJSDKsi7zsAAAANY29tbW9udHktdGVzdAAAAAAAAAAGc2hhNTEyAAAAUwAAAAtz\nc2gtZWQyNTUxOQAAAEANTu3H/Xpey/HDyvDHyXmYWuOSn6l3OTpicp7FEyZh6uvma7hsip\nwJnpOqi/5Hjd4OEgAy7HfupHdF7g+BY94O\n-----END SSH SIGNATURE-----";
    const MSG: &[u8] = b"commonty sshsig vector\n";

    #[test]
    fn openssh_signatures_verify() {
        let admins = [ECDSA.to_string(), ED25519.to_string()];
        assert!(verify(&admins, "commonty-test", MSG, ECDSA_SIG));
        assert!(verify(&admins, "commonty-test", MSG, ED25519_SIG));
        assert!(!verify(&admins, "commonty-other", MSG, ECDSA_SIG), "another namespace");
        assert!(!verify(&admins, "commonty-test", b"other bytes", ED25519_SIG), "other bytes");
        assert!(!verify(&[ED25519.to_string()], "commonty-test", MSG, ECDSA_SIG), "another key");
    }
}
