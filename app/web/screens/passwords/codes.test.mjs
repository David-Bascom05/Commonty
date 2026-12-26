import test from "node:test";
import assert from "node:assert/strict";
import { totp, codeParams, halves } from "./codes.js";

// base32 of "1234567890" over and over, as long as each hash's key in RFC 6238, Appendix B
const TEN = "GEZDGNBVGY3TQOJQ";
const KEYS = { SHA1: TEN.repeat(2), SHA256: `${TEN.repeat(3)}GEZA`, SHA512: `${TEN.repeat(6)}GEZDGNA` };

test("the codes of RFC 6238, Appendix B", async () => {
  for (const [secs, one, two, five] of [
    [59, "94287082", "46119246", "90693936"], [1111111109, "07081804", "68084774", "25091201"], [1111111111, "14050471", "67062674", "99943326"],
    [1234567890, "89005924", "91819424", "93441116"], [2000000000, "69279037", "90698825", "38618901"], [20000000000, "65353130", "77737706", "47863826"]]) {
    for (const [hash, code] of [["SHA1", one], ["SHA256", two], ["SHA512", five]]) {
      const got = await totp(`otpauth://totp/x?secret=${KEYS[hash]}&algorithm=${hash}&digits=8`, secs * 1000);
      assert.equal(got.code, code, `${hash} at ${secs}`);
    }
  }
});

test("a bare secret is six digits, thirty seconds and SHA-1, however it is pasted", async () => {
  const got = await totp("gezd gnbv-gy3t qojq GEZD GNBV GY3T QOJQ==", 59_000);
  assert.deepEqual(got, { code: "287082", left: 1, period: 30 });
});

test("an address's own period; its words in any case", async () => {
  assert.equal((await totp(`OTPAUTH://totp/x?Secret=${KEYS.SHA1}&Algorithm=sha-1&digits=8&period=60`, 119_000)).code, "94287082");
  assert.equal((await totp(`otpauth://totp/x?secret=${KEYS.SHA1}&period=60`, 61_000)).left, 59);
});

test("what cannot be read gives no code, never a wrong one", async () => {
  for (const bad of ["", null, "not a key 1", "otpauth://hotp/x?secret=GEZDGNBV&counter=1", "otpauth://totp/x?secret=GEZDGNBV&algorithm=MD5", "otpauth://totp/x?secret=GEZDGNBV&digits=99", "otpauth://totp/x?secret=GEZDGNBV&period=0", "otpauth://totp/x"]) {
    assert.equal(codeParams(bad), null, String(bad));
    assert.equal(await totp(bad), null);
  }
});

test("a code is shown in two halves", () => {
  assert.deepEqual([halves("123456"), halves("12345678")], ["123 456", "1234 5678"]);
});
