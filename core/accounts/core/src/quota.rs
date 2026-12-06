//! Checked quota arithmetic; signatures, token uniqueness, current membership
//! and atomic persistence are enforced by the authority around these rules.
pub const MONTHLY_MINUTES: u64 = 1000;
pub const MAX_RUNTIME: u64 = 7 * 24 * 60;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mint { pub sequence: u64, pub issued: u64 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused { Sequence, Capacity, Overflow, Amount, AlreadyFinal }

pub fn mint(old: Mint, sequence: u64, count: u64) -> Result<Mint, Refused> {
    if count == 0 || count > 32 { return Err(Refused::Amount); }
    let next = match old.sequence.checked_add(1) { Some(n) => n, None => return Err(Refused::Overflow) };
    if sequence != next { return Err(Refused::Sequence); }
    let issued = match old.issued.checked_add(count) { Some(n) => n, None => return Err(Refused::Overflow) };
    if issued > MONTHLY_MINUTES { return Err(Refused::Capacity); }
    Ok(Mint { sequence, issued })
}
pub fn refund(reserved: u64, charged: u64, already_final: bool) -> Result<u64, Refused> {
    if already_final { return Err(Refused::AlreadyFinal); }
    if reserved == 0 || reserved > MAX_RUNTIME || charged > reserved { return Err(Refused::Amount); }
    match reserved.checked_sub(charged) { Some(n) => Ok(n), None => Err(Refused::Overflow) }
}

/// UTC Gregorian calendar month, encoded as year*12+(month-1). Civil-date
/// decomposition uses complete 400-year eras, so it is bounded even at u64
/// seconds. Every intermediate follows checked arithmetic.
pub fn month(seconds: u64) -> Option<u64> {
    let days = (seconds / 86400).checked_add(719468)?;
    let era = days / 146097;
    let day = days.checked_sub(era.checked_mul(146097)?)?;
    let year_of_era = day.checked_sub(day / 1460)?.checked_add(day / 36524)?.checked_sub(day / 146096)? / 365;
    let mut year = year_of_era.checked_add(era.checked_mul(400)?)?;
    let day_of_year = day.checked_sub(year_of_era.checked_mul(365)?.checked_add(year_of_era / 4)?.checked_sub(year_of_era / 100)?)?;
    let march_month = day_of_year.checked_mul(5)?.checked_add(2)? / 153;
    let month = if march_month < 10 { march_month.checked_add(3)? } else { march_month.checked_sub(9)? };
    if month <= 2 { year = year.checked_add(1)?; }
    year.checked_mul(12)?.checked_add(month.checked_sub(1)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn monthly_bound_sequence_and_refund_are_exact() {
        let mut state = Mint { sequence: 0, issued: 0 };
        for seq in 1..=31 { state = mint(state, seq, 32).unwrap(); }
        state = mint(state, 32, 8).unwrap(); assert_eq!(state.issued, 1000);
        assert_eq!(mint(state, 33, 1), Err(Refused::Capacity));
        assert_eq!(mint(state, 32, 1), Err(Refused::Sequence));
        assert_eq!(refund(60, 7, false), Ok(53)); assert_eq!(refund(60, 7, true), Err(Refused::AlreadyFinal));
        assert_eq!(refund(60, 61, false), Err(Refused::Amount));
    }
    #[test] fn calendar_month_is_utc_and_handles_leap_days_and_maximum() {
        assert_eq!(month(0), Some(1970 * 12));
        assert_eq!(month(1709251199), Some(2024 * 12 + 1));
        assert_eq!(month(1709251200), Some(2024 * 12 + 2));
        assert_eq!(month(1735689600), Some(2025 * 12));
        assert!(month(u64::MAX).is_some());
    }
}
