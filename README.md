# xgpui-lab-opencr
XGPUI Experimental Camera Raw

Photolab is a GPU photo develop prototype built on
[XGPUI Luma](https://github.com/gpui-luma-dev/xgpui-luma). It was split from
`apps/photolab` in that repository, with its history.

## Run

```bash
just run
```

`just test`, `just clippy` and `just fmt` cover the checks.

## SDK version

The Luma crates are git dependencies pinned to one commit in `Cargo.toml`.
To update, change all three `rev` values together.
