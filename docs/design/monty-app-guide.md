# Make your app known to Monty

For the people building a service's Monty side (docs/design/monty.md,
Registration). The crate is `core/monty/api` (`commonty-monty-api`): no model
and no network in it.

1. Write your manifest in your service's `monty.rs`, in code: `places`,
   `controls`, `actions`, `routines`, the `state` schema and the `index` you
   offer. Every id starts with your app's name and a dot. Copy the shape of
   `fixtures::files()`.
2. Each place, action and routine has a title and a short description written
   by people: the decision model reads them, and they ship with their
   phrasings in the evaluation set.
3. An action's `request` is a request name from agent.md (`RequestSet::agent()`).
   Its effect class is at least the request's: what agent.md says "asks every
   time" is `Risky`. A request your service adds to agent.md in its own pull
   request is added to the set with `RequestSet::with`. Give a change an
   `undo` (the id of the inverse action) where the service has one.
4. Account actions are places only ("go to Devices"). No action may be under
   `account`, `manage`, `devices`, `passwords` and the other account names.
   Passwords publishes places and routines and nothing else.
5. `state` lists the fields you may ever share, each with its `origin`
   (`app`, `member`, `foreign`: anything somebody else wrote) and `share`
   (`decide`, `handoff`, `never`). The core uses the schema's origin and share,
   drops other fields and enforces the caps in `Limits`.
6. An index item has an id `app:...`, one of your declared kinds, a title, a
   one-line description made from what the service already holds (never
   bodies) and the place that opens it.
7. In your own tests:

```rust
#[test]
fn monty_contract() {
    let app = MyMontyApp::for_tests();
    commonty_monty_api::kit::assert_clean(commonty_monty_api::kit::check_app(
        &app, &my_requests(), &Limits::default(),
    ));
}
```

Develop against `mock::MockApp` and the fixture registries
(`fixtures::files_git_settings()`, `fixtures::large(apps, per)`). The
`monty-debug` tool prints what a registry publishes and the "Monty can see"
chip: `cargo run -p commonty-monty-api --bin monty-debug -- files+git+settings chip`.

8. On the screen (`app/web/shared/kit/monty.js`): mark each published control with
   `mark(element, "files.share-button")` (it sets `data-monty` and refuses a
   bad id), and register the page's state with `monty.state(() => ({...}))`;
   keep the returned function and call it when the screen goes away. The shell
   asks for the state when the member sends a message or opens the panel,
   never on a timer. Screens that share nothing register nothing. An app's own
   test holds `markedIds(page)` to the manifest's controls.
9. The index: your provider's items go to `IndexStore::replace(manifest,
   space, items, limits)`, which refuses a set with a bad item. The store is
   sealed with the catalog's sealer (`to_sealed`), scoped to a space, with one
   switch per app (`set_enabled`). `shortlist(store, query, space, 12,
   embedder)` returns the candidates for the decision model.

A change to a type in this crate is a change to a promise: it is made by the
W2 workstream, in a pull request that names every dependent (ci.md).
