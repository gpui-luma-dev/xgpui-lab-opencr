# BW Lab — Base, adjustment layers and change tracking

**Status — Proposed design.** This extends the [editor session architecture](architecture.md). The implementation map describes the three-mask experiment at `0b33a7f`. The phases below describe future work.

> A photographer can use BW Lab for years with just the Base layer, and discover the power of layers naturally when they need a local adjustment. No additional workflow burden until they choose it.

Open a photograph and start editing immediately. Base is selected. Adjustments and Levels are ready. The photographer never has to create a layer, choose a mask or confirm a processing recipe to begin.

The central rule is **selection changes where the next edit goes. It never changes the developed pixels.** A selection may change the handles, overlay and control values on screen. The composite, its histogram, the history cursor and the save point stay put.

[Workflow](#the-workflow-that-must-work-first) · [Source and layers](#what-belongs-to-the-photograph) · [Desktop](#the-desktop-contract) · [Change tracking](#change-tracking-and-editing-context) · [Session map](#map-to-the-existing-editor-session) · [Implementation plan](#phased-implementation)

## The workflow that must work first

A photographer brightens the whole photograph, adds light to a face, then decides the background is too bright. They return to Base without losing their work on the face.

| Action | What the controls show afterward | Committed history |
| --- | --- | --- |
| Open a photograph | Base selected, Brightness 0 | Clean starting node |
| Drag Brightness to +20 | Base +20 | Base · Brightness 0 → +20 |
| Set Contrast to +15 | Base +20, Contrast +15 | Base · Contrast 0 → +15 |
| Choose **+ Layer → Radial Gradient**, draw an ellipse and name the layer Subject | Subject selected, Brightness 0, Contrast 0, ellipse handles visible | Create Subject with radial mask |
| Drag Brightness to +40 | Subject +40 | Subject · Brightness 0 → +40 |
| Change Feather from 35% to 65% | Subject +40, radial component selected | Subject · Radial · Feather 35% → 65% |
| Select **Base** | Brightness +20, Contrast +15, no mask handles | Unchanged |
| Drag Brightness back to +10 | Base +10, Contrast +15 | Base · Brightness +20 → +10 |
| Select **Subject** again | Brightness +40, Contrast 0, Feather 65% | Unchanged |

The face now receives the Subject adjustment over the revised Base result. Its stored +40 stays fixed. The displayed pixel value depends on the input tone, the adjustment curve, coverage and opacity. Adding the two slider numbers would give the wrong result.

**Undo from the last row** restores Base to +20. A second Undo restores the Subject feather to 35%. A third restores Subject brightness to 0. A fourth removes Subject. Redo restores the same layer and component identities. The two selection clicks never appear in this sequence.

Use this sequence as a shared fixture for the desktop, a headless session and an independent client. Compare document values, control bindings, history labels, save state and rendered samples after each step.

## What belongs to the photograph

| Object | Owns | Rules |
| --- | --- | --- |
| Source | Original asset reference, input metadata, processing choices and their resolved values | One per photograph. Always processed first. Cannot be hidden, moved or masked. |
| Base | Global BW development, basic adjustments and Levels | Permanent first tonal layer. Always enabled, full strength and unmasked. Reset leaves Source and upper layers intact. |
| Adjustment layer | Stable ID, name, enabled state, opacity, blend mode, its own basic adjustments and Levels, optional mask | Ordered above Base. Starts neutral at 100% opacity with Normal blending. An unmasked layer acts globally at its position. |
| Mask | Ordered components and optional inversion of the combined result | Defines the coverage of one layer. All components share that layer's adjustments. |
| Component | Stable ID, kind, geometry or selection parameters, feather, inversion and combination operation | Editable independently. A component has no tonal controls of its own. |

Layer names and list positions can change. Commands, history and saved references use stable IDs. Allocate fresh IDs on creation and duplication, preserve IDs on reorder, restore them on Undo, and never reuse deleted IDs for unrelated objects. Reopening a saved document preserves object IDs and creates a fresh session identity.

### Showing Source work

Keep **Source** collapsed beneath Base. Its summary identifies the input format and any overrides. Expanding it answers *what was done to this photograph before I started editing?*

| Example row | Information to show |
| --- | --- |
| Decode and demosaic | Input format, decoder and effective method, with the origin of that choice |
| Camera profile and white balance | Resolved profile, as-shot values and any user override |
| Lens correction and orientation | Metadata applied, unavailable correction data, current override |
| Noise reduction | Effective values and whether they came from defaults or the user |

Record the import recipe once as the baseline. Distinguish file metadata, application defaults, automatic choices and explicit overrides. Show the resolved value behind “Auto” and retain the relevant processing version and profile reference for reproducibility. Flag a missing profile or changed processing version on reopen. Do not silently substitute a new result.

For JPEG, identify processing already baked into the file. Only offer controls the current input and engine support. Informational rows are read-only. A user changing a supported Source setting creates a named history entry, for example **Source · White balance · As Shot → 5200 K**. A decode retry, preview refresh or cache rebuild creates no history. Show progress and failures separately. A failed Source change keeps the previous usable image and recipe.

## The desktop contract

Use one Layers panel with expandable masks. Keep its existing dock position and startup visibility. A fresh production document has only Base and collapsed Source. Keep the current three examples as an explicit test fixture once the new model takes over.

| Intent | Action | Result |
| --- | --- | --- |
| Make an independent adjustment | **+ Layer → Global**, **Linear Gradient** or **Radial Gradient** | Create a neutral layer. For a local layer, draw its first component in the same transaction. Escape cancels the whole creation. |
| Refine the same adjustment | **+ Mask** on a layer, then choose an operation and shape | Add a component to that layer. Keep its tonal settings and identity. |
| Work on a different layer | Select its row | Bind Adjustments and Levels to that layer and leave the previous geometry tool. Other layers stay visible. |
| Edit geometry | Select a component's pencil | Show only its handles. The tonal controls continue to name and edit its parent layer. |
| Finish drawing | Finish the tool | Hide handles and retain the parent layer selection. Select Base explicitly to edit Base. |
| Inspect coverage | Toggle the neutral eye on a component | Change only this view's overlay. The photo and export stay unchanged. |
| Compare a layer's contribution | Toggle layer visibility | Enable or bypass the layer in the composite. This is an undoable, saved document edit. |

Use distinct accessible names and tooltips for **Show mask overlay** and **Enable layer**. A row's expansion, selection highlight and overlay visibility are independent. Keep the existing neutral pencil, eye and trash treatment. Always show the destination in panel headings, for example **Adjustments · Subject** and **Levels · Subject**. Source selection shows source settings in place of tonal controls.

Removing the final component can unexpectedly turn a local adjustment into a global one. Offer explicit choices to remove the layer, convert it to a global adjustment or cancel. Removing a component from a larger mask leaves its siblings intact. Deleting a selected layer falls back to the next surviving layer below it, ultimately Base. Deleting a selected component returns to its parent. Reconcile every affected context before publishing the next snapshot.

### Combining components

Evaluate components in displayed order. The first component supplies the starting coverage. For later components, let **a** be accumulated coverage and **b** be the next feathered component's coverage after its own inversion. Both range from 0 to 1.

| Operation | Proposed coverage | Example with a = 0.8 and b = 0.5 |
| --- | --- | --- |
| Add | max(a, b) | 0.8 |
| Subtract | a × (1 − b) | 0.4 |
| Intersect | min(a, b) | 0.5 |
| Exclude | abs(a − b) | 0.3 |
| Invert combined mask | 1 − a, applied last | 0.2 |

These are proposed soft-edge conventions. Add and Intersect preserve an identical feathered selection. Subtract attenuates the existing selection in proportion to the incoming coverage. Verify overlaps visually before freezing the document format. When the first component is removed or reordered, the new first component becomes the starting coverage and its operator is inactive. Preserve the operator for subsequent reordering.

For example, a Sky layer starts with a linear gradient. Subtract a radial component over a bright dome, then intersect with a luminosity range when that tool becomes available. Changing Sky contrast affects the entire combined selection once. A separate Subject layer can brighten the dome independently. Brush, subject detection and luminosity selection are later component types.

## Change tracking and editing context

### Four kinds of state

| State | Shared by | Examples | Effect of changing it |
| --- | --- | --- | --- |
| Committed document | All clients | Source recipe, ordered layers, geometry, adjustments, enabled flags | New history node and revision on change |
| Editing context | One client or window | Selected layer and component, active tool, binding generation | Rebind controls and update context observers |
| View and workspace | One view or desktop | Overlay, comparison, zoom, expanded rows, dock layout | Refresh presentation as needed |
| Draft and runtime | Writer and session coordinator | Pending slider value, transaction owner, worker inputs, cached pixels | Replaceable preview, one commit or cancellation |

Keep one writer. Other contexts can select unrelated objects and inspect committed content while a draft is active. Only the writer sees its private draft. Never let a desktop control read another client's draft or write a value back during synchronization.

### Returning to Base safely

1. At gesture start capture the session, context, document revision, binding generation, destination IDs and field. The transaction keeps that destination for its lifetime.
2. While dragging, apply updates only to the captured draft. A temporary pan suspends and resumes that transaction. Escape or lost capture cancels it.
3. A deliberate desktop row change finishes a valid slider gesture before switching. Cancel an incomplete shape with no valid geometry. If the current edit cannot finish, keep the original binding and explain why. A client requesting a conflicting switch directly receives the existing busy rejection.
4. Publish one coherent snapshot of the new selection. Rebind values, reset buttons, labels, Levels input, thumbnail and handles together, with control callbacks suppressed. A valid click on Base never copies Subject values to Base.
5. Reject late input from the old binding, including **Base → Subject → Base** with no intervening edit. A revision and target comparison alone cannot detect that round trip. Use a per-context binding generation for selection-bound events and transaction IDs for drag updates.

An explicit script command addresses an object by ID and expected revision without moving the desktop selection. Reject missing objects and mismatched parent/component pairs. Never redirect a stale write to the fallback selection. Validate a whole batch against its staged document before publishing anything.

### What changed, what is unsaved, what Undo will do

- **Non-default** compares a field to its neutral value or captured Source baseline. Show a small marker by the field and aggregate it to its group. A layer can contain a mask and still have neutral tonal settings.
- **Unsaved** compares the current history node with the last successfully written node. Show this at document level. Saving preserves non-default indicators. Undo back to the saved node clears the unsaved indicator even though the revision increases.
- **History** is one chronological sequence across Source, Base, layers and clients. Record affected IDs, a human-readable name at edit time, field or structural action, before/after values and author. A drag commits once. Rejected, cancelled and unchanged edits add nothing. A new edit after Undo discards Redo.
- **Undo destination** is a desktop policy to test. Show the next entry's label and author before traversal. After local Undo or Redo, follow the affected object if it exists, otherwise its surviving parent or Base. Leave drawing tools inactive. Other clients keep valid selections. A remote traversal never steals desktop focus.

A save pins the exact node being written. If a photographer edits Base while Subject is being saved, completion marks the older node saved and the current document stays dirty. Preserve the session's existing close and replacement checks for pending writes. Persist editable content and the import baseline. Restoring the entire undo stack across launches is outside this proposal.

## Map to the existing editor session

Keep one session per photograph and one command path for desktop and clients. The most important migration is moving the selected mask out of shared document content.

| Existing implementation | Current behavior | Proposed change |
| --- | --- | --- |
| [Document and Session](../crates/opencr-core/src/editor.rs), [adjustment validation](../crates/opencr-core/src/editor/adjustments.rs) | Document holds Levels, an active gradient and the other slots. Basic adjustments reside in Levels or the active gradient. | Give Source, Base, each layer and each component explicit ownership. Store each layer's basic values and curve together. Extract geometry from the current gradient's tonal values. |
| [GradientLayers](../crates/opencr-core/src/engine/gradient.rs), [viewport gradient tools](../crates/opencr-core/src/viewport/gradient.rs) | Three GPU slots preserve compositing order. Selecting a mask swaps the active value and calls Session installation on the same node, advancing the shared revision. | Store the full ordered collection once. Resolve a context's IDs into that collection. Selection advances only that context's generation. GPU slot assignment becomes a rendering detail. |
| [Targets, commands and drafts](../crates/opencr-core/src/editor.rs), [desktop adapter](../crates/opencr-core/src/viewport/editing.rs) | Photo and Gradient targets are per context. Commands check revision and target. Drafts have an owner, tool and transaction ID. | Address Source, a layer including Base, or a component and its parent. Keep component focus separate from the tonal destination. Pin both during a gesture. |
| [History and save points](../crates/opencr-core/src/editor.rs) | Entries expose Levels and mask change flags. History retains up to 256 fixed-size changes with before/after content. | Retain linear history and node identity. Add affected IDs and field summaries. Share unchanged immutable layer data across snapshots and bound retained memory as collections grow. |
| [View state](../crates/opencr-core/src/editor/view.rs), [operations](../crates/opencr-core/src/editor/operations.rs), [results](../crates/opencr-core/src/viewport/results.rs) | Views own overlay flags. Jobs capture document, revision, node, target, optional draft and view. | Pin the component ID for overlay work. Invalidate only dependent results. A late overlay cannot appear over a newly selected mask. Document-only renders survive a selection change. |
| [Client commands](../crates/opencr-core/src/editor/clients/commands.rs), [observation](../crates/opencr-core/src/editor/clients/observe.rs) | Clients select targets, submit batches, observe snapshots and wait for versioned results. | Expose ordered IDs, object queries, explicit destinations and structural edits. Emit context changes independently of committed changes. Preserve grants, leases and exact-result waits. |
| [Opening and replacement](../crates/opencr-core/src/viewport/lifecycle.rs), [viewport installation](../crates/opencr-core/src/viewport/mod.rs) | The viewport prepares RAW or JPEG, captures as-shot data and seeds a fresh session. | Capture the Source baseline and initialize Base on successful open. Keep generation checks. Expose source processing separately from desktop appearance. |
| [BW Lab workspace](../apps/bwlab/src/workspace/mod.rs), [mask cards](../apps/bwlab/src/workspace/masks.rs), [panel binding](../apps/bwlab/src/workspace/panel.rs) | A viewport observer synchronizes Luma controls. The panel uses fixed slots and the selected mask owns the editing controls. | Bind rows by stable ID. Use the same selection snapshot for headings, enabled actions and values. Keep Luma controls and existing docking behavior. |
| [Levels and histogram](../crates/opencr-core/src/viewport/histogram.rs), [JPEG preview](../crates/opencr-core/src/viewport/jpeg_preview/render.rs), [GPU grade](../crates/opencr-core/src/engine/shaders/common.wgsl) | Local tone adjustments currently precede the final global Levels mapping. Levels controls target the photo even during mask editing. | Evaluate Base first, then each enabled layer in order. Bind Levels to the selected layer. Keep the composite histogram separate from the selected layer's input histogram. |

### Rendering and compatibility

Evaluate Source once, then Base, then layers from bottom to top. For the first release support Normal blending. Each layer evaluates its tonal adjustments against the composite entering that layer. Interpolate between that input and its adjusted result using **opacity × combined coverage**. An unmasked layer has coverage 1. Disabled layers, zero opacity and identity adjustments pass the input through unchanged. An overlay is applied only for presentation.

A Base edit invalidates every dependent layer. A Subject edit reuses the input below Subject and recomputes Subject and everything above it. A geometry change invalidates its mask and dependent pixels. Reordering starts invalidation at the earliest changed position. The initial implementation may recompute the entire stack for correctness. Optimize only after measuring it.

Histogram and Zone System describe the resulting photograph without handles, overlays or clipping paint. Levels shows the input to the selected layer, clearly labeled. A single remap of whole-image histogram bins cannot reconstruct a spatially masked result. Validate JPEG previews, zoom overviews, RAW display, client results and exports against the same composition rules. The Original view retains the imported reference regardless of later Source overrides.

**Compatibility risk.** Applying Base before local layers can change pixels for an existing combination of global and local adjustments. Preserve the current order during the identity migration. Compare the new pipeline against neutral, Base-only, single-mask and overlapping-mask fixtures before enabling it. For any legacy saved recipe, preserve its processing version until an explicit conversion is available. Never silently accept a changed color baseline. Keep the other applications' paths unchanged.

For the three-mask fixture, map each occupied slot to one independent adjustment layer with one component, in slot order. Keep its local tonal values, inversion and geometry. Do not merge all three into one mask. Retain any existing exposure value for rendering and round trips without restoring the Exposure control.

## Phased implementation

Each phase should leave a usable editor. The first milestone is a reliable return to Base. Additional mask tools can wait.

| Phase | Work | Exit criteria |
| --- | --- | --- |
| 0 · Capture today's behavior | Add the worked sequence, delayed-event cases and RAW/JPEG reference fixtures. Record current order and distinguish the demo from a fresh import. | Demonstrate the shared-selection revision problem. Establish reference output for Base alone and overlapping gradients. |
| 1 · Identity and selection | Introduce stable layer and component IDs behind the current three rows. Move selection to each context. Keep the old rendering order and limits temporarily. | Two clients select different masks without moving each other's controls. Selection leaves revision, node, pixels and history unchanged. A delayed Base event after a round trip is rejected. |
| 2 · Base and independent layers | Introduce permanent Base, ordered layers, per-layer Basic and Levels, explicit command destinations and structured history. Bind desktop controls from one snapshot. Support create, select, remove and Undo with existing linear and radial geometry. | The worked sequence passes for desktop and clients. Reset targets only the named group. Cancelled creation leaves no empty layer. Undo restores deleted IDs. Fresh imports start on Base. |
| 3 · Composite rendering | Implement Base-first Normal blending, layer opacity, visibility and reorder. Replace fixed rendering slots with a bounded execution plan. Implement composite and layer-input histograms. | Validate overlapping adjustments in both orders, identity, disabled layers and opacity endpoints. Switching selection changes no developed pixel. RAW, JPEG, histogram and client results agree within documented tolerances. No silent truncation at three layers. |
| 4 · Composable masks | Add multiple components, the four binary operations, inversion and component reorder. Expose them inside the Layers panel. | Test soft edges, operation order, component removal, last-component choices and Undo. Changing a component never changes another layer's parameters. |
| 5 · Source and persistence | Surface the import recipe, enable supported overrides, add non-default indicators and persist a versioned document with stable IDs. Reuse operation and close coordination. | A saved document reopens with the same recipe, IDs and output. A late save marks only its pinned node. Failed processing, missing profiles and failed writes leave a recoverable document. |
| 6 · Adoption | Run the same scenarios through Luma and the client API, verify performance and memory limits, then retire the slot adapter. | No regression in Base-only editing, other applications or client isolation. The three-layer fixture remains available for testing. |

Capture the Source baseline and processing version when defining the document in Phase 2, even though the Source controls arrive later. During Phase 2, exercise per-layer Levels in the new model and keep the existing desktop Levels control explicitly labeled Base until the renderer supports local curves. Enable the new evaluation order and local Levels together once Phase 3 passes. Phase 5's persistence format depends on settled component semantics. Brush masks, AI selection, layer groups, raster layers and additional blend modes are outside these phases.

### Verification and decisions to review

Run headless session tests with deterministic workers and zero subscribers. Exercise stale commands, cancelled and suspended gestures, deletion during a pending result, and Undo through a save point. Extend [desktop parity tests](../apps/bwlab/src/workspace/tests/client_parity.rs) and [capture tests](../apps/bwlab/src/workspace/tests/suspension.rs). Check the dock at normal and narrow sizes, both themes, keyboard navigation and reset labels. Follow repository checks for implementation changes, including `just test-gpu` on the Mac for rendering work.

Three decisions need evidence before release.

1. **Undo focus.** Try following the affected object versus keeping the current selection. Verify that photographers can predict the next slider's destination after Undo.
2. **Soft edges and blending.** Review the proposed coverage math on feathered overlaps and choose the tonal interpolation space using real photographs and measured samples. Capture the decision in the processing version.
3. **Resource limits.** Measure interactive latency, GPU memory and history retention with realistic layer counts. Set an explicit supported limit and explain it before creation would exceed it.
