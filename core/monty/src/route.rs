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
