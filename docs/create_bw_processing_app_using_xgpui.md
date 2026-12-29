# Create BW processing app using xgpui

**Repository:** `https://github.com/gpui-luma-dev/xgpui-lab-opencr`  
**Stack:** Rust · `xgpui` (GPUI + `wgpu` / custom WGSL shaders + wide-gamut / zero-copy interop) · `xgpui-luma` (lookless controls, Shadcn/Radix look adapters, color controls, plots)

---

## 1. Overview & Goal

Build **OpenCR BW Lab**—an open-source, GPU-accelerated, non-destructive black-and-white darkroom application powered by **`xgpui`** and **`xgpui-luma`**.

Inspired by the core signal-processing fundamentals behind classic silver-gelatin emulators (without cloning proprietary presets, LUTs, or U-Point trademarks), the app provides:
- **Linear-RGB spectral color filter simulation** (continuous hue wheel + classic Wratten glass filter weights).
- **Edge-aware multi-scale micro-contrast ("Structure")** via an $O(N)$ separable Guided Filter in WGSL.
- **Film characteristic curve emulation** ($D\text{-}\log E$ 1D LUTs) + luminance-weighted film grain.
- **True GPU raster-based masking** (single-channel `R8Unorm` / `R16Float` mask stack with capsule-SDF brushes, linear/radial gradients, pre-B&W chroma/luma range masks, boolean ops, and luminance-guided edge refinement).
- **Interactive Zone System overlay** (Ansel Adams Zones 0–X heatmap) and live luminance histogram.

---

## 2. Leveraging `xgpui` & `xgpui-luma`

Instead of reinventing rendering, windowing, or UI primitives, map each layer of the B&W lab directly to the existing ecosystem crates:

### Framework Layer (`xgpui`)
| Crate | Role in `xgpui-lab-opencr` |
| :--- | :--- |
| **`xgpui-gpu-interop`** | Zero-copy presentation of our custom 32-bit float (`rgba32float` / `rgba16float`) B&W compute pipeline output directly inside the `xgpui` window without CPU readback. |
| **`xgpui-color`** | Standalone CPU color math + reusable WGSL color math (`OkLab`/`OkLCh`, linear-to-display transforms, optional ICC parsing) for accurate spectral mixing and pre-B&W chroma range masks. |
| **`xgpui-gamut`** | Explicit linear-P3 / wide-SDR content rendering for the canvas while keeping UI chrome in standard sRGB. |
| **`xgpui-canvas`** | Native spatial viewport with `f64` camera for smooth zoom/pan across high-megapixel images and split-screen before/after comparison. |
| **`xgpui-media`** | Large image loading/decoding and baseline color adjustment primitives. |
| **`xgpui-shader`** | Portable WGSL integration for custom preview overlays (Zone System heatmap, mask rubylith overlay, animated brush cursors). |
| **`xgpui-shell`** | Desktop-aware window frame and app-composed title bar. |

### UI & Control Layer (`xgpui-luma`)
| Crate | Role in `xgpui-lab-opencr` |
| :--- | :--- |
| **`xgpui-luma`** | Lookless controls, layouts, focus, sliders, toggles, tabs, layer/mask stack lists, and undo/redo chrome. |
| **`xgpui-luma-look-shadcn`** *(or `radix`)* | Darkroom-friendly neutral dark theme, CSS tokens, and styled builders so controls remain color-neutral against the B&W canvas. |
| **`xgpui-luma-color`** | Color fields, rings, and sliders—ideal for the **continuous spectral filter hue wheel** and **split-toning tint pickers**. |
| **`xgpui-luma-plot`** | Real-time **luminance histogram**, **Zone 0–X distribution bar**, and interactive **$D\text{-}\log E$ film characteristic curve** visualization. |

---

## 3. Architecture & Render Pipeline

Run the entire image-processing graph in **linear floating-point space** on the GPU so filter math remains physically consistent and free of 8-bit banding:

```text
[Linear RGB Source Texture]
        │
        ├─► Pre-B&W Chroma Range Mask (OkLab ΔE) ──┐
        │                                          ▼
        ▼                                  [Raster Mask Stack]
1. Spectral Channel Mixer                  • Capsule-SDF Brush
   (Normalized wR, wG, wB weights;         • Linear / Radial Gradients
    interpolated by mask BEFORE curve)     • Luma Zone Range
        │                                  • Boolean Ops (Add/Sub/Intersect)
        ▼                                  • O(N) Guided Mask Refinement
2. Multi-Scale Edge-Aware "Structure"
   (Separable Guided Filter: Fine + Coarse radii)
        │
        ▼
3. Zone-Aware Tonal Controls
   (Dynamic Brightness, Soft/Hard Contrast, Amplify Whites/Blacks)
        │
        ▼
4. Characteristic Film Curve (1D LUT) & Split Toning
        │
        ▼
5. Luminance-Dependent Film Grain & Optical Vignette
        │
        ▼
[xgpui-gpu-interop Zero-Copy Texture] ──► [xgpui-canvas Viewport]
```

### Key Technical Contracts
- **Parameter Interpolation vs. Pixel Blending:** Interpolate **spectral filter weights** and **Structure gain** by the active mask *before* the tone curve runs to prevent muddy transitions; use pixel output blending for exposure/dodge/burn adjustments.
- **Sparse Tiled Mask Evaluation:** Partition the image into `64×64` tiles; compute per-tile `min(M)` / `max(M)` via parallel reduction and skip local layers completely when `max(M) == 0.0`.
- **Non-Destructive Document Model:** Serialize all global params, film LUT IDs, and raster mask layers into a compact JSON/struct state.

---

## 4. Application Layout (UI Wireframe)

- **Top Bar (`xgpui-shell`):** Document name, Open/Export, Undo/Redo, Before/After Split Toggle, Zone System Overlay Toggle (Zones 0–X), Mask Overlay Toggle (Rubylith / B&W Matte).
- **Center Viewport (`xgpui-canvas` + `xgpui-gpu-interop`):** Hardware-accelerated zoom/pan canvas with live brush cursor SDF preview and split-screen divider.
- **Right Inspector (`xgpui-luma` + `xgpui-luma-color` + `xgpui-luma-plot`):**
  1. **Histogram & Zone Meter** (`xgpui-luma-plot`)
  2. **Spectral Filter** (Hue wheel via `xgpui-luma-color`, Strength slider, Wratten preset buttons: Neutral, #8 Yellow, #15 Orange, #25 Red, #11 Green, #47 Blue)
  3. **Tone & Structure** (Dynamic Brightness, Contrast, Amplify Whites/Blacks, Fine & Coarse Structure)
  4. **Film & Grain** (1D Curve LUT selector + interactive curve plot, Grain Amount/Size, Split Toning swatches)
  5. **Raster Masks Stack** (Add Brush / Linear / Radial / Chroma Range / Luma Range, Boolean mode selector, Guided Edge-Snap strength, Invert, Opacity)

---

## 5. Milestones & Acceptance Criteria

- [ ] **M1 — Project Scaffold & GPU Interop:** Set up workspace dependencies matching compatible `xgpui` and `xgpui-luma` versions. Load a test image via `xgpui-media`, display it via `xgpui-gpu-interop` inside `xgpui-canvas`, and render a neutral darkroom shell using `xgpui-luma-look-shadcn`.
- [ ] **M2 — Spectral Filter & Film Pipeline:** Implement fused WGSL compute/fragment pass in linear space with continuous hue wheel, Wratten presets, dynamic brightness, film curve 1D LUTs, and luminance-masked grain. Wire controls to real-time histogram via `xgpui-luma-plot`.
- [ ] **M3 — Fast $O(N)$ Structure Pass:** Implement two-pass separable Guided Filter (horizontal + vertical box blurs) for Fine (`r = 4px`) and Coarse (`r = 32px`) edge-aware detail enhancement without halos.
- [ ] **M4 — Non-Destructive Raster Mask Engine:** Implement `R8Unorm` / `R16Float` mask stack with:
  - GPU capsule-SDF brush stamping (zero-latency dragging)
  - Linear/radial gradients
  - Pre-B&W OkLab chroma range & luminance zone range masks
  - Add / Subtract / Intersect compositing + Guided Filter edge snapping
  - `64×64` sparse tile culling
- [ ] **M5 — Darkroom Overlays & Export:** Add toggleable Ansel Adams Zone System (0–X) overlay, mask matte preview, before/after wipe, and full-resolution 16-bit PNG/TIFF export.
- [ ] **M6 — Documentation & Benchmarks:** Verify 120fps interactive scrubbing on 4K images and document WGSL shader timing breakdown.

---

## 6. Out of Scope (v1)
- Legacy Control Point / U-Point UI paradigms (intentionally replaced by raster masking).
- Proprietary preset/LUT cloning or reverse-engineering.
- Full RAW catalog / DAM library management (single-image lab focus).