---
title: Targets
description: "One app, four ways to run it, and the one folder where they differ."
---

The same views and view-models run in four places. What differs is where the data is, where the
compute runs, and which threads exist. All of that sits in one folder,
`apps/desktop/runtime/src/platform/`. Each target's file there provides the same names, and the
rest of the app has no `cfg` of its own for them.

| | Desktop | Browser, served | Browser, alone | Server |
|---|---|---|---|---|
| Built by | `cargo xtask build` (`<px>-app`) | `apps/desktop/web/build.sh` (`<px>-app-web`) | the same build, plus `<px>-engine-web` | `<px>-cli` (its serve command), `deploy/Containerfile` |
| Runtime | `Local`, or `Remote` to a paired server | `PageLink` to the server that served it | the page's engine worker | `Local` behind `kitchen_server::Server` |
| Threads | the system's (rayon) | web workers (`kitchen-threads`, cross-origin isolated) | web workers | the system's |
| Files | the disk, a file dialog | the server's | the files the user picks | the folder it serves |
| Compute | this computer's GPU or CPU | the server's | WebGPU in the engine worker | the server's GPU |
| Session kept in | the config folder | browser storage | browser storage | the folder's `.<px>/` |
| Who may connect | – | paired by code, then a token | – | its own authority; pairing codes |

```text
apps/desktop/runtime/src/platform/
├── mod.rs              picks the file by target; documents the table above
├── desktop.rs          threads, files, the session's folder
├── desktop_remote.rs   kitchen_server::Remote and remotes (paired servers)
├── web.rs              workers, picked files, browser storage
└── web_remote.rs       kitchen_web::page::PageLink (WebTransport, Connect)
```

These four files are almost the same in every app. They are the next candidate to move into
kitchen (an `app-platform` module), so each app would keep only its own data services.

## Testing each target

Before a tag, test by hand on each target:

| Target | How |
|---|---|
| Desktop | `cargo xtask build`, then run `<px>-app` |
| Browser, alone | `apps/desktop/web/build.sh`, then `bun ../kitchen/tools/serve-isolated.ts apps/desktop/web/dist 8080` (the headers GitHub Pages sends for threads) and open <http://127.0.0.1:8080> |
| Browser, served | the CLI's serve command with the built `dist/`, then pair with the link it prints and sign in |
| Server | `deploy/smoke-test.sh` (builds the container and checks it answers) |
