# The models Portrait finds people with

What Portrait needs to know of a photo (design/photos.md, Portrait: the spec):
where each face is and its parts, what is hair, skin and clothes, and where a
body's joints are. Four files of Google's MediaPipe do it. They run on the
device, Android included, in the app's one runner for small networks
(`core/ai/engine`, design/photos-people.md). `tflite.rs` there reads their kind
of file. Nothing tells one person from another, and nothing found is kept but
with an edit.

The files are fetched by address and SHA-256 (`core/photos/portrait/src/models.rs`;
`core/photos/models.nix` for the tests). None is in the repository.

| Model | Size | For | Licence, code and weights | Trained on, as its card says |
|---|---|---|---|---|
| BlazeFace, full range | 1.1 MB | faces, small and far too | Apache-2.0 | not said in detail |
| Face landmarker: BlazeFace short range, Face Mesh V2 | 3.8 MB | 478 points of a face, its irises | Apache-2.0 | phone photos taken through an app of Google's; the card says nothing of consent |
| Selfie multiclass 256 | 16.4 MB | hair, skin of face and body, clothes | Apache-2.0 | "thousands of samples with diverse identities"; the source is not named |
| Pose landmarker, full | 9.4 MB | bodies, 33 joints | Apache-2.0 | 30,000 photos taken with consent through an app, and 85,000 of fitness poses |

No card says that a set for research only was used. Two do not say where their
pictures come from: that is the weak point of this choice.

## What their makers measured

- Face Mesh: a mean error of 2.49 to 2.90 % of the eyes' distance across
  Fitzpatrick's types 1 to 6.
- Selfie multiclass: 77 % overlap over all, 73 % on Monk's tone 8 and 68 % on
  tones 9 and 10. **It is worse on dark skin.**
- Pose: 86 to 93 % of joints right, across skin tones.

## What we measured

The runner beside Google's own (LiteRT 2.5.1), each of the six networks in the
four files on the same input: the same within 0.002 and 0.05 % of the value
(`tests/models.rs`).

**Made-up faces** (`core/photos/testing`), where the truth is known. The error is
in parts of the eyes' distance:

| Monk's tone | 1 to 5 | 6 | 7 | 8 to 10 |
|---|---|---|---|---|
| Eyes, lips, irises | 0.005 to 0.028, alike in all ten | | | |
| Outline of the face | 0.09 to 0.11, alike in all ten | | | |
| Skin, the segmenter alone: overlap | 0.86 | 0.41 | 0.06 | 0.01 and less |

So skin is never left to the segmenter. The face's own points say where a face
is, and where the segmenter calls less than 60 % of it skin, skin and hair are
told apart by the colours of that face. With that, over 0.7 of each made-up
face is called skin in all ten tones (`tests/models.rs`).

**Photos**: 120 of NASA's, in the public domain, 366 faces. Nobody marked where
their parts are, so this is only how steady the points are: the same photo
mirrored, and how far the points then lie from the first, in parts of the eyes'
distance. Tones are as the photo shows them, which is not the person's own.

| Monk's tone, as shown | Faces | Points moved, median | The worst tenth | Not found mirrored | Skin called skin, median |
|---|---|---|---|---|---|
| 2 | 3 | 0.010 | 0.017 | 0 | 0.93 |
| 4 | 3 | 0.017 | 0.018 | 0 | 0.93 |
| 5 | 146 | 0.017 | 0.028 | 7 | 0.93 |
| 6 | 147 | 0.016 | 0.025 | 6 | 0.93 |
| 7 | 63 | 0.018 | 0.027 | 2 | 0.93 |
| 8 | 4 | 0.023 | 0.037 | 1 | 0.92 |
| 1, 3, 9, 10 | 0 | | | | |

Four faces are too few to speak for tone 8, and photos of tones 9 and 10 are
missing: **on real dark skin this is not yet proven.** A face from the side,
looking up, was not found at all.

**FaceDetector-medium beside BlazeFace**, on the same 120 photos (found at 640
pixels, sure 0.5): it finds all 366 faces BlazeFace does, in every tone shown, and
72 more. Of those, 55 are small ones in three photos of crowds, not looked at one by
one. Of the other 17, 15 are faces (people lying sideways, from the side, small or
blurred) and two are not (a hand, a hose). So it is the better of the two, and
Portrait takes it with the shared finding of faces (`core/ai/faces`).

Speed of one run, the middle of nine, on a slow computer of four cores
(`examples/speed.rs`): faces 10 ms, a face from near 3 ms, points 10 ms, parts
115 ms, bodies 22 ms, joints 28 ms. A phone is not measured.

## Not used

- Face sets and models for research only (CelebAMask-HQ, FFHQ, BiSeNet trained
  on them, InsightFace's).
- Any model that tells who a person is.
- Models that make a new face or hair: none was found whose weights and
  training pictures both allow it, so the tools that need one wait
  (design/photos-portrait.md).
