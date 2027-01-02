//! One histogram worker per viewport. Only the foreground task touches viewport state.
//! The session tracks demand independently of the physical GPU or CPU task.
use std::sync::Arc;

use gpui::{Context, Task};

use super::{EditOrigin, State, Viewport, editing::DESKTOP};
use crate::editor::{Edit, LevelEdit};
use crate::editor::operations::{Completion, Failure, OperationId, Outcome, Work};
use crate::engine::{
    histogram::{Histogram, Zones},
    levels::{Handle, Levels},
};

#[derive(Default)]
pub(super) struct Meter {
    counts: Option<Arc<Histogram>>,
    mapped: Option<Arc<Histogram>>,
    task: Option<Task<()>>,
    draft: Option<(crate::editor::TransactionId, u64)>,
    pub(super) latest: Option<OperationId>,
}

impl Meter {
    pub(super) fn end_draft(&mut self, id: crate::editor::TransactionId, committed: Option<u64>) {
        if let Some((source, update)) = self.draft
            && source == id
        {
            self.draft = None;
            if committed == Some(update) {
                return;
            }
            self.counts = None;
            self.mapped = None;
        }
    }

    pub(super) fn invalidate_photo(&mut self) {
        self.counts = None;
        self.mapped = None;
        // A submitted GPU pass cannot be recalled. Keep its slot until it finishes and ignore its result.
        self.latest = None;
        self.draft = None;
    }
}

impl Viewport {
    pub fn set_zone_mask(&mut self, zones: Zones, cx: &mut Context<Self>) {
        if self.view_state().zone_mask != zones {
            self.update_view(|v| v.zone_mask = zones);
            self.render_frame(cx);
            cx.notify();
        }
    }

    /// Original view bypasses Levels in the JPEG, RAW and histogram paths.
    pub(super) fn displayed_levels(&self) -> Levels {
        if self.view_state().show_original {
            Levels::default()
        } else {
            self.levels()
        }
    }

    pub fn histogram(&self) -> Option<&Arc<Histogram>> {
        self.histogram.mapped.as_ref().or(self.histogram.counts.as_ref())
    }

    /// Cached counts before Levels and basic adjustments. Display panels use [Self::histogram].
    pub fn levels_input(&self) -> Option<&Arc<Histogram>> {
        self.histogram.counts.as_ref()
    }

    pub fn levels(&self) -> Levels {
        self.displayed_document().levels
    }

    /// Apply one handle edit to the latest settings, including changes by other controls.
    pub(crate) fn move_level(&mut self, handle: Handle, value: f32, cx: &mut Context<Self>) {
        self.apply_edit(Edit::Levels(LevelEdit::Move(handle, value.clamp(0., 1.))), cx);
    }

    pub fn set_levels(&mut self, levels: Levels, cx: &mut Context<Self>) {
        if self.has_image() && self.levels() != levels {
            if self.desktop_transition(cx, |s| s.replace_levels(super::editing::DESKTOP, levels)).is_err() {
                return;
            }
            self.levels_changed(EditOrigin::Desktop, cx);
        }
    }

    pub(super) fn levels_changed(&mut self, origin: EditOrigin, cx: &mut Context<Self>) {
        if origin == EditOrigin::Desktop {
            self.pause_gradient_overlay(cx);
        }
        self.remap_histogram();
        self.render_frame(cx);
        cx.notify();
    }

    fn remap_histogram(&mut self) {
        let levels = self.displayed_levels();
        self.histogram.mapped = self
            .histogram
            .counts
            .as_ref()
            .filter(|_| levels != Levels::default())
            .map(|input| Arc::new(levels.remap(input)));
    }

    /// Workspaces with a permanently visible plot need no visibility updates.
    pub fn set_histogram_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.update_view(|v| v.histogram_visible = visible);
        self.start_histogram_if_needed(cx);
    }

    pub(super) fn request_histogram(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Ready { .. }) {
            return;
        }
        let Ok(id) = self.editor.transition(|s| s.request(DESKTOP, Work::Histogram)) else {
            log::warn!("histogram queue full");
            return;
        };
        self.histogram.latest = Some(id);
        self.start_histogram_if_needed(cx);
    }

    pub(super) fn start_histogram_if_needed(&mut self, cx: &mut Context<Self>) {
        let meter = &self.histogram;
        if !self.view_state().histogram_visible || meter.task.is_some() || !matches!(self.state, State::Ready { .. }) {
            return;
        }

        let Some(id) = self.histogram.latest else {
            return;
        };
        let Some(job) = self.editor.transition(|s| s.dispatch(id)) else {
            return;
        };
        let attempt = job.attempt;
        let worker = if let Some(jpeg) = &self.jpeg {
            // Share the decoded frame. Never copy or decode the full image for the plot.
            let image = jpeg.image.clone();
            let grayscale = self.jpeg_grayscale();
            let width = jpeg.size[0] as usize;
            let adjust = self.shown_adjustments();
            let ramp = adjust.gradient_layers.ramps(adjust.gradient_mask, jpeg.size);
            cx.background_executor().spawn(async move {
                Ok(Histogram::sample_bgra(
                    image.as_bytes(0).expect("decoded JPEG has one frame"),
                    grayscale,
                    width,
                    ramp,
                ))
            })
        } else if let Some(develop) = &self.develop {
            let job = match develop.start_histogram(self.shown_adjustments()) {
                Ok(job) => job,
                Err(error) => {
                    self.editor.transition(|s| s.complete(attempt, Completion::Failed(Failure::Dispatch)));
                    log::warn!("histogram unavailable: {error:#}");
                    return;
                }
            };
            cx.background_executor().spawn(async move { job.wait() })
        } else {
            self.editor.transition(|s| s.complete(attempt, Completion::Failed(Failure::Dispatch)));
            return;
        };

        self.histogram.task = Some(cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.histogram.task = None;
                let completion = if result.is_ok() {
                    Completion::Derived
                } else {
                    Completion::Failed(Failure::Worker)
                };
                let outcome = this.editor.transition(|s| s.complete(attempt, completion));
                match result {
                    Ok(counts)
                        if matches!(outcome, Some(Outcome::Succeeded { .. }))
                            || (this.view_state().histogram_visible
                                && this.editor.session().intermediate(attempt, this.histogram.latest)) =>
                    {
                        this.histogram.draft = job.input.draft;
                        this.histogram.counts = Some(Arc::new(counts));
                        this.remap_histogram();
                        if this.view_state().histogram_visible {
                            cx.notify();
                        }
                    }
                    Err(error) if matches!(outcome, Some(Outcome::Failed(_))) => {
                        log::warn!("histogram failed: {error:#}")
                    }
                    _ => {}
                }
                this.start_histogram_if_needed(cx);
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::operations::Status;
    use crate::viewport::{Photo, jpeg::Jpeg};
    use gpui::RenderImage;
    use image::{Frame, Rgba, RgbaImage};

    #[test]
    fn levels_graph_tracks_displayed_histogram_during_edits_and_reset() {
        use crate::{engine::levels::BasicAdjustments, tools::LevelsEditor};
        use gpui::AppContext;

        let app = gpui::TestAppContext::single();
        app.update(|cx| {
            let view = cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default());
            view.update(cx, |v, cx| {
                let frame = Frame::new(RgbaImage::from_pixel(1, 1, Rgba([128, 128, 128, 255])));
                let jpeg = Jpeg { size: [1, 1], image: Arc::new(RenderImage::new([frame])) };
                v.install(Photo::Jpeg(jpeg), cx);
                let mut bins = [0; crate::engine::histogram::BINS];
                bins[128] = 100;
                v.histogram.counts = Some(Arc::new(Histogram { channels: [bins; 4] }));
                let graph = |v: &Viewport| {
                    let counts = LevelsEditor::graph_counts(v).unwrap();
                    assert_eq!(counts.channels[3], v.histogram().unwrap().channels[3]);
                    counts.channels[3]
                };
                assert_eq!(graph(v), bins);
                v.move_level(Handle::Black, 0.25, cx);
                let moved = graph(v);
                assert_ne!(moved, bins);
                v.set_levels(v.levels().with_basic(BasicAdjustments { brightness: 75, ..Default::default() }), cx);
                assert_ne!(graph(v), moved);
                v.set_levels(Levels::default(), cx);
                assert_eq!(graph(v), bins);
            });
        });
    }

    #[test]
    fn superseded_same_photo_worker_cannot_publish_when_the_panel_is_hidden() {
        use gpui::AppContext;
        let app = gpui::TestAppContext::single();
        let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_jpeg_support()));
        app.update(|cx| {
            view.update(cx, |v, cx| {
                let frame = Frame::new(RgbaImage::from_pixel(1, 1, Rgba([100, 100, 100, 255])));
                let jpeg = Jpeg { size: [1, 1], image: Arc::new(RenderImage::new([frame])) };
                v.install(Photo::Jpeg(jpeg), cx);
                v.request_histogram(cx);
                v.set_gradient_mask(
                    Some(crate::engine::gradient::GradientMask { exposure: 1., ..Default::default() }),
                    cx,
                );
                v.set_histogram_visible(false, cx);
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            view.update(cx, |v, cx| {
                assert!(v.histogram().is_none(), "an obsolete histogram escaped the worker");
                v.set_histogram_visible(true, cx);
            })
        });
        app.run_until_parked();
        app.update(|cx| assert!(view.read(cx).histogram().is_some()));
    }

    #[test]
    fn switching_photos_while_busy_discards_the_old_result_and_caches_the_latest() {
        let mut app = gpui::TestAppContext::single();
        app.update(|cx| xgpui_luma::init(cx).unwrap());
        let (view, cx) = app.add_window_view(|_, _| Viewport::new(crate::theme::default_look()).with_jpeg_support());
        view.update(cx, |viewport, cx| {
            for value in [20, 100, 240] {
                let frame = Frame::new(RgbaImage::from_pixel(1, 1, Rgba([value, value, value, 255])));
                let jpeg = Jpeg { size: [1, 1], image: Arc::new(RenderImage::new([frame])) };
                viewport.histogram.invalidate_photo();
                viewport.install(Photo::Jpeg(jpeg), cx);
                viewport.request_histogram(cx);
                assert!(viewport.histogram.task.is_some());
                assert_eq!(
                    viewport.histogram_operation().unwrap().status,
                    if value == 20 { Status::Running } else { Status::Queued }
                );
            }
            viewport.set_histogram_visible(false, cx);
        });
        cx.run_until_parked();
        view.update(cx, |viewport, cx| {
            assert!(viewport.histogram().is_none());
            assert!(viewport.histogram.task.is_none());
            viewport.set_histogram_visible(true, cx);
        });
        cx.run_until_parked();
        view.update(cx, |viewport, cx| {
            assert_eq!(viewport.histogram().unwrap().channels[3][240], 1);
            viewport.set_histogram_visible(false, cx);
            viewport.set_histogram_visible(true, cx);
            assert!(viewport.histogram.task.is_none());
        });
    }
}
