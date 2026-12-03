# Accounts: decisions taken while building

## Names log (core/src/log.rs)

- Limits (security review, 2026-12-03): an account renames at most once per
  30 days of log time (`RENAME_GAP`) and holds at most 5 old names
  (`MAX_OLD_NAMES`), so at most 6 names; beyond that a rename is refused and no
  old name is ever freed (a freed name could be taken to impersonate). A member
  has at most 5 open invite requests (`MAX_OPEN_REQUESTS`); an admin declines
  them (`DeclineRequest`) and an invite answers them.
- Log time: entries carry `at`, stamped by the Worker when it takes the entry
  in (the signer cannot know it, so it is not signed; the hash chain covers
  it). It is untrusted but monotone: an entry earlier than the previous one is
  refused (`Stale`). A lying Worker can at most let one account's own signed
  renames come sooner; it still cannot rename anyone without their signature.
