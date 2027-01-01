// The networks, from what the signed records say (checked before they reach
// here, `book`): who is a member or a guest now (the users log), each
// account's devices (its chain's newest link), what each member and
// organisation runs and on which box (the controller's placements), each
// organisation's access record, each game server's invite list and the guests
// ledger. Every node computes the same networks from the same records, and
// a refresh replaces them whole.
//
// - A member's own network: their devices, and everything they run.
// - An organisation's: everything it runs, and the devices of everyone whose
//   rung on the ladder is Write or above (members, admins, owners).
// - A game server's: the server, and the devices of everyone who may join it
//   (games' `place`: owner, managers, invited members, the guests the ledger
//   lets reach it), each of whom reaches the server and nobody else.

use crate::addr::{label, valid_name, NetId};
use crate::rules::{Entry, Kind, Network, Role};
use commonty_accounts_core::access::{self, Access, Rung, Where};
use commonty_accounts_guests::Guests;
use commonty_accounts_guests::access::{may, place, AccountKind, Action, Place};
use commonty_transport::NodeKey;
use std::collections::BTreeMap;

pub type Key = [u8; 32];

#[derive(Clone, Debug)]
pub struct Person {
    pub account: Key,
    pub name: String,
    pub guest: bool,
    /// (name, key) from the newest link of the account's chain
    pub devices: Vec<(String, NodeKey)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostedKind {
    Computer,
    Site,
    Database,
    GameServer,
}

#[derive(Clone, Debug)]
pub struct Hosted {
    /// a member's account or an organisation's key
    pub owner: Key,
    /// `mybox`, `blog`, `db.blog`
    pub name: String,
    pub kind: HostedKind,
    /// the box it runs on now
    pub carrier: NodeKey,
    /// a game server's thing, as invites and grants name it
    pub thing: String,
}

#[derive(Clone, Debug)]
pub struct Org {
    pub key: Key,
    /// the member who founded it, by the names log
    pub founder: Key,
    /// its access record's id
    pub record: Key,
    pub name: String,
    pub access: Access,
}

/// A game server's record: who manages it and which members it invited.
#[derive(Clone, Debug, Default)]
pub struct Server {
    pub thing: String,
    pub managers: Vec<Key>,
    pub invited: Vec<Key>,
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// the users log's live accounts: members and guests; nobody removed
    pub people: Vec<Person>,
    pub orgs: Vec<Org>,
    pub hosted: Vec<Hosted>,
    pub servers: Vec<Server>,
    pub guests: Guests,
    /// what the boxes whose lists this node goes by may reach in their homes
    /// (home.rs), each with the device key that signed it
    pub homes: Vec<(Key, crate::home::List)>,
    /// by (account, device key): the key that carries the device on its
    /// owner's networks in place of its own (netkey.rs)
    pub net_keys: BTreeMap<(Key, Key), NodeKey>,
}

/// The rung on an organisation's network.
pub const ORG_RUNG: Rung = Rung::Write;

// `by`: the network keys that count here. None on what an organisation owns:
// there a device is carried by its own key alone, so its part in it ends at a
// lock, whatever runs on the device
fn devices<'a>(p: &'a Person, role: Role, by: Option<&'a BTreeMap<(Key, Key), NodeKey>>) -> impl Iterator<Item = Entry> + 'a {
    let owner = label(&p.name);
    p.devices.iter().filter(|(n, _)| !label(n).is_empty()).map(move |(n, k)| Entry {
        name: label(n),
        owner: owner.clone(),
        carrier: by.and_then(|b| b.get(&(p.account, k.0))).copied().unwrap_or(*k),
        device: Some(*k),
        role,
        hosted: false,
    })
}

fn hosted(h: &Hosted, owner: &str, role: Role) -> Entry {
    Entry { name: h.name.clone(), owner: owner.to_string(), carrier: h.carrier, device: None, role, hosted: true }
}

fn owner_label(f: &Facts, k: &Key) -> Option<String> {
    f.people
        .iter()
        .find(|p| &p.account == k && !p.guest)
        .map(|p| label(&p.name))
        .or_else(|| f.orgs.iter().find(|o| &o.key == k && !o.access.closed).map(|o| label(&o.name)))
        .filter(|l| !l.is_empty())
}

/// A person's place at a game server (games.md, Guests; commonty-games-core
/// access): its owner; a manager its invite list names, or one with Manage
/// over the owning organisation; a member it invited, or one with Read over
/// the organisation; a guest by a grant from someone who may still invite
/// to it.
pub fn place_at(f: &Facts, h: &Hosted, p: &Person) -> Place {
    let empty = Server::default();
    let s = f.servers.iter().find(|s| s.thing == h.thing).unwrap_or(&empty);
    let org = f.orgs.iter().find(|o| o.key == h.owner);
    let kind = if p.guest { AccountKind::Guest } else { AccountKind::Person };
    let is_owner = p.account == h.owner;
    let manages = s.managers.contains(&p.account) || org.is_some_and(|o| access::allows(&o.access, &p.account, &Where::Everything, Rung::Manage));
    let invited = if p.guest {
        // the ledger's grant, made by someone who may still invite to this
        // server: its owner, a manager its invite list names, or one the
        // owning organisation lets manage it, a member the log still holds
        // (whatever the ledger says)
        f.guests.grants.iter().any(|g| {
            g.guest == p.account
                && g.thing == h.thing
                && f.people.iter().any(|m| m.account == g.by && !m.guest)
                && (g.by == h.owner
                    || s.managers.contains(&g.by)
                    || org.is_some_and(|o| access::allows(&o.access, &g.by, &Where::Everything, Rung::Manage)))
        })
    } else {
        s.invited.contains(&p.account) || org.is_some_and(|o| access::allows(&o.access, &p.account, &Where::Everything, Rung::Read))
    };
    place(kind, is_owner, manages, invited)
}

/// The place, at the game server `carrier` runs as `node` (`name.owner`),
/// of whoever holds the device key `device`: Nobody when the records know
/// no such server there or no such device.
pub fn game_place(f: &Facts, carrier: &NodeKey, node: &str, device: &NodeKey) -> Place {
    let Some(h) = f.hosted.iter().find(|h| {
        h.kind == HostedKind::GameServer
            && h.carrier == *carrier
            && valid_name(&h.name)
            && owner_label(f, &h.owner).is_some_and(|o| format!("{}.{o}", h.name) == node)
    }) else {
        return Place::Nobody;
    };
    let Some(p) = f.people.iter().find(|p| p.devices.iter().any(|(n, k)| k == device && !label(n).is_empty())) else {
        return Place::Nobody;
    };
    place_at(f, h, p)
}

pub fn networks(f: &Facts) -> Vec<Network> {
    let mut out = vec![];
    let things: Vec<&Hosted> = f.hosted.iter().filter(|h| valid_name(&h.name)).collect();
    let owner_label = |k: &Key| owner_label(f, k);
    for p in f.people.iter().filter(|p| !p.guest) {
        let me = label(&p.name);
        if me.is_empty() {
            continue;
        }
        let mut nodes: Vec<Entry> = devices(p, Role::Full, Some(&f.net_keys)).collect();
        nodes.extend(things.iter().filter(|h| h.owner == p.account).map(|h| hosted(h, &me, Role::Full)));
        // only by the word of a device the account lists now
        for (by, l) in &f.homes {
            if l.account() == Some(p.account) && p.devices.iter().any(|(_, k)| k.0 == *by) {
                nodes.extend(l.entries(&me));
            }
        }
        out.push(Network::new(NetId::of("member", &p.account), Kind::Member, &me, nodes));
    }
    for o in f.orgs.iter().filter(|o| !o.access.closed) {
        let me = label(&o.name);
        if me.is_empty() {
            continue;
        }
        let mut nodes: Vec<Entry> = things.iter().filter(|h| h.owner == o.key).map(|h| hosted(h, &me, Role::Full)).collect();
        for p in f.people.iter().filter(|p| !p.guest) {
            if access::allows(&o.access, &p.account, &Where::Everything, ORG_RUNG) {
                nodes.extend(devices(p, Role::Full, None));
            }
        }
        out.push(Network::new(NetId::of("org", &o.key), Kind::Org, &me, nodes));
    }
    for h in things.iter().filter(|h| h.kind == HostedKind::GameServer) {
        let Some(me) = owner_label(&h.owner) else { continue };
        let mut nodes = vec![hosted(h, &me, Role::Hub)];
        let by = f.people.iter().any(|p| p.account == h.owner && !p.guest).then_some(&f.net_keys);
        for p in &f.people {
            if may(place_at(f, h, p), Action::Join) {
                nodes.extend(devices(p, Role::Spoke, by));
            }
        }
        out.push(Network::new(NetId::of("game", h.thing.as_bytes()), Kind::Game, &me, nodes));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::may as may_send;
    use commonty_accounts_guests::{Grant, Guest};

    fn person(n: u8, name: &str, guest: bool) -> Person {
        Person { account: [n; 32], name: name.into(), guest, devices: vec![("Phone".into(), NodeKey([n + 100; 32]))] }
    }

    fn facts() -> Facts {
        Facts {
            people: vec![person(1, "alice", false), person(2, "bob", false), person(3, "gus", true), person(4, "gil", true)],
            hosted: vec![
                Hosted { owner: [1; 32], name: "blog".into(), kind: HostedKind::Site, carrier: NodeKey([50; 32]), thing: String::new() },
                Hosted { owner: [1; 32], name: "db.blog".into(), kind: HostedKind::Database, carrier: NodeKey([50; 32]), thing: String::new() },
                Hosted { owner: [1; 32], name: "craft".into(), kind: HostedKind::GameServer, carrier: NodeKey([51; 32]), thing: commonty_accounts_guests::game_thing(&[1; 32], "craft") },
            ],
            guests: Guests {
                guests: vec![Guest { key: [3; 32], name: "gus".into(), joined: 0 }, Guest { key: [4; 32], name: "gil".into(), joined: 0 }],
                grants: vec![Grant { guest: [3; 32], thing: commonty_accounts_guests::game_thing(&[1; 32], "craft"), by: [1; 32], at: 0 }],
                invites: vec![],
                now: 0,
            },
            ..Facts::default()
        }
    }

    #[test]
    fn member_networks_and_the_game_network() {
        let nets = networks(&facts());
        let alice = nets.iter().find(|n| n.id == NetId::of("member", &[1; 32])).unwrap();
        let names: Vec<String> = alice.nodes.iter().map(|n| n.name.clone()).collect();
        assert!(names.contains(&"phone".into()) && names.contains(&"db.blog".into()) && names.contains(&"craft".into()));
        assert!(!alice.carries(&NodeKey([102; 32])), "bob's phone is not on alice's network");
        let game = nets.iter().find(|n| n.kind == Kind::Game).unwrap();
        // alice and her invited guest gus; not bob, not gil
        let carriers: Vec<NodeKey> = game.nodes.iter().map(|n| n.carrier).collect();
        assert!(carriers.contains(&NodeKey([101; 32])) && carriers.contains(&NodeKey([103; 32])));
        assert!(!carriers.contains(&NodeKey([102; 32])) && !carriers.contains(&NodeKey([104; 32])));
        let gus = game.nodes.iter().position(|n| n.carrier == NodeKey([103; 32])).unwrap();
        let al = game.nodes.iter().position(|n| n.carrier == NodeKey([101; 32])).unwrap();
        let srv = game.nodes.iter().position(|n| n.name == "craft").unwrap();
        assert!(may_send(game, gus, srv) && !may_send(game, gus, al));
        // guests have no network of their own
        assert!(!nets.iter().any(|n| n.id == NetId::of("member", &[3; 32])));
    }

    #[test]
    fn removed_and_revoked_are_gone() {
        let mut f = facts();
        f.people.retain(|p| p.account != [2; 32]);
        f.guests.grants.clear();
        let nets = networks(&f);
        assert!(!nets.iter().any(|n| n.carries(&NodeKey([102; 32]))));
        assert!(!nets.iter().any(|n| n.carries(&NodeKey([103; 32]))));
    }

    #[test]
    fn a_grant_counts_only_from_who_may_invite() {
        let craft = commonty_accounts_guests::game_thing(&[1; 32], "craft");
        let on = |f: &Facts| networks(f).iter().find(|n| n.kind == Kind::Game).unwrap().carries(&NodeKey([104; 32]));
        // bob grants gil alice's server: bob manages nothing of it
        let mut f = facts();
        f.guests.grants.push(Grant { guest: [4; 32], thing: craft.clone(), by: [2; 32], at: 0 });
        assert!(!on(&f));
        // once her invite list names bob a manager, his grant counts
        f.servers.push(Server { thing: craft.clone(), managers: vec![[2; 32]], invited: vec![] });
        assert!(on(&f));
        // and not once bob is gone from the log
        f.people.retain(|p| p.account != [2; 32]);
        assert!(!on(&f));
    }

    #[test]
    fn an_invited_member_joins_the_server_and_no_one_else() {
        let craft = commonty_accounts_guests::game_thing(&[1; 32], "craft");
        let mut f = facts();
        let game = |f: &Facts| networks(f).into_iter().find(|n| n.kind == Kind::Game).unwrap();
        assert!(!game(&f).carries(&NodeKey([102; 32])));
        f.servers.push(Server { thing: craft, managers: vec![], invited: vec![[2; 32]] });
        let g = game(&f);
        let bob = g.nodes.iter().position(|n| n.carrier == NodeKey([102; 32])).unwrap();
        let al = g.nodes.iter().position(|n| n.carrier == NodeKey([101; 32])).unwrap();
        let srv = g.nodes.iter().position(|n| n.name == "craft").unwrap();
        assert!(may_send(&g, bob, srv) && !may_send(&g, bob, al));
    }

    // An organisation's game server: everyone its ladder gives Read joins
    // (a member's devices on the game network), nobody outside it does
    #[test]
    fn an_orgs_read_joins_its_game_server() {
        use commonty_accounts_core::access::{act, new_access, Kind as AKind, Op};
        use commonty_accounts_core::org::Role as ORole;
        let mut a = new_access([1; 32], AKind::Work, 0);
        act(&mut a, &[1; 32], &Op::Add([5; 32], ORole::Guest), 1, &[]).unwrap();
        let mut f = facts();
        f.people.push(person(5, "olga", false));
        f.orgs.push(Org { key: [9; 32], founder: [1; 32], record: [8; 32], name: "Acme".into(), access: a });
        let arena = commonty_accounts_guests::game_thing(&[9; 32], "arena");
        f.hosted.push(Hosted { owner: [9; 32], name: "arena".into(), kind: HostedKind::GameServer, carrier: NodeKey([53; 32]), thing: arena.clone() });
        let nets = networks(&f);
        let g = nets.iter().find(|n| n.id == NetId::of("game", arena.as_bytes())).unwrap();
        assert!(g.carries(&NodeKey([105; 32])) && g.carries(&NodeKey([101; 32])));
        assert!(!g.carries(&NodeKey([102; 32])) && !g.carries(&NodeKey([103; 32])));
    }

    #[test]
    fn org_members_by_the_ladder() {
        use commonty_accounts_core::access::{act, new_access, Kind as AKind, Op};
        use commonty_accounts_core::org::Role as ORole;
        let mut a = new_access([1; 32], AKind::Work, 0);
        act(&mut a, &[1; 32], &Op::Add([2; 32], ORole::Member), 1, &[]).unwrap();
        act(&mut a, &[1; 32], &Op::Add([5; 32], ORole::Guest), 1, &[]).unwrap();
        let mut f = facts();
        f.people.push(person(5, "olga", false));
        f.orgs.push(Org { key: [9; 32], founder: [1; 32], record: [8; 32], name: "Acme".into(), access: a });
        f.hosted.push(Hosted { owner: [9; 32], name: "ci".into(), kind: HostedKind::Computer, carrier: NodeKey([52; 32]), thing: String::new() });
        let nets = networks(&f);
        let org = nets.iter().find(|n| n.kind == Kind::Org).unwrap();
        assert_eq!(org.label, "acme");
        assert!(org.carries(&NodeKey([101; 32])) && org.carries(&NodeKey([102; 32])) && org.carries(&NodeKey([52; 32])));
        assert!(!org.carries(&NodeKey([105; 32])), "an organisation's guest role is under Write");
    }

    #[test]
    fn a_devices_place_at_a_game_server_here() {
        let craft = commonty_accounts_guests::game_thing(&[1; 32], "craft");
        let box_ = NodeKey([51; 32]);
        let at = |f: &Facts, dev: u8| game_place(f, &box_, "craft.alice", &NodeKey([dev; 32]));
        let mut f = facts();
        assert_eq!(at(&f, 101), Place::Owner);
        assert_eq!(at(&f, 103), Place::Guest, "gus, by alice's grant");
        assert_eq!(at(&f, 104), Place::Nobody, "gil was never invited");
        assert_eq!(at(&f, 102), Place::Nobody, "bob, not yet");
        assert_eq!(game_place(&f, &NodeKey([50; 32]), "craft.alice", &NodeKey([101; 32])), Place::Nobody, "a server on another box");
        assert_eq!(game_place(&f, &box_, "blog.alice", &NodeKey([101; 32])), Place::Nobody, "not a game server");
        assert_eq!(game_place(&f, &box_, "craft.bob", &NodeKey([101; 32])), Place::Nobody);
        f.servers.push(Server { thing: craft.clone(), managers: vec![], invited: vec![[2; 32]] });
        assert_eq!(at(&f, 102), Place::Player);
        f.servers[0].managers.push([2; 32]);
        assert_eq!(at(&f, 102), Place::Manager);
        // an organisation's server: Manage over it manages, Read plays
        use commonty_accounts_core::access::{act, new_access, Kind as AKind, Op};
        use commonty_accounts_core::org::Role as ORole;
        let mut a = new_access([1; 32], AKind::Work, 0);
        act(&mut a, &[1; 32], &Op::Add([2; 32], ORole::Member), 1, &[]).unwrap();
        let mut f = facts();
        f.orgs.push(Org { key: [9; 32], founder: [1; 32], record: [8; 32], name: "Acme".into(), access: a });
        let arena = commonty_accounts_guests::game_thing(&[9; 32], "arena");
        f.hosted.push(Hosted { owner: [9; 32], name: "arena".into(), kind: HostedKind::GameServer, carrier: box_, thing: arena });
        let at = |dev: u8| game_place(&f, &box_, "arena.acme", &NodeKey([dev; 32]));
        assert_eq!(at(101), Place::Manager);
        assert_eq!(at(102), Place::Player);
        assert_eq!(at(103), Place::Nobody, "a guest of alice's other server");
    }
}
