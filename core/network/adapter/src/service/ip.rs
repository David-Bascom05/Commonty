//! An adapter's addresses, routes and packet size. They are Windows' for as
//! long as the adapter is: none is written to stay
use commonty_adapter::{Plan, MTU};
use std::net::IpAddr;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::Networking::WinSock::{IpDadStatePreferred, RouterDiscoveryDisabled, ADDRESS_FAMILY, AF_INET, AF_INET6, SOCKADDR_INET};

fn family(a: IpAddr) -> ADDRESS_FAMILY {
    if a.is_ipv6() { AF_INET6 } else { AF_INET }
}

fn socket(a: IpAddr) -> SOCKADDR_INET {
    std::net::SocketAddr::new(a, 0).into()
}

fn ok(what: &str, r: windows::Win32::Foundation::WIN32_ERROR) -> Result<(), String> {
    r.ok().map_err(|e| format!("{what}: {}", e.message()))
}

pub fn set(luid: NET_LUID_LH, plan: &Plan) -> Result<(), String> {
    let six = Some((IpAddr::V6(plan.v6), IpAddr::V6(plan.range6()), 48));
    let four = plan.v4.zip(plan.range4()).map(|(a, r)| (IpAddr::V4(a), IpAddr::V4(r), 16));
    for (mine, range, long) in [six, four].into_iter().flatten() {
        // SAFETY: rows made ready by the system's own calls, then filled
        unsafe {
            let mut i = MIB_IPINTERFACE_ROW::default();
            InitializeIpInterfaceEntry(&mut i);
            (i.Family, i.InterfaceLuid) = (family(mine), luid);
            ok("the interface", GetIpInterfaceEntry(&mut i))?;
            i.NlMtu = MTU as u32;
            i.RouterDiscoveryBehavior = RouterDiscoveryDisabled;
            i.DadTransmits = 0;
            // Windows takes the row back only so
            i.SitePrefixLength = 0;
            ok("the packet size", SetIpInterfaceEntry(&mut i))?;

            let mut a = MIB_UNICASTIPADDRESS_ROW::default();
            InitializeUnicastIpAddressEntry(&mut a);
            (a.InterfaceLuid, a.Address) = (luid, socket(mine));
            a.OnLinkPrefixLength = if mine.is_ipv6() { 128 } else { 32 };
            a.DadState = IpDadStatePreferred;
            ok("the address", CreateUnicastIpAddressEntry(&a))?;

            let mut r = MIB_IPFORWARD_ROW2::default();
            InitializeIpForwardEntry(&mut r);
            r.InterfaceLuid = luid;
            r.DestinationPrefix = IP_ADDRESS_PREFIX { Prefix: socket(range), PrefixLength: long };
            r.NextHop.si_family = family(mine);
            r.Metric = 0;
            ok("the route", CreateIpForwardEntry2(&r))?;
        }
    }
    Ok(())
}
