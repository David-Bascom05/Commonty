// The one door from Rust (src/lib.rs, `call`): a name, bytes in, bytes out.
// Each part of the phone is a function in `parts`, and decides nothing: what
// an answer means is Rust's to say
import Foundation

enum Refusal: Error {
    case person, noPasscode, gone
    case failed(String)

    var code: Int32 {
        switch self {
        case .person: return 1
        case .noPasscode: return 2
        case .gone: return 3
        case .failed: return 4
        }
    }
}

typealias Part = (Data) throws -> Data

private let parts: [String: Part] = [
    "enclave.where": { _ in Data(Enclave.place.utf8) },
    "enclave.ready": { _ in try Person.canBeAsked(); return Data() },
    "enclave.make": { _ in try Enclave.make() },
    "enclave.agree": { try Enclave.agree($0) },
    "sending.make": { _ in try Enclave.makeForSending() },
    "sending.agree": { try Enclave.agreeForSending($0) },
    "enclave.forget": { _ in Person.forget(); return Data() },
    "person.ask": { try Person.ask(String(decoding: $0, as: UTF8.self)); return Data() },
    "phone.model": { _ in Data(Phone.model.utf8) },
    "phone.watch": { _ in Phone.watch(); return Data() },
    "phone.state": { _ in Phone.state },
    "phone.rest": { _ in Phone.rest(); return Data() },
    "phone.noBackup": { try Phone.noBackup(String(decoding: $0, as: UTF8.self)); return Data() },
    "phone.settings": { _ in Phone.settings(); return Data() },
    "photos.now": { _ in try Library.now() },
    "photos.ask": { _ in try Library.ask(); return Data() },
    "photos.list": { _ in try Library.list() },
    "photos.export": { try Library.export($0); return Data() },
    "share": { try Share.file(String(decoding: $0, as: UTF8.self)); return Data() },
    "page.place": { _ in Page.place(); return Data() },
    "job.ready": { _ in Job.ready(); return Data() },
    "job.wait": { _ in Job.wait(); return Data() },
    "job.goes": { _ in Data((Job.goes ? "yes" : "no").utf8) },
    "job.done": { Job.done($0 == Data("well".utf8)); return Data() },
    "job.plan": { try Job.plan(String(decoding: $0, as: UTF8.self)); return Data() },
    "job.begin": { _ in
        #if targetEnvironment(simulator)
        Job.begin()
        return Data()
        #else
        throw Refusal.failed("only iOS starts it")
        #endif
    },
    "scan": { try Scan.code(String(decoding: $0, as: UTF8.self)) },
]

@_cdecl("commonty_ios_call")
public func commontyIosCall(
    _ name: UnsafePointer<UInt8>, _ nameLen: Int, _ arg: UnsafePointer<UInt8>, _ argLen: Int,
    _ ctx: UnsafeMutableRawPointer, _ done: @convention(c) (UnsafeMutableRawPointer, Int32, UnsafePointer<UInt8>?, Int) -> Void
) {
    let asked = String(decoding: UnsafeBufferPointer(start: name, count: nameLen), as: UTF8.self)
    var out = Data()
    var how: Int32 = 0
    do {
        guard let part = parts[asked] else { throw Refusal.failed("\(asked): the phone has no such part") }
        out = try part(argLen == 0 ? Data() : Data(bytes: arg, count: argLen))
    } catch let r as Refusal {
        how = r.code
        if case .failed(let why) = r { out = Data(why.utf8) }
    } catch {
        how = 4
        out = Data("\(asked): \(error.localizedDescription)".utf8)
    }
    out.withUnsafeBytes { done(ctx, how, $0.bindMemory(to: UInt8.self).baseAddress, out.count) }
}
