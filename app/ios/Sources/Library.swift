// The phone's photo library (PhotoKit), only read: what it holds, and one file
// of it at a time written out for Rust. Which of them go up, and under what
// name, is app/photos/src/photos_iphone.rs's to say
import Photos
import PhotosUI
import UIKit

enum Library {
    /// {"allowed": "all" | "some" | "none", "charging", "saver", "mark"}
    static func now() throws -> Data {
        var said: [String: Any] = ["allowed": allowed, "charging": charging, "saver": ProcessInfo.processInfo.isLowPowerModeEnabled]
        // photos picked one by one change no mark: listed anew each time
        if allowed == "all", let mark = try? NSKeyedArchiver.archivedData(withRootObject: PHPhotoLibrary.shared().currentChangeToken, requiringSecureCoding: true) {
            said["mark"] = mark.base64EncodedString()
        }
        return try JSONSerialization.data(withJSONObject: said)
    }

    private static var allowed: String {
        switch PHPhotoLibrary.authorizationStatus(for: .readWrite) {
        case .authorized: return "all"
        case .limited: return "some"
        default: return "none"
        }
    }

    private static var charging: Bool {
        DispatchQueue.main.sync {
            UIDevice.current.isBatteryMonitoringEnabled = true
            return [.charging, .full].contains(UIDevice.current.batteryState)
        }
    }

    /// The person is asked. Where they let Commonty see some photos, they pick
    /// which, in Apple's own list; where they said no, iOS asks no second time
    static func ask() throws {
        let done = DispatchSemaphore(value: 0)
        switch PHPhotoLibrary.authorizationStatus(for: .readWrite) {
        case .notDetermined:
            PHPhotoLibrary.requestAuthorization(for: .readWrite) { _ in done.signal() }
        case .limited:
            DispatchQueue.main.async {
                guard let top = Phone.top() else { done.signal(); return }
                PHPhotoLibrary.shared().presentLimitedLibraryPicker(from: top) { _ in done.signal() }
            }
        default: return
        }
        done.wait()
    }

    /// Every file of every photo and video that is the person's own, the
    /// newest first: [[id, kind, name, bytes, made, changed, screenshot], ..],
    /// `kind` as PHAssetResourceType numbers it. Nothing of Hidden, of shared
    /// albums, or of what a computer put there
    static func list() throws -> Data {
        let which = PHFetchOptions()
        which.includeAssetSourceTypes = .typeUserLibrary
        which.includeAllBurstAssets = true
        which.sortDescriptors = [NSSortDescriptor(key: "creationDate", ascending: false)]
        let kinds: Set<PHAssetResourceType> = [.photo, .video, .alternatePhoto, .fullSizePhoto, .fullSizeVideo, .pairedVideo, .fullSizePairedVideo]
        var files: [[Any]] = []
        PHAsset.fetchAssets(with: which).enumerateObjects { asset, _, _ in
            autoreleasepool {
                let made = Int(asset.creationDate?.timeIntervalSince1970 ?? 0)
                let changed = Int(asset.modificationDate?.timeIntervalSince1970 ?? 0)
                let screenshot = asset.mediaSubtypes.contains(.photoScreenshot)
                for file in PHAssetResource.assetResources(for: asset) where kinds.contains(file.type) {
                    files.append([asset.localIdentifier, file.type.rawValue, file.originalFilename, size(file), made, changed, screenshot])
                }
            }
        }
        return try JSONSerialization.data(withJSONObject: files)
    }

    // PhotoKit has no call for it. Asked only where the class has it; 0, and
    // Rust says so, where it has not
    private static func size(_ file: PHAssetResource) -> Int {
        guard file.responds(to: NSSelectorFromString("fileSize")) else { return 0 }
        return (file.value(forKey: "fileSize") as? NSNumber)?.intValue ?? 0
    }

    /// [id, kind, path]: that file as it is in the library, written to `path`.
    /// One kept only in iCloud is fetched from there first
    static func export(_ asked: Data) throws {
        guard let a = try JSONSerialization.jsonObject(with: asked) as? [Any], a.count == 3,
              let id = a[0] as? String, let kind = a[1] as? Int, let path = a[2] as? String else { throw Refusal.failed("an odd photo") }
        guard let asset = PHAsset.fetchAssets(withLocalIdentifiers: [id], options: nil).firstObject,
              let file = PHAssetResource.assetResources(for: asset).first(where: { $0.type.rawValue == kind }) else {
            throw Refusal.failed("no longer in the phone's library")
        }
        let how = PHAssetResourceRequestOptions()
        how.isNetworkAccessAllowed = true
        let done = DispatchSemaphore(value: 0)
        var wrong: Error?
        PHAssetResourceManager.default().writeData(for: file, toFile: URL(fileURLWithPath: path), options: how) { wrong = $0; done.signal() }
        done.wait()
        if let wrong { throw Refusal.failed("the phone's library: \(wrong.localizedDescription)") }
    }
}
