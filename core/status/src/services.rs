//! The services, their operations and their errors. A new service is a new row
//! of `services!`: the matches it generates make everything that must know of
//! it (`Service::ALL`, the pages' words, the collector) fail to build or test
//! until it does.

use serde::{Deserialize, Serialize};

/// How a service is
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Working,
    Slow,
    Down,
}

/// What an error means for members
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Slow,
    Down,
}

impl From<Level> for State {
    fn from(l: Level) -> State {
        match l {
            Level::Slow => State::Slow,
            Level::Down => State::Down,
        }
    }
}

/// A service's own operations, and its own kinds of error
pub trait Kinds: 'static {
    type Op: Copy + Eq + Ord + Serialize + for<'a> Deserialize<'a> + std::fmt::Debug + 'static;
    type Own: Copy + Eq + Ord + Serialize + for<'a> Deserialize<'a> + std::fmt::Debug + 'static;
    const SERVICE: Service;
    const OPS: &'static [Self::Op];
    const OWN: &'static [Self::Own];
    /// the subject of the sentence members read: "Uploads are failing"
    fn noun(op: Self::Op) -> (&'static str, bool);
    /// the one place an error of this service's own is given its meaning
    fn meaning(own: Self::Own) -> (Level, &'static [Self::Op]);
}

macro_rules! services {
    ($(
        $svc:ident($module:ident) $name:literal {
            ops { $($op:ident $noun:literal $plural:literal),+ }
            errors { $($err:ident => $level:ident [$($eop:ident),+]),* }
        }
    )+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum Service { $($svc),+ }

        impl Service {
            pub const ALL: &'static [Service] = &[$(Service::$svc),+];
            pub fn name(self) -> &'static str {
                match self { $(Service::$svc => $name),+ }
            }
        }

        $(
            pub mod $module {
                use super::*;
                #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
                #[serde(rename_all = "kebab-case")]
                pub enum Op { $($op),+ }
                #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
                #[serde(rename_all = "kebab-case")]
                pub enum Own { $($err),* }
                pub struct Svc;
                impl Kinds for Svc {
                    type Op = Op;
                    type Own = Own;
                    const SERVICE: Service = Service::$svc;
                    const OPS: &'static [Op] = &[$(Op::$op),+];
                    const OWN: &'static [Own] = &[$(Own::$err),*];
                    fn noun(op: Op) -> (&'static str, bool) {
                        match op { $(Op::$op => ($noun, $plural == "are")),+ }
                    }
                    #[allow(unused_imports)]
                    fn meaning(own: Own) -> (Level, &'static [Op]) {
                        use Op::*;
                        match own { $(Own::$err => (Level::$level, &[$($eop),+])),* }
                    }
                }
            }
        )+

    };
}

services! {
    SignIn(sign_in) "Sign-in" {
        ops { SignIn "Sign-ins" "are", AccountChanges "Account changes" "are" }
        errors {
            DatabaseUnreachable => Down [SignIn, AccountChanges],
            SigningFailed => Down [SignIn, AccountChanges]
        }
    }
    Files(files) "Files" {
        ops { Upload "Uploads" "are", Download "Downloads" "are" }
        errors {
            DatabaseUnreachable => Down [Upload, Download],
            StorageFull => Down [Upload],
            CheckPieceFailed => Down [Upload, Download],
            TooFewBoxes => Down [Upload, Download],
            BoxesDisputed => Slow [Upload, Download]
        }
    }
    Photos(photos) "Photos" {
        ops { Upload "Uploads" "are", View "Viewing photos" "is" }
        errors {
            DatabaseUnreachable => Down [Upload, View],
            StorageFull => Down [Upload],
            CheckPieceFailed => Down [Upload, View],
            TooFewBoxes => Down [Upload, View],
            BoxesDisputed => Slow [Upload, View]
        }
    }
    Movies(movies) "Movies" {
        ops { Play "Playing films" "is", Download "Film downloads" "are" }
        errors {
            FilmServiceStopped => Down [Play],
            CheckPieceFailed => Down [Play, Download],
            TooFewBoxes => Down [Play, Download],
            BoxesDisputed => Slow [Play, Download]
        }
    }
    Mail(mail) "Mail" {
        ops { Send "Sending mail" "is", Receive "Receiving mail" "is" }
        errors {
            DatabaseUnreachable => Down [Send, Receive],
            QueueStuck => Slow [Receive]
        }
    }
    Git(git) "Git" {
        ops { Fetch "Fetching code" "is", Push "Pushing code" "is" }
        errors {
            DatabaseUnreachable => Down [Fetch, Push],
            RepositoryUnreachable => Down [Fetch],
            CertificateExpired => Down [Fetch, Push]
        }
    }
    Network(network) "App network" {
        ops { Connect "Connecting your devices" "is" }
        errors {
            DatabaseUnreachable => Down [Connect],
            TooFewBoxes => Down [Connect],
            BoxesDisputed => Slow [Connect],
            CertificateExpired => Down [Connect]
        }
    }
    Computers(computers) "Computers and games" {
        ops { Start "Starting computers and game servers" "is", Connect "Reaching computers and game servers" "is" }
        errors {
            DatabaseUnreachable => Down [Start],
            ComputeStopped => Down [Start, Connect],
            TooFewBoxes => Down [Start],
            BoxesDisputed => Slow [Connect]
        }
    }
    Website(website) "Website and downloads" {
        ops { Pages "The website" "is", Download "App downloads" "are" }
        errors {
            PageMissing => Down [Pages],
            ReleaseIndexUnreachable => Down [Download],
            CertificateExpired => Down [Pages, Download]
        }
    }
    Status(status) "Status page" {
        ops { Listen "Status updates" "are" }
        errors { CollectorStopped => Down [Listen] }
    }
}

/// The same code for whichever service `s` is. A service without its arm here
/// does not build (the match is over every variant)
#[macro_export]
macro_rules! with_service {
    ($s:expr, $k:ident => $body:expr) => {
        match $s {
            $crate::Service::SignIn => { type $k = $crate::sign_in::Svc; $body }
            $crate::Service::Files => { type $k = $crate::files::Svc; $body }
            $crate::Service::Photos => { type $k = $crate::photos::Svc; $body }
            $crate::Service::Movies => { type $k = $crate::movies::Svc; $body }
            $crate::Service::Mail => { type $k = $crate::mail::Svc; $body }
            $crate::Service::Git => { type $k = $crate::git::Svc; $body }
            $crate::Service::Network => { type $k = $crate::network::Svc; $body }
            $crate::Service::Computers => { type $k = $crate::computers::Svc; $body }
            $crate::Service::Website => { type $k = $crate::website::Svc; $body }
            $crate::Service::Status => { type $k = $crate::status::Svc; $body }
        }
    };
}
