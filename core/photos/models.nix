# The models Portrait finds people with, for its tests, by hash: the test
# sandbox has no network (core/photos/portrait/src/models.rs names the same files)
{ fetchurl, linkFarm }:
let
  file = name: repository: commit: sha256: {
    inherit name;
    path = fetchurl {
      url = "https://huggingface.co/litert-community/${repository}/resolve/${commit}/${name}";
      inherit sha256;
    };
  };
in
linkFarm "photos-portrait-models" [
  (file "blaze_face_full_range.tflite" "MediaPipe-FaceDetector-BlazeFace-Full-Range" "6bc74b6a14695b84caafcfb763b14ee633f02f60" "3698b18f063835bc609069ef052228fbe86d9c9a6dc8dcb7c7c2d69aed2b181b")
  (file "face_landmarker.task" "MediaPipe-FaceLandmarker" "cfb66f449dc5cb9f8dada3d52174d4cdae1c9ef1" "64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff")
  (file "selfie_multiclass_256x256.tflite" "MediaPipe-ImageSegmenter-Selfie-Multiclass" "c7b7e9e0f1e73c10a12114379077b5257e60c25c" "c6748b1253a99067ef71f7e26ca71096cd449baefa8f101900ea23016507e0e0")
  (file "pose_landmarker_full.task" "MediaPipe-PoseLandmarker-Full" "e356612f3ba14ec42a14f14d0d7d0a14d450de59" "4eaa5eb7a98365221087693fcc286334cf0858e2eb6e15b506aa4a7ecdcec4ad")
]
