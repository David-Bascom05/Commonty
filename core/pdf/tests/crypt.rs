use commonty_pdf::crypt::{aes_block_for_tests, aes_cbc_decrypt, aes_cbc_encrypt, md5, rc4};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

#[test]
fn md5_known_answers() {
    assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(hex(&md5(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")), "57edf4a22be3c955ac49da2e2107b67a");
}

#[test]
fn rc4_known_answers() {
    assert_eq!(hex(&rc4(b"Key", b"Plaintext")), "bbf316e8d940af0ad3");
    assert_eq!(hex(&rc4(b"Wiki", b"pedia")), "1021bf0420");
    assert_eq!(rc4(b"k", &rc4(b"k", b"round trip")), b"round trip");
}

#[test]
fn aes_known_answers_and_cbc() {
    // FIPS-197, C.1 (128 bits) and C.3 (256 bits)
    let pt: [u8; 16] = unhex("00112233445566778899aabbccddeeff").try_into().unwrap();
    let k128 = unhex("000102030405060708090a0b0c0d0e0f");
    let c128: [u8; 16] = unhex("69c4e0d86a7b0430d8cdb78070b4c55a").try_into().unwrap();
    assert_eq!(aes_block_for_tests(&k128, &pt, false).unwrap(), c128);
    assert_eq!(aes_block_for_tests(&k128, &c128, true).unwrap(), pt);
    let k256 = unhex("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
    let c256: [u8; 16] = unhex("8ea2b7ca516745bfeafc49904b496089").try_into().unwrap();
    assert_eq!(aes_block_for_tests(&k256, &pt, false).unwrap(), c256);
    assert_eq!(aes_block_for_tests(&k256, &c256, true).unwrap(), pt);
    // CBC with padding, both ways, and a stream that is not whole blocks is refused rather than guessed
    let msg = b"a message of some length, more than a block";
    let enc = aes_cbc_encrypt(&k128, [7; 16], msg).unwrap();
    assert_eq!(aes_cbc_decrypt(&k128, &enc).unwrap(), msg);
    assert!(aes_cbc_decrypt(&k128, &enc[..enc.len() - 3]).is_none());
    assert!(aes_cbc_decrypt(&k128[..5], &enc).is_none());
}
