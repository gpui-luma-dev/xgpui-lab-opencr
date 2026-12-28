# How BW Lab schedules the histogram

Follow a photo from **Open** to **Panels → Histogram**.

1. [Viewport::open_path](../crates/opencr-core/src/viewport/mod.rs) clears the previous counts and sends decoding to GPUI's background executor. The UI installs the decoded photo and requests its first frame before requesting counts. A slow histogram cannot hold up decoding or installation of that photo.
2. [Workspace::sync_photo_panels](../apps/bwlab/src/workspace/mod.rs) tells the viewport whether the plot is needed. New jobs stop when all three consumers are hidden or collapsed, including during Shift-Tab and photo-only full screen. A job already running may finish.
3. [The viewport scheduler](../crates/opencr-core/src/viewport/histogram.rs) starts at most one job per viewport. The foreground task awaits its result, leaving the event loop free. Only the foreground task updates the cached counts and requests a redraw.
4. [The plot](../crates/opencr-core/src/histogram_view.rs) draws four sets of 256 bins. Moving the panel, zooming, or hiding and revealing an unchanged plot reuses those counts.

## Where the time goes

An async block runs on whichever executor polls it. A long pixel loop inside a foreground task would still freeze input. Moving work off the UI thread helps responsiveness, while limiting the amount of work protects CPU, memory bandwidth and GPU time.

- **JPEG** shares the decoded pixels through an Arc. [One background task](../crates/opencr-core/src/engine/histogram.rs) counts every pixel up to 262,144. Above that it picks one pixel in each of 262,144 equal portions of the raster. The sample is repeatable, but very rare highlights or shadows can be missed.
- **DNG** uses the existing reduced-resolution [GPU pass](../crates/opencr-core/src/engine/gpu/display.rs). The UI prepares and submits commands. The GPU still shares time with rendering. A background task waits for the 4 KiB of bin counts.

## If the photo changes mid-count

Suppose A is running and B then C load before A finishes. The viewport clears the plot, marks A's result for discard and remembers that a count is due. When A finishes, the scheduler reads the current photo C. It holds no queued job for B. For edits to the same photo, intermediate counts can still appear during a drag, followed by a count using the latest settings.

To measure the JPEG path headlessly, run `OPENCR_JPEG=/path/to/photo.jpg cargo test --locked -p opencr-core opens_jpeg -- --nocapture`. The timer starts after decoding with the histogram hidden and ends once the test executor settles after reveal. It excludes native window presentation.

## Zone System mask

Each swatch toggles one of eleven equal bands of displayed luminance. The channel buttons change the graph only. The checkmark hides or restores all selected bands together. Hiding the panel also hides the hatch.

The histogram loses pixel locations when it counts bins. To locate matching pixels, the DNG display shader checks luminance along diagonal lines after grading. JPEGs use a separate transparent layer built by [one background worker](../crates/opencr-core/src/viewport/jpeg_preview/mod.rs). With neutral Levels it samples only stripe positions in the visible viewport, with the longer side capped at 1920 pixels. With neutral Levels the hatch layer disappears during zoom until the latest matching layer is ready. Neither path counts the red stripes in the histogram.

## BW Lab originals

BW Lab starts each new file in neutral black and white. The main image, histogram and zone mask follow that conversion. The Original Image panel stays in color.

- **JPEG** uses GPUI's grayscale draw flag for the main image. Both views reference the same decoded color frame. Sampling and hatching apply the same channel weights as GPUI to the encoded RGB values.
- **DNG** starts with saturation at −1 in the existing RAW pipeline. Opening the Original Image panel submits one as-shot color render at up to 512 pixels on its longest edge. A background worker waits for the GPU and converts the result to the thumbnail's pixel format. Reopening the panel reuses that thumbnail. Opening another file drops the task that would publish the old one.

## Levels

Levels adjusts encoded display tones. The planned film characteristic curve operates on log exposure and needs its own input domain and position in the processing pipeline. Both can use the same XGPUI curve primitives.

The panel keeps its input histogram fixed while you drag. Luma Plot draws the luminance area and grid. Luma buttons handle dragging and keyboard input. Five ordered points define the adjustment. In `xgpui-curve`, `FunctionalCurve::monotone` evaluates those points and `SeriesCurve::MonotoneX` draws the corresponding cubic segments. The graph and pointer input share one transform. Moving black or white holds the output at the endpoint beyond that point.

The engine samples the full display range at 256 positions. DNGs cache the float table across camera and divider changes. The display shader interpolates between entries before zone hatching. JPEG Levels samples the decoded original at physical display pixel centers using the neutral sprite’s bilinear filter. The worker caches visible tones with four fractional bits and interpolates the float table before rounding to a display byte. A curve drag reuses those samples. A camera change replaces them. The adjusted frame stays at native display resolution up to about 24 megapixels and 16,384 pixels per side.

While zooming with Levels active, the last adjusted frame follows the camera. A smaller adjusted overview covers newly exposed edges until fresh detail arrives. The overview and neutral zone hatching use XGPUI Media’s reduced mip chain. Compare draws the original from the untouched JPEG.

The Histogram and Zone System panels estimate the adjusted tonal distribution from cached input counts. Each bin represents a range of tones. The engine locates each output bin boundary in the float table and apportions the input counts at that boundary. Rounding the running total preserves the sample count. This avoids artificial gaps when Levels stretches a range and avoids a photo-wide scan during a drag.

The plot assumes uniform density within each input bin. A count of the final 8-bit JPEG preview can differ because the preview filters visible pixels and rounds after applying the curve. Original Image and the original side of Compare bypass Levels. Opening another file restores a neutral curve.
