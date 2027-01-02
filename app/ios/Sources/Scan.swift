// A code read with the phone's camera, over the app's window. What the code
// says is checked in Rust
import AVFoundation
import UIKit

enum Scan {
    static func code(_ prompt: String) throws -> Data {
        let asked = DispatchSemaphore(value: 0)
        var may = false
        AVCaptureDevice.requestAccess(for: .video) { may = $0; asked.signal() }
        asked.wait()
        guard may else { throw Refusal.failed("Allow the camera for Commonty in Settings") }
        guard let camera = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: camera) else {
            throw Refusal.failed("no camera to read the code with here")
        }
        let done = DispatchSemaphore(value: 0)
        var read: String?
        DispatchQueue.main.async {
            guard let top = Phone.top() else { done.signal(); return }
            let scanner = Scanner(input, prompt) { read = $0; done.signal() }
            scanner.modalPresentationStyle = .fullScreen
            top.present(scanner, animated: true)
        }
        done.wait()
        guard let read else { throw Refusal.person }
        return Data(read.utf8)
    }
}

private final class Scanner: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    private let session = AVCaptureSession()
    private let picture: AVCaptureVideoPreviewLayer
    private let prompt: String
    private var say: ((String?) -> Void)?

    init(_ input: AVCaptureDeviceInput, _ prompt: String, _ say: @escaping (String?) -> Void) {
        picture = AVCaptureVideoPreviewLayer(session: session)
        self.prompt = prompt
        self.say = say
        super.init(nibName: nil, bundle: nil)
        let codes = AVCaptureMetadataOutput()
        guard session.canAddInput(input), session.canAddOutput(codes) else { return }
        session.addInput(input)
        session.addOutput(codes)
        codes.setMetadataObjectsDelegate(self, queue: .main)
        codes.metadataObjectTypes = [.qr]
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        picture.videoGravity = .resizeAspectFill
        view.layer.addSublayer(picture)
        let words = UILabel()
        words.text = prompt
        words.textColor = .white
        words.numberOfLines = 0
        words.textAlignment = .center
        words.font = .preferredFont(forTextStyle: .headline)
        let cancel = UIButton(type: .system, primaryAction: UIAction(title: "Cancel") { [weak self] _ in self?.end(nil) })
        cancel.tintColor = .white
        let safe = view.safeAreaLayoutGuide
        for (v, place) in [(words, safe.topAnchor), (cancel, safe.bottomAnchor)] as [(UIView, NSLayoutYAxisAnchor)] {
            v.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(v)
            v.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 24).isActive = true
            v.trailingAnchor.constraint(equalTo: safe.trailingAnchor, constant: -24).isActive = true
            (v === words ? v.topAnchor.constraint(equalTo: place, constant: 24) : v.bottomAnchor.constraint(equalTo: place, constant: -24)).isActive = true
        }
        DispatchQueue.global(qos: .userInitiated).async { [session] in session.startRunning() }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        picture.frame = view.bounds
    }

    func metadataOutput(_: AVCaptureMetadataOutput, didOutput codes: [AVMetadataObject], from _: AVCaptureConnection) {
        if let text = codes.compactMap({ ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }).first { end(text) }
    }

    private func end(_ text: String?) {
        guard let say else { return }
        self.say = nil
        DispatchQueue.global(qos: .userInitiated).async { [session] in session.stopRunning() }
        dismiss(animated: true) { say(text) }
    }
}
