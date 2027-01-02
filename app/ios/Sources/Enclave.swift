// A key in the phone's Secure Enclave, which works only with the person there.
// What is kept of it is a blob only this phone's Enclave can use; the secret it
// opens is sealed in Rust (app/keystore/src/enclave.rs)
import CryptoKit
import Foundation
import LocalAuthentication
import Security

enum Enclave {
    // 65 bytes: a P-256 public key as 04, x, y
    private static let point = 65

    #if targetEnvironment(simulator)
    // Apple's simulator has no Secure Enclave of a phone's: the same key in
    // software, the person asked all the same. Compiled for a simulator alone:
    // a build for an iPhone has no such path (.github/tests/test_iphone_app.py)
    static let place = "the simulator, without a Secure Enclave"

    static func make() throws -> Data {
        try Person.canBeAsked()
        let key = P256.KeyAgreement.PrivateKey()
        return key.publicKey.x963Representation + key.rawRepresentation
    }

    static func agree(_ asked: Data) throws -> Data {
        let (peer, blob) = try split(asked)
        _ = try Person.recent("Unlock Commonty")
        guard let key = try? P256.KeyAgreement.PrivateKey(rawRepresentation: blob) else { throw Refusal.gone }
        return try key.sharedSecretFromKeyAgreement(with: peer).withUnsafeBytes { Data($0) }
    }

    static func makeForSending() throws -> Data {
        let key = P256.KeyAgreement.PrivateKey()
        return key.publicKey.x963Representation + key.rawRepresentation
    }

    static func agreeForSending(_ asked: Data) throws -> Data {
        let (peer, blob) = try split(asked)
        guard let key = try? P256.KeyAgreement.PrivateKey(rawRepresentation: blob) else { throw Refusal.gone }
        return try key.sharedSecretFromKeyAgreement(with: peer).withUnsafeBytes { Data($0) }
    }
    #else
    static let place = "the Secure Enclave"

    static func make() throws -> Data {
        guard SecureEnclave.isAvailable else { throw Refusal.failed("this phone has no Secure Enclave") }
        try Person.canBeAsked()
        // only while the phone is unlocked and has a passcode, on this phone
        // alone; and only with the person's face, finger or passcode
        var why: Unmanaged<CFError>?
        guard let rules = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, [.privateKeyUsage, .userPresence], &why) else {
            throw Refusal.failed("the Secure Enclave's rules: \(why.map { "\($0.takeRetainedValue())" } ?? "")")
        }
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: rules)
        return key.publicKey.x963Representation + key.dataRepresentation
    }

    static func agree(_ asked: Data) throws -> Data {
        let (peer, blob) = try split(asked)
        let person = try Person.recent("Unlock Commonty")
        guard let key = try? SecureEnclave.P256.KeyAgreement.PrivateKey(dataRepresentation: blob, authenticationContext: person) else { throw Refusal.gone }
        return try key.sharedSecretFromKeyAgreement(with: peer).withUnsafeBytes { Data($0) }
    }

    /// For what a locked phone needs to send its photos, and nothing else
    /// (docs/design/add-key.md): another key of the Enclave's, which works with
    /// nobody there once the phone was unlocked after a restart. On this phone
    /// alone, as the other
    static func makeForSending() throws -> Data {
        guard SecureEnclave.isAvailable else { throw Refusal.failed("this phone has no Secure Enclave") }
        var why: Unmanaged<CFError>?
        guard let rules = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, [.privateKeyUsage], &why) else {
            throw Refusal.failed("the Secure Enclave's rules: \(why.map { "\($0.takeRetainedValue())" } ?? "")")
        }
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: rules)
        return key.publicKey.x963Representation + key.dataRepresentation
    }

    static func agreeForSending(_ asked: Data) throws -> Data {
        let (peer, blob) = try split(asked)
        guard let key = try? SecureEnclave.P256.KeyAgreement.PrivateKey(dataRepresentation: blob) else { throw Refusal.gone }
        return try key.sharedSecretFromKeyAgreement(with: peer).withUnsafeBytes { Data($0) }
    }
    #endif

    private static func split(_ asked: Data) throws -> (P256.KeyAgreement.PublicKey, Data) {
        guard asked.count > point else { throw Refusal.failed("no key was named") }
        return (try P256.KeyAgreement.PublicKey(x963Representation: asked.prefix(point)), Data(asked.dropFirst(point)))
    }
}
