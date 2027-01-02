//! BW Lab workers for explicit client requests. Keep desktop jobs and caches independent.
use super::*;
use crate::{
    editor::{
        clients::Worker,
        operations::{Completion, Failure, Job, ResultData, Work},
    },
    engine::{capture, histogram::Histogram},
};

type Readback = Box<dyn FnOnce() -> anyhow::Result<ResultData> + Send>;

impl Viewport {
    pub(super) fn register_result_workers(&mut self, cx: &mut Context<Self>) {
        // Each queue has one physical worker. Dropping the host closes the
        // channel. Skipping retired attempts keeps superseded jobs inexpensive.
        for kind in [Worker::Preview, Worker::Histogram] {
            let jobs = self.editor.register_worker(kind);
            cx.spawn(async move |view, cx| {
                while let Ok(job) = jobs.recv().await {
                    let Ok(next) =
                        view.update(cx, |v, _| v.editor.session().running(job.attempt).then(|| v.start_result(job)))
                    else {
                        break;
                    };
                    let Some(next) = next else { continue };
                    let data = match next {
                        Ok(read) => {
                            cx.background_executor().spawn(async move { read() }).await.map_err(|_| Failure::Worker)
                        }
                        Err(_) => Err(Failure::Dispatch),
                    };
                    let _ = view.update(cx, |v, cx| {
                        v.with_editor(cx, |host| {
                            host.transition(|session| match data {
                                Ok(data) => session.publish(job.attempt, data),
                                Err(reason) => session.complete(job.attempt, Completion::Failed(reason)),
                            })
                        });
                    });
                }
            })
            .detach();
        }
    }

    fn start_result(&self, job: Job) -> anyhow::Result<Readback> {
        let state = job.input.view.expect("derived output has a view");
        let document = job.input.document;
        let mut adjust = self.file_adjustments();
        let levels = if state.show_original {
            Default::default()
        } else {
            adjust.saturation = -1.;
            adjust.gradient_mask = document.mask;
            adjust.gradient_layers = document.layers;
            document.levels
        };
        let histogram = move |counts: Histogram| {
            let displayed = if levels == Default::default() {
                counts
            } else {
                levels.remap(&counts)
            };
            ResultData::Histogram(Arc::new(displayed))
        };
        if let Some(jpeg) = &self.jpeg {
            let image = jpeg.image.clone();
            let size = jpeg.size;
            return Ok(Box::new(move || {
                if job.work == Work::Histogram {
                    let counts = Histogram::sample_bgra(
                        image.as_bytes(0).expect("decoded JPEG"),
                        !state.show_original,
                        size[0] as usize,
                        adjust.gradient_layers.ramps(adjust.gradient_mask, size),
                    );
                    Ok(histogram(counts))
                } else {
                    let pixels = jpeg_preview::client_preview(&image, size, state, document);
                    Ok(ResultData::Preview { size: state.extent, rgba: pixels.into_raw().into() })
                }
            }));
        }
        let develop = self.develop.as_ref().expect("installed RAW photo");
        if job.work == Work::Histogram {
            let read = develop.start_histogram(adjust)?;
            return Ok(Box::new(move || Ok(histogram(read.wait()?))));
        }
        let view = View {
            viewport: state.extent,
            center: state.camera.center,
            zoom: state.camera.zoom,
            adjust,
            overlay: None,
        };
        let read = capture::start_with_levels(develop, &view, levels)?;
        Ok(Box::new(move || Ok(ResultData::Preview { size: state.extent, rgba: read()?.rgba.into() })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::clients::{Action, ClientId, Grants, Output, WaitFor, LEASE};
    use crate::editor::{Edit, Field};
    use image::{Frame, Rgba, RgbaImage};

    #[test]
    fn jpeg_clients_receive_their_own_preview_and_histogram_without_subscriptions() {
        let app = gpui::TestAppContext::single();
        let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
        let (desktop, requests) = app.update(|cx| {
            view.update(cx, |v, cx| {
                let pixels = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
                let image = Arc::new(gpui::RenderImage::new([Frame::new(pixels)]));
                v.install(Photo::Jpeg(jpeg::Jpeg { image, size: [4, 4] }), cx);
                v.apply_edit(Edit::Set(Field::Brightness, 25), cx);
                let desktop = v.view_state();
                let requests = v
                    .with_editor(cx, |host| {
                        [false, true].map(|original| {
                            let key = host.connect(ClientId(original as u64), Grants::default());
                            let mut client = host.client(key).unwrap();
                            let mut state = client.query().view_state;
                            state.extent = [4, 4];
                            state.fit([4, 4]);
                            state.show_original = original;
                            client.run(Action::SetView(state)).unwrap();
                            let waits = [Output::Histogram, Output::Preview].map(|output| {
                                let version = client.query().version(output);
                                let result = client.run(Action::RequestResult(version)).unwrap().result.unwrap();
                                client.wait(WaitFor::Result(result), LEASE).unwrap()
                            });
                            (key, original, waits)
                        })
                    })
                    .unwrap();
                (desktop, requests)
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            view.update(cx, |v, cx| {
                assert_eq!(v.view_state(), desktop);
                let expected = v.levels().table()[54];
                assert_ne!(expected, 54);
                v.with_editor(cx, |host| {
                    for (key, original, waits) in requests {
                        let client = host.client(key).unwrap();
                        for wait in waits {
                            let result = wait.try_recv().unwrap().unwrap().result.unwrap();
                            assert!(client.availability(result.version.output).fresh());
                            match client.read_result(result).unwrap() {
                                ResultData::Preview { size, rgba } => {
                                    assert_eq!(size, [4, 4]);
                                    let color = if original {
                                        [255, 0, 0, 255]
                                    } else {
                                        [expected, expected, expected, 255]
                                    };
                                    assert!(rgba.chunks_exact(4).all(|p| p == color), "{rgba:?}");
                                }
                                ResultData::Histogram(h) => {
                                    assert_eq!(h.total(), 16);
                                    if original {
                                        assert_eq!(h.channels[0][255], 16);
                                        assert_eq!(h.channels[1][0], 16);
                                    } else {
                                        assert!(h.channels[3][expected as usize] > 0);
                                    }
                                }
                            }
                        }
                    }
                });
            })
        });
    }
}
