//! Whether the system counts what goes over the network now: an app's own
//! downloads wait, or play smaller, meanwhile. NetworkManager on Linux, the connection's cost on Windows,
//! `ConnectivityManager` on Android. What cannot be
//! asked is not metered, but on a phone it is.

#[cfg(target_os = "linux")]
pub fn metered() -> bool {
    // NMMetered: 1 yes, 3 guessed yes (a phone's hotspot)
    let ask = || -> zbus::Result<u32> {
        let bus = zbus::blocking::Connection::system()?;
        zbus::blocking::Proxy::new(&bus, "org.freedesktop.NetworkManager", "/org/freedesktop/NetworkManager", "org.freedesktop.NetworkManager")?.get_property("Metered")
    };
    ask().is_ok_and(|m| m == 1 || m == 3)
}

#[cfg(windows)]
pub fn metered() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let ask = || NetworkInformation::GetInternetConnectionProfile()?.GetConnectionCost()?.NetworkCostType();
    ask().is_ok_and(|c| c == NetworkCostType::Fixed || c == NetworkCostType::Variable)
}

#[cfg(target_os = "android")]
pub fn metered() -> bool { crate::android::metered() }

#[cfg(not(any(target_os = "linux", windows, target_os = "android")))]
pub fn metered() -> bool { false }
