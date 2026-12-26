//! Every service's actions, declared here and nowhere else. A service adds one
//! `service!` block and one line in [`ALL`]; the Settings list, the CLI, the
//! checks and the proofs read these.
//!
//! An action never adds a rung or a kind of place to the access record: it
//! names the rung its maker must hold ([`ActionDef::needs`]), and parts of a
//! thing (a folder within a folder, some branches) live in the key alone.

use commonty_accounts_core::access::{Rung, Service};

/// What a request for an action names within its thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// The thing as a whole: a key that reaches any of it may.
    Thing,
    /// One part by name: a pattern of the key must match it.
    Part,
    /// Everything whose name starts so: one pattern must cover all of it.
    Under,
}

/// Where a key may be checked. What each may learn: docs/design/limited-keys.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The member's own computer.
    Device,
    /// A box the member owns and switched on for the thing.
    OwnBox,
    /// Any box: only for keys used by proof, which leaves it no secret.
    AnyBox,
    /// A Cloudflare Worker: only by proof, and never by address.
    Worker,
}

impl Place {
    pub fn may_hold_secret(self) -> bool {
        matches!(self, Place::Device | Place::OwnBox)
    }

    pub fn sees_addresses(self) -> bool {
        matches!(self, Place::OwnBox | Place::AnyBox)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ActionDef {
    /// `service.action`, as keys name it. Never renamed or reused.
    pub id: &'static str,
    /// As Settings and the CLI say it.
    pub label: &'static str,
    /// The rung the maker must hold on the thing, now.
    pub needs: Rung,
    pub at: At,
    /// A request may store bytes, counted against the key's limit.
    pub stores: bool,
    /// It adds, alters, removes or sends: refused at "Allow reads only".
    pub writes: bool,
    /// A risky step: asked about below "Allow everything".
    pub risky: bool,
}

#[derive(Debug)]
pub struct ServiceDef {
    pub id: &'static str,
    /// What one thing of it is called, for people.
    pub thing: &'static str,
    /// The access record's service, or None for what only the member has
    /// (never shared, so the rule is that the member is one).
    pub access: Option<Service>,
    pub places: &'static [Place],
    /// A key for it is honoured. Turned on only with a conformance test
    /// (tests/registry.rs); until then every check refuses.
    pub served: bool,
    pub actions: &'static [ActionDef],
}

/// A service's actions as a type, so its code cannot ask for another's.
pub trait Actions: Copy + Eq + std::fmt::Debug + 'static {
    const SERVICE: &'static ServiceDef;
    const EACH: &'static [Self];
    fn def(self) -> &'static ActionDef;
}

/// Declares one service's actions.
#[macro_export]
macro_rules! service {
    ($(#[$m:meta])* $name:ident = $id:literal, thing $thing:literal, access $access:expr,
     places [$($place:ident),+], served $served:literal,
     { $($action:ident = $aid:literal, $label:literal, $needs:ident, $at:ident, writes $writes:literal, stores $stores:literal, risky $risky:literal;)+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($action),+ }

        impl $crate::services::Actions for $name {
            const SERVICE: &'static $crate::services::ServiceDef = &$crate::services::ServiceDef {
                id: $id,
                thing: $thing,
                access: $access,
                places: &[$($crate::services::Place::$place),+],
                served: $served,
                actions: &[$($crate::services::ActionDef {
                    id: concat!($id, ".", $aid),
                    label: $label,
                    needs: ::commonty_accounts_core::access::Rung::$needs,
                    at: $crate::services::At::$at,
                    writes: $writes,
                    stores: $stores,
                    risky: $risky,
                }),+],
            };
            const EACH: &'static [Self] = &[$($name::$action),+];
            fn def(self) -> &'static $crate::services::ActionDef {
                &Self::SERVICE.actions[self as usize]
            }
        }
    };
}

service! {
    /// Objects in a bucket, which is a Files folder. A part is a name, or a
    /// start of names followed by `*`.
    Bucket = "bucket", thing "bucket", access Some(Service::Files),
    places [Device, OwnBox], served true,
    {
        Find = "find", "Find the bucket", Read, Thing, writes false, stores false, risky false;
        List = "list", "List names", Read, Under, writes false, stores false, risky false;
        Read = "read", "Read", Read, Part, writes false, stores false, risky false;
        Add = "add", "Add new objects", Write, Part, writes true, stores true, risky false;
        Overwrite = "overwrite", "Replace objects", Write, Part, writes true, stores true, risky true;
        Delete = "delete", "Delete objects", Write, Part, writes true, stores false, risky true;
    }
}

service! {
    /// A repository. A part is a branch name without `refs/heads/`, or a start
    /// followed by `*`: changes are only to branches the key names. A pull
    /// request is opened from a branch; a merge (the merge queue too) lands on one,
    /// and a check or an approval is for one. A review that does not approve is
    /// a comment.
    Repository = "repo", thing "repository", access Some(Service::Git),
    places [Device, OwnBox], served true,
    {
        Fetch = "fetch", "Clone and fetch", Read, Thing, writes false, stores false, risky false;
        Comment = "comment", "Comment", Comment, Thing, writes true, stores false, risky false;
        CreateBranch = "create-branch", "Create branches", Write, Part, writes true, stores true, risky false;
        Push = "push", "Push", Write, Part, writes true, stores true, risky false;
        ForcePush = "force-push", "Force-push", Write, Part, writes true, stores true, risky true;
        DeleteBranch = "delete-branch", "Delete branches", Write, Part, writes true, stores false, risky true;
        OpenPull = "open-pull", "Open pull requests", Comment, Part, writes true, stores false, risky false;
        Merge = "merge", "Merge pull requests", Write, Part, writes true, stores true, risky true;
        SetCheck = "set-check", "Set checks on commits", Write, Part, writes true, stores false, risky true;
        Edit = "edit", "Edit and close pull requests and issues", Comment, Thing, writes true, stores false, risky false;
        Approve = "approve", "Approve pull requests", Comment, Part, writes true, stores false, risky true;
        Release = "release", "Make releases", Write, Thing, writes true, stores true, risky true;
        Package = "package", "Publish and delete packages", Write, Thing, writes true, stores true, risky true;
        Workflow = "workflow", "Change workflows", Write, Thing, writes true, stores true, risky true;
    }
}

service! {
    /// What a TV was given to play (docs/design/tv.md). The thing is the TV's
    /// shelf; a part is a file of the shelf, or `pieces/` and the stored
    /// object a video is in. Never by a secret: a TV proves its own key.
    Tv = "tv", thing "TV", access None,
    places [AnyBox], served true,
    {
        Play = "play", "Play what it was given", Read, Part, writes false, stores false, risky false;
        Note = "note", "Say where a film was stopped", Read, Thing, writes true, stores true, risky false;
    }
}

/// Every declared service.
pub const ALL: &[&ServiceDef] = &[Bucket::SERVICE, Repository::SERVICE, Tv::SERVICE];

pub fn service(id: &str) -> Option<&'static ServiceDef> {
    ALL.iter().copied().find(|s| s.id == id)
}

/// The action a key's text names, and its service.
pub fn action(id: &str) -> Option<(&'static ServiceDef, &'static ActionDef)> {
    ALL.iter().find_map(|s| s.actions.iter().find(|a| a.id == id).map(|a| (*s, a)))
}
