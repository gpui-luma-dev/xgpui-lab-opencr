# State-driven image editor architecture

**Status — Partially implemented.** BW Lab, Rust scripts and in-process remote clients share the editor session for basic adjustments. See [the working client API](#running-the-rust-clients) for a runnable example. The Python and JSON examples below illustrate possible bindings.

For the proposed BW Lab workflow, see [Base, adjustment layers and change tracking](bwlab-layers.md). It maps layer selection, mask editing and Source processing onto this session.

**Decision.** Give each open image document one session that serializes changes to its state. Desktop controls, tools, scripts and remote clients use the same commands and queries. Each transition finishes quickly and describes any work to run afterward. Workers return results to the session for a decision.

A remote client requests an automatic crop. While the editor calculates it, a desktop user adjusts the crop manually and presses Undo. The image looks just as it did before. **May the editor still apply the automatic crop?** No. Undo restored the content and advanced the revision. The remote operation must report a conflict.

[State](#1-state-and-ownership) · [Transitions](#2-how-state-changes) · [Tools](#3-tool-coordination) · [History](#4-transactions-and-history) · [Operations](#5-immediate-and-asynchronous-work) · [Clients](#6-scripting-and-remote-control) · [Example](#7-two-clients-and-a-late-result) · [Adoption](#8-implementation-and-verification)

## 1. State and ownership

Several things can be true at once. A document can be ready, a user can be dragging a crop handle, an export can be running and the preview can be stale. A single busy flag would disable valid commands and tell a script very little about what it should wait for.

Model these as independent state machines with explicit rules for how they interact.

| Scope | Authoritative state | Who changes it |
| --- | --- | --- |
| Application | Starting, running or shutting down. Open sessions, pending opens, client identities and grants | Application coordinator |
| Image document | Source image reference, stable object IDs, relationships and editable values | Session through a committed transaction or history traversal |
| Session | Ready, closing or closed. Current revision, history cursor, save point and active write transaction | Session coordinator |
| Editing context | Selection, active tool, temporary tool and interaction state | Session's tool controller for that context |
| View | Pan, zoom, viewport extent, presentation options and preview requests | Session on behalf of the owning client |
| Operation | Owner, input version, progress, cancellation state and outcome | Coordinator that accepted the operation |
| Runtime | Queues, execution attempts, caches and resource lifetimes | Scheduler and workers |
| Workspace | Panels, focus, shortcuts and control instances | Desktop client |

An open request belongs to the application until it succeeds. Only then does the application publish a ready session. A failed open leaves existing sessions usable. Reopening the same document gives it a fresh session ID, so a late message from the previous session cannot affect it.

Several windows or clients may share a session. They share committed content and history. Each gets its own editing context and views by default. A remote client operating a particular desktop context must request access to it explicitly. A script can address document objects without creating a view or activating a tool.

### How states combine

Represent mutually exclusive states as enum variants carrying the data valid in that state. For example, only an open transaction has an owner and draft. Check relationships between state machines in the transition that changes them.

| State machine | Allowed transitions | Invariant |
| --- | --- | --- |
| Session | `Ready → Closing → Closed` | Resolve unsaved changes before entering `Closing`. A closed session cannot reopen |
| Transaction | `Idle → Open → Idle` | Only the owner can update or finish a draft. The session can cancel it on owner loss |
| Tool interaction | `Idle → Active ⇄ Suspended`, then back to `Idle` | Suspension preserves ownership. A writing interaction always has a matching open transaction |
| Work request | `Pending → Ready`, `Failed`, `Cancelled` or `Superseded` | A terminal request never changes outcome. A new request can coexist with a previous result |

For example, Undo requires a ready session, an idle transaction, a preceding history entry and permission to edit. A running export changes none of those conditions. A drag changes one, so it disables Undo until the draft is resolved.

### Replacing and closing a document

BW Lab prepares the requested photo in the background while keeping the current editor usable. Only the latest open request can install a photo. A failed replacement leaves the current photo, filename, history and client connections intact. RAW preparation uses a separate GPU pipeline so a failed load cannot overwrite the displayed image. This temporarily requires resources for both photos.

The trusted embedding calls `Host::close(ClosePolicy::IfClean)`. An active draft returns `EditInProgress`. A modified document or a pending save of another history node returns `UnsavedChanges`. Undo can restore the saved node while a pending save could still move the save point. Either rejection leaves the session ready. Exports and saves of the current node can finish during shutdown. BW Lab offers Cancel and Discard for replacement, window close and Quit. It rechecks the request, revision and draft before using `ClosePolicy::Discard`. To preserve changes, cancel the close. BW Lab has no file writer yet.

Snapshots and document events expose `Lifecycle`. Closing cancels drafts, previews, histograms and computed edits. Revision and idle waits end with `Disconnected`. New commands are rejected. Keep the host alive, advance deadlines and deliver worker updates while accepted saves and exports finish. Their waiters receive the actual outcome or time out independently. The final file completion moves the session to `Closed`. With no files pending, close returns `Closed` immediately. Repeated close requests are safe.

### What a snapshot means

A query returns an immutable snapshot at a complete transition boundary. A reader can distinguish the committed document from an optional draft and can see which operations and results belong to each. Runtime handles and UI objects stay with their owners.

| Identifier | Question it answers |
| --- | --- |
| Session ID + document revision | Which committed version did the caller inspect? |
| History node ID | Which saved or undoable content is current? |
| Transaction ID + update number | Which draft did the tool produce? |
| Context ID and view ID + view revision | Whose interaction and which presentation settings apply? |
| Session sequence | Which state transitions has a subscriber observed, including changes without a document edit? |

**Derive answers from state.** Compute `modified` from the history cursor and save point, command availability from the same rules used at execution, and result freshness by comparing requested and available inputs. A new operation can change the session sequence while leaving the document revision untouched.

## 2. How state changes

```text
 Desktop UI       Script       Remote client
      └─────────────┼──────────────┘
                    ▼
         Image editor API ──── queries ───► immutable snapshots
                    │
                 commands
                    ▼
           Serialized transition ─────────► receipts and events
              │             ▲
           effects       results, failures, timers
              ▼             │
           Runtime and workers
```

The application routes each input to the coordinator that owns the state. Each coordinator processes one input at a time. Independent sessions can progress concurrently. No transition waits for file access, a worker, network traffic, a client callback or another command.

```rust
enum Input {
    Command(Envelope),
    OperationUpdate(OperationUpdate),
    TimerExpired(TimerId),
    ClientDisconnected(ClientId),
}

struct Transition {
    next: State,
    changes: ChangeSet,
    effects: Vec<Effect>,
    events: Vec<Event>,
}

trait StateMachine {
    fn transition(state: &State, input: Input) -> Result<Transition, Rejection>;
}
```

This sketch shows the boundary. The host supplies time and identifiers as inputs so a test can replay the same decisions. Immutable snapshots share unchanged data.

1. **Validate.** Check client capabilities, session lifetime, target existence, expected revision, arguments and transaction ownership. A rejection returns a reason without starting work or changing history.
2. **Decide.** Apply the command or internal message to private state. Record changed objects and properties in a `ChangeSet`. Reconcile tool targets, command availability and required outputs.
3. **Install.** Publish the next snapshot, history changes and pending operation records atomically. Advance the session sequence once per visible transition. A no-op preserves the existing revision and schedules no work.
4. **Deliver.** Return the receipt, enqueue effects and deliver events asynchronously. A subscriber that issues a command joins the normal queue. A dispatch failure returns as an operation failure.

An **effect** is a request to run work outside the transition. An **event** describes something already accepted. Required processing must finish with zero subscribers. Closing a tool's panel cannot interrupt an accepted export.

## 3. Tool coordination

The tool controller decides who receives input in each editing context. A tool interprets the interaction and issues semantic commands. The session owns document changes. Other tools observe the resulting snapshot and change set. They never need to call one another to keep their values synchronized.

Separate the **active tool**, the **target** and the **owner of an interaction**. Activating a tool does not acquire a document write transaction. Starting a manipulation captures its owner, target IDs and base revision once.

| Input | Rule | Result |
| --- | --- | --- |
| Activate a tool | Check its requirements against the context | Deactivate the previous idle tool and route input to the new one |
| Begin manipulation | Target is valid and the session has no writer | Capture input and begin a draft |
| Temporarily pan the image | Current tool supports suspension | Suspend it, retain its draft and route input to the pan tool |
| Release the temporary tool | Revalidate the suspended interaction | Resume it if valid, otherwise cancel it |
| Replace the active tool during a draft | Require an explicit commit or cancellation first | Reject an unresolved switch with `EditInProgress` |
| Escape, lost capture or owner disconnect | Resolve the owning interaction, including a suspended one | Discard its draft, release input and invalidate pending draft work |
| Target removed by an edit or history traversal | Reconcile every affected context in the same transition | Clear invalid selections and return incompatible tools to an idle state |
| Hide a panel or change layout | Change presentation and optional work demand only | Preserve the active tool, target and document |

Read `Snapshot::active_tool` for the idle choice and `Snapshot::input_route` for the current recipient. `Action::Activate(Some(tool))` switches tools, and `Activate(None)` returns to navigation. Selection stays independent. `BeginActive` checks the expected tool and its resolved target, which is the selection for basic adjustments, the photo for Levels and the gradient for mask tools. Explicit slider and Levels drafts temporarily take input without replacing the idle choice. Use `Suspend` and `Resume` with the transaction ID. The draft lease still applies. Tool changes are visible through the owner's document subscription and leave history unchanged.

In BW Lab, hold Space during a gradient, adjustment slider, mask slider or Levels drag to pan the photo. The session keeps the draft and its writer. Release Space to resume the same interaction after checking its owner, transaction and target. Releasing the mouse first commits the last edit value once. Escape, capture loss, window deactivation or owner disconnect discards the draft. The camera position stays in the desktop view and does not enter document history. Outside a drag, Space retains its normal control binding.

Only one tool owns direct input in a context at a time. Inspectors and background services can continue observing. A command with an explicit target can operate independently of selection, subject to the same transaction rules. Timers carry a context and generation so an expired timer cannot change a later interaction.

## 4. Transactions and history

Start with **one document writer per session**. Other clients can query, subscribe, navigate their own views and start read-only work on committed snapshots. Conflicting writes, Undo and Redo during an open draft return `EditInProgress`. The caller can explicitly finish its own edit first.

| Form | Semantics |
| --- | --- |
| Single edit | Validate and commit in one transition |
| Interactive edit | Begin captures the starting state. Ordered updates change a draft. Commit installs the final draft once. Cancel restores the committed view |
| Command batch | Apply bounded, synchronous edits in order to a private draft. Any failure discards the whole batch and identifies the failing command |

A transaction that changes content creates one history entry and advances the revision once. A cancelled, rejected or unchanged transaction creates none. Draft updates may trigger replaceable work. They never enter history individually. A batch cannot include a save, export or an operation that must wait for a worker.

### Undo, redo and save points

Keep a linear history per document. An entry records a label, originating client, change set and references to the before and after content. Share unchanged data across snapshots. Bound retained history by memory and keep the save point's identity even if its snapshot is evicted.

- **Undo** moves the cursor back and restores the preceding content. **Redo** moves it forward and restores the recorded result. Neither re-executes the original command or its external side effects.
- Both advance the revision and reconcile dependent work and tool targets through the ordinary transition path. A fresh edit after Undo discards the redo branch.
- History is shared. Undo targets the most recent committed entry, even if another client made it. Expose the next entry's label, ID and author. Require the revision the caller inspected so a competing edit cannot silently change what it undoes.
- Keep selection, active tools, view state, operation status and cached results outside document history. Undo cannot recall a file already written.
- A successful save marks the **node actually written** as the save point. If the user edits during the save, the newer node remains modified. Undo back to the saved node makes the document clean, even though its revision is higher. Serialize saves to the same destination. A failed save leaves the previous save point intact.

## 5. Immediate and asynchronous work

A **command** asks the application to do something. An **operation** is work a client can inspect, await or cancel. A **job** is one internal execution attempt. An operation can need several jobs, two operations can share a job, and a cache hit may need none.

| Command response | What the caller can rely on |
| --- | --- |
| `Applied(receipt)` | The change is readable now. The receipt gives the sequence, revision, created IDs and any follow-up work |
| `Accepted(operation_id)` | The operation is registered. Its eventual outcome tells the caller whether it succeeded |
| `Rejected(reason)` | The command changed nothing. The reason identifies the failed precondition |

Committing a crop is immediate even when updating the preview is expensive. The receipt identifies the committed revision. A client that needs the preview waits separately for that version.

The session uses the change set and current demand to determine which results it needs. A planner maps those requirements to dependencies. The scheduler decides when to run each job. A consumer can request the latest result or pin a specific version. Identical inputs can reuse work across revisions, but publication always checks the requesting session, version and request ID.

### Choose a completion rule for each kind of work

| Work | What the worker receives | What happens on completion |
| --- | --- | --- |
| Derived result, such as a preview | Immutable inputs and a result key | Publish only to consumers still requesting those inputs. Failure leaves the edit intact |
| Computed edit, such as an automatic crop | Snapshot, targets and expected revision | Return a proposed change. The session rechecks authority, revision, targets and writer availability, then commits once or reports a conflict |
| Save or export | Pinned committed snapshot and authorized destination | Report the version written. Later edits do not change the operation's input |
| Open | Authorized source and open request ID | Install a session only if the request is still current. A superseded open cannot replace a newer one |

Long-running work holds no document write transaction. The worker cannot commit an edit or append to history. If its proposal is stale, the caller may request a new computation against a fresh snapshot.

### Execution and cancellation

An operation starts queued, may run, and ends once with `Succeeded`, `Failed`, `Cancelled`, `Superseded` or `Conflict`. Record the outcome before announcing it. Include a result handle or a structured reason and whether retrying is appropriate.

- Prioritize interactive work and bound concurrency and queue size. Keep one running and one replaceable pending update per interactive result. Preserve ordered input samples and commits. Reserve capacity for background work to make progress.
- Track each consumer with a request ID. Cancelling one request releases its demand. Shared jobs continue until their last consumer leaves. A retry gets a fresh attempt ID. Ignore late successes and failures from obsolete attempts.
- During a drag, allow progressively newer results from the same draft. Label any lag behind the requested update. Commit and cancel invalidate that draft immediately. A caller requesting an exact version gets that version or an explicit terminal outcome.
- Cancel queued work immediately. Running work may enter `Cancelling` until a safe stopping point. Once an external write can no longer be stopped, return `TooLate` and report its actual outcome. Retain resources until physical work finishes.
- Closing a session resolves drafts and unsaved changes explicitly, rejects new edits and cancels replaceable work. Wait for outstanding writes to settle before closing. Ignore messages addressed to a closed session.

## 6. Scripting and remote control

Expose the same image editor API to every adapter. Desktop actions, scripts and remote calls resolve to the same typed operations. A client can discover what is possible, inspect what is true, request a change and wait for a specific outcome.

| API | Contract |
| --- | --- |
| `describe` | Discover stable command names, argument and result schemas, units, permissions, execution mode and history policy |
| `query` | Read a consistent snapshot, object, history entry or operation. A read starts no work |
| `can_execute` | Evaluate the command's guards for this caller and return availability or a reason. Execution checks again |
| `execute` | Submit one command or atomic batch with a client command ID, explicit scope and applicable version checks |
| `observe` | Atomically return a snapshot and a filtered subscription beginning after its sequence |
| `wait` | Await an operation, exact result or state predicate with a deadline |

### Running the Rust clients

Run the [headless example](../crates/opencr-core/examples/editor_clients.rs) from the workspace root.

```sh
cargo run --locked -p opencr-core --example editor_clients
```

The script commits brightness, contrast, a Levels adjustment and a radial mask with local exposure in one batch. A second client waits for that revision, sends Undo, disconnects and retries the same request after reconnecting. A one-pixel worker then publishes a preview and the client reads the exact result. Both clients use [the Rust API](../crates/opencr-core/src/editor/clients.rs). The example opens no window or network listener.

- **Host.** Create one `Host` per document or use `Viewport::with_editor` for the open photo. The embedding authenticates a stable `ClientId` before calling `connect`. A connection grants document reads and its own context. Grant edits and destination handles separately. Give scripts only a scoped `Client`.
- **Views.** Each context owns one view. Read `client.query().view_state`, adjust the copy with `fit`, `pan` or `zoom_at` and submit `Action::SetView(view)`. Extent, drag deltas and zoom anchors use physical pixels. The anchor is relative to the viewport center. Camera centers use image pixels. Clients can also set comparison, zones, clipping, overlays and display options. BW Lab keeps window layout, fit insets, centered input policy and widget handles in its adapter.
- **View revisions.** Even a read-only client can change its own view while another client edits. A change checks the base view revision independently of document revision and returns `StaleView` on a conflict. Query again before updating. `Filter::View` coalesces updates for the owner. Reconnecting with the same identity restores a retained view. Undo, Redo and save points track only document state.
- **Commands.** Use `describe` for the permitted commands and `can_execute` for current availability. Scripts use `run`. Adapters use `query().command(id, action)` and `execute`. Increase IDs within each client context. On a lost reply, resend the original envelope unchanged. The host keeps up to 64 replies per retained context. After `RetryExpired`, query state before choosing a new command.
- **Retention.** Disconnect drops grants, subscriptions, waits, drafts, tool and target. The host keeps views and replies for the 64 most recently disconnected clients. Owners of pending saves or exports enter that queue when their last file operation settles. The background work limit bounds these additional owners to 62. Reconnecting after eviction creates a fresh context. Version 2 envelopes carry the context from `View::command` so old requests return `RetryExpired` even if document revisions match. Authentication still comes from the connection.
- **Events.** `observe` returns a view and subscription together. Poll for changes, query the current values and unsubscribe when done. Each stream holds 16 events and combines consecutive progress or draft updates. On `ResyncRequired`, observe again. Subscriptions belong to the connection.
- **Time and work.** Release the client borrow before receiving a `wait` result. Headless hosts call `advance_to` with monotonic elapsed time before each input and wake at `next_deadline` even if no input arrives. BW Lab schedules its own timer. Renew a remote draft within 30 seconds. Disconnect or expiry releases its writer.
- **Worker availability.** The default host and BW Lab omit `basic.compute`, `document.save` and `document.export` from discovery. Authorized requests return `Error::WorkerUnavailable` until the embedding calls `Host::register_worker` for that command. BW Lab registers preview and histogram workers when it installs a photo.
- **Dispatch.** Consume each registered worker’s bounded queue outside the transition. Each accepted client command sends one pinned `Job` already marked running. Return progress and completion through `Host::transition`. Obtain `begin_write` approval before publishing a file. Drain accepted work when shutting down. Closing the receiver disables new requests. A full queue returns `QueueFull`, and a close during handoff yields a terminal dispatch failure. Retrying an accepted envelope returns the original receipt without dispatching again.

### Requesting an exact preview or histogram

A client with read access can request its own output. Use `client.availability(Output::Preview)` or `Output::Histogram` to compare the current version, the last request and its status, and the last retained result. `fresh()` checks the document revision, the client’s view revision and its private draft ID and update number. A previous frame can remain readable while a replacement runs. Queries and waits never schedule work.

1. For a preview, set a nonempty physical extent and camera with `Action::SetView`. BW Lab returns a clean sRGB RGBA image at that extent, up to 4,194,304 pixels. The camera and Original setting apply. Desktop overlays, clipping warnings and comparison dividers are excluded. The histogram covers the photo and uses the same Levels remapping as the desktop plot.
2. Capture `let version = client.query().version(Output::Preview);` and send `Action::RequestResult(version)` through the script or remote interface. Discovery advertises `result.preview` and `result.histogram` when their workers are available. Each receipt carries a result key that includes the operation ID. Replaying a command returns the same key.
3. Register `client.wait(WaitFor::Result(key), timeout)` and release the client borrow before receiving. A result already published is immediately available. Check the returned outcome for failure or cancellation. A superseded request returns `Error::Superseded`, even if the replacement has identical inputs. A timeout leaves the work running.
4. Read the immutable pixels or bins with `client.read_result(key)`. For ongoing changes, `Filter::Result(output)` returns availability with the initial observation and coalesces notifications. Query again after each notification. The host retains one output per client and kind, up to eight across the session and within the operation retention window. Eviction requires a fresh query. Ending a draft removes its outputs. Disconnect and close release retained data.

Headless hosts register `Worker::Preview` or `Worker::Histogram`. Compute from the pinned job input and publish `ResultData` through `host.transition(|s| s.publish(job.attempt, data))`. The session validates the attempt, output kind and pixel dimensions before exposing the result and waking waiters. Report a failed job with `Completion::Failed`. BW Lab uses one worker per output kind and keeps the desktop’s interactive rendering slots separate.

### Editing Levels and masks from Rust

Use `Action::Levels(LevelEdit::Move(handle, value))` for a normalized position from 0 to 1. The curve enforces the same spacing and ordering as a desktop drag. `LevelEdit::Reset` resets only the handles. Levels always apply to the photo.

Use `Action::Mask(MaskEdit::Create(shape))` for a linear or radial mask. `Shape` changes the geometry while keeping local adjustments. `Exposure` accepts −5 to +5 EV and `Inverted` takes a boolean. Radial masks also support `Rotation` in degrees from −180 to +180 and `Feather` from 0 to 1. `Remove` clears the mask and returns affected clients to the photo. Creating a mask leaves selection unchanged. Select `Target::Gradient` explicitly to route basic adjustments to it.

Whole masks submitted through `Session::replace_mask` and `Update::Mask` follow the same geometry, exposure and local adjustment limits as individual edits. Invalid masks leave history and the current draft unchanged.

For one undo step, mix `Edit::Levels` and `Edit::Mask` with basic edits in `Action::Batch`. The batch target must match the client's current selection. For a live preview, start `BeginLevels` or `BeginMask` and pass the returned transaction ID to `UpdateLevels` or `UpdateMask`. Mask drafts require an existing mask. Create and remove masks outside the draft. The usual `Renew`, `Commit` and `Cancel` commands apply to both tools.

### A script without a window

This pseudocode straightens and crops an image as one undoable edit, then exports the committed result. The script works directly on the document without activating the desktop crop tool.

```python
doc = await app.open(source_handle).result()
before = doc.query()

edit = doc.batch(
    label="Straighten and crop",
    expected_revision=before.revision,
    commands=[straighten(degrees=1.5), crop_to_aspect(4, 5)],
)

export = doc.export(destination_handle, expected_revision=edit.revision)
written = await export.result(timeout=30)
assert written.revision == edit.revision

undo = doc.undo(expected_revision=edit.revision)
doc.redo(expected_revision=undo.revision)
```

The binding maps rejections and unsuccessful outcomes to typed errors. If another client commits before export starts, the export request fails its revision check. If the edit arrives after export starts, the export completes against its pinned snapshot and the later Undo requires a fresh decision.

### The same Undo over a remote connection

An illustrative request for a session at revision 42 uses a versioned envelope. The host supplies the authenticated client identity.

```json
{
  "version": 2,
  "context_id": "ctx-9",
  "command_id": "c-103",
  "session_id": "s-8",
  "expected_revision": 42,
  "command": "history.undo",
  "args": {}
}
```

```json
{
  "command_id": "c-103",
  "status": "applied",
  "session_id": "s-8",
  "revision": 43,
  "sequence": 108,
  "history_node": "h-7"
}
```

- **Authority.** The host grants access to sessions, contexts, commands and resources. Check permissions for reads, events and writes. Use authorized handles for external resources. An identifier alone grants no access.
- **Retries.** Within the advertised retry window, look up a command by client, session, context and command ID after checking access and before checking the live revision. The same payload returns its original receipt or operation ID. Different arguments under that ID fail. A lost reply cannot cause a second Undo. After expiry, inspect state before submitting a new command.
- **Disconnects.** Prefer bounded batches for scripts. Interactive remote drafts require a renewable lease. Disconnect or lease expiry cancels the draft and releases the writer. Accepted saves and exports continue across disconnect. Reconnect while the context and operation are retained to query their outcomes.

### Waiting and event delivery

Each transition publishes one ordered set of events with its sequence and relevant command, transaction or operation IDs. Events carry changed IDs and result handles. Clients can fetch details from state.

Implement a wait by checking the snapshot and registering interest atomically. Already satisfied conditions return immediately, including operations that finished before their receipt arrived. Stop waiting on a terminal failure, superseded version, session close or deadline. A timeout ends the wait. Cancelling the operation requires a separate command.

Bound each subscriber's queue. Combine replaceable progress and draft updates. If an ordered change would be lost, signal `ResyncRequired`. Obtain a fresh snapshot and subscription together, then recheck outstanding operation IDs. Slow subscribers cannot stall the application.

## 7. Two clients and a late result

The image document starts at saved history node H7, revision 10. The remote client requests an automatic crop while the desktop user continues working.

| Input | Committed state | Observable outcome |
| --- | --- | --- |
| Remote requests an automatic crop at revision 10 | H7, rev 10, clean | Operation A accepted. No writer held |
| Desktop user drags a crop handle through ten updates | H7, rev 10, clean | One draft. A competing write gets `EditInProgress` |
| Desktop commits | H8, rev 11, modified | One undo entry. Dependent work may still be pending |
| Desktop undoes at revision 11 | H7, rev 12, clean | H8 is available for Redo |
| A returns a proposal based on revision 10 | H7, rev 12, clean | A ends in `Conflict`. History and Redo remain intact |
| Remote reads the new state and requests Redo at revision 12 | H8, rev 13, modified | The manual crop is restored once |

History node identity answers whether the content matches the save point. The revision answers whether the caller's assumptions have survived intervening edits. They serve different purposes even when the values look identical.

## 8. Implementation and verification

Start with Rust modules in `opencr-core`. Keep the model, transition logic and command definitions independent of GPUI, executors, scripting languages and wire formats. Use distinct ID types and enums for state variants. Keep platform resources and task handles in adapters.

1. **Establish state and commands.** Move one existing edit behind a headless session. Route its Luma action and a test client through the same descriptor, guards and transition. Remove the previous write path.
2. **Add transactions and tools.** Implement drafts, tool suspension, batches, history and save points. Derive enabled actions from snapshots.
3. **Connect the runtime.** Add effect dispatch, operation tracking, cancellation, version checks and observable results. Run the example above with controlled worker completions.
4. **Exercise independent clients.** Run the same workflow through a script and a remote adapter. Test discovery, access checks, lost replies, reconnects and subscription overflow before committing to a transport.

Use a fake clock and deterministic workers to test transition sequences without a window. Verify that a rejected batch leaves no partial edit, a lost capture releases the writer, a save during editing marks the correct node, and a late failure cannot replace a newer success. Repeat with zero subscribers. Compare snapshots, history and operation outcomes across clients.

Keep three records separate. A **command journal** records caller intent for diagnostics or replay. **History** holds restorable document content. An **execution trace** links command, operation and job IDs to queue time, execution time and the decision to accept or discard a result.
