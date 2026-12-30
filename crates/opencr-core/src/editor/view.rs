//! One independent view per editing context. Physical pixels throughout.
use super::{ContextId, Rejection, Session};
use crate::engine::{gpu::Overlay, histogram::Zones, mask::MAX_TARGETS};

const MAX_ZOOM: f32 = 16.0;

/// A window onto the image: where it is centered (image pixels) and how large it is drawn
/// (physical pixels per image pixel).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub center: [f32; 2],
    pub zoom: f32,
}

impl Camera {
    /// The whole image, centered, as large as fits.
    pub fn fit(extent: [u32; 2], image: [u32; 2]) -> Self {
        let zoom = (extent[0] as f32 / image[0] as f32).min(extent[1] as f32 / image[1] as f32);
        Self { center: [image[0] as f32 / 2.0, image[1] as f32 / 2.0], zoom: zoom.max(f32::MIN_POSITIVE) }
    }

    /// Pan by a screen delta in physical pixels.
    pub fn pan(&mut self, delta: [f32; 2]) {
        self.center = [self.center[0] - delta[0] / self.zoom, self.center[1] - delta[1] / self.zoom];
    }

    /// Zoom by `factor`, keeping the image point under `offset` (physical pixels from the viewport
    /// center) fixed.
    pub fn zoom_at(&mut self, offset: [f32; 2], factor: f32, min_zoom: f32) {
        let zoom = (self.zoom * factor).clamp(min_zoom, MAX_ZOOM.max(min_zoom));
        let under = [self.center[0] + offset[0] / self.zoom, self.center[1] + offset[1] / self.zoom];
        self.center = [under[0] - offset[0] / zoom, under[1] - offset[1] / zoom];
        self.zoom = zoom;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Comparison {
    Vertical(f32),
    Horizontal(f32),
}

impl Comparison {
    pub fn fraction(self) -> f32 {
        match self {
            Self::Vertical(f) | Self::Horizontal(f) => f,
        }
    }
}

/// A copy can be adjusted locally, then submitted atomically with its base revision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewState {
    pub revision: u64,
    pub camera: Camera,
    pub extent: [u32; 2],
    pub fitted: bool,
    pub show_original: bool,
    pub clipping_warnings: bool,
    pub zone_mask: Zones,
    pub overlay: Option<Overlay>,
    pub gradient_overlay: bool,
    pub comparison: Option<Comparison>,
    pub histogram_visible: bool,
    pub show_status: bool,
    pub clear_surround: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            revision: 0,
            camera: Camera { center: [0.; 2], zoom: 1. },
            extent: [0; 2],
            fitted: true,
            show_original: false,
            clipping_warnings: false,
            zone_mask: Zones::default(),
            overlay: None,
            gradient_overlay: false,
            comparison: None,
            histogram_visible: true,
            show_status: true,
            clear_surround: false,
        }
    }
}

impl ViewState {
    pub fn pan(&mut self, delta: [f32; 2]) {
        self.camera.pan(delta);
        self.fitted = false;
    }

    pub fn zoom_at(&mut self, offset: [f32; 2], factor: f32, min_zoom: f32) {
        self.camera.zoom_at(offset, factor, min_zoom);
        self.fitted = false;
    }

    pub fn fit(&mut self, image: [u32; 2]) {
        self.camera = Camera::fit(self.extent, image);
        self.fitted = true;
    }

    pub(super) fn validate(&self) -> Result<(), Rejection> {
        if !self.camera.center.into_iter().all(f32::is_finite)
            || !self.camera.zoom.is_normal()
            || self.camera.zoom <= 0.
            || self.comparison.is_some_and(|c| !(0.0..=1.0).contains(&c.fraction()))
            || self.overlay.is_some_and(|o| o.slot >= MAX_TARGETS)
        {
            return Err(Rejection::OutOfRange);
        }
        Ok(())
    }
}

impl Session {
    pub fn view(&self, owner: ContextId) -> ViewState {
        self.views.get(&owner).copied().unwrap_or_default()
    }

    pub fn can_set_view(&self, owner: ContextId, next: ViewState) -> Result<(), Rejection> {
        self.lifecycle.ensure_ready()?;
        if self.view(owner).revision != next.revision {
            return Err(Rejection::StaleView);
        }
        next.validate()
    }

    /// Independent of the document writer, revision and history.
    pub fn set_view(&mut self, owner: ContextId, mut next: ViewState) -> Result<(), Rejection> {
        self.can_set_view(owner, next)?;
        let old = self.view(owner);
        if old != next {
            self.operations.invalidate_view(owner, old, next);
            next.revision += 1;
            self.view_sequence += 1;
            self.views.insert(owner, next);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[test]
    fn fit_centers_and_contains_the_whole_image() {
        let camera = Camera::fit([1400, 900], [9520, 6336]);
        close(camera.center[0], 4760.0);
        close(camera.center[1], 3168.0);
        // The height limits a wide window: 900 / 6336.
        close(camera.zoom, 900.0 / 6336.0);
        let camera = Camera::fit([900, 1400], [9520, 6336]);
        close(camera.zoom, 900.0 / 9520.0);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor_fixed() {
        let mut camera = Camera { center: [4760.0, 3168.0], zoom: 0.2 };
        let offset = [120.0, -80.0];
        let before = [camera.center[0] + offset[0] / camera.zoom, camera.center[1] + offset[1] / camera.zoom];
        camera.zoom_at(offset, 3.0, 0.05);
        close(camera.zoom, 0.6);
        let after = [camera.center[0] + offset[0] / camera.zoom, camera.center[1] + offset[1] / camera.zoom];
        close(before[0], after[0]);
        close(before[1], after[1]);
    }

    #[test]
    fn zoom_is_clamped_and_pan_moves_with_the_cursor() {
        let mut camera = Camera { center: [100.0, 100.0], zoom: 1.0 };
        camera.zoom_at([0.0; 2], 1e6, 0.05);
        close(camera.zoom, MAX_ZOOM);
        camera.zoom_at([0.0; 2], 1e-9, 0.05);
        close(camera.zoom, 0.05);
        let mut camera = Camera { center: [100.0, 100.0], zoom: 2.0 };
        camera.pan([20.0, -10.0]);
        // Dragging the image right and up moves the center left and down, in image pixels.
        close(camera.center[0], 90.0);
        close(camera.center[1], 105.0);
    }
}
