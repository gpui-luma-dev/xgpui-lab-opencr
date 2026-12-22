# xgpui-lab-opencr repository instructions

## Scope

An experiment platform for testing image processing using xgpui. Read the
relevant source before changing it, and keep responses concise.

## Repository map

| Path | Start here for |
| --- | --- |
| `crates/opencr-core/` | Raw decoding, color science, GPU pipeline, viewport and develop sliders. |
| `crates/parley/` | Starts an app on the Parley text system. |
| `apps/opencr/` | The develop window and `--render`. |
| `apps/darkroom/` | The Darkroom studio. |

`opencr-core` holds what both apps use. An app does not depend on the other app.
Build interactive controls with XGPUI Luma controls, not styled `div` elements.
When the SDK blocks a feature, propose the SDK change before working around it.

## GUI approval

Obtain explicit user approval before launching an app or running anything that
opens a window. Approval to implement, build or test covers headless work.

## Validation

- While iterating, run `just check` and focused tests.
- Before opening a PR, run `just fmt`, `just clippy` and `just test`.
- After changing the engine or shaders, also run `just test-gpu`. CI does not.
- For a reproducible bug, add a test that fails before the fix.
- Accept a changed color baseline only when the change in output is intended:
  `OPENCR_UPDATE_BASELINE=1 cargo test -p opencr-core colorchecker`.

## SDK version

The Luma crates are git dependencies pinned to one commit in the root
`Cargo.toml`. Change all three `rev` values together.

## Git

- Work on a branch and open a PR to `main`. Do not push to `main` directly.
- Do not merge or close PRs without the user's explicit approval.
- Delete a branch once its PR merges. Ask before deleting unmerged work.
- CI's macOS job is switched off, so CI runs no tests. Run `just fmt`,
  `just clippy` and `just test` on a Mac before merging.
