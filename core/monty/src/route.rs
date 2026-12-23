//! The router rule for the decision task (monty.md, Where the decision model
//! runs; Threats 7). The decision prompt holds the screen, item titles and
//! memory: it runs on this device, a helper, or the member's own box, and
//! nowhere else, checked by label after a route is chosen and before anything
//! is sent. ai.md's router (not yet landed) calls `route_allowed`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Device,
    Helper,
    OwnBox,
    FamilyBox,
    CommunityBox,
    Provider,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Decision,
    Screen,
    Items,
    Memory,
    Task,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RouteSettings {
    /// "My devices only": devices and helpers, no box
    pub my_devices_only: bool,
}

/// Which routes may run a decision prompt (every label of it).
pub fn route_allowed(r: Route, s: &RouteSettings) -> bool {
    match r {
        Route::Device | Route::Helper => true,
        Route::OwnBox => !s.my_devices_only,
        Route::FamilyBox | Route::CommunityBox | Route::Provider => false,
    }
}

/// Whether a passage with this label may go on this route at all. The
/// decision-bound labels follow `route_allowed`; the router's own ticks decide
/// the rest (memory ticks, per-service ticks) and are checked by the caller.
pub fn label_allowed(l: Label, r: Route, s: &RouteSettings) -> bool {
    match l {
        Label::Decision | Label::Screen | Label::Items | Label::Memory => route_allowed(r, s),
        Label::Task => true,
    }
}

/// The first route in the order of the doc that is offered and allowed:
/// device if it can meet the budget, else a helper, else the member's box.
pub fn choose(offered: &[(Route, bool)], s: &RouteSettings) -> Option<Route> {
    for want in [Route::Device, Route::Helper, Route::OwnBox] {
        if let Some((r, _)) = offered.iter().find(|(r, meets)| *r == want && *meets && route_allowed(*r, s)) {
            return Some(*r);
        }
    }
    None
}

/// More power than this device has: any Monty interaction may fall back to a
/// box, on the routes the member allows (David 2026-12-21). A helper first,
/// then the member's own box; never a family box, a community box or a
/// provider for a decision. `offered` are the routes that are up.
pub fn more_power(offered: &[Route], s: &RouteSettings) -> Option<Route> {
    [Route::Helper, Route::OwnBox].into_iter().find(|r| offered.contains(r) && route_allowed(*r, s))
}

/// The size of decision model a device runs resident: a weak phone runs the
/// small one locally (and may fall back to a box); a computer with a GPU the
/// better one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Phone,
    CpuComputer,
    GpuComputer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Small,
    Better,
}

pub fn tier(c: Class) -> Tier {
    match c {
        Class::Phone | Class::CpuComputer => Tier::Small,
        Class::GpuComputer => Tier::Better,
    }
}

/// A model may write item descriptions in the background on any route the
/// member allows (David 2026-12-21): the member's ticks decide, and the
/// result stays on the device, sealed.
pub fn describer_allowed(r: Route, ticks: &crate::memory::MemoryTicks) -> bool {
    ticks.allows(r)
}
