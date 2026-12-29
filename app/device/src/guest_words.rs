//! A guest link's refusals in plain words, for signing up with one (account.rs)
//! and for the guests' own steps (commonty-app-games' guests.rs)
pub const LINK_GONE: &str = "That link was used already or taken back: ask for a new one";
pub const LINK_OLD: &str = "That link has expired: ask for a new one";

pub const SERVER_FULL: &str = "That server has as many guests as it can take. Its owner can remove one to make room";

/// A refusal of the users Worker in plain words (its own are the rules'
/// names, `refused: NoInvite`)
pub fn plain(e: String) -> String {
    let says = |w: &str| e.contains(w);
    if says("NameHeld") || says("HeldByOther") || says("refused: Held") {
        "That username is taken: pick another".into()
    } else if says("Expired") {
        LINK_OLD.into()
    } else if says("NoInvite") || says("NotInvited") || says("HasAccount") || says("TokenInUse") || says("BadProof") {
        LINK_GONE.into()
    } else if says("ServerFull") {
        SERVER_FULL.into()
    } else if says("(429)") || says("too many guest sign-ups") || says("TooMany") {
        "Too many sign-ups just now: wait a while and try again".into()
    } else if says("IsMember") {
        "Members join a server from its owner's invite, not a guest link".into()
    } else if says("NotManager") || says("NotMember") {
        "Only the server's owner and managers invite guests".into()
    } else if says("BadName") {
        "That username is 2 to 39 lowercase letters, numbers and single hyphens".into()
    } else {
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_read_in_plain_words() {
        assert_eq!(plain("the users service refused (409): refused: NoInvite".into()), LINK_GONE);
        assert_eq!(plain("the users service refused (409): refused: Expired".into()), LINK_OLD);
        assert!(plain("the users service refused (409): refused: NameHeld".into()).contains("taken"));
        assert!(plain("the users service refused (429): too many guest sign-ups: wait a while and try again".into()).contains("Too many"));
        assert_eq!(plain("the users service refused (409): refused: ServerFull".into()), SERVER_FULL);
        assert_eq!(plain("no route".into()), "no route");
    }
}
