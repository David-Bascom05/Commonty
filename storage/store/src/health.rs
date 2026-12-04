// What a box's alerts need from the owner, which only the owner's devices
// know: how much room history takes and how many files are stored below
// their ratio. The device signs it and leaves it on every box at each sync;
// the box reads only numbers (`commonty-storage-box status --json`), never
// which files they are.
use crate::codec::{Reader, Writer};
use crate::keys::{verify, KeySigner, Signers};
use crate::Error;

pub const HEALTH: &str = "health";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    pub at: u64,
    pub history_bytes: u64,
    pub current_bytes: u64,
    // files with a bundle stored below the folder's target ratio
    pub under_target_files: u64,
    // pieces the owner's stripes lack against their target ratios
    pub missing_pieces: u64,
    pub signer: [u8; 32],
    pub signature: [u8; 64],
}

impl Default for Health {
    fn default() -> Health {
        Health {
            at: 0,
            history_bytes: 0,
            current_bytes: 0,
            under_target_files: 0,
            missing_pieces: 0,
            signer: [0; 32],
            signature: [0; 64],
        }
    }
}

impl Health {
    fn signed_part(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(b"commonty health1");
        w.u64(self.at);
        w.u64(self.history_bytes);
        w.u64(self.current_bytes);
        w.u64(self.under_target_files);
        w.u64(self.missing_pieces);
        w.buf
    }

    pub fn sign(&mut self, by: &dyn KeySigner) {
        self.signer = by.public();
        self.signature = by.sign(&self.signed_part());
    }

    pub fn valid(&self, signers: &Signers) -> bool {
        signers.accepts(&self.signer) && verify(&self.signer, &self.signed_part(), &self.signature)
    }

    // history's share of everything stored, in percent
    pub fn history_percent(&self) -> u64 {
        let total = self.current_bytes.saturating_add(self.history_bytes);
        if total == 0 {
            0
        } else {
            (self.history_bytes as u128 * 100 / total as u128) as u64
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.signed_part();
        b.extend_from_slice(&self.signer);
        b.extend_from_slice(&self.signature);
        b
    }

    pub fn decode(bytes: &[u8]) -> Result<Health, Error> {
        let mut r = Reader::new(bytes);
        if r.raw(16)? != b"commonty health1" {
            return Err(Error::Corrupt("not a health record"));
        }
        let mut h = Health {
            at: r.u64()?,
            history_bytes: r.u64()?,
            current_bytes: r.u64()?,
            under_target_files: r.u64()?,
            missing_pieces: r.u64()?,
            ..Health::default()
        };
        h.signer = r.hash()?;
        h.signature = r
            .raw(64)?
            .try_into()
            .map_err(|_| Error::Corrupt("signature"))?;
        if !r.done() {
            return Err(Error::Corrupt("health record"));
        }
        Ok(h)
    }
}
