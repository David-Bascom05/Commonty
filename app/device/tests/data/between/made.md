# A folder two versions worked in, one after the other

`data` is a device's folder. app-v0.14 made it and saved something in
Passwords, Photos, Movies, Games, Monty and Pages; this version opened it,
found all of it and changed it; app-v0.14 opened it again, found every change
and made one more. What an app has in the end is tested in its own crate
(`testing::between`).

To make it again: put the parts of `stages.rs.txt` in both versions, each in
its app's file, build the tests, and run `between_versions::stage` of each app
with `DATA=<here>` and `STAGE` 1 (the release), 2 (this one) and 3 (the
release). Then keep its `laptop` as `data`, without `commonty/lock` and
`lock.who`.

The keys in it are made for the test and open nothing else.
