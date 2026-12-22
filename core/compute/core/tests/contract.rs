//! commonty-compute-core promises: a site label reads back one way only and
//! site names that could pass as Commonty or a preview are refused; "My
//! hardware only" never leaves the owner's boxes; pins, allowances and
//! chip-ins stay within bounds; a hosted VM reaches only the public internet.

use commonty_compute_core::egress::{lan_update, nft, on_link, verdict, Verdict, MAIL_PORTS, MINING_PORTS};
use commonty_compute_core::placement::*;
use commonty_compute_core::sites::{label, name_ok, parse, preview_label, Refused};
use std::net::IpAddr;

const MIB: u64 = 1024 * 1024;

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn a_site_label_reads_back_to_its_name_member_and_preview() {
    let l = label("blog", "david");
    let a = parse(&l).unwrap();
    assert_eq!((a.preview, a.name, a.member), (None, "blog", "david"));
    let p = preview_label(42, "blog", "david");
    let a = parse(&p).unwrap();
    assert_eq!((a.preview, a.name, a.member), (Some(42), "blog", "david"));
}

#[test]
fn a_label_that_is_not_a_site_reads_as_nothing() {
    for l in ["www", "git", "a--b--c--d", "blog--", "--david", "ab--david", "Blog--david", &format!("{}--david", "a".repeat(60))] {
        assert!(parse(l).is_none(), "{l}");
    }
}

#[test]
fn site_names_that_are_malformed_short_official_previews_or_too_long_are_refused() {
    assert_eq!(name_ok(b"blog", b"david"), Ok(()));
    assert_eq!(name_ok(b"ab", b"david"), Err(Refused::Short));
    assert_eq!(name_ok(b"my--blog", b"david"), Err(Refused::Shape));
    assert_eq!(name_ok(b"Blog", b"david"), Err(Refused::Shape));
    assert_eq!(name_ok(b"pr-12", b"david"), Err(Refused::Official));
    assert_eq!(name_ok(b"admin", b"david"), Err(Refused::Official));
    assert_eq!(name_ok("a".repeat(50).as_bytes(), b"david"), Err(Refused::Shape));
    let member = "d".repeat(25);
    assert_eq!(name_ok("a".repeat(24).as_bytes(), member.as_bytes()), Ok(()));
    assert_eq!(name_ok("a".repeat(25).as_bytes(), member.as_bytes()), Err(Refused::Long));
    assert_eq!(name_ok(b"blog", b"bad--name"), Err(Refused::Member));
    // the longest name allowed still fits a preview's label in DNS
    let mut n = 3;
    while name_ok("a".repeat(n + 1).as_bytes(), b"david").is_ok() {
        n += 1;
    }
    assert!(preview_label(9_999_999, &"a".repeat(n), "david").len() <= 63);
}

#[test]
fn my_hardware_only_never_runs_on_another_owners_box_and_a_leaving_box_takes_nothing() {
    let others = BoxFacts { ours: false, attested: true, hosts_for_others: true, leaving: false };
    let mine = BoxFacts { ours: true, attested: false, hosts_for_others: false, leaving: false };
    assert!(!may_run(Choice::MineOnly, others));
    assert!(may_run(Choice::MineOnly, mine));
    assert!(may_run(Choice::Any, others));
    assert!(!may_run(Choice::Any, BoxFacts { attested: false, ..others }));
    assert!(!may_run(Choice::Any, BoxFacts { hosts_for_others: false, ..others }));
    for b in [others, mine] {
        assert!(!may_run(Choice::Any, BoxFacts { leaving: true, ..b }));
    }
    assert!(pinned(Choice::MineOnly, mine));
    assert!(!pinned(Choice::Any, mine));
}

#[test]
fn an_owner_pins_at_most_the_percent_of_each_box() {
    let cap = Res { cpu_millis: 8000, memory: 16 * 1024 * MIB };
    let half = Res { cpu_millis: 4000, memory: 8 * 1024 * MIB };
    assert!(pin_allowed(cap, Res::default(), half, 50));
    assert!(!pin_allowed(cap, half, Res { cpu_millis: 1, memory: 0 }, 50));
    assert!(!pin_allowed(cap, Res { cpu_millis: u64::MAX, memory: 0 }, Res { cpu_millis: 1, memory: 0 }, 100));
    assert_eq!(pin_limit(cap, 250), cap);
}

#[test]
fn work_on_others_boxes_is_admitted_only_within_the_allowance() {
    let a = Allowance {
        always_on: Res { cpu_millis: 2000, memory: 4096 * MIB },
        cpu_minutes: 100,
        memory_mib_minutes: 100_000,
        at_once: Res { cpu_millis: 4000, memory: 8192 * MIB },
    };
    let one = Res { cpu_millis: 1000, memory: 1024 * MIB };
    assert!(admit(Mode::AlwaysOn, a, one, Used::default(), one));
    assert!(!admit(Mode::AlwaysOn, a, Res { cpu_millis: 1500, memory: 0 }, Used::default(), one));
    assert!(admit(Mode::Metered, a, one, Used::default(), one));
    assert!(!admit(Mode::Metered, a, one, Used { cpu_minutes: 100, memory_mib_minutes: 0 }, one));
    assert!(!admit(Mode::Metered, a, Res { cpu_millis: u64::MAX, memory: 0 }, Used::default(), one));
}

#[test]
fn a_standby_copy_and_own_hardware_cost_nothing_and_charges_never_wrap() {
    let r = Res { cpu_millis: 2000, memory: 512 * MIB };
    let start = Used { cpu_minutes: 5, memory_mib_minutes: 5 };
    assert_eq!(charge(start, r, 60, true, false), start);
    assert_eq!(charge(start, r, 60, false, true), start);
    assert_eq!(charge(start, r, 60, false, false), Used { cpu_minutes: 125, memory_mib_minutes: 5 + 512 * 60 });
    let full = Used { cpu_minutes: u64::MAX, memory_mib_minutes: u64::MAX };
    assert_eq!(charge(full, r, u64::MAX, false, false), full);
}

#[test]
fn a_chip_in_needs_access_and_never_gives_more_than_ones_own() {
    let own = Res { cpu_millis: 2000, memory: 2048 * MIB };
    let some = Res { cpu_millis: 1000, memory: 1024 * MIB };
    assert!(chip_in_allowed(true, own, some, some));
    assert!(!chip_in_allowed(false, own, Res::default(), some));
    assert!(!chip_in_allowed(true, own, own, Res { cpu_millis: 1, memory: 0 }));
    assert_eq!(kept(own, own), Res::default());
    assert_eq!(kept(some, own), Res::default());
    assert_eq!(pool(some, &[some, some]), Some(Res { cpu_millis: 3000, memory: 3072 * MIB }));
    assert_eq!(pool(Res { cpu_millis: u64::MAX, memory: 0 }, &[some]), None);
}

#[test]
fn a_hosted_vm_reaches_only_public_addresses_and_never_mail_or_mining_ports() {
    assert_eq!(verdict(ip("1.1.1.1"), 443, false), Verdict::Allowed);
    assert_eq!(verdict(ip("2606:4700::1111"), 587, false), Verdict::Allowed);
    for private in ["192.168.1.20", "10.0.0.1", "127.0.0.1", "100.64.0.1", "::1", "fd00::1", "::ffff:10.0.0.1"] {
        assert_eq!(verdict(ip(private), 443, false), Verdict::NotPublic, "{private}");
    }
    assert_eq!(verdict(ip("1.1.1.1"), 25, false), Verdict::Mail);
    assert_eq!(verdict(ip("1.1.1.1"), 3333, false), Verdict::Mining);
    assert_eq!(verdict(ip("1.1.1.1"), 443, true), Verdict::Mining);
}

#[test]
fn the_firewall_is_made_from_the_same_lists_as_the_rule() {
    let t = nft("compute", (5000, 5999));
    assert!(t.contains("meta skuid 5000-5999"));
    assert!(t.contains("10.0.0.0/8") && t.contains("192.168.0.0/16"));
    for p in MAIL_PORTS.iter().chain(MINING_PORTS.iter()) {
        assert!(t.contains(&p.to_string()));
    }
    let u = lan_update("compute", &["203.0.113.0/24".into()], &[]);
    assert!(u.contains("flush set inet compute lan6"));
    assert!(u.contains("add element inet compute lan4 { 203.0.113.0/24 }"));
}

#[test]
fn the_home_networks_are_the_routes_without_a_gateway_and_odd_routes_are_refused() {
    let r4 = r#"[{"dst":"default","gateway":"192.168.1.1"},{"dst":"203.0.113.0/24","dev":"eth0"},{"dst":"10.9.0.0/16","gateway":"10.0.0.1"},{"dst":"198.51.100.0/24","type":"unreachable"}]"#;
    let r6 = r#"[{"dst":"2001:db8:1::/64","dev":"eth0"}]"#;
    let (lan4, lan6) = on_link(r4, r6).unwrap();
    assert_eq!(lan4, vec!["203.0.113.0/24"]);
    assert_eq!(lan6, vec!["2001:db8:1::/64"]);
    assert!(on_link("not json", "[]").is_err());
    assert!(on_link(r#"[{"dst":"10.0.0.0/40"}]"#, "[]").is_err());
    assert!(on_link(r#"[{"dst":"2001:db8::/64"}]"#, "[]").is_err());
}
