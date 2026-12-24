// Frames as a release wrote them (releases/, hex of `Frame::encode` run in
// that release's tree) still read, and are written back byte for byte: a box
// or device on that release reads ours (docs/design/testing/network.md).

use commonty_feed::wire::Frame;

const RELEASES: [(&str, &str); 1] = [("v0.46", include_str!("releases/v0.46-frames.json"))];

#[test]
fn frames_as_each_release_wrote_them_read_and_write_back_the_same() {
    for (release, file) in RELEASES {
        let frames: Vec<String> = serde_json::from_str(file).unwrap();
        assert!(!frames.is_empty());
        for (i, hex) in frames.iter().enumerate() {
            let bytes = hex::decode(hex).unwrap();
            let frame = Frame::decode(&bytes).unwrap_or_else(|e| panic!("{release} frame {i}: {e}"));
            assert!(frame.encode() == bytes, "{release} frame {i} is written back differently");
        }
    }
}
