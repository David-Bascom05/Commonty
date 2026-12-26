//! What the app's Movies promises the device: it registers with it once
#[test]
fn movies_registers_once_with_the_device() {
    commonty_app_movies::register();
    commonty_app_movies::register();
    let n = commonty_app_device::hooks::services().into_iter().filter(|(n, _)| *n == "movies").count();
    assert_eq!(n, 1);
}
