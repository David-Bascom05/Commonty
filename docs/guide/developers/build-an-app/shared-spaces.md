---
title: Shared spaces
section: Build an app
order: 285
description: How an app keeps things that a family or an organisation has together.
---

A person's own things belong to their account. What a family or an organisation has together is in a **space**, and belongs to the space: it stays when the member who made it leaves.

## The three words

- A **record** says who is in the space and what each may do.
- A **thing** is what is shared, such as one album or one folder.
- A **namespace** names one thing: the record, your service, and the thing's own number.

Each thing is encrypted for the members who may open it, and for nobody else. No box can read it.

## What the device gives you

| Call | What it does |
| --- | --- |
| `create_shared_namespace(record, service)` | Names a new thing. It exists once you save something in it |
| `shared_namespaces(record, service)` | The things this person may open |
| `with_shared(namespace, writing, f)` | Opens one and gives `f` its content |

Inside `with_shared`, the content works like a small folder: `entries`, `get`, `put`, `remove`, and `commit` to save them all at once.

```rust
fn plan(device: &Device, record: &str, now: u64) -> Result<(), String> {
    let thing = device.create_shared_namespace(record, "files")?;
    device.with_shared(thing, true, |content| {
        content.put("plan.txt", b"Beans in the north bed", now)?;
        content.commit()?;
        Ok(())
    })
}
```

`record` is the space, and `now` the time in seconds since 1970.

## What to expect

- **It needs a connection.** Opening a thing asks who may do so now. Someone who was removed is refused from then on.
- **Two people can save at once.** One of the two is told, and does it again on the newer content. Nothing is overwritten without a word.
- **Rights come first.** A member with the right to read can't save. Pass `writing` as `false` when you only read, or a reader is refused.
- **A thing has room for about 4,000 files, or 5 GB.** Make more things, not larger ones.
- `saves` is for a person's own text. It doesn't save into a space.

The services that can have shared things are a fixed list, so a new app that shares needs a change in core too. The [design of shared content](https://github.com/David-Bascom05/Commonty/blob/main/docs/design/shared-content.md) has the rest.
