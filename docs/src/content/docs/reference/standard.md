---
title: The standard
description: "The pipeline contract kitchen implements, its spec and its decisions."
---

The contract every app, the runtime, a generated interface and an agent agree on is written in
[`standard/`](https://github.com/neuro-kitchen/kitchen/tree/main/standard). Strata is its working
name. `kitchen-contract` implements it as Rust types, and the standard's examples are that
crate's test fixtures.

| Section | Covers |
|---|---|
| [00 Principles](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/00-principles.md) | What the contract is for, and what it leaves to the apps |
| [01 Types](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/01-types.md) | Shared types and `app:name` types, formats, matching |
| [02 Ops](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/02-ops.md) | An op's description: version, ports, parameters, margin, source, finish, effects |
| [03 Results](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/03-results.md) | Content ids, result and run records |
| [04 Pipelines](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/04-pipelines.md) | The pipeline document, its check, running piece by piece |
| [05 Confirmation](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/05-confirmation.md) | Script ops: read, check, confirm, run |
| [06 Runtime API](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/06-runtime-api.md) | The calls, in-process and on the wire |
| [07 Versioning](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/07-versioning.md) | How documents and ops change versions |
| [08 Scenes](https://github.com/neuro-kitchen/kitchen/blob/main/standard/spec/08-scenes.md) (draft) | The scene manifest, entities, time |

The [decisions](https://github.com/neuro-kitchen/kitchen/tree/main/standard/decisions) record
why it is shaped this way. The ones behind the app structure are 0001 (a narrow waist), 0009 (one
shared runtime), 0010 (apps are MVVM), 0017 (the runtime API on the wire) and 0018 (compute below
everything).
