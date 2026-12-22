# xgpui-lab-opencr

Experiment platform for testing image processing using xgpui.

It holds two experimental raw photo apps built on
[XGPUI Luma](https://github.com/gpui-luma-dev/xgpui-luma). Both open DNG files
and process them on the GPU. Expect changes and rough edges.

| App | What it is |
| --- | --- |
| `opencr` | Develop sidebar with a histogram, crop and geometry tools. Also renders to PNG without a window. |
| `darkroom` | Alternative studio with three layout concepts: spatial, vector and graph. |

![The darkroom app developing a photo of colorful umbrellas, with a histogram, tone and color controls on the right](docs/darkroom.webp)

*The `darkroom` app.*

## Layout

| Path | Contents |
| --- | --- |
| `crates/opencr-core/` | Raw decoding, color science, GPU pipeline, image viewport and develop sliders. |
| `crates/parley/` | Starts an app on the Parley text system. Copied from xgpui-luma. |
| `apps/opencr/` | The `opencr` app. |
| `apps/darkroom/` | The `darkroom` app. |
| `docs/` | Screenshots. |

## Run

You need a stable Rust toolchain, a GPU and [`just`](https://github.com/casey/just).
Development happens on macOS. CI compiles Windows and Linux, but the apps have
not been run there.

```bash
just opencr photo.dng
```

```bash
just darkroom photo.dng
```

Render one frame to a PNG without a window:

```bash
just opencr --render out.png photo.dng --exposure 0.5
```

## Checks

`just test`, `just test-gpu`, `just clippy` and `just fmt`. The GPU tests are
ignored by default and do not run in CI.

## SDK version

The Luma crates are git dependencies pinned to one commit in the root
`Cargo.toml`. To update, change all three `rev` values together.

## History

This code began as `apps/photolab` in xgpui-luma and was split out with its
history.

## License

The code in this repository is [MIT](LICENSE) licensed.

Dependencies keep their own licenses. In particular, the raw decoder
[`rawler`](https://crates.io/crates/rawler) is LGPL-2.1 and is linked
statically, so check its terms before distributing a binary. Icons come from
[Lucide](https://lucide.dev) (ISC).
