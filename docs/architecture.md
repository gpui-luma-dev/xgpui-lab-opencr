# Editor architecture

**Status — Proposed.** This document defines the application boundary for BW Lab and the shared imaging engine. It describes intended behavior. The current code still coordinates most edits through the viewport.

**Decision.** Give each open editor one headless session. All clients issue typed commands, read snapshots and subscribe to events through that session. The session owns state transitions. A scheduler turns changes in required outputs into bounded CPU and GPU work.

A useful acceptance test is to edit a gradient, wait for a preview and undo the edit from a process that has never created a window. The same sequence through Luma controls must produce the same document and pixels.

[Ownership](#3-ownership-and-identity) · [Commands and queries](#4-commands-and-queries) · [Gestures](#5-gestures-concurrency-and-history) · [Events](#6-events-and-delivery) · [Jobs](#7-jobs-and-scheduling) · [Imaging](#8-imaging-contracts) · [Example](#9-worked-example--two-clients-one-edit) · [Migration](#10-rust-boundaries-and-migration)

## 1. Why introduce a session?

Today a [slider callback](../apps/bwlab/src/workspace/basic.rs) asks the [viewport](../crates/opencr-core/src/viewport/gradient.rs) where to write brightness. [Panel visibility](../apps/bwlab/src/workspace/mod.rs) can end gradient editing. [Rendering](../crates/opencr-core/src/viewport/mod.rs) and [histogram scheduling](../crates/opencr-core/src/viewport/histogram.rs) then interpret the edit separately.

That makes a layout decision capable of changing image data. For example, creating a mask, hiding and restoring the panels with Shift-Tab, then moving Brightness currently changes the whole photo. The proposed design gives layout no authority to change the adjustment target.

The scope here is control, coordination and image-processing consistency. Project file formats, persistence, network transports and new masking algorithms are separate decisions.

## 2. How the parts fit together

```text
     Luma controls       Command palette       Automation
          │                     │                   │
          └──────────── commands and queries ────────┘
                                │
                       Headless editor session
                       ┌─────────────────────────────┐
                       │ Validate → apply → publish  │── events → subscribers
                       │ State and read snapshots    │── replies → callers
                       │ Output requirements         │
                       └──────┬───────────────▲──────┘
                              │               │
                       immutable inputs    job messages
                              ▼               │
                       Scheduler → CPU / GPU workers
```

| Contract | Question it answers | Example |
| --- | --- | --- |
| Command | What should change? | Set brightness on mask 7 to +25 |
| Query | What is true now? | Which settings and preview belong to this photo? |
| State | Who owns the answer? | The session holds the current document and edit target |
| Event | What happened? | The session accepted a new preview for revision 42 |
| Job | What work is still outstanding? | Render the preview for a specified view and revision |

**Processing must finish with zero event subscribers.** The session requests required outputs directly. A histogram widget can express demand for counts, but no widget must hear an image-loaded event to start processing.

## 3. Ownership and identity

The session serializes commands, timer expirations and worker messages. Only the session changes authoritative state. A query observes one complete transition, never a partially applied edit.

| Owner | Owns | Lifetime |
| --- | --- | --- |
| Document | Source identity, geometry, global adjustments, Levels, local selections and their adjustments | Current photo |
| Editing session | Active target, tool, gesture, draft values, undo and redo | Current editing context |
| View | Camera, viewport extent, comparison, overlay preference and temporary suppression | One view of the document |
| Workspace | Docking, panel visibility, focus, shortcuts, control instances | One UI client |
| Scheduler and engine | Running tasks, GPU resources, decoded pixels, intermediate buffers and caches | Until released or invalidated |

The session owns the document, editing context and registered view descriptions. Each client can register its own view. An automation preview can request a different size without moving the desktop camera.

The session exposes job status and output references. Workers own their temporary buffers. A GPU texture, GPUI entity or task handle never becomes a document field.

### Identity rules

- **Session ID** routes a request to an editor. **Source ID** identifies one successful load, even when a path is reopened. A separate open request ID distinguishes competing loads before either succeeds.
- **Document revision** advances once per committed edit, including undo and redo. Restoring old values gets a fresh revision.
- **Gesture ID and update number** distinguish transient drafts based on the same committed revision. **View ID and view revision** distinguish different cameras or display settings.
- **Mask ID** is stable across reordering and undo. Deleting a mask invalidates commands targeting it. IDs are never reassigned to a different mask.
- **Command ID** identifies a client request. **Job ID** identifies one execution attempt. **Event sequence** orders notifications within a session. These IDs answer different questions.

### Editing and viewing are independent

Selection and the active tool belong to the shared editing context. An explicitly targeted command can edit another mask without selecting it. Only a selection or tool command changes the shared context, except when the selected object ceases to exist.

The adjustment target is either global or a specific mask. The current tool determines how pointer input is interpreted. The overlay preference determines whether the selection is painted. Hiding the overlay changes neither the target nor the tool.

| Action | Target and tool | Presentation |
| --- | --- | --- |
| Create or edit a gradient | Select its ID and enter gradient editing | Show handles and coverage. Suspend camera gestures |
| Adjust brightness or contrast | Keep the target captured at gesture start | Suppress coverage until 500 ms after the last change |
| Move, rotate or feather a gradient | Change selection geometry | Respect the overlay preference |
| Hide panels or enter photo-only view | Preserve the editing context | Suppress editing chrome and suspend direct manipulation until restored |
| Choose Done | Return to global controls and navigation | Hide handles and coverage. Keep the local effect |
| Remove the active mask | Return to global controls and navigation | Cancel its pending timers and remove its effect |

Manual Hide takes precedence over automatic restoration. A timer carries the view, mask and suppression generation. A later adjustment replaces it. A stale timer cannot reveal another mask. Commands that would leave an unfinished gesture must first commit or cancel it explicitly.

## 4. Commands and queries

### Command processing

A command carries the session, client and command IDs, a typed operation and its arguments. Document mutations identify the source and target. Automation writes include the document revision the caller inspected. The session supplies the same preconditions for local gestures.

1. Check the client's permissions, current source, revision, target existence, supported operation and parameter ranges.
2. Reject invalid requests without changing state, starting work or adding history. Return a specific reason such as stale revision, invalid mask, unsupported adjustment or edit in progress.
3. Apply a valid request atomically. Record the affected inputs and any history entry. A no-op returns the existing revision without scheduling work.
4. Reconcile required outputs, then return a receipt with the command ID, resulting event sequence and document revision, created IDs and any pending work. Publish events after state is readable.

A receipt distinguishes an applied edit from an accepted asynchronous request. Opening a file is accepted before decoding completes. Setting brightness can be applied while its preview is still pending. A repeated command ID with the same payload returns the original receipt within the session's retry window. Reuse with different arguments is rejected.

| Command family | Representative operations | Important constraint |
| --- | --- | --- |
| Source | Open, cancel open, close | Only the latest accepted open may install a source |
| Selection and tools | Select target, enter tool, finish tool | Validate tool and target together |
| Masks | Create, change geometry, invert, remove | Return a stable ID on creation |
| Adjustments | Set brightness, exposure or contrast, reset a group | Explicit target. Levels handles remain global |
| Transactions | Begin, update, commit, cancel, undo, redo | A gesture has one owner and one target |
| View and work | Set overlay, compare, request preview, cancel job | Address a particular view or job |

A command catalog describes stable names, argument types, units, supported targets and availability. The palette uses it for discovery. Automation can inspect the same catalog. The session revalidates at execution because a displayed action may become unavailable.

### Who can issue commands?

A trusted host binds each client to a session and grants capabilities. A read-only assistant can inspect allowed settings and request a preview. Editing, changing the shared selection, cancelling another client's work and opening a file require separate permissions. An external client cannot gain access by naming a source ID or supplying a local path. The host resolves authorized source and output handles.

A palette action and a slider use the same operation descriptor. For example, Brightness takes a signed percentage from −100 to +100 and accepts a global or mask target. The palette resolves the current target when invoked. A drag resolves it once on pointer down. An AI supplies the ID it inspected. All three receive the same validation result for the same inputs.

### Queries

Queries are read-only and return a consistent snapshot with its event sequence. Reading a preview never starts a render. A client that needs new work explicitly requests it.

| Query | Result |
| --- | --- |
| Describe session | Source, committed revision, active draft, selected target, tool and available actions |
| Read adjustments or masks | Typed values, units and stable IDs for an explicit target |
| Read output | Requested and available versions, readiness, dimensions or sampling information, and a result handle |
| Inspect command or job | Correlation IDs, status, progress when known, result or structured error |

A client may read the last good preview while a new one renders. The response identifies it as stale. An automation client can require an exact committed revision and receive pending, superseded or unavailable instead of silently inspecting different pixels.

## 5. Gestures, concurrency and history

A slider drag, gradient move or future brush stroke is one edit transaction. Begin captures the owner, target, source, base revision and starting values. Updates replace draft values and request interactive previews. Commit installs the final values once and creates one undo entry. Cancel discards the draft and restores the committed view. A single palette action uses the same rules in one step.

Initially allow one document-writing gesture per session. Other clients may query, subscribe or change their own view. Conflicting writes receive an edit-in-progress response. A client must re-read state before retrying a stale write. Losing pointer capture or disconnecting the owning client cancels an uncommitted gesture.

Undo and redo restore document values and invalidate dependent outputs through the same path as an edit. Selection is reconciled if its mask disappears. Camera changes, event delivery, preview completion and overlay timers create no history entries.

## 6. Events and delivery

An event contains a session sequence, kind, relevant source and revision, and the command, gesture or job IDs that caused it. Payloads contain changed IDs or result handles. Pixel buffers stay in the imaging layer.

| Event family | Examples | Delivery rule |
| --- | --- | --- |
| Document and editing | Source installed, target changed, draft updated, edit committed, edit cancelled | Preserve transition order. Intermediate draft updates may be combined |
| Work | Job started, progress, completed, failed, cancelled, superseded | Progress is optional. Each accepted job has one terminal outcome |
| Outputs | Preview ready, histogram ready, output failed | Publish readiness only after accepting and installing a matching result |

Clients obtain a snapshot and a subscription starting immediately after its sequence in one operation. This closes the gap between reading state and listening for changes. Delivery is asynchronous and filtered. Subscribers cannot re-enter a transition. Commands issued in response to an event join the normal queue.

Each subscription has a bounded queue. Combine replaceable updates for the same gesture or job. If an ordered notification would be lost, mark the subscription as needing resynchronization. The client obtains a new snapshot and checks outstanding job IDs. Slow or disconnected clients cannot stall rendering.

A client waiting for a preview correlates by requested output and version. One command may require several jobs, several callers can share one job, and a cache hit needs no job at all. The receipt identifies a ready result or a pending request. Subscribe before issuing the command, then check the receipt and query status if events arrived before the reply.

A completed job means its work finished. A ready preview means the session has accepted pixels for a requested output. Neither guarantees that a window has presented a frame.

## 7. Jobs and scheduling

The session describes **which outputs are needed**. The scheduler owns dependencies, priority, concurrency and cancellation. Workers receive immutable snapshots and return progress, a result or an error through an internal queue. Public events are emitted by the session after it processes these messages.

### Dependencies and invalidation

```text
Source → decode and orient ─┬─→ original thumbnail
                            └─→ develop and apply local edits
                                     ├─→ input histogram → remap through global Levels
                                     └─→ global Levels → graded preview → view overlays
```

This is a dependency diagram. The GPU may fuse stages. The CPU may cache intermediate samples. Both must honor the same output definitions.

| Change | Work required | Reuse |
| --- | --- | --- |
| New source | Decode, prepare image, render requested outputs | No pixels from the previous source after installation |
| RAW noise reduction | Rebuild the affected source processing and downstream grade | Decoded sensor data |
| Mask geometry with an active effect | Recompute coverage, local result, preview and input histogram | Source processing and unchanged tone tables |
| Geometry of a neutral mask | Update handles and visible coverage | Graded image and counts |
| Local brightness | Update local tone table, graded preview and input histogram | Geometry and source samples |
| Global Levels or global basic tone controls | Update display curve and remap existing input counts | Pre-Levels samples and counts |
| Zoom or resize | Resample the view | Document grade and full-photo histogram |
| Overlay, comparison divider or clipping display | Recompose the view | Graded pixels and histogram |
| Panel visibility | Update demand for optional outputs | Document, edit target and valid cached results |

### Job lifecycle

| From | Trigger | Outcome |
| --- | --- | --- |
| Queued | Dependencies ready and a worker slot available | Running |
| Queued or running | Last requester cancels | Cancelled. Ignore any later result |
| Queued or running | Newer inputs replace an interactive request | Superseded. Schedule the latest inputs |
| Running | Valid result accepted | Completed. Install the output before notifying clients |
| Queued or running | Required dependency or execution fails | Failed. Include stage, cause and retry policy |

Cancellation ends a request immediately. Shared jobs continue for remaining requesters. A logically cancelled GPU job still occupies its physical slot until the device releases it. A retry gets a new job ID so a late completion cannot satisfy the retry.

### Execution policy

- Give interactive previews priority. Bound concurrent work per device. Start with one running and one replaceable pending request per interactive output and view. Share identical work across consumers.
- Coalesce replaceable previews and progress. Preserve ordered edits and stroke samples. A requested exact result must complete for its specified inputs or report an explicit terminal outcome.
- Track demand independently for each consumer. Closing Histogram must leave counts available to Levels, Zone System or an automation request. Release optional work when the last consumer leaves.
- Cancel queued work immediately. Running CPU jobs check cancellation at safe boundaries. Submitted GPU work may finish. Retain its resources until safe to release and reject obsolete results.
- Key each output by the inputs it actually consumes. For example, histogram counts exclude camera position and overlay visibility. Preview pixels include camera and extent. Display overlays have a separate key. A revision identifies a snapshot, while input keys allow reuse across unrelated revisions.
- Before publication, compare the result's source, output key and request generation with current demand. Reject late failures as well as late successes. Keep the last valid same-source grade visible during replacement. Never label a fallback as current.

### Failure and replacement

While opening B, keep A intact until B is ready to install. Reject edits during the pending switch. If C supersedes B, a late result from B cannot install or report an error against C. Failure leaves A available and reports the failed request. With no prior photo the session returns to empty.

A failed preview leaves the committed edit intact. Report the failing stage and whether retry is possible. A histogram failure must not block the image. On session close, reject new work, cancel pending requests, detach subscribers and release resources after in-flight use ends.

## 8. Imaging contracts

**Selection and effect.** A selection evaluates coverage from zero to one. A local adjustment owns the selection, inversion and parameter values. Zero coverage preserves the input exactly. Full coverage applies the entire effect. Inversion complements coverage. The first version retains one mask. Brush and range tools can later supply coverage through the same contract.

**Coordinates.** Store geometry relative to a canonical oriented, uncropped source. Map pointer positions through the inverse view and crop transforms. Project the same geometry into preview, histogram and full-resolution rendering. Measure distances and rotation in image pixels to preserve circles and perpendicular gradients on non-square images. Migrating the current crop-relative handles requires a conversion through the existing frame transform.

**Processing order.** Preserve BW Lab's current distinction between scene exposure and displayed monochrome tones. RAW local exposure acts in linear light before tone mapping. JPEG starts from already developed data. Local brightness and contrast apply to encoded monochrome tones before global Levels and global basic adjustments. Use the same coverage for each stage and specify rounding at output boundaries. RAW and JPEG source values need not match.

**Output boundaries.** Original and the before side of comparison bypass user edits. The graded image includes global and local edits. Red coverage, handles, clipping warnings and zone stripes are presentation only. Keep a reusable graded image when toggling an overlay. A headless request for graded pixels must include global Levels even without a display pass.

**Histogram meaning.** Input counts measure the locally adjusted image before global Levels. The displayed distribution is an estimate remapped through the global curve. Expose the sampling method and revision with the counts. See [current histogram behavior](histogram.md) for the JPEG sampling budget, RAW reduction and remapping assumptions.

## 9. Worked example — two clients, one edit

| Step | Session and scheduler | What clients observe |
| --- | --- | --- |
| 1 | The UI begins a brightness drag on mask 7 at revision 41 | The palette and AI can read the target and draft owner |
| 2 | Updates request +10, +18 and +25. The scheduler drops the pending +18 preview | The overlay pauses. The UI can show intermediate pixels |
| 3 | An AI requests a conflicting edit based on revision 41 | It receives edit in progress. The drag retains its target |
| 4 | The UI commits +25 as revision 42 | One undo entry. The committed value is immediately queryable |
| 5 | A late +10 preview arrives | Its draft key fails validation. It cannot replace revision 42 |
| 6 | The final preview completes before the histogram | The AI can inspect revision 42 without waiting for counts |
| 7 | The overlay delay expires | Only the view changes. The graded preview remains valid |
| 8 | The AI queries revision 42 and issues undo against it | Revision 43 restores the prior document values |

A palette command setting +25 directly skips the drag. It follows the same validation, history, render and event paths.

## 10. Rust boundaries and migration

Start with modules inside `opencr-core`. Keep the model and transition logic independent of GPUI and wgpu. Use Rust enums for closed command, event, target and job-state variants. Use distinct ID types so a job ID cannot be passed as a mask ID. Share large immutable inputs by reference. Keep mutable task handles and device resources inside their owning adapters.

| Boundary | Responsibility |
| --- | --- |
| Model | Validated document values, selections, adjustments and coordinate transforms |
| Session | Apply typed operations, answer queries, own transactions and emit changes |
| Planner and scheduler | Derive work from changes and demand, track keys, dispatch jobs and return results |
| Engine | Evaluate image operations on CPU or GPU and produce typed outputs |
| Adapters | Translate Luma gestures, palette actions and external requests into the same contracts |

Keep the session transition synchronous and independently testable. It returns state changes and work requests. The host runs asynchronous work outside that transition. UI resources stay on the UI thread. External adapters validate permissions and translate versioned messages at the boundary.

### Design trade-offs

- **One writer per session.** This gives competing clients a deterministic order. It requires keeping pixel loops, file I/O and GPU waits outside the transition.
- **Explicit dependencies.** A new processing stage must declare its inputs and affected outputs. That extra work makes ordering reviewable and testable without tracing callbacks across panels.
- **Shared semantics, separate backends.** RAW and JPEG can retain their existing execution strategies. A common output specification and reference tests constrain differences in image coordinates, tone order and precision.

### Adoption order

1. **Extract adjustment targeting.** Route brightness, contrast and resets through an explicit target. Preserve the target across layout changes. Verify the same edit headlessly and through Luma.
2. **Move mask operations and gestures.** Introduce stable IDs, draft ownership, commit, cancel and undo. Keep existing gradient math and controls.
3. **Unify output requests.** Move render decisions out of setters. Adapt the existing JPEG worker, RAW renderer, histogram and original thumbnail to versioned requests. Separate overlay composition from graded pixels.
4. **Expose queries and subscriptions.** Add a command palette as a second client. Drive the same scenarios through a headless automation test before selecting a transport.

Each step replaces one existing write path. Avoid maintaining a second mutable copy of the same settings during migration.

### Verification and diagnostics

- Replay a fixed command sequence through UI and headless clients. Compare document values, target, history and output keys.
- Use a fake clock and controllable workers to reverse completion order, interrupt a gesture, reopen the same file, cancel during decode and overflow a subscription.
- Test zero, partial, full and inverted coverage on JPEG and RAW. Include rotated non-square crops, zoom, comparison, global Levels and a hidden overlay.
- Verify that an overlay change schedules no histogram work and never exposes an ungraded frame. Verify that rendering completes with no subscribers.
- Trace command ID, job ID, source, revision, output key, queue time, execution time and publication decision. Measure input-to-preview latency, discarded work and peak in-flight memory before tuning concurrency.
