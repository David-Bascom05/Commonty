//! What is ours in the vendored folders (patches/) is still there after
//! an update of them.
#[test]
fn the_shaders_are_written_as_text() {
    let gen = include_str!("../vendor/llama.cpp/ggml/src/ggml-vulkan/vulkan-shaders/vulkan-shaders-gen.cpp");
    assert!(gen.contains(r#"_data[" << data.size() + 1 << "] =";"#) && !gen.contains(r#"src << "0x""#), "patches/llama.cpp-shaders-as-text.patch is lost: without it one file takes the compiler 4 GB");
}
