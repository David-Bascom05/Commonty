# The scheduled restore test

Each day GitHub brings the [test account](test-account.md) back from the live
boxes, on a machine that holds nothing but its recovery key, and compares
every file and older version with its recorded hash
(`.github/workflows/restore-test.yml`; what is checked and what is not:
[storage](../design/storage.md#testing-a-restore)). It only reads.

A run is green only when all of it came back and nothing is wrong. Anything
else is a red run and an issue, `The restore test failed`, which mails the
admins; later failures are added to the same issue. No run is tried again
until it passes: read what it says first. "NOT TESTED" with a reason means no
restore was made, which is also a failure.

## Set up

David does this once, never an agent, and last: after `live.sh signup` and then
`live.sh reset` ended with every check passed ([the order](test-account.md#declaring-ending-and-removing-it)).
Sign-up writes the recovery key before it is done, so the file alone does not
mean there is an account. Setting the key switches the daily test on; until
then it reaches no live service.

The environment first, so the key is never readable from another branch:

```
R=repos/David-Bascom05/Commonty/environments/restore-test
gh api -X PUT $R -F 'deployment_branch_policy[protected_branches]=false' -F 'deployment_branch_policy[custom_branch_policies]=true'
gh api -X POST $R/deployment-branch-policies -f name=main
```

Then the key, read from its file into the secret and shown nowhere:

```
gh secret set TEST_ACCOUNT_RECOVERY_KEY --env restore-test --repo David-Bascom05/Commonty < ~/.config/commonty-os/test-account/recovery-key
```

`gh` answers `✓ Set Actions secret TEST_ACCOUNT_RECOVERY_KEY for
David-Bascom05/Commonty`. Then Actions → restore-test → Run workflow, on main:
the run's page says `GOOD: … files came back as recorded`, and under it what
that did not prove. Until the key is there a run is not red: it skips the test
and says "not set up yet".

## What holds it in

- It is the only job that may reach a live service: every other one keeps
  `.github/no_live.py`, and only this workflow names the key or its
  environment (`.github/tests/test_no_live.py`).
- It runs by schedule and by hand, on main alone; never for a pull request, a
  push or a fork.
- The key goes from the secret to the program's stdin. The program is built in
  the same run from main, with no cache.
- The program refuses any key but that of an account the users log says is a
  declared test account, before it asks a box anything.
- The log is public. It has counts, and boxes and devices by a number; no key,
  no name of a file, a box or a device, no address. Nothing else is kept.
- **The test account must never hold anything real.** Its key is in a third
  party's hands, and the repository is public.

## What a run costs at Cloudflare

Boxes are asked directly, or through our boxes' own relays, which costs
nothing. Through Cloudflare's relay each request is one Worker request and one
Durable Object request, and a piece is one: a bundle of 16 MB has two pieces
and a spare at the least. So:

| The account | Requests if every byte came through Cloudflare | Of 100,000 a day |
| --- | --- | --- |
| three small files, three boxes (measured) | 22 | 0.02% |
| 3 GB in thirds (worked out) | about 600 | 0.6% |

A run sends 1,000 at the most (`bare.rs`, `RUN`), and none on a day the fleet
is saving Cloudflare's requests. It then says how many were not sent. Besides
these it asks for the boxes list, the account and the users log, a few
requests.
