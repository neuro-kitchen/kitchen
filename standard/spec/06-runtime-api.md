# 6. The runtime API

*Draft. What interfaces, agents, scripts and other apps call. The same calls in-process (an app's
own view-models), over HTTP (a generated interface, another machine), over MCP (an agent) and over
stdio (tools, tests).*

## 6.1 Calls

| Call | Takes | Gives |
|---|---|---|
| `hello` | the caller's contract version and capabilities | the runtime's version, capabilities, its apps (domains) |
| `types` | — | every type: shared and the apps', with descriptions |
| `ops` | optional: a type an input should accept, `fillable_by` (a screen's offers: only ops whose required inputs they can all fill), a family, a search text | op descriptions (this app's, the shared ones, its tools', its folders' scripts and recipes) |
| `op.add` | a script (file or text) | its description and state (Unreadable … Checked) |
| `op.install` | a tool op that is not available | progress until it is (weights, a runtime), or why not |
| `pipeline.check` | a pipeline | its problems, or its plan (order, margin) |
| `pipeline.save_as_recipe` | a pipeline, the parameters to expose | the recipe |
| `run` | an op or pipeline, what fills its sources (result IDs, or an app's source description), parameters, run options (device, piece size, threads); or a list of fillings, one run each | a run ID, or a batch ID and its runs |
| `run.watch` | a run ID | progress events until it ends |
| `run.cancel` | a run ID | — |
| `preview` | an op or pipeline, one piece, parameters | the outputs for that piece (not stored; how the app previews is its own, §4.4) |
| `results` | filters: type, op, run, since, `from` (a source or result: everything whose lineage reaches it) | results |
| `result.read` | a result ID (a file) | its bytes |
| `result.array` | a result ID (a Zarr folder), the array's path inside it (`0`: an OME-Zarr image's full resolution) | its element type, shape and chunk shape |
| `result.range` | the same, and a region (a start and a size along each dimension; a tile, a window) | that region's elements, little-endian in C order; never the whole result |
| `result.export` | a result ID, a path | the file written there, its run record beside it |
| `lineage` | a result ID | the runs and results it came from, back to the sources |
| `sources` | — | what the runtime's folder holds that its app reads: paths (relative to the folder), types, formats (a viewer's file list) |
| `source.describe` | a source's path | the app's description of it, as the app's JSON (lucem: an image's levels, channels, pixel size) |
| `source.range` | a source's path, one of its arrays as the app names them, a region | that region's elements, as `result.range`; the app reads its own formats (an OME-Zarr, a TIFF), so a source is read without being kept |
| `app.call` | a method, a JSON body | the app's JSON: an app's own calls, for what the contract does not say yet (lucem's histology service); they need a caller that may control. One that `methods` marks as starting a run (`starts_run`) answers `{"run": id}` at once, and the run is watched, cancelled and recorded like an op's |
| `table.open` | a path in the folder, the app's steps (JSON) | the table's id, name, rows and columns (name, Arrow type, role, unit, label): the table stays with the runtime |
| `table.range` | a table's id, columns, first row, how many, the screen's view (sort, filters) | those rows as one Arrow IPC batch, and how many rows the view keeps |
| `table.close` | a table's id | done: the runtime may let it go |
| `methods` | — | the app's own calls (`app.call`) and its kinds of document, each with the JSON Schemas of what it takes and gives, whether it changes anything, and whether it starts a run |
| `doc.open` | a kind, a path in the folder | the document: its id, revision and body; the same one for everyone who opens it (§6.5) |
| `docs` | — | the documents open now |
| `doc.get` | a document's id | where it is and what it holds |
| `doc.apply` | a document's id, edits, optionally the revision they were made for | where it is now, and what each edit made |
| `doc.undo` | a document's id, undo or redo | the document |
| `doc.save` / `doc.discard` / `doc.close` | a document's id | the document / the document as its file holds it / done |
| `subscribe` | documents (some or all), runs | an event for each change, until either side ends it (§6.6) |
| `source.view` | a source, rows, a range of samples, a width in columns, optionally ops applied first | the samples when they are few, else the least and greatest per column |
| `offers` / `pin` | a screen | what it offers; pin an op there as a command |

Paths a caller gives (`sources`, `source.*`, a `preview`'s filling) are inside the runtime's
folder: a path with `..`, an absolute one outside it, or a link that leads out is refused.

Errors say what to do: "this pipeline uses `script:boost`, which fails its check at line 12;
open it in Code", or "`convert:nwb` is not an op of dsp-kitchen; run this as a chain on the
orchestrator".

Planned for v0.2: `op.confirm` (an op and its hash → Confirmed, or why not; only people),
[§5.4](05-confirmation.md).

## 6.2 Transports

The calls are one protobuf service (`kitchen.runtime.v1`, decision 0017), carried by:

| Transport | Used by | Form |
|---|---|---|
| In-process | an app's own view-models | the client library's calls, no encoding |
| WebTransport over HTTP/3 (QUIC) | desktop apps, the orchestrator's workers, browser pages | each call on its own stream: a 4-byte length, then the protobuf message; data on streams of its own |
| Connect, gRPC, gRPC-Web (HTTP/1.1, HTTP/2) | where UDP is blocked; Python notebooks; `curl` | the same service, from the same `.proto` |
| Range reads | viewers (tiles, windows) | `result.range` on any transport above: a region of a stored Zarr array, answered as one data chunk (raw, lz4 or zstd); a plain-HTTP Zarr store for any Zarr reader may follow |
| stdio | tools, tests | the same framing |
| MCP | agents (Claude Code, others) | JSON, one tool per call; types and op descriptions as resources |

Documents travel as their canonical JSON inside protobuf fields; tables as Arrow IPC; arrays as a
header and raw bytes. On disk, documents are JSON or TOML, in every app.

Over Connect, gRPC and gRPC-Web the service is one unary method, `Call(Request) returns (Answer)`,
and one that streams a subscription's events, `Watch(Request) returns (stream Answer)`; over
WebTransport the same messages travel one call per stream. The caller says who it is once (a token, or
a pairing code that becomes one), and the runtime records that person as `by`, whatever the call
says.

## 6.3 Who is calling

Every call is made by someone (`by`, a person) through something (`via`: an app, an interface, an
agent). The runtime records both on every run. What each may do (run, delete; confirm from v0.2) is
the runtime's setting: on a laptop, the person can do everything, and so can their agents, `via`
recorded; on a lab server, the orchestrator's roles apply.

## 6.4 One definition

`runtime.proto` is the only definition of the calls. Agents and script panels see the same messages
as JSON (protobuf's own mapping); documents, edits and op descriptions are JSON inside them, each
with a JSON Schema that `methods`, `ops` or `types` gives. From contract 0.1 the file only grows: a
test holds it against the last released one.

## 6.5 Documents

A document is work a person does over time: a sorting's curation, a session. **The runtime keeps it,
not a screen**: a screen may close, crash or be replaced, and the work is still there.

- Opening a document that is open gives the same one. Two people, or a person and an agent, work on
  one document and see each other's edits.
- Edits go in one at a time, in the order they arrive. `doc.apply` applies all its edits or none. An
  edit that no longer makes sense (its unit was merged away) is refused, and says why; one that
  still does is applied, even if the document moved on. A caller that wants certainty names the
  revision it saw, and is refused with `conflict` when it is not the current one.
- What an edit makes (a new unit's number) is chosen by the document, never by the caller.
- Undo takes back the last `doc.apply`, whoever made it. Every edit records who made it, through
  what, and when.
- A document closed by everyone is let go, unless it has unsaved edits.
- Saving checks that the file is the one that was read; when something else wrote it, the save is
  refused with `conflict` and nothing is lost.
- `doc.discard` throws the unsaved edits away, everybody's: the document is what its file holds now,
  with nothing to undo. It is one revision more, told to subscribers without edits. **It cannot be
  undone**, so an interface asks before it. With nothing unsaved it changes nothing; a kind that
  cannot do it says `unsupported`.
- An id names one document for as long as it is open, and is never given again, also not by a runtime
  that was started again. An id the runtime does not know is `not_found`, never another document: open
  the document again.

**A lost connection is not a goodbye.** A client says goodbye by closing its session (HTTP/3: code 0;
a page does it when the browser lets it). What that session still has open is then closed at once; a
document with unsaved edits stays, as it does when everyone closes it. When the connection is lost
instead (silence, a reset), the documents stay open with their undo history for a grace time, 10
minutes unless the server says otherwise, and are then closed the same way.

- A client that comes back opens its documents again, under a random key it made for itself and says
  with `doc.open` and `doc.close` (`Request.session`). An open under the key takes the place of the one
  the lost session had, so a document is never counted twice. A key counts only for the person who
  used it. A client without one leaves its opens to the grace time.
- Each session closes only what it opened: a second session of the same person keeps its documents
  when the first ends.
- Over Connect, gRPC and gRPC-Web there is no session to lose: what is opened there stays open until
  it is closed.
- A call that only reads may be made again after a lost connection. **One that changes something is
  never sent twice**: when its answer did not come, the caller is told that it may or may not have been
  made, and looks before it asks again.

## 6.6 Events

A subscription starts with one event per thing it watches, saying where it is now, so nothing is
missed between reading and watching. Events carry the edits just applied and what each made; a
subscriber that follows them needs no other read. One that is too slow is told how many events were left out and reads
again: the runtime never waits for a subscriber.

A client that comes back after a lost connection subscribes again to what it watched. Its subscriber
is told that events were left out, with a count of 0 (nobody counted them), and then where each thing
is now. A document that is not told of again is no longer open. When something it named is gone, the
subscription ends after that word.

Pages subscribe too: over WebTransport on a stream, over Connect with `Watch`.

## 6.7 Views and cancelling

`source.view` answers what a screen can show, never more. In process its values are handed over as
they are; on the wire they are one chunk. A caller that no longer needs an answer resets the call's
stream (in process: a flag), and the runtime stops working on it. Views have a lower priority than
edits and events, and of the views waiting the greatest `order` goes first: a caller that scrolls
gives the time it asks at.

One view may ask for more blocks of the same signal (`blocks`: other rows, ranges, widths); they come
in the same answer, each as its own chunk. `focus` and `speed` say what is looked at and how it moves,
for what the runtime makes ahead; they never change the values.

Wide views are read from an overview, which may still be being built: the answer is then not
`complete`. A caller subscribes to it (`subscribe` with `overviews`) and is told how far it is, at
first and as parts of it are built, instead of asking again and again.

## 6.8 Open questions

- None left from the first draft (previews are each app's: decision 0016).
